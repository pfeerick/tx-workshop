// SPDX-License-Identifier: GPL-3.0-or-later

//! The USB joystick screen: how the radio works when it is plugged into a
//! computer, with the radio's names.

use tx_workshop_model::{
    ControlAxis, JOYSTICK_BUTTONS, JoystickAxis, JoystickCircles, JoystickKind, JoystickPress,
    JoystickRole, Model, Part, UsbEdit, UsbMode, UsbSetup,
};

use crate::describe::usb::{
    AXES, CONTROLS, CUTOUTS, FIRST_CHANNEL, KINDS, MODES, PRESSES, UNKNOWN, button, positions,
    summaries,
};
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};

pub static PAGE: Page = Page {
    part: Part::Usb,
    id: "usb",
    columns: &[("Settings", 180.), ("Now", 0.)],
    heading: |_| "How the radio works when it is plugged into a computer.".into(),
    rows,
    form,
    add: None,
    line: None,
};

#[cfg(test)]
pub const NUMBERS: [u8; 2] = [crate::describe::usb::GENERAL, FIRST_CHANNEL + 1];
/// Written for the tests. It goes at the end of a model.
#[cfg(test)]
pub const TEST_JOYSTICK: &str = "\
usbJoystickExtMode: 1
usbJoystickCh:
   0:
      mode: CH_BUTTON
      param: 0
      btn_num: 3
      switch_npos: 2
   1:
      mode: CH_BUTTON
      param: 1
      btn_num: 5
      switch_npos: 0
";

/// What a channel can be, whatever it does as that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    None,
    Button,
    Axis,
    Control,
    Unknown,
}

const USES: [(Use, &str); 4] = [
    (Use::None, "None"),
    (Use::Button, "Btn"),
    (Use::Axis, "Axis"),
    (Use::Control, "Sim"),
];

fn use_of(role: &JoystickRole) -> Use {
    match role {
        JoystickRole::None => Use::None,
        JoystickRole::Axis(_) => Use::Axis,
        JoystickRole::Control(_) => Use::Control,
        JoystickRole::Buttons { .. } => Use::Button,
        JoystickRole::Unknown => Use::Unknown,
    }
}

