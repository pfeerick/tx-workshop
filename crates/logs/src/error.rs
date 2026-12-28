// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

/// Why a log can't be shown.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("can't read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("the file is larger than {} MB, which is more than this app opens", crate::MAX_LOG_BYTES / 1_000_000)]
    TooLarge,
    #[error("this isn't a radio's log file, because it doesn't start with the headings of one")]
    NotALog,
    #[error("this log has headings but no lines, so there is nothing to show")]
    NoLines,
}

pub type Result<T> = std::result::Result<T, Error>;
