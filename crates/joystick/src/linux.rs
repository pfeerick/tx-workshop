// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use evdev::raw_stream::RawDevice;
use evdev::{AbsInfo, AbsoluteAxisCode, KeyCode, PropType};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::joystick::{
    Axis, AxisKind, Button, Direction, Identity, Joystick, JoystickKind, State, number_axes,
    position,
};
use crate::layout::Layout;
use crate::watch::{Opened, Reader, Refused, System};

/// The kernel's input devices. What they can do is public, so that only
/// joysticks are ever opened, never a keyboard.
#[derive(Clone)]
pub(crate) struct Linux {
    /// `/sys/class/input`
    pub(crate) descriptions: PathBuf,
    /// `/dev`
    pub(crate) devices: PathBuf,
    /// The joysticks that were opened before, or refused.
    pub(crate) tried: BTreeSet<String>,
}

impl Linux {
    pub(crate) fn new() -> Self {
        Self {
            descriptions: "/sys/class/input".into(),
            devices: "/dev".into(),
            tried: BTreeSet::new(),
        }
    }
}

/// `event5` of `../../devices/…/input/input142/event5`. The number of the folder
/// is new each time that something is plugged in.
fn event(device: &str) -> &str {
    device.rsplit('/').next().unwrap_or(device)
}

impl System for Linux {
    type Reader = Box<dyn Reader>;

    fn devices(&mut self) -> Vec<String> {
        let mut devices = Vec::new();
        for entry in fs::read_dir(&self.descriptions).into_iter().flatten() {
            let Ok(target) = entry.and_then(|entry| fs::read_link(entry.path())) else {
                continue;
            };
            if let Some(device) = target
                .to_str()
                .filter(|device| event(device).starts_with("event"))
            {
                devices.push(device.to_owned());
            }
        }
        // In the order in which they came, as good as it goes.
        devices.sort_by_key(|device| (event(device).len(), event(device).to_owned()));
        devices
    }

    fn open(&mut self, device: &str) -> Opened<Box<dyn Reader>> {
        let event = event(device);
        let description = self.descriptions.join(event).join("device");
        let text = |file: &str| fs::read_to_string(description.join(file)).unwrap_or_default();
        if !describes_joystick(&description) {
            return Opened::Other;
        }
        let is_first_try = self.tried.insert(device.to_owned());
        let (mut joystick, events) = match Events::open(&self.devices.join("input").join(event)) {
            Ok(opened) => opened,
            Err(error) => {
                return Opened::Refused(Refused {
                    // The same name as if it could be read.
                    name: text("name").trim().trim_start_matches("OpenTX ").to_owned(),
                    reason: error.to_string(),
                });
            }
        };
        if joystick.axes.is_empty() && joystick.buttons.is_empty() {
            return Opened::Other;
        }
        let hid = description.join("device");
        let layout = fs::read(hid.join("report_descriptor")).ok();
        let Some(layout) = layout.and_then(|description| Layout::read(&description, false)) else {
            return Opened::Joystick(joystick, Box::new(events));
        };
        name_as_described(&mut joystick.axes, &layout.axes);
        if layout.joysticks > 1 {
            // For some adapters, the kernel has a device for each joystick, but
            // there is only one description for all.
            let inputs = fs::read_dir(hid.join("input")).into_iter().flatten();
            let joysticks = inputs.flatten().map(|input| input.path());
            if joysticks.filter(|input| describes_joystick(input)).count() > 1 {
                return Opened::Joystick(joystick, Box::new(events));
            }
        }
        let hidden = layout.axes.len().saturating_sub(joystick.axes.len());
        // The kernel knows gamepads better than they describe themselves, but of
        // two in one device it mixes up the buttons.
        let is_lacking = hidden > 0 && joystick.kind != JoystickKind::Gamepad;
        if is_lacking || layout.joysticks > 1 {
            match Reports::open(&hid, &self.devices, &layout) {
                Ok(reports) => {
                    joystick.axes = layout.axes;
                    joystick.buttons = layout.buttons;
                    return Opened::Joystick(joystick, Box::new(reports));
                }
                // The permission can come a moment later than for the events.
                Err(error) if is_first_try => {
                    return Opened::Refused(Refused {
                        name: joystick.name,
                        reason: error.to_string(),
                    });
                }
                Err(_) => joystick.hidden_axes = hidden,
            }
        }
        Opened::Joystick(joystick, Box::new(events))
    }
}

