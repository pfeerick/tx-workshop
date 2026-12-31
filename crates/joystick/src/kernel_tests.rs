// SPDX-License-Identifier: GPL-3.0-or-later

//! Plugs made-up joysticks into the Linux kernel, through `/dev/uhid`, and checks
//! that it finds the same in their reports as [`Layout`] does on Windows and macOS.

use std::collections::BTreeSet;
use std::fs::{File, read_to_string};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::joystick::{Button, Joystick, JoystickKind, State};
use crate::layout::Layout;
use crate::layout::tests::{PAD, STICK, twins};
use crate::linux::Linux;
use crate::watch::{Joysticks, Opened, System};

/// The numbers of a radio in joystick mode.
const RADIO: (u32, u32) = (0x1209, 0x4F54);

const PAUSE: Duration = Duration::from_millis(500);

/// All made-up joysticks have the same name.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A joystick that is there while this is. The numbers are those of the kernel's
/// documented interface, `linux/uhid.h`.
struct MadeUp(File);

impl MadeUp {
    fn plug_in(vendor: u32, product: u32, description: &[u8]) -> Self {
        let mut event = 11_u32.to_ne_bytes().to_vec();
        for (text, length) in [("Made-up joystick", 128), ("", 64), ("00 1", 64)] {
            event.extend(text.as_bytes());
            event.resize(event.len() + length - text.len(), 0);
        }
        event.extend((description.len() as u16).to_ne_bytes());
        event.extend(3_u16.to_ne_bytes());
        for number in [vendor, product, 0, 0] {
            event.extend(number.to_ne_bytes());
        }
        event.extend(description);
        event.resize(event.len() + 4096 - description.len(), 0);
        let mut file = File::options()
            .read(true)
            .write(true)
            .open("/dev/uhid")
            .expect("this needs `sudo modprobe uhid`, and permission to use /dev/uhid");
        file.write_all(&event).unwrap();
        Self(file)
    }

    fn report(&mut self, report: &[u8]) {
        let mut event = 12_u32.to_ne_bytes().to_vec();
        event.extend((report.len() as u16).to_ne_bytes());
        event.extend(report);
        self.0.write_all(&event).unwrap();
    }
}

fn wait_for<T>(what: &str, mut find: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = find() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}");
        sleep(Duration::from_millis(20));
    }
}

fn pressed(buttons: &[Button], state: &State) -> BTreeSet<Button> {
    let buttons = buttons.iter().zip(&state.buttons);
    buttons
        .filter_map(|(button, is_down)| is_down.then_some(*button))
        .collect()
}

/// The kernel smooths positions, by up to a hundredth of the way.
fn are_close(some: &[i16], others: &[i16]) -> bool {
    let mut pairs = some.iter().zip(others);
    some.len() == others.len() && pairs.all(|(one, other)| (one - other).abs() <= 20)
}

/// Checks that a joystick on `system` does the same as its reports say, except for
/// the axes that the kernel hides.
fn compare(
    system: Linux,
    (vendor, product): (u32, u32),
    description: &[u8],
    reports: &[Vec<u8>],
) -> Joystick {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let layout = Layout::read(description, false).unwrap();
    let mut expected = State::at_rest(layout.axes.len(), layout.buttons.len());
    let mut made_up = MadeUp::plug_in(vendor, product, description);
    let joysticks = Joysticks::watch_on(system.clone(), PAUSE);
    let mine = |joystick: &Joystick| joystick.name == "Made-up joystick";
    let find = || {
        joysticks
            .connected()
            .into_iter()
            .find(|joystick| mine(joystick))
    };
    let joystick = wait_for("joystick", find);
    let visible = joystick.axes.len();
    assert_eq!(joystick.axes, layout.axes[..visible]);
    assert_eq!(visible + joystick.hidden_axes, layout.axes.len());
    let sorted = |buttons: &[Button]| buttons.iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(sorted(&joystick.buttons), sorted(&layout.buttons));

    for report in reports {
        assert!(layout.update(report, &mut expected));
        wait_for(&format!("{expected:?}"), || {
            made_up.report(report);
            let state = joysticks.state(&joystick.id)?;
            let is_same = are_close(&state.axes, &expected.axes[..visible])
                && pressed(&joystick.buttons, &state) == pressed(&layout.buttons, &expected);
            is_same.then_some(())
        });
    }

    // Who comes later sees where everything is, without anything being moved. Only
    // the kernel's own state can tell this.
    let has_copies = layout.axes.iter().any(|axis| axis.copy > 0);
    if !has_copies || joystick.hidden_axes > 0 {
        let late = Joysticks::watch_on(system, PAUSE);
        let state = wait_for("state", || late.state(&joystick.id));
        assert!(are_close(&state.axes, &expected.axes[..visible]));
        assert_eq!(
            pressed(&joystick.buttons, &state),
            pressed(&layout.buttons, &expected)
        );
    }
    drop(made_up);
    wait_for("end", || find().is_none().then_some(()));
    (*joystick).clone()
}

/// Someone who may not read what the kernel leaves out.
fn limited(folder: &Path) -> Linux {
    symlink("/dev/input", folder.join("input")).unwrap();
    Linux {
        devices: folder.to_owned(),
        ..Linux::new()
    }
}

