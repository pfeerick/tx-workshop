// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::part::PartProblem;
use crate::radio_file::ModelsWithoutId;

/// Why something could not be read, edited or saved.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// A file or folder could not be read or written.
    Io { path: PathBuf, source: io::Error },
    /// There is no such folder.
    NoSuchFolder(PathBuf),
    /// The folder has no `RADIO/radio.yml`.
    NotACard(PathBuf),
    /// `radio.yml` doesn't name a selected model.
    NoSelectedModel,
    /// The name isn't that of a file directly inside `MODELS`.
    BadModelName(String),
    /// The file was empty or still being written when the wait ran out.
    StillChanging(PathBuf),
    /// A part of the file is written in a way this library can't edit safely.
    NotEditable(PartProblem),
    /// The model already has as many mixes as the radio allows.
    TooManyMixes,
    /// The model already has as many input lines as the radio allows.
    TooManyInputLines,
    /// The model's curves would have more numbers together than the radio allows.
    TooManyCurvePoints,
    /// The input line is not in this model, for example because it was deleted.
    NoSuchInputLine,
    /// The mix is not in this model, for example because it was deleted.
    NoSuchMix,
    /// The new value is outside what the radio accepts.
    BadValue(&'static str),
    /// This line can't be pasted here, so none was.
    NotPasted { line: String, source: Box<Error> },
    /// Something that is about many models failed for this one, so none was
    /// changed.
    InModel { model: String, source: Box<Error> },
    /// Something that is about many files failed, and these ones that were
    /// already changed couldn't be changed back, for example because the card
    /// was taken out. Doing it again finishes it.
    PartlyChanged {
        changed: Vec<PathBuf>,
        source: Box<Error>,
    },
    /// Reading a file back gave something else than was written to it.
    NotAsWritten(PathBuf),
    /// The folder for backups isn't there, so nothing was changed.
    NoBackupFolder(PathBuf),
    /// The folder for backups is on the card itself, so nothing was changed.
    BackupsOnCard(PathBuf),
    /// Part of the radio's settings is missing, for example because the radio lost
    /// power while it wrote them, or their checksum is wrong. Changing the rest
    /// would make the radio accept it.
    Damaged(PathBuf),
    /// The new settings couldn't be tried in a simulated radio, so nothing was
    /// written.
    NotTried(Box<dyn std::error::Error + Send + Sync>),
    /// Nothing was written, because the radio's settings get another owner's ID, and
    /// a person has to choose the one for these models first, which have none of
    /// their own. See [`RadioFile::set_models_owner_id`](crate::RadioFile::set_models_owner_id).
    AsksAboutModels(ModelsWithoutId),
}

impl Error {
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        Error::Io {
            path: path.to_owned(),
            source,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::NoSuchFolder(path) => write!(
                f,
                "{} isn't there. If it's an SD card, check that it's plugged in",
                path.display()
            ),
            Error::NotACard(path) => {
                write!(
                    f,
                    "{} is not a radio's SD card: it has no RADIO/radio.yml",
                    path.display()
                )
            }
            Error::NoSelectedModel => f.write_str("the radio's settings name no selected model"),
            Error::BadModelName(name) => write!(f, "{name:?} is not a model file name"),
            Error::StillChanging(path) => {
                write!(f, "{} is empty or still being written", path.display())
            }
            Error::NotEditable(problem) => problem.fmt(f),
            Error::TooManyMixes => f.write_str("a model can't have more than 64 mixes"),
            Error::TooManyInputLines => f.write_str("a model can't have more than 64 input lines"),
            Error::TooManyCurvePoints => f.write_str(
                "the radio has no room for more curve points. Use fewer points in another curve, or \
                 space them evenly",
            ),
            Error::NoSuchInputLine => f.write_str("the input line is no longer in the model"),
            Error::NoSuchMix => f.write_str("the mix is no longer in the model"),
            Error::BadValue(what) => f.write_str(what),
            Error::NotPasted { line, source } => write!(f, "{line} can't be pasted here: {source}"),
            Error::InModel { model, source } => {
                write!(f, "nothing was changed, because of {model}: {source}")
            }
            Error::PartlyChanged { changed, source } => {
                let count = changed.len();
                let files = if count == 1 { "file" } else { "files" };
                write!(
                    f,
                    "{source}. {count} {files} had already changed. Do the same again to finish it"
                )
            }
            Error::NotAsWritten(path) => write!(
                f,
                "{} isn't what was written to it. The card may be damaged",
                path.display()
            ),
            Error::NoBackupFolder(path) => write!(
                f,
                "the folder for backups isn't there: {}. Connect its drive, or choose another \
                 folder in the app's settings",
                path.display()
            ),
            Error::BackupsOnCard(path) => write!(
                f,
                "the folder for backups is on the card itself: {}. Choose another folder in the \
                 app's settings",
                path.display()
            ),
            Error::Damaged(path) => write!(
                f,
                "{} is damaged: a part of it is missing, or it was changed without a new checksum. \
                 Restore a backup, or open the card again if the radio has other firmware now",
                path.display()
            ),
            Error::NotTried(source) => write!(
                f,
                "the card wasn't changed, because the new settings couldn't be tried in the \
                 simulator: {source}"
            ),
            Error::AsksAboutModels(question) => {
                let files: Vec<_> = question.models.iter().map(|model| &*model.file).collect();
                write!(
                    f,
                    "choose first whether the old or the new owner's ID is for {}",
                    files.join(", ")
                )
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            Error::NotPasted { source, .. }
            | Error::InModel { source, .. }
            | Error::PartlyChanged { source, .. } => Some(source),
            Error::NotTried(source) => Some(&**source),
            _ => None,
        }
    }
}
