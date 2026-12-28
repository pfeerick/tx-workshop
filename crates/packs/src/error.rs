// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

/// Anything that can go wrong while getting packs or putting them on a card.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cancelled")]
    Cancelled,
    #[error("could not download from EdgeTX's page: {0}")]
    Download(#[source] tx_workshop_download::Error),
    #[error("EdgeTX doesn't offer this pack in that release")]
    NotOffered,
    /// A list that names packs isn't what it should be.
    #[error("{0} can't be read: {1}")]
    BadList(String, String),
    /// The file is damaged, or isn't what it should be.
    #[error("this is not a usable pack: {0}")]
    BadPack(String),
    #[error("the card needs {needed} bytes of free space, but has {free}")]
    NoSpace { needed: u64, free: u64 },
    /// A file where a folder should be, the other way round, or a link.
    #[error("{0} on the card is in the way")]
    InTheWay(String),
    /// The card isn't as it was when the plan was made. Nothing was changed.
    #[error("{0} on the card was changed meanwhile")]
    Changed(String),
    /// This change or an earlier one stopped halfway. Call
    /// [`recover`](crate::recover) when the card is there.
    #[error("a change to this card was interrupted, and has to be finished first")]
    Interrupted,
    #[error("this card is being changed by another window")]
    Busy,
    #[error("{path}: {source}")]
    File {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl From<tx_workshop_download::Error> for Error {
    fn from(error: tx_workshop_download::Error) -> Error {
        match error {
            tx_workshop_download::Error::Cancelled => Error::Cancelled,
            error => Error::Download(error),
        }
    }
}

impl From<tx_workshop_card::Error> for Error {
    fn from(error: tx_workshop_card::Error) -> Error {
        use tx_workshop_card::Error as Card;
        match error {
            Card::Cancelled => Error::Cancelled,
            Card::BadList(path, reason) => Error::BadList(path, reason),
            Card::NoSpace { needed, free } => Error::NoSpace { needed, free },
            Card::InTheWay(path) => Error::InTheWay(path),
            Card::Changed(path) => Error::Changed(path),
            Card::Interrupted => Error::Interrupted,
            Card::Busy => Error::Busy,
            Card::File { path, source } => Error::File { path, source },
        }
    }
}

impl From<tx_workshop_archive::BadArchive> for Error {
    fn from(problem: tx_workshop_archive::BadArchive) -> Error {
        Error::BadPack(problem.0)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) trait AtPath<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> AtPath<T> for std::io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|source| Error::File {
            path: path.into(),
            source,
        })
    }
}
