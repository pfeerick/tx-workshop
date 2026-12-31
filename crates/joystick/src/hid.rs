// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::CString;
use std::sync::{LazyLock, mpsc};
use std::time::Duration;
use std::{io, thread};

use hidapi::{HidApi, HidDevice, HidError, MAX_REPORT_DESCRIPTOR_SIZE};

use crate::joystick::{Identity, Joystick, State};
use crate::layout::{Layout, is_gamepad, is_joystick};
use crate::watch::{Opened, Reader, Refused, System};

/// The USB and Bluetooth devices of Windows and macOS.
pub(crate) struct Hid;

enum Request {
    Devices(mpsc::Sender<Vec<String>>),
    Open(String, mpsc::Sender<Opened<Reports>>),
}

/// On a Mac, the first thread that asks for devices has to be the one that asks
/// for them ever after, so it never ends.
static REQUESTS: LazyLock<mpsc::Sender<Request>> = LazyLock::new(|| {
    let (sender, requests) = mpsc::channel();
    let thread = thread::Builder::new().name("joystick list".into());
    // Without the thread, nobody answers, and there are no joysticks.
    let _ = thread.spawn(move || answer(&requests));
    sender
});

fn answer(requests: &mpsc::Receiver<Request>) {
    let mut api = None;
    for request in requests {
        // Whoever asked may be gone.
        match request {
            Request::Devices(reply) => {
                let _ = reply.send(devices(&mut api));
            }
            Request::Open(device, reply) => {
                let opened = api.as_ref().map_or(Opened::Other, |api| open(api, &device));
                let _ = reply.send(opened);
            }
        }
    }
}

fn devices(api: &mut Option<HidApi>) -> Vec<String> {
    match api {
        // An error leaves the list empty.
        Some(api) => drop(api.refresh_devices()),
        None => *api = HidApi::new().ok(),
    }
    let mut devices = Vec::new();
    for device in api.iter().flat_map(HidApi::device_list) {
        let Ok(path) = device.path().to_str() else {
            continue;
        };
        // A Mac lists a device once for each thing that it is.
        let is_listed = devices.iter().any(|device| device == path);
        if is_joystick(device.usage_page(), device.usage()) && !is_listed {
            devices.push(path.to_owned());
        }
    }
    devices
}

fn open(api: &HidApi, path: &str) -> Opened<Reports> {
    let mut infos = api.device_list().filter(|device| {
        device.path().to_bytes() == path.as_bytes()
            && is_joystick(device.usage_page(), device.usage())
    });
    let Some(info) = infos.next() else {
        return Opened::Other;
    };
    let identity = Identity {
        vendor: info.vendor_id(),
        product: info.product_id(),
        serial: info.serial_number(),
        name: info.product_string(),
        is_gamepad: is_gamepad(info.usage_page(), info.usage()),
    };
    let refused = |error: HidError| {
        Opened::Refused(Refused {
            name: Joystick::new(&identity, Vec::new(), Vec::new()).name,
            reason: error.to_string(),
        })
    };
    let Ok(path) = CString::new(path) else {
        return Opened::Other;
    };
    let device = match api.open_path(&path) {
        Ok(device) => device,
        Err(error) => return refused(error),
    };
    let mut description = [0; MAX_REPORT_DESCRIPTOR_SIZE];
    let length = match device.get_report_descriptor(&mut description) {
        Ok(length) => length,
        Err(error) => return refused(error),
    };
    let Some(layout) = Layout::read(&description[..length], cfg!(windows)) else {
        return Opened::Other;
    };
    let (axes, buttons) = (layout.axes.clone(), layout.buttons.clone());
    let reports = Reports {
        device,
        state: State::at_rest(axes.len(), buttons.len()),
        layout,
    };
    Opened::Joystick(Joystick::new(&identity, axes, buttons), reports)
}

impl System for Hid {
    type Reader = Reports;

    fn devices(&mut self) -> Vec<String> {
        let (reply, answer) = mpsc::channel();
        let _ = REQUESTS.send(Request::Devices(reply));
        answer.recv().unwrap_or_default()
    }

    fn open(&mut self, device: &str) -> Opened<Reports> {
        let (reply, answer) = mpsc::channel();
        let _ = REQUESTS.send(Request::Open(device.to_owned(), reply));
        answer.recv().unwrap_or(Opened::Other)
    }
}

/// What a joystick says.
pub(crate) struct Reports {
    device: HidDevice,
    layout: Layout,
    state: State,
}

impl Reader for Reports {
    fn read(&mut self, wait: Duration) -> io::Result<Option<State>> {
        let wait = wait.as_millis().try_into().unwrap_or(i32::MAX);
        let mut report = [0; 4096];
        let length = self.device.read_timeout(&mut report, wait);
        let length = length.map_err(io::Error::other)?;
        if length == 0 {
            return Ok(None);
        }
        self.layout.fit(length);
        let is_known = self.layout.update(&report[..length], &mut self.state);
        Ok(is_known.then(|| self.state.clone()))
    }
}
