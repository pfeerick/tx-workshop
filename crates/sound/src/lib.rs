// SPDX-License-Identifier: GPL-3.0-or-later

//! Plays the sound of a simulated radio on the computer's speakers.
//!
//! Start a [`Player`] for each radio that is switched on, and drop it with the
//! radio. All of them follow one [`Volume`], which the app keeps for the whole
//! time and which can be saved in a file.

mod player;
mod render;
mod resample;
mod speakers;
mod volume;

pub use player::{Player, Status};
pub use volume::Volume;
