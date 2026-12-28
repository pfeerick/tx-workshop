// SPDX-License-Identifier: GPL-3.0-or-later

//! Puts what is in an `.etx` file on a radio's card, as far as someone wants that.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use tx_workshop_archive::{CardPath, key};
use tx_workshop_card::{Change, Lookup, NewFile, OnStep, Place};
use tx_workshop_model::{
    Hardware, Model, Module, ModuleKind, RadioBackups, RadioChange, RadioContents, RadioFile,
    RadioSettings, RadioTrial, have_same_labels, is_blank,
};

use crate::card_checklists::{self, FinalModel, Origin};
use crate::card_files::{CardFiles, Item, model_number, path, show_same_pictures};
use crate::contents::Contents;
use crate::error::{Error, Result};
use crate::file::EtxFile;

/// How the radio that a file is from goes with that of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioMatch {
    /// They seem to be one and the same radio.
    SameRadio,
    /// Two radios of the same type.
    SameType,
    /// Radios of different types. The settings of one are no use to the other, and
    /// its models may need changes before they work.
    OtherType,
    /// The card doesn't say which radio it is for, because it is new, or because
    /// its settings are damaged. The folder may also not be a card at all.
    Unknown,
}

/// Where a model of the file goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// It doesn't go to the card.
    LeaveOut,
    /// It gets a file of its own, with the same number as in the `.etx` file if
    /// that is free.
    New,
    /// It takes the place of this model on the card, such as `model1.yml`.
    Replace(String),
}

/// A model of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileModel {
    /// Its name in the `.etx` file, such as `model1.yml`.
    pub file: String,
    pub name: String,
    /// What it uses in its inputs, mixes and outputs that the card's radio doesn't
    /// have, such as `SL1`. Always empty if both radios are of the same type.
    pub missing: Vec<String>,
    pub destination: Destination,
}

/// A model that is on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardModel {
    pub file: String,
    pub name: String,
}

/// What can be done with the radio's settings of the file.
#[derive(Clone, Debug)]
pub enum SettingsChoice {
    /// The card already has the same ones.
    Same,
    /// The card gets those of these changes that have a tick. `before` is what the
    /// card has, and `after` what the file has. Everything else stays: also the
    /// stick and battery calibration, the owner's ID and the Bluetooth name, which
    /// belong to one radio.
    Changes(Vec<SettingChoice>),
    /// The card has no settings, or damaged ones, so it can only get all of them.
    Whole {
        /// Whether it does.
        take: bool,
        /// Whether the card is for the very radio that the file is from. If not, it
        /// gets the settings without those that belong to one radio, as in
        /// [`RadioFile::without_own_parts`].
        is_same_radio: bool,
    },
    /// They are of a radio of another type, so they stay in the file.
    OtherType,
    /// Those in the file are damaged.
    Damaged,
}

#[derive(Clone, Debug)]
pub struct SettingChoice {
    pub change: RadioChange,
    pub take: bool,
}

/// A picture that the card has too, but another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureChoice {
    pub name: String,
    /// The names of the models that stay on the card and show it.
    pub shown_by: Vec<String>,
    /// Whether the one in the file takes its place. This is `false` at first if
    /// another model shows it.
    pub replace: bool,
}

/// What would happen to a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// Every file that changes. All others stay exactly as they are.
    pub changes: Vec<FileChange>,
    /// The models that are on the card and don't change.
    pub unchanged: Vec<CardModel>,
    /// The pictures of the new models for which the card has another one with the
    /// same name.
    pub pictures: Vec<PictureChoice>,
    /// The model that the radio starts with. `None` if it has none, or if nothing
    /// says so.
    pub starts_with: Option<CardModel>,
    /// The new models that can't show their checklist, because another model with
    /// the same name shows another one.
    pub lost_checklists: Vec<CardModel>,
    /// The new models that have no checklist in the file, and so show the one that
    /// the card has for a model with this name.
    pub kept_checklists: Vec<CardModel>,
    /// The new models that use a built-in transmitter of another kind than the
    /// radio has. It stays off until someone chooses it again in the model.
    pub other_transmitter: Vec<CardModel>,
    /// Whether the card's settings will have no calibration. The radio doesn't ask
    /// for one then, so tell the person to calibrate it before flying.
    pub needs_calibration: bool,
    /// How much free space the card needs, in bytes.
    pub space_needed: u64,
    pub space_free: u64,
}

