// SPDX-License-Identifier: GPL-3.0-or-later

//! What the radio does when it is plugged into a computer, and how it works
//! there as a joystick.

use std::ops::Range;

use crate::codes::codes;
use crate::error::Error;
use crate::item::normal_number;
use crate::section::{Change, Layout, Section, SectionKind, plain_number};
use crate::setup::ReadSetting;

/// Only this many channels can have a role of their own.
pub const JOYSTICK_CHANNELS: u8 = 26;
pub const JOYSTICK_BUTTONS: u8 = 32;
/// The most positions that a channel can have as buttons.
pub const MAX_JOYSTICK_POSITIONS: u8 = 8;

pub(crate) const USB_MODE: SectionKind = SectionKind::value("usbMode", |_, text| match text {
    "GLOBAL" => None,
    _ => normal_number(text),
});
pub(crate) const HAS_ROLES: SectionKind = SectionKind::value("usbJoystickExtMode", plain_number);
pub(crate) const JOYSTICK_KIND: SectionKind =
    SectionKind::value("usbJoystickIfMode", |_, text| match text {
        "JOYSTICK" => None,
        _ => normal_number(text),
    });
pub(crate) const CIRCLES: SectionKind = SectionKind::value("usbJoystickCircularCut", plain_number);
pub(crate) const ROLES: SectionKind = SectionKind {
    key: "usbJoystickCh",
    layout: Layout::Numbered,
    values: &["mode", "inversion", "param", "btn_num", "switch_npos"],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |_, text| match text {
        "CH_NONE" => None,
        _ => normal_number(text),
    },
};

codes! {
    /// What the radio does when it is plugged into a computer.
    UsbMode {
        /// As the radio's own settings say.
        Radio = "GLOBAL",
        Ask = "ASK",
        Joystick = "JOYSTICK",
        Storage = "STORAGE",
        Serial = "SERIAL",
    }
}

codes! {
    /// What the computer takes the radio for.
    JoystickKind {
        Joystick = "JOYSTICK",
        Gamepad = "GAMEPAD",
        MultiAxis = "MULTIAXIS",
    }
}

codes! {
    /// Which pairs of axes stay inside a circle, as those of many gamepads do.
    JoystickCircles {
        None = "0",
        XyAndZRotX = "1",
        XyAndRotXRotY = "2",
        XyAndZRotZ = "3",
    }
}

codes! {
    JoystickAxis {
        X = "0",
        Y = "1",
        Z = "2",
        RotX = "3",
        RotY = "4",
        RotZ = "5",
        Slider = "6",
        Dial = "7",
        Wheel = "8",
    }
}

codes! {
    /// An axis with a meaning, for simulators and games.
    ControlAxis {
        Aileron = "0",
        Elevator = "1",
        Rudder = "2",
        Throttle = "3",
        Accelerator = "4",
        Brake = "5",
        Steering = "6",
        DirectionPad = "7",
    }
}

codes! {
    /// How a channel presses buttons.
    JoystickPress {
        /// Each of its positions holds a button of its own. With one position,
        /// the button is on while the channel is above the middle.
        Hold = "0",
        /// The same, but only for 0.2 seconds.
        Pulse = "1",
        /// The button changes between on and off each time that the channel goes
        /// above the middle.
        Toggle = "2",
        /// One button is pressed for a moment when the channel goes down, and the
        /// next one when it goes up.
        UpAndDown = "3",
        /// Like [`Hold`](Self::Hold), but two positions use one button. Three use
        /// two, with neither on in the middle.
        HoldFewer = "4",
    }
}

impl JoystickPress {
    /// How many positions the channel can have.
    pub fn positions(self) -> std::ops::RangeInclusive<u8> {
        match self {
            JoystickPress::Toggle => 1..=1,
            JoystickPress::UpAndDown => 2..=2,
            _ => 1..=MAX_JOYSTICK_POSITIONS,
        }
    }
}

/// What a channel does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoystickRole {
    None,
    Axis(JoystickAxis),
    Control(ControlAxis),
    Buttons {
        press: JoystickPress,
        /// Counted from 0, below [`JOYSTICK_BUTTONS`].
        first: u8,
        /// In [`JoystickPress::positions`].
        positions: u8,
    },
    /// Something that this library doesn't know. It is kept as it is.
    Unknown,
}

