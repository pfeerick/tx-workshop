// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads a USB device's own description of its reports (a HID report descriptor),
//! and finds the axes and buttons in the reports. Written from the USB standard
//! "Device Class Definition for Human Interface Devices" 1.11 and its "HID Usage
//! Tables".
//!
//! This keeps axes apart that are of the same kind, which a connected radio can
//! have, and which the systems' own joystick functions mix up.

use crate::joystick::{Axis, AxisKind, Button, Direction, State, number_axes, position};

/// Pages of the usage tables.
const DESKTOP: u32 = 0x01;
const SIMULATION: u32 = 0x02;
const BUTTONS: u32 = 0x09;

/// The usages of a joystick, a gamepad and a controller with many axes.
const JOYSTICK: u32 = 0x04;
const GAMEPAD: u32 = 0x05;
const MULTI_AXIS: u32 = 0x08;
const HAT: u32 = 0x39;

/// More than a report can have in practice, so that a damaged description can't
/// use up the computer's memory.
const MOST_BITS: u64 = 8 * 4096;
const MOST_CONTROLS: usize = 256;

/// Whether these numbers of a device mean a joystick or something like it.
pub(crate) fn is_joystick(page: u16, usage: u16) -> bool {
    let kinds = [JOYSTICK, GAMEPAD, MULTI_AXIS];
    u32::from(page) == DESKTOP && kinds.contains(&u32::from(usage))
}

#[cfg(any(windows, target_os = "macos", test))]
pub(crate) fn is_gamepad(page: u16, usage: u16) -> bool {
    (u32::from(page), u32::from(usage)) == (DESKTOP, GAMEPAD)
}

/// Where the axes and buttons are in a device's reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    pub axes: Vec<Axis>,
    pub buttons: Vec<Button>,
    fields: Vec<Field>,
    /// Each report starts with its number.
    has_numbers: bool,
    /// How many joysticks the device is. An adapter can be several.
    pub joysticks: usize,
    /// How many bits a report without a number has, for a description that hidapi
    /// rebuilt. That lacks the filling at the start of a report.
    rebuilt_bits: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Field {
    report: u8,
    /// Its first bit, after the report's number.
    start: usize,
    bits: u32,
    lowest: i64,
    highest: i64,
    control: Control,
}

/// What a field moves, by its place in the lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Axis(usize),
    Button(usize),
    /// The first of the four buttons of a hat.
    Hat(usize),
}

/// The settings that hold until they are changed.
#[derive(Clone, Default)]
struct Global {
    page: u32,
    lowest: i64,
    /// As it is written, and as a number without a sign.
    highest: (i64, i64),
    size: u32,
    count: u32,
    report: u8,
    is_rebuilt: bool,
}

/// The settings that hold for one main item.
#[derive(Default)]
struct Local {
    /// From and to, each with its page above it if it has its own.
    usages: Vec<(u32, u32)>,
    first: Option<u32>,
}

impl Local {
    /// The usage of a field. The last one also counts for the fields after it.
    fn usage(&self, index: u32, page: u32) -> Option<(u32, u32)> {
        let mut left = index;
        let mut found = None;
        for (first, last) in &self.usages {
            let length = last.saturating_sub(*first);
            found = Some(first + left.min(length));
            if left <= length {
                break;
            }
            left -= length + 1;
        }
        let usage = found?;
        let own_page = usage >> 16;
        Some((if own_page == 0 { page } else { own_page }, usage & 0xFFFF))
    }
}

