// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::{Path, PathBuf};

use crate::colour::ThemeColours;
use crate::error::Error;
use crate::labels::LabelLanguage;
use crate::model::Model;
use crate::model_list::Index;
use crate::radio::{self, RadioSettings};
use crate::radio_file::RadioFile;
use crate::radios::RadioType;
use crate::script_file::ScriptFile;
use crate::storage::read_settled;
use crate::telemetry_screen::MAX_TELEMETRY_SCRIPT_BYTES;
use crate::widget::WidgetTypes;

/// The radio's own index of models. It isn't a model.
pub(crate) const INDEX: &str = "labels.yml";

/// A model on the card, for choosing one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelEntry {
    /// The file's name, such as `model1.yml`.
    pub file: String,
    /// The model's own name. Empty if it has none or can't be read.
    pub name: String,
    /// The labels that the radio's list of models has it under.
    pub labels: Vec<String>,
    /// When someone last selected it on the radio, in seconds by the radio's
    /// clock. `None` if nobody did, or if the radio doesn't keep this.
    pub selected_at: Option<i64>,
}

impl ModelEntry {
    pub(crate) fn read_all(
        folder: &Path,
        files: Vec<String>,
        language: LabelLanguage,
    ) -> Vec<ModelEntry> {
        let index = Index::open(folder).unwrap_or_default();
        let read = |file: String| {
            let path = folder.join(&file);
            let model = Model::from_bytes(&path, fs::read(&path).unwrap_or_default());
            let mut labels = model.labels();
            labels.retain(|label| label != language.unlabeled);
            ModelEntry {
                name: model.name(),
                labels,
                selected_at: index.selected_at(&file),
                file,
            }
        };
        files.into_iter().map(read).collect()
    }
}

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
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                match fs::metadata(&card.folder) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        Err(Error::NoSuchFolder(card.folder))
                    }
                    _ => Err(Error::NotACard(card.folder)),
                }
            }
            Err(e) => Err(Error::io(&settings, e)),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Reads the radio's settings, waiting for the file to stop changing. They
    /// come with the mixer scripts on the card.
    pub fn radio_settings(&self) -> Result<RadioSettings, Error> {
        let mut settings = RadioSettings::from_bytes(&read_settled(&self.settings_path())?);
        settings.set_script_files(ScriptFile::read_all(&self.folder));
        Ok(settings)
    }

    /// Reads the radio's settings for changing them, waiting for the file to stop
    /// changing.
    pub fn radio_file(&self) -> Result<RadioFile, Error> {
        let mut file = RadioFile::open(self.settings_path())?;
        file.script_files = ScriptFile::read_all(&self.folder);
        Ok(file)
    }

    /// Gives a simulated radio these settings, saved or not. The model that this
    /// card has selected stays so. Returns the copy that the radio starts with,
    /// for [`RadioFile::changes_in_simulator`]. Never do this on a real card.
    pub fn use_settings_for_simulator(&self, file: &RadioFile) -> Result<RadioFile, Error> {
        file.write_for_simulator(self.settings_path())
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
            Ok(self.models_folder().join(file_name))
        } else {
            Err(Error::BadModelName(file_name.to_owned()))
        }
    }

    /// The names of the files in `MODELS` that can be models, sorted by
    /// number. The numbers can have gaps.
    pub fn model_files(&self) -> Result<Vec<String>, Error> {
        yml_files(&self.models_folder())
    }

    /// The card's models with their names, in the order of
    /// [`model_files`](Self::model_files). Doesn't wait for the files to settle.
    pub fn models(&self) -> Result<Vec<ModelEntry>, Error> {
        Ok(ModelEntry::read_all(
            &self.models_folder(),
            self.model_files()?,
            self.label_language(),
        ))
    }

    /// English if the settings can't be read. Doesn't wait for the file to
    /// settle.
    pub(crate) fn label_language(&self) -> LabelLanguage {
        let settings = fs::read(self.settings_path()).unwrap_or_default();
        RadioSettings::from_bytes(&settings).label_match().language
    }

    /// Makes `file` the selected model, for a simulated radio to run. Never do
    /// this on a real card: it writes over the radio's settings without keeping a
    /// copy, and doesn't wait for the radio to finish with the file.
    pub fn select_for_simulator(&self, file: &str) -> Result<(), Error> {
        let path = self.settings_path();
        let bytes = fs::read(&path).map_err(|e| Error::io(&path, e))?;
        if RadioSettings::from_bytes(&bytes).selected_model() == Some(file) {
            return Ok(());
        }
        let changed = radio::with_selected_model(&bytes, file)
            .ok_or_else(|| Error::BadModelName(file.to_owned()))?;
        fs::write(&path, changed).map_err(|e| Error::io(&path, e))
    }

    /// The widgets of a radio with this card: its own, and those of the scripts
    /// in `WIDGETS`. This reads the scripts, but doesn't run them.
    pub fn widget_types(&self, radio: &'static RadioType) -> WidgetTypes {
        let mut types = WidgetTypes::built_in(radio);
        types.add_scripts(&self.folder);
        types
    }

    /// The colours of the theme that the radio's settings name. They are those
    /// of the radio's own theme if the card doesn't have that one.
    pub fn theme_colours(&self, settings: &RadioSettings) -> ThemeColours {
        let folders = fs::read_dir(self.folder.join("THEMES"))
            .into_iter()
            .flatten()
            .flatten();
        let mut themes = folders
            .filter(|folder| !folder.file_name().to_string_lossy().starts_with('.'))
            .filter_map(|folder| fs::read(folder.path().join("theme.yml")).ok())
            .map(|bytes| ThemeColours::read(&bytes));
        let mut settings = settings.groups().iter().flat_map(|group| &group.settings);
        let name = settings.find(|setting| setting.key == "selectedTheme");
        let own = name.and_then(|name| themes.find(|(own, _)| *own == name.value));
        own.map_or_else(ThemeColours::default, |(_, colours)| colours)
    }

    /// The names of the scripts that a telemetry screen can have, without their
    /// extension.
    pub fn telemetry_scripts(&self) -> Vec<String> {
        let folder = self.folder.join("SCRIPTS").join("TELEMETRY");
        let files = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<_> = files
            .filter(|file| file.path().is_file())
            .filter_map(|file| {
                let name = file.file_name().into_string().ok()?;
                let (name, extension) = name.rsplit_once('.')?;
                let is_script =
                    extension.eq_ignore_ascii_case("lua") || extension.eq_ignore_ascii_case("luac");
                // macOS adds files that start with a dot to SD cards.
                let is_good = is_script
                    && !name.starts_with('.')
                    && (1..=MAX_TELEMETRY_SCRIPT_BYTES).contains(&name.len());
                is_good.then(|| name.to_owned())
            })
            .collect();
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        // The radio keeps the form that it runs next to the script itself.
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    }

    pub(crate) fn models_folder(&self) -> PathBuf {
        self.folder.join("MODELS")
    }

    pub(crate) fn settings_path(&self) -> PathBuf {
        self.folder.join("RADIO").join("radio.yml")
    }
}

/// The names of the files in a folder that can be models, sorted by number.
pub(crate) fn yml_files(folder: &Path) -> Result<Vec<String>, Error> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder).map_err(|e| Error::io(folder, e))? {
        let entry = entry.map_err(|e| Error::io(folder, e))?;
        // macOS adds files that start with a dot to SD cards.
        if let Ok(name) = entry.file_name().into_string()
            && !name.starts_with('.')
            && name.to_ascii_lowercase().ends_with(".yml")
            && !name.eq_ignore_ascii_case(INDEX)
        {
            names.push(name);
        }
    }
    names.sort_by_cached_key(|name| by_number(name));
    Ok(names)
}

/// Puts `model2.yml` before `model10.yml`.
fn by_number(name: &str) -> (String, u64, String) {
    let digits = name
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(name.len());
    let (letters, rest) = name.split_at(digits);
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let number = rest[..end].parse().unwrap_or(0);
    (letters.to_ascii_lowercase(), number, name.to_owned())
}
