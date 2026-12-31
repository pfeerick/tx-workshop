// SPDX-License-Identifier: GPL-3.0-or-later

//! Loads and runs a radio simulator module: the radio's real firmware, compiled
//! to WebAssembly. The module isn't part of TX Workshop. People download it or
//! choose a file, and [`ModuleStore`] keeps it.
//!
//! A module runs inside this process. WebAssembly keeps it inside its own
//! memory and the card's folder, so when it fails, the app gets
//! [`Event::Crashed`] and carries on.

mod card;
mod controls;
mod error;
mod exceptions;
mod firmware;
mod host;
mod live;
mod memory;
mod screen;
mod simulator;
mod sound;
mod store;
mod wasi;

pub use card::WorkingCard;
pub use controls::{
    Analog, Controls, Key, Position, Switch, TrimButton, fixed_position, position_of,
};
pub use error::{Error, Result};
pub use firmware::Firmware;
pub use live::{LiveButton, LiveValues, LiveVariable};
pub use screen::Screen;
pub use simulator::{Event, Simulator, StartOptions};
pub use sound::Sound;
pub use store::ModuleStore;
