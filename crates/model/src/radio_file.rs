// SPDX-License-Identifier: GPL-3.0-or-later

//! Changing the radio's own settings in `RADIO/radio.yml`.
//!
//! Only the line of a setting that someone changes becomes another one.
//! Everything else stays as it is written, above all the calibration of the
//! sticks. The `checksum` goes when anything changes: a radio refuses the whole
//! file if it doesn't match, but does without one.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::error::Error;
use crate::item::{aligned, normal_number};
use crate::model::{Model, Overwrite};
use crate::names::SwitchKind;
use crate::radio::{RadioSettings, Setting, given_names, with_selected_model};
use crate::radio_backup::{RadioBackup, RadioBackups};
use crate::radio_control::RadioValue;
use crate::radio_fields::{File, NO_PAGE, Which, kind_of, settings_of, usual};
use crate::radios::RadioType;
use crate::script_file::ScriptFile;
use crate::section::{Layout, Section, SectionKind, plain_number};
use crate::special_function::{
    self, Limits, SPECIAL_FUNCTION_DATA, SPECIAL_FUNCTIONS, SpecialFunction, SpecialFunctionEdit,
};
use crate::storage::{read_settled, replace};
use crate::text::{Line, Node, Style, encode, find, insert_lines, join_lines, parse, split_lines};

const GLOBAL_FUNCTIONS: &str = SPECIAL_FUNCTION_DATA.key;
/// The most screens that any model can have.
const MOST_SCREENS: u8 = 10;

const fn list(
    key: &'static str,
    layout: Layout,
    values: &'static [&'static str],
    nested: &'static [(&'static str, &'static [&'static str])],
) -> SectionKind {
    SectionKind {
        key,
        layout,
        values,
        nested,
        texts: &["name"],
        amounts: &[],
        written_by_radio: &[],
        normal: plain_number,
    }
}

/// The settings that hold a list of others.
const LISTS: [&SectionKind; 9] = {
    use Layout::{Named, Numbered, Settings};
    const SHORTCUT: &[&str] = &["shortcut"];
    [
        &list("switchConfig", Named, &["name", "type", "start"], &[]),
        &list("potsConfig", Named, &["type", "inv", "name"], &[]),
        &list("flexSwitches", Named, &["channel"], &[]),
        &list("sticksConfig", Numbered, &["inv", "name"], &[]),
        &list("serialPort", Named, &["mode", "power"], &[]),
        &list("keyShortcuts", Numbered, SHORTCUT, &[]),
        &list("qmFavorites", Numbered, SHORTCUT, &[]),
        &list(
            "trainer",
            Settings,
            &[],
            &[("mix", &["srcChn", "mode", "studWeight"])],
        ),
        &SPECIAL_FUNCTION_DATA,
    ]
};

fn list_kind(key: &str) -> Option<&'static SectionKind> {
    LISTS.into_iter().find(|list| list.key == key)
}

/// The first of some settings that belong together, by its names in the file.
/// Either all of them are taken from another copy of the file or none.
type Unit = Vec<String>;

/// The settings at the top of the file that go with this one.
fn belonging(key: &str) -> &'static [&'static str] {
    const BATTERY: &[&str] = &["vBatMin", "vBatMax"];
    const VARIO: &[&str] = &["varioPitch", "varioRange"];
    const BRIGHTNESS: &[&str] = &["backlightBright", "blOffBright"];
    match key {
        "vBatMin" | "vBatMax" => BATTERY,
        "varioPitch" | "varioRange" => VARIO,
        "backlightBright" | "blOffBright" => BRIGHTNESS,
        _ => &[],
    }
}

fn unit_of(path: &[String]) -> Unit {
    match path {
        [key] => match belonging(key) {
            [first, ..] => vec![(*first).to_owned()],
            [] => vec![key.clone()],
        },
        // The entry of a list.
        _ => path[..path.len() - 1].to_vec(),
    }
}

/// One setting in one copy of the file.
struct Fact {
    path: Vec<String>,
    label: String,
    text: String,
    /// Two copies have the same if this is the same.
    meaning: RadioValue,
}

/// Settings that belong together.
struct Facts {
    unit: Unit,
    group: &'static str,
    name: Option<String>,
    settings: Vec<Fact>,
}

/// A setting that differs between two copies of the radio's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioDifference {
    pub label: String,
    /// Readable, as in [`Setting::value`].
    pub before: String,
    pub after: String,
}

