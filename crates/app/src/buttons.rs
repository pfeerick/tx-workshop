// SPDX-License-Identifier: GPL-3.0-or-later

//! The Customizable switches screen: the buttons SW1 and so on, and their
//! groups.

use tx_workshop_model::{
    BUTTON_GROUPS, Button, ButtonEdit, ButtonKind, ButtonStart, MAX_BUTTON_NAME_BYTES, Model, Part,
    RadioType, SourceKind,
};

use crate::describe::Described;
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};

pub static PAGE: Page = Page {
    part: Part::Buttons,
    id: "button",
    columns: &[
        ("Switch", 80.),
        ("Name", 72.),
        ("Type", 96.),
        ("Group", 88.),
        ("At startup", 0.),
    ],
    heading: |_| "Pressing a button turns the others in its group off.".into(),
    rows,
    form,
    add: None,
};

/// The groups come after the buttons in the table.
const FIRST_GROUP: u8 = 101;
#[cfg(test)]
pub const NUMBERS: [u8; 4] = [1, 2, FIRST_GROUP, FIRST_GROUP + 1];

fn kind(kind: ButtonKind) -> &'static str {
    match kind {
        ButtonKind::None => "None",
        ButtonKind::TwoPositions => "2POS",
        ButtonKind::Toggle => "Toggle",
        ButtonKind::Radio => "Global",
    }
}

fn start(start: ButtonStart) -> &'static str {
    match start {
        ButtonStart::Off => "Off",
        ButtonStart::On => "On",
        ButtonStart::Previous => "As it was",
    }
}

/// The group that a button works in, from 1 on.
fn group(button: &Button) -> Option<u8> {
    let has_group = matches!(
        button.kind,
        Some(ButtonKind::TwoPositions | ButtonKind::Toggle)
    );
    button.group.filter(|group| has_group && *group != 0)
}

fn start_text(button: &Button) -> &'static str {
    match button.kind {
        Some(ButtonKind::None | ButtonKind::Radio) => "---",
        Some(ButtonKind::Toggle) => "Off",
        _ => button.start.map_or("Unknown", start),
    }
}

/// What is on when the radio starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupStart {
    Off,
    Button(u8),
    Previous,
}

fn members(model: &Described, number: u8) -> Vec<&Button> {
    let buttons = model.buttons.iter();
    buttons
        .filter(|button| group(button) == Some(number))
        .collect()
}

fn group_start(members: &[&Button]) -> GroupStart {
    if (members.iter()).any(|button| button.start == Some(ButtonStart::Previous)) {
        return GroupStart::Previous;
    }
    let on = members.iter().find(|button| {
        button.start == Some(ButtonStart::On) && button.kind == Some(ButtonKind::TwoPositions)
    });
    on.map_or(GroupStart::Off, |button| GroupStart::Button(button.number))
}