impl Layout {
    /// `None` if the device doesn't describe a joystick with any controls.
    ///
    /// Windows doesn't give the device's own description, but one that hidapi
    /// rebuilt from what Windows tells: `is_rebuilt`.
    pub(crate) fn read(description: &[u8], is_rebuilt: bool) -> Option<Self> {
        let mut global = Global {
            is_rebuilt,
            ..Global::default()
        };
        let mut saved = Vec::new();
        let mut local = Local::default();
        // For each open collection, whether it belongs to a joystick.
        let mut collections = Vec::new();
        // How many bits each report has so far.
        let mut lengths = [0_u64; 256];
        let mut has_numbers = false;
        let mut kinds = Vec::new();
        let mut buttons: Vec<Button> = Vec::new();
        let mut fields: Vec<Field> = Vec::new();
        let mut joysticks = 0;
        // The last button of the joysticks before this one.
        let mut buttons_before = 0;

        let mut rest = description;
        while let Some((&prefix, after)) = rest.split_first() {
            if prefix == 0xFE {
                // A long item, which nothing uses.
                let length = 2 + usize::from(*after.first()?);
                rest = after.get(length..)?;
                continue;
            }
            let length = [0, 1, 2, 4][usize::from(prefix & 3)];
            let data = after.get(..length)?;
            rest = &after[length..];
            let mut bytes = [0; 4];
            bytes[..length].copy_from_slice(data);
            let plain = u32::from_le_bytes(bytes);
            let signed = match length {
                1 => i64::from(bytes[0] as i8),
                2 => i64::from(plain as u16 as i16),
                _ => i64::from(plain as i32),
            };
            match prefix & 0xFC {
                0x04 => global.page = plain,
                0x14 => global.lowest = signed,
                0x24 => global.highest = (signed, i64::from(plain)),
                0x74 => global.size = plain,
                0x94 => global.count = plain,
                0x84 => {
                    global.report = plain as u8;
                    has_numbers = true;
                }
                0xA4 => saved.push(global.clone()),
                0xB4 => global = saved.pop()?,

                0x08 => local.usages.push((plain, plain)),
                0x18 => local.first = Some(plain),
                0x28 => {
                    let first = local.first.take().unwrap_or(plain);
                    local.usages.push((first, plain));
                }

                // A collection.
                0xA0 => {
                    let (page, usage) = local.usage(0, global.page).unwrap_or_default();
                    let is_joystick = is_joystick(page as u16, usage as u16);
                    let inside = collections.last() == Some(&true);
                    if is_joystick && !inside {
                        joysticks += 1;
                        let numbers = buttons.iter().filter_map(|button| match button {
                            Button::Number(number) => Some(*number),
                            Button::Hat(..) => None,
                        });
                        buttons_before = numbers.max().unwrap_or(0);
                    }
                    collections.push(inside || is_joystick);
                }
                0xC0 => {
                    collections.pop();
                }
                // Values that the device sends.
                0x80 => {
                    let start = lengths[usize::from(global.report)];
                    let end = start + u64::from(global.size) * u64::from(global.count);
                    if end > MOST_BITS {
                        return None;
                    }
                    lengths[usize::from(global.report)] = end;
                    // Neither filling, nor a list of pressed keys, nor a movement
                    // such as a mouse has.
                    let is_position = plain & 7 == 2;
                    let is_joystick = collections.last() == Some(&true);
                    let has_room = (1..=32).contains(&global.size);
                    for index in 0..global.count {
                        if !is_position || !is_joystick || !has_room {
                            break;
                        }
                        let Some((page, usage)) = local.usage(index, global.page) else {
                            break;
                        };
                        if kinds.len() + buttons.len() >= MOST_CONTROLS {
                            return None;
                        }
                        let control = if (page, usage) == (DESKTOP, HAT) {
                            let hat = buttons
                                .iter()
                                .filter(|b| matches!(b, Button::Hat(_, Direction::Up)))
                                .count();
                            let all = Direction::ALL;
                            buttons.extend(all.map(|way| Button::Hat(hat as u8, way)));
                            Control::Hat(buttons.len() - all.len())
                        } else if page == BUTTONS && usage != 0 {
                            let button = Button::Number(buttons_before.checked_add(usage as u16)?);
                            // Two reports can have the same buttons.
                            let known = buttons.iter().position(|other| *other == button);
                            let control = Control::Button(known.unwrap_or_else(|| {
                                buttons.push(button);
                                buttons.len() - 1
                            }));
                            // In the same report, the rest of a list that is longer
                            // than its buttons counts as the last one again.
                            let is_rest = |field: &Field| {
                                (field.report, field.control) == (global.report, control)
                            };
                            if fields.iter().any(is_rest) {
                                continue;
                            }
                            control
                        } else if let Some(kind) = axis(page, usage).filter(|_| global.size > 1) {
                            kinds.push(kind);
                            Control::Axis(kinds.len() - 1)
                        } else {
                            continue;
                        };
                        let (lowest, highest) = global.range();
                        fields.push(Field {
                            report: global.report,
                            start: start as usize + (index * global.size) as usize,
                            bits: global.size,
                            lowest,
                            highest,
                            control,
                        });
                    }
                }
                _ => {}
            }
            // A main item ends what was only for it.
            if prefix & 0x0C == 0 {
                local = Local::default();
            }
        }
        (!fields.is_empty()).then(|| Self {
            axes: number_axes(kinds),
            buttons,
            fields,
            has_numbers,
            joysticks,
            rebuilt_bits: (is_rebuilt && !has_numbers).then_some(lengths[0]),
        })
    }

