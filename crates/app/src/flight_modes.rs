// SPDX-License-Identifier: GPL-3.0-or-later

//! The Flight modes screen.

use tx_workshop_model::{
    FlightMode, FlightModeEdit, FlightModeTrim, GlobalValue, MAX_FLIGHT_MODE_NAME_BYTES, Model,
    Part, TRIMS, TrimUse,
};

use crate::describe::{self, Described};
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};
use crate::number;

pub static PAGE: Page = Page {
    part: Part::FlightModes,
    id: "flight-mode",
    columns: &[
        ("Mode", 64.),
        ("Name", 104.),
        ("Switch", 104.),
        ("Fade in", 64.),
        ("Fade out", 64.),
    ],
    heading,
    rows,
    form,
};

/// The trims as the titles of their controls, and of their values.
const TRIM_TITLES: [(&str, &str); TRIMS] = [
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
const CAR_TRIM_TITLES: [(&str, &str); 2] =
    [("Trim ST", "Trim ST value"), ("Trim TH", "Trim TH value")];

fn trim_titles(radio: &tx_workshop_model::RadioType) -> &'static [(&'static str, &'static str)] {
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

fn trim_use(uses: TrimUse, label: impl Fn(u8) -> String) -> String {
    match uses {
        TrimUse::Own => "Its own".into(),
        TrimUse::Of(mode) => format!("As in {}", label(mode)),
        TrimUse::AddedTo(mode) => format!("{} plus its own", label(mode)),
        TrimUse::ThreePosition => "None, buttons are a switch".into(),
        TrimUse::None => "None".into(),
        TrimUse::Unknown(number) => format!("Unknown ({number})"),
    }
}

fn is_plain(mode: u8, trim: &FlightModeTrim) -> bool {
    match mode {
        0 => trim.uses == TrimUse::Own && trim.value == 0,
        _ => trim.uses == TrimUse::Of(0),
    }
}

/// The trims that aren't as in a new model.
fn trims(mode: &FlightMode, model: &Described) -> Vec<String> {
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
            let text = crate::global_variables::value(variable, *value);
            (*value != plain).then(|| format!("GV{} {text}", variable.number + 1))
        })
        .collect()
}

fn heading(document: &Document) -> String {
    let modes = &document.described().flight_modes;
    let used = modes[1..].iter().filter(|m| !m.switch.is_none()).count();
    format!(
        "The first mode from FM1 whose switch is on is used, otherwise FM0. {used} have a switch."
    )
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let modes = model.flight_modes.iter();
    modes
        .map(|mode| {
            let fade = |time| match time {
                0 => "---".to_owned(),
                time => format!("{} s", number::seconds(time)),
            };
            let missing = describe::missing(&[], &[&mode.switch], model.radio);
            Row {
                number: mode.number,
                cells: vec![
                    format!("FM{}", mode.number),
                    mode.name.clone(),
                    match mode.switch.is_none() {
                        true => "---".into(),
                        false => model.names.switch_label(&mode.switch),
                    },
                    fade(mode.fade_in),
                    fade(mode.fade_out),
                ],
                tags: trims(mode, model),
                warnings: form::missing(&missing, model.radio).into_iter().collect(),
                curve: None,
                used: mode.number == 0 || !mode.switch.is_none(),
                summary: format!("FM{}: {}", mode.number, summary(mode, model)),
            }
        })
        .collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let radio = model.radio;
    let Some(mode) = model.flight_modes.get(usize::from(number)) else {
        return Layout::default();
    };
    let set = move |edit| move |model: &mut Model| model.edit_flight_mode(number, edit, radio);
    let mut first = vec![Control::text("Name", mode.name.clone(), "", move |text| {
        let name = form::name(text, MAX_FLIGHT_MODE_NAME_BYTES)?;
        Ok(set(FlightModeEdit::Name(name)))
    })];
    if number != 0 {
        let change = move |switch| set(FlightModeEdit::Switch(switch));
        first.push(Control::switch(
            "Switch",
            document,
            "None",
            &mode.switch,
            change,
        ));
    }
    let fade = |title, time, edit: fn(u32) -> FlightModeEdit| {
        Control::text(title, number::seconds(time), "s", move |text| {
            Ok(set(edit(number::to_tenths(text)?)))
        })
    };
    first.push(fade("Fade in", mode.fade_in, FlightModeEdit::FadeIn));
    first.push(fade("Fade out", mode.fade_out, FlightModeEdit::FadeOut));

    let label = |mode| label(&model.flight_modes, mode);
    let mut trims = Vec::new();
    let titles = trim_titles(radio).iter().copied();
    for ((index, trim), (title, value_title)) in mode.trims.iter().enumerate().zip(titles) {
        let choices = TrimUse::choices(number).into_iter();
        let choices = choices.map(|uses| Choice::new(trim_use(uses, label), uses));
        let choices =
            form::with_current(choices.collect(), trim.uses, || trim_use(trim.uses, label));
        let mut controls = vec![Control::choose(title, choices, &trim.uses, move |uses| {
            set(FlightModeEdit::TrimUse(index, uses))
        })];
        if trim.uses.uses_value() {
            controls.push(Control::text(
                value_title,
                trim.value.to_string(),
                "",
                move |text| {
                    let value = text.trim().parse();
                    let value = value.map_err(|_| "Type a whole number".to_owned())?;
                    Ok(set(FlightModeEdit::TrimValue(index, value)))
                },
            ));
        }
        trims.push(controls);
    }
    let mut rows = vec![first];
    rows.extend(form::side_by_side(trims, 2));
    Layout {
        rows,
        notes: vec![
            "A change between two modes takes the old one's fade out or the new one's fade in, \
             whichever is longer."
                .into(),
        ],
        drawing: None,
        buttons: Vec::new(),
    }
}