/// Settings that belong together and that someone changed, such as those of one
/// switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioChange {
    /// The title of their [`SettingGroup`](crate::SettingGroup).
    pub group: &'static str,
    /// What they are about, such as `SA`, if they are of one entry in a list.
    pub name: Option<String>,
    pub differences: Vec<RadioDifference>,
    /// Whether they were also changed here, in another way.
    pub is_conflict: bool,
    unit: Unit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "the settings may not have been saved"]
pub enum RadioSaveOutcome {
    Saved,
    /// Nothing was changed, so the file was left alone.
    NothingToSave,
    /// Nothing was written, because these were changed both here and in the
    /// file. `before` is what they are here, and `after` in the file.
    ChangedOnDisk(Vec<RadioChange>),
}

/// How the file compares with what was last read or saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioDiskState {
    Same,
    /// Something is different, but nothing that was changed here. Saving keeps
    /// it.
    Changed,
    /// As in [`RadioSaveOutcome::ChangedOnDisk`].
    Conflict(Vec<RadioChange>),
}

/// A card's `radio.yml`, for changing the radio's own settings.
///
/// Save only while the radio is off or connected as a USB drive. A running radio
/// writes its own copy over the file.
#[derive(Clone)]
pub struct RadioFile {
    path: PathBuf,
    /// The file as it was last read or saved.
    disk: Vec<u8>,
    lines: Vec<Line>,
    /// The card's mixer scripts, for the names of their sources.
    pub(crate) script_files: Option<Vec<ScriptFile>>,
}

/// Leaves out the contents, which can identify a person.
impl fmt::Debug for RadioFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RadioFile")
            .field("path", &self.path)
            .field("has_changes", &self.has_changes())
            .finish_non_exhaustive()
    }
}

impl RadioFile {
    /// Reads the file, waiting for it to stop changing.
    pub fn open(path: impl Into<PathBuf>) -> Result<RadioFile, Error> {
        let path = path.into();
        let bytes = read_settled(&path)?;
        Ok(RadioFile::from_bytes(path, bytes))
    }

