// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

/// What kind of position an axis reports, by the names in the USB standard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AxisKind {
    X,
    Y,
    Z,
    RotationX,
    RotationY,
    RotationZ,
    Slider,
    Dial,
    Wheel,
    Aileron,
    Elevator,
    Rudder,
    Throttle,
    Accelerator,
    Brake,
    Clutch,
    Steering,
    /// One without a name here, by the system's number for it.
    Other(u16),
}

impl AxisKind {
    /// Each with its name in files and for a person.
    const NAMES: [(AxisKind, &str, &str); 17] = [
        (AxisKind::X, "x", "X"),
        (AxisKind::Y, "y", "Y"),
        (AxisKind::Z, "z", "Z"),
        (AxisKind::RotationX, "rx", "X rotation"),
        (AxisKind::RotationY, "ry", "Y rotation"),
        (AxisKind::RotationZ, "rz", "Z rotation"),
        (AxisKind::Slider, "slider", "Slider"),
        (AxisKind::Dial, "dial", "Dial"),
        (AxisKind::Wheel, "wheel", "Wheel"),
        (AxisKind::Aileron, "aileron", "Aileron"),
        (AxisKind::Elevator, "elevator", "Elevator"),
        (AxisKind::Rudder, "rudder", "Rudder"),
        (AxisKind::Throttle, "throttle", "Throttle"),
        (AxisKind::Accelerator, "accelerator", "Accelerator"),
        (AxisKind::Brake, "brake", "Brake"),
        (AxisKind::Clutch, "clutch", "Clutch"),
        (AxisKind::Steering, "steering", "Steering"),
    ];

    fn names(self) -> Option<(&'static str, &'static str)> {
        let mut names = Self::NAMES.iter();
        names.find_map(|(kind, word, name)| (*kind == self).then_some((*word, *name)))
    }
}

/// One axis of a joystick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Axis {
    pub kind: AxisKind,
    /// A joystick can have several of a kind, counted from 0.
    pub copy: u8,
}

impl Axis {
    /// Its name in a file.
    pub(crate) fn word(self) -> String {
        let kind = match (self.kind, self.kind.names()) {
            (AxisKind::Other(number), _) => format!("other{number}"),
            (_, names) => names.map_or(String::new(), |(word, _)| word.to_owned()),
        };
        format!("{kind}/{}", self.copy)
    }

    pub(crate) fn parse(word: &str) -> Option<Self> {
        let (kind, copy) = word.split_once('/')?;
        let mut names = AxisKind::NAMES.iter();
        let known = names.find_map(|(known, word, _)| (*word == kind).then_some(*known));
        let other = || Some(AxisKind::Other(kind.strip_prefix("other")?.parse().ok()?));
        Some(Self {
            kind: known.or_else(other)?,
            copy: copy.parse().ok()?,
        })
    }
}

/// For a person, such as `Slider 2`.
impl fmt::Display for Axis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.kind, self.kind.names()) {
            (AxisKind::Other(number), _) => write!(f, "Axis {number}")?,
            (_, names) => f.write_str(names.map_or("", |(_, name)| name))?,
        }
        match self.copy {
            0 => Ok(()),
            copy => write!(f, " {}", u16::from(copy) + 1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Direction {
    Up,
    Right,
    Down,
    Left,
}

impl Direction {
    pub(crate) const ALL: [Direction; 4] = [
        Direction::Up,
        Direction::Right,
        Direction::Down,
        Direction::Left,
    ];

    fn name(self) -> &'static str {
        match self {
            Direction::Up => "up",
            Direction::Right => "right",
            Direction::Down => "down",
            Direction::Left => "left",
        }
    }
}

/// One button of a joystick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Button {
    /// Counted from 1, as other programs do.
    Number(u16),
    /// One direction of a hat or direction pad. Hats are counted from 0.
    Hat(u8, Direction),
}

