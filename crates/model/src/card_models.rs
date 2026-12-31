// SPDX-License-Identifier: GPL-3.0-or-later

//! Creating, copying, deleting and restoring the models on a card.
//!
//! The radio finds out about them when it starts, so do this while it is off or
//! connected as a USB drive. While it runs, it keeps its own list.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::amount::Amount;
use crate::card::{Card, ModelEntry, yml_files};
use crate::curve::Curve;
use crate::error::Error;
use crate::input::InputEdit;
use crate::item::check_name;
use crate::model::{Model, Overwrite};
use crate::module_setup::{ModuleEdit, ModuleSetup, REGISTRATION_ID};
use crate::names::{Position, SourceKind, Stick};
use crate::preflight::{CheckEdit, CheckedSwitch};
use crate::radio::{
    NUMBERED_MODELS, RadioSettings, numbered_model, order_of_channels, top_setting, with_lines,
};
use crate::radio_backup::RadioBackups;
use crate::radio_file::RadioSaveOutcome;
use crate::radio_trial::RadioTrial;
use crate::radios::{Hardware, RadioType};
use crate::setup::SetupEdit;
use crate::special_function::Module;
use crate::storage::{Replacement, is_blank, read_all_settled, read_settled, replace};
use crate::text::encode;

/// Where the radio itself puts the models that it deletes.
const DELETED: &str = "DELETED";

/// A file in `MODELS` that says that checklists are named after files.
const BY_FILE: &str = ".checklists-by-file";

/// What a new model starts with, besides its inputs, mixes and checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewModel {
    pub name: String,
    /// Whether the model uses the radio's internal transmitter module, so that
    /// it transmits as soon as someone selects it. Its receiver number is one
    /// that no other model uses. See [`Hardware::internal_module`].
    pub has_internal_module: bool,
}

/// What to change in a copy of a model. Everything else stays the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelCopy {
    pub name: String,
    /// Whether each transmitter module gets a receiver number that no other
    /// model uses. With the same number, a receiver obeys both models.
    pub has_new_receivers: bool,
    /// Whether the stored values of timers and telemetry sensors start at 0.
    pub resets_values: bool,
}

impl Card {
    /// The name that the radio would give to a new model, such as `MODEL02`.
    pub fn next_model_name(&self) -> Result<String, Error> {
        let settings = self.radio_settings()?;
        let number = self.free_number(&settings)?;
        let first = first_number(&settings);
        Ok(format!("MODEL{:02}", number + 1 - first))
    }

    /// Creates a model as the radio does: with an input for each stick, in the
    /// channel order of the radio's settings, and a mix from each to a channel.
    /// All switches are checked before a flight. Returns the file's name.
    ///
    /// This doesn't select the model.
    pub fn create_model(&self, new: &NewModel) -> Result<String, Error> {
        let settings = self.settings_with_files()?;
        let radio = settings.radio().ok_or(Error::BadValue(
            "this program can't create models for this radio yet",
        ))?;
        let hardware = settings.hardware();
        check_model_name(&new.name, radio)?;
        let version = settings.version().unwrap_or("3.1.0");
        let start = format!("semver: {version}\r\nheader: \r\n   name: \"\"\r\n");
        let (file, path) = self.new_file(&settings)?;
        let mut model = Model::from_bytes(&path, start.into_bytes());
        model.edit_setup(SetupEdit::Name(new.name.clone()), radio)?;
        let sticks = radio.sticks_on_channels(settings.channel_order().unwrap_or(0));
        for (number, stick) in (0_u8..).zip(sticks) {
            let channel = u32::from(number);
            let source = SourceKind::Stick(stick);
            model.set_input_name(channel, &source.to_string())?;
            let line = model.add_input_line(channel, 0, source.into())?;
            model.edit_input_line(line, InputEdit::Curve(Curve::Expo(Amount::Percent(0))))?;
            model.add_mix(channel, 0, SourceKind::Input(number).into())?;
        }
        for (switch, _) in model.checks(hardware).switches {
            // Of the buttons, a new model has only the first one on.
            let position = match switch {
                CheckedSwitch::Button(1) => Position::Down,
                _ => Position::Up,
            };
            model.edit_check(CheckEdit::Switch(switch, Some(position)), hardware)?;
        }
        if new.has_internal_module {
            let kind = hardware.internal_module(None).ok_or(Error::BadValue(
                "the radio's settings have no internal transmitter",
            ))?;
            let place = Module::Internal;
            model.edit_module(place, ModuleEdit::Type(Some(kind)), hardware)?;
            give_new_receiver(&mut model, place, &self.receivers(None)?, hardware)?;
        }
        replace(&path, &model.to_bytes(), None)?;
        Ok(file)
    }

