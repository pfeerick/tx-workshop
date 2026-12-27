// SPDX-License-Identifier: GPL-3.0-or-later

//! The Mixer scripts screen, which the radio's manual calls custom scripts.

use tx_workshop_model::{
    MAX_SCRIPT_LINKS, MAX_SCRIPT_NAME_BYTES, MixerScript, MixerScriptEdit, Model, Part,
    ScriptInput, ScriptState, ScriptValue, Source, SourceKind,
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
        ScriptValue::Stored(number) => format!("{name} {number}"),
    }
}

/// Whether someone gave the input a value.
fn is_set(input: &ScriptInput) -> bool {
    match &input.value {
        ScriptValue::Number { value, usual, .. } => value != usual,
        ScriptValue::Source(source) => source.kind != SourceKind::None,
        ScriptValue::Stored(number) => *number != 0,
    }
}

fn contents(script: &MixerScript, model: &Described) -> String {
    match script.state {
        ScriptState::Unused => return "---".into(),
        ScriptState::NoFile => return "The file isn't on the card".into(),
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
                        radio has room for. The simulated radio crashes when it loads such a \
                        model, and a real one may too.";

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
                    "{name} has an inverted source, which always gives 0."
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
        Choice::new(name.clone(), Some(name))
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
                let sources = (document.model()).logical_source_choices(document.hardware());
                let sources = sources.into_iter().filter(|source| !source.inverted);
                let sources = sources.map(|source| Choice::new(model.names.label(&source), source));
                let sources: Vec<Choice<Source>> =
                    form::with_current(sources.collect(), source.clone(), || {
                        model.names.label(source)
                    });
                Control::choose(title, sources, source, move |source| {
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
            "The app can't tell what this script asks for. The inputs are the numbers in the \
             model's file: the difference from the usual number, or a source's place in the \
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
