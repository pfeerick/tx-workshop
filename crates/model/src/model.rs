// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::Error;
use crate::mix::{Item, Mix, MixEdit, MixId, VALUES};
use crate::names::{MOST_GLOBAL_VARIABLES, Source, SourceKind, SourceNames, Stick};
use crate::radios::{Hardware, RadioType};
use crate::storage::{read_settled, replace};
use crate::text::{Line, Node, Style, find, in_each, join_lines, parse, split_lines};

pub const CHANNELS: u32 = 32;
pub const MAX_MIXES: usize = 64;

const MIXES: &str = "mixData";

/// Why a model's mixes can't be edited. The rest of the model can still be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixListProblem {
    /// The file has more than one list of mixes.
    Repeated,
    /// The mixes aren't written as an evenly indented list with one item each.
    NotAList,
    /// The file is indented with tabs, so its structure is unclear.
    Tabs,
}

impl fmt::Display for MixListProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MixListProblem::Repeated => "the model file has more than one list of mixes",
            MixListProblem::NotAList => {
                "the model file's mixes aren't written as an evenly indented list"
            }
            MixListProblem::Tabs => "the model file is indented with tabs",
        })
    }
}

/// What to do if the mixes in the file were changed since they were read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overwrite {
    /// Write nothing and return [`SaveOutcome::MixesChangedOnDisk`].
    Ask,
    /// Replace them. Changes to other settings are still kept.
    ChangedMixes,
}

#[derive(Debug)]
#[must_use = "the model may not have been saved"]
pub enum SaveOutcome {
    Saved,
    /// No mix was changed, so the file was left alone.
    NothingToSave,
    /// Nothing was written, because the mixes in the file were changed too.
    /// This is the model as it is in the file now.
    MixesChangedOnDisk(Box<Model>),
}

/// How the file compares with what was last read or saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState {
    Same,
    /// Something was rewritten, but the mixes mean the same. Saving keeps it.
    OtherSettingsChanged,
    MixesChanged,
}

/// A model file, with its mixes ready to edit.
///
/// Mixes are always in channel order, as the radio writes them. That doesn't
/// change what they do. The file is only written by [`save`](Model::save), and
/// stays byte for byte the same apart from its list of mixes.
#[derive(Clone, Debug)]
pub struct Model {
    path: PathBuf,
    /// The file as last read or written.
    disk: Vec<u8>,
    settings: Vec<Line>,
    /// Lines before the list's own line.
    before: Vec<Line>,
    /// The `mixData:` line, up to the first mix.
    heading: Vec<Line>,
    items: Vec<Item>,
    after: Vec<Line>,
    saved_items: Vec<Item>,
    /// Column of `mixData`.
    base: usize,
    style: Style,
    problem: Option<MixListProblem>,
}

impl Model {
    /// Reads a model file, waiting for it to stop changing.
    pub fn open(path: impl Into<PathBuf>) -> Result<Model, Error> {
        let path = path.into();
        let bytes = read_settled(&path)?;
        Ok(Model::from_bytes(path, bytes))
    }

