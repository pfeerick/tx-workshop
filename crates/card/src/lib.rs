// SPDX-License-Identifier: GPL-3.0-or-later

//! Changes the files on a radio's card so that nothing is lost, even if someone
//! pulls the card out halfway. Has no user interface.
//!
//! 1. [`Lookup`] finds files on a card, where capital and small letters are the
//!    same, and [`Contents`] tells what is in them.
//! 2. [`write()`] makes a list of [`Change`]s, all of them or none.
//! 3. If the card was pulled out meanwhile, [`needs_recovery`] says so when it is
//!    back, and [`recover`] finishes the change or undoes it.

mod error;
mod lookup;
mod write;

pub use error::{Error, Result};
pub use lookup::{Contents, Lookup, Place};
pub use tx_workshop_archive::CardPath;
pub use write::{
    Change, NewFile, OnStep, Recovered, Steps, Written, needs_recovery, recover, space, write,
};
