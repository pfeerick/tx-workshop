// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads the log files that a radio writes with its special function SD Logs, and
//! prepares them for graphs. Has no user interface.
//!
//! [`LogFile::list`] gives the logs on a card, and [`Log::open`] reads one. A
//! [`Log`] has [`Column`]s, such as a sensor or a stick, and [`Part`]s, which are
//! usually flights. [`Log::trace`] gives the lines to draw.
//!
//! The radio's manual doesn't describe the format. What is known comes from logs
//! that simulated radios wrote, and is in `tests/logs.rs`.
//!
//! All of this reads whole files, so call it away from the user interface thread.
//! [`Log::trace`] and the other questions about a log that is open are fast
//! enough for it.

mod column;
mod error;
mod field;
mod folder;
mod heading;
mod lines;
mod log;
mod scale;
mod trace;

pub use column::{Column, Kind, Summary, Value};
pub use error::{Error, Result};
pub use folder::{LogFile, Times};
pub use log::{Log, MAX_LOG_BYTES, Note, Part};
pub use scale::{Scale, duration_text, time_ticks};
pub use trace::{Point, Span};
