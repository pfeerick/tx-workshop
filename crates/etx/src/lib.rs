// SPDX-License-Identifier: GPL-3.0-or-later

//! Opens, makes and saves `.etx` files. Has no user interface.
//!
//! An `.etx` file is a zip with some of a card's files: the radio's settings,
//! the models, and their labels, checklists and pictures. [`EtxFile`] unpacks it
//! to a working folder, which is a [`Card`](tx_workshop_model::Card) like any
//! other. Everything that changes a card changes that folder, and nothing else
//! until [`EtxFile::save`] writes the whole file.
//!
//! A file can come from anyone. One that could write outside its folder, that is
//! damaged, or that is far larger than a real one is refused as a whole.
//!
//! All of this reads and writes files, so call it away from the user interface
//! thread.

mod checklists;
mod contents;
mod error;
mod file;
mod work_folder;

pub use error::{Error, Result};
pub use file::{DiskState, EXTENSION, EtxFile};