impl Preview {
    /// Whether [`CardPlan::write`] should try the radio's settings.
    pub fn changes_settings(&self) -> bool {
        let mut changes = self.changes.iter();
        changes.any(|change| change.kind == FileKind::Settings)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    /// Such as `MODELS/model1.yml`.
    pub path: String,
    pub kind: FileKind,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// `radio.yml`.
    Settings,
    /// With the names of the old and the new one.
    Model {
        old: Option<String>,
        new: Option<String>,
    },
    /// The order of the labels and of the list of models.
    Labels,
    Checklist,
    Picture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Add,
    /// The old file is kept on the computer.
    Replace,
    /// The old file is kept on the computer.
    Remove,
}

/// What [`CardPlan::write`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardOutcome {
    Written {
        /// The folder on the computer with the old files, if there were any.
        backup: Option<PathBuf>,
    },
    /// The simulated radio refused the new settings. The card is as it was.
    SettingsRefused,
    /// The simulated radio didn't keep these settings. The card is as it was.
    SettingsNotKept(Vec<RadioChange>),
}

/// What a card gets from an `.etx` file. Nothing is written before
/// [`write`](CardPlan::write).
///
/// It starts with a careful choice: settings only for the same radio, models only
/// for the same type, and each in the place of the one with the same name if there
/// is one. The other models of the card stay.
///
/// It has the file and the card as they were when it was made. If the card changes
/// after that, `write` fails and leaves it alone. A clone shares what was read, so
/// that one can make a preview while someone changes the other.
#[derive(Clone)]
pub struct CardPlan {
    folder: PathBuf,
    card: Arc<CardFiles>,
    card_models: Vec<CardModel>,
    card_settings: Option<RadioSettings>,
    file: Arc<Contents>,
    file_radio: RadioFile,
    file_settings: RadioSettings,
    radio_match: RadioMatch,
    models: Vec<FileModel>,
    /// The keys of the files of models that go away.
    removed: BTreeSet<String>,
    settings: SettingsChoice,
    starts_with_files_model: bool,
    /// By the key of the name.
    pictures: HashMap<String, bool>,
}

/// Everything that a plan leads to.
struct Outcome {
    changes: Vec<Change<Arc<[u8]>>>,
    /// The same ones, for a person.
    shown: Vec<FileChange>,
    models: Vec<FinalModel>,
    lost_checklists: Vec<usize>,
    kept_checklists: Vec<usize>,
    starts_with: Option<String>,
    pictures: Vec<PictureChoice>,
    settings_after: Option<RadioSettings>,
    needs_calibration: bool,
    /// The new settings, if they change.
    new_settings: Option<RadioFile>,
}

impl CardPlan {
    /// Reads the card in this folder, which can also be a new one without anything
    /// on it. Changes that are made to the file later don't count.
    ///
    /// Fails with [`Interrupted`](tx_workshop_card::Error::Interrupted) if an
    /// earlier change to the card has to be [recovered](tx_workshop_card::recover)
    /// first.
    pub fn new(file: &EtxFile, card: &Path) -> Result<CardPlan> {
        if tx_workshop_card::needs_recovery(card) {
            return Err(tx_workshop_card::Error::Interrupted.into());
        }
        let folder = card.to_owned();
        let mut card = CardFiles::read(card)?;
        let file_radio = file.card().radio_file()?;
        let file = Contents::of_folder(file.card(), &[])?;
        let settings = |file: &RadioFile| RadioSettings::from_bytes(&file.to_bytes());
        let file_settings = settings(&file_radio);
        let card_settings = card.radio_file.as_ref().map(settings);
        let board = card_settings.as_ref().and_then(RadioSettings::board);
        card.read_pictures(match board {
            Some(_) => card_settings.as_ref().unwrap_or(&file_settings),
            None => &file_settings,
        });
        let radio_match = match (&card.radio_file, board) {
            (Some(own), Some(board)) if file_settings.board() == Some(board) => {
                match own.is_of_same_radio(&file_radio) {
                    true => RadioMatch::SameRadio,
                    false => RadioMatch::SameType,
                }
            }
            (Some(_), Some(_)) => RadioMatch::OtherType,
            _ => RadioMatch::Unknown,
        };
        let is_same_radio = radio_match == RadioMatch::SameRadio;
        let settings = match &card.radio_file {
            _ if file_radio.is_damaged() => SettingsChoice::Damaged,
            Some(_) if radio_match == RadioMatch::OtherType => SettingsChoice::OtherType,
            Some(own) if !own.is_damaged() && radio_match != RadioMatch::Unknown => {
                let changes = own.differences_in(&file_radio).into_iter();
                let changes: Vec<_> = changes
                    .map(|change| SettingChoice {
                        change,
                        take: is_same_radio,
                    })
                    .collect();
                match changes.is_empty() {
                    true => SettingsChoice::Same,
                    false => SettingsChoice::Changes(changes),
                }
            }
            own => SettingsChoice::Whole {
                take: own.is_none() || is_same_radio,
                is_same_radio,
            },
        };
        let card_models = card.models.iter().map(|model| CardModel {
            file: model.item.name().to_owned(),
            name: model.name.clone(),
        });
        let mut plan = CardPlan {
            card_models: card_models.collect(),
            folder,
            card: card.into(),
            card_settings,
            file: file.into(),
            file_radio,
            file_settings,
            radio_match,
            models: Vec::new(),
            removed: BTreeSet::new(),
            settings,
            starts_with_files_model: false,
            pictures: HashMap::new(),
        };
        plan.models = plan.first_choice();
        Ok(plan)
    }

