// SPDX-License-Identifier: GPL-3.0-or-later

//! Changing the radio's own settings in `RADIO/radio.yml`.
//!
//! Only the line of a setting that someone changes becomes another one.
//! Everything else stays as it is written, above all the calibration of the
//! sticks. A radio refuses the whole file if its `checksum` doesn't match, but
//! does without one. So a changed file is saved with a new one, or without if it
//! had none that fitted.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::slice;
use std::sync::Arc;
use std::time::SystemTime;

use crate::button::{COLOURS, PARTS};
use crate::card::{Card, ModelEntry};
use crate::checksum;
use crate::error::Error;
use crate::item::{aligned, normal_number};
use crate::model::{Model, Overwrite};
use crate::names::{Switch, SwitchKind};
use crate::on_card::OnCard;
use crate::radio::{
    MODEL_NUMBER, RadioSettings, Setting, given_names, is_private, number_of_model, top_setting,
    with_selected_model,
};
use crate::radio_backup::{RadioBackup, RadioBackups};
use crate::radio_control::{RadioControl, RadioValue};
use crate::radio_fields::{
    File, Kind, NO_PAGE, NO_TWO_ALIKE, OWNER_ID, SELECTED_MODEL, Which, has_setting, in_use,
    is_colour, kind_of, port_mode, settings_of, unused_port, usual,
};
use crate::radio_trial::RadioTrial;
use crate::radios::RadioType;
use crate::script_file::ScriptFile;
use crate::section::{Layout, Section, SectionKind, is_even, plain_number};
use crate::special_function::{
    self, Limits, SPECIAL_FUNCTION_DATA, SPECIAL_FUNCTIONS, SpecialFunction, SpecialFunctionEdit,
};
use crate::storage::{Replacement, read_all_settled, read_settled, replace_all};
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
        &list(
            "switchConfig",
            Named,
            &[
                "name",
                "type",
                "start",
                "onColorLuaOverride",
                "offColorLuaOverride",
            ],
            &[],
        ),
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
    const TIME_ZONE: &[&str] = &["timezone", "timezoneMinutes"];
    const VARIO: &[&str] = &["varioPitch", "varioRange"];
    const BRIGHTNESS: &[&str] = &["backlightBright", "blOffBright"];
    const MODULE: &[&str] = &["internalModule", "internalModuleBaudrate"];
    match key {
        "vBatMin" | "vBatMax" => BATTERY,
        "timezone" | "timezoneMinutes" => TIME_ZONE,
        "varioPitch" | "varioRange" => VARIO,
        "backlightBright" | "blOffBright" => BRIGHTNESS,
        "internalModule" | "internalModuleBaudrate" => MODULE,
        _ => &[],
    }
}

/// Whether this is the model that the radio starts with.
pub(crate) fn is_selected_model(unit: &[String]) -> bool {
    matches!(unit, [key] if SELECTED_MODEL.contains(&key.as_str()))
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
    /// Whether it can be changed, as the other settings are now.
    is_offered: bool,
    /// Exactly what the file has for it, if anything.
    written: Vec<Option<Vec<u8>>>,
    port: Option<Port>,
}

/// What a serial port does if the file leaves that to the radio, which depends on
/// other settings.
struct Port {
    is_left_to_radio: bool,
    text: String,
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
#[derive(Clone, PartialEq, Eq)]
pub struct RadioDifference {
    pub label: String,
    /// Readable, as in [`Setting::value`]. This can be the owner's ID, which may
    /// show on the screen but not in a log. `Debug` leaves it out.
    pub before: String,
    pub after: String,
    /// As in [`Setting::is_private`].
    pub(crate) is_private: bool,
}

/// Leaves out values that can identify a person.
impl fmt::Debug for RadioDifference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("RadioDifference");
        debug.field("label", &self.label);
        if self.is_private {
            return debug.finish_non_exhaustive();
        }
        debug
            .field("before", &self.before)
            .field("after", &self.after)
            .finish()
    }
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
    /// Whether they were also changed here, in another way, or can't go together
    /// with a change here, such as the same use for two serial ports.
    pub is_conflict: bool,
    pub(crate) unit: Unit,
}