/// The kernel has the same number for a slider and a throttle, for example. This
/// gives the axes the names that they have on other systems.
fn name_as_described(axes: &mut [Axis], described: &[Axis]) {
    let has = |kind| described.iter().any(|axis| axis.kind == kind);
    for axis in axes {
        let other = match axis.kind {
            AxisKind::Throttle => AxisKind::Slider,
            AxisKind::Rudder => AxisKind::Dial,
            AxisKind::Wheel => AxisKind::Steering,
            _ => continue,
        };
        if !has(axis.kind) && has(other) {
            axis.kind = other;
        }
    }
}

/// Whether the kernel tells in this folder about a joystick.
fn describes_joystick(description: &Path) -> bool {
    let bits = |file: &str| {
        let text = fs::read_to_string(description.join(file));
        numbers_of_bits(&text.unwrap_or_default())
    };
    let (keys, axes) = (bits("capabilities/key"), bits("capabilities/abs"));
    is_joystick(&keys, &axes, &bits("properties"))
}

/// Which bits are set in a list of numbers as the kernel writes it: in words of
/// 64 bits, the highest first.
fn numbers_of_bits(text: &str) -> BTreeSet<u16> {
    let mut numbers = BTreeSet::new();
    for (place, word) in (0_u16..32).zip(text.split_whitespace().rev()) {
        let word = u64::from_str_radix(word, 16).unwrap_or(0);
        numbers.extend(
            (0..64)
                .filter(|bit| word >> bit & 1 == 1)
                .map(|bit| place * 64 + bit),
        );
    }
    numbers
}

const TRIGGER: u16 = KeyCode::BTN_TRIGGER.0;
const SOUTH: u16 = KeyCode::BTN_SOUTH.0;
const MORE_BUTTONS: u16 = KeyCode::BTN_TRIGGER_HAPPY1.0;
/// The kernel counts on after the last button that has a name.
const LAST_KEY: u16 = 0x2FF;
const FIRST_HAT: u16 = AbsoluteAxisCode::ABS_HAT0X.0;
const LAST_HAT: u16 = AbsoluteAxisCode::ABS_HAT3Y.0;

/// Sticks, sliders, wheels and pedals. What else has a position is for touch
/// screens, tablets and such.
const LAST_AXIS: u16 = AbsoluteAxisCode::ABS_BRAKE.0;

/// The number of a button of a joystick or gamepad.
fn button_number(key: u16) -> Option<u16> {
    match key {
        TRIGGER..SOUTH => Some(key - TRIGGER + 1),
        SOUTH..=0x13F => Some(key - SOUTH + 1),
        // From the 17th on.
        MORE_BUTTONS..=LAST_KEY => Some(key - MORE_BUTTONS + 17),
        _ => None,
    }
}

fn is_joystick(keys: &BTreeSet<u16>, axes: &BTreeSet<u16>, properties: &BTreeSet<u16>) -> bool {
    // Touch pads, touch screens and drawing tablets, also those of gamepads.
    let mut touch = KeyCode::BTN_TOOL_PEN.0..=KeyCode::BTN_TOOL_QUADTAP.0;
    let is_touch = touch.any(|key| keys.contains(&key));
    // Some keyboards say that they have every button there is.
    let is_keyboard = keys.contains(&KeyCode::KEY_SPACE.0);
    let is_motion_sensor = properties.contains(&PropType::ACCELEROMETER.0);
    if is_touch || is_keyboard || is_motion_sensor {
        return false;
    }
    let axes = axes.iter().filter(|axis| **axis <= LAST_AXIS).count();
    let has_buttons = keys.iter().any(|key| button_number(*key).is_some());
    axes >= 3 || (axes >= 1 && has_buttons)
}

fn axis_kind(axis: u16) -> AxisKind {
    match AbsoluteAxisCode(axis) {
        AbsoluteAxisCode::ABS_X => AxisKind::X,
        AbsoluteAxisCode::ABS_Y => AxisKind::Y,
        AbsoluteAxisCode::ABS_Z => AxisKind::Z,
        AbsoluteAxisCode::ABS_RX => AxisKind::RotationX,
        AbsoluteAxisCode::ABS_RY => AxisKind::RotationY,
        AbsoluteAxisCode::ABS_RZ => AxisKind::RotationZ,
        AbsoluteAxisCode::ABS_THROTTLE => AxisKind::Throttle,
        AbsoluteAxisCode::ABS_RUDDER => AxisKind::Rudder,
        AbsoluteAxisCode::ABS_WHEEL => AxisKind::Wheel,
        AbsoluteAxisCode::ABS_GAS => AxisKind::Accelerator,
        AbsoluteAxisCode::ABS_BRAKE => AxisKind::Brake,
        _ => AxisKind::Other(axis),
    }
}