    fn first_choice(&self) -> Vec<FileModel> {
        let is_other = self.radio_match == RadioMatch::OtherType;
        let there = &self.card_models;
        let mut free: Vec<_> = there.iter().collect();
        let mut take = |test: &dyn Fn(&CardModel) -> bool| {
            let place = free.iter().position(|model| test(model))?;
            Some(Destination::Replace(free.remove(place).file.clone()))
        };
        // First those that didn't move, so that no other one gets their place.
        let mut destinations: Vec<_> = (self.file.models.iter())
            .map(|model| {
                take(&|other| key(&other.file) == key(&model.file) && other.name == model.name)
            })
            .collect();
        for (destination, model) in destinations.iter_mut().zip(&self.file.models) {
            let is_same = |other: &CardModel| other.name == model.name;
            let is_only_one = there.iter().filter(|other| is_same(other)).count() == 1;
            if destination.is_none() && is_only_one && !model.name.is_empty() {
                *destination = take(&is_same);
            }
        }
        let radio = self.card_settings.as_ref().and_then(RadioSettings::radio);
        let models = self.file.models.iter().zip(destinations);
        models
            .map(|(model, destination)| FileModel {
                file: model.file.clone(),
                name: model.name.clone(),
                missing: match radio.filter(|_| is_other) {
                    Some(radio) => {
                        let bytes = self.bytes_in_file(&model.file).to_vec();
                        Model::from_bytes(&model.file, bytes).missing_on(radio)
                    }
                    None => Vec::new(),
                },
                destination: match is_other {
                    true => Destination::LeaveOut,
                    false => destination.unwrap_or(Destination::New),
                },
            })
            .collect()
    }

    fn bytes_in_file(&self, model: &str) -> &[u8] {
        let file = self.file.files.get(&key(&format!("MODELS/{model}")));
        file.map_or(&[], |file| &file.contents)
    }

    pub fn radio_match(&self) -> RadioMatch {
        self.radio_match
    }

    /// The type of the radio that the new settings are for, such as `t15`. That one
    /// has to try them in [`write`](CardPlan::write).
    pub fn board(&self) -> Option<&str> {
        self.settings_of_radio().board()
    }

    /// Those of the card, if they say which radio they are of.
    fn settings_of_radio(&self) -> &RadioSettings {
        let card = self.card_settings.as_ref();
        let card = card.filter(|settings| settings.board().is_some());
        card.unwrap_or(&self.file_settings)
    }

    /// The version of the radio's software that wrote the file, and of the one that
    /// wrote the card's settings.
    pub fn versions(&self) -> (Option<&str>, Option<&str>) {
        let card = self.card_settings.as_ref();
        (
            self.file_settings.version(),
            card.and_then(RadioSettings::version),
        )
    }

    /// Whether the file is from a newer version than the card's radio has, which
    /// may misread it.
    pub fn is_from_newer_version(&self) -> bool {
        let (file, card) = self.versions();
        let numbers = |version: &str| -> Vec<u32> {
            let numbers = version.split(|c: char| !c.is_ascii_digit());
            numbers
                .map_while(|part| part.parse().ok())
                .take(3)
                .collect()
        };
        (file.zip(card)).is_some_and(|(file, card)| numbers(file) > numbers(card))
    }

