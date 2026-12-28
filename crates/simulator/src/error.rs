// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

/// Anything that can go wrong while loading or running a simulator module.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("this is not a simulator module: {0}")]
    NotAModule(String),
    #[error("the simulator module has no function {0}")]
    MissingFunction(String),
    #[error("the simulator module stopped working: {0}")]
    Crashed(String),
    #[error("the simulator did not answer in time while {0}")]
    TimedOut(&'static str),
    #[error("the simulator is not running")]
    NotRunning,
    #[error("cancelled")]
    Cancelled,
    #[error("could not download the simulator module: {0}")]
    Download(String),
    #[error("{0} is already there, and a new card must not replace it")]
    AlreadyThere(PathBuf),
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
