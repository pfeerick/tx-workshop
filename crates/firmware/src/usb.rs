// SPDX-License-Identifier: GPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2025 rs_dfu contributors
// Adapted from rs-dfu 0.7.4, under the MIT licence in ../LICENSE-rs-dfu.

//! Finds devices in DFU mode on this computer's USB ports.

use std::time::{Duration, Instant};

use nusb::descriptors::language_id::US_ENGLISH;
use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient, TransferError};
use nusb::{ErrorKind, GetDescriptorError, MaybeFuture};

use crate::dfu::{ANSWER_LIMIT, Port, RequestError};
use crate::error::{Error, Result};
use crate::memory::Memory;

/// What radios are in DFU mode: ST's own number for its processors, and the one
/// for their DFU mode.
const NUMBERS: (u16, u16) = (0x0483, 0xdf11);

/// Something in DFU mode. Every STM32 processor looks the same here, so this can
/// be a flight controller as well as a radio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Device {
    /// Why it can't be used. The rest can be missing then.
    pub problem: Option<Error>,
    /// The first one. The others have settings of the processor. A wrong value
    /// there can break it for good, so nothing here can reach them.
    pub memory: Option<Memory>,
    pub can_read: bool,
    pub can_write: bool,
    /// What [`Bus::open`] finds it by.
    pub id: String,
    pub interface: u8,
    /// What to select for the first memory.
    pub setting: u8,
    /// How many bytes it takes at once.
    pub piece: u16,
}

/// Where devices connect. The tests have one without USB.
pub(crate) trait Bus: Send + Sync {
    fn devices(&self) -> Result<Vec<Device>>;
    fn open(&self, device: &Device) -> Result<Box<dyn Port>>;
    fn pause(&self, time: Duration);
    /// The time since some moment in the past.
    fn now(&self) -> Duration;
}

/// This computer's USB ports.
pub(crate) struct Usb {
    start: Instant,
}

impl Usb {
    pub fn new() -> Usb {
        Usb {
            start: Instant::now(),
        }
    }
}

impl Bus for Usb {
    fn devices(&self) -> Result<Vec<Device>> {
        let devices = nusb::list_devices().wait().map_err(from_usb)?;
        Ok(devices.filter_map(|info| describe(&info)).collect())
    }

    fn open(&self, device: &Device) -> Result<Box<dyn Port>> {
        let mut devices = nusb::list_devices().wait().map_err(from_usb)?;
        let info = devices.find(|info| id(info) == device.id);
        let opened = info.ok_or(Error::Gone)?.open().wait().map_err(from_usb)?;
        let interface = opened.claim_interface(device.interface).wait();
        Ok(Box::new(UsbPort(interface.map_err(from_usb)?)))
    }

    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }

    fn now(&self) -> Duration {
        self.start.elapsed()
    }
}

fn id(info: &nusb::DeviceInfo) -> String {
    format!("{:?}", info.id())
}

/// Whether an interface is for a device that is in DFU mode now. Others only
/// say that they could be.
fn is_dfu_mode(class: u8, subclass: u8, protocol: u8) -> bool {
    (class, subclass) == (0xfe, 1) && protocol != 1
}

/// `None` for a device that isn't in DFU mode.
fn describe(info: &nusb::DeviceInfo) -> Option<Device> {
    if (info.vendor_id(), info.product_id()) != NUMBERS {
        return None;
    }
    let mut device = Device {
        problem: None,
        memory: None,
        can_read: false,
        can_write: false,
        id: id(info),
        interface: 0,
        setting: 0,
        piece: 0,
    };
    // Windows shows a device without a driver, but can't use it. Then it doesn't
    // even list the interfaces with the device.
    #[cfg(windows)]
    if !(info.driver())
        .is_some_and(|driver| ["winusb", "usbccgp"].contains(&driver.to_ascii_lowercase().as_str()))
    {
        device.problem = Some(Error::NoDriver);
    }
    match info.open().wait() {
        Ok(opened) => read_details(&mut device, &opened)?,
        Err(error) => device.problem = device.problem.or(Some(from_usb(error))),
    }
    Some(device)
}