    /// Copies a model with its checklist, and returns the new file's name.
    pub fn copy_model(&self, file: &str, changes: &ModelCopy) -> Result<String, Error> {
        let settings = self.settings_with_files()?;
        let hardware = settings.hardware();
        check_model_name(&changes.name, hardware.radio)?;
        let source = self.model_path(file)?;
        let bytes = read_settled(&source)?;
        let (new_file, path) = self.new_file(&settings)?;
        let mut model = Model::from_bytes(&path, bytes);
        let old_name = model.name();
        model.edit_setup(SetupEdit::Name(changes.name.clone()), hardware.radio)?;
        if changes.has_new_receivers {
            let mut used = self.receivers(None)?;
            for place in [Module::Internal, Module::External] {
                give_new_receiver(&mut model, place, &used, hardware)?;
                used.push(model.module(place));
            }
        }
        if changes.resets_values {
            model.reset_stored_values()?;
        }
        let shown = find_checklist(&source, &old_name)?;
        let checklist_text = shown.and_then(|path| fs::read(path).ok());
        replace(&path, &model.to_bytes(), None)?;
        if let Some(text) = checklist_text {
            let own = checklist(&path);
            let stem = own.file_stem().unwrap_or_default().to_string_lossy();
            // Another model with the name of this file would show it.
            let is_of_another = |model: &ModelEntry| model.name.eq_ignore_ascii_case(&stem);
            let by_file = self.models_folder().join(BY_FILE).exists();
            let own = match !by_file && self.models()?.iter().any(is_of_another) {
                true => self.model_path(&format!("{}.txt", changes.name)).ok(),
                false => Some(own),
            };
            if let Some(own) = own.filter(|own| !own.exists()) {
                replace(&own, &text, None)?;
            }
        }
        Ok(new_file)
    }

    /// Makes another model the one that the radio starts with, and saves that in
    /// the radio's settings, in the same way as
    /// [`RadioFile::save`](crate::RadioFile::save). Changes there that aren't
    /// saved yet stay out of it, and can still be saved afterwards.
    ///
    /// The setting `Selected model` in the radio's settings does the same.
    pub fn select_model(
        &self,
        file: &str,
        backups: &RadioBackups,
        trial: Option<&RadioTrial>,
    ) -> Result<RadioSaveOutcome, Error> {
        let mut radio = self.radio_file()?;
        radio.select_model(file)?;
        radio.save(Overwrite::Ask, backups, trial)
    }

    /// Whether a model has only the checklist that is named after its file, such as
    /// `model1.txt`. It then keeps it with another name. Only for a folder of this
    /// app, because a radio looks for one with the model's name first.
    pub fn set_checklists_by_file(&self, by_file: bool) -> Result<(), Error> {
        let path = self.models_folder().join(BY_FILE);
        let done = match by_file {
            true => fs::write(&path, ""),
            false if path.exists() => fs::remove_file(&path),
            false => Ok(()),
        };
        done.map_err(|e| Error::io(&path, e))
    }

    /// The file with the checklist that the radio shows for a model, if there is
    /// one with anything in it.
    pub fn checklist(&self, file: &str) -> Result<Option<PathBuf>, Error> {
        let path = self.model_path(file)?;
        let bytes = fs::read(&path).map_err(|e| Error::io(&path, e))?;
        let shown = find_checklist(&path, &Model::from_bytes(&path, bytes).name())?;
        Ok(shown.filter(|path| !fs::read(path).is_ok_and(|text| is_blank(&text))))
    }

    /// Those of [`model_files`](Card::model_files) that the radio takes for
    /// models. It ignores the ones that aren't named `model` and a number.
    pub fn numbered_model_files(&self) -> Result<Vec<String>, Error> {
        let mut files = self.model_files()?;
        files.retain(|file| {
            let stem = file
                .rsplit_once('.')
                .map_or(file.as_str(), |(stem, _)| stem);
            model_number(stem).is_some()
        });
        Ok(files)
    }