impl JoystickRole {
    /// The buttons that it uses, counted from 0.
    pub fn buttons(&self) -> Range<u8> {
        match self {
            JoystickRole::Buttons {
                press,
                first,
                positions,
            } => {
                let fewer = *press == JoystickPress::HoldFewer && matches!(positions, 2 | 3);
                *first..first.saturating_add(positions - u8::from(fewer))
            }
            _ => 0..0,
        }
    }

    /// Whether the two get in each other's way. The radio allows it, but warns.
    pub fn clashes_with(&self, other: &JoystickRole) -> bool {
        let (ours, theirs) = (self.buttons(), other.buttons());
        match self {
            // These can be used more than once.
            JoystickRole::Axis(JoystickAxis::Slider | JoystickAxis::Dial | JoystickAxis::Wheel) => {
                false
            }
            JoystickRole::Axis(_) | JoystickRole::Control(_) => self == other,
            _ => ours.start.max(theirs.start) < ours.end.min(theirs.end),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoystickChannel {
    /// Counted from 0.
    pub channel: u8,
    pub role: JoystickRole,
    pub is_inverted: bool,
}

/// Change it with [`Model::edit_usb`](crate::Model::edit_usb).
///
/// Some settings are `None` if the file has something that this library doesn't
/// know.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct UsbSetup {
    pub mode: Option<UsbMode>,
    /// Whether the settings below are used. Without them, the first 8 channels
    /// are axes, and the others are buttons.
    pub has_roles: bool,
    pub kind: Option<JoystickKind>,
    pub circles: Option<JoystickCircles>,
    /// The first [`JOYSTICK_CHANNELS`] channels.
    pub channels: Vec<JoystickChannel>,
}

impl UsbSetup {
    pub(crate) fn read(get: ReadSetting) -> UsbSetup {
        fn known<T>(text: String, usual: T, parse: fn(&str) -> Option<T>) -> Option<T> {
            if text.is_empty() {
                Some(usual)
            } else {
                parse(&text)
            }
        }
        UsbSetup {
            mode: known(get(&USB_MODE, &[]), UsbMode::Radio, UsbMode::parse),
            has_roles: get(&HAS_ROLES, &[]).parse() == Ok(1),
            kind: known(
                get(&JOYSTICK_KIND, &[]),
                JoystickKind::Joystick,
                JoystickKind::parse,
            ),
            circles: known(
                get(&CIRCLES, &[]),
                JoystickCircles::None,
                JoystickCircles::parse,
            ),
            channels: (0..JOYSTICK_CHANNELS)
                .map(|channel| {
                    read_channel(channel, &|key| get(&ROLES, &[&channel.to_string(), key]))
                })
                .collect(),
        }
    }

    /// The pairs of channels that use the same button or axis, if roles are
    /// used at all.
    pub fn clashes(&self) -> Vec<(u8, u8)> {
        if !self.has_roles {
            return Vec::new();
        }
        let pairs = (self.channels.iter().enumerate())
            .flat_map(|(place, one)| self.channels[place + 1..].iter().map(move |two| (one, two)));
        pairs
            .filter(|(one, two)| one.role.clashes_with(&two.role))
            .map(|(one, two)| (one.channel, two.channel))
            .collect()
    }
}

fn read_channel(channel: u8, get: &dyn Fn(&str) -> String) -> JoystickChannel {
    let text = |key| match get(key) {
        text if text.is_empty() => "0".to_owned(),
        text => text,
    };
    let number = |key| text(key).parse::<u8>().ok();
    let role = match get("mode").as_str() {
        "" | "CH_NONE" => Some(JoystickRole::None),
        "CH_AXIS" => JoystickAxis::parse(&text("param")).map(JoystickRole::Axis),
        "CH_SIM" => ControlAxis::parse(&text("param")).map(JoystickRole::Control),
        "CH_BUTTON" => JoystickPress::parse(&text("param"))
            .zip(number("btn_num").filter(|first| *first < JOYSTICK_BUTTONS))
            .zip(number("switch_npos").filter(|last| *last < MAX_JOYSTICK_POSITIONS))
            .map(|((press, first), last)| JoystickRole::Buttons {
                press,
                first,
                positions: last + 1,
            }),
        _ => None,
    };
    JoystickChannel {
        channel,
        role: role.unwrap_or(JoystickRole::Unknown),
        is_inverted: number("inversion") == Some(1),
    }
}

/// One change to how the radio works on a computer. Channels are counted from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbEdit {
    Mode(UsbMode),
    HasRoles(bool),
    Kind(JoystickKind),
    Circles(JoystickCircles),
    Role(u8, JoystickRole),
    Inverted(u8, bool),
}

impl UsbEdit {
    /// Which settings to change and to what.
    pub(crate) fn changes(&self, get: ReadSetting) -> Result<Vec<Change>, Error> {
        let now = UsbSetup::read(get);
        let flag = |on: bool| if on { "1" } else { "0" };
        let one = |kind: &'static SectionKind, value: &str, same: bool| {
            let change = (kind, Vec::new(), value.to_owned());
            Ok((!same).then_some(change).into_iter().collect())
        };
        let find = |channel: u8| {
            (now.channels.get(usize::from(channel))).ok_or(Error::BadValue(
                "only CH1 to CH26 can have a role of their own",
            ))
        };
        let (channel, settings) = match self {
            UsbEdit::Mode(mode) => return one(&USB_MODE, mode.code(), now.mode == Some(*mode)),
            UsbEdit::HasRoles(on) => return one(&HAS_ROLES, flag(*on), now.has_roles == *on),
            UsbEdit::Kind(kind) => {
                return one(&JOYSTICK_KIND, kind.code(), now.kind == Some(*kind));
            }
            UsbEdit::Circles(circles) => {
                return one(&CIRCLES, circles.code(), now.circles == Some(*circles));
            }
            UsbEdit::Role(channel, role) => {
                if find(*channel)?.role == *role {
                    return Ok(Vec::new());
                }
                (*channel, role_settings(role)?)
            }
            UsbEdit::Inverted(channel, on) => {
                if find(*channel)?.is_inverted == *on {
                    return Ok(Vec::new());
                }
                (*channel, vec![("inversion", flag(*on).to_owned())])
            }
        };
        let change = |(key, value): (&str, String)| {
            (&ROLES, vec![channel.to_string(), key.to_owned()], value)
        };
        Ok(settings.into_iter().map(change).collect())
    }
}

