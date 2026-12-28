// SPDX-License-Identifier: GPL-3.0-or-later

//! Plays the sound of a simulated radio on the computer's speakers, and tracks
//! and the radio's own sounds without a radio.
//!
//! Start a [`Player`] for each radio that is switched on, and drop it with the
//! radio. All of them follow one [`Volume`], which the app keeps for the whole
//! time and which can be saved in a file.
//!
//! A [`Preview`] lets a person hear what a special function plays.

mod player;
mod preview;
mod render;
mod resample;
mod speakers;
mod tones;
mod track;
mod volume;

pub use player::{Player, Status};
pub use preview::{Preview, PreviewStatus};
pub use track::TrackProblem;
pub use volume::Volume;