    /// Moves a model to `MODELS/DELETED`, with the checklist that is named after
    /// its file, unless another model has it.
    /// [`restore_model`](Card::restore_model) brings it back. Refuses the model
    /// that is selected on the radio.
    ///
    /// Unlike the radio, this never replaces a model that was deleted before.
    pub fn delete_model(&self, file: &str) -> Result<(), Error> {
        let path = self.model_path(file)?;
        let settings = self.settings_with_files()?;
        if (settings.selected_model()).is_some_and(|other| other.eq_ignore_ascii_case(file)) {
            return Err(Error::BadValue(
                "this model is selected on the radio. Select another one first",
            ));
        }
        let folder = self.deleted_folder();
        fs::create_dir_all(&folder).map_err(|e| Error::io(&folder, e))?;
        let used = names_in(&folder)?;
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let others = (2..).map(|n| format!("{stem}-{n}"));
        let is_free = |stem: &String| {
            [".yml", ".txt"].iter().all(|ending| {
                let name = format!("{stem}{ending}");
                !used.contains(&name.to_ascii_lowercase())
            })
        };
        let mut names = [stem.to_owned()].into_iter().chain(others);
        let stem = names.find(is_free).unwrap_or_default();
        // On a radio without colour, a model named MODEL01 has the file
        // model00.yml, and its checklist can be model01.txt.
        let own = checklist(&path);
        let is_of_another = self.model_files()?.iter().any(|other| {
            let shown = self.checklist(other).ok().flatten();
            let is_own = |shown: PathBuf| {
                let names = (shown.file_name(), own.file_name());
                matches!(names, (Some(shown), Some(own)) if shown.eq_ignore_ascii_case(own))
            };
            !other.eq_ignore_ascii_case(file) && shown.is_some_and(is_own)
        });
        move_model(
            &path,
            &folder.join(format!("{stem}.yml")),
            !is_of_another && own.is_file(),
        )
    }

    /// The models in `MODELS/DELETED`, by the number that they had.
    pub fn deleted_models(&self) -> Result<Vec<ModelEntry>, Error> {
        let folder = self.deleted_folder();
        if !folder.exists() {
            return Ok(Vec::new());
        }
        let files = yml_files(&folder)?;
        Ok(ModelEntry::read_all(&folder, files, self.label_language()))
    }

    /// Brings back one of [`deleted_models`](Card::deleted_models). It gets its
    /// old number if that is still free. Returns the file's name.
    pub fn restore_model(&self, deleted: &str) -> Result<String, Error> {
        let settings = self.settings_with_files()?;
        // Checks the name too.
        let name = self.model_path(deleted)?;
        let name = name.file_name().unwrap_or_default();
        let used = self.used_numbers()?;
        let stem = deleted.rsplit_once('.').map_or(deleted, |(stem, _)| stem);
        let stem = stem.split_once('-').map_or(stem, |(stem, _)| stem);
        let old = model_number(stem).filter(|number| !used.contains(number));
        let file = match old.and_then(|number| model_file(number, &settings)) {
            Some(file) => file,
            None => self.new_file(&settings)?.0,
        };
        let from = self.deleted_folder().join(name);
        move_model(&from, &self.model_path(&file)?, checklist(&from).is_file())?;
        Ok(file)
    }

    /// The other models whose receivers could also obey this module, because
    /// they have the same type of module and the same receiver number. `file` is
    /// the model that the module belongs to.
    pub fn models_with_same_receiver(
        &self,
        file: &str,
        setup: &ModuleSetup,
    ) -> Result<Vec<ModelEntry>, Error> {
        let mut models = self.models()?;
        if setup.receivers().is_none() {
            return Ok(Vec::new());
        }
        models.retain(|entry| {
            !entry.file.eq_ignore_ascii_case(file)
                && self.modules_of(&entry.file).iter().any(|other| {
                    other.receiver == setup.receiver && other.shares_receivers_with(setup)
                })
        });
        Ok(models)
    }

    /// The lowest receiver number for a module that no other model uses with the
    /// same type of module. `None` if all are used.
    pub fn free_receiver(&self, file: &str, setup: &ModuleSetup) -> Result<Option<i32>, Error> {
        Ok(free_receiver(setup, &self.receivers(Some(file))?))
    }

    /// What to write into the models that would lose the owner's ID that their
    /// receivers may be registered with, when the radio's settings get another
    /// one. A model has its own copy, but the radio gives it the one in the
    /// settings if it has none yet.
    pub(crate) fn models_to_keep_owner_id(&self, id: &[u8]) -> Result<Vec<Replacement>, Error> {
        let files = match self.model_files() {
            Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => Vec::new(),
            files => files?,
        };
        let paths = files.iter().map(|file| self.model_path(file));
        let mut paths = paths.collect::<Result<Vec<_>, _>>()?;
        paths.retain(|path| path.is_file());
        let models = read_all_settled(&paths)?;
        let models = paths.into_iter().zip(models);
        Ok(models
            .filter_map(|(path, bytes)| {
                Some(Replacement {
                    bytes: with_owner_id(&bytes, id)?,
                    expected: Some(bytes),
                    path,
                })
            })
            .collect())
    }