impl RadioChange {
    /// Whether it is of an entry in one of these lists.
    fn is_in(&self, lists: &[&str]) -> bool {
        self.unit.len() > 1 && lists.contains(&self.unit[0].as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "the settings may not have been saved"]
pub enum RadioSaveOutcome {
    Saved,
    /// Nothing was changed, so the file was left alone.
    NothingToSave,
    /// Nothing was written, because these were changed both here and in the
    /// file, or can't go together. `before` is what they are here, and `after` in
    /// the file.
    ChangedOnDisk(Vec<RadioChange>),
    /// Nothing was written, because the simulated radio refused the new file and
    /// started with its default settings.
    Refused,
    /// Nothing was written, because the simulated radio changed these settings by
    /// itself. `before` is what it was given, and `after` what it made of that.
    NotKept(Vec<RadioChange>),
}

/// Models for FrSky's ACCESS that have no ID of their own, while the radio's
/// settings get another owner's ID. Show both IDs: which one the receivers know
/// can't be seen from the files.
#[derive(Clone, PartialEq, Eq)]
pub struct ModelsWithoutId {
    pub models: Vec<ModelEntry>,
    /// The one that is on the card now.
    pub old: String,
    /// The one that the settings get. If it is empty, the radio makes one up.
    pub new: String,
}

/// Leaves out the IDs, which can identify a person.
impl fmt::Debug for ModelsWithoutId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelsWithoutId")
            .field("models", &self.models)
            .finish_non_exhaustive()
    }
}

