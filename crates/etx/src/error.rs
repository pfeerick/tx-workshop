// SPDX-License-Identifier: GPL-3.0-or-later

use std::io;
use std::path::PathBuf;

/// Why a file couldn't be opened, made, saved or put on a card. Nothing was changed
/// then, except after an interrupted [`Change`](Error::Change) to a card.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("{} isn't a file", .0.display())]
    NotAFile(PathBuf),
    /// Far larger than any file of its kind.
    #[error("{} is too large", .0.display())]
    TooLarge(PathBuf),
    /// It is damaged, or isn't what it should be. The text says why.
    #[error("{} isn't a usable .etx file: {problem}", .path.display())]
    Unusable { path: PathBuf, problem: String },
    #[error("{} has no settings of a radio, so it isn't an .etx file", .0.display())]
    NoSettings(PathBuf),
    /// From before version 2.8, which had files of another kind inside.
    #[error("{} is from a version before 2.8, and can't be opened", .0.display())]
    TooOld(PathBuf),
    /// A model in the working folder has nothing in it any more, which would lose it
    /// in the file as well.
    #[error("{0} is empty. Restore or delete this model first")]
    EmptyModel(String),
    /// It was never saved, so it needs [`save_as`](crate::EtxFile::save_as).
    #[error("this file has no name yet")]
    NoName,
    /// Another program changed the file since it was opened or saved.
    /// [`save_as`](crate::EtxFile::save_as) with the same path replaces it.
    #[error("{} was changed by another program", .0.display())]
    ChangedOnDisk(PathBuf),
    /// Reading the new file back gave something else.
    #[error("{} couldn't be written correctly", .0.display())]
    NotAsWritten(PathBuf),
    #[error("{}: {source}", .path.display())]
    Io { path: PathBuf, source: io::Error },
    /// A choice for a card that isn't possible.
    #[error("{0}")]
    BadChoice(&'static str),
    #[error(transparent)]
    Card(#[from] tx_workshop_model::Error),
    /// Writing to a card.
    #[error(transparent)]
    Change(#[from] tx_workshop_card::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) trait AtPath<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> AtPath<T> for io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|source| Error::Io {
            path: path.into(),
            source,
        })
    }
}
