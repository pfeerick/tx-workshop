// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads and writes zips with files for a card. Has no user interface.
//!
//! A zip can come from anyone. [`Archive::read`] refuses one with a name that
//! could lead out of the folder that it is unpacked to, that a card can't store,
//! or that is there twice, and one with more in it than [`Limits`] allow.
//!
//! [`ArchiveList`] reads the list at the end of a zip that is on a server, and
//! then single files, so that nobody has to download all of it.

mod archive;
mod error;
mod parts;
mod path;

pub use archive::{Archive, ArchiveFile, Limits, NewFile};
pub use error::{BadArchive, Result};
pub use parts::{ArchiveList, ListProblem};
pub use path::{CardPath, key};