impl Button {
    /// Its name in a file.
    pub(crate) fn word(self) -> String {
        match self {
            Button::Number(number) => number.to_string(),
            Button::Hat(hat, direction) => format!("hat{hat}/{}", direction.name()),
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Self> {
        let Some(hat) = word.strip_prefix("hat") else {
            return Some(Button::Number(word.parse().ok()?));
        };
        let (hat, name) = hat.split_once('/')?;
        let mut directions = Direction::ALL.into_iter();
        let direction = directions.find(|direction| direction.name() == name)?;
        Some(Button::Hat(hat.parse().ok()?, direction))
    }
}

/// For a person, such as `Button 3` or `Hat up`.
impl fmt::Display for Button {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Button::Number(number) => write!(f, "Button {number}"),
            Button::Hat(0, direction) => write!(f, "Hat {}", direction.name()),
            Button::Hat(hat, direction) => {
                write!(f, "Hat {} {}", u16::from(*hat) + 1, direction.name())
            }
        }
    }
}

/// What a joystick is, as far as that says how to use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoystickKind {
    /// A radio that runs EdgeTX, with its USB mode set to joystick. Its axes are
    /// the channels of the model that is selected on it, not its sticks.
    Radio,
    Gamepad,
    Other,
}

/// A connected joystick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joystick {
    /// Stays the same the next time that it is connected, on the same computer.
    /// Two of the same type may swap theirs if they have no serial numbers of their
    /// own, like many radios.
    pub id: String,
    /// The name that it gives itself.
    pub name: String,
    pub kind: JoystickKind,
    pub axes: Vec<Axis>,
    pub buttons: Vec<Button>,
    /// How many more axes it has, which this person may not read. Linux passes on
    /// only one axis of each kind, unless a rule lets the person read all that the
    /// joystick says.
    pub hidden_axes: usize,
}

/// How to tell a joystick from others.
pub(crate) struct Identity<'a> {
    pub vendor: u16,
    pub product: u16,
    pub serial: Option<&'a str>,
    pub name: Option<&'a str>,
    pub is_gamepad: bool,
}

/// The numbers of a radio in joystick mode.
const RADIO: (u16, u16) = (0x1209, 0x4F54);

impl Joystick {
    pub(crate) fn new(identity: &Identity, axes: Vec<Axis>, buttons: Vec<Button>) -> Self {
        let (vendor, product) = (identity.vendor, identity.product);
        let tidy = |text: Option<&str>| -> Option<String> {
            let text: String = text?.chars().filter(|c| !c.is_control()).collect();
            let text = text.trim().to_owned();
            (!text.is_empty()).then_some(text)
        };
        let is_radio = (vendor, product) == RADIO;
        let mut name = tidy(identity.name);
        if is_radio {
            // Linux puts the manufacturer first, which is the same for all radios.
            name = name.map(|name| name.trim_start_matches("OpenTX ").to_owned());
        }
        // All radios have the same numbers, and most the same serial number.
        let type_of_radio = name.clone().filter(|_| is_radio);
        let mut id = format!("{vendor:04x}:{product:04x}");
        for part in [tidy(identity.serial), type_of_radio].into_iter().flatten() {
            // It is one word in files.
            id += &format!(":{}", part.replace(char::is_whitespace, "_"));
        }
        Self {
            name: name.unwrap_or_else(|| format!("Joystick {id}")),
            id,
            kind: match identity.is_gamepad {
                _ if is_radio => JoystickKind::Radio,
                true => JoystickKind::Gamepad,
                false => JoystickKind::Other,
            },
            axes,
            buttons,
            hidden_axes: 0,
        }
    }
}

/// Where the axes and buttons of a joystick are, in the order in which the
/// [`Joystick`] lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// From -1024 to 1024, before the person's own [`Ends`](crate::Ends).
    pub axes: Vec<i16>,
    /// Which buttons are pressed.
    pub buttons: Vec<bool>,
}

impl State {
    pub(crate) fn at_rest(axes: usize, buttons: usize) -> Self {
        Self {
            axes: vec![0; axes],
            buttons: vec![false; buttons],
        }
    }
}

/// Turns a value between two ends into a position from -1024 to 1024. The first
/// value of an uneven range, such as 1024 of 0 to 2047, is exactly in the middle.
pub(crate) fn position(value: i64, lowest: i64, highest: i64) -> i16 {
    let span = highest - lowest;
    if span <= 0 {
        return 0;
    }
    let value = value.clamp(lowest, highest) - lowest;
    (value * 2048 / span - 1024) as i16
}