    pub fn from_bytes(path: impl Into<PathBuf>, bytes: Vec<u8>) -> RadioFile {
        RadioFile {
            path: path.into(),
            lines: split_lines(&bytes),
            disk: bytes,
            script_files: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The settings as they are here, saved or not. Those that can be changed
    /// have a [`control`](Setting::control).
    ///
    /// A list, such as that of the switches, also has what isn't in the file
    /// yet. Any other setting that is missing stays out, because this radio or
    /// the version of its software doesn't have it.
    pub fn settings(&self) -> RadioSettings {
        let nodes = parse(&self.lines);
        let is_clear = self.is_clear(&nodes);
        let mut settings = RadioSettings::read(&self.lines, Which::All, &|key| {
            is_clear && can_edit(&nodes, key)
        });
        settings.set_script_files(self.script_files.clone());
        settings
    }

    /// Changes the setting at a [`path`](Setting::path).
    pub fn set(&mut self, path: &[impl AsRef<str>], value: &RadioValue) -> Result<(), Error> {
        let path: Vec<_> = path.iter().map(AsRef::as_ref).collect();
        let settings = self.settings();
        let setting = settings.setting(&path);
        let control = setting.and_then(|setting| setting.control.as_ref());
        let (Some(control), Some(kind)) = (control, kind_of(&path)) else {
            return Err(Error::BadValue("this setting can't be changed"));
        };
        control.check(value)?;
        if control.value().as_ref() == Some(value) {
            return Ok(());
        }
        let changes = self.with_file(|file| kind.stored(file, &path, value));
        let changes = changes.ok_or(Error::BadValue("not a value for this setting"))?;
        for (path, text) in changes {
            self.put(&path, &text)?;
        }
        Ok(())
    }

    /// The global functions, which work with every model. Unused ones are
    /// included.
    pub fn global_functions(&self) -> Vec<SpecialFunction> {
        let functions = self.section(&SPECIAL_FUNCTION_DATA);
        let reader = functions.reader();
        (0..SPECIAL_FUNCTIONS as u8)
            .map(|index| SpecialFunction::read(&reader, &index.to_string(), index + 1))
            .collect()
    }

    /// A model that has nothing but these global functions, as its special
    /// functions, to show them in the same way. Don't save it.
    pub fn global_functions_as_model(&self) -> Model {
        let nodes = parse(&self.lines);
        let node = find(&nodes, GLOBAL_FUNCTIONS).filter(|_| self.is_clear(&nodes));
        let lines = node.map_or(&[][..], |node| &self.lines[node.line..=node.last_line()]);
        Model::from_bytes("", join_lines(lines.iter(), "\n"))
    }

    /// Whether [`edit_global_function`](Self::edit_global_function) works. The
    /// functions read as empty if it doesn't, even if the file has some.
    pub fn can_edit_global_functions(&self) -> bool {
        let nodes = parse(&self.lines);
        self.is_clear(&nodes) && can_edit(&nodes, GLOBAL_FUNCTIONS)
    }

    /// Changes one setting of a global function, counted from 1. Offer what
    /// [`Hardware::offers_globally`](crate::Hardware::offers_globally) and
    /// [`Hardware::global_switch_choices`](crate::Hardware::global_switch_choices)
    /// say.
    pub fn edit_global_function(
        &mut self,
        number: u8,
        edit: SpecialFunctionEdit,
    ) -> Result<(), Error> {
        let radio = self.radio_to_edit_functions()?;
        let settings = self.settings();
        let is_offered = match &edit {
            SpecialFunctionEdit::Action(action) => settings.hardware().offers_globally(action),
            SpecialFunctionEdit::Switch(switch) => !matches!(
                switch.kind,
                SwitchKind::Button { .. }
                    | SwitchKind::Logical(_)
                    | SwitchKind::FlightMode(_)
                    | SwitchKind::Sensor(_)
                    | SwitchKind::Unknown(_)
            ),
            SpecialFunctionEdit::Enabled(_) => true,
        };
        let functions = self.global_functions();
        let now = (functions.iter()).find(|function| function.number == number);
        let is_same = now.is_some_and(|now| match &edit {
            SpecialFunctionEdit::Action(action) => now.action == *action,
            SpecialFunctionEdit::Switch(switch) => now.switch == *switch,
            SpecialFunctionEdit::Enabled(_) => false,
        });
        if !is_offered && !is_same {
            return Err(Error::BadValue("a global function can't have this"));
        }
        let limits = Limits {
            override_channel: 0,
            screens: MOST_SCREENS,
            sensors: radio.sensors,
            buttons: 0,
            variables: Vec::new(),
        };
        self.edit_list(&SPECIAL_FUNCTION_DATA, |functions| {
            edit.apply(functions, number, &limits)
        })
    }

    /// Removes a global function, counted from 1. The others keep their numbers.
    pub fn clear_global_function(&mut self, number: u8) -> Result<(), Error> {
        self.radio_to_edit_functions()?;
        let entry = special_function::entry(number)?;
        self.edit_list(&SPECIAL_FUNCTION_DATA, |functions| {
            functions.remove_entry(&entry);
            Ok(())
        })
    }

    pub fn has_changes(&self) -> bool {
        self.lines != split_lines(&self.disk)
    }

    /// What was changed here since the file was read or saved.
    pub fn changes(&self) -> Vec<RadioChange> {
        differences(&self.on_disk().facts(), &self.facts())
    }

    /// The contents to save.
    pub fn to_bytes(&self) -> Vec<u8> {
        if !self.has_changes() {
            return self.disk.clone();
        }
        let nodes = parse(&self.lines);
        let is_checksum = |line: usize| {
            let mut sums = nodes.iter().filter(|node| node.line == line);
            sums.any(|node| node.key.as_deref() == Some("checksum"))
        };
        let lines = self.lines.iter().enumerate();
        let kept = lines.filter(|(line, _)| !is_checksum(*line));
        join_lines(kept.map(|(_, line)| line), self.style(&nodes).ending)
    }

    /// Compares the file with what was last read or saved, waiting for it to
    /// stop changing.
    pub fn check_disk(&self) -> Result<RadioDiskState, Error> {
        let bytes = read_settled(&self.path)?;
        if bytes == self.disk {
            return Ok(RadioDiskState::Same);
        }
        let conflicts = self.conflicts(&RadioFile::from_bytes(&self.path, bytes));
        Ok(match conflicts.is_empty() {
            true => RadioDiskState::Changed,
            false => RadioDiskState::Conflict(conflicts),
        })
    }

    /// Writes the changes to the file, after keeping a copy of it as it is.
    ///
    /// If the radio changed something else in the meantime, that is kept. If it
    /// changed a setting that was changed here too, `overwrite` decides.
    pub fn save(
        &mut self,
        overwrite: Overwrite,
        backups: &RadioBackups,
    ) -> Result<RadioSaveOutcome, Error> {
        if !self.has_changes() {
            return Ok(RadioSaveOutcome::NothingToSave);
        }
        let on_disk = read_settled(&self.path)?;
        let mut new = self.clone();
        if on_disk != self.disk {
            new = RadioFile::from_bytes(&self.path, on_disk.clone());
            if new.board() != self.board() {
                return Err(Error::BadValue(
                    "the card now has the settings of another radio",
                ));
            }
            let conflicts = self.conflicts(&new);
            if overwrite == Overwrite::Ask && !conflicts.is_empty() {
                return Ok(RadioSaveOutcome::ChangedOnDisk(conflicts));
            }
            new.take_over(&self.changes(), self)?;
        }
        let bytes = new.to_bytes();
        self.replace_file(&on_disk, bytes, backups)?;
        Ok(RadioSaveOutcome::Saved)
    }

    /// Puts a copy back in place of the file, after keeping a copy of that one
    /// too. Anything that wasn't saved here is lost.
    ///
    /// The radio keeps its selected model if the one that was selected at that
    /// time is no longer on the card.
    pub fn restore(&mut self, backup: &RadioBackup, backups: &RadioBackups) -> Result<(), Error> {
        let on_disk = read_settled(&self.path)?;
        let mut bytes = fs::read(&backup.path).map_err(|e| Error::io(&backup.path, e))?;
        let old = RadioSettings::from_bytes(&bytes);
        let now = RadioSettings::from_bytes(&on_disk);
        if old.board().is_none() || old.board() != now.board() {
            return Err(Error::BadValue("this copy is of another radio"));
        }
        let models = self.path.ancestors().nth(2).map(|card| card.join("MODELS"));
        let is_there = |model: &str| {
            let models = models.as_ref();
            models.is_some_and(|models| models.join(model).is_file())
        };
        if !old.selected_model().is_some_and(is_there)
            && let Some(model) = now.selected_model()
            && is_there(model)
        {
            bytes = with_selected_model(&bytes, model).unwrap_or(bytes);
        }
        self.replace_file(&on_disk, bytes, backups)
    }

    /// What a simulated radio changed: `sent` is what it was given, and
    /// `simulated` what it has now. `before` is what the setting is here, and
    /// `after` in the simulated radio.
    pub fn changes_in_simulator(
        &self,
        sent: &RadioFile,
        simulated: &RadioFile,
    ) -> Vec<RadioChange> {
        let (sent_facts, theirs) = (sent.facts(), simulated.facts());
        let mut changed = differences(&sent_facts, &theirs);
        if let Some(radio) = sent.radio() {
            // The radio can write a function in another way than it was given.
            let given = sent.section(&SPECIAL_FUNCTION_DATA);
            let saved = simulated.section(&SPECIAL_FUNCTION_DATA);
            changed.retain(|change| match change.unit.as_slice() {
                [list, entry] if list == GLOBAL_FUNCTIONS => {
                    !special_function::is_after_saving(&given, &saved, entry, radio)
                }
                _ => true,
            });
        }
        let ours = self.facts();
        let own = differences(&sent_facts, &ours);
        let mut here = differences(&ours, &theirs);
        here.retain(|change| has_unit(&changed, &change.unit));
        for change in &mut here {
            change.is_conflict = has_unit(&own, &change.unit);
        }
        here
    }

    /// Makes these changes here too. `other` is the copy that has them.
    pub fn take_over(&mut self, changes: &[RadioChange], other: &RadioFile) -> Result<(), Error> {
        let facts = other.facts();
        // Nothing changes if one of them isn't possible.
        let mut new = self.clone();
        for change in changes {
            if let [list, entry] = change.unit.as_slice()
                && list == GLOBAL_FUNCTIONS
            {
                let theirs = other.section(&SPECIAL_FUNCTION_DATA);
                new.radio_to_edit_functions()?;
                new.edit_list(&SPECIAL_FUNCTION_DATA, |functions| {
                    match theirs.entries().contains(entry) {
                        true => functions.replace_entry(entry, &theirs),
                        false => functions.remove_entry(entry),
                    }
                    Ok(())
                })?;
                continue;
            }
            let theirs = facts.iter().find(|facts| facts.unit == change.unit);
            let theirs = theirs.ok_or(NOT_THERE)?;
            for fact in &theirs.settings {
                for (path, text) in other.texts(&fact.path) {
                    new.put(&path, &text)?;
                }
            }
        }
        *self = new;
        Ok(())
    }

    fn on_disk(&self) -> RadioFile {
        RadioFile::from_bytes(&self.path, self.disk.clone())
    }

    fn board(&self) -> Option<String> {
        let nodes = parse(&self.lines);
        find(&nodes, "board").map(|node| node.text(&self.lines))
    }

    fn radio(&self) -> Option<&'static RadioType> {
        RadioType::for_board(&self.board()?)
    }

    fn radio_to_edit_functions(&self) -> Result<&'static RadioType, Error> {
        let radio = self.radio().filter(|_| self.can_edit_global_functions());
        radio.ok_or(Error::BadValue("the global functions can't be changed"))
    }

