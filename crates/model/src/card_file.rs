// SPDX-License-Identifier: GPL-3.0-or-later

//! The files on a card that a setting can name.

use std::fs;
use std::path::{Path, PathBuf};

use crate::card::Card;
use crate::error::Error;
use crate::radio::RadioSettings;
use crate::radios::RadioType;
use crate::special_function::MAX_FILE_NAME_BYTES;
use crate::telemetry_screen::MAX_TELEMETRY_SCRIPT_BYTES;

/// The kinds of files that a setting names without saying where they are. Mixer
/// scripts have their own list in [`Hardware`](crate::Hardware), as more has to be
/// known about them, and a widget says itself where its files are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// What [`Action::PlayTrack`](crate::Action::PlayTrack) and
    /// [`Action::PlayMusic`](crate::Action::PlayMusic) play.
    Track,
    /// For [`Action::RunScript`](crate::Action::RunScript).
    FunctionScript,
    /// For [`Action::RunLights`](crate::Action::RunLights).
    LightScript,
    /// For [`TelemetryScreen::Script`](crate::TelemetryScreen::Script).
    TelemetryScript,
    /// For [`ModelSetup::picture`](crate::ModelSetup::picture).
    Picture,
}

/// The files of one kind on a card, for choosing one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileList {
    /// Where they are on the card, such as `SOUNDS/en`.
    pub folder: String,
    /// What the setting can be, in the radio's own order.
    pub names: Vec<String>,
    /// Files that a person could miss in the list. Their names are too long for
    /// the radio, or have something else than unaccented letters, digits and
    /// symbols, or a comma that would end the name.
    pub left_out: Vec<String>,
}

impl FileList {
    /// The name in the list that means the same file. Cards don't tell small
    /// letters from capitals.
    pub fn find(&self, name: &str) -> Option<&str> {
        let mut names = self.names.iter();
        let found = names.find(|other| other.eq_ignore_ascii_case(name));
        found.map(String::as_str)
    }
}

const SCRIPTS: &[&str] = &["lua", "luac"];
const PICTURES: &[&str] = &["png", "bmp", "jpg", "jpeg"];

impl FileKind {
    /// Where the files are on the card of a radio with these settings.
    fn folder(self, settings: &RadioSettings) -> [&str; 2] {
        match self {
            FileKind::Track => ["SOUNDS", settings.voice_folder()],
            FileKind::FunctionScript => ["SCRIPTS", "FUNCTIONS"],
            FileKind::LightScript => ["SCRIPTS", "RGBLED"],
            FileKind::TelemetryScript => ["SCRIPTS", "TELEMETRY"],
            FileKind::Picture => ["IMAGES", ""],
        }
    }

    /// How the names of the files end. The radio doesn't mind capitals.
    fn extensions(self, radio: &RadioType) -> &'static [&'static str] {
        match self {
            FileKind::Track => &["wav"],
            FileKind::FunctionScript | FileKind::LightScript | FileKind::TelemetryScript => SCRIPTS,
            FileKind::Picture if radio.has_colour_screen => PICTURES,
            FileKind::Picture if radio.has_model_pictures() => &["bmp"],
            FileKind::Picture => &[],
        }
    }

    /// What the setting is for a file. `None` if the file isn't of this kind.
    fn name<'a>(self, file: &'a str, radio: &RadioType) -> Option<&'a str> {
        // macOS adds files that start with a dot to SD cards.
        let (name, extension) = file.rsplit_once('.').filter(|_| !file.starts_with('.'))?;
        let is_good = is_one_of(extension, self.extensions(radio));
        let keeps_extension = self == FileKind::Picture && radio.has_colour_screen;
        is_good.then_some(if keeps_extension { file } else { name })
    }

    /// Whether a person can give the setting this name.
    pub(crate) fn allows(self, name: &str, radio: &RadioType) -> bool {
        let longest = match self {
            FileKind::TelemetryScript => MAX_TELEMETRY_SCRIPT_BYTES,
            FileKind::Picture => radio.picture_name_bytes(),
            _ => MAX_FILE_NAME_BYTES,
        };
        (1..=longest).contains(&name.len())
            && name.bytes().all(|b| matches!(b, b' '..=b'~'))
            && match self {
                FileKind::TelemetryScript => true,
                // Some radios want the extension, and the others would look for a
                // file with two of them.
                FileKind::Picture => {
                    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
                    let has_one = extension.is_some_and(|own| is_one_of(own, PICTURES));
                    has_one == radio.has_colour_screen
                }
                // A function's values have commas between them.
                _ => !name.contains(','),
            }
    }
}

impl Card {
    /// The files that the radio with these settings can use for a setting. The
    /// list is empty if the card doesn't have the folder, and an error if it
    /// can't be read.
    pub fn file_list(&self, kind: FileKind, settings: &RadioSettings) -> Result<FileList, Error> {
        let radio = settings.hardware().radio;
        let (mut names, mut left_out) = (Vec::new(), Vec::new());
        for file in self.files(kind, settings)? {
            let Some(name) = kind.name(&file, radio) else {
                continue;
            };
            match kind.allows(name, radio) {
                true => names.push(name.to_owned()),
                false => left_out.push(file),
            }
        }
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        // The radio keeps the form of a script that it runs next to the script.
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let folder = kind.folder(settings).join("/");
        Ok(FileList {
            folder: folder.trim_end_matches('/').to_owned(),
            names,
            left_out,
        })
    }

    /// The file that a setting names. `None` if the card doesn't have it.
    pub fn find_file(
        &self,
        kind: FileKind,
        name: &str,
        settings: &RadioSettings,
    ) -> Option<PathBuf> {
        let radio = settings.hardware().radio;
        let mut files = self.files(kind, settings).ok()?.into_iter();
        let file = files.find(|file| {
            let own = kind.name(file, radio);
            own.is_some_and(|own| own.eq_ignore_ascii_case(name))
        })?;
        Some(self.folder_of(kind, settings).join(file))
    }

    fn folder_of(&self, kind: FileKind, settings: &RadioSettings) -> PathBuf {
        let parts = kind.folder(settings).into_iter();
        let parts = parts.filter(|part| !part.is_empty());
        self.folder().join(parts.collect::<PathBuf>())
    }

    /// The names of all files in the folder of a kind, sorted.
    fn files(&self, kind: FileKind, settings: &RadioSettings) -> Result<Vec<String>, Error> {
        let folder = self.folder_of(kind, settings);
        let entries = match fs::read_dir(&folder) {
            // Without the card, this isn't an empty folder.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && self.folder().is_dir() => {
                return Ok(Vec::new());
            }
            entries => entries.map_err(|e| Error::io(&folder, e))?,
        };
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| Error::io(&folder, e))?;
            if is_file(&entry.path(), entry.file_type()) {
                files.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        files.sort_by_cached_key(|name| name.to_ascii_lowercase());
        Ok(files)
    }
}

fn is_one_of(extension: &str, extensions: &[&str]) -> bool {
    let mut extensions = extensions.iter();
    extensions.any(|other| other.eq_ignore_ascii_case(extension))
}

/// Only looks at the file itself if the folder doesn't tell, as that takes long
/// for hundreds of files on a card.
fn is_file(path: &Path, kind: std::io::Result<fs::FileType>) -> bool {
    match kind {
        Ok(kind) if !kind.is_symlink() => kind.is_file(),
        _ => path.is_file(),
    }
}