fn choices<T: Copy>(names: &[(T, &'static str)]) -> Vec<Choice<T>> {
    let names = names.iter();
    names
        .map(|(value, name)| Choice::new(*name, *value))
        .collect()
}

fn known_choices<T: Copy + PartialEq>(
    names: &[(T, &'static str)],
    now: Option<T>,
) -> Vec<Choice<Option<T>>> {
    let names = names.iter();
    let choices = names.map(|(value, name)| Choice::new(*name, Some(*value)));
    form::with_current(choices.collect(), now, || UNKNOWN.into())
}

/// Names the other channels that do the same. The radio allows it, but warns.
fn conflict(usb: &UsbSetup, channel: u8) -> Option<String> {
    let clashes = usb.clashes();
    let others = clashes.iter().filter_map(|(one, two)| match channel {
        channel if channel == *one => Some(*two),
        channel if channel == *two => Some(*one),
        _ => None,
    });
    let others: Vec<_> = others.map(|other| format!("CH{}", other + 1)).collect();
    let what = match usb.channels.get(usize::from(channel))?.role {
        JoystickRole::Buttons { .. } => "a button",
        _ => "the axis",
    };
    (!others.is_empty()).then(|| format!("Also uses {what} of {}", crate::parts::joined(&others)))
}

/// What comes of a conflict, for a channel with this role.
fn outcome(role: &JoystickRole) -> &'static str {
    match role {
        JoystickRole::Buttons { .. } => {
            "The latest change wins, so one channel can release a button that the other still \
             holds."
        }
        JoystickRole::Control(ControlAxis::DirectionPad) => {
            "Only the channel with the highest number works."
        }
        _ => {
            "The radio sends both. The computer may show both or use only one, which the app \
             can't predict."
        }
    }
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let rows = summaries(model).into_iter();
    rows.map(|(number, label, text)| {
        let channel = number.checked_sub(FIRST_CHANNEL);
        let own = channel.and_then(|own| model.usb.channels.get(usize::from(own)));
        Row {
            conflict: channel.and_then(|own| conflict(&model.usb, own)),
            used: own.is_none_or(|own| own.role != JoystickRole::None),
            ..Row::setting(number, label, text)
        }
    })
    .collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let usb = &document.described().usb;
    match number.checked_sub(FIRST_CHANNEL) {
        Some(channel) => channel_form(usb, channel),
        None => general_form(usb),
    }
}

fn set(edit: UsbEdit) -> impl FnOnce(&mut Model) -> Result<(), tx_workshop_model::Error> {
    move |model: &mut Model| model.edit_usb(edit)
}

fn general_form(usb: &UsbSetup) -> Layout {
    let modes = known_choices(&MODES, usb.mode);
    let joysticks = vec![Choice::new("Classic", false), Choice::new("Advanced", true)];
    let mut rows = vec![vec![
        Control::choose("USB mode", modes, &usb.mode, |mode| {
            set(UsbEdit::Mode(mode.unwrap_or(UsbMode::Radio)))
        }),
        Control::choose("Joystick mode", joysticks, &usb.has_roles, |on| {
            set(UsbEdit::HasRoles(on))
        }),
    ]];
    let note = if usb.has_roles {
        let kinds = known_choices(&KINDS, usb.kind);
        let cutouts = known_choices(&CUTOUTS, usb.circles);
        rows.push(vec![
            Control::choose("Interface mode", kinds, &usb.kind, |kind| {
                set(UsbEdit::Kind(kind.unwrap_or(JoystickKind::Joystick)))
            }),
            Control::choose("Circular cutout", cutouts, &usb.circles, |circles| {
                set(UsbEdit::Circles(circles.unwrap_or(JoystickCircles::None)))
            }),
        ]);
        "The channels below say what each one does, for CH1 to CH26. A circular cutout keeps \
         pairs of axes inside a circle, as those of a gamepad do."
    } else {
        "In Classic mode, CH1 to CH8 are axes and the other channels are buttons."
    };
    Layout {
        rows,
        notes: vec![note.into()],
        ..Layout::default()
    }
}

/// Buttons that fit in what a joystick has.
fn fitting(press: JoystickPress, first: u8, positions: u8) -> JoystickRole {
    let range = press.positions();
    let positions = positions.clamp(*range.start(), *range.end());
    let role = |first| JoystickRole::Buttons {
        press,
        first,
        positions,
    };
    let count = role(0).buttons().end;
    role(first.min(JOYSTICK_BUTTONS - count))
}

/// The first button that no other channel uses.
fn free_button(usb: &UsbSetup) -> u8 {
    let used = usb.channels.iter().map(|other| other.role.buttons().end);
    used.max().unwrap_or(0).min(JOYSTICK_BUTTONS - 1)
}

fn channel_form(usb: &UsbSetup, channel: u8) -> Layout {
    let Some(own) = usb.channels.get(usize::from(channel)) else {
        return Layout::default();
    };
    let change = move |role| set(UsbEdit::Role(channel, role));
    let now = use_of(&own.role);
    let free = free_button(usb);
    let uses = form::with_current(choices(&USES), now, || UNKNOWN.into());
    let present = own.role.clone();
    let mut controls = vec![
        Control::choose("Mode", uses, &now, move |chosen| {
            change(match chosen {
                chosen if chosen == now => present.clone(),
                Use::Button => fitting(JoystickPress::Hold, free, 1),
                Use::Axis => JoystickRole::Axis(JoystickAxis::X),
                Use::Control => JoystickRole::Control(ControlAxis::Aileron),
                Use::None | Use::Unknown => JoystickRole::None,
            })
        })
        .medium(),
    ];
    match own.role {
        JoystickRole::Axis(axis) => controls.push(
            Control::choose("Axis", choices(&AXES), &axis, move |axis| {
                change(JoystickRole::Axis(axis))
            })
            .medium(),
        ),
        JoystickRole::Control(axis) => controls.push(
            Control::choose("Sim axis", choices(&CONTROLS), &axis, move |axis| {
                change(JoystickRole::Control(axis))
            })
            .medium(),
        ),
        JoystickRole::Buttons {
            press,
            first,
            positions: count,
        } => {
            let counts = press.positions().map(|n| Choice::new(positions(n), n));
            let counts = form::with_current(counts.collect(), count, || positions(count));
            let last = JOYSTICK_BUTTONS - (own.role.buttons().end - first).min(JOYSTICK_BUTTONS);
            let numbers = (0..=last).map(|n| Choice::new(button(n), n));
            let numbers = form::with_current(numbers.collect(), first, || button(first));
            controls.push(
                Control::choose("Button mode", choices(&PRESSES), &press, move |press| {
                    change(fitting(press, first, count))
                })
                .medium(),
            );
            controls.push(
                Control::choose("Positions", counts, &count, move |count| {
                    change(fitting(press, first, count))
                })
                .medium(),
            );
            controls.push(
                Control::choose("Button no.", numbers, &first, move |first| {
                    change(fitting(press, first, count))
                })
                .medium(),
            );
        }
        JoystickRole::None | JoystickRole::Unknown => {}
    }
    if own.role != JoystickRole::None {
        controls.push(Control::check(
            "Inversion",
            "On",
            own.is_inverted,
            move |on| set(UsbEdit::Inverted(channel, on)),
        ));
    }
    let note = match own.role {
        JoystickRole::Buttons { press, .. } => Some(match press {
            JoystickPress::Hold => {
                "Each position holds a button of its own. With Push, the button is on while the \
                 channel is above the middle."
            }
            JoystickPress::Pulse => "Like Normal, but each press only lasts a moment.",
            JoystickPress::Toggle => {
                "The button changes between on and off each time that the channel goes above the \
                 middle."
            }
            JoystickPress::UpAndDown => {
                "One button is pressed while the channel goes down, and the next one while it \
                 goes up."
            }
            JoystickPress::HoldFewer => {
                "Like Normal, but two positions use one button, and three use two, with neither \
                 on in the middle."
            }
        }),
        _ => None,
    };
    Layout {
        rows: vec![controls],
        notes: note.into_iter().map(str::to_owned).collect(),
        conflict: conflict(usb, channel).map(|text| {
            format!(
                "{text}. {}",
                outcome(&usb.channels[usize::from(channel)].role)
            )
        }),
        ..Layout::default()
    }
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;
    use crate::describe::usb::PRESSES;
    use crate::test_card::TestCard;

    #[test]
    fn warns_about_channels_that_clash() {
        let card = TestCard::new();
        let settings = RadioSettings::from_bytes(b"board: t15\n");
        let document = Document::new(card.model(), &settings);
        assert_eq!(rows(&document).len(), 1);
        card.write(&format!("{}{TEST_JOYSTICK}", card.read()));
        let document = Document::new(card.model(), &settings);
        let rows = rows(&document);
        assert_eq!(rows.len(), 27);
        assert_eq!(rows[1].summary, "CH1: Btn 3 to 5, Normal, 3POS");
        assert_eq!(rows[2].summary, "CH2: Btn 5, Pulse, Push");
        let conflict = |row: &Row| row.conflict.clone().unwrap_or_default();
        assert_eq!(conflict(&rows[1]), "Also uses a button of CH2");
        assert_eq!(conflict(&rows[2]), "Also uses a button of CH1");
        assert!(rows[3].conflict.is_none() && !rows[3].used);
    }

    #[test]
    fn buttons_stay_within_the_joystick() {
        for (press, _) in PRESSES {
            for first in 0..JOYSTICK_BUTTONS {
                for positions in 1..=8 {
                    let role = fitting(press, first, positions);
                    assert!(role.buttons().end <= JOYSTICK_BUTTONS, "{role:?}");
                }
            }
        }
    }
}