    /// The models of the file, and where they go.
    pub fn models(&self) -> &[FileModel] {
        &self.models
    }

    /// The models that are on the card now.
    pub fn card_models(&self) -> &[CardModel] {
        &self.card_models
    }

    /// Chooses where a model of the file goes. Two can't take the place of the same
    /// model.
    pub fn set_destination(&mut self, file: &str, destination: Destination) -> Result<()> {
        if let Destination::Replace(target) = &destination {
            if self.card.model(target).is_none() {
                return Err(Error::BadChoice("the card doesn't have this model"));
            }
            let is_same = |other: &FileModel| match &other.destination {
                Destination::Replace(other) => key(other) == key(target),
                _ => false,
            };
            let mut others = self.models.iter().filter(|model| model.file != file);
            if others.any(is_same) {
                return Err(Error::BadChoice(
                    "another model of the file already takes the place of this one",
                ));
            }
        }
        let model = self.models.iter_mut().find(|model| model.file == file);
        let model = model.ok_or(Error::BadChoice("the file doesn't have this model"))?;
        model.destination = destination;
        Ok(())
    }

    /// Whether a model of the card goes away, unless one of the file takes its
    /// place. They all stay at first.
    pub fn is_removed(&self, card_file: &str) -> bool {
        self.removed.contains(&key(card_file))
    }

    pub fn set_removed(&mut self, card_file: &str, is_removed: bool) -> Result<()> {
        if self.card.model(card_file).is_none() {
            return Err(Error::BadChoice("the card doesn't have this model"));
        }
        match is_removed {
            true => self.removed.insert(key(card_file)),
            false => self.removed.remove(&key(card_file)),
        };
        Ok(())
    }

    pub fn settings(&self) -> &SettingsChoice {
        &self.settings
    }

    /// Whether to take one of the changes in [`SettingsChoice::Changes`].
    pub fn take_setting(&mut self, index: usize, take: bool) -> Result<()> {
        let choice = match &mut self.settings {
            SettingsChoice::Changes(changes) => changes.get_mut(index),
            _ => None,
        };
        let choice = choice.ok_or(Error::BadChoice("there is no such setting to take"))?;
        choice.take = take;
        Ok(())
    }

    /// Whether to take the settings in [`SettingsChoice::Whole`].
    pub fn take_whole_settings(&mut self, take: bool, is_same_radio: bool) -> Result<()> {
        if !matches!(self.settings, SettingsChoice::Whole { .. }) {
            return Err(Error::BadChoice("the card has settings of its own"));
        }
        self.settings = SettingsChoice::Whole {
            take,
            is_same_radio,
        };
        Ok(())
    }

    /// Whether the radio starts with the model that is selected in the file.
    /// Otherwise it keeps the one that the card has selected, if that is still
    /// there.
    pub fn starts_with_files_model(&self) -> bool {
        self.starts_with_files_model
    }

    pub fn set_starts_with_files_model(&mut self, is_files: bool) {
        self.starts_with_files_model = is_files;
    }

    /// Chooses for one of [`Preview::pictures`].
    pub fn replace_picture(&mut self, name: &str, replace: bool) {
        self.pictures.insert(key(name), replace);
    }

    /// What [`write`](CardPlan::write) would do now. Looks at the pictures and the
    /// free space of the card.
    pub fn preview(&self) -> Result<Preview> {
        let outcome = self.outcome()?;
        let (space_needed, space_free) = tx_workshop_card::space(&self.folder, &outcome.changes)?;
        let changed: BTreeSet<_> = outcome.changes.iter().map(|it| it.path.key()).collect();
        let is_changed = |model: &CardModel| {
            let model = self.card.model(&model.file);
            model.is_some_and(|model| changed.contains(&model.item.path.key()))
        };
        let of = |model: &FinalModel| CardModel {
            file: model.file.clone(),
            name: model.name.clone(),
        };
        let of_places = |places: &[usize]| {
            let models = places.iter().map(|place| of(&outcome.models[*place]));
            models.collect()
        };
        let starts_with = outcome.starts_with.as_ref().and_then(|file| {
            let mut models = outcome.models.iter();
            models.find(|model| key(&model.file) == key(file)).map(of)
        });
        let hardware = outcome.settings_after.as_ref().map(RadioSettings::hardware);
        let has_other = |model: &&FinalModel| match (&model.origin, hardware) {
            (Origin::File { source, .. }, Some(hardware)) => {
                let bytes = self.bytes_in_file(&self.file.models[*source].file);
                has_other_transmitter(bytes, hardware)
            }
            _ => false,
        };
        Ok(Preview {
            unchanged: (self.card_models.iter())
                .filter(|model| !is_changed(model))
                .cloned()
                .collect(),
            starts_with,
            lost_checklists: of_places(&outcome.lost_checklists),
            kept_checklists: of_places(&outcome.kept_checklists),
            needs_calibration: outcome.needs_calibration,
            other_transmitter: outcome.models.iter().filter(has_other).map(of).collect(),
            changes: outcome.shown,
            pictures: outcome.pictures,
            space_needed,
            space_free,
        })
    }