    /// Whether it is clear what belongs to what, and what the radio has.
    fn is_clear(&self, nodes: &[Node]) -> bool {
        let has_tab = |line: &Line| {
            let mut start = line.text.iter().take_while(|b| b.is_ascii_whitespace());
            start.any(|b| *b == b'\t')
        };
        let mut all = nodes.iter();
        self.radio().is_some()
            && aligned(nodes)
            && all.all(|node| !node.is_item())
            && !self.lines.iter().any(has_tab)
    }

    fn with_file<T>(&self, read: impl FnOnce(&File) -> T) -> T {
        let nodes = parse(&self.lines);
        let radio = self.radio().unwrap_or(&crate::radios::T15);
        read(&File {
            radio,
            lines: &self.lines,
            nodes: &nodes,
            names: &given_names(radio, &self.lines, &nodes),
        })
    }

    fn style(&self, nodes: &[Node]) -> Style {
        Style::detect(&self.lines, nodes, "")
    }

    /// Empty if the list can't be edited.
    fn section(&self, kind: &'static SectionKind) -> Section {
        let nodes = parse(&self.lines);
        let is_good = self.is_clear(&nodes) && can_edit(&nodes, kind.key);
        let node = find(&nodes, kind.key).filter(|_| is_good);
        Section::new(kind, &self.lines, &nodes, node, self.style(&nodes))
    }

