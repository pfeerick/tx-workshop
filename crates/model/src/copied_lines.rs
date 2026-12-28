// SPDX-License-Identifier: GPL-3.0-or-later

//! Copying mixes, input lines, curves, logical switches, functions and sensors,
//! within a model or to another one.

use std::collections::{BTreeMap, BTreeSet};

use crate::curve::CURVES;
use crate::custom_curve::{self, CURVE_DATA, CURVE_NUMBERS};
use crate::error::Error;
use crate::input::{INPUT_LINES, INPUT_NAMES, INPUTS, InputLine, InputLineId, MAX_INPUT_LINES};
use crate::item::{Item, ListKind};
use crate::line_uses::{
    Comparison, Finding, NoteKind, Place, Thing, Uses, already_used, follows_copy, used_in,
};
use crate::logical_switch::{self, LOGICAL_SWITCH_DATA, LOGICAL_SWITCHES, LogicalSwitch};
use crate::mix::{MIXES, Mix, MixId};
use crate::model::{MAX_MIXES, Model, check_channel, check_input};
use crate::part::Part;
use crate::radios::{Hardware, RadioType};
use crate::section::SectionKind;
use crate::special_function::{SPECIAL_FUNCTION_DATA, SPECIAL_FUNCTIONS, SpecialFunction};
use crate::telemetry::{self, SENSOR_DATA};

/// A line of a model that can be copied. The numbers count from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LineId {
    Mix(MixId),
    InputLine(InputLineId),
    Curve(u8),
    LogicalSwitch(u8),
    /// A special function, or a global one if the model is from
    /// [`RadioFile::global_functions_as_model`](crate::RadioFile::global_functions_as_model).
    Function(u8),
    Sensor(u8),
}

/// Lines can only be pasted among others of their kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LineKind {
    Mix,
    InputLine,
    Curve,
    LogicalSwitch,
    /// Special and global functions.
    Function,
    Sensor,
}

impl LineId {
    pub fn kind(self) -> LineKind {
        match self {
            LineId::Mix(_) => LineKind::Mix,
            LineId::InputLine(_) => LineKind::InputLine,
            LineId::Curve(_) => LineKind::Curve,
            LineId::LogicalSwitch(_) => LineKind::LogicalSwitch,
            LineId::Function(_) => LineKind::Function,
            LineId::Sensor(_) => LineKind::Sensor,
        }
    }

    /// Its number, if it is of a kind that has one.
    fn number(self) -> Option<u8> {
        match self {
            LineId::Mix(_) | LineId::InputLine(_) => None,
            LineId::Curve(number)
            | LineId::LogicalSwitch(number)
            | LineId::Function(number)
            | LineId::Sensor(number) => Some(number),
        }
    }
}

/// Lines that belong to a channel or an input, in a list where they can move.
struct Movable {
    part: Part,
    list: &'static ListKind,
    most: usize,
    full: Error,
    gone: Error,
    id: fn(u64) -> LineId,
    /// What a line belongs to, counted from 1.
    group: fn(u8) -> Thing,
    check_group: fn(u32) -> Result<(), Error>,
}

/// Lines that each have a number of their own, which others can use.
struct Numbered {
    part: Part,
    section: &'static SectionKind,
    most: u8,
    full: Error,
    id: fn(u8) -> LineId,
    /// How other settings use it, if they can.
    thing: Option<fn(u8) -> Thing>,
}

enum Storage {
    Movable(Movable),
    Numbered(Numbered),
}

