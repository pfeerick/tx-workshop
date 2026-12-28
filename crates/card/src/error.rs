// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

/// Anything that can go wrong while changing a card.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cancelled")]
    Cancelled,
    /// The list of what is to happen isn't what it should be.
    #[error("{0} can't be read: {1}")]
    BadList(String, String),
    #[error("the card needs {needed} bytes of free space, but has {free}")]
    NoSpace { needed: u64, free: u64 },
    /// A file where a folder should be, the other way round, or a link.
    #[error("{0} on the card is in the way")]
    InTheWay(String),
    /// The card isn't as it was when the list was made. Nothing was changed.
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
