// SPDX-License-Identifier: GPL-3.0-or-later

//! The Flight modes screen.

use tx_workshop_model::{FlightModeEdit, Model, Part, TrimUse};

use crate::describe::flight_modes::{label, summary, trim_titles, trim_use, trims};
use crate::describe::{self};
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
    add: None,
    line: None,
};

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
                conflict: None,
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
    let mut first = vec![Control::name(
        "Name",
        &mode.name,
        radio.flight_mode_name_bytes,
        move |name| set(FlightModeEdit::Name(name)),
    )];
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
        picture: None,
        notice: None,
        conflict: None,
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
