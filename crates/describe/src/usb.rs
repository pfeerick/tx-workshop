// SPDX-License-Identifier: GPL-3.0-or-later

//! What the radio does on a computer in words.

use tx_workshop_model::{
    ControlAxis, JoystickAxis, JoystickCircles, JoystickKind, JoystickPress, JoystickRole, UsbMode,
};

use crate::Described;
use crate::modules::channel;

pub const GENERAL: u8 = 1;

/// Where the channels start, CH1 first.
pub const FIRST_CHANNEL: u8 = 10;
pub const UNKNOWN: &str = "Unknown";

pub const MODES: [(UsbMode, &str); 5] = [
    (UsbMode::Radio, "Global (as the radio is set)"),
    (UsbMode::Ask, "Ask"),
    (UsbMode::Joystick, "Joystick"),
    (UsbMode::Storage, "Storage"),
    (UsbMode::Serial, "Serial"),
];

pub const KINDS: [(JoystickKind, &str); 3] = [
    (JoystickKind::Joystick, "Joystick"),
    (JoystickKind::Gamepad, "Gamepad"),
    (JoystickKind::MultiAxis, "MultiAxis"),
];

pub const CUTOUTS: [(JoystickCircles, &str); 4] = [
    (JoystickCircles::None, "None"),
    (JoystickCircles::XyAndZRotX, "X-Y, Z-rX"),
    (JoystickCircles::XyAndRotXRotY, "X-Y, rX-rY"),
    (JoystickCircles::XyAndZRotZ, "X-Y, Z-rZ"),
];

pub const AXES: [(JoystickAxis, &str); 9] = [
    (JoystickAxis::X, "X"),
    (JoystickAxis::Y, "Y"),
    (JoystickAxis::Z, "Z"),
    (JoystickAxis::RotX, "rotX"),
    (JoystickAxis::RotY, "rotY"),
    (JoystickAxis::RotZ, "rotZ"),
    (JoystickAxis::Slider, "Slider"),
    (JoystickAxis::Dial, "Dial"),
    (JoystickAxis::Wheel, "Wheel"),
];

pub const CONTROLS: [(ControlAxis, &str); 8] = [
    (ControlAxis::Aileron, "Ail"),
    (ControlAxis::Elevator, "Ele"),
    (ControlAxis::Rudder, "Rud"),
    (ControlAxis::Throttle, "Thr"),
    (ControlAxis::Accelerator, "Acc"),
    (ControlAxis::Brake, "Brk"),
    (ControlAxis::Steering, "Steer"),
    (ControlAxis::DirectionPad, "Dpad"),
];

pub const PRESSES: [(JoystickPress, &str); 5] = [
    (JoystickPress::Hold, "Normal"),
    (JoystickPress::Pulse, "Pulse"),
    (JoystickPress::Toggle, "SWEmul"),
    (JoystickPress::UpAndDown, "Delta"),
    (JoystickPress::HoldFewer, "Companion"),
];

pub fn name<T: PartialEq>(names: &[(T, &'static str)], value: &T) -> &'static str {
    let found = names.iter().find(|(other, _)| other == value);
    found.map_or(UNKNOWN, |(_, name)| name)
}

/// The same for something that the file can have wrong.
pub fn known<T: PartialEq + Copy>(names: &[(T, &'static str)], value: Option<T>) -> &'static str {
    value.map_or(UNKNOWN, |value| name(names, &value))
}

pub fn positions(count: u8) -> String {
    match count {
        1 => "Push".into(),
        count => format!("{count}POS"),
    }
}

/// How the radio writes a button's number.
pub fn button(first: u8) -> String {
    first.to_string()
}

pub fn role(role: &JoystickRole) -> String {
    match role {
        JoystickRole::None => "None".into(),
        JoystickRole::Axis(axis) => format!("Axis {}", name(&AXES, axis)),
        JoystickRole::Control(axis) => format!("Sim {}", name(&CONTROLS, axis)),
        JoystickRole::Buttons {
            press,
            positions: count,
            ..
        } => {
            let buttons = role.buttons();
            let last = buttons.end.saturating_sub(1);
            let numbers = match last > buttons.start {
                true => format!("{} to {}", button(buttons.start), button(last)),
                false => button(buttons.start),
            };
            let press = name(&PRESSES, press);
            format!("Btn {numbers}, {press}, {}", positions(*count))
        }
        JoystickRole::Unknown => UNKNOWN.into(),
    }
}

pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let usb = &model.usb;
    let mut general = vec![match usb.mode {
        Some(UsbMode::Radio) => "USB mode Global".to_owned(),
        mode => format!("USB mode {}", known(&MODES, mode)),
    }];
    if usb.has_roles {
        general.push("joystick Advanced".into());
        general.push(known(&KINDS, usb.kind).into());
        if usb.circles != Some(JoystickCircles::None) {
            let circles = known(&CUTOUTS, usb.circles);
            general.push(format!("circular cutout {circles}"));
        }
    } else {
        general.push("joystick Classic".into());
    }
    let mut rows = vec![(GENERAL, "USB joystick".into(), general.join(", "))];
    if usb.has_roles {
        rows.extend(usb.channels.iter().map(|each| {
            let mut text = role(&each.role);
            if each.is_inverted {
                text += ", inverted";
            }
            let number = FIRST_CHANNEL + each.channel;
            (number, channel(each.channel.into(), model), text)
        }));
    }
    rows
}
