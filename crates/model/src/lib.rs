// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads and edits a radio's SD card for TX Workshop.
//!
//! - [`Card`] opens an SD card folder and finds the selected model.
//! - [`Model`] reads a model's mixes, inputs, outputs, flight modes, global
//!   variables and logical switches, edits them, and saves them without touching
//!   any other setting in the file.
//! - [`RadioSettings`] turns `RADIO/radio.yml` into readable text. Only
//!   [`Card::select_for_simulator`] writes that file, on a temporary copy.
//!
//! Reading and saving wait for the file to stop changing, so they can block for
//! a few seconds. Call them away from the user interface thread.

mod amount;
mod card;
mod curve;
mod error;
mod flight_mode;
mod global_variable;
mod input;
mod item;
mod logical_switch;
mod mix;
mod model;
mod names;
mod output;
mod part;
mod radio;
mod section;
mod storage;
mod text;

pub use amount::Amount;
pub use card::{Card, ModelEntry};
pub use curve::{CURVES, Curve, CurveFunction};
pub use error::Error;
pub use flight_mode::{
    FlightMode, FlightModeEdit, FlightModeTrim, MAX_EXTENDED_TRIM, MAX_FADE,
    MAX_FLIGHT_MODE_NAME_BYTES, MAX_TRIM, TRIMS, TrimUse,
};
pub use global_variable::{
    GLOBAL_VARIABLES, GlobalValue, GlobalVariable, GlobalVariableEdit, MAX_GLOBAL_VALUE,
    MAX_GLOBAL_VARIABLE_NAME_BYTES,
};
pub use input::{
    INPUTS, InputEdit, InputLine, InputLineId, InputTrim, MAX_INPUT_LINES, MAX_INPUT_NAME_BYTES,
    MAX_INPUT_PERCENT, MAX_SCALE, Side,
};
pub use logical_switch::{
    Combination, Comparison, Condition, EdgeEnd, LOGICAL_SWITCHES, LogicalSwitch,
    LogicalSwitchEdit, MAX_EDGE_END, MAX_LOGICAL_TIME, SourceComparison, nearest_time,
};
pub use mix::{
    FLIGHT_MODES, MAX_NAME_BYTES, MAX_PERCENT, MAX_TIME, Mix, MixEdit, MixId, Multiplex, TimeUnit,
};
pub use model::{CHANNELS, DiskState, MAX_MIXES, Model, Overwrite, SaveOutcome};
pub use names::{
    Position, Reading, Source, SourceKind, SourceNames, Stick, Support, Switch, SwitchKind,
    SwitchLetter, TrimButton,
};
pub use output::{
    DEFAULT_CENTER, Limit, MAX_CENTER_SHIFT, MAX_EXTENDED_LIMIT, MAX_LIMIT, MAX_SUBTRIM, Output,
    OutputEdit,
};
pub use part::{Part, PartProblem, ProblemKind};
pub use radio::{RadioSettings, Setting, SettingGroup};
