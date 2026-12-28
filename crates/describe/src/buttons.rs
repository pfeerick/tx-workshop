// SPDX-License-Identifier: GPL-3.0-or-later

//! The buttons SW1 and so on, and their groups, in words.

use tx_workshop_model::{BUTTON_GROUPS, Button, ButtonKind, ButtonStart, RadioType, SourceKind};

use crate::Described;

/// The groups come after the buttons in the table.
pub const FIRST_GROUP: u8 = 101;

pub fn kind(kind: ButtonKind) -> &'static str {
    match kind {
        ButtonKind::None => "None",
        ButtonKind::TwoPositions => "2POS",
        ButtonKind::Toggle => "Toggle",
        ButtonKind::Radio => "Global",
    }
}

pub fn start(start: ButtonStart) -> &'static str {
    match start {
        ButtonStart::Off => "Off",
        ButtonStart::On => "On",
        ButtonStart::Previous => "As it was",
    }
}

/// The group that a button works in, from 1 on.
pub fn group(button: &Button) -> Option<u8> {
    let has_group = matches!(
        button.kind,
        Some(ButtonKind::TwoPositions | ButtonKind::Toggle)
    );
    button.group.filter(|group| has_group && *group != 0)
}

pub fn start_text(button: &Button) -> &'static str {
    match button.kind {
        Some(ButtonKind::None | ButtonKind::Radio) => "---",
        Some(ButtonKind::Toggle) => "Off",
        _ => button.start.map_or("Unknown", start),
    }
}

/// What is on when the radio starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupStart {
    Off,
    Button(u8),
    Previous,
}

pub fn members(model: &Described, number: u8) -> Vec<&Button> {
    let buttons = model.buttons.iter();
    buttons
        .filter(|button| group(button) == Some(number))
        .collect()
}

pub fn group_start(members: &[&Button]) -> GroupStart {
    if (members.iter()).any(|button| button.start == Some(ButtonStart::Previous)) {
        return GroupStart::Previous;
    }
    let on = members.iter().find(|button| {
        button.start == Some(ButtonStart::On) && button.kind == Some(ButtonKind::TwoPositions)
    });
    on.map_or(GroupStart::Off, |button| GroupStart::Button(button.number))
}

pub fn group_start_text(start: GroupStart, model: &Described) -> String {
    match start {
        GroupStart::Off => "All off".into(),
        GroupStart::Previous => "As they were".into(),
        GroupStart::Button(number) => name(number, model),
    }
}

/// The name on the radio.
pub fn label(number: u8, radio: &RadioType) -> String {
    match radio.button_switch(number) {
        Some(switch) => switch.to_string(),
        None => format!("SW{number}"),
    }
}

/// Such as `SW2 Lmp`.
pub fn name(number: u8, model: &Described) -> String {
    let switch = model.radio.button_switch(number);
    let source = switch.map_or(SourceKind::Button(number), SourceKind::Switch);
    model.names.label(&source.into())
}

/// The buttons, and the groups that have any, each with its label and what it
/// says now.
pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let buttons = model.buttons.iter().map(|button| {
        let mut parts = vec![button.kind.map_or("Unknown", kind).to_owned()];
        parts.extend(group(button).map(|group| format!("group {group}")));
        if matches!(button.kind, None | Some(ButtonKind::TwoPositions)) {
            parts.push(format!("at startup {}", start_text(button).to_lowercase()));
        }
        for (when, colour, usual) in [
            ("on", button.on_colour, 0xFF_FFFF),
            ("off", button.off_colour, 0),
        ] {
            let colour = colour.filter(|colour| *colour != usual);
            parts.extend(colour.map(|colour| format!("light when {when} #{colour:06X}")));
        }
        if !button.name.is_empty() {
            parts.push(format!("“{}”", button.name));
        }
        let label = label(button.number, model.radio);
        (button.number, label, parts.join(", "))
    });
    let groups = (1..=BUTTON_GROUPS).filter_map(|number| {
        let members = members(model, number);
        if members.is_empty() {
            return None;
        }
        let start = group_start_text(group_start(&members), model);
        let mut text = format!("At startup {start}");
        if model.always_on[usize::from(number) - 1] {
            text.push_str(", always one on");
        }
        let label = format!("Group {number}");
        Some((FIRST_GROUP + number - 1, label, text))
    });
    buttons.chain(groups).collect()
}