    /// What the file has for a setting, or what it stands for if it is missing.
    fn texts(&self, path: &[String]) -> Vec<(Vec<String>, String)> {
        self.with_file(|file| {
            let keys: Vec<_> = path.iter().map(String::as_str).collect();
            let text = match (file.at(&keys), keys.as_slice()) {
                (Some(node), _) => node.text(file.lines),
                (None, [list, .., entry, key]) => usual(file, list, entry, key),
                (None, _) => return Vec::new(),
            };
            let quarters = file.get("timezoneMinutes");
            let quarters = quarters.filter(|_| keys == ["timezone"]);
            let quarters = quarters.map(|text| (vec!["timezoneMinutes".to_owned()], text));
            [(path.to_vec(), text)]
                .into_iter()
                .chain(quarters)
                .collect()
        })
    }

    /// Writes the text of a setting.
    fn put(&mut self, path: &[String], text: &str) -> Result<(), Error> {
        let path: Vec<_> = path.iter().map(String::as_str).collect();
        let [list, inside @ .., key] = path.as_slice() else {
            return self.put_at_top(path.first().ok_or(NOT_THERE)?, text);
        };
        let kind = list_kind(list).ok_or(NOT_THERE)?;
        let nodes = parse(&self.lines);
        if !self.is_clear(&nodes) || !can_edit(&nodes, list) {
            return Err(NOT_THERE);
        }
        let entry = inside.last().ok_or(NOT_THERE)?;
        if *list == "qmFavorites" && text == NO_PAGE {
            return self.edit_list(kind, |section| {
                section.remove_entry(entry);
                Ok(())
            });
        }
        // The radio writes all the settings of an entry, so a new one gets them
        // too.
        let missing = self.with_file(|file| {
            let is_new = file.at(&path[..path.len() - 1]).is_none();
            let settings = settings_of(list, entry).into_iter().filter(|_| is_new);
            let settings = settings.map(|(own, ..)| (own, usual(file, list, entry, own)));
            settings.collect::<Vec<_>>()
        });
        self.edit_list(kind, |section| {
            for (own, usual) in missing {
                let text = if own == *key { text } else { &usual };
                section.set(&[inside, &[own]].concat(), text);
            }
            section.set(&path[1..], text);
            Ok(())
        })
    }

