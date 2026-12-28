// SPDX-License-Identifier: GPL-3.0-or-later

//! The checks before a flight in words.

use tx_workshop_model::{
    CheckedSwitch, KNOB_CHECK_STEPS, KnobChecks, Position, Source, SourceKind, SwitchKind,
};

use crate::Described;

pub const THROTTLE: u8 = 1;
pub const SWITCHES: u8 = 2;
pub const KNOBS: u8 = 3;
pub const CHECKLIST: u8 = 4;

/// Such as `SA↓ Flaps`.
pub fn position(switch: CheckedSwitch, position: Position, model: &Described) -> String {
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
pub fn percent(steps: i32) -> i32 {
    (f64::from(steps) * 100. / f64::from(KNOB_CHECK_STEPS)).round() as i32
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
            let name = model
                .names
                .label(&Source::from(SourceKind::Knob(check.knob)));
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
