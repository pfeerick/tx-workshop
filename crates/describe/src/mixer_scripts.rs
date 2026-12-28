// SPDX-License-Identifier: GPL-3.0-or-later

//! Mixer scripts in words.

use tx_workshop_model::{MixerScript, ScriptInput, ScriptState, ScriptValue, SourceKind};

use crate::Described;

/// The controls of the inputs go by these, because scripts name theirs as they
/// like.
pub const INPUTS: [&str; 6] = [
    "Input 1", "Input 2", "Input 3", "Input 4", "Input 5", "Input 6",
];

/// The number of the row for a script, which the library counts from 0.
pub fn row_number(script: &MixerScript) -> u8 {
    script.number + 1
}

pub fn title(script: &MixerScript) -> String {
    format!("LUA{}", row_number(script))
}

pub fn input_name(input: &ScriptInput, index: usize) -> &str {
    match input.name.as_str() {
        "" => INPUTS.get(index).copied().unwrap_or("Input"),
        name => name,
    }
}

pub fn input_text(input: &ScriptInput, index: usize, model: &Described) -> String {
    format!("{} {}", input_name(input, index), input_value(input, model))
}

pub fn input_value(input: &ScriptInput, model: &Described) -> String {
    match &input.value {
        ScriptValue::Number { value, .. } => value.to_string(),
        ScriptValue::Source(source) => model.names.label(source),
        ScriptValue::NumberedSource(number) => format!("source number {number}"),
        ScriptValue::Stored(number) => number.to_string(),
    }
}

/// Whether someone gave the input a value.
pub fn is_set(input: &ScriptInput) -> bool {
    match &input.value {
        ScriptValue::Number { value, usual, .. } => value != usual,
        ScriptValue::Source(source) => source.kind != SourceKind::None,
        ScriptValue::NumberedSource(_) => true,
        ScriptValue::Stored(number) => *number != 0,
    }
}

pub fn contents(script: &MixerScript, model: &Described) -> String {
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
