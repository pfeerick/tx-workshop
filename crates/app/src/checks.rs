// SPDX-License-Identifier: GPL-3.0-or-later

//! The Pre-start checks screen.

use std::rc::Rc;

use tx_workshop_model::{
    CheckEdit, CheckedSwitch, KNOB_CHECK_STEPS, KnobChecks, Model, Part, Position, SwitchKind,
    SwitchLetter,
};

use crate::describe::Described;
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};

pub static PAGE: Page = Page {
    part: Part::Checks,
    id: "check",
    columns: &[("Check", 120.), ("Now", 0.)],
    heading: |_| "What the radio checks when it starts or loads the model.".into(),
    rows,
    form,
    add: None,
};

const THROTTLE: u8 = 1;
const SWITCHES: u8 = 2;
const KNOBS: u8 = 3;
const CHECKLIST: u8 = 4;
#[cfg(test)]
pub const NUMBERS: [u8; 4] = [THROTTLE, SWITCHES, KNOBS, CHECKLIST];

/// In the order of [`SwitchLetter::ALL`].
const SWITCH_TITLES: [&str; SwitchLetter::ALL.len()] = [
    "SA", "SB", "SC", "SD", "SE", "SF", "SG", "SH", "SI", "SJ", "SK", "SL", "SM", "SN", "SO", "SP",
    "SQ", "SR",
];
const BUTTON_TITLES: [&str; 6] = ["SW1", "SW2", "SW3", "SW4", "SW5", "SW6"];
/// The titles of the knobs' places, in the order of the radio's knobs.
const PLACE_TITLES: [&str; 12] = [
    "Place 1", "Place 2", "Place 3", "Place 4", "Place 5", "Place 6", "Place 7", "Place 8",
    "Place 9", "Place 10", "Place 11", "Place 12",
];

fn title(switch: CheckedSwitch) -> Option<&'static str> {
    match switch {
        CheckedSwitch::Switch(letter) => {
            let place = SwitchLetter::ALL
                .iter()
                .position(|other| *other == letter)?;
            Some(SWITCH_TITLES[place])
        }
        CheckedSwitch::Button(number) => {
            let place = usize::from(number).checked_sub(1)?;
            BUTTON_TITLES.get(place).copied()
        }
    }
}

/// Such as `SA↓ Flaps`.
fn position(switch: CheckedSwitch, position: Position, model: &Described) -> String {
    let kind = match switch {
        CheckedSwitch::Switch(letter) => SwitchKind::Position(letter, position),
        CheckedSwitch::Button(number) => SwitchKind::Button {
            number,
            on: position == Position::Down,
        },
    };
    model.names.switch_label(&kind.into())
}

/// Knobs are stored in 64 steps each way.
fn percent(steps: i32) -> i32 {
    (f64::from(steps) * 100. / f64::from(KNOB_CHECK_STEPS)).round() as i32
}

fn steps(percent: i32) -> i32 {
    (f64::from(percent) * f64::from(KNOB_CHECK_STEPS) / 100.).round() as i32
}

fn whole_percent(text: &str) -> Result<i32, String> {
    let number = text.trim().parse().ok();
    number
        .filter(|number| (-100..=100).contains(number))
        .ok_or_else(|| "Type a whole number from -100 to 100".into())
}

/// Each kind of check with what it says now.
pub fn summaries(model: &Described) -> Vec<(u8, &'static str, String)> {
    let checks = &model.checks;
    let throttle = match (checks.throttle, checks.has_throttle_place) {
        (false, _) => "Not checked".into(),
        (true, false) => "At idle".into(),
        (true, true) => format!("At {}%", checks.throttle_place),
    };
    let switches = checks.switches.iter();
    let switches: Vec<_> = switches
        .filter_map(|(switch, at)| at.map(|at| position(*switch, at, model)))
        .collect();
    let switches = match switches.is_empty() {
        true => "None checked".into(),
        false => switches.join(", "),
    };
    let knobs = checks.knobs.iter().filter(|check| check.is_checked);
    let knobs: Vec<_> = knobs
        .map(|check| {
            let name = model.names.label(&tx_workshop_model::Source::from(
                tx_workshop_model::SourceKind::Knob(check.knob),
            ));
            match checks.knob_checks {
                Some(KnobChecks::Automatic) => name,
                _ => format!("{name} at {}%", percent(check.place)),
            }
        })
        .collect();
    let knobs = match (checks.knob_checks, knobs.is_empty()) {
        (Some(KnobChecks::Off), _) | (Some(_), true) => "None checked".into(),
        (Some(KnobChecks::On), false) => knobs.join(", "),
        (Some(KnobChecks::Automatic), false) => {
            format!("{}, where they were last", knobs.join(", "))
        }
        (None, _) => "Unknown".into(),
    };
    let checklist = match (checks.shows_checklist, checks.has_boxes) {
        (false, _) => "Not shown",
        (true, false) => "Shown",
        (true, true) => "Shown, interactive",
    };
    vec![
        (THROTTLE, "Throttle state", throttle),
        (SWITCHES, "Switches", switches),
        (KNOBS, "Pots & sliders", knobs),
        (CHECKLIST, "Checklist", checklist.into()),
    ]
}

