// SPDX-License-Identifier: GPL-3.0-or-later

//! What a card has at the places where the files of an `.etx` file go.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;

use tx_workshop_archive::{CardPath, key};
use tx_workshop_card::{Contents, Lookup, Place};
use tx_workshop_model::{
    Card, Model, RadioFile, RadioSettings, RadioType, is_blank, read_all_settled,
};

use crate::contents::picture_files;
use crate::error::{AtPath, Error, Result};
use crate::file::limit;

/// A file that is on a card.
#[derive(Clone, PartialEq, Eq)]
pub struct Item {
    /// In the card's own spelling.
    pub path: CardPath,
    pub bytes: Arc<[u8]>,
}

impl Item {
    pub fn name(&self) -> &str {
        self.path.names().last().unwrap_or_default()
    }

    pub fn contents(&self) -> Contents {
        Contents::of_bytes(&self.bytes)
    }
}

pub struct ModelOnCard {
    pub item: Item,
    pub name: String,
    /// The keys of the names that its picture can have.
    pub pictures: Vec<String>,
}

/// Checklists and other texts in `MODELS`, by the key of their name.
pub type Texts = BTreeMap<String, Item>;

/// The files that a card has when someone decides what goes there.
pub struct CardFiles {
    /// `None` if the card has none, or one with nothing in it.
    pub radio_file: Option<RadioFile>,
    /// The file that `radio_file` is from, or that has nothing in it.
    pub settings: Option<Item>,
    pub labels: Option<Item>,
    /// Those that the radio takes for models, by their number.
    pub models: Vec<ModelOnCard>,
    pub texts: Texts,
}

impl CardFiles {
    /// Reads them once none of them changes any more. The folder can also be a card
    /// that no radio has used yet.
    pub fn read(folder: &Path) -> Result<CardFiles> {
        let mut lookup = Lookup::new(folder);
        let settings = match lookup.find(&path("RADIO/radio.yml"))? {
            Place::File(path) => Some(path),
            Place::Free(_) => None,
        };
        let mut paths: Vec<_> = settings.iter().cloned().collect();
        let found = lookup.find(&path("MODELS/labels.yml"))?;
        let (Place::File(labels) | Place::Free(labels)) = found;
        let models = labels.folder().unwrap_or_default();
        for name in names_in(&folder.join(models))? {
            let is_wanted = is_labels(&name) || model_number(&name).is_some() || is_text(&name);
            // Other systems can have names that a card can't have. A radio never
            // sees those.
            if let Some(path) = CardPath::parse(&format!("{models}/{name}"))
                && is_wanted
                && let Place::File(path) = lookup.find(&path)?
                && !paths.contains(&path)
            {
                paths.push(path);
            }
        }
        let places: Vec<_> = (paths.iter())
            .map(|path| folder.join(path.as_str()))
            .collect();
        for place in &places {
            if fs::metadata(place).at(place)?.len() > limit(place) {
                return Err(Error::TooLarge(place.clone()));
            }
        }
        let contents = read_all_settled(&places)?;
        let items = paths.into_iter().zip(contents).map(|(path, bytes)| Item {
            path,
            bytes: bytes.into(),
        });
        let mut files = CardFiles {
            radio_file: None,
            settings: None,
            labels: None,
            models: Vec::new(),
            texts: Texts::new(),
        };
        for item in items {
            let name = item.name().to_owned();
            if settings.as_ref() == Some(&item.path) {
                files.settings = Some(item);
            } else if is_labels(&name) {
                files.labels = Some(item);
            } else if is_text(&name) {
                files.texts.insert(key(&name), item);
            } else {
                let model = Model::from_bytes(&name, item.bytes.to_vec());
                files.models.push(ModelOnCard {
                    name: model.name(),
                    pictures: Vec::new(),
                    item,
                });
            }
        }
        files
            .models
            .sort_by_key(|model| (model_number(model.item.name()), model.item.path.clone()));
        files.radio_file = files
            .settings
            .as_ref()
            .filter(|item| !is_blank(&item.bytes))
            .map(|item| radio_file(folder, item));
        Ok(files)
    }

    /// Finds the pictures of the models, for this radio.
    pub fn read_pictures(&mut self, settings: &RadioSettings) {
        let radio = settings.radio();
        for model in &mut self.models {
            let bytes = model.item.bytes.to_vec();
            let setup = Model::from_bytes("", bytes).setup(settings.hardware().radio);
            let names = picture_files(setup.picture, radio);
            model.pictures = names.iter().map(|name| key(name)).collect();
        }
    }

    /// A model by the name of its file.
    pub fn model(&self, file: &str) -> Option<&ModelOnCard> {
        let is_same = |model: &&ModelOnCard| key(model.item.name()) == key(file);
        self.models.iter().find(is_same)
    }
}

/// The radio's settings with what the card has for them, such as its scripts.
fn radio_file(folder: &Path, item: &Item) -> RadioFile {
    let file = Card::open(folder).and_then(|card| card.radio_file());
    match file {
        Ok(file) if *file.to_bytes() == *item.bytes => file,
        // It is written with other capitals, or has just changed.
        _ => RadioFile::from_bytes(folder.join(item.path.as_str()), item.bytes.to_vec()),
    }
}

/// The number in `model1.yml`, also with capitals.
pub fn model_number(name: &str) -> Option<u32> {
    let name = name.to_ascii_lowercase();
    let number = name.strip_prefix("model")?.strip_suffix(".yml")?;
    let is_number = number.bytes().all(|byte| byte.is_ascii_digit());
    number.parse().ok().filter(|_| is_number)
}

/// Whether two radios look for a model's picture under the same name.
pub fn show_same_pictures(a: Option<&RadioType>, b: Option<&RadioType>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.has_colour_screen == b.has_colour_screen && b.has_model_pictures(),
        _ => true,
    }
}

fn is_labels(name: &str) -> bool {
    name.eq_ignore_ascii_case("labels.yml")
}

fn is_text(name: &str) -> bool {
    !name.starts_with("._") && name.to_ascii_lowercase().ends_with(".txt")
}

pub fn path(path: &str) -> CardPath {
    CardPath::parse(path).expect("a good path")
}

/// In a fixed order. None if there is no such folder.
fn names_in(folder: &Path) -> Result<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.at(folder)?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.at(folder)?;
        if entry.file_type().at(entry.path())?.is_file() {
            names.extend(entry.file_name().into_string().ok());
        }
    }
    names.sort();
    Ok(names)
}