    /// The modules of all models but one.
    fn receivers(&self, except: Option<&str>) -> Result<Vec<ModuleSetup>, Error> {
        let mut files = self.model_files()?;
        files.retain(|file| !except.is_some_and(|except| except.eq_ignore_ascii_case(file)));
        Ok(files
            .iter()
            .flat_map(|file| self.modules_of(file))
            .collect())
    }

    /// Nothing for a file that can't be read.
    fn modules_of(&self, file: &str) -> Vec<ModuleSetup> {
        let read = || {
            let path = self.model_path(file).ok()?;
            let model = Model::from_bytes(&path, fs::read(&path).ok()?);
            Some([Module::Internal, Module::External].map(|place| model.module(place)))
        };
        read().into_iter().flatten().collect()
    }

    /// The radio's settings, if they say which model is selected.
    fn settings_with_files(&self) -> Result<RadioSettings, Error> {
        let settings = self.radio_settings()?;
        match settings.selected_model() {
            Some(_) => Ok(settings),
            None => Err(Error::NoSelectedModel),
        }
    }

    fn deleted_folder(&self) -> PathBuf {
        self.models_folder().join(DELETED)
    }

    fn new_file(&self, settings: &RadioSettings) -> Result<(String, PathBuf), Error> {
        let number = self.free_number(settings)?;
        let file = model_file(number, settings).ok_or(NO_ROOM)?;
        let path = self.model_path(&file)?;
        Ok((file, path))
    }

    /// The radio takes the lowest one too.
    fn free_number(&self, settings: &RadioSettings) -> Result<u32, Error> {
        let used = self.used_numbers()?;
        let mut numbers = first_number(settings)..;
        let free = numbers.find(|number| !used.contains(number));
        free.filter(|number| model_file(*number, settings).is_some())
            .ok_or(NO_ROOM)
    }

    /// The numbers of the models. One of a checklist without its model counts as
    /// well, or a new model would show it.
    fn used_numbers(&self) -> Result<BTreeSet<u32>, Error> {
        let names = names_in(&self.models_folder())?.into_iter();
        let number = |name: String| {
            let stem = name.strip_suffix(".yml").or(name.strip_suffix(".txt"))?;
            model_number(stem)
        };
        Ok(names.filter_map(number).collect())
    }
}

/// The contents of a model for FrSky's ACCESS with a copy of the owner's ID.
/// `None` if it already has one, or doesn't need it.
pub(crate) fn with_owner_id(model: &[u8], id: &[u8]) -> Option<Vec<u8>> {
    let needs_id = Model::from_bytes("", model.to_vec()).registers_receivers()
        && top_setting(model, REGISTRATION_ID.key).is_empty();
    needs_id.then(|| with_lines(model, &[(REGISTRATION_ID.key, encode(id, true))]))
}

const NO_ROOM: Error = Error::BadValue("the card has no room for another model");

fn first_number(settings: &RadioSettings) -> u32 {
    if settings.numbers_models() { 0 } else { 1 }
}

impl RadioSettings {
    /// The file of the model with this number, such as `model1.yml`. `None` if the
    /// radio can't have it.
    pub fn model_file(&self, number: u32) -> Option<String> {
        let is_there = number >= first_number(self);
        is_there.then(|| model_file(number, self)).flatten()
    }
}

/// The name of the file with this number. `None` if the radio can't have it.
fn model_file(number: u32, settings: &RadioSettings) -> Option<String> {
    if settings.numbers_models() {
        let number = u8::try_from(number).ok()?;
        return (number < NUMBERED_MODELS).then(|| numbered_model(number));
    }
    Some(format!("model{number}.yml"))
}

/// The number in `model7`.
fn model_number(stem: &str) -> Option<u32> {
    let stem = stem.to_ascii_lowercase();
    let digits = stem.strip_prefix("model")?;
    let is_number = digits.bytes().all(|b| b.is_ascii_digit());
    digits.parse().ok().filter(|_| is_number)
}

/// The names of everything in a folder, in small letters, as SD cards don't tell
/// them apart from capitals.
fn names_in(folder: &Path) -> Result<BTreeSet<String>, Error> {
    let entries = fs::read_dir(folder).and_then(Iterator::collect::<io::Result<Vec<_>>>);
    let entries = entries.map_err(|e| Error::io(folder, e))?.into_iter();
    let names = entries.map(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase());
    Ok(names.collect())
}