    /// Builds a model from a file's contents. `path` is where it will be saved.
    pub fn from_bytes(path: impl Into<PathBuf>, bytes: Vec<u8>) -> Model {
        let lines = split_lines(&bytes);
        let nodes = parse(&lines);
        let style = Style::detect(&lines, &nodes, MIXES);
        let problem = find_problem(&lines, &nodes);
        let mut model = Model {
            path: path.into(),
            disk: bytes,
            settings: lines.clone(),
            before: Vec::new(),
            heading: vec![style.line(format!("{MIXES}:").into_bytes())],
            items: Vec::new(),
            after: Vec::new(),
            saved_items: Vec::new(),
            base: 0,
            style,
            problem,
        };
        match find(&nodes, MIXES) {
            Some(list) if problem.is_none() => {
                let starts: Vec<usize> = list.children.iter().map(|item| item.line).collect();
                let end = list.last_line() + 1;
                model.base = list.col;
                model.before = lines[..list.line].to_vec();
                let first = starts.first().copied().unwrap_or(end);
                model.heading = lines[list.line..first].to_vec();
                for (index, &start) in starts.iter().enumerate() {
                    let next = starts.get(index + 1).copied().unwrap_or(end);
                    model.items.push(Item::new(lines[start..next].to_vec()));
                }
                model.after = lines[end..].to_vec();
            }
            _ => model.before = lines,
        }
        model.sort();
        model.saved_items = model.items.clone();
        model
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Why the mixes can't be edited, if they can't. [`mixes`](Model::mixes) is
    /// then empty even though the file has some.
    pub fn mix_list_problem(&self) -> Option<MixListProblem> {
        self.problem
    }

    /// The model's name. May be empty.
    pub fn name(&self) -> String {
        self.setting(&["header", "name"]).unwrap_or_default()
    }

    /// The firmware version that wrote the file.
    pub fn firmware_version(&self) -> Option<String> {
        self.setting(&["semver"])
    }

    /// The numbers of the model's inputs. An input is in use if it has a line.
    fn inputs(&self) -> BTreeSet<u8> {
        let nodes = parse(&self.settings);
        let lines = find(&nodes, "expoData").map_or(&[][..], |list| &list.children);
        let numbers = lines.iter().filter_map(|line| {
            match line.child_text(&self.settings, "chn").as_deref() {
                None | Some("") => Some(0),
                Some(number) => number.parse().ok().filter(|n| *n < 32),
            }
        });
        numbers.collect()
    }

    /// Every source worth offering for this model on this radio.
    pub fn source_choices(&self, hardware: &Hardware) -> Vec<Source> {
        let in_use = |path: &[&str], unused: &str| {
            self.setting(path)
                .is_some_and(|value| !value.is_empty() && value != unused)
        };
        let mut kinds = vec![SourceKind::None];
        kinds.extend(self.inputs().into_iter().map(SourceKind::Input));
        kinds.extend(Stick::ALL.map(SourceKind::Stick));
        kinds.extend(
            hardware
                .knobs()
                .map(|(_, place)| SourceKind::Knob(place.knob)),
        );
        kinds.extend([SourceKind::Min, SourceKind::Max]);
        kinds.extend(hardware.switches().map(SourceKind::Switch));
        kinds.extend((1..=6).map(SourceKind::Button));
        kinds.push(SourceKind::ButtonGroup);
        kinds.extend((1..=hardware.radio.trims).map(SourceKind::Trim));
        kinds.extend((0..32).map(SourceKind::Channel));
        kinds.extend((0..hardware.radio.global_variables).map(SourceKind::GlobalVariable));
        kinds.extend((1..=64).map(SourceKind::LogicalSwitch));
        if in_use(&["trainerData", "mode"], "OFF") {
            kinds.extend((0..16).map(SourceKind::Trainer));
        }
        if in_use(&["swashR", "type"], "TYPE_NONE") {
            kinds.extend((1..=3).map(SourceKind::Cyclic));
        }
        kinds.into_iter().map(Source::from).collect()
    }

    /// The names that the person gave to sources in this model, and those in
    /// `radio`. This reads the whole file, so keep the result for a list of
    /// mixes.
    pub fn source_names(&self, radio: &SourceNames) -> SourceNames {
        let nodes = parse(&self.settings);
        let numbered = |list, setting, count: u8, kind: fn(u8) -> SourceKind| {
            in_each(&self.settings, &nodes, list, setting).filter_map(move |(number, name)| {
                let number = number.parse().ok().filter(|n| *n < count)?;
                Some((kind(number), name))
            })
        };
        let in_buttons = |setting| {
            in_each(&self.settings, &nodes, "customSwitches", setting)
                .map(|(button, text)| (Source::parse(&button).kind, text))
        };
        // The radio's name for a button only counts if the model says so.
        let global: Vec<_> = in_buttons("type")
            .filter_map(|(button, kind)| (kind == "GLOBAL").then_some(button))
            .collect();
        let mut names = radio.clone();
        names.retain(|source| !matches!(source, SourceKind::Button(_)) || global.contains(source));
        names.extend(in_buttons("name").filter(|(button, _)| !global.contains(button)));
        names.extend(numbered("inputNames", "val", 32, SourceKind::Input));
        names.extend(numbered("limitData", "name", 32, SourceKind::Channel));
        names.extend(numbered(
            "gvars",
            "name",
            MOST_GLOBAL_VARIABLES,
            SourceKind::GlobalVariable,
        ));
        names
    }

    /// The mixes in channel order.
    pub fn mixes(&self) -> Vec<Mix> {
        self.items.iter().map(Item::view).collect()
    }

    pub fn mix(&self, id: MixId) -> Option<Mix> {
        self.items.iter().find(|i| i.id == id).map(Item::view)
    }

    /// Changes one setting of a mix. To change its channel, use
    /// [`move_mix`](Model::move_mix).
    pub fn edit_mix(&mut self, id: MixId, edit: MixEdit) -> Result<(), Error> {
        self.check_editable()?;
        let index = self.index(id)?;
        self.items[index].edit(&edit, &self.style)
    }

    /// Adds a mix at 100% to a channel, counted from 0. `position` is its place
    /// among that channel's mixes; anything past the end adds it last.
    pub fn add_mix(
        &mut self,
        channel: u32,
        position: usize,
        source: Source,
    ) -> Result<MixId, Error> {
        self.check_editable()?;
        check_channel(channel)?;
        if !source.is_writable() {
            return Err(Error::BadValue("not a source"));
        }
        if self.items.len() >= MAX_MIXES {
            return Err(Error::TooManyMixes);
        }
        let item = Item::create(&self.style, self.base, channel, &source);
        let id = item.id;
        self.insert(item, channel, position);
        Ok(id)
    }

    pub fn delete_mix(&mut self, id: MixId) -> Result<(), Error> {
        self.check_editable()?;
        let index = self.index(id)?;
        self.items.remove(index);
        Ok(())
    }

    /// Moves a mix within its channel or to another one. `position` is its place
    /// among that channel's other mixes; anything past the end puts it last.
    pub fn move_mix(&mut self, id: MixId, channel: u32, position: usize) -> Result<(), Error> {
        self.check_editable()?;
        check_channel(channel)?;
        let index = self.index(id)?;
        let mut item = self.items.remove(index);
        item.set_channel(channel, &self.style);
        self.insert(item, channel, position);
        Ok(())
    }

    /// Takes over the mixes of another copy of the model, and nothing else. Use
    /// it to pass mixes to and from the simulator's copy.
    pub fn replace_mixes(&mut self, other: &Model) -> Result<(), Error> {
        self.check_editable()?;
        other.check_editable()?;
        let mut items = self.adapt(&other.items);
        // Copies of one model share their identifiers, so two could now clash.
        let mut seen = HashSet::new();
        for item in &mut items {
            if !seen.insert(item.id) {
                item.id = MixId::new();
            }
        }
        self.items = items;
        Ok(())
    }

    /// Undoes what the radio does to every model that it saves. It replaces
    /// controls that it doesn't have with `NONE`, shortens names and drops
    /// settings that it doesn't know. `sent` is the model that the radio was
    /// given. Mixes that differ from it only in that way become what they were;
    /// those that a person changed on the radio stay changed.
    pub fn restore_lost_settings(&mut self, sent: &Model, radio: &RadioType) {
        let mut sent: Vec<_> = sent.items.iter().collect();
        for item in &mut self.items {
            if let Some(index) = (sent.iter()).position(|sent| sent.is_after_saving(item, radio)) {
                item.lines = self.style.restyle(self.base, &sent.remove(index).lines);
            }
        }
    }

    /// Whether two copies of a model have the same mixes, however they are
    /// written.
    pub fn has_same_mixes(&self, other: &Model) -> bool {
        self.problem.is_none() && other.problem.is_none() && same_meaning(&self.items, &other.items)
    }

    /// Whether there is anything to save.
    pub fn has_changes(&self) -> bool {
        let lines = |items: &[Item]| -> Vec<Vec<Line>> {
            items.iter().map(|item| item.lines.clone()).collect()
        };
        lines(&self.items) != lines(&self.saved_items)
    }

    /// The whole file with the edited mixes in it.
    pub fn to_bytes(&self) -> Vec<u8> {
        if !self.has_changes() {
            return self.disk.clone();
        }
        // The radio leaves an empty list out.
        let heading = if self.items.is_empty() {
            &[][..]
        } else {
            &self.heading
        };
        let lines = (self.before.iter())
            .chain(heading)
            .chain(self.items.iter().flat_map(|item| &item.lines))
            .chain(&self.after);
        join_lines(lines, self.style.ending)
    }

    /// Compares the file with what was last read or saved.
    pub fn check_disk(&self) -> Result<DiskState, Error> {
        let bytes = read_settled(&self.path)?;
        if bytes == self.disk {
            return Ok(DiskState::Same);
        }
        let on_disk = Model::from_bytes(&self.path, bytes);
        Ok(if self.mixes_changed_in(&on_disk) {
            DiskState::MixesChanged
        } else {
            DiskState::OtherSettingsChanged
        })
    }

    /// Writes the mixes to the file.
    ///
    /// If the radio changed other settings in the meantime, they are kept. If
    /// it changed the mixes too, `overwrite` decides.
    pub fn save(&mut self, overwrite: Overwrite) -> Result<SaveOutcome, Error> {
        if !self.has_changes() {
            return Ok(SaveOutcome::NothingToSave);
        }
        let on_disk = match read_settled(&self.path) {
            Ok(bytes) => bytes,
            Err(Error::Io { source, .. })
                if source.kind() == io::ErrorKind::NotFound
                    && overwrite == Overwrite::ChangedMixes =>
            {
                let bytes = self.to_bytes();
                replace(&self.path, &bytes, None)?;
                self.mark_saved(bytes);
                return Ok(SaveOutcome::Saved);
            }
            Err(error) => return Err(error),
        };
        if on_disk == self.disk {
            let bytes = self.to_bytes();
            replace(&self.path, &bytes, Some(&on_disk))?;
            self.mark_saved(bytes);
            return Ok(SaveOutcome::Saved);
        }
        let mut merged = Model::from_bytes(&self.path, on_disk);
        if overwrite == Overwrite::Ask
            && self.mixes_changed_in(&merged)
            && !self.has_same_mixes(&merged)
        {
            return Ok(SaveOutcome::MixesChangedOnDisk(Box::new(merged)));
        }
        merged.check_editable()?;
        let ids: Vec<MixId> = self.items.iter().map(|item| item.id).collect();
        merged.items = merged.adapt(&self.items);
        for (item, id) in merged.items.iter_mut().zip(ids) {
            item.id = id;
        }
        let bytes = merged.to_bytes();
        if bytes != merged.disk {
            replace(&self.path, &bytes, Some(&merged.disk))?;
        }
        merged.mark_saved(bytes);
        *self = merged;
        Ok(SaveOutcome::Saved)
    }

    fn mark_saved(&mut self, bytes: Vec<u8>) {
        self.settings = split_lines(&bytes);
        self.disk = bytes;
        self.saved_items = self.items.clone();
    }

    fn mixes_changed_in(&self, on_disk: &Model) -> bool {
        self.problem != on_disk.problem || !same_meaning(&self.saved_items, &on_disk.items)
    }

    /// Lays out another model's mixes like this file. A mix that is already
    /// here is kept as it is written here.
    fn adapt(&self, items: &[Item]) -> Vec<Item> {
        let mut own: Vec<_> = self.items.iter().map(|i| (i.meaning(), i)).collect();
        items
            .iter()
            .map(|item| {
                let meaning = item.meaning();
                match own.iter().position(|(m, _)| *m == meaning) {
                    Some(index) => own.remove(index).1.clone(),
                    None => Item {
                        id: item.id,
                        lines: self.style.restyle(self.base, &item.lines),
                    },
                }
            })
            .collect()
    }

    fn insert(&mut self, item: Item, channel: u32, position: usize) {
        let channel_of = |item: &Item| item.channel().unwrap_or(u32::MAX);
        let start = self.items.partition_point(|i| channel_of(i) < channel);
        let end = self.items.partition_point(|i| channel_of(i) <= channel);
        let index = start + position.min(end - start);
        self.items.insert(index, item);
    }

    fn sort(&mut self) {
        // Lines of the same channel keep their order, which matters.
        self.items
            .sort_by_cached_key(|item| item.channel().unwrap_or(u32::MAX));
    }

    fn check_editable(&self) -> Result<(), Error> {
        self.problem.map_or(Ok(()), |p| Err(Error::MixList(p)))
    }

    fn index(&self, id: MixId) -> Result<usize, Error> {
        self.items
            .iter()
            .position(|item| item.id == id)
            .ok_or(Error::NoSuchMix)
    }

    fn setting(&self, path: &[&str]) -> Option<String> {
        let nodes = parse(&self.settings);
        let (first, rest) = path.split_first()?;
        let node = rest
            .iter()
            .try_fold(find(&nodes, first)?, |node, key| node.child(key))?;
        Some(node.text(&self.settings))
    }
}

fn same_meaning(a: &[Item], b: &[Item]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.meaning() == b.meaning())
}