    /// Makes up for the filling that a rebuilt description lacks, now that the
    /// length of a report is known.
    #[cfg(any(windows, target_os = "macos", test))]
    pub(crate) fn fit(&mut self, length: usize) {
        if let Some(bits) = &mut self.rebuilt_bits {
            let missing = (length as u64 * 8).saturating_sub(*bits);
            *bits += missing;
            for field in &mut self.fields {
                field.start += missing as usize;
            }
        }
    }

    /// Puts what a report says into `state`. Returns whether it said anything
    /// about the joystick.
    pub(crate) fn update(&self, report: &[u8], state: &mut State) -> bool {
        let (number, report) = match report.split_first() {
            Some((number, rest)) if self.has_numbers => (*number, rest),
            _ => (0, report),
        };
        let mut has_any = false;
        for field in self.fields.iter().filter(|field| field.report == number) {
            let Some(value) = field.value(report) else {
                continue;
            };
            has_any = true;
            match field.control {
                Control::Axis(axis) => {
                    state.axes[axis] = position(value, field.lowest, field.highest);
                }
                Control::Button(button) => state.buttons[button] = value != 0,
                Control::Hat(first) => {
                    let places = field.highest - field.lowest + 1;
                    // Anything else means that nobody touches it.
                    let place = (0..places).contains(&(value - field.lowest));
                    let place = place.then(|| (value - field.lowest) * 8 / places);
                    let pressed = pressed_directions(place);
                    state.buttons[first..first + 4].copy_from_slice(&pressed);
                }
            }
        }
        has_any
    }
}

impl Global {
    fn range(&self) -> (i64, i64) {
        let highest = match self.highest {
            (signed, _) if self.lowest < 0 => signed,
            // Windows reads 65535 in two bytes as -1, and hidapi writes that in one.
            (signed, _) if self.is_rebuilt => signed & ((1 << self.size) - 1),
            // Many devices write 255 in one byte, which would be -1.
            (_, plain) => plain,
        };
        match self.lowest < highest {
            true => (self.lowest, highest),
            false => (0, (1 << self.size) - 1),
        }
    }
}

impl Field {
    /// `None` if the report is too short.
    fn value(&self, report: &[u8]) -> Option<i64> {
        let last = self.start + self.bits as usize - 1;
        let bytes = report.get(self.start / 8..=last / 8)?;
        // At most 32 bits that start within the first byte, so five bytes.
        let all = (bytes.iter().rev()).fold(0_u64, |all, byte| all << 8 | u64::from(*byte));
        let value = (all >> (self.start % 8) & ((1 << self.bits) - 1)) as i64;
        let is_negative = self.lowest < 0 && value >> (self.bits - 1) == 1;
        Some(value - if is_negative { 1 << self.bits } else { 0 })
    }
}

/// Which directions of a hat are pressed, for one of eight places counted
/// clockwise from the top.
fn pressed_directions(place: Option<i64>) -> [bool; 4] {
    let Some(place) = place else {
        return [false; 4];
    };
    [
        matches!(place, 7 | 0 | 1),
        matches!(place, 1..=3),
        matches!(place, 3..=5),
        matches!(place, 5..=7),
    ]
}

