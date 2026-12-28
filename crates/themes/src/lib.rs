// SPDX-License-Identifier: GPL-3.0-or-later

//! Gets themes for radios with colour from EdgeTX's collection, and puts them on
//! a card. Has no user interface.
//!
//! The themes were made by many people, and the collection has no licence for all
//! of them. A person downloads them from EdgeTX's own page, [`PAGE`]. Never add
//! them, or anything taken from them, to the repository, the builds or the tests.
//!
//! 1. [`ThemeStore::gallery`] asks which themes there are. This gets only their
//!    names and colours, about 100 KB, which is enough to draw their
//!    [`MockScreen`](tx_workshop_model::MockScreen)s. [`ThemeStore::kept`] has
//!    the last answer, also without a connection.
//! 2. [`ThemeStore::get`] gets one more file of a theme, such as a screenshot or
//!    the picture behind the main screen.
//! 3. [`Plan::new`] compares a theme with a card and says what would change.
//! 4. [`ThemeStore::download`] gets the rest of the theme, and [`Plan::write`]
//!    puts it on the card. If the card is pulled out meanwhile,
//!    [`needs_recovery`] and [`recover`] put it right later.

mod error;
mod gallery;
mod plan;
mod store;
#[cfg(test)]
mod tests;

pub use error::{Error, Result};
pub use gallery::{Gallery, GalleryTheme, ThemeFile};
pub use plan::Plan;
pub use store::{OnProgress, PAGE, ThemeStore};
pub use tx_workshop_card::{
    CardPath, Error as CardError, OnStep, Recovered, Steps, Written, needs_recovery, recover,
};
pub use tx_workshop_download::Progress;