/// How to work out the state of a joystick from the kernel's numbers.
#[derive(Debug, Default, PartialEq)]
struct Codes {
    axes: Vec<(u16, Range)>,
    keys: Vec<u16>,
    /// The axis of a hat, and whether this is the direction above its middle.
    /// Four for each hat.
    hats: Vec<(u16, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Range {
    lowest: i32,
    highest: i32,
}

impl Codes {
    /// Also gives what the joystick has.
    fn new(
        ranges: impl IntoIterator<Item = (u16, Range)>,
        keys: impl IntoIterator<Item = u16>,
    ) -> (Self, Vec<AxisKind>, Vec<Button>) {
        let mut codes = Self::default();
        let (mut kinds, mut buttons, mut hats) = (Vec::new(), Vec::new(), Vec::new());
        for (axis, range) in ranges {
            match axis {
                FIRST_HAT..=LAST_HAT if (range.lowest, range.highest) == (-1, 1) => {
                    let number = axis - FIRST_HAT;
                    let directions = match number % 2 {
                        0 => [Direction::Left, Direction::Right],
                        _ => [Direction::Up, Direction::Down],
                    };
                    for (direction, is_above) in directions.into_iter().zip([false, true]) {
                        hats.push(Button::Hat((number / 2) as u8, direction));
                        codes.hats.push((axis, is_above));
                    }
                }
                _ if axis <= LAST_AXIS || (FIRST_HAT..=LAST_HAT).contains(&axis) => {
                    kinds.push(axis_kind(axis));
                    codes.axes.push((axis, range));
                }
                _ => {}
            }
        }
        for key in keys {
            let Some(mut number) = button_number(key) else {
                continue;
            };
            while buttons.contains(&Button::Number(number)) {
                number += 1;
            }
            buttons.push(Button::Number(number));
            codes.keys.push(key);
        }
        buttons.extend(hats);
        (codes, kinds, buttons)
    }

    fn state(&self, value: impl Fn(u16) -> i32, is_down: impl Fn(u16) -> bool) -> State {
        let axes = self.axes.iter().map(|(axis, range)| {
            let ends = [range.lowest, range.highest].map(i64::from);
            position(value(*axis).into(), ends[0], ends[1])
        });
        let keys = self.keys.iter().map(|key| is_down(*key));
        let hats = self.hats.iter().map(|(axis, is_above)| match is_above {
            true => value(*axis) > 0,
            false => value(*axis) < 0,
        });
        State {
            axes: axes.collect(),
            buttons: keys.chain(hats).collect(),
        }
    }
}

/// What a joystick says.
pub(crate) struct Events {
    device: RawDevice,
    codes: Codes,
    is_new: bool,
    has_heard: bool,
}

impl Events {
    fn open(path: &Path) -> io::Result<(Joystick, Self)> {
        let device = RawDevice::open(path)?;
        let mut ranges = Vec::new();
        if device.supported_absolute_axes().is_some() {
            let range = |info: AbsInfo| Range {
                lowest: info.minimum(),
                highest: info.maximum(),
            };
            let axes = device.get_absinfo()?;
            ranges.extend(axes.map(|(axis, info)| (axis.0, range(info))));
        }
        let keys: Vec<u16> = (device.supported_keys().into_iter())
            .flat_map(|keys| keys.iter().map(|key| key.0))
            .collect();
        let has = |keys_of_a_type: std::ops::Range<u16>| {
            keys.iter().any(|key| keys_of_a_type.contains(key))
        };
        let id = device.input_id();
        let identity = Identity {
            vendor: id.vendor(),
            product: id.product(),
            serial: device.unique_name(),
            name: device.name(),
            is_gamepad: has(SOUTH..0x140) && !has(TRIGGER..SOUTH),
        };
        let (codes, kinds, buttons) = Codes::new(ranges, keys.iter().copied());
        let joystick = Joystick::new(&identity, number_axes(kinds), buttons);
        let events = Self {
            device,
            codes,
            is_new: true,
            has_heard: false,
        };
        Ok((joystick, events))
    }

    /// Where everything is now, as the kernel knows it. The events alone don't
    /// tell: the first ones leave out what hasn't moved yet, and the kernel drops
    /// some when many come at once.
    ///
    /// `None` until the kernel has heard from the joystick, because everything is 0
    /// then, which can be the end of an axis.
    fn state(&self) -> io::Result<Option<State>> {
        let values: Vec<_> = match self.device.supported_absolute_axes() {
            Some(_) => self.device.get_absinfo()?.collect(),
            None => Vec::new(),
        };
        let keys = self.device.get_key_state()?;
        let has_moved = values.iter().any(|(_, info)| info.value() != 0);
        if !has_moved && keys.iter().next().is_none() && !self.has_heard {
            return Ok(None);
        }
        let value = |code: u16| {
            let mut values = values.iter();
            let value = values.find(|(axis, _)| axis.0 == code);
            value.map_or(0, |(_, info)| info.value())
        };
        let is_down = |key| keys.contains(KeyCode(key));
        Ok(Some(self.codes.state(value, is_down)))
    }
}

impl Reader for Events {
    fn read(&mut self, wait: Duration) -> io::Result<Option<State>> {
        if std::mem::take(&mut self.is_new) {
            return self.state();
        }
        if !wait_for_news(&self.device, wait)? {
            return Ok(None);
        }
        // This doesn't wait, because there are some.
        self.device.fetch_events()?.for_each(drop);
        self.has_heard = true;
        self.state()
    }
}

fn wait_for_news(device: impl AsFd, wait: Duration) -> io::Result<bool> {
    let wait = Timespec::try_from(wait).ok();
    match poll(&mut [PollFd::new(&device, PollFlags::IN)], wait.as_ref()) {
        Ok(count) => Ok(count > 0),
        Err(rustix::io::Errno::INTR) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// What a joystick says, before the kernel leaves anything out. Of several axes of
/// the same kind, which a radio can have, the kernel only passes on the first. Most
/// systems let only the administrator read this.
struct Reports {
    file: File,
    layout: Layout,
    state: State,
}

impl Reports {
    fn open(hid: &Path, devices: &Path, layout: &Layout) -> io::Result<Self> {
        let mut names = fs::read_dir(hid.join("hidraw"))?;
        let name = names.next().ok_or(io::ErrorKind::NotFound)??;
        Ok(Self {
            file: File::open(devices.join(name.file_name()))?,
            layout: layout.clone(),
            state: State::at_rest(layout.axes.len(), layout.buttons.len()),
        })
    }
}

impl Reader for Reports {
    fn read(&mut self, wait: Duration) -> io::Result<Option<State>> {
        if !wait_for_news(&self.file, wait)? {
            return Ok(None);
        }
        let mut report = [0; 4096];
        let length = self.file.read(&mut report)?;
        if length == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let is_known = self.layout.update(&report[..length], &mut self.state);
        Ok(is_known.then(|| self.state.clone()))
    }
}

#[cfg(test)]
mod tests {
    use std::fs::create_dir_all;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use super::*;

    fn bits(numbers: impl IntoIterator<Item = u16>) -> BTreeSet<u16> {
        numbers.into_iter().collect()
    }

    #[test]
    fn reads_what_a_device_can_do() {
        assert_eq!(numbers_of_bits("3003f\n"), bits([0, 1, 2, 3, 4, 5, 16, 17]));
        // Three words of 64 bits: the last is the lowest.
        assert_eq!(
            numbers_of_bits("1 0 8000000000000001\n"),
            bits([0, 63, 128])
        );
        assert_eq!(numbers_of_bits("0\n"), bits([]));
        assert_eq!(numbers_of_bits("no 2"), bits([1]));
        assert_eq!(numbers_of_bits(&"1 ".repeat(40)).len(), 32);
    }

    #[test]
    fn tells_joysticks_from_everything_else() {
        let none = bits([]);
        let gamepad = bits(SOUTH..SOUTH + 15);
        assert!(is_joystick(
            &gamepad,
            &bits([0, 1, 2, 3, 4, 5, 16, 17]),
            &none
        ));
        assert!(is_joystick(&bits([TRIGGER]), &bits([0]), &none));
        // Pedals have no buttons.
        assert!(is_joystick(&none, &bits([0, 1, 5]), &none));

        // A gamepad's motion sensor and touch pad.
        assert!(!is_joystick(&none, &bits(0..6), &bits([6])));
        assert!(!is_joystick(
            &bits([0x110, 0x145, 0x14A]),
            &bits([0, 1, 47, 53, 54]),
            &none
        ));
        // A drawing tablet, a keyboard with a volume wheel, one that has it all, a
        // virtual mouse and buttons without a stick.
        assert!(!is_joystick(
            &bits([0x130, 0x140, 0x14B]),
            &bits(0..9),
            &none
        ));
        assert!(!is_joystick(&bits(1..200), &bits([0x20]), &none));
        assert!(!is_joystick(&bits(1..700), &bits(0..64), &none));
        assert!(!is_joystick(&bits([0x110, 0x111]), &bits([0, 1]), &none));
        assert!(!is_joystick(&gamepad, &none, &none));
    }

    const RADIO: Range = Range {
        lowest: 0,
        highest: 2047,
    };
    const HAT: Range = Range {
        lowest: -1,
        highest: 1,
    };

    #[test]
    fn works_out_axes_buttons_and_hats() {
        let ranges = [
            (0, RADIO),
            (6, RADIO),
            (16, HAT),
            (17, HAT),
            (18, RADIO),
            (40, RADIO),
        ];
        let keys = [28, TRIGGER, TRIGGER + 15, MORE_BUTTONS, LAST_KEY];
        let (codes, kinds, buttons) = Codes::new(ranges, keys);
        assert_eq!(
            kinds,
            [AxisKind::X, AxisKind::Throttle, AxisKind::Other(18)]
        );
        let hat = [
            Direction::Left,
            Direction::Right,
            Direction::Up,
            Direction::Down,
        ];
        let numbers = [1, 16, 17, 80].map(Button::Number).into_iter();
        let expected: Vec<_> = numbers.chain(hat.map(|way| Button::Hat(0, way))).collect();
        assert_eq!(buttons, expected);

        let value = |axis| {
            [(0, 2047), (6, 1024), (16, -1), (17, 1)]
                .into_iter()
                .find_map(|(other, value)| (axis == other).then_some(value))
                .unwrap_or(0)
        };
        let state = codes.state(value, |key| key == LAST_KEY);
        assert_eq!(state.axes, [1024, 0, -1024]);
        let pressed = [false, false, false, true, true, false, false, true];
        assert_eq!(state.buttons, pressed);
    }

    #[test]
    fn no_two_buttons_have_the_same_number() {
        let (_, _, buttons) = Codes::new([], [TRIGGER, TRIGGER + 2, SOUTH, SOUTH + 1]);
        assert_eq!(buttons, [1, 3, 2, 4].map(Button::Number));
    }

    #[test]
    fn axes_have_the_same_names_as_on_other_systems() {
        let kinds = [AxisKind::X, AxisKind::Throttle, AxisKind::Rudder];
        let mut axes = number_axes(kinds);
        name_as_described(
            &mut axes,
            &number_axes([AxisKind::Slider, AxisKind::Slider]),
        );
        assert_eq!(axes[1].kind, AxisKind::Slider);
        name_as_described(&mut axes, &number_axes([AxisKind::Dial, AxisKind::Rudder]));
        assert_eq!(axes[2].kind, AxisKind::Rudder);
    }

    /// What the kernel tells about an input device, for one that can't be opened.
    fn describe(folder: &Path, number: u16, keys: &str, axes: &str) {
        let device = folder.join(format!("devices/input/input{number}"));
        let event = device.join(format!("event{number}"));
        create_dir_all(device.join("capabilities")).unwrap();
        create_dir_all(&event).unwrap();
        fs::write(device.join("name"), format!("Device {number}\n")).unwrap();
        fs::write(device.join("properties"), "0\n").unwrap();
        fs::write(device.join("capabilities/key"), keys).unwrap();
        fs::write(device.join("capabilities/abs"), axes).unwrap();
        symlink("..", event.join("device")).unwrap();
        let link = folder.join(format!("class/event{number}"));
        create_dir_all(folder.join("class")).unwrap();
        let target = format!("../devices/input/input{number}/event{number}");
        symlink(target, link).unwrap();
    }

    #[test]
    fn opens_only_joysticks() {
        let folder = tempfile::tempdir().unwrap();
        // BTN_SOUTH and six axes, then a keyboard, then a joystick's one stick.
        describe(folder.path(), 9, "1000000000000 0 0 0 0", "3f");
        describe(folder.path(), 10, "fffffffffffffffe", "0");
        describe(folder.path(), 2, "100000000 0 0 0 0", "3");
        let mut linux = Linux {
            descriptions: folder.path().join("class"),
            devices: folder.path().join("missing"),
            ..Linux::new()
        };
        let devices = linux.devices();
        let events: Vec<_> = devices.iter().map(|device| event(device)).collect();
        assert_eq!(events, ["event2", "event9", "event10"]);
        let mut names = Vec::new();
        for device in &devices {
            if let Opened::Refused(refused) = linux.open(device) {
                names.push(refused.name);
            }
        }
        assert_eq!(names, ["Device 2", "Device 9"]);
    }
}