impl LineKind {
    fn storage(self, radio: &RadioType) -> Storage {
        match self {
            LineKind::Mix => Storage::Movable(Movable {
                part: Part::Mixes,
                list: &MIXES,
                most: MAX_MIXES,
                full: Error::TooManyMixes,
                gone: Error::NoSuchMix,
                id: |id| LineId::Mix(MixId(id)),
                group: Thing::Channel,
                check_group: check_channel,
            }),
            LineKind::InputLine => Storage::Movable(Movable {
                part: Part::Inputs,
                list: &INPUT_LINES,
                most: MAX_INPUT_LINES,
                full: Error::TooManyInputLines,
                gone: Error::NoSuchInputLine,
                id: |id| LineId::InputLine(InputLineId(id)),
                group: Thing::Input,
                check_group: check_input,
            }),
            LineKind::Curve => Storage::Numbered(Numbered {
                part: Part::Curves,
                section: &CURVE_DATA,
                most: CURVES as u8,
                full: Error::BadValue("the model doesn't have enough unused curves"),
                id: LineId::Curve,
                thing: Some(Thing::Curve),
            }),
            LineKind::LogicalSwitch => Storage::Numbered(Numbered {
                part: Part::LogicalSwitches,
                section: &LOGICAL_SWITCH_DATA,
                most: LOGICAL_SWITCHES as u8,
                full: Error::BadValue("the model doesn't have enough unused logical switches"),
                id: LineId::LogicalSwitch,
                thing: Some(Thing::LogicalSwitch),
            }),
            LineKind::Function => Storage::Numbered(Numbered {
                part: Part::SpecialFunctions,
                section: &SPECIAL_FUNCTION_DATA,
                most: SPECIAL_FUNCTIONS as u8,
                full: Error::BadValue("there aren't enough unused functions"),
                id: LineId::Function,
                thing: None,
            }),
            LineKind::Sensor => Storage::Numbered(Numbered {
                part: Part::Telemetry,
                section: &SENSOR_DATA,
                most: radio.sensors,
                full: Error::BadValue("the radio has no room for more sensors"),
                id: LineId::Sensor,
                thing: Some(Thing::Sensor),
            }),
        }
    }
}

/// Lines that [`Model::copy_lines`] copied. They stay as they were, whatever
/// happens to their model, and can be pasted as often as you like.
#[derive(Clone, Debug)]
pub struct CopiedLines {
    /// All of it, to tell what the lines use.
    model: Model,
    hardware: Hardware,
    /// Of one kind, in the order of the model. Never empty.
    lines: Vec<LineId>,
}

impl CopiedLines {
    pub fn kind(&self) -> LineKind {
        self.lines[0].kind()
    }

    /// Where they were, in the order in which they are pasted.
    pub fn lines(&self) -> &[LineId] {
        &self.lines
    }

    /// Whether they are functions of the radio and not of a model.
    pub fn are_global(&self) -> bool {
        self.model.is_global
    }

    /// The lines in the model's list, with the channel or input of each.
    fn items(&self, list: &'static ListKind) -> Vec<(&Item, u32)> {
        let items = self.model.list(list).items.iter();
        items
            .filter(|item| {
                let id = item.id;
                (self.lines.iter()).any(|line| match line {
                    LineId::Mix(own) => own.0 == id,
                    LineId::InputLine(own) => own.0 == id,
                    _ => false,
                })
            })
            .map(|item| (item, item.group(list).unwrap_or(u32::MAX)))
            .collect()
    }

    fn numbers(&self) -> Vec<u8> {
        self.lines.iter().filter_map(|line| line.number()).collect()
    }

    fn place(&self) -> Place<'_> {
        Place {
            model: &self.model,
            hardware: &self.hardware,
        }
    }

    /// One of the logical switches, by its old number. `None` for other lines.
    fn logical_switch(&self, number: u8) -> Option<LogicalSwitch> {
        let mut switches = self.model.logical_switches().into_iter();
        (self.lines.contains(&LineId::LogicalSwitch(number)))
            .then(|| switches.find(|switch| switch.number == number))?
    }

    fn function(&self, number: u8) -> Option<SpecialFunction> {
        let mut functions = self.model.special_functions().into_iter();
        (self.lines.contains(&LineId::Function(number)))
            .then(|| functions.find(|function| function.number == number))?
    }

    /// What a line with a number uses.
    fn uses_of(&self, number: u8) -> Uses {
        let mut uses = Uses::default();
        if let Some(switch) = self.logical_switch(number) {
            uses.logical_switch(&switch);
        }
        if let Some(function) = self.function(number) {
            uses.special_function(&function);
        }
        if self.lines.contains(&LineId::Sensor(number)) {
            let sensors = self.model.sensors().into_iter();
            let own = sensors.filter(|sensor| sensor.number == number);
            own.for_each(|sensor| uses.sensor(&sensor));
        }
        uses
    }

    /// Whether all of these can be global functions.
    fn check_global(&self, hardware: &Hardware) -> Result<(), Error> {
        for line in &self.lines {
            let function = line.number().and_then(|number| self.function(number));
            let function = function.ok_or(Error::BadValue("only functions can be global"))?;
            function.check_global(hardware).map_err(|source| {
                let short = if self.are_global() { "GF" } else { "SF" };
                Error::NotPasted {
                    line: format!("{short}{}", function.number),
                    source: Box::new(source),
                }
            })?;
        }
        Ok(())
    }
}