/// The checklist that belongs to a model's file.
fn checklist(model: &Path) -> PathBuf {
    model.with_extension("txt")
}

/// The names that the checklist of a model can have, for a file such as
/// `model1.yml`. The radio shows the first one that is there, whatever its
/// capitals. Seen in the simulated T15, GX12 and X9E: it looks for one named after
/// the model first, then for the same with `_` for each space, and then for one
/// named after the file.
pub fn checklist_names(file: &str, name: &str) -> Vec<String> {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let own = [name.to_owned(), name.replace(' ', "_")];
    let own = own.into_iter().filter(|name| !name.is_empty());
    (own.chain([stem.to_owned()]))
        .map(|name| name + ".txt")
        .collect()
}

/// The checklist that the radio shows for a model, if there is one.
fn find_checklist(model: &Path, name: &str) -> Result<Option<PathBuf>, Error> {
    let folder = model.parent().unwrap_or(model);
    let file = model.file_name().unwrap_or_default().to_string_lossy();
    let mut names = checklist_names(&file, name);
    if folder.join(BY_FILE).exists() {
        names.drain(..names.len() - 1);
    }
    let entries = fs::read_dir(folder).map_err(|e| Error::io(folder, e))?;
    let mut there: Vec<_> = (entries.flatten())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    there.sort();
    let mut found = names.into_iter().filter_map(|name| {
        // Cards don't tell capitals from small letters, but this folder may have
        // both.
        let is_same = |there: &&String| there.eq_ignore_ascii_case(&name);
        let exact = there.iter().find(|there| **there == name);
        let found = exact.or_else(|| there.iter().find(is_same))?;
        Some(folder.join(found)).filter(|path| path.is_file())
    });
    Ok(found.next())
}

/// Moves a model and the checklist that is named after its file, or neither.
fn move_model(from: &Path, to: &Path, has_checklist: bool) -> Result<(), Error> {
    if !from.is_file() {
        let source = io::Error::new(io::ErrorKind::NotFound, "there is no such model");
        return Err(Error::io(from, source));
    }
    let checklists = (checklist(from), checklist(to));
    if has_checklist {
        fs::rename(&checklists.0, &checklists.1).map_err(|e| Error::io(&checklists.0, e))?;
    }
    fs::rename(from, to).map_err(|e| {
        if has_checklist {
            let _ = fs::rename(&checklists.1, &checklists.0);
        }
        Error::io(from, e)
    })
}

fn check_model_name(name: &str, radio: &RadioType) -> Result<(), Error> {
    if name.is_empty() {
        return Err(Error::BadValue("a model needs a name"));
    }
    check_name(
        name,
        radio.model_name_bytes,
        "a model's name is too long for the radio, or has something else than unaccented letters, \
         digits and symbols",
    )
}

impl RadioType {
    /// The sticks that the first channels of a new model have, for an order of
    /// channels: a place in [`NewCard::channel_orders`](crate::NewCard::channel_orders).
    pub fn sticks_on_channels(&self, order: u8) -> Vec<Stick> {
        let Some(order) = order_of_channels(order, self) else {
            return self.sticks.to_vec();
        };
        if self.is_for_cars() {
            return match order.starts_with("TH") {
                true => vec![Stick::Trigger, Stick::Steering],
                false => vec![Stick::Steering, Stick::Trigger],
            };
        }
        (order.chars())
            .filter_map(|letter| match letter {
                'R' => Some(Stick::Rudder),
                'E' => Some(Stick::Elevator),
                'T' => Some(Stick::Throttle),
                'A' => Some(Stick::Aileron),
                _ => None,
            })
            .collect()
    }
}

fn free_receiver(setup: &ModuleSetup, others: &[ModuleSetup]) -> Option<i32> {
    let mut others = others.to_vec();
    others.retain(|other| other.shares_receivers_with(setup));
    setup
        .receivers()?
        .find(|number| !others.iter().any(|other| other.receiver == *number))
}

/// Gives a module a receiver number that `others` don't use, if it has any.
fn give_new_receiver(
    model: &mut Model,
    place: Module,
    others: &[ModuleSetup],
    hardware: &Hardware,
) -> Result<(), Error> {
    let setup = model.module(place);
    if setup.receivers().is_none() {
        return Ok(());
    }
    let number = free_receiver(&setup, others).ok_or(Error::BadValue(
        "every receiver number is used by another model",
    ))?;
    model.edit_module(place, ModuleEdit::Receiver(number), hardware)
}
