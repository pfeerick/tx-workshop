// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads and edits a radio's SD card for TX Workshop.
//!
//! - [`Card`] opens an SD card folder and finds the selected model.
//! - [`Model`] reads a model's mixes, edits them, and saves them without
//!   touching any other setting in the file.
//! - [`RadioSettings`] turns `RADIO/radio.yml` into readable text. Only
//!   [`Card::select_for_simulator`] writes that file, on a temporary copy.
//!
//! Reading and saving wait for the file to stop changing, so they can block for
//! a few seconds. Call them away from the user interface thread.

mod card;
mod error;
mod mix;
mod model;
mod names;
mod radio;
mod radios;
mod storage;
mod text;

pub use card::{Card, ModelEntry};
pub use error::Error;
pub use mix::{
    Amount, FLIGHT_MODES, MAX_NAME_BYTES, MAX_PERCENT, MAX_TIME, Mix, MixEdit, MixId, Multiplex,
    TimeUnit,
};
pub use model::{CHANNELS, DiskState, MAX_MIXES, MixListProblem, Model, Overwrite, SaveOutcome};
pub use names::{
    Knob, Position, Source, SourceKind, SourceNames, Stick, Support, Switch, SwitchKind,
    SwitchLetter, TrimButton,
};
pub use radio::{RadioSettings, Setting, SettingGroup};
pub use radios::{Hardware, KnobPlace, RadioType, SwitchType, T15, TX16S_MK3};
