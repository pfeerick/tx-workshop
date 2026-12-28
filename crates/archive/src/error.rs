// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Display;

/// Why a zip can't be used, in words that can follow a colon.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BadArchive(pub String);

pub type Result<T> = std::result::Result<T, BadArchive>;

pub(crate) fn bad(reason: impl Display) -> BadArchive {
    BadArchive(reason.to_string())
}
