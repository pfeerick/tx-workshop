// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::Error;
use crate::model::Model;
use crate::radio::RadioSettings;
use crate::storage::read_settled;

/// The radio's own index of models. It isn't a model.
const INDEX: &str = "labels.yml";

/// A radio's SD card, or a copy of one in a folder.
#[derive(Clone, Debug)]
pub struct Card {
    folder: PathBuf,
}

impl Card {
    /// Opens a folder that has a `RADIO/radio.yml`.
    pub fn open(folder: impl Into<PathBuf>) -> Result<Card, Error> {
        let card = Card {
            folder: folder.into(),
        };
        let settings = card.settings_path();
        match fs::metadata(&settings) {
            Ok(metadata) if metadata.is_file() => Ok(card),
            Ok(_) => Err(Error::NotACard(card.folder)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::NotACard(card.folder)),
            Err(e) => Err(Error::io(&settings, e)),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Reads the radio's settings, waiting for the file to stop changing.
    pub fn radio_settings(&self) -> Result<RadioSettings, Error> {
        Ok(RadioSettings::from_bytes(&read_settled(
            &self.settings_path(),
        )?))
    }

    /// The path of the model that is selected on the radio.
    pub fn selected_model_path(&self) -> Result<PathBuf, Error> {
        match self.radio_settings()?.selected_model() {
            Some(name) => self.model_path(name),
            None => Err(Error::NoSelectedModel),
        }
    }

    pub fn open_selected_model(&self) -> Result<Model, Error> {
        Model::open(self.selected_model_path()?)
    }

    /// The path of a file in `MODELS`, such as `model1.yml`.
    pub fn model_path(&self, file_name: &str) -> Result<PathBuf, Error> {
        // The name comes from a file, so it must not lead outside the folder.
        let safe = !file_name.is_empty()
            && !file_name.starts_with('.')
            && !file_name.contains(['/', '\\', ':', '\0']);
        if safe {
            Ok(self.folder.join("MODELS").join(file_name))
        } else {
            Err(Error::BadModelName(file_name.to_owned()))
        }
    }

    /// The names of the files in `MODELS` that can be models, sorted.
    pub fn model_files(&self) -> Result<Vec<String>, Error> {
        let folder = self.folder.join("MODELS");
        let mut names = Vec::new();
        for entry in fs::read_dir(&folder).map_err(|e| Error::io(&folder, e))? {
            let entry = entry.map_err(|e| Error::io(&folder, e))?;
            // macOS adds files that start with a dot to SD cards.
            if let Ok(name) = entry.file_name().into_string()
                && !name.starts_with('.')
                && name.to_ascii_lowercase().ends_with(".yml")
                && !name.eq_ignore_ascii_case(INDEX)
            {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    fn settings_path(&self) -> PathBuf {
        self.folder.join("RADIO").join("radio.yml")
    }
}