/// The owner's ID for [`ModelsWithoutId`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelsOwnerId {
    /// It is written into the models' files, and the backups get a copy of each file
    /// as it was.
    Old,
    /// The radio gives it to such a model when it selects it. Their files stay as
    /// they are.
    New,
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
    /// `None` if it isn't known which card the file is of.
    pub(crate) on_card: Option<Arc<OnCard>>,
    /// The models that someone has seen, and what they chose for them.
    models_owner_id: Option<(ModelsWithoutId, ModelsOwnerId)>,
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
            on_card: None,
            models_owner_id: None,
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
        let is_good = |key: &str| find(&nodes, key).is_none() || can_edit(&nodes, key);
        let card = self.on_card.as_deref();
        let mut settings = RadioSettings::read(&self.lines, card, Which::All, &|key| {
            is_clear && can_edit(&nodes, key) && changed_with(key).is_none_or(is_good)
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
        if path == [OWNER_ID] && *value == RadioValue::Text(String::new()) {
            let reason = "the radio would replace an empty ID with one of its own";
            return Err(Error::BadValue(reason));
        }
        if control.value().as_ref() == Some(value) {
            return Ok(());
        }
        let changes = self.with_file(|file| kind.stored(file, &path, value));
        let changes = changes.ok_or(Error::BadValue("not a value for this setting"))?;
        let mut new = self.clone();
        for (path, text) in changes {
            new.put(&path, text.as_bytes())?;
        }
        *self = new;
        Ok(())
    }

    /// Makes a file in the card's `MODELS` the model that the radio starts with.
    /// This changes the same setting as [`set`](Self::set) does for `Selected
    /// model`.
    pub fn select_model(&mut self, file: &str) -> Result<(), Error> {
        let key = self.with_file(|file| file.selected_model_key());
        if self.settings().setting(&[key]).is_none() {
            return Err(NOT_THERE);
        }
        let code = match number_of_model(file).filter(|_| key == MODEL_NUMBER) {
            Some(number) => number.to_string(),
            None => file.to_owned(),
        };
        self.set(&[key], &RadioValue::Choice(code))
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
            SpecialFunctionEdit::Switch(Switch { inverted, kind }) => {
                !matches!(kind, SwitchKind::Unknown(_))
                    && !kind.is_of_a_model()
                    && (!inverted || kind.has_opposite())
            }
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

    /// The contents, without the checksum if anything has changed.
    /// [`save`](Self::save) adds a new one.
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
        let on_disk = self.with_bytes(bytes);
        on_disk.check_follows(self)?;
        let conflicts = self.conflicts(&on_disk);
        Ok(match conflicts.is_empty() {
            true => RadioDiskState::Changed,
            false => RadioDiskState::Conflict(conflicts),
        })
    }

    /// Writes the changes to the file, after keeping a copy of it as it is.
    ///
    /// If the radio changed something else in the meantime, that is kept. If it
    /// changed a setting that was changed here too, `overwrite` decides.
    ///
    /// `trial` tries the new file first, and the card only gets it if the
    /// simulated radio starts with these settings. Nothing checks them without it,
    /// so leave it out only for a card that no radio gets.
    ///
    /// With another owner's ID, the first try can fail with
    /// [`Error::AsksAboutModels`]: models for FrSky's ACCESS that have no copy of the
    /// old one would get the new one from the radio. Show them to the person, and
    /// try again after [`set_models_owner_id`](Self::set_models_owner_id).
    pub fn save(
        &mut self,
        overwrite: Overwrite,
        backups: &RadioBackups,
        trial: Option<&RadioTrial>,
    ) -> Result<RadioSaveOutcome, Error> {
        if !self.has_changes() {
            return Ok(RadioSaveOutcome::NothingToSave);
        }
        let on_disk = read_settled(&self.path)?;
        let mut new = self.clone();
        if on_disk != self.disk {
            new = self.with_bytes(on_disk.clone());
            new.check_follows(self)?;
            let conflicts = self.conflicts(&new);
            if overwrite == Overwrite::Ask && !conflicts.is_empty() {
                return Ok(RadioSaveOutcome::ChangedOnDisk(conflicts));
            }
            let mut changes = self.changes();
            let more = conflicts.into_iter();
            changes.extend(more.filter(|change| !has_unit(&self.changes(), &change.unit)));
            new.take_over(&changes, self)?;
        }
        new.check_selected_model(&on_disk)?;
        let mut bytes = new.to_bytes();
        if bytes != on_disk {
            bytes = checksum::renewed(&on_disk, bytes);
        }
        if let Some(trial) = trial.filter(|_| bytes != on_disk) {
            let Some(changes) = self.changed_by_radio(&bytes, &on_disk, trial)? else {
                return Ok(RadioSaveOutcome::Refused);
            };
            if !changes.is_empty() {
                return Ok(RadioSaveOutcome::NotKept(changes));
            }
        }
        self.replace_file(Some(&on_disk), bytes, backups)?;
        Ok(RadioSaveOutcome::Saved)
    }

    /// Chooses the owner's ID for the models in [`Error::AsksAboutModels`], for the
    /// next time that this is saved or a copy is put back. If there are others by
    /// then, or other IDs, that asks again.
    pub fn set_models_owner_id(&mut self, seen: ModelsWithoutId, id: ModelsOwnerId) {
        self.models_owner_id = Some((seen, id));
    }

    /// Puts a copy back in place of the file, after keeping a copy of that one
    /// too. Anything that wasn't saved here is lost.
    ///
    /// The radio keeps its selected model if the one that was selected at that
    /// time is no longer on the card. If the copy has another owner's ID, this asks
    /// about the models as [`save`](Self::save) does.
    ///
    /// This works for a damaged, empty or missing file too. If it can't be opened,
    /// start from [`from_bytes`](Self::from_bytes) with its path and no contents.
    pub fn restore(&mut self, backup: &RadioBackup, backups: &RadioBackups) -> Result<(), Error> {
        let on_disk = match read_all_settled(slice::from_ref(&self.path)) {
            Ok(mut files) => files.pop(),
            Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let mut bytes = fs::read(&backup.path).map_err(|e| Error::io(&backup.path, e))?;
        let copy = RadioFile::from_bytes(&backup.path, bytes.clone());
        // A damaged file may no longer say which radio it is of, or not in full.
        let there = self.with_bytes(on_disk.clone().unwrap_or_default());
        let board = |file: &RadioFile| file.board().filter(|_| !file.is_damaged());
        let board = board(&there).or_else(|| board(self));
        if copy.is_damaged() || copy.board().is_none() {
            return Err(Error::Damaged(copy.path));
        }
        if board.is_some() && copy.board() != board {
            return Err(Error::BadValue("this copy is of another radio"));
        }
        let old = RadioSettings::from_bytes(&bytes);
        let now = [&there.disk, &self.disk].map(|file| RadioSettings::from_bytes(file));
        let mut now = now.iter().filter_map(|settings| settings.selected_model());
        if !old
            .selected_model()
            .is_some_and(|model| self.has_model(model))
            && let Some(model) = now.find(|model| self.has_model(model))
        {
            bytes = with_selected_model(&bytes, model).unwrap_or(bytes);
        }
        // The radio can have newer firmware by now, which would refuse a checksum
        // of some older versions.
        bytes = checksum::renewed(&copy.disk, bytes);
        self.replace_file(on_disk.as_deref(), bytes, backups)
    }

    /// What a simulated radio changed: `sent` is what it was given, and
    /// `simulated` what it has now. `before` is what the setting is here, and
    /// `after` in the simulated radio.
    ///
    /// The selected model only counts between copies of the same file, because a
    /// simulated radio has the model selected that a person has open.
    ///
    /// Nothing counts if the simulated file [is damaged](Self::is_damaged), for
    /// example because the simulator stopped while it wrote it.
    pub fn changes_in_simulator(
        &self,
        sent: &RadioFile,
        simulated: &RadioFile,
    ) -> Vec<RadioChange> {
        if simulated.is_damaged() {
            return Vec::new();
        }
        let (sent_facts, theirs) = (sent.facts(), simulated.facts());
        let mut changed = differences(&sent_facts, &theirs);
        if sent.path != self.path || simulated.path != self.path {
            // A simulator has the model selected that a person has open.
            changed.retain(|change| !is_selected_model(&change.unit));
        }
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
        let is_changed = |change: &RadioChange| has_unit(&changed, &change.unit);
        let taken: Vec<_> = here.iter().filter(|c| is_changed(c)).cloned().collect();
        let clashes = self.clashes_after(&taken, simulated);
        here.retain(|change| is_changed(change) || change.is_in(&clashes));
        for change in &mut here {
            change.is_conflict = has_unit(&own, &change.unit) || change.is_in(&clashes);
        }
        here
    }

    /// Makes these changes here too. `other` is the copy that has them. Nothing
    /// changes if one of them isn't possible.
    pub fn take_over(&mut self, changes: &[RadioChange], other: &RadioFile) -> Result<(), Error> {
        if other.is_damaged() {
            return Err(Error::Damaged(other.path.clone()));
        }
        let new = self.with_changes(changes, other)?;
        if !new.clashes([self, other]).is_empty() {
            return Err(Error::BadValue(
                "two ports, keys, favourites or switches would then have the same",
            ));
        }
        *self = new;
        Ok(())
    }

    fn with_changes(&self, changes: &[RadioChange], other: &RadioFile) -> Result<RadioFile, Error> {
        let facts = other.facts();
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
            for fact in theirs.settings.iter().filter(|fact| fact.is_offered) {
                // A name can be the same without having the same bytes.
                let is_name = matches!(fact.meaning, RadioValue::Text(_));
                if is_name && new.meaning(&fact.path).as_ref() == Some(&fact.meaning) {
                    continue;
                }
                let texts = other.texts(&fact.path);
                // Leaves alone what is the same, down to the last byte.
                if new.texts(&fact.path) == texts {
                    continue;
                }
                for (path, text) in texts {
                    new.put(&path, &text)?;
                }
            }
        }
        Ok(new)
    }

    /// The lists where two entries have the same though they can't, unless those
    /// two have the same in one of the copies that this was made from. The radio
    /// can make such a file itself: a key without a page gets its usual one back,
    /// also if another key opens that now.
    fn clashes(&self, copies: [&RadioFile; 2]) -> Vec<&'static str> {
        let alike = |file: &RadioFile, list: &str| {
            let used = file.with_file(|file| in_use(file, list));
            let mut pairs = Vec::new();
            for (index, (entry, value)) in used.iter().enumerate() {
                let others = used[..index].iter().filter(|(_, other)| other == value);
                pairs.extend(others.map(|(other, _)| (other.clone(), entry.clone())));
            }
            pairs
        };
        let lists = NO_TWO_ALIKE.into_iter().map(|(list, _)| list);
        lists
            .filter(|list| {
                let known = copies.map(|copy| alike(copy, list)).concat();
                alike(self, list).iter().any(|pair| !known.contains(pair))
            })
            .collect()
    }

    /// What a setting that can be changed is now.
    fn meaning(&self, path: &[String]) -> Option<RadioValue> {
        let settings = self.settings();
        settings.setting(path)?.control.as_ref()?.meaning()
    }

    fn clashes_after(&self, changes: &[RadioChange], other: &RadioFile) -> Vec<&'static str> {
        let new = self.with_changes(changes, other);
        new.map_or_else(|_| Vec::new(), |new| new.clashes([self, other]))
    }

    fn on_disk(&self) -> RadioFile {
        self.with_bytes(self.disk.clone())
    }

    /// The same file with something else in it.
    pub(crate) fn with_bytes(&self, bytes: Vec<u8>) -> RadioFile {
        RadioFile {
            script_files: self.script_files.clone(),
            on_card: self.on_card.clone(),
            ..RadioFile::from_bytes(&self.path, bytes)
        }
    }

    /// The lines of the file with settings that belong together.
    pub(crate) fn written(&self, unit: &[String]) -> Vec<Option<Vec<&[u8]>>> {
        let nodes = parse(&self.lines);
        let Some((first, rest)) = unit.split_first() else {
            return Vec::new();
        };
        let keys = match (rest, belonging(first)) {
            ([], keys @ [_, ..]) => keys.to_vec(),
            _ => vec![first.as_str()],
        };
        let lines = |key: &str| {
            let first = find(&nodes, key)?;
            let node = (rest.iter()).try_fold(first, |node, key| node.child(key))?;
            let lines = &self.lines[node.line..=node.last_line()];
            Some(lines.iter().map(|line| &*line.text).collect())
        };
        keys.into_iter().map(lines).collect()
    }

    pub(crate) fn board(&self) -> Option<String> {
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

    /// Whether a part of the file is clearly missing, for example because the
    /// radio lost power while it wrote it, or its checksum is wrong. Nothing in it
    /// can be changed then: that would take away the checksum, which makes the
    /// radio reject the file.
    /// [`restore`](Self::restore) puts a copy back.
    pub fn is_damaged(&self) -> bool {
        // With this, the radio accepts any checksum.
        let is_edited =
            || self.with_file(|file| file.get("manuallyEdited")).as_deref() == Some("1");
        self.disk.contains(&0) || (checksum::fits(&self.disk) == Some(false) && !is_edited())
    }

    /// Refuses to select a model that was deleted in the meantime.
    fn check_selected_model(&self, on_disk: &[u8]) -> Result<(), Error> {
        let (new, old) = (self.settings(), RadioSettings::from_bytes(on_disk));
        match new.selected_model() {
            Some(model) if old.selected_model() != Some(model) && !self.has_model(model) => {
                let reason = "the model that you selected is no longer on the card";
                Err(Error::BadValue(reason))
            }
            _ => Ok(()),
        }
    }

    /// Whether the file is of a card with this model.
    fn has_model(&self, file: &str) -> bool {
        let card = self.path.ancestors().nth(2);
        card.is_some_and(|card| card.join("MODELS").join(file).is_file())
    }

    /// Whether this can be what the radio made of `before`.
    fn check_follows(&self, before: &RadioFile) -> Result<(), Error> {
        let (board, old) = (self.board(), before.board());
        let damaged = || Err(Error::Damaged(self.path.clone()));
        if self.is_damaged() || (board.is_none() && old.is_some()) {
            return damaged();
        }
        if board != old {
            return Err(Error::BadValue(
                "the card now has the settings of another radio",
            ));
        }
        match self.has_lost_its_end(before) {
            true => damaged(),
            false => Ok(()),
        }
    }

    /// Whether it was cut short, without a checksum that shows it, seen from what
    /// it was before.
    fn has_lost_its_end(&self, before: &RadioFile) -> bool {
        if checksum::fits(&self.disk) == Some(true) {
            return false;
        }
        let before = before.on_disk();
        let (nodes, old) = (parse(&self.lines), parse(&before.lines));
        // The radio leaves out lists that are empty, but its keys usually have
        // pages.
        let is_setting =
            |key: &&str| *key == "keyShortcuts" || (list_kind(key).is_none() && *key != "checksum");
        let mut keys = old.iter().rev().filter_map(|node| node.key.as_deref());
        let last = keys.find(is_setting);
        last.is_some_and(|last| find(&nodes, last).is_none())
    }

    /// Whether it is clear what belongs to what, and what the radio has.
    fn is_clear(&self, nodes: &[Node]) -> bool {
        let has_tab = |line: &Line| {
            let mut start = line.text.iter().take_while(|b| b.is_ascii_whitespace());
            start.any(|b| *b == b'\t')
        };
        let mut all = nodes.iter();
        self.radio().is_some()
            && !self.is_damaged()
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
            card: self.on_card.as_deref(),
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
    fn texts(&self, path: &[String]) -> Vec<(Vec<String>, Vec<u8>)> {
        self.with_file(|file| {
            let keys: Vec<_> = path.iter().map(String::as_str).collect();
            let text = match (file.at(&keys), keys.as_slice()) {
                (Some(_), _) if is_colour(&keys) => file.text(&keys).unwrap_or_default().into(),
                (Some(node), _) => node.bytes(file.lines),
                (None, [list, .., entry, key]) => usual(file, list, entry, key).into_bytes(),
                (None, _) => return Vec::new(),
            };
            let quarters = file.get("timezoneMinutes");
            let quarters = quarters.filter(|_| keys == ["timezone"]);
            let quarters =
                quarters.map(|text| (vec!["timezoneMinutes".to_owned()], text.into_bytes()));
            [(path.to_vec(), text)]
                .into_iter()
                .chain(quarters)
                .collect()
        })
    }

    /// Writes the text of a setting.
    fn put(&mut self, path: &[String], text: &[u8]) -> Result<(), Error> {
        let path: Vec<_> = path.iter().map(String::as_str).collect();
        let [list, inside @ .., _] = path.as_slice() else {
            return self.put_at_top(path.first().ok_or(NOT_THERE)?, text);
        };
        let kind = list_kind(list).ok_or(NOT_THERE)?;
        let nodes = parse(&self.lines);
        if !self.is_clear(&nodes) || !can_edit(&nodes, list) {
            return Err(NOT_THERE);
        }
        let entry = inside.last().ok_or(NOT_THERE)?;
        if *list == "qmFavorites" && text == NO_PAGE.as_bytes() {
            return self.edit_list(kind, |section| {
                section.remove_entry(entry);
                Ok(())
            });
        }
        // The radio writes all the settings of an entry, so a new one gets them
        // too.
        let missing = self.with_file(|file| {
            let is_new = file.at(&path[..path.len() - 1]).is_none();
            let settings = settings_of(list).into_iter().map(|(own, ..)| own);
            let settings =
                settings.filter(|own| is_new && has_setting(file.radio, list, entry, own));
            let settings = settings.map(|own| (own, usual(file, list, entry, own)));
            settings.collect::<Vec<_>>()
        });
        let old = self.with_file(|file| file.text(&path));
        self.edit_list(kind, |section| {
            for (own, usual) in missing {
                let path = [&[*list], inside, &[own]].concat();
                write(section, &path, None, usual.as_bytes());
            }
            write(section, &path, old.as_deref(), text);
            Ok(())
        })
    }

    fn put_at_top(&mut self, key: &str, text: &[u8]) -> Result<(), Error> {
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
        fn visit(
            file: &File,
            setting: &Setting,
            name: Option<&str>,
            group: &'static str,
            all: &mut Vec<Facts>,
        ) {
            for child in &setting.children {
                visit(file, child, Some(&setting.label), group, all);
            }
            let path: Vec<_> = setting.path.iter().map(String::as_str).collect();
            if !kind_of(&path).is_some_and(|kind| !matches!(kind, Kind::Shown(_))) {
                return;
            }
            let unit = unit_of(&setting.path);
            let meaning = setting.control.as_ref().and_then(RadioControl::meaning);
            let mut written = vec![file.raw(&path)];
            if path == ["timezone"] {
                written.push(file.raw(&["timezoneMinutes"]));
            }
            if is_colour(&path) {
                written.extend(PARTS.map(|part| file.raw(&[&path[..], &[part]].concat())));
            }
            let port = match path.as_slice() {
                ["serialPort", port, "mode"] => {
                    let code = unused_port(file, port);
                    let mode = file.text(&path);
                    Some(Port {
                        is_left_to_radio: mode.is_none_or(|mode| mode == "NONE"),
                        text: port_mode(code).to_owned(),
                        meaning: RadioValue::Choice(code.to_owned()),
                    })
                }
                _ => None,
            };
            let fact = Fact {
                label: setting.label.clone(),
                text: setting.value.clone(),
                meaning: meaning.unwrap_or_else(|| RadioValue::Text(setting.value.clone())),
                is_offered: setting.control.is_some(),
                written,
                port,
                path: setting.path.clone(),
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
        let settings = self.settings();
        self.with_file(|file| {
            for group in settings.groups() {
                for setting in &group.settings {
                    visit(file, setting, None, group.title, &mut all);
                }
            }
        });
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
                    is_offered: true,
                    written: vec![Some(text.clone().into_bytes())],
                    port: None,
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

    /// What was changed here and also, in another way, in the file, or what can't
    /// go together.
    fn conflicts(&self, on_disk: &RadioFile) -> Vec<RadioChange> {
        let (old, ours, theirs) = (self.on_disk().facts(), self.facts(), on_disk.facts());
        let own = differences(&old, &ours);
        let others = differences(&old, &theirs);
        let mut both = differences(&ours, &theirs);
        let clashes = on_disk.clashes_after(&own, self);
        both.retain(|change| {
            let is_changed_there = has_unit(&others, &change.unit)
                || is_changed_unseen(&change.unit, &old, &ours, &theirs);
            has_unit(&own, &change.unit) && is_changed_there || change.is_in(&clashes)
        });
        for change in &mut both {
            change.is_conflict = true;
        }
        both
    }

    /// Writes the file in one step, so that it is always whole.
    fn replace_file(
        &mut self,
        old: Option<&[u8]>,
        new: Vec<u8>,
        backups: &RadioBackups,
    ) -> Result<(), Error> {
        if old != Some(&new) {
            let mut files = match old {
                Some(old) => self.models_to_keep_owner_id(old, &new)?,
                None => Vec::new(),
            };
            let now = SystemTime::now();
            backups.keep_models(&files, now)?;
            let copy = match old.filter(|old| !old.is_empty()) {
                Some(old) => Some(backups.keep(old, now)?),
                None => None,
            };
            files.push(Replacement {
                path: self.path.clone(),
                bytes: new.clone(),
                expected: old.map(<[u8]>::to_vec),
            });
            replace_all(&files)?;
            for file in files {
                let is_right = fs::read(&file.path).is_ok_and(|written| written == file.bytes);
                if !is_right {
                    return Err(Error::NotAsWritten(file.path));
                }
            }
            if let Some(copy) = copy {
                backups.remove_oldest(&copy);
            }
        }
        *self = self.with_bytes(new);
        Ok(())
    }

    /// What to write into the card's models if these two have another owner's ID,
    /// which only happens after someone chose that for each of them.
    fn models_to_keep_owner_id(&self, old: &[u8], new: &[u8]) -> Result<Vec<Replacement>, Error> {
        // The end of a line is missing if the radio lost power while it wrote it.
        let whole = old.iter().rposition(|byte| *byte == b'\n');
        let id = top_setting(&old[..whole.unwrap_or(0)], OWNER_ID);
        let new_id = top_setting(new, OWNER_ID);
        if id.is_empty() || id == new_id {
            return Ok(Vec::new());
        }
        let folder = self.path.parent().and_then(Path::parent);
        let card = folder.and_then(|folder| Card::open(folder).ok());
        let Some(card) = card.filter(|card| card.settings_path() == self.path) else {
            return Ok(Vec::new());
        };
        let files = card.models_to_keep_owner_id(&id)?;
        if files.is_empty() {
            return Ok(files);
        }
        let mut models = card.models()?;
        models.retain(|model| {
            let mut names = files.iter().filter_map(|file| file.path.file_name());
            names.any(|name| *name == *model.file)
        });
        let [old, new] = [id, new_id].map(|id| String::from_utf8_lossy(&id).into_owned());
        let is_seen = |seen: &ModelsWithoutId| {
            (&seen.old, &seen.new) == (&old, &new)
                && models.iter().all(|model| seen.models.contains(model))
        };
        match &self.models_owner_id {
            Some((seen, id)) if is_seen(seen) => Ok(match id {
                ModelsOwnerId::Old => files,
                ModelsOwnerId::New => Vec::new(),
            }),
            _ => Err(Error::AsksAboutModels(ModelsWithoutId { models, old, new })),
        }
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
        if checksum::fits_as_if_edited(&bytes) {
            // The simulator can have newer firmware, which refuses that.
            bytes = checksum::renewed(&bytes, bytes.clone());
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
            Some(kind) => {
                Section::problem(kind, node).is_none() && node.children.iter().all(has_good_colours)
            }
            None => node.children.is_empty(),
        },
        _ => false,
    }
}

/// Whether each colour of a switch is there once at most, with only its parts.
fn has_good_colours(switch: &Node) -> bool {
    COLOURS.into_iter().all(|key| {
        let is_same = |node: &&Node| node.key.as_deref() == Some(key);
        let mut same = switch.children.iter().filter(is_same);
        let first = same.next();
        let is_good = |node: &Node| {
            let mut parts = node.children.iter();
            node.value.is_none() && is_even(node) && parts.all(|part| part.children.is_empty())
        };
        first.is_none_or(is_good) && same.next().is_none()
    })
}

/// Writes a setting of a list. The text of a colour has its parts, and those that
/// stay as they are in `old` keep their lines.
fn write(section: &mut Section, path: &[&str], old: Option<&str>, text: &[u8]) {
    let inside = &path[1..];
    if !is_colour(path) {
        section.set_bytes(inside, text);
        return;
    }
    let mut old = old.into_iter().flat_map(|old| old.split(','));
    for (part, text) in PARTS.into_iter().zip(text.split(|byte| *byte == b',')) {
        if old.next().is_none_or(|old| old.as_bytes() != text) {
            section.set_bytes(&[inside, &[part]].concat(), text);
        }
    }
}

/// Whether `theirs` changed something in these settings that it doesn't offer, but
/// that `ours` does since another of them changed: the colour of a switch without
/// a type, for example.
fn is_changed_unseen(unit: &Unit, old: &[Facts], ours: &[Facts], theirs: &[Facts]) -> bool {
    fn find<'a>(all: &'a [Facts], unit: &Unit, path: &[String]) -> Option<&'a Fact> {
        let facts = all.iter().find(|facts| facts.unit == *unit)?;
        facts.settings.iter().find(|fact| fact.path == path)
    }
    let ours = ours.iter().filter(|facts| facts.unit == *unit);
    let mut offered = ours
        .flat_map(|facts| &facts.settings)
        .filter(|fact| fact.is_offered);
    offered.any(|fact| {
        let before = find(old, unit, &fact.path);
        let after = find(theirs, unit, &fact.path).filter(|after| !after.is_offered);
        before
            .zip(after)
            .is_some_and(|(before, after)| before.text != after.text)
    })
}

fn has_unit(changes: &[RadioChange], unit: &Unit) -> bool {
    changes.iter().any(|change| change.unit == *unit)
}

/// The setting that [`Kind::stored`] may change together with this one.
fn changed_with(key: &str) -> Option<&'static str> {
    match key {
        "timezone" => Some("timezoneMinutes"),
        "varioPitch" => Some("varioRange"),
        "blOffBright" => Some("backlightBright"),
        _ => None,
    }
}

/// What is different in `new`. Leaves out what only one of them can have, and
/// what only means something else because of another setting.
fn differences(old: &[Facts], new: &[Facts]) -> Vec<RadioChange> {
    let find = |all: &'_ [Facts], unit: &Unit| all.iter().position(|facts| facts.unit == *unit);
    let removed = old.iter().filter(|facts| find(new, &facts.unit).is_none());
    let mut changes = Vec::new();
    for facts in new.iter().chain(removed) {
        let before = find(old, &facts.unit).map(|index| &old[index]);
        let after = find(new, &facts.unit).map(|index| &new[index]);
        let is_function = facts.unit[0] == GLOBAL_FUNCTIONS;
        let is_written_alike = before.zip(after).is_some_and(|(before, after)| {
            let written = |facts: &Facts| -> HashMap<_, _> {
                let settings = facts.settings.iter();
                settings
                    .map(|fact| (fact.path.clone(), fact.written.clone()))
                    .collect()
            };
            written(before) == written(after)
        });
        if is_written_alike {
            continue;
        }
        let mut differences = Vec::new();
        for fact in &facts.settings {
            fn same<'a>(facts: Option<&'a Facts>, path: &[String]) -> Option<&'a Fact> {
                facts?.settings.iter().find(|other| other.path == path)
            }
            let text = |fact: &Fact| fact.text.clone();
            let (before, after) = match (same(before, &fact.path), same(after, &fact.path)) {
                (Some(before), Some(after)) => {
                    // What the port does with the other settings of the new copy.
                    let is_left = |port: &Port| port.is_left_to_radio;
                    let is_left = before.port.as_ref().is_some_and(is_left);
                    let (old, meaning) = match &after.port {
                        Some(port) if is_left => (&port.text, &port.meaning),
                        _ => (&before.text, &before.meaning),
                    };
                    let is_same = match before.is_offered {
                        true => *meaning == after.meaning,
                        false => *old == after.text,
                    };
                    if is_same || !after.is_offered {
                        continue;
                    }
                    (old.clone(), text(after))
                }
                (Some(before), None) if is_function => (text(before), String::new()),
                (None, Some(after)) if is_function => (String::new(), text(after)),
                _ => continue,
            };
            differences.push(RadioDifference {
                label: fact.label.clone(),
                before,
                after,
                is_private: is_private(&fact.path),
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
            for (key, _, kind) in settings_of(list.key) {
                let nested = list.nested.iter().flat_map(|(_, values)| values.iter());
                let mut values = list.values.iter().chain(nested);
                let is_colour = matches!(kind, Kind::Colour);
                assert!(
                    is_colour || values.any(|value| *value == key),
                    "{} {key}",
                    list.key
                );
                assert!(!matches!(kind, Kind::Shown(_)));
            }
        }
    }
}