    fn put_at_top(&mut self, key: &str, text: &str) -> Result<(), Error> {
        let nodes = parse(&self.lines);
        let is_good = self.is_clear(&nodes) && can_edit(&nodes, key);
        let node = find(&nodes, key).filter(|_| is_good).ok_or(NOT_THERE)?;
        let value = encode(text, node.raw(&self.lines).starts_with(b"\""));
        let line = &mut self.lines[node.line].text;
        match &node.value {
            Some(range) => {
                line.splice(range.clone(), value);
            }
            None => {
                line.truncate(line.trim_ascii_end().len());
                line.push(b' ');
                line.extend(value);
            }
        }
        Ok(())
    }

    fn edit_list(
        &mut self,
        kind: &'static SectionKind,
        edit: impl FnOnce(&mut Section) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut section = self.section(kind);
        edit(&mut section)?;
        if !section.has_changes() {
            return Ok(());
        }
        let nodes = parse(&self.lines);
        let style = self.style(&nodes);
        let lines = section.lines;
        match find(&nodes, kind.key) {
            Some(node) => {
                self.lines.splice(node.line..=node.last_line(), lines);
            }
            None => {
                // The radio needs to know the knobs before the switches that they
                // work.
                let next = match kind.key {
                    "potsConfig" => find(&nodes, "flexSwitches"),
                    _ => None,
                };
                let place = next.map_or(self.lines.len(), |next| next.line);
                insert_lines(&mut self.lines, place, lines, &style);
            }
        }
        Ok(())
    }

    /// The settings that can be changed, in the order of the radio's menus.
    fn facts(&self) -> Vec<Facts> {
        fn visit(setting: &Setting, name: Option<&str>, group: &'static str, all: &mut Vec<Facts>) {
            for child in &setting.children {
                visit(child, Some(&setting.label), group, all);
            }
            let Some(control) = &setting.control else {
                return;
            };
            let unit = unit_of(&setting.path);
            let text = || RadioValue::Text(setting.value.clone());
            let fact = Fact {
                path: setting.path.clone(),
                label: setting.label.clone(),
                text: setting.value.clone(),
                meaning: control.meaning().unwrap_or_else(text),
            };
            match all.iter_mut().find(|facts| facts.unit == unit) {
                Some(facts) => facts.settings.push(fact),
                None => all.push(Facts {
                    name: (unit.len() > 1).then(|| name.unwrap_or_default().to_owned()),
                    unit,
                    group,
                    settings: vec![fact],
                }),
            }
        }
        let mut all = Vec::new();
        for group in self.settings().groups() {
            for setting in &group.settings {
                visit(setting, None, group.title, &mut all);
            }
        }
        let functions = self.section(&SPECIAL_FUNCTION_DATA);
        for entry in functions.entries() {
            let names = [("swtch", "Switch"), ("func", "Function"), ("def", "Value")];
            let reader = functions.reader();
            let settings = names.map(|(key, label)| {
                let text = reader.get(&[&entry, key]);
                let normal = normal_number(&text).unwrap_or_default();
                Fact {
                    path: [GLOBAL_FUNCTIONS, &entry, key].map(str::to_owned).to_vec(),
                    label: label.to_owned(),
                    text,
                    meaning: RadioValue::Text(String::from_utf8_lossy(&normal).into_owned()),
                }
            });
            let number = entry.parse::<u32>().unwrap_or(0);
            all.push(Facts {
                unit: vec![GLOBAL_FUNCTIONS.to_owned(), entry],
                group: "Global functions",
                name: Some(format!("GF{}", number.saturating_add(1))),
                settings: settings.into(),
            });
        }
        all
    }

    /// What was changed here and also, in another way, in the file.
    fn conflicts(&self, on_disk: &RadioFile) -> Vec<RadioChange> {
        let (old, theirs) = (self.on_disk().facts(), on_disk.facts());
        let own = differences(&old, &self.facts());
        let others = differences(&old, &theirs);
        let mut both = differences(&self.facts(), &theirs);
        both.retain(|change| has_unit(&own, &change.unit) && has_unit(&others, &change.unit));
        for change in &mut both {
            change.is_conflict = true;
        }
        both
    }