    /// Writes everything to the card, or nothing. Call it only while the radio is
    /// off or connected as a USB drive, and away from the user interface thread.
    ///
    /// Every file that is replaced or removed is first copied to a new folder in
    /// `backups`, and the radio's settings to `radio_backups` as well. `trial` tries
    /// new settings in a simulated radio of the type [`board`](CardPlan::board),
    /// before anything is written. Leave it out only for a card that no radio gets.
    ///
    /// `progress` can cancel it until all new files are on the card. After
    /// [`Interrupted`](tx_workshop_card::Error::Interrupted), for example because
    /// someone pulled the card out, [`recover`](tx_workshop_card::recover) the card
    /// when it is back.
    pub fn write(
        &self,
        backups: &Path,
        radio_backups: &RadioBackups,
        trial: Option<&RadioTrial>,
        progress: OnStep,
    ) -> Result<CardOutcome> {
        let outcome = self.outcome()?;
        if outcome.changes.is_empty() {
            return Ok(CardOutcome::Written { backup: None });
        }
        if let Some(settings) = &outcome.new_settings {
            let model = outcome.starts_with.as_deref();
            match settings.contents_with(model, trial)? {
                RadioContents::Good(_) => {}
                RadioContents::Refused => return Ok(CardOutcome::SettingsRefused),
                RadioContents::NotKept(changes) => {
                    return Ok(CardOutcome::SettingsNotKept(changes));
                }
            }
        }
        let old = self.card.settings.as_ref();
        let old = old.filter(|old| outcome.new_settings.is_some() && !is_blank(&old.bytes));
        let copy = old.map(|old| radio_backups.keep(&old.bytes, SystemTime::now()));
        let copy = copy.transpose()?;
        let contents = |bytes: &Arc<[u8]>| Ok::<_, tx_workshop_card::Error>(bytes.to_vec());
        let written =
            tx_workshop_card::write(&self.folder, &outcome.changes, contents, backups, progress)?;
        if let Some(copy) = copy {
            radio_backups.remove_old(&copy, SystemTime::now());
        }
        Ok(CardOutcome::Written {
            backup: written.backup,
        })
    }

    fn outcome(&self) -> Result<Outcome> {
        let models = self.final_models()?;
        let starts_with = self.starting_model(&models);
        let base = self.settings_for_card()?;
        let settings = match &base {
            Some(base) => match base.contents_with(starts_with.as_deref(), None)? {
                RadioContents::Good(bytes) => Some(bytes),
                // Only a trial leads to these.
                RadioContents::Refused | RadioContents::NotKept(_) => None,
            },
            None => None,
        };
        let settings_after = match &settings {
            Some(bytes) => Some(RadioSettings::from_bytes(bytes)),
            None => self.card_settings.clone(),
        };

        let mut lookup = Lookup::new(&self.folder);
        let mut list = ChangeList::default();
        let old_settings = self.card.settings.as_ref();
        if let Some(bytes) = &settings {
            let place = match old_settings {
                Some(old) => old.path.clone(),
                None => place_for(&mut lookup, "RADIO/radio.yml")?,
            };
            list.put(place, bytes, old_settings, FileKind::Settings);
        }
        let new_settings = base.filter(|_| !list.changes.is_empty());

        // The radio makes an owner's ID of its own if it has none.
        let none = || RadioFile::from_bytes("", Vec::new());
        let radio = settings.map(|bytes| RadioFile::from_bytes("", bytes));
        let radio = radio.or_else(|| self.card.radio_file.clone());
        let needs_calibration = radio.as_ref().is_some_and(|radio| !radio.has_calibration());
        let radio = radio.unwrap_or_else(none);
        self.add_models(&models, &radio, &mut lookup, &mut list)?;
        let (lost_checklists, kept_checklists) =
            self.add_checklists(&models, &mut lookup, &mut list)?;
        let pictures = self.add_pictures(&models, &mut lookup, &mut list)?;
        self.add_labels(&models, &mut lookup, &mut list)?;
        Ok(Outcome {
            changes: list.changes,
            shown: list.shown,
            models,
            lost_checklists,
            kept_checklists,
            starts_with,
            pictures,
            settings_after,
            needs_calibration,
            new_settings,
        })
    }