fn group_start_text(start: GroupStart, model: &Described) -> String {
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
fn name(number: u8, model: &Described) -> String {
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

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let row = |(number, label, text): (u8, String, String)| {
        let summary = format!("{label}: {text}");
        let button = model.buttons.iter().find(|button| button.number == number);
        let cells = match button {
            Some(button) => vec![
                label,
                button.name.clone(),
                button.kind.map_or("Unknown", kind).into(),
                group(button).map_or("---".into(), |group| format!("Group {group}")),
                start_text(button).into(),
            ],
            // The column says that it is about the start.
            None => {
                let text = text.strip_prefix("At startup ").unwrap_or(&text).to_owned();
                vec![label, String::new(), String::new(), String::new(), text]
            }
        };
        Row {
            cells,
            used: button.is_none_or(|button| button.kind != Some(ButtonKind::None)),
            ..Row::setting(number, String::new(), summary)
        }
    };
    summaries(model).into_iter().map(row).collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    if number >= FIRST_GROUP {
        return group_form(model, number - FIRST_GROUP + 1);
    }
    let radio = model.radio;
    let Some(button) = model.buttons.iter().find(|button| button.number == number) else {
        return Layout::default();
    };
    let set = move |edit| move |model: &mut Model| model.edit_button(number, edit, radio);
    let in_group = group(button);
    let always_on = in_group.is_some_and(|group| model.always_on[usize::from(group) - 1]);

    // One that is only on while it is held can't always stay on.
    let kinds = ButtonKind::ALL.iter();
    let kinds =
        kinds.filter(|kind| **kind != ButtonKind::Toggle || !would_be_always_on(button, model));
    let kinds = kinds.map(|each| {
        let label = match each {
            ButtonKind::TwoPositions => "2POS (each press changes it)",
            ButtonKind::Toggle => "Toggle (on while held)",
            ButtonKind::Radio => "Global (as the radio is set)",
            ButtonKind::None => "None",
        };
        Choice::new(label, Some(*each))
    });
    let kinds = form::with_current(kinds.collect(), button.kind, || "Unknown".into());
    let mut first = vec![
        Control::name("Name", &button.name, MAX_BUTTON_NAME_BYTES, move |name| {
            set(ButtonEdit::Name(name))
        }),
        Control::choose("Type", kinds, &button.kind, move |kind| {
            set(ButtonEdit::Kind(kind.unwrap_or(ButtonKind::None)))
        })
        .wide(),
    ];
    let mut notes = Vec::new();
    if matches!(
        button.kind,
        None | Some(ButtonKind::TwoPositions | ButtonKind::Toggle)
    ) {
        let is_toggle = button.kind == Some(ButtonKind::Toggle);
        let groups = (0..=BUTTON_GROUPS)
            .filter(|group| !is_toggle || *group == 0 || !model.always_on[usize::from(*group) - 1]);
        let groups = groups.map(|group| {
            let label = match group {
                0 => "---".into(),
                group => format!("Group {group}"),
            };
            Choice::new(label, Some(group))
        });
        let groups = form::with_current(groups.collect(), button.group, || "Unknown".into());
        first.push(Control::choose(
            "Group",
            groups,
            &button.group,
            move |group| set(ButtonEdit::Group(group.unwrap_or(0))),
        ));
        if let Some(group) = in_group {
            notes.push(format!(
                "Which button of the group is on at startup is set at Group {group}, below."
            ));
        } else if !is_toggle {
            let starts = ButtonStart::ALL.iter();
            let starts = starts.map(|each| Choice::new(start(*each), Some(*each)));
            let starts = form::with_current(starts.collect(), button.start, || "Unknown".into());
            first.push(Control::choose(
                "At startup",
                starts,
                &button.start,
                move |start| set(ButtonEdit::Start(start.unwrap_or(ButtonStart::Off))),
            ));
        }
    }
    if always_on && button.kind != Some(ButtonKind::Toggle) {
        notes.push("One of its group always stays on, so it can't be a toggle.".into());
    }
    let mut rows = vec![first];
    // Otherwise the radio's own settings say what they are.
    if button.kind != Some(ButtonKind::Radio)
        && (button.on_colour.is_some() || button.off_colour.is_some())
    {
        rows.push(vec![
            Control::colour("On colour", button.on_colour.unwrap_or(0), move |colour| {
                set(ButtonEdit::OnColour(colour))
            }),
            Control::colour(
                "Off colour",
                button.off_colour.unwrap_or(0),
                move |colour| set(ButtonEdit::OffColour(colour)),
            ),
        ]);
    }
    Layout {
        rows,
        notes,
        ..Layout::default()
    }
}

/// Whether the button's group, if it had one, always keeps a button on.
fn would_be_always_on(button: &Button, model: &Described) -> bool {
    let group = button.group.filter(|group| *group != 0);
    group.is_some_and(|group| model.always_on[usize::from(group) - 1])
}

fn group_form(model: &Described, number: u8) -> Layout {
    let radio = model.radio;
    let members = members(model, number);
    let Some(&first) = members.first() else {
        return Layout {
            notes: vec!["No button is in this group now.".into()],
            ..Layout::default()
        };
    };
    let first = first.number;
    let always_on = model.always_on[usize::from(number) - 1];
    let now = group_start(&members);
    let mut starts = Vec::new();
    if !always_on {
        starts.push(GroupStart::Off);
    }
    let two_positions = |button: &&&Button| button.kind == Some(ButtonKind::TwoPositions);
    let buttons = members.iter().filter(two_positions);
    starts.extend(buttons.map(|button| GroupStart::Button(button.number)));
    starts.push(GroupStart::Previous);
    let starts = starts.into_iter();
    let starts = starts.map(|start| Choice::new(group_start_text(start, model), start));
    let starts = form::with_current(starts.collect(), now, || group_start_text(now, model));
    let start = Control::choose("At startup", starts, &now, move |chosen| {
        move |model: &mut Model| {
            let (button, start) = match (chosen, now) {
                (GroupStart::Button(button), _) => (button, ButtonStart::On),
                (GroupStart::Previous, _) => (first, ButtonStart::Previous),
                (GroupStart::Off, GroupStart::Button(button)) => (button, ButtonStart::Off),
                (GroupStart::Off, _) => (first, ButtonStart::Off),
            };
            model.edit_button(button, ButtonEdit::Start(start), radio)
        }
    });
    let mut controls = vec![start];
    let mut notes = Vec::new();
    // A toggle goes off when it is let go.
    if (members.iter()).any(|button| button.kind == Some(ButtonKind::Toggle)) {
        notes.push("A group with a toggle can't always keep one on.".into());
    } else {
        controls.push(Control::check(
            "Always on",
            "One of them always stays on",
            always_on,
            move |on| move |model: &mut Model| model.set_always_on(number, on, radio),
        ));
    }
    Layout {
        rows: vec![controls],
        notes,
        ..Layout::default()
    }
}
