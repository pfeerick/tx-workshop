// SPDX-License-Identifier: GPL-3.0-or-later

//! The mixer scripts that a model runs, which the manual calls custom scripts.

use std::ops::RangeInclusive;

use crate::error::Error;
use crate::item::{check_name, normal_number};
use crate::mix::shorten;
use crate::names::{Source, SourceKind};
use crate::radios::{Hardware, RadioType};
use crate::script_file::{
    MAX_SCRIPT_FILE_BYTES, SCRIPT_INPUTS, SCRIPT_OUTPUTS, ScriptField, ScriptFieldKind, ScriptFile,
    is_file_name,
};
use crate::section::{Layout, Reader, Section, SectionKind};
use crate::source_number::{number_of, source_at};

/// The longest name that a model can give a script.
pub const MAX_SCRIPT_NAME_BYTES: usize = 6;
/// The most inputs and outputs that all scripts of a model can have together.
/// With one more, simulated radios crash when they start the scripts. Nobody
/// has tried it on a real one. See
/// [`Model::script_links`](crate::Model::script_links).
pub const MAX_SCRIPT_LINKS: usize = 32;

pub(crate) const SCRIPT_DATA: SectionKind = SectionKind {
    key: "scriptsData",
    layout: Layout::Numbered,
    values: &["file", "name"],
    nested: &[("inputs", &[])],
    texts: &["file", "name"],
    amounts: &[],
    written_by_radio: &[],
    normal: |_, text| match text {
        "NONE" => None,
        _ => normal_number(text),
    },
};

/// What is known about a model's script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptState {
    /// The model has none in this place.
    Unused,
    /// The card doesn't have the file. A mix that uses one of its outputs does
    /// nothing at all.
    NoFile,
    /// The names and types of its inputs and outputs aren't known: only running
    /// it would tell, or the card's files can't be read.
    Unclear,
    Known,
}

/// One of the scripts that a model runs. Change it with
/// [`Model::edit_mixer_script`](crate::Model::edit_mixer_script).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MixerScript {
    /// Counted from 0, as in [`SourceKind::ScriptOutput`]. The radio calls the
    /// first one LUA1.
    pub number: u8,
    /// The name of the file in `SCRIPTS/MIXES`, without its extension. Empty if
    /// there is none.
    pub file: String,
    /// What the person calls it. Often empty.
    pub name: String,
    pub state: ScriptState,
    /// Without a [known](ScriptState::Known) state, these are all that a script
    /// can have, with values as in the file but no names.
    pub inputs: Vec<ScriptInput>,
    /// The names of its outputs, if the state is known.
    pub outputs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptInput {
    /// What the script calls it. Empty if that isn't known.
    pub name: String,
    pub value: ScriptValue,
}

/// What a model gives to an input of a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptValue {
    Number {
        /// It can be outside the limits.
        value: i32,
        limits: RangeInclusive<i32>,
        /// What it is until someone changes it.
        usual: i32,
    },
    /// [`SourceKind::None`] if nobody chose one. The value of an inverted
    /// source is always 0 here, so warn about it.
    Source(Source),
    /// The number in the file, for an input whose type isn't known. It is
    /// either the difference from the script's usual number, or a source's
    /// place in the radio's own list.
    Stored(i16),
}

impl MixerScript {
    pub(crate) fn read(
        reader: &Reader,
        number: u8,
        radio: &RadioType,
        files: Option<&[ScriptFile]>,
    ) -> MixerScript {
        let entry = number.to_string();
        let text = |key, longest| {
            let mut text = reader.get(&[&entry, key]);
            shorten(&mut text, longest);
            text
        };
        let file = text("file", MAX_SCRIPT_FILE_BYTES);
        let found = files.map(|files| files.iter().find(|other| other.is_called(&file)));
        let (state, form) = match found {
            _ if file.is_empty() => (ScriptState::Unused, None),
            Some(None) => (ScriptState::NoFile, None),
            None | Some(Some(ScriptFile { form: None, .. })) => (ScriptState::Unclear, None),
            Some(Some(ScriptFile {
                form: Some(form), ..
            })) => (ScriptState::Known, Some(form)),
        };
        let stored = |input| read_stored(reader, &entry, input, radio);
        let inputs = match form {
            Some(form) => ((0..).zip(&form.inputs))
                .map(|(input, field)| ScriptInput {
                    name: field.name.clone(),
                    value: value_of(field, stored(input), radio),
                })
                .collect(),
            None if state == ScriptState::Unused => Vec::new(),
            None => (0..SCRIPT_INPUTS)
                .map(|input| ScriptInput {
                    name: String::new(),
                    value: ScriptValue::Stored(stored(input)),
                })
                .collect(),
        };
        MixerScript {
            number,
            file,
            name: text("name", MAX_SCRIPT_NAME_BYTES),
            state,
            inputs,
            outputs: form.map(|form| form.outputs.clone()).unwrap_or_default(),
        }
    }

    /// The outputs that mixes and the like can use as a source. If it isn't
    /// clear how many there are, these are all that a script can have.
    pub fn sources(&self) -> impl Iterator<Item = SourceKind> + use<> {
        let outputs = match self.state {
            ScriptState::Unused | ScriptState::NoFile => 0,
            ScriptState::Unclear => SCRIPT_OUTPUTS,
            ScriptState::Known => self.outputs.len() as u8,
        };
        let script = self.number;
        (0..outputs).map(move |output| SourceKind::ScriptOutput { script, output })
    }