    /// The models that the card has in the end, by their number.
    fn final_models(&self) -> Result<Vec<FinalModel>> {
        let settings = self.settings_of_radio();
        let mut models: BTreeMap<String, FinalModel> = BTreeMap::new();
        for model in &self.card_models {
            if !self.is_removed(&model.file) {
                let origin = Origin::Card;
                let (file, name) = (model.file.clone(), model.name.clone());
                models.insert(key(&file), FinalModel { file, name, origin });
            }
        }
        let file_model = |file: String, source: usize| {
            let model = &self.file.models[source];
            let checklist = model.checklist.as_ref();
            let old = self.card.model(&file).map(|old| old.name.clone());
            let origin = Origin::File {
                source,
                checklist: checklist.map(|checklist| checklist.file.contents.as_slice().into()),
                old_name: old,
            };
            let name = model.name.clone();
            (key(&file), FinalModel { file, name, origin })
        };
        let mut new = Vec::new();
        for (source, model) in self.models.iter().enumerate() {
            match &model.destination {
                Destination::LeaveOut => {}
                Destination::New => new.push(source),
                Destination::Replace(target) => {
                    let target = self.card.model(target);
                    let target = target.ok_or(Error::BadChoice("the card has no such model"))?;
                    models.extend([file_model(target.item.name().to_owned(), source)]);
                }
            }
        }
        // A new model would show a checklist that is left over from another one.
        let texts = self.card.texts.keys();
        let texts = texts.filter_map(|name| Some(format!("{}.yml", name.strip_suffix(".txt")?)));
        let texts = texts.filter(|file| !self.is_removed(file));
        let mut used: BTreeSet<_> = (models.keys().cloned().chain(texts))
            .filter_map(|file| model_number(&file))
            .collect();
        let mut places = Vec::new();
        new.retain(|source| {
            let number = model_number(&self.models[*source].file);
            let file = number.filter(|number| !used.contains(number));
            let file = file.and_then(|number| settings.model_file(number));
            if let (Some(file), Some(number)) = (&file, number) {
                used.insert(number);
                places.push((file.clone(), *source));
            }
            file.is_none()
        });
        let first = u32::from(!settings.numbers_models());
        for source in new {
            let number = (first..).find(|number| !used.contains(number));
            let number = number.unwrap_or(u32::MAX);
            let file = settings.model_file(number);
            let no_room = Error::BadChoice("the radio has no room for this many models");
            places.push((file.ok_or(no_room)?, source));
            used.insert(number);
        }
        let places = places.into_iter();
        models.extend(places.map(|(file, source)| file_model(file, source)));
        let mut models: Vec<_> = models.into_values().collect();
        models.sort_by_key(|model| (model_number(&model.file), model.file.clone()));
        Ok(models)
    }

    fn starting_model(&self, models: &[FinalModel]) -> Option<String> {
        // Some radios ignore a file such as `model1.yml`.
        let settings = self.settings_of_radio();
        let is_known = |model: &&FinalModel| {
            let file = model_number(&model.file).and_then(|number| settings.model_file(number));
            !settings.numbers_models() || file.is_some_and(|file| file == key(&model.file))
        };
        let mut known = models.iter().filter(is_known);
        let selected = self.card_settings.as_ref();
        let selected = selected.and_then(|settings| settings.selected_model());
        let of_card = selected.filter(|file| !self.is_removed(file));
        let of_card = of_card.and_then(|file| {
            let mut known = known.clone();
            known.find(|model| key(&model.file) == key(file))
        });
        let of_file = self.file_settings.selected_model().and_then(|file| {
            let mut known = known.clone();
            known.find(|model| match &model.origin {
                Origin::File { source, .. } => key(&self.models[*source].file) == key(file),
                Origin::Card => false,
            })
        });
        let model = match self.starts_with_files_model {
            true => of_file.or(of_card),
            false => of_card.or(of_file),
        };
        // One that was missing before is left to the radio.
        let is_gone = || selected.is_none_or(|file| self.card.model(file).is_some());
        let model = model.or_else(|| known.next().filter(|_| is_gone()));
        Some(model?.file.clone())
    }