/// Where to paste lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PastePlace {
    /// Where they were, without replacing anything. Mixes and input lines go
    /// after those that their channel or input has already. A line with a number
    /// keeps that if it isn't taken, and gets the next free one otherwise.
    Own,
    /// All mixes to this channel, or all input lines to this input. Both count
    /// from 0. `position` is their place among the lines that it has already;
    /// anything past the end puts them last.
    In { group: u32, position: usize },
    /// Lines with a number to this one, counted from 1, and those after it, also
    /// where there is something already.
    At(u8),
}

/// What [`Model::paste_lines`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "the lines may not have been pasted"]
pub enum PasteOutcome {
    Pasted(Pasted),
    /// Nothing was changed, because these already have something. Ask before
    /// replacing them.
    Filled(Vec<LineId>),
}

/// The new lines.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Pasted {
    /// In the order of [`CopiedLines::lines`].
    pub lines: Vec<LineId>,
    /// What to tell the person about them. Usually empty for lines that are
    /// pasted in their own model.
    pub notes: Vec<PasteNote>,
}

/// Something that isn't the same for a pasted line as it was for the one that it
/// was copied from.
///
/// What was already wrong there isn't in the notes, so also show the warnings
/// that any line can have, such as for a file that isn't on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PasteNote {
    pub kind: NoteKind,
    /// The new lines that it is about.
    pub lines: Vec<LineId>,
    /// A sentence that says it.
    pub text: String,
}

fn add_notes(notes: &mut Vec<PasteNote>, line: LineId, findings: Vec<Finding>) {
    for (kind, text) in findings {
        match notes.iter_mut().find(|note| note.text == text) {
            Some(note) => note.lines.push(line),
            None => notes.push(PasteNote {
                kind,
                lines: vec![line],
                text,
            }),
        }
    }
}

/// Finds a free number for each of these, in the same order. The order matters
/// for functions, because the last one that is on can win.
///
/// A line keeps its number if that is free. Otherwise it gets one that no other
/// setting uses, if there are enough of those.
fn free_numbers(
    wanted: &[u8],
    most: u8,
    is_free: impl Fn(u8) -> bool,
    is_used: impl Fn(u8) -> bool,
) -> Option<Vec<u8>> {
    let mut next = 1;
    let near = wanted.iter().map(|own| {
        let mut numbers = next.max(*own)..=most;
        let number =
            numbers.find(|number| is_free(*number) && (number == own || !is_used(*number)));
        next = number? + 1;
        number
    });
    let first = |also_used: bool| {
        let all = (1..=most).filter(|number| is_free(*number) && (also_used || !is_used(*number)));
        let first: Vec<_> = all.take(wanted.len()).collect();
        (first.len() == wanted.len()).then_some(first)
    };
    near.collect::<Option<Vec<_>>>()
        .or_else(|| first(false))
        .or_else(|| first(true))
}

/// The key of an entry in the file, which counts from 0.
fn entry(number: u8) -> String {
    (number - 1).to_string()
}

const WRONG_PLACE: Error = Error::BadValue("these lines can't go there");

/// Copying and pasting lines.
impl Model {
    /// Copies lines of one kind, to paste them here or in another model with
    /// [`paste_lines`](Self::paste_lines). `hardware` is of the radio that this
    /// model is for.
    pub fn copy_lines(&self, lines: &[LineId], hardware: &Hardware) -> Result<CopiedLines, Error> {
        let first = lines
            .first()
            .ok_or(Error::BadValue("nothing is selected"))?;
        let kind = first.kind();
        if lines.iter().any(|line| line.kind() != kind) {
            return Err(Error::BadValue(
                "only lines of the same kind can be copied together",
            ));
        }
        let lines: Vec<_> = match kind.storage(hardware.radio) {
            Storage::Movable(own) => {
                self.check_editable(own.part)?;
                let items = self.list(own.list).items.iter();
                let all: Vec<_> = items.map(|item| (own.id)(item.id)).collect();
                if !lines.iter().all(|line| all.contains(line)) {
                    return Err(own.gone);
                }
                all.into_iter().filter(|id| lines.contains(id)).collect()
            }
            Storage::Numbered(own) => {
                self.check_editable(own.part)?;
                let filled = self.filled_numbers(kind);
                let numbers: BTreeSet<_> = lines.iter().filter_map(|line| line.number()).collect();
                if !numbers.is_subset(&filled) {
                    return Err(Error::BadValue("there is nothing to copy here"));
                }
                numbers.into_iter().map(own.id).collect()
            }
        };
        Ok(CopiedLines {
            model: self.clone(),
            hardware: hardware.clone(),
            lines,
        })
    }