/// Gives each axis its place among those of its kind.
pub(crate) fn number_axes(kinds: impl IntoIterator<Item = AxisKind>) -> Vec<Axis> {
    let mut axes: Vec<Axis> = Vec::new();
    for kind in kinds {
        let copy = axes.iter().filter(|axis| axis.kind == kind).count() as u8;
        axes.push(Axis { kind, copy });
    }
    axes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_axes_and_buttons_can_be_read_back() {
        let kinds = AxisKind::NAMES.map(|(kind, _, _)| kind);
        for kind in kinds.into_iter().chain([AxisKind::Other(200)]) {
            for copy in [0, 3] {
                let axis = Axis { kind, copy };
                assert_eq!(Axis::parse(&axis.word()), Some(axis));
            }
        }
        for direction in Direction::ALL {
            let button = Button::Hat(1, direction);
            assert_eq!(Button::parse(&button.word()), Some(button));
        }
        assert_eq!(Button::parse("24"), Some(Button::Number(24)));
        for word in ["", "x", "x/", "x/300", "up/0", "other/0", "other-1/0"] {
            assert_eq!(Axis::parse(word), None, "{word}");
        }
        for word in ["", "-1", "hat", "hat0", "hat0/", "hat/up", "70000"] {
            assert_eq!(Button::parse(word), None, "{word}");
        }
    }

    #[test]
    fn names_are_for_people() {
        let axes = number_axes([AxisKind::Slider, AxisKind::X, AxisKind::Slider]);
        let names: Vec<_> = axes.iter().map(Axis::to_string).collect();
        assert_eq!(names, ["Slider", "X", "Slider 2"]);
        assert_eq!(Button::Hat(0, Direction::Up).to_string(), "Hat up");
        assert_eq!(Button::Hat(1, Direction::Left).to_string(), "Hat 2 left");
        assert_eq!(Button::Number(3).to_string(), "Button 3");
    }

    #[test]
    fn positions_reach_both_ends_and_the_middle() {
        let radio = |value| position(value, 0, 2047);
        assert_eq!([0, 1024, 2047].map(radio), [-1024, 0, 1024]);
        assert_eq!([-1, 5000].map(radio), [-1024, 1024]);
        let signed = |value| position(value, -127, 127);
        assert_eq!([-127, 0, 127].map(signed), [-1024, 0, 1024]);
        let wide = |value| position(value, i64::from(i32::MIN), i64::from(i32::MAX));
        assert_eq!(wide(i64::from(i32::MIN)), -1024);
        assert_eq!(wide(0), 0);
        assert_eq!(wide(i64::from(i32::MAX)), 1024);
        assert_eq!(position(5, 3, 3), 0);
    }

    fn new(product: u16, serial: Option<&str>, name: Option<&str>) -> Joystick {
        let identity = Identity {
            vendor: 0x1209,
            product,
            serial,
            name,
            is_gamepad: true,
        };
        Joystick::new(&identity, Vec::new(), Vec::new())
    }

    #[test]
    fn an_id_is_one_word_and_a_name_is_never_empty() {
        let pad = new(0x0001, Some(" 00 1\0 "), Some("A pad\n"));
        assert_eq!(pad.id, "1209:0001:00_1");
        assert_eq!(pad.name, "A pad");
        assert_eq!(pad.kind, JoystickKind::Gamepad);
        let pad = new(0x0001, Some(""), Some(" "));
        assert_eq!(pad.id, "1209:0001");
        assert_eq!(pad.name, "Joystick 1209:0001");
    }

    #[test]
    fn radios_differ_only_by_their_names() {
        let radio = |name| new(0x4F54, Some("00000000001B"), Some(name));
        let on_linux = radio("OpenTX Jumper T15 Joystick");
        assert_eq!(on_linux, radio("Jumper T15 Joystick"));
        assert_eq!(on_linux.name, "Jumper T15 Joystick");
        assert_eq!(on_linux.id, "1209:4f54:00000000001B:Jumper_T15_Joystick");
        assert_eq!(on_linux.kind, JoystickKind::Radio);
        assert_ne!(on_linux.id, radio("RadioMaster GX12 Joystick").id);
    }
}
