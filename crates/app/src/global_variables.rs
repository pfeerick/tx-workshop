// SPDX-License-Identifier: GPL-3.0-or-later

//! The Global variables screen.

use tx_workshop_model::{
    FLIGHT_MODES, GlobalValue, GlobalVariable, GlobalVariableEdit, MAX_GLOBAL_VALUE,
    MAX_GLOBAL_VARIABLE_NAME_BYTES, Model, Part,
};

use crate::document::Document;
use crate::entry_form::{Action, Control, Layout};
use crate::entry_table::{Page, Row};
use crate::flight_modes;
use crate::form::{self, Choice};
use crate::number::Format;

pub static PAGE: Page = Page {
    part: Part::GlobalVariables,
    id: "variable",
    columns: &[
        ("Variable", 72.),
        ("Name", 56.),
        ("Lowest", 72.),
        ("Highest", 72.),
        ("Values", 0.),
    ],
    heading,
    rows,
    form,
    add: None,
};

/// The flight modes as the titles of the controls for their values.
const MODE_TITLES: [(&str, &str); FLIGHT_MODES] = [
    ("FM0", "Value in FM0"),
    ("FM1", "Value in FM1"),
    ("FM2", "Value in FM2"),
    ("FM3", "Value in FM3"),
    ("FM4", "Value in FM4"),
    ("FM5", "Value in FM5"),
    ("FM6", "Value in FM6"),
    ("FM7", "Value in FM7"),
    ("FM8", "Value in FM8"),
];

pub fn value(variable: &GlobalVariable, value: GlobalValue) -> String {
    match value {
        GlobalValue::Own(number) => Format::of_variable(variable).with_unit(number),
        GlobalValue::Of(mode) => format!("as in FM{mode}"),
        GlobalValue::Unknown(number) => format!("unknown ({number})"),
    }
}

/// The value in FM0, and in the modes that have something else.
fn values(variable: &GlobalVariable) -> String {
    let modes = variable.values.iter().enumerate();
    let texts: Vec<_> = modes
        .filter(|(mode, own)| *mode == 0 || **own != GlobalValue::Of(0))
        .map(|(mode, own)| format!("FM{mode} {}", value(variable, *own)))
        .collect();
    texts.join(", ")
}

/// The variable without its values, which are stored with the flight modes.
pub fn summary(variable: &GlobalVariable) -> String {
    let format = Format::of_variable(variable);
    let (low, high) = (variable.min, variable.max);
    let mut parts = vec![format!(
        "{} to {}",
        format.with_unit(low),
        format.with_unit(high)
    )];
    if variable.one_decimal {
        parts.push("one decimal".into());
    }
    if variable.popup {
        parts.push("shows changes".into());
    }
    if !variable.name.is_empty() {
        parts.push(format!("“{}”", variable.name));
    }
    parts.join(", ")
}

fn is_used(variable: &GlobalVariable) -> bool {
    let fm0 = variable.values[0] == GlobalValue::Own(0);
    let others = variable.values[1..].iter();
    !fm0 || !variable.name.is_empty() || others.into_iter().any(|own| *own != GlobalValue::Of(0))
}

fn heading(document: &Document) -> String {
    let variables = &document.described().variables;
    let used = variables.iter().filter(|v| is_used(v)).count();
    format!("{used} of {} have a name or a value", variables.len())
}

fn rows(document: &Document) -> Vec<Row> {
    let variables = document.described().variables.iter();
    variables
        .map(|variable| {
            let format = Format::of_variable(variable);
            let title = format!("GV{}", variable.number + 1);
            let limits = variable.limits();
            let outside = (variable.values.iter())
                .any(|value| matches!(value, GlobalValue::Own(own) if !limits.contains(own)));
            let warnings = outside.then(|| "A value is outside the variable's limits.".to_owned());
            Row {
                number: variable.number,
                summary: format!("{title}: {}, {}", values(variable), summary(variable)),
                cells: vec![
                    title,
                    variable.name.clone(),
                    format.with_unit(variable.min),
                    format.with_unit(variable.max),
                    values(variable),
                ],
                tags: Vec::new(),
                warnings: warnings.into_iter().collect(),
                curve: None,
                used: is_used(variable),
            }
        })
        .collect()
}