    /// Pastes lines from this model or another one. `hardware` is of the radio
    /// that this model is for.
    ///
    /// This never changes what the lines say, except that lines which use each
    /// other, such as logical switches, follow the new numbers. Everything else
    /// that they use by a number can be something else here, or missing. The
    /// notes say what, so show them.
    ///
    /// If a place already has something, this changes nothing and returns
    /// [`PasteOutcome::Filled`], unless `replace` is true. To see the notes
    /// before anything is pasted, do it in a clone of the model.
    ///
    /// Without lines and a name of its own, an input gets the name of the one
    /// that its first line comes from.
    pub fn paste_lines(
        &mut self,
        copied: &CopiedLines,
        place: PastePlace,
        replace: bool,
        hardware: &Hardware,
    ) -> Result<PasteOutcome, Error> {
        match copied.kind().storage(hardware.radio) {
            Storage::Movable(own) => {
                let items = copied.items(own.list).into_iter();
                let places: Vec<_> = match place {
                    PastePlace::Own => items.map(|(_, group)| (group, usize::MAX)).collect(),
                    PastePlace::In { group, position } => (items.enumerate())
                        .map(|(index, _)| (group, position.saturating_add(index)))
                        .collect(),
                    PastePlace::At(_) => return Err(WRONG_PLACE),
                };
                let is_own = place == PastePlace::Own;
                let pasted = self.paste_items(copied, own, &places, is_own, hardware)?;
                Ok(PasteOutcome::Pasted(pasted))
            }
            Storage::Numbered(own) => {
                self.check_editable(own.part)?;
                let filled = self.filled_numbers(copied.kind());
                let wanted = copied.numbers();
                let places = match place {
                    PastePlace::Own => {
                        let used = used_in(self);
                        let is_used = |number| {
                            (own.thing).is_some_and(|thing| used.contains_key(&thing(number)))
                        };
                        let is_free = |number| !filled.contains(&number);
                        let free = free_numbers(&wanted, own.most, is_free, is_used);
                        let Some(numbers) = free else {
                            return Err(own.full);
                        };
                        numbers
                    }
                    PastePlace::At(first) => {
                        let numbers = (first.max(1)..=own.most).take(wanted.len());
                        let numbers: Vec<_> = numbers.collect();
                        if first == 0 || numbers.len() < wanted.len() {
                            return Err(Error::BadValue("there aren't enough places from here on"));
                        }
                        numbers
                    }
                    PastePlace::In { .. } => return Err(WRONG_PLACE),
                };
                let taken = places.iter().filter(|number| filled.contains(number));
                let taken: Vec<_> = taken.map(|number| (own.id)(*number)).collect();
                if !taken.is_empty() && !replace {
                    return Ok(PasteOutcome::Filled(taken));
                }
                let places: Vec<_> = wanted.into_iter().zip(places).collect();
                let pasted = self.paste_numbered(copied, own, &places, hardware)?;
                Ok(PasteOutcome::Pasted(pasted))
            }
        }
    }