fn role_settings(role: &JoystickRole) -> Result<Vec<(&'static str, String)>, Error> {
    let (mode, param, first, positions) = match role {
        JoystickRole::None => ("CH_NONE", "0", 0, 1),
        JoystickRole::Axis(axis) => ("CH_AXIS", axis.code(), 0, 1),
        JoystickRole::Control(axis) => ("CH_SIM", axis.code(), 0, 1),
        JoystickRole::Buttons {
            press,
            first,
            positions,
        } => {
            if !press.positions().contains(positions) {
                return Err(Error::BadValue(
                    "a channel can't press buttons in this way with so many positions",
                ));
            }
            if role.buttons().end > JOYSTICK_BUTTONS {
                return Err(Error::BadValue("a joystick has only 32 buttons"));
            }
            ("CH_BUTTON", press.code(), *first, *positions)
        }
        JoystickRole::Unknown => return Err(Error::BadValue("not something a channel can do")),
    };
    Ok(vec![
        ("mode", mode.to_owned()),
        ("param", param.to_owned()),
        ("btn_num", first.to_string()),
        ("switch_npos", (positions - 1).to_string()),
    ])
}

/// Whether `saved` has what the radio makes of a setting with a single value
/// when it saves it without anyone having changed it.
pub(crate) fn is_value_after_saving(sent: &Section, saved: &Section) -> bool {
    let (sent_text, saved_text) = (sent.get(&[]), saved.get(&[]));
    if sent.kind.key == USB_MODE.key {
        UsbMode::parse(&sent_text).is_none() && UsbMode::parse(&saved_text) == Some(UsbMode::Radio)
    } else {
        sent.kind.key == JOYSTICK_KIND.key
            && JoystickKind::parse(&sent_text).is_none()
            && JoystickKind::parse(&saved_text) == Some(JoystickKind::Joystick)
    }
}

/// The same for a channel. The radio also loses every one that comes after a
/// channel that it can't use here.
pub(crate) fn is_after_saving(sent: &Section, saved: &Section, entry: &str) -> bool {
    let is_beyond = |entry: &String| {
        let channel = entry.parse::<u8>();
        channel.is_ok_and(|channel| channel >= JOYSTICK_CHANNELS)
    };
    let entries = sent.entries();
    let place = entries.iter().position(|other| other == entry);
    if saved.entry_meaning(entry).is_empty() {
        return entries[..=place.unwrap_or(0)].iter().any(is_beyond);
    }
    let read = |section: &Section| read_channel(0, &|key| section.get(&[entry, key]));
    read(sent).role == JoystickRole::Unknown && read(sent).is_inverted == read(saved).is_inverted
}
