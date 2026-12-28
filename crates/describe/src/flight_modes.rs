// SPDX-License-Identifier: GPL-3.0-or-later

//! Flight modes in words.

use tx_workshop_model::{FlightMode, FlightModeTrim, GlobalValue, RadioType, TRIMS, TrimUse};

use crate::Described;
use crate::global_variables;
use crate::number;

/// The trims as the titles of their controls, and of their values.
pub const TRIM_TITLES: [(&str, &str); TRIMS] = [
    ("Trim Rud", "Trim Rud value"),
    ("Trim Ele", "Trim Ele value"),
    ("Trim Thr", "Trim Thr value"),
    ("Trim Ail", "Trim Ail value"),
    ("Trim T5", "Trim T5 value"),
    ("Trim T6", "Trim T6 value"),
    ("Trim T7", "Trim T7 value"),
    ("Trim T8", "Trim T8 value"),
];

/// The same on a radio with a wheel and a trigger.
pub const CAR_TRIM_TITLES: [(&str, &str); 2] =
    [("Trim ST", "Trim ST value"), ("Trim TH", "Trim TH value")];

pub fn trim_titles(radio: &RadioType) -> &'static [(&'static str, &'static str)] {
    if radio.is_for_cars() {
        &CAR_TRIM_TITLES
    } else {
        &TRIM_TITLES[..usize::from(radio.trims).min(TRIMS)]
    }
}

/// Both names of a flight mode, such as `FM1 Landing`.
pub fn label(modes: &[FlightMode], number: u8) -> String {
    let name = modes.get(usize::from(number)).map_or("", |m| m.name.trim());
    match name {
        "" => format!("FM{number}"),
        name => format!("FM{number} {name}"),
    }
}

pub fn trim_use(uses: TrimUse, label: impl Fn(u8) -> String) -> String {
    match uses {
        TrimUse::Own => "Its own".into(),
        TrimUse::Of(mode) => format!("As in {}", label(mode)),
        TrimUse::AddedTo(mode) => format!("{} plus its own", label(mode)),
        TrimUse::ThreePosition => "None, buttons are a switch".into(),
        TrimUse::None => "None".into(),
        TrimUse::Unknown(number) => format!("Unknown ({number})"),
    }
}

pub fn is_plain(mode: u8, trim: &FlightModeTrim) -> bool {
    match mode {
        0 => trim.uses == TrimUse::Own && trim.value == 0,
        _ => trim.uses == TrimUse::Of(0),
    }
}

/// The trims that aren't as in a new model.
pub fn trims(mode: &FlightMode, model: &Described) -> Vec<String> {
    (mode.trims.iter().zip(trim_titles(model.radio)))
        .filter(|(trim, _)| !is_plain(mode.number, trim))
        .map(|(trim, (title, _))| {
            let text = match trim.uses {
                TrimUse::Own => trim.value.to_string(),
                TrimUse::AddedTo(other) => format!("FM{other} {:+}", trim.value),
                uses => trim_use(uses, |mode| format!("FM{mode}")).to_lowercase(),
            };
            let text = text.replace("fm", "FM");
            format!("{title}: {text}")
        })
        .collect()
}

pub fn summary(mode: &FlightMode, model: &Described) -> String {
    let mut parts = Vec::new();
    if mode.number != 0 {
        parts.push(match mode.switch.is_none() {
            true => "No switch".to_owned(),
            false => format!("when {}", model.names.switch_label(&mode.switch)),
        });
    }
    for (name, time) in [("fade in", mode.fade_in), ("fade out", mode.fade_out)] {
        if time != 0 {
            parts.push(format!("{name} {} s", number::seconds(time)));
        }
    }
    parts.extend(trims(mode, model));
    if !mode.name.is_empty() {
        parts.push(format!("“{}”", mode.name));
    }
    if parts.is_empty() {
        parts.push("Used when no other mode is".into());
    }
    parts.join(", ")
}

/// What the global variables are in a flight mode, if that is worth saying.
/// They are stored with it.
pub fn variables(mode: &FlightMode, model: &Described) -> Vec<String> {
    let plain = match mode.number {
        0 => GlobalValue::Own(0),
        _ => GlobalValue::Of(0),
    };
    (model.variables.iter())
        .filter_map(|variable| {
            let value = variable.values.get(usize::from(mode.number))?;
            let text = global_variables::value(variable, *value);
            (*value != plain).then(|| format!("GV{} {text}", variable.number + 1))
        })
        .collect()
}