fn rows(document: &Document) -> Vec<Row> {
    let rows = summaries(document.described()).into_iter();
    rows.map(|(number, label, text)| Row::setting(number, label.into(), text))
        .collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let checks = &model.checks;
    let hardware = Rc::new(model.hardware.clone());
    let set = move |edit| {
        let hardware = hardware.clone();
        move |model: &mut Model| model.edit_check(edit, &hardware)
    };
    let check = |title, label, on, edit: fn(bool) -> CheckEdit| {
        let set = set.clone();
        Control::check(title, label, on, move |on| set(edit(on)))
    };
    match number {
        THROTTLE => {
            let mut controls = vec![check(
                "Throttle state",
                "Check the throttle",
                checks.throttle,
                CheckEdit::Throttle,
            )];
            if checks.throttle {
                controls.push(check(
                    "Custom position?",
                    "Not at idle, but at",
                    checks.has_throttle_place,
                    CheckEdit::HasThrottlePlace,
                ));
            }
            if checks.throttle && checks.has_throttle_place {
                let place = checks.throttle_place.to_string();
                controls.push(Control::text("Position", place, "%", move |text| {
                    Ok(set(CheckEdit::ThrottlePlace(whole_percent(text)?)))
                }));
            }
            Layout {
                rows: vec![controls],
                ..Layout::default()
            }
        }
        SWITCHES => {
            let controls = checks.switches.iter().filter_map(|(switch, at)| {
                let (switch, title) = (*switch, title(*switch)?);
                let positions = switch.positions(&model.hardware).iter();
                let choices = std::iter::once(Choice::new("Not checked", None)).chain(
                    positions.map(|at| Choice::new(position(switch, *at, model), Some(*at))),
                );
                let choices = form::with_current(choices.collect(), *at, || {
                    at.map_or_else(String::new, |at| position(switch, at, model))
                });
                let set = set.clone();
                Some(vec![
                    Control::choose(title, choices, at, move |at| {
                        set(CheckEdit::Switch(switch, at))
                    })
                    .medium(),
                ])
            });
            Layout {
                rows: form::side_by_side(controls.collect(), 4),
                notes: vec![
                    "A switch that goes back by itself, or that the radio doesn't use, can't be \
                     checked."
                        .into(),
                ],
                ..Layout::default()
            }
        }
        KNOBS => {
            let modes = [
                (KnobChecks::Off, "OFF"),
                (KnobChecks::On, "ON"),
                (KnobChecks::Automatic, "AUTO (where they were last)"),
            ];
            let modes = modes.map(|(mode, label)| Choice::new(label, Some(mode)));
            let modes = form::with_current(modes.into(), checks.knob_checks, || "Unknown".into());
            let mode = {
                let set = set.clone();
                Control::choose("Pots & sliders", modes, &checks.knob_checks, move |mode| {
                    set(CheckEdit::KnobChecks(mode.unwrap_or(KnobChecks::Off)))
                })
            };
            let mut rows = vec![vec![mode.wide()]];
            if checks.knob_checks != Some(KnobChecks::Off) {
                let knobs = checks.knobs.iter().zip(PLACE_TITLES);
                let knobs = knobs.filter_map(|(check, place_title)| {
                    let knob = check.knob;
                    let place = model.radio.knob(knob)?;
                    let on = set.clone();
                    let mut controls = vec![Control::check(
                        place.label,
                        "Check it",
                        check.is_checked,
                        move |is_on| on(CheckEdit::Knob(knob, is_on)),
                    )];
                    if check.is_checked && checks.knob_checks == Some(KnobChecks::On) {
                        let (set, text) = (set.clone(), percent(check.place).to_string());
                        controls.push(Control::text(place_title, text, "%", move |text| {
                            let place = steps(whole_percent(text)?);
                            Ok(set(CheckEdit::KnobPlace(knob, place)))
                        }));
                    }
                    Some(controls)
                });
                rows.extend(form::side_by_side(knobs.collect(), 3));
            }
            Layout {
                rows,
                ..Layout::default()
            }
        }
        CHECKLIST => {
            let mut controls = vec![check(
                "Display checklist",
                "Show it",
                checks.shows_checklist,
                CheckEdit::ShowsChecklist,
            )];
            if checks.shows_checklist {
                controls.push(check(
                    "Interactive checklist",
                    "Lines that start with = are boxes to tick",
                    checks.has_boxes,
                    CheckEdit::HasBoxes,
                ));
            }
            Layout {
                rows: vec![controls],
                notes: vec!["The checklist is a text file next to the model on the card.".into()],
                ..Layout::default()
            }
        }
        _ => Layout::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_of_a_knob_keeps_its_place() {
        for step in -KNOB_CHECK_STEPS..=KNOB_CHECK_STEPS {
            assert_eq!(steps(percent(step)), step);
        }
    }

    #[test]
    fn switches_have_their_own_titles() {
        for letter in SwitchLetter::ALL {
            let switch = CheckedSwitch::Switch(letter);
            assert_eq!(title(switch), Some(letter.to_string().as_str()));
        }
        assert_eq!(title(CheckedSwitch::Button(6)), Some("SW6"));
    }
}
