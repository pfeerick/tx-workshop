// SPDX-License-Identifier: GPL-3.0-or-later

//! The Heli screen: the mix for a swashplate, with the radio's names.

use std::rc::Rc;

use tx_workshop_model::{
    HelicopterEdit, Model, Page as RadioPage, Part, SWASH_RINGS, SWASH_WEIGHTS, SourceKind,
    SwashControl, Swashplate,
};

use crate::describe::Described;
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice, whole_number};

pub static PAGE: Page = Page {
    part: Part::Helicopter,
    id: "heli",
    columns: &[("Settings", 120.), ("Now", 0.)],
    heading: |_| "For flybarred helicopters, whose receiver moves the swashplate.".into(),
    rows,
    form,
    add: None,
};

const SWASH: u8 = 1;

fn swash_type(swashplate: Option<Swashplate>) -> &'static str {
    match swashplate {
        Some(Swashplate::Off) => "Off",
        Some(Swashplate::Degrees120) => "120",
        Some(Swashplate::Degrees120Turned) => "120X",
        Some(Swashplate::Degrees140) => "140",
        Some(Swashplate::Degrees90) => "90",
        None => "Unknown",
    }
}

fn control_name(control: SwashControl) -> &'static str {
    match control {
        SwashControl::Collective => "Coll. pitch",
        SwashControl::Aileron => "Lateral cyc.",
        SwashControl::Elevator => "Long. cyc.",
    }
}

/// For its source and its weight.
fn titles(control: SwashControl) -> [&'static str; 2] {
    match control {
        SwashControl::Collective => ["Coll. pitch source", "Coll. pitch weight"],
        SwashControl::Aileron => ["Lateral cyc. source", "Lateral cyc. weight"],
        SwashControl::Elevator => ["Long. cyc. source", "Long. cyc. weight"],
    }
}

pub fn summaries(model: &Described) -> Vec<(u8, &'static str, String)> {
    let helicopter = &model.helicopter;
    let mut parts = vec![match helicopter.swashplate {
        Some(Swashplate::Off) => "Off".to_owned(),
        swashplate => format!("Swash type {}", swash_type(swashplate)),
    }];
    if helicopter.ring != 0 {
        parts.push(format!("swash ring {}", helicopter.ring));
    }
    if helicopter.swashplate != Some(Swashplate::Off) {
        parts.extend(helicopter.inputs.iter().map(|input| {
            let source = model.names.label(&input.source);
            let name = control_name(input.control);
            format!("{name} {source} {}%", input.weight)
        }));
    }
    vec![(SWASH, "Heli", parts.join(", "))]
}

fn warnings(document: &Document) -> Vec<String> {
    let model = document.described();
    let mut warnings = Vec::new();
    if model.helicopter.swashplate == Some(Swashplate::Off) {
        return warnings;
    }
    let misread = model.helicopter.misread_controls(model.radio);
    if !misread.is_empty() {
        let names: Vec<_> = misread.into_iter().map(control_name).collect();
        warnings.push(format!(
            "The radio can't use the source of {}. It would take another one, or none.",
            names.join(", ")
        ));
    }
    if document.is_hidden(RadioPage::Helicopter) {
        warnings.push(
            "This does nothing, because Heli is off in Enabled features or in the radio's own \
             settings."
                .into(),
        );
    }
    warnings
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let rows = summaries(model).into_iter();
    rows.map(|(number, label, text)| Row {
        warnings: warnings(document),
        used: model.helicopter.swashplate != Some(Swashplate::Off),
        ..Row::setting(number, label.into(), text)
    })
    .collect()
}

fn form(document: &Document, _: u8) -> Layout {
    let model = document.described();
    let helicopter = &model.helicopter;
    let radio = model.radio;
    let set = move |edit| move |model: &mut Model| model.edit_helicopter(edit, radio);
    let types = [
        Swashplate::Off,
        Swashplate::Degrees120,
        Swashplate::Degrees120Turned,
        Swashplate::Degrees140,
        Swashplate::Degrees90,
    ];
    let types = types.map(|each| Choice::new(swash_type(Some(each)), Some(each)));
    let types = form::with_current(types.into(), helicopter.swashplate, || "Unknown".into());
    let ring = helicopter.ring.to_string();
    let mut rows = vec![vec![
        Control::choose("Swash type", types, &helicopter.swashplate, move |each| {
            set(HelicopterEdit::Swashplate(each.unwrap_or(Swashplate::Off)))
        })
        .medium(),
        Control::text("Swash ring", ring, "", move |text| {
            Ok(set(HelicopterEdit::Ring(whole_number(text, &SWASH_RINGS)?)))
        }),
    ]];
    let mut notes = vec![
        "The ring limits how far the elevator and the ailerons can go together. 0 is no limit."
            .into(),
    ];
    if helicopter.swashplate != Some(Swashplate::Off) {
        let names = Rc::new(model.names.clone());
        for input in [2, 1, 0].map(|place| &helicopter.inputs[place]) {
            let control = input.control;
            let [source_title, weight_title] = titles(control);
            let sources = document.model().swash_source_choices(&model.hardware);
            let sources = sources.into_iter().map(|source| match source.kind {
                SourceKind::None => Choice::new("---", source),
                _ => Choice::new(names.label(&source), source),
            });
            let sources = form::with_current(sources.collect(), input.source.clone(), || {
                names.label(&input.source)
            });
            let weight = input.weight.to_string();
            let present = input.source.clone();
            rows.push(vec![
                Control::choose(source_title, sources, &input.source, move |source| {
                    let present = present.clone();
                    move |model: &mut Model| match source == present {
                        true => Ok(()),
                        false => set(HelicopterEdit::Source(control, source))(model),
                    }
                }),
                Control::text(weight_title, weight, "%", move |text| {
                    let weight = whole_number(text, &SWASH_WEIGHTS)?;
                    Ok(set(HelicopterEdit::Weight(control, weight)))
                }),
            ]);
        }
        notes.push(
            "The results are the sources CYC1, CYC2 and CYC3. Each needs a mix to reach a \
             channel. A negative weight turns the control around."
                .into(),
        );
    }
    notes.extend(warnings(document));
    Layout {
        rows,
        notes,
        ..Layout::default()
    }
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;
    use crate::test_card::TestCard;

    #[test]
    fn warns_about_sources_and_a_hidden_page() {
        let card = TestCard::new();
        let swash = "swashR:\n   type: TYPE_120\n   value: 0\n   collectiveSource: ch(27)\n   \
                     elevatorSource: Ele\n   elevatorWeight: -50\n";
        card.write(&format!("{}{swash}", card.read()));
        let document = |radio: &[u8]| {
            let settings = RadioSettings::from_bytes(radio);
            let row = rows(&Document::new(card.model(), &settings)).remove(0);
            (row.summary, row.warnings)
        };
        let (summary, warnings) = document(b"board: t15\n");
        assert_eq!(
            summary,
            "Heli: Swash type 120, Coll. pitch CH28 0%, Lateral cyc. --- 0%, Long. cyc. Ele -50%"
        );
        assert_eq!(warnings.len(), 1);
        assert_eq!(document(b"board: t15\nmodelHeliDisabled: 1\n").1.len(), 2);
        assert_eq!(document(b"board: tx16s\n").1, Vec::<String>::new());
    }
}