    /// The names of its outputs, such as `gain/OutA`, or only that of the
    /// script for those that it doesn't have.
    pub(crate) fn output_names(&self) -> impl Iterator<Item = (SourceKind, String)> {
        let name = match self.name.trim() {
            "" => &self.file,
            _ => &self.name,
        };
        (0..SCRIPT_OUTPUTS).map(move |output| {
            let script = self.number;
            let name = match self.outputs.get(usize::from(output)) {
                Some(own) => format!("{name}/{own}"),
                None => name.clone(),
            };
            (SourceKind::ScriptOutput { script, output }, name)
        })
    }
}

/// The number in the file. The radio also reads the name of a source, but
/// writes its number.
fn read_stored(reader: &Reader, entry: &str, input: u8, radio: &RadioType) -> i16 {
    let input = input.to_string();
    let get = |key| reader.get(&[entry, "inputs", &input, "u", key]);
    match get("value") {
        // The radio keeps as much of a larger number as it has room for.
        text if !text.is_empty() => text.parse::<i64>().unwrap_or(0) as i16,
        _ => match Source::parse(&get("source")) {
            source if source.inverted => 0,
            source => number_of(&source, radio).unwrap_or(0),
        },
    }
}

fn value_of(field: &ScriptField, stored: i16, radio: &RadioType) -> ScriptValue {
    match &field.kind {
        ScriptFieldKind::Source => ScriptValue::Source(source_at(stored, radio)),
        ScriptFieldKind::Number { limits, usual } => ScriptValue::Number {
            value: usual + i32::from(stored),
            limits: limits.clone(),
            usual: *usual,
        },
    }
}

/// One change to a script. Inputs are counted from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixerScriptEdit {
    /// One of [`Hardware::script_files`]. As on the radio, a script starts
    /// without a name and with its usual values. Choosing the same one again
    /// changes nothing.
    File(String),
    Name(String),
    /// For a [`ScriptValue::Number`], within its limits.
    Number(u8, i32),
    /// For a [`ScriptValue::Source`]. It can't be inverted.
    Source(u8, Source),
    /// For a [`ScriptValue::Stored`].
    Stored(u8, i16),
}

impl MixerScriptEdit {
    pub(crate) fn apply(
        self,
        section: &mut Section,
        number: u8,
        hardware: &Hardware,
    ) -> Result<(), Error> {
        let radio = hardware.radio;
        let entry = entry(number)?;
        if number >= radio.mixer_scripts() {
            return Err(Error::BadValue("this radio can't run so many scripts"));
        }
        let now = MixerScript::read(&section.reader(), number, radio, hardware.script_files());
        let is_unused = now.state == ScriptState::Unused;
        if is_unused && !matches!(self, MixerScriptEdit::File(_)) {
            return Err(Error::BadValue("choose a script's file first"));
        }
        let place = |input: u8| {
            let input = now.inputs.get(usize::from(input));
            input.ok_or(Error::BadValue("the script has no such input"))
        };
        let (input, stored) = match self {
            MixerScriptEdit::File(file) => {
                if !is_file_name(&file) {
                    return Err(Error::BadValue(
                        "the name of a mixer script's file can have up to 6 unaccented letters, \
                         digits and symbols",
                    ));
                }
                if now.file != file {
                    section.remove(&[&entry]);
                    section.set(&[&entry, "file"], &file);
                    section.set(&[&entry, "name"], "");
                }
                return Ok(());
            }
            MixerScriptEdit::Name(name) => {
                check_name(
                    &name,
                    MAX_SCRIPT_NAME_BYTES,
                    "a script's name can have up to 6 unaccented letters, digits and symbols",
                )?;
                if now.name != name {
                    section.set(&[&entry, "name"], &name);
                }
                return Ok(());
            }
            MixerScriptEdit::Number(input, new) => {
                let ScriptValue::Number {
                    value,
                    limits,
                    usual,
                } = &place(input)?.value
                else {
                    return Err(Error::BadValue("the script doesn't take a number here"));
                };
                if new == *value {
                    return Ok(());
                }
                let stored = i16::try_from(new - usual).ok();
                let stored = stored.filter(|_| limits.contains(&new));
                (
                    input,
                    stored.ok_or(Error::BadValue("the script doesn't take this number"))?,
                )
            }
            MixerScriptEdit::Source(input, source) => {
                let ScriptValue::Source(old) = &place(input)?.value else {
                    return Err(Error::BadValue("the script doesn't take a source here"));
                };
                if source == *old {
                    return Ok(());
                }
                if source.inverted {
                    return Err(Error::BadValue("a script can't use an inverted source"));
                }
                let stored = number_of(&source, radio);
                (
                    input,
                    stored.ok_or(Error::BadValue("the radio doesn't have this source"))?,
                )
            }
            MixerScriptEdit::Stored(input, stored) => {
                if input >= SCRIPT_INPUTS {
                    return Err(Error::BadValue("a script has at most 6 inputs"));
                }
                (input, stored)
            }
        };
        if read_stored(&section.reader(), &entry, input, radio) != stored {
            let input = input.to_string();
            section.remove(&[&entry, "inputs", &input, "u", "source"]);
            section.set(
                &[&entry, "inputs", &input, "u", "value"],
                &stored.to_string(),
            );
        }
        Ok(())
    }
}

/// The name that a script has in the file.
pub(crate) fn entry(number: u8) -> Result<String, Error> {
    if number < MOST_SCRIPTS {
        Ok(number.to_string())
    } else {
        Err(Error::BadValue("a script must be from LUA1 to LUA9"))
    }
}

/// The most scripts that a model can have on any radio.
pub(crate) const MOST_SCRIPTS: u8 = 9;

/// Whether `saved` has what the radio makes of a script when it saves it
/// without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    match entry.parse::<u8>() {
        Ok(number) if number < radio.mixer_scripts() => {
            let read =
                |section: &Section| MixerScript::read(&section.reader(), number, radio, None);
            read(sent) == read(saved)
        }
        _ => saved.entry_meaning(entry).is_empty(),
    }
}
