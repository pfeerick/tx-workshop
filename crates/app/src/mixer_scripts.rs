// SPDX-License-Identifier: GPL-3.0-or-later

//! The Mixer scripts screen, which the radio's manual calls custom scripts.

use tx_workshop_model::{
    MAX_SCRIPT_LINKS, MAX_SCRIPT_NAME_BYTES, MixerScript, MixerScriptEdit, Model, Part,
    ScriptInput, ScriptState, ScriptValue, SourceKind, Support,
};

use crate::describe::Described;
use crate::document::Document;
use crate::entry_form::{Action, Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};
use crate::parts;

pub static PAGE: Page = Page {
    part: Part::Scripts,
    id: "script",
    columns: &[
        ("Script", 64.),
        ("Name", 72.),
        ("File", 80.),
        ("Inputs and outputs", 0.),
    ],
    heading,
    rows,
    form,
    add: None,
};

/// The controls of the inputs go by these, because scripts name theirs as they
/// like.
const INPUTS: [&str; 6] = [
    "Input 1", "Input 2", "Input 3", "Input 4", "Input 5", "Input 6",
];

/// The number of the row for a script, which the library counts from 0.
fn row_number(script: &MixerScript) -> u8 {
    script.number + 1
}

fn title(script: &MixerScript) -> String {
    format!("LUA{}", row_number(script))
}

fn input_name(input: &ScriptInput, index: usize) -> &str {
    match input.name.as_str() {
        "" => INPUTS.get(index).copied().unwrap_or("Input"),
        name => name,
    }
}

fn input_text(input: &ScriptInput, index: usize, model: &Described) -> String {
    let name = input_name(input, index);
    match &input.value {
        ScriptValue::Number { value, .. } => format!("{name} {value}"),
        ScriptValue::Source(source) => format!("{name} {}", model.names.label(source)),
        ScriptValue::NumberedSource(number) => format!("{name} source number {number}"),
        ScriptValue::Stored(number) => format!("{name} {number}"),
    }
}

/// Whether someone gave the input a value.
fn is_set(input: &ScriptInput) -> bool {
    match &input.value {
        ScriptValue::Number { value, usual, .. } => value != usual,
        ScriptValue::Source(source) => source.kind != SourceKind::None,
        ScriptValue::NumberedSource(_) => true,
        ScriptValue::Stored(number) => *number != 0,
    }
}

fn contents(script: &MixerScript, model: &Described) -> String {
    match script.state {
        ScriptState::Unused => return "---".into(),
        ScriptState::NoFile => return "The file isn't on the card".into(),
        ScriptState::Faulty => return "The script has a mistake".into(),
        ScriptState::Unclear | ScriptState::Known => {}
    }
    let inputs = script.inputs.iter().enumerate();
    let inputs = inputs.filter(|(_, input)| script.state == ScriptState::Known || is_set(input));
    let inputs: Vec<_> = inputs
        .map(|(index, input)| input_text(input, index, model))
        .collect();
    let mut text = inputs.join(", ");
    if !script.outputs.is_empty() {
        if !text.is_empty() {
            text += " → ";
        }
        text += &script.outputs.join(", ");
    }
    text
}

pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let scripts = model.scripts.iter();
    scripts
        .map(|script| {
            let mut text = contents(script, model);
            if script.state != ScriptState::Unused {
                text = format!("{}: {text}", script.file);
            }
            if !script.name.is_empty() {
                text += &format!(", “{}”", script.name);
            }
            (row_number(script), title(script), text)
        })
        .collect()
}

fn links(script: &MixerScript) -> usize {
    match script.state {
        ScriptState::Known => script.inputs.len() + script.outputs.len(),
        _ => 0,
    }
}

const TOO_MANY: &str = "The scripts of this model have more inputs and outputs together than the \
                        radio has room for, which can make it crash.";

fn heading(document: &Document) -> String {
    let scripts = &document.described().scripts;
    let used = scripts
        .iter()
        .filter(|script| script.state != ScriptState::Unused);
    let links = document.model().script_links(document.hardware());
    let mut text = format!(
        "{} of {} scripts used, with {links} of at most {MAX_SCRIPT_LINKS} inputs and outputs.",
        used.count(),
        scripts.len(),
    );
    if links > MAX_SCRIPT_LINKS {
        text = format!("{text} {TOO_MANY}");
    }
    text
}