fn check_channel(channel: u32) -> Result<(), Error> {
    if channel < CHANNELS {
        Ok(())
    } else {
        Err(Error::BadValue("a channel must be from CH1 to CH32"))
    }
}

fn find_problem(lines: &[Line], nodes: &[Node]) -> Option<MixListProblem> {
    let tabs = |line: &Line| {
        let text = &line.text;
        let indent = text.len() - text.trim_ascii_start().len();
        indent < text.len() && text[..indent].contains(&b'\t')
    };
    if lines.iter().any(tabs) {
        return Some(MixListProblem::Tabs);
    }
    let mut lists = nodes.iter().filter(|n| n.key.as_deref() == Some(MIXES));
    let list = lists.next()?;
    if lists.next().is_some() {
        return Some(MixListProblem::Repeated);
    }
    // Uneven columns make it unclear what belongs to which mix, and moving such
    // lines around could change that.
    let aligned = |nodes: &[Node]| nodes.windows(2).all(|pair| pair[0].col == pair[1].col);
    let is_setting = |node: &Node| match node.key.as_deref() {
        Some(key) => node.children.is_empty() || !VALUES.contains(&key),
        None => false,
    };
    let is_mix = |item: &Node| {
        item.is_item()
            && item.value.is_none()
            && aligned(&item.children)
            && item.children.iter().all(is_setting)
    };
    let is_list =
        list.value.is_none() && aligned(&list.children) && list.children.iter().all(is_mix);
    (!is_list).then_some(MixListProblem::NotAList)
}