    /// Copies lines and pastes them next to the originals: mixes and input lines
    /// right after the last of these in the same channel or input, others in the
    /// next free places.
    ///
    /// Open the copy to edit it, because an exact copy is rarely of use. A second
    /// mix adds to the channel once more, and the radio never gets to a second
    /// input line.
    pub fn duplicate_lines(
        &mut self,
        lines: &[LineId],
        hardware: &Hardware,
    ) -> Result<Pasted, Error> {
        let copied = self.copy_lines(lines, hardware)?;
        let Storage::Movable(own) = copied.kind().storage(hardware.radio) else {
            return match self.paste_lines(&copied, PastePlace::Own, false, hardware)? {
                PasteOutcome::Pasted(pasted) => Ok(pasted),
                PasteOutcome::Filled(_) => Err(WRONG_PLACE),
            };
        };
        // For each group, how many lines it has and the place after its last
        // copied one.
        let mut groups: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
        for item in &self.list(own.list).items {
            let group = item.group(own.list).unwrap_or(u32::MAX);
            let (count, after) = groups.entry(group).or_default();
            *count += 1;
            if copied.lines.contains(&(own.id)(item.id)) {
                *after = *count;
            }
        }
        let items = copied.items(own.list).into_iter();
        let places: Vec<_> = items
            .map(|(_, group)| {
                let (_, after) = groups.entry(group).or_default();
                *after += 1;
                (group, *after - 1)
            })
            .collect();
        self.paste_items(&copied, own, &places, true, hardware)
    }

    /// The first input, counted from 0, that has neither lines nor a name and
    /// that nothing uses. Paste all lines of an input there to duplicate it.
    pub fn free_input(&self) -> Option<u32> {
        let (lines, used) = (self.inputs_in_use(), used_in(self));
        (0..INPUTS).find(|input| {
            let number = *input as u8;
            !lines.contains(&number)
                && !used.contains_key(&Thing::Input(number + 1))
                && self.input_name(*input).is_empty()
        })
    }

    /// The numbers, from 1, that have something.
    fn filled_numbers(&self, kind: LineKind) -> BTreeSet<u8> {
        match kind {
            LineKind::Mix | LineKind::InputLine => BTreeSet::new(),
            LineKind::Curve => (self.custom_curves().iter())
                .filter(|curve| curve.is_used())
                .map(|curve| curve.number)
                .collect(),
            LineKind::LogicalSwitch => (self.logical_switches().iter())
                .filter(|switch| switch.is_used())
                .map(|switch| switch.number)
                .collect(),
            // Someone may be about to choose the function.
            LineKind::Function => (self.special_functions().iter())
                .filter(|function| function.is_used() || !function.switch.is_none())
                .map(|function| function.number)
                .collect(),
            LineKind::Sensor => self.sensors().iter().map(|sensor| sensor.number).collect(),
        }
    }

    /// Pastes mixes or input lines. `places` has the channel or input of each,
    /// and its place there. `is_own` says whether that is where it came from.
    fn paste_items(
        &mut self,
        copied: &CopiedLines,
        own: Movable,
        places: &[(u32, usize)],
        is_own: bool,
        hardware: &Hardware,
    ) -> Result<Pasted, Error> {
        self.check_editable(own.part)?;
        for (group, _) in places {
            (own.check_group)(*group)?;
        }
        if self.list(own.list).items.len() + places.len() > own.most {
            return Err(own.full);
        }
        let mut after = self.clone();
        let mut lines = Vec::new();
        let items = copied.items(own.list);
        for ((item, from), (group, position)) in items.iter().zip(places) {
            if copied.kind() == LineKind::InputLine {
                after.take_input_name(*group, &copied.model, *from);
            }
            let id = after.list_mut(own.list).paste(item, *group, *position);
            lines.push((own.id)(id));
        }
        let comparison = Comparison {
            there: copied.place(),
            here: Place {
                model: &after,
                hardware,
            },
        };
        let mut notes = Vec::new();
        for ((line, (item, _)), (group, _)) in lines.iter().zip(&items).zip(places) {
            if is_own {
                let group = (own.group)(*group as u8 + 1);
                add_notes(&mut notes, *line, comparison.group(&group, self));
            }
            let mut uses = Uses::default();
            match line {
                LineId::Mix(_) => uses.mix(&Mix::read(item)),
                _ => uses.input_line(&InputLine::read(item)),
            }
            add_notes(&mut notes, *line, comparison.things(uses));
        }
        if copied.kind() == LineKind::Mix {
            notes.extend(self.stopping_mix(&after, &lines, hardware.radio));
        }
        *self = after;
        Ok(Pasted { lines, notes })
    }