    /// Writes the file in one step, so that it is always whole.
    fn replace_file(
        &mut self,
        old: &[u8],
        new: Vec<u8>,
        backups: &RadioBackups,
    ) -> Result<(), Error> {
        if new != old {
            backups.keep(old, SystemTime::now())?;
            replace(&self.path, &new, Some(old))?;
            let written = fs::read(&self.path).map_err(|e| Error::io(&self.path, e))?;
            if written != new {
                return Err(Error::NotAsWritten(self.path.clone()));
            }
        }
        *self = RadioFile {
            script_files: self.script_files.take(),
            ..RadioFile::from_bytes(&self.path, new)
        };
        Ok(())
    }

    /// Gives a simulated radio's temporary card these settings, with the model
    /// that the card has selected. Returns the copy that the radio starts with.
    pub(crate) fn write_for_simulator(&self, path: PathBuf) -> Result<RadioFile, Error> {
        let old = match fs::read(&path) {
            Ok(old) => old,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(Error::io(&path, e)),
        };
        let mut bytes = self.to_bytes();
        let selected = RadioSettings::from_bytes(&old);
        if let Some(model) = selected.selected_model()
            && self.settings().selected_model() != Some(model)
        {
            bytes = with_selected_model(&bytes, model).unwrap_or(bytes);
        }
        fs::write(&path, &bytes).map_err(|e| Error::io(&path, e))?;
        Ok(RadioFile::from_bytes(path, bytes))
    }
}

const NOT_THERE: Error =
    Error::BadValue("a setting that was changed isn't in this file, or in another form");

/// Whether the file has a setting at the top once at most, in the form that this
/// library expects.
fn can_edit(nodes: &[Node], key: &str) -> bool {
    let mut same = nodes.iter().filter(|node| node.key.as_deref() == Some(key));
    let kind = list_kind(key);
    match (same.next(), same.next()) {
        (None, _) => kind.is_some(),
        (Some(node), None) => match kind {
            Some(kind) => Section::problem(kind, node).is_none(),
            None => node.children.is_empty(),
        },
        _ => false,
    }
}

fn has_unit(changes: &[RadioChange], unit: &Unit) -> bool {
    changes.iter().any(|change| change.unit == *unit)
}

/// What is different in `new`. Leaves out what only one of them can have.
fn differences(old: &[Facts], new: &[Facts]) -> Vec<RadioChange> {
    let find = |all: &'_ [Facts], unit: &Unit| all.iter().position(|facts| facts.unit == *unit);
    let removed = old.iter().filter(|facts| find(new, &facts.unit).is_none());
    let mut changes = Vec::new();
    for facts in new.iter().chain(removed) {
        let before = find(old, &facts.unit).map(|index| &old[index]);
        let after = find(new, &facts.unit).map(|index| &new[index]);
        let is_function = facts.unit[0] == GLOBAL_FUNCTIONS;
        let mut differences = Vec::new();
        for fact in &facts.settings {
            let same = |facts: Option<&'_ Facts>| {
                let settings = facts?.settings.iter();
                let mut same = settings.filter(|other| other.path == fact.path);
                same.next()
                    .map(|fact| (fact.text.clone(), fact.meaning.clone()))
            };
            let (before, after) = match (same(before), same(after)) {
                (Some(before), Some(after)) if before.1 != after.1 => (before.0, after.0),
                (Some(before), None) if is_function => (before.0, String::new()),
                (None, Some(after)) if is_function => (String::new(), after.0),
                _ => continue,
            };
            differences.push(RadioDifference {
                label: fact.label.clone(),
                before,
                after,
            });
        }
        if !differences.is_empty() {
            changes.push(RadioChange {
                group: facts.group,
                name: facts.name.clone(),
                differences,
                is_conflict: false,
                unit: facts.unit.clone(),
            });
        }
    }
    changes
}

// Keeps the table of settings and the lists here in step.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::radio_fields::Kind;

    #[test]
    fn every_list_can_be_read() {
        for list in LISTS {
            if list.key == GLOBAL_FUNCTIONS {
                continue;
            }
            for entry in ["0", "SA", "SW1"] {
                for (key, _, kind) in settings_of(list.key, entry) {
                    let nested = list.nested.iter().flat_map(|(_, values)| values.iter());
                    let mut values = list.values.iter().chain(nested);
                    assert!(values.any(|value| *value == key), "{} {key}", list.key);
                    assert!(!matches!(kind, Kind::Shown(_)));
                }
            }
        }
    }
}