    /// The settings that the card gets, but for the selected model. `None` if they
    /// stay as they are, whatever happens.
    fn settings_for_card(&self) -> Result<Option<RadioFile>> {
        let own = self.card.radio_file.as_ref();
        if let SettingsChoice::Whole {
            take: true,
            is_same_radio,
        } = self.settings
        {
            return Ok(Some(match is_same_radio {
                true => self.file_radio.clone(),
                false => self.file_radio.without_own_parts(),
            }));
        }
        let Some(own) = own.filter(|own| !own.is_damaged()) else {
            return Ok(None);
        };
        let mut new = own.clone();
        if let SettingsChoice::Changes(changes) = &self.settings {
            let taken = changes.iter().filter(|choice| choice.take);
            let taken: Vec<_> = taken.map(|choice| choice.change.clone()).collect();
            new.take_over(&taken, &self.file_radio)?;
        }
        Ok(Some(new))
    }

    fn add_models(
        &self,
        models: &[FinalModel],
        radio: &RadioFile,
        lookup: &mut Lookup,
        list: &mut ChangeList,
    ) -> Result<()> {
        for model in models {
            let Origin::File { source, .. } = &model.origin else {
                continue;
            };
            let bytes = self.bytes_in_file(&self.models[*source].file);
            let own = self.file_radio.model_for(radio, bytes);
            let old = self.card.model(&model.file);
            let place = match old {
                Some(old) => old.item.path.clone(),
                None => place_for(lookup, &format!("MODELS/{}", model.file))?,
            };
            let kind = FileKind::Model {
                old: old.map(|old| old.name.clone()),
                new: Some(model.name.clone()),
            };
            let bytes = own.as_deref().unwrap_or(bytes);
            list.put(place, bytes, old.map(|old| &old.item), kind);
        }
        for old in &self.card.models {
            let file = key(old.item.name());
            if !models.iter().any(|model| key(&model.file) == file) {
                let kind = FileKind::Model {
                    old: Some(old.name.clone()),
                    new: None,
                };
                list.remove(&old.item, kind);
            }
        }
        Ok(())
    }

    fn add_checklists(
        &self,
        models: &[FinalModel],
        lookup: &mut Lookup,
        list: &mut ChangeList,
    ) -> Result<(Vec<usize>, Vec<usize>)> {
        let folder = place_for(lookup, "MODELS/labels.yml")?;
        let folder = folder.folder().unwrap_or_default();
        let gone: Vec<_> = self.removed.iter().map(String::as_str).collect();
        let old = &self.card.texts;
        let new = card_checklists::place(old, folder, models, &gone);
        for (name, item) in &new.texts {
            let old = old.get(name);
            list.put(item.path.clone(), &item.bytes, old, FileKind::Checklist);
        }
        for (name, item) in old {
            if !new.texts.contains_key(name) {
                list.remove(item, FileKind::Checklist);
            }
        }
        Ok((new.lost, new.kept))
    }

    fn add_pictures(
        &self,
        models: &[FinalModel],
        lookup: &mut Lookup,
        list: &mut ChangeList,
    ) -> Result<Vec<PictureChoice>> {
        let card_radio = self.card_settings.as_ref().and_then(RadioSettings::radio);
        let mut choices = Vec::new();
        if !show_same_pictures(self.file_settings.radio(), card_radio) {
            return Ok(choices);
        }
        let mut done = BTreeSet::new();
        for model in models {
            let Origin::File { source, .. } = &model.origin else {
                continue;
            };
            for name in &self.file.models[*source].pictures {
                let file = self.file.files.get(&key(&format!("IMAGES/{name}")));
                let Some(file) = file.filter(|file| done.insert(file.path.key())) else {
                    continue;
                };
                let place = match lookup.find(&file.path)? {
                    Place::Free(place) => {
                        list.put(place, &file.contents, None, FileKind::Picture);
                        continue;
                    }
                    Place::File(place) => place,
                };
                let there = self.folder.join(place.as_str());
                let old = tx_workshop_card::Contents::of(&there);
                let old = old.map_err(|source| Error::Io {
                    path: there,
                    source,
                })?;
                if old == tx_workshop_card::Contents::of_bytes(&file.contents) {
                    continue;
                }
                let shown_by: Vec<_> = (models.iter())
                    .filter(|model| matches!(model.origin, Origin::Card))
                    .filter_map(|model| self.card.model(&model.file))
                    .filter(|model| model.pictures.contains(&key(name)))
                    .map(|model| model.name.clone())
                    .collect();
                let replace = self.pictures.get(&key(name)).copied();
                let replace = replace.unwrap_or(shown_by.is_empty());
                if replace {
                    list.replace(place, &file.contents, old, FileKind::Picture);
                }
                choices.push(PictureChoice {
                    name: name.clone(),
                    shown_by,
                    replace,
                });
            }
        }
        Ok(choices)
    }