/// `None` if it has nothing for DFU mode.
fn read_details(device: &mut Device, opened: &nusb::Device) -> Option<()> {
    if opened.configurations().next().is_none() {
        let problem = || Error::Usb("the device in DFU mode doesn't say what it is".into());
        device.problem.get_or_insert_with(problem);
        return Some(());
    }
    let settings = (opened.configurations())
        .flat_map(|configuration| configuration.interface_alt_settings().collect::<Vec<_>>());
    let settings: Vec<_> = settings
        .filter(|setting| is_dfu_mode(setting.class(), setting.subclass(), setting.protocol()))
        .collect();
    let first = (settings.iter())
        .min_by_key(|setting| (setting.interface_number(), setting.alternate_setting()))?;
    device.interface = first.interface_number();
    device.setting = first.alternate_setting();
    // Some devices have this only after their last memory.
    let same = (settings.iter()).filter(|setting| setting.interface_number() == device.interface);
    for descriptor in same.flat_map(|setting| setting.descriptors()) {
        if let &[9, 0x21, attributes, _, _, low, high, ..] = &descriptor[..] {
            device.can_write = attributes & 1 != 0;
            device.can_read = attributes & 2 != 0;
            device.piece = u16::from_le_bytes([low, high]);
        }
    }
    if let Some(index) = first.string_index() {
        let languages = opened.get_string_descriptor_supported_languages(ANSWER_LIMIT);
        let language = (languages.wait().into_iter().flatten().next()).unwrap_or(US_ENGLISH);
        let text = opened.get_string_descriptor(index, language, ANSWER_LIMIT);
        match text.wait() {
            Ok(text) => device.memory = Memory::parse(&text),
            // It could be a radio, so don't let this look like another device.
            Err(error) if device.problem.is_none() => {
                device.problem = Some(match error {
                    GetDescriptorError::Transfer(error) => from_transfer(error).into(),
                    error => Error::Usb(error.to_string()),
                });
            }
            Err(_) => (),
        }
    }
    Some(())
}

struct UsbPort(nusb::Interface);

impl Port for UsbPort {
    fn send(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), RequestError> {
        let request = ControlOut {
            control_type: ControlType::Class,
            recipient: Recipient::Interface,
            request,
            value,
            index: self.0.interface_number().into(),
            data,
        };
        let result = self.0.control_out(request, ANSWER_LIMIT).wait();
        result.map_err(from_transfer)
    }

    fn receive(&mut self, request: u8, value: u16, length: u16) -> Result<Vec<u8>, RequestError> {
        let request = ControlIn {
            control_type: ControlType::Class,
            recipient: Recipient::Interface,
            request,
            value,
            index: self.0.interface_number().into(),
            length,
        };
        let result = self.0.control_in(request, ANSWER_LIMIT).wait();
        result.map_err(from_transfer)
    }

    fn select(&mut self, setting: u8) -> Result<()> {
        self.0.set_alt_setting(setting).wait().map_err(from_usb)
    }

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

fn from_transfer(error: TransferError) -> RequestError {
    match error {
        TransferError::Cancelled => RequestError::NoAnswer,
        TransferError::Stall => RequestError::Refused,
        TransferError::Disconnected => RequestError::Gone,
        error => RequestError::Other(error.to_string()),
    }
}

fn from_usb(error: nusb::Error) -> Error {
    match error.kind() {
        ErrorKind::Disconnected => Error::Gone,
        ErrorKind::Busy => Error::InUse,
        ErrorKind::PermissionDenied => Error::NoPermission,
        // WinUSB lets only one program use a device, and calls this no access or a
        // sharing violation.
        ErrorKind::Other if cfg!(windows) && matches!(error.os_error(), Some(5 | 32)) => {
            Error::InUse
        }
        // Only Windows has drivers to install, and only for claiming an interface.
        ErrorKind::Unsupported if cfg!(windows) => Error::NoDriver,
        _ => Error::Usb(error.to_string()),
    }
}