fn warnings(script: &MixerScript, model: &Described) -> Vec<String> {
    let mut warnings = Vec::new();
    let before = model.scripts.iter().take(usize::from(script.number) + 1);
    if links(script) > 0 && before.map(links).sum::<usize>() > MAX_SCRIPT_LINKS {
        warnings.push(TOO_MANY.to_owned());
    }
    if script.state == ScriptState::NoFile {
        warnings.push(format!(
            "The card has no {}.lua in SCRIPTS/MIXES. Mixes that use its outputs do nothing.",
            script.file
        ));
    }
    if script.state == ScriptState::Faulty {
        warnings.push(
            "This script's list of inputs or outputs has a mistake. The radio stops all scripts \
             because of it, also the good ones. Choose another file, or correct this one."
                .into(),
        );
    }
    for (index, input) in script.inputs.iter().enumerate() {
        let name = input_name(input, index);
        match &input.value {
            ScriptValue::Number { value, limits, .. } if !limits.contains(value) => {
                warnings.push(format!(
                    "{name} is outside its limits, {} to {}.",
                    limits.start(),
                    limits.end()
                ));
            }
            ScriptValue::Source(source) if source.inverted => {
                warnings.push(format!(
                    "{name} has an inverted source, so the script gets 0."
                ));
            }
            ScriptValue::Source(source) if source.support(model.radio) == Support::Missing => {
                warnings.push(format!(
                    "{name} has {source}, which this radio doesn't have, so the script gets 0."
                ));
            }
            ScriptValue::NumberedSource(number) => {
                warnings.push(format!(
                    "{name} has source number {number}, saved by other firmware. The app can't \
                     tell which source that is, and the radio may take it for another one. \
                     Choose the source again."
                ));
            }
            _ => {}
        }
    }
    warnings
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let summaries = summaries(model).into_iter();
    (model.scripts.iter().zip(summaries))
        .map(|(script, (number, title, text))| Row {
            cells: vec![
                title.clone(),
                script.name.clone(),
                script.file.clone(),
                contents(script, model),
            ],
            warnings: warnings(script, model),
            used: script.state != ScriptState::Unused,
            ..Row::setting(number, title, text)
        })
        .collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let scripts = &model.scripts;
    let Some(script) = scripts.iter().find(|script| row_number(script) == number) else {
        return Layout::default();
    };
    let number = script.number;
    let hardware = document.hardware().clone();
    let set = move |edit| {
        let hardware = hardware.clone();
        move |model: &mut Model| model.edit_mixer_script(number, edit, &hardware)
    };
    let is_used = script.state != ScriptState::Unused;
    let mut notes = Vec::new();

    let files = document.hardware().script_files();
    let own = files.unwrap_or_default().iter().map(|file| {
        let name = file.name.clone();
        let label = match file.is_faulty {
            true => format!("{name} (has a mistake)"),
            false => name.clone(),
        };
        Choice::new(label, Some(name))
    });
    let mut choices = vec![Choice::new("---", None)];
    choices.extend(own);
    let now = is_used.then(|| script.file.clone());
    let choices = form::with_current(choices, now.clone(), || script.file.clone());
    let file = Control::choose("File", choices, &now, {
        let set = set.clone();
        move |file: Option<String>| {
            let edit = file.map(|file| set(MixerScriptEdit::File(file)));
            move |model: &mut Model| match edit {
                Some(edit) => edit(model),
                None => model.clear_mixer_script(number),
            }
        }
    });
    let mut rows = vec![vec![file]];
    match files {
        None => notes.push("The scripts on the card can't be read.".into()),
        Some([]) => notes.push("The card has no scripts in SCRIPTS/MIXES.".into()),
        Some(_) => {}
    }
    if is_used {
        rows[0].push(Control::name(
            "Name",
            &script.name,
            MAX_SCRIPT_NAME_BYTES,
            {
                let set = set.clone();
                move |name| set(MixerScriptEdit::Name(name))
            },
        ));
        if !script.name.is_empty() || script.inputs.iter().any(is_set) {
            notes.push(
                "Choosing another file clears the name and the inputs, as on the radio.".into(),
            );
        }
        let uses = document
            .model()
            .mixer_script_uses(number, document.hardware());
        if !uses.is_empty() {
            notes.push(format!(
                "The {} use its outputs. They keep doing so if you remove it or choose another \
                 file, so change them too.",
                parts::names(&uses)
            ));
        }
    }

    let inputs = script.inputs.iter().enumerate().zip(INPUTS);
    let inputs = inputs.map(|((index, input), title)| {
        let place = index as u8;
        let set = set.clone();
        let control = match &input.value {
            ScriptValue::Number {
                value,
                limits,
                usual,
            } => {
                let limits = limits.clone();
                notes.push(format!(
                    "{}: {} to {}, usually {usual}.",
                    input_name(input, index),
                    limits.start(),
                    limits.end()
                ));
                Control::text(title, value.to_string(), "", move |text| {
                    let number = text.trim().parse().ok();
                    let number = number.filter(|number| limits.contains(number));
                    let number = number.ok_or_else(|| {
                        format!(
                            "Type a whole number from {} to {}",
                            limits.start(),
                            limits.end()
                        )
                    })?;
                    Ok(set(MixerScriptEdit::Number(place, number)))
                })
            }
            ScriptValue::Source(source) => {
                Control::plain_source(title, document, source, move |source| {
                    set(MixerScriptEdit::Source(place, source))
                })
            }
            ScriptValue::NumberedSource(number) => {
                let now = format!("Source number {number}, saved by other firmware");
                Control::new_source(title, document, now, move |source| {
                    set(MixerScriptEdit::Source(place, source))
                })
            }
            ScriptValue::Stored(stored) => {
                Control::text(title, stored.to_string(), "", move |text| {
                    let number = text.trim().parse();
                    let number = number
                        .map_err(|_| "Type a whole number from -32768 to 32767".to_owned())?;
                    Ok(set(MixerScriptEdit::Stored(place, number)))
                })
            }
        };
        vec![control.called(input_name(input, index).to_owned())]
    });
    let inputs: Vec<_> = inputs.collect();
    rows.extend(form::side_by_side(inputs, 3));

    if script.state == ScriptState::Unclear {
        notes.push(
            "The app can't tell what this script asks for. Inputs with a number have \
             it as in the model's file: the difference from the usual number, or a source's place in the \
             radio's list. Set them on the radio if you can."
                .into(),
        );
    }
    if !script.outputs.is_empty() {
        notes.push(format!(
            "Gives {}, which you can choose as sources, after the inputs.",
            parts::joined(&script.outputs)
        ));
    }
    if is_used {
        notes.push(
            "Put a normal mix before one that uses a script, in case the script stops.".into(),
        );
    }
    notes.extend(warnings(script, model));
    Layout {
        rows,
        notes,
        buttons: vec![
            Action::new(
                "Remove",
                "Removes this script. The others keep their numbers.",
                !is_used,
                move || move |model: &mut Model| model.clear_mixer_script(number),
            )
            .deleting(),
        ],
        ..Layout::default()
    }
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::{Card, Source};

    use super::*;
    use crate::test_card::TestCard;

    fn document(card: &TestCard) -> Document {
        let settings = Card::open(&card.folder).unwrap().radio_settings().unwrap();
        Document::new(card.model(), &settings)
    }

    #[test]
    fn warns_about_sources_and_scripts_that_will_not_work() {
        let card = TestCard::new();
        card.add_scripts();
        let folder = card.folder.join("SCRIPTS/MIXES");
        std::fs::write(folder.join("odd.lua"), "return { output = { 5 } }").unwrap();
        let input = |value: &str| {
            let input = format!(
                "name: \"Tail\"\n      inputs:\n         0:\n            u:\n               {value}"
            );
            card.read().replace("name: \"Tail\"", &input)
        };
        let warnings = |document: &Document| {
            let rows = rows(document).into_iter();
            rows.map(|row| row.warnings).collect::<Vec<_>>()
        };

        let plain = card.read();
        for (value, warning) in [
            ("source: \"!Thr\"", "inverted"),
            ("source: \"tele(-60)\"", "doesn't have"),
        ] {
            card.write(&input(value));
            let warnings = warnings(&document(&card));
            assert!(warnings[0].join(" ").contains(warning), "{warnings:?}");
            assert!(warnings[1][0].contains("mistake"), "{warnings:?}");
            card.write(&plain);
        }

        // Only the firmware that wrote a number knows its source.
        card.write(&input("value: 40").replace("semver: 3.1.0", "semver: 2.11.0"));
        let mut document = document(&card);
        assert!(warnings(&document)[0][0].contains("source number 40"));
        let source = Source::parse("Thr");
        let edit = MixerScriptEdit::Source(0, source);
        let hardware = document.hardware().clone();
        document
            .edit(|model| model.edit_mixer_script(0, edit, &hardware))
            .unwrap();
        assert!(warnings(&document)[0].is_empty());
    }
}