    /// The radio adds the labels of new models to its own file by itself. Only the
    /// order of the file would be lost, so the card gets that if all its models are
    /// from the file.
    fn add_labels(
        &self,
        models: &[FinalModel],
        lookup: &mut Lookup,
        list: &mut ChangeList,
    ) -> Result<()> {
        let settings = self.settings_of_radio();
        let new = self.file.files.get("models/labels.yml");
        let new = new.filter(|_| settings.radio().is_none_or(|radio| radio.has_labels()));
        let is_from_file = |model: &FinalModel| matches!(model.origin, Origin::File { .. });
        let Some(new) = new.filter(|_| models.iter().any(is_from_file)) else {
            return Ok(());
        };
        let old = self.card.labels.as_ref();
        let is_other = match old.filter(|old| !is_blank(&old.bytes)) {
            Some(old) => {
                let language = settings.label_match().language;
                models.iter().all(is_from_file)
                    && !have_same_labels(&old.bytes, &new.contents, &language)
            }
            None => true,
        };
        if is_other {
            let place = match old {
                Some(old) => old.path.clone(),
                None => place_for(lookup, "MODELS/labels.yml")?,
            };
            list.put(place, &new.contents, old, FileKind::Labels);
        }
        Ok(())
    }
}

/// The place on the card in its own spelling, whether something is there or not.
fn place_for(lookup: &mut Lookup, name: &str) -> Result<CardPath> {
    let (Place::Free(path) | Place::File(path)) = lookup.find(&path(name))?;
    Ok(path)
}

/// Whether a model uses a built-in transmitter that this radio doesn't have.
fn has_other_transmitter(model: &[u8], hardware: &Hardware) -> bool {
    let model = Model::from_bytes("", model.to_vec());
    match model.module(Module::Internal).kind {
        ModuleKind::Known(kind) => hardware.built_in_module != Some(kind),
        ModuleKind::Off | ModuleKind::Unknown(_) => false,
    }
}

#[derive(Default)]
struct ChangeList {
    changes: Vec<Change<Arc<[u8]>>>,
    shown: Vec<FileChange>,
}

impl ChangeList {
    /// Does nothing if the card has this already.
    fn put(&mut self, path: CardPath, bytes: &[u8], old: Option<&Item>, kind: FileKind) {
        if old.is_none_or(|old| *old.bytes != *bytes) {
            self.add(path, Some(bytes), old.map(Item::contents), kind);
        }
    }

    fn replace(
        &mut self,
        path: CardPath,
        bytes: &[u8],
        old: tx_workshop_card::Contents,
        kind: FileKind,
    ) {
        self.add(path, Some(bytes), Some(old), kind);
    }

    fn remove(&mut self, old: &Item, kind: FileKind) {
        self.add(old.path.clone(), None, Some(old.contents()), kind);
    }

    fn add(
        &mut self,
        path: CardPath,
        new: Option<&[u8]>,
        old: Option<tx_workshop_card::Contents>,
        kind: FileKind,
    ) {
        self.shown.push(FileChange {
            path: path.to_string(),
            kind,
            action: match (&new, &old) {
                (None, _) => Action::Remove,
                (Some(_), Some(_)) => Action::Replace,
                (Some(_), None) => Action::Add,
            },
        });
        self.changes.push(Change {
            path,
            new: new.map(|bytes| NewFile {
                contents: tx_workshop_card::Contents::of_bytes(bytes),
                // The radio reads a model again only if its date is another one.
                changed: None,
                source: bytes.into(),
            }),
            keeps_copy: old.is_some(),
            old,
        });
    }
}
