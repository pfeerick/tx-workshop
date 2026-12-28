// SPDX-License-Identifier: GPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2025 rs_dfu contributors
// Adapted from rs-dfu 0.7.4, under the MIT licence in ../LICENSE-rs-dfu.

//! Finds devices in DFU mode on this computer's USB ports.

use std::time::Duration;

use nusb::descriptors::language_id::US_ENGLISH;
use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient, TransferError};
use nusb::{ErrorKind, MaybeFuture};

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
}

/// This computer's USB ports.
pub(crate) struct Usb;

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
    let mut interfaces = info.interfaces();
    let interface =
        interfaces.find(|other| is_dfu_mode(other.class(), other.subclass(), other.protocol()))?;
    let mut device = Device {
        problem: None,
        memory: None,
        can_read: false,
        can_write: false,
        id: id(info),
        interface: interface.interface_number(),
        setting: 0,
        piece: 0,
    };
    match info.open().wait() {
        Ok(opened) => read_details(&mut device, &opened),
        Err(error) => device.problem = Some(from_usb(error)),
    }
    // Windows shows a device without a driver, but can't talk to it.
    #[cfg(windows)]
    if device.problem.is_none()
        && !(info.driver()).is_some_and(|driver| {
            ["winusb", "usbccgp"].contains(&driver.to_ascii_lowercase().as_str())
        })
    {
        device.problem = Some(Error::NoDriver);
    }
    Some(device)
}

fn read_details(device: &mut Device, opened: &nusb::Device) {
    let mut languages = opened
        .get_string_descriptor_supported_languages(ANSWER_LIMIT)
        .wait()
        .into_iter()
        .flatten();
    let language = languages.next().unwrap_or(US_ENGLISH);
    let text = |index| {
        let text = opened.get_string_descriptor(index, language, ANSWER_LIMIT);
        text.wait().ok()
    };
    let settings = (opened.configurations())
        .flat_map(|configuration| configuration.interface_alt_settings().collect::<Vec<_>>());
    let first = settings
        .filter(|setting| setting.interface_number() == device.interface)
        .filter(|setting| is_dfu_mode(setting.class(), setting.subclass(), setting.protocol()))
        .min_by_key(|setting| setting.alternate_setting());
    let Some(first) = first else {
        return;
    };
    device.setting = first.alternate_setting();
    let description = first.string_index().and_then(text);
    device.memory = description.and_then(|text| Memory::parse(&text));
    // Some devices have this only after their last memory.
    for configuration in opened.configurations() {
        for setting in configuration.interface_alt_settings() {
            for descriptor in setting.descriptors() {
                if let &[9, 0x21, attributes, _, _, low, high, ..] = &descriptor[..]
                    && setting.interface_number() == device.interface
                {
                    device.can_write = attributes & 1 != 0;
                    device.can_read = attributes & 2 != 0;
                    device.piece = u16::from_le_bytes([low, high]);
                }
            }
        }
    }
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
        // Only Windows has drivers to install, and only for claiming an interface.
        ErrorKind::Unsupported if cfg!(windows) => Error::NoDriver,
        _ => Error::Usb(error.to_string()),
    }
}