fn axis(page: u32, usage: u32) -> Option<AxisKind> {
    Some(match (page, usage) {
        (DESKTOP, 0x30) => AxisKind::X,
        (DESKTOP, 0x31) => AxisKind::Y,
        (DESKTOP, 0x32) => AxisKind::Z,
        (DESKTOP, 0x33) => AxisKind::RotationX,
        (DESKTOP, 0x34) => AxisKind::RotationY,
        (DESKTOP, 0x35) => AxisKind::RotationZ,
        (DESKTOP, 0x36) => AxisKind::Slider,
        (DESKTOP, 0x37) => AxisKind::Dial,
        (DESKTOP, 0x38) => AxisKind::Wheel,
        (SIMULATION, 0xB0) => AxisKind::Aileron,
        (SIMULATION, 0xB8) => AxisKind::Elevator,
        (SIMULATION, 0xBA) => AxisKind::Rudder,
        (SIMULATION, 0xBB) => AxisKind::Throttle,
        (SIMULATION, 0xC4) => AxisKind::Accelerator,
        (SIMULATION, 0xC5) => AxisKind::Brake,
        (SIMULATION, 0xC6) => AxisKind::Clutch,
        (SIMULATION, 0xC8) => AxisKind::Steering,
        (SIMULATION, usage) => AxisKind::Other(usage as u16),
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A joystick made up for these tests: 24 buttons, and then eight axes of 11
    /// bits in two bytes each, of which the last two are of the same kind.
    pub(crate) const STICK: &[u8] = &[
        0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, // a joystick
        0xA1, 0x00, //
        0x05, 0x09, 0x19, 0x01, 0x29, 0x18, // buttons 1 to 24
        0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x18, 0x81, 0x02, //
        0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x33, 0x09, 0x34, //
        0x09, 0x35, 0x09, 0x36, 0x09, 0x36, // X to Z, their rotations, two sliders
        0x26, 0xFF, 0x07, 0x75, 0x10, 0x95, 0x08, 0x81, 0x02, // 0 to 2047
        0xC0, 0xC0,
    ];

    /// A gamepad with numbered reports, made up for these tests: a hat of four
    /// bits, four bits of filling, two signed axes, an axis of the simulation page
    /// and two buttons. Another report and another collection have nothing to do
    /// with it.
    pub(crate) const PAD: &[u8] = &[
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x07, //
        0x09, 0x39, 0x15, 0x00, 0x25, 0x07, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42, //
        0x81, 0x03, //
        0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, //
        0xA4, 0x0B, 0xC4, 0x00, 0x02, 0x00, 0x15, 0x00, 0x25, 0xFF, 0x95, 0x01, 0x81, 0x02, //
        0xB4, 0x05, 0x09, 0x19, 0x01, 0x29, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x02,
        0x81, 0x02, 0x75, 0x06, 0x95, 0x01, 0x81, 0x03, //
        0x85, 0x08, 0x06, 0x00, 0xFF, 0x09, 0x01, 0x75, 0x08, 0x95, 0x04, 0x81, 0x02, //
        0xC0, //
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x09, 0x09, 0x30, 0x81, 0x02, 0xC0,
    ];

    fn names(layout: &Layout) -> Vec<String> {
        layout.axes.iter().map(Axis::to_string).collect()
    }

    #[test]
    fn axes_of_the_same_kind_stay_apart() {
        let layout = Layout::read(STICK, false).unwrap();
        let expected = [
            "X",
            "Y",
            "Z",
            "X rotation",
            "Y rotation",
            "Z rotation",
            "Slider",
            "Slider 2",
        ];
        assert_eq!(names(&layout), expected);
        assert_eq!(layout.buttons.len(), 24);
        assert_eq!(layout.buttons[23], Button::Number(24));

        let mut state = State::at_rest(8, 24);
        let mut report = vec![0b10, 0, 0x80];
        for value in [0_u16, 2047, 1024, 512, 1536, 1024, 0, 2047] {
            report.extend(value.to_le_bytes());
        }
        assert!(layout.update(&report, &mut state));
        assert_eq!(state.axes, [-1024, 1024, 0, -512, 512, 0, -1024, 1024]);
        let pressed: Vec<_> = (0..24).filter(|button| state.buttons[*button]).collect();
        assert_eq!(pressed, [1, 23]);
        // Half a report changes what it has.
        assert!(layout.update(&[0, 0, 0, 0xFF, 0x07], &mut state));
        assert_eq!(state.axes[..2], [1024, 1024]);
        assert!(!state.buttons[1]);
    }

    #[test]
    fn reads_numbered_reports_with_a_hat() {
        let layout = Layout::read(PAD, false).unwrap();
        assert_eq!(names(&layout), ["X", "Y", "Accelerator"]);
        let hat = Direction::ALL.map(|direction| Button::Hat(0, direction));
        let numbers = [Button::Number(1), Button::Number(2)];
        assert_eq!(layout.buttons, [&hat[..], &numbers].concat());

        let mut state = State::at_rest(3, 6);
        assert!(layout.update(&[7, 0x01, 0x81, 0x7F, 255, 0b10], &mut state));
        assert_eq!(state.axes, [-1024, 1024, 1024]);
        // Up and right at once.
        assert_eq!(state.buttons, [true, true, false, false, false, true]);
        assert!(layout.update(&[7, 0x0F, 0, 0, 0, 0], &mut state));
        assert_eq!(state.axes, [0, 0, -1024]);
        assert_eq!(state.buttons, [false; 6]);
        // The other reports, and an empty one.
        for report in [&[8, 1, 2, 3, 4][..], &[9, 1], &[]] {
            let before = state.clone();
            assert!(!layout.update(report, &mut state));
            assert_eq!(state, before);
        }
    }

    #[test]
    fn a_hat_can_have_four_places() {
        let four: Vec<_> = PAD
            .windows(2)
            .position(|pair| pair == [0x25, 0x07])
            .map(|place| {
                let mut pad = PAD.to_vec();
                pad[place + 1] = 0x03;
                pad
            })
            .unwrap();
        let layout = Layout::read(&four, false).unwrap();
        let mut state = State::at_rest(3, 6);
        for (place, direction) in Direction::ALL.into_iter().enumerate() {
            layout.update(&[7, place as u8, 0, 0, 0, 0], &mut state);
            let expected = Direction::ALL.map(|other| other == direction);
            assert_eq!(state.buttons[..4], expected);
        }
        layout.update(&[7, 4, 0, 0, 0, 0], &mut state);
        assert_eq!(state.buttons, [false; 6]);
    }

    #[test]
    fn values_can_start_anywhere_and_be_long() {
        // One bit of filling, and then an axis of 32 bits with a sign.
        let description = [
            &[0x05, 0x01, 0x09, 0x08, 0xA1, 0x01, 0x75, 0x01, 0x95, 0x01][..],
            &[
                0x81, 0x03, 0x09, 0x38, 0x17, 0, 0, 0, 0x80, 0x27, 0xFF, 0xFF, 0xFF, 0x7F,
            ],
            &[0x75, 0x20, 0x81, 0x02, 0xC0],
        ]
        .concat();
        let layout = Layout::read(&description, false).unwrap();
        assert_eq!(names(&layout), ["Wheel"]);
        let mut state = State::at_rest(1, 0);
        for (value, expected) in [(i32::MIN, -1024), (0, 0), (i32::MAX, 1024), (-1, -1)] {
            let report = (u64::from(value as u32) << 1 | 1).to_le_bytes();
            assert!(layout.update(&report[..5], &mut state));
            assert_eq!(state.axes, [expected], "{value}");
            assert!(!layout.update(&report[..4], &mut state));
        }
    }

    #[test]
    fn a_list_can_be_longer_than_its_buttons() {
        // Ten buttons, but sixteen bits.
        let mut stick = STICK.to_vec();
        (stick[13], stick[21]) = (0x0A, 0x10);
        let layout = Layout::read(&stick, false).unwrap();
        assert_eq!(layout.buttons.len(), 10);
        let mut state = State::at_rest(8, 10);
        layout.update(&[0, 0b10], &mut state);
        assert_eq!(state.buttons.iter().position(|is_down| *is_down), Some(9));
        layout.update(&[0, 0b100], &mut state);
        assert_eq!(state.buttons, [false; 10]);
    }

    #[test]
    fn makes_up_for_what_a_rebuilt_description_lacks() {
        // Two axes from 0 to 65535, as hidapi writes them on Windows.
        let start = [0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0x09, 0x30, 0x09, 0x31];
        let axes = [
            0x15, 0x00, 0x25, 0xFF, 0x75, 0x10, 0x95, 0x02, 0x81, 0x02, 0xC0,
        ];
        let mut layout = Layout::read(&[&start[..], &axes].concat(), true).unwrap();
        let mut state = State::at_rest(2, 0);
        layout.fit(4);
        layout.update(&[0, 0x80, 0xFF, 0xFF], &mut state);
        assert_eq!(state.axes, [0, 1024]);

        // The same with a byte of filling at the start, which hidapi leaves out.
        let mut layout = Layout::read(&[&start[..], &axes].concat(), true).unwrap();
        for _ in 0..2 {
            layout.fit(5);
            layout.update(&[0xAA, 0, 0, 0, 0x80], &mut state);
            assert_eq!(state.axes, [-1024, 0]);
        }
        // Devices describe themselves completely.
        let mut layout = Layout::read(STICK, false).unwrap();
        let before = layout.clone();
        layout.fit(64);
        assert_eq!(layout, before);
    }

    #[test]
    fn counts_joysticks() {
        let count = |description: &[u8]| Layout::read(description, false).unwrap().joysticks;
        assert_eq!([STICK, PAD].map(count), [1, 1]);
        assert_eq!(count(&[STICK, STICK].concat()), 2);
    }

    /// One device that is two joysticks, each with a report of its own.
    pub(crate) fn twins() -> Vec<u8> {
        let stick = |number| [&STICK[..6], &[0x85, number], &STICK[6..]].concat();
        [stick(1), stick(2)].concat()
    }

    #[test]
    fn two_joysticks_of_one_device_stay_apart() {
        let layout = Layout::read(&twins(), false).unwrap();
        assert_eq!((layout.axes.len(), layout.buttons.len()), (16, 48));
        assert_eq!(layout.axes[8].to_string(), "X 2");
        assert_eq!(layout.buttons[24], Button::Number(25));
        let mut state = State::at_rest(16, 48);
        layout.update(&[&[1, 1][..], &[0xFF; 18]].concat(), &mut state);
        layout.update(&[&[2, 2][..], &[0; 18]].concat(), &mut state);
        assert_eq!((state.axes[0], state.axes[8]), (1024, -1024));
        assert!(state.buttons[0] && state.buttons[25]);
    }

    #[test]
    fn other_devices_and_damaged_descriptions_are_refused() {
        // A mouse, whose movements aren't positions, and a keyboard.
        for usage in [0x02, 0x06] {
            let mut other = STICK.to_vec();
            other[3] = usage;
            assert_eq!(Layout::read(&other, false), None);
        }
        assert!(is_joystick(1, 4) && is_joystick(1, 5) && is_joystick(1, 8));
        assert!(!is_joystick(1, 2) && !is_joystick(2, 4));
        assert!(is_gamepad(1, 5) && !is_gamepad(1, 4));
        // Cut off anywhere, or with any byte changed, nothing goes wrong.
        let mut state;
        for description in [STICK, PAD] {
            for length in 0..description.len() {
                Layout::read(&description[..length], false);
                for byte in [0x00, 0x7F, 0x97, 0xA1, 0xB4, 0xFE, 0xFF] {
                    let mut damaged = description.to_vec();
                    damaged[length] = byte;
                    if let Some(layout) = Layout::read(&damaged, false) {
                        state = State::at_rest(layout.axes.len(), layout.buttons.len());
                        for report in [[0xFF; 64], [7; 64]] {
                            layout.update(&report, &mut state);
                        }
                    }
                }
            }
        }
        // The buttons of the second joystick can't be counted on from the first.
        let buttons = [0x19, 0x01, 0x29, 0x18];
        let start = (twins().windows(4)).position(|bytes| bytes == buttons);
        let (before, after) = (&twins()[..start.unwrap()], &twins()[start.unwrap() + 4..]);
        let last = [before, &[0x1A, 0xFF, 0xFF, 0x2A, 0xFF, 0xFF], after].concat();
        assert_eq!(Layout::read(&last, false), None);
        // A thousand million fields.
        let huge = [
            &STICK[..6],
            &[0x09, 0x30, 0x75, 0x20, 0x97, 0, 0, 0, 0x40, 0x81, 0x02],
        ];
        assert_eq!(Layout::read(&huge.concat(), false), None);
    }
}
