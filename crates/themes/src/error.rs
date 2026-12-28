// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

/// Anything that can go wrong while getting themes or putting them on a card.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cancelled")]
    Cancelled,
    #[error("could not download from EdgeTX's page: {0}")]
    Download(#[source] tx_workshop_download::Error),
    /// The collection, or a file in it, isn't what it should be.
    #[error("EdgeTX's collection of themes can't be read: {0}")]
    BadCollection(String),
    /// Ask for the [`gallery`](crate::ThemeStore::gallery) again.
    #[error("EdgeTX has changed its collection of themes meanwhile, so its list is out of date")]
    OutOfDate,
    /// [`download`](crate::ThemeStore::download) the theme first.
    #[error("{0} wasn't downloaded")]
    NotDownloaded(String),
    /// The card couldn't be changed. After
    /// [`Interrupted`](tx_workshop_card::Error::Interrupted), it has to be put
    /// right with [`recover`](crate::recover). After any other error, it is as it
    /// was.
    #[error(transparent)]
    Card(tx_workshop_card::Error),
    /// The card's themes couldn't be read.
    #[error(transparent)]
    Themes(#[from] tx_workshop_model::Error),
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
        match error {
            tx_workshop_card::Error::Cancelled => Error::Cancelled,
            error => Error::Card(error),
        }
    }
}

impl From<tx_workshop_archive::BadArchive> for Error {
    fn from(problem: tx_workshop_archive::BadArchive) -> Error {
        Error::BadCollection(problem.0)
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