/// What a variable is in a flight mode in the end, if it follows other modes.
fn followed(variable: &GlobalVariable, mode: usize) -> i32 {
    let mut value = variable.values[mode];
    // Modes that follow each other never lead to a number.
    for _ in 0..FLIGHT_MODES {
        match value {
            GlobalValue::Own(number) => return number,
            GlobalValue::Of(other) => value = variable.values[usize::from(other)],
            GlobalValue::Unknown(_) => break,
        }
    }
    0
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let radio = model.radio;
    let Some(variable) = model.variables.get(usize::from(number)) else {
        return Layout::default();
    };
    let format = Format::of_variable(variable);
    let set = move |edit| move |model: &mut Model| model.edit_global_variable(number, edit, radio);
    let set_value = move |mode, value| {
        move |model: &mut Model| model.set_global_value(number, mode, value, radio)
    };
    let limit = |title, now, edit: fn(i32) -> GlobalVariableEdit| {
        Control::text(title, format.text(now), format.unit(), move |text| {
            Ok(set(edit(format.parse(text)?)))
        })
    };
    let check = |title, label, on, edit: fn(bool) -> GlobalVariableEdit| {
        Control::check(title, label, on, move |on| set(edit(on)))
    };
    let mut rows = vec![
        vec![
            Control::name(
                "Name",
                &variable.name,
                MAX_GLOBAL_VARIABLE_NAME_BYTES,
                move |name| set(GlobalVariableEdit::Name(name)),
            ),
            limit("Lowest", variable.min, GlobalVariableEdit::Min),
            limit("Highest", variable.max, GlobalVariableEdit::Max),
        ],
        vec![
            check(
                "Numbers",
                "One decimal",
                variable.one_decimal,
                GlobalVariableEdit::OneDecimal,
            ),
            check(
                "Unit",
                "Percent",
                variable.percent,
                GlobalVariableEdit::Percent,
            ),
            check(
                "On the radio",
                "Show changes",
                variable.popup,
                GlobalVariableEdit::Popup,
            ),
        ],
    ];
    let mut notes = vec![format!(
        "The limits can go from {} to {}.",
        format.text(-MAX_GLOBAL_VALUE),
        format.text(MAX_GLOBAL_VALUE)
    )];
    if let Some(problem) = document.model().problem(Part::FlightModes) {
        notes.push(format!(
            "The values are stored with the flight modes, which can't be edited: {problem}."
        ));
        return Layout {
            rows,
            notes,
            drawing: None,
            buttons: Vec::new(),
        };
    }

    let limits = variable.limits();
    let mut values = Vec::new();
    for (mode, now) in variable.values.iter().enumerate() {
        let (title, value_title) = MODE_TITLES[mode];
        let mode_number = mode as u8;
        let mut controls = Vec::new();
        if mode > 0 {
            let start = followed(variable, mode).clamp(*limits.start(), *limits.end());
            let own = match now {
                GlobalValue::Own(_) => *now,
                _ => GlobalValue::Own(start),
            };
            let others = (0..FLIGHT_MODES as u8).filter(|other| *other != mode_number);
            let others = others.map(|other| {
                let label = flight_modes::label(&model.flight_modes, other);
                Choice::new(format!("As in {label}"), GlobalValue::Of(other))
            });
            let choices: Vec<_> = std::iter::once(Choice::new("Its own value", own))
                .chain(others)
                .collect();
            let choices = form::with_current(choices, *now, || value(variable, *now));
            controls.push(Control::choose(title, choices, now, move |value| {
                set_value(mode_number, value)
            }));
        }
        if let GlobalValue::Own(own) = now {
            controls.push(Control::text(
                value_title,
                format.text(*own),
                format.unit(),
                move |text| {
                    Ok(set_value(
                        mode_number,
                        GlobalValue::Own(format.parse(text)?),
                    ))
                },
            ));
        }
        values.push(controls);
    }
    let others = values.split_off(1);
    rows.extend(values);
    rows.extend(form::side_by_side(others, 2));
    let buttons = vec![
        Action::new(
            "Reset the values",
            "Makes it 0 in FM0, and has the other modes use that",
            false,
            move || move |model: &mut Model| model.reset_global_variable(number, radio),
        ),
        Action::new(
            "Make all values 0",
            "Gives every flight mode its own 0",
            false,
            move || move |model: &mut Model| model.clear_global_variable(number, radio),
        ),
    ];
    Layout {
        rows,
        notes,
        drawing: None,
        buttons,
    }
}
