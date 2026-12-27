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
    ScriptForm, is_file_name,
};
use crate::section::{Layout, Reader, Section, SectionKind};
use crate::source_number::{has_known_numbers, number_of, source_at};

/// The longest name that a model can give a script.
pub const MAX_SCRIPT_NAME_BYTES: usize = 6;
/// The most inputs and outputs that all scripts of a model can have together.
/// With one more, simulated radios crash when they start the scripts. Real ones
/// have the same fault, which can damage other data. See
/// [`Model::script_links`](crate::Model::script_links).
pub const MAX_SCRIPT_LINKS: usize = 32;

pub(crate) const SCRIPT_DATA: SectionKind = SectionKind {
    key: "scriptsData",
    layout: Layout::Numbered,
    values: &["file", "name"],
    nested: &[("inputs", &[])],
    texts: &["file", "name", "source"],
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
    /// Its list of inputs or outputs has a mistake that makes the radio stop
    /// all scripts, also the good ones. So warn about it.
    Faulty,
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
    /// can have, without names. Their values are as in the file: a
    /// [`Stored`](ScriptValue::Stored) number or the name of a
    /// [`Source`](ScriptValue::Source).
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
    /// source is always 0 here, as is that of one that the radio doesn't have
    /// (see [`Source::support`]). So warn about both.
    Source(Source),
    /// The number of a source in the radio's own list. The list changes between
    /// firmware versions, and this library doesn't know that of the version that
    /// wrote the file. So show the number, and let the person choose a source.
    NumberedSource(i16),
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
        firmware: &str,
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
            None => (ScriptState::Unclear, None),
            Some(None) => (ScriptState::NoFile, None),
            Some(Some(file)) => match &file.form {
                Some(form) => (ScriptState::Known, Some(form)),
                None if file.is_faulty => (ScriptState::Faulty, None),
                None => (ScriptState::Unclear, None),
            },
        };
        let written = |input| Written::read(reader, &entry, input);
        let inputs = match form {
            Some(form) => ((0..).zip(&form.inputs))
                .map(|(input, field)| ScriptInput {
                    name: field.name.clone(),
                    value: value_of(field, written(input), radio, firmware),
                })
                .collect(),
            None if state == ScriptState::Unused => Vec::new(),
            None => (0..SCRIPT_INPUTS)
                .map(|input| ScriptInput {
                    name: String::new(),
                    value: match written(input) {
                        Written::Number(number) => ScriptValue::Stored(number),
                        Written::Source(source) => ScriptValue::Source(source),
                    },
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

    /// How many inputs and outputs it has, as far as that is known.
    pub(crate) fn links(&self) -> usize {
        match self.state {
            ScriptState::Known => self.inputs.len() + self.outputs.len(),
            _ => 0,
        }
    }

    /// The outputs that mixes and the like can use as a source. If it isn't
    /// clear how many there are, these are all that a script can have.
    pub fn sources(&self) -> impl Iterator<Item = SourceKind> + use<> {
        let outputs = match self.state {
            ScriptState::Unused | ScriptState::NoFile | ScriptState::Faulty => 0,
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

/// What the file has for an input.
#[derive(PartialEq)]
enum Written {
    Number(i16),
    /// The radio also reads the name of a source, but writes its number.
    Source(Source),
}

impl Written {
    fn read(reader: &Reader, entry: &str, input: u8) -> Written {
        let input = input.to_string();
        match reader.last_of(&[entry, "inputs", &input, "u"], &["value", "source"]) {
            None => Written::Number(0),
            Some(("source", name)) => Written::Source(Source::parse(&name)),
            // The radio keeps as much of a larger number as it has room for.
            Some((_, text)) => Written::Number(text.parse::<i64>().unwrap_or(0) as i16),
        }
    }

    fn write(&self, section: &mut Section, entry: &str, input: u8) {
        let input = input.to_string();
        let (key, value) = match self {
            Written::Number(number) => ("value", number.to_string()),
            // Every list of sources starts with this one.
            Written::Source(Source::NONE) => ("value", "0".to_owned()),
            Written::Source(source) => ("source", source.to_string()),
        };
        section.remove(&[entry, "inputs", &input, "u"]);
        section.set(&[entry, "inputs", &input, "u", key], &value);
    }
}

/// The number that the radio makes of the name of a source.
fn number_from_name(source: &Source, radio: &RadioType) -> i16 {
    match source {
        Source { inverted: true, .. } => 0,
        _ => number_of(source, radio).unwrap_or(0),
    }
}

fn value_of(
    field: &ScriptField,
    written: Written,
    radio: &RadioType,
    firmware: &str,
) -> ScriptValue {
    match (&field.kind, written) {
        (ScriptFieldKind::Source, Written::Source(source)) => ScriptValue::Source(source),
        (ScriptFieldKind::Source, Written::Number(number)) => {
            if number == 0 || has_known_numbers(firmware) {
                ScriptValue::Source(source_at(number, radio))
            } else {
                ScriptValue::NumberedSource(number)
            }
        }
        (ScriptFieldKind::Number { limits, usual }, written) => {
            let stored = match written {
                Written::Number(number) => number,
                Written::Source(source) => number_from_name(&source, radio),
            };
            ScriptValue::Number {
                value: usual + i32::from(stored),
                limits: limits.clone(),
                usual: *usual,
            }
        }
    }
}

/// One change to a script. Inputs are counted from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixerScriptEdit {
    /// One of [`Hardware::script_files`]. As on the radio, a script starts
    /// without a name and with its usual values. Choosing the same one again
    /// changes nothing. An error if all scripts would then have more than
    /// [`MAX_SCRIPT_LINKS`] inputs and outputs, unless it is fewer than now.
    File(String),
    Name(String),
    /// For a [`ScriptValue::Number`], within its limits.
    Number(u8, i32),
    /// For a [`ScriptValue::Source`] or [`ScriptValue::NumberedSource`]. It
    /// can't be inverted.
    Source(u8, Source),
    /// For a [`ScriptValue::Stored`], or anything else of a script whose state
    /// isn't [`ScriptState::Known`].
    Stored(u8, i16),
}

impl MixerScriptEdit {
    pub(crate) fn apply(
        self,
        section: &mut Section,
        scripts: &[MixerScript],
        number: u8,
        hardware: &Hardware,
    ) -> Result<(), Error> {
        let entry = entry(number)?;
        let now = scripts.get(usize::from(number));
        let now = now.ok_or(Error::BadValue("this radio can't run so many scripts"))?;
        let is_unused = now.state == ScriptState::Unused;
        if is_unused && !matches!(self, MixerScriptEdit::File(_)) {
            return Err(Error::BadValue("choose a script's file first"));
        }
        let place = |input: u8| {
            let input = now.inputs.get(usize::from(input));
            input.ok_or(Error::BadValue("the script has no such input"))
        };
        let (input, new) = match self {
            MixerScriptEdit::File(file) => {
                if !is_file_name(&file) {
                    return Err(Error::BadValue(
                        "the name of a mixer script's file can have up to 6 unaccented letters, \
                         digits and symbols",
                    ));
                }
                if now.file != file {
                    check_links(scripts, now, &file, hardware)?;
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
                let stored = Some(new).filter(|new| limits.contains(new));
                let stored = stored.and_then(|new| i16::try_from(new - usual).ok());
                (
                    input,
                    Written::Number(
                        stored.ok_or(Error::BadValue("the script doesn't take this number"))?,
                    ),
                )
            }
            MixerScriptEdit::Source(input, source) => {
                match &place(input)?.value {
                    ScriptValue::Source(old) if *old == source => return Ok(()),
                    ScriptValue::Source(_) | ScriptValue::NumberedSource(_) => {}
                    _ => return Err(Error::BadValue("the script doesn't take a source here")),
                }
                if source.inverted {
                    return Err(Error::BadValue("a script can't use an inverted source"));
                }
                if number_of(&source, hardware.radio).is_none() {
                    return Err(Error::BadValue("the radio doesn't have this source"));
                }
                (input, Written::Source(source))
            }
            MixerScriptEdit::Stored(input, stored) => {
                place(input)?;
                if now.state == ScriptState::Known {
                    return Err(Error::BadValue("it is known what the script takes here"));
                }
                (input, Written::Number(stored))
            }
        };
        if Written::read(&section.reader(), &entry, input) != new {
            new.write(section, &entry, input);
        }
        Ok(())
    }
}

/// Whether the radio has room for the inputs and outputs of all scripts once
/// one of them has another file.
fn check_links(
    scripts: &[MixerScript],
    now: &MixerScript,
    file: &str,
    hardware: &Hardware,
) -> Result<(), Error> {
    let mut files = hardware.script_files().unwrap_or_default().iter();
    let form = files.find(|other| other.is_called(file));
    let links = form.and_then(|file| file.form.as_ref());
    let links = links.map_or(0, ScriptForm::links);
    let others: usize = scripts.iter().map(MixerScript::links).sum::<usize>() - now.links();
    if others + links > MAX_SCRIPT_LINKS && links > now.links() {
        return Err(Error::BadValue(
            "all scripts of a model can have at most 32 inputs and outputs together, because \
             more can make the radio crash",
        ));
    }
    Ok(())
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
            let read = |section: &Section| {
                let mut script = MixerScript::read(&section.reader(), number, radio, None, "");
                for input in &mut script.inputs {
                    if let ScriptValue::Source(source) = &input.value {
                        input.value = ScriptValue::Stored(number_from_name(source, radio));
                    }
                }
                script
            };
            read(sent) == read(saved)
        }
        _ => saved.entry_meaning(entry).is_empty(),
    }
}