    /// Says so if one of the pasted mixes keeps the radio from getting to mixes
    /// that it used before.
    fn stopping_mix(
        &self,
        after: &Model,
        pasted: &[LineId],
        radio: &RadioType,
    ) -> Option<PasteNote> {
        let ids = |mixes: Vec<Mix>| mixes.into_iter().map(|mix| LineId::Mix(mix.id));
        let old: Vec<_> = ids(self.unreached_mixes(radio)).collect();
        let unreached: Vec<_> = ids(after.unreached_mixes(radio)).collect();
        let is_lost = |mix: &LineId| !old.contains(mix) && !pasted.contains(mix);
        if !unreached.iter().any(is_lost) {
            return None;
        }
        // It is the one before them.
        let stop = ids(after.mixes()).rev().nth(unreached.len())?;
        let name = radio.short_name;
        Some(PasteNote {
            kind: NoteKind::StopsMixes,
            lines: vec![stop],
            text: format!(
                "The {name} stops at a mix without a source that it can use, so the mixes after \
                 this one do nothing now."
            ),
        })
    }

    /// Gives an input the name of one of another model, if it has no name and no
    /// lines.
    fn take_input_name(&mut self, input: u32, other: &Model, theirs: u32) {
        let mut lines = self.list(&INPUT_LINES).items.iter();
        let has_lines = lines.any(|line| line.group(&INPUT_LINES) == Some(input));
        if !has_lines && self.input_name(input).is_empty() && !other.input_name(theirs).is_empty() {
            let names = other.section(&INPUT_NAMES);
            let own = self.section_mut(&INPUT_NAMES);
            own.paste_entry(&input.to_string(), names, &theirs.to_string());
        }
    }

    /// Pastes the other kinds. `places` has the old and the new number of each.
    fn paste_numbered(
        &mut self,
        copied: &CopiedLines,
        own: Numbered,
        places: &[(u8, u8)],
        hardware: &Hardware,
    ) -> Result<Pasted, Error> {
        let kind = copied.kind();
        if self.is_global {
            copied.check_global(hardware)?;
        }
        let new_number = |old: u8| {
            let place = places.iter().find(|(number, _)| *number == old);
            place.map_or(old, |(_, new)| *new)
        };
        let theirs = copied.model.section(own.section);
        let mut after = self.clone();
        if kind == LineKind::Curve {
            let from = (theirs, copied.model.section(&CURVE_NUMBERS));
            after.change_curves(|curves, numbers| {
                custom_curve::paste(curves, numbers, from, places)
            })?;
        } else {
            let section = after.section_mut(own.section);
            for (old, new) in places {
                section.paste_entry(&entry(*new), theirs, &entry(*old));
                match kind {
                    LineKind::LogicalSwitch => {
                        logical_switch::renumber(section, &entry(*new), new_number);
                    }
                    LineKind::Sensor => telemetry::renumber(section, &entry(*new), new_number),
                    _ => {}
                }
            }
        }

        // What there was besides these lines.
        let mut others = self.clone();
        for (_, new) in places {
            let section = others.section_mut(own.section);
            section.remove_entry(&entry(*new));
        }
        let used = used_in(&others);
        let here = Place {
            model: &after,
            hardware,
        };
        let comparison = Comparison {
            there: copied.place(),
            here,
        };
        let mut notes = Vec::new();
        for (old, new) in places {
            let mut findings = Vec::new();
            if let Some(thing) = own.thing.map(|thing| thing(*new))
                && let Some(parts) = used.get(&thing)
            {
                findings.push(already_used(here, &thing, parts));
            }
            if kind == LineKind::Sensor {
                findings.extend(comparison.same_sensor(*new, &others));
            }
            let mut uses = copied.uses_of(*old);
            if let Some(thing) = own.thing {
                let moved = places
                    .iter()
                    .filter(|(old, _)| uses.0.contains(&thing(*old)));
                for (old, new) in moved.clone().filter(|(old, new)| old != new) {
                    findings.push(follows_copy(here, &thing(*old), &thing(*new)));
                }
                let moved: Vec<_> = moved.map(|(old, _)| thing(*old)).collect();
                uses.0.retain(|used| !moved.contains(used));
            }
            findings.extend(comparison.things(uses));
            if let Some(function) = copied.function(*old) {
                findings.extend(comparison.function(&function));
            }
            if let Some(switch) = copied.logical_switch(*old) {
                findings.extend(comparison.condition(&switch.condition));
            }
            add_notes(&mut notes, (own.id)(*new), findings);
        }
        let lines = places.iter().map(|(_, new)| (own.id)(*new)).collect();
        *self = after;
        Ok(Pasted { lines, notes })
    }
}