#[test]
#[ignore = "needs the kernel's uhid module and permission to use it"]
fn the_kernel_reads_a_radio_as_we_do() {
    let report = |buttons: u32, axes: [u16; 8]| {
        let axes = axes.into_iter().flat_map(u16::to_le_bytes);
        buttons.to_le_bytes()[..3]
            .iter()
            .copied()
            .chain(axes)
            .collect()
    };
    let reports = [
        report(0, [1024; 8]),
        report(0x0080_8001, [0, 2047, 100, 200, 300, 400, 500, 600]),
        report(0x0001_0002, [2047, 0, 900, 800, 700, 600, 500, 400]),
    ];
    // A radio says that it is a gamepad. An old one has two sliders.
    let mut old = STICK.to_vec();
    old[3] = 0x05;
    let radio = compare(Linux::new(), RADIO, &old, &reports);
    assert_eq!((radio.kind, radio.hidden_axes), (JoystickKind::Radio, 0));
    assert_eq!(radio.id, "1209:4f54:00_1:Made-up_joystick");
    // The next time, it is the same.
    assert_eq!(compare(Linux::new(), RADIO, &old, &reports), radio);
    let folder = tempfile::tempdir().unwrap();
    let same = compare(limited(folder.path()), RADIO, &old, &reports);
    assert_eq!((&same.id, same.hidden_axes), (&radio.id, 1));
}

#[test]
#[ignore = "needs the kernel's uhid module and permission to use it"]
fn the_kernel_reads_other_joysticks_as_we_do() {
    // The second slider becomes a dial, as new radios have it.
    let slider = STICK
        .windows(2)
        .rposition(|pair| pair == [0x09, 0x36])
        .unwrap();
    let mut stick = STICK.to_vec();
    stick[slider + 1] = 0x37;
    let mut report = vec![0b1000_0001, 0, 0x80];
    report.extend(
        [0_u16, 300, 600, 900, 1200, 1500, 1800, 2047]
            .map(u16::to_le_bytes)
            .concat(),
    );
    let folder = tempfile::tempdir().unwrap();
    let joystick = compare(limited(folder.path()), (0x1234, 1), &stick, &[report]);
    assert_eq!(
        (joystick.kind, joystick.hidden_axes),
        (JoystickKind::Other, 0)
    );

    // Two joysticks in one device, which the kernel makes one.
    let twin = |number: u8| [&[number, 0x10, 0, number][..], &[number; 16]].concat();
    let both = compare(Linux::new(), (0x1234, 4), &twins(), &[twin(1), twin(2)]);
    assert_eq!((both.axes.len(), both.buttons.len()), (16, 48));
    // Two gamepads, too.
    let mut pads = twins();
    let second = pads.len() / 2;
    (pads[3], pads[second + 3]) = (0x05, 0x05);
    let both = compare(Linux::new(), (0x1234, 5), &pads, &[twin(1), twin(2)]);
    assert_eq!((both.axes.len(), both.buttons.len()), (16, 48));
    assert_eq!(both.kind, JoystickKind::Gamepad);

    // 80 buttons and an axis.
    let many = [
        &STICK[..6],
        &[
            0x05, 0x09, 0x19, 1, 0x29, 80, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 80, 0x81, 0x02,
        ],
        &[
            0x05, 0x01, 0x09, 0x30, 0x26, 0xFF, 0, 0x75, 8, 0x95, 1, 0x81, 0x02, 0xC0,
        ],
    ];
    let reports = [1, 0x80].map(|bits| [&[bits; 10][..], &[200]].concat());
    let panel = compare(Linux::new(), (0x1234, 3), &many.concat(), &reports);
    assert_eq!(panel.buttons.len(), 80);

    let hats = (0..=8).map(|hat| vec![7, hat, 0x81, 0x7F, 9 * hat, hat % 4]);
    let hats: Vec<_> = hats.collect();
    let pad = compare(Linux::new(), (0x1234, 2), PAD, &hats);
    assert_eq!(pad.kind, JoystickKind::Gamepad);
}

#[test]
#[ignore = "needs the kernel's uhid module and permission to use it"]
fn the_permission_can_come_a_moment_later() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let _made_up = MadeUp::plug_in(RADIO.0, RADIO.1, STICK);
    let mut linux = Linux::new();
    let descriptions = linux.descriptions.clone();
    let device = wait_for("joystick", || {
        let mut devices = linux.devices().into_iter();
        devices.find(|device| {
            let name = read_to_string(descriptions.join(device).join("device/name"));
            name.is_ok_and(|name| name.trim() == "Made-up joystick")
        })
    });
    sleep(PAUSE);
    let is_refused = |linux: &mut Linux| matches!(linux.open(&device), Opened::Refused(_));
    let hidden_axes = |linux: &mut Linux| match linux.open(&device) {
        Opened::Joystick(joystick, _) => Some(joystick.hidden_axes),
        _ => None,
    };
    assert_eq!(hidden_axes(&mut linux), Some(0));

    // Without permission for anything at first, then without that for all axes.
    let folder = tempfile::tempdir().unwrap();
    linux.devices = folder.path().join("missing");
    linux.tried.clear();
    assert!(is_refused(&mut linux));
    linux.devices = limited(folder.path()).devices;
    assert_eq!(hidden_axes(&mut linux), Some(1));

    // Only without that for all axes.
    linux.tried.clear();
    assert!(is_refused(&mut linux));
    assert_eq!(hidden_axes(&mut linux), Some(1));
}
