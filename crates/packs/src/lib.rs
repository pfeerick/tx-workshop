// SPDX-License-Identifier: GPL-3.0-or-later

//! Gets EdgeTX's SD card and sound packs, and puts them on a card. Has no user
//! interface.
//!
//! The packs aren't part of TX Workshop, and its licence doesn't cover them. A
//! person downloads them from EdgeTX's own pages, [`Kind::page`]. Never add them,
//! or anything taken from them, to the repository, the builds or the tests.
//!
//! 1. [`PackStore`] keeps what was downloaded. [`PackStore::releases`] asks which
//!    releases there are, and [`Releases::fitting`] recommends one for the
//!    radio's firmware.
//! 2. [`PackStore::card`] and [`PackStore::voices`] say what a release offers,
//!    and [`PackStore::download`] gets it. [`PackStore::stored`] lists what is on
//!    this computer, and [`PackStore::open`] reads it, also without a connection.
//! 3. [`Plan::new`] compares packs with a card, or with an empty folder for a new
//!    one. It says what would change, and which files the person has to decide
//!    about. It can only tell the files of older packs from the person's own if
//!    this computer had those packs. The first time that a card changes, offer to
//!    [`learn`](PackStore::learn) the ones that it has.
//! 4. [`Plan::write`] does it. If the card is pulled out meanwhile,
//!    [`needs_recovery`] and [`recover`] put it right later.
//!
//! For the simulated radio, [`PackStore::lend_voice`] adds a downloaded voice to
//! its copy of a card that has none.

mod card;
mod error;
mod known;
mod pack;
mod plan;
mod releases;
mod store;
#[cfg(test)]
mod test_files;

pub use card::{FolderKind, card_version, folder_kind, has_voice};
pub use error::{Error, Result};
pub use known::Known;
pub use pack::{Pack, PackFile};
pub use plan::{Decision, Leftover, NewFile, Plan};
pub use releases::{Kind, LANGUAGES, Offer, Release, Releases, Voice, voice_folder};
pub use store::{OnProgress, PackStore, StoredPack};
pub use tx_workshop_archive::CardPath;
pub use tx_workshop_card::{OnStep, Recovered, Steps, Written, needs_recovery};
pub use tx_workshop_download::Progress;

/// Finishes a change that was interrupted, or undoes it if that isn't possible.
/// `backups` is the same folder as for [`Plan::write`]. See
/// [`tx_workshop_card::recover`].
pub fn recover(card: &std::path::Path, backups: &std::path::Path) -> Result<Recovered> {
    Ok(tx_workshop_card::recover(card, backups)?)
}
