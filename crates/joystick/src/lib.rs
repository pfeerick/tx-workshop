// SPDX-License-Identifier: GPL-3.0-or-later

//! Moves the simulated radio with a USB joystick, a gamepad, or a real radio that
//! is connected as a joystick.
//!
//! [`Joysticks`] follows which ones are connected and where their axes and
//! buttons are. [`Assignments`] says what each of them moves, and
//! [`SavedAssignments`] remembers that for each joystick and type of radio. A
//! [`Follower`] turns what the joystick does into [`Move`]s of the radio's
//! controls. To set a joystick up, a [`Listener`] finds out what the person moves,
//! and a [`Calibration`] how far each axis goes.

mod assignments;
mod follower;
#[cfg(any(windows, target_os = "macos"))]
mod hid;
mod joystick;
#[cfg(all(target_os = "linux", test))]
mod kernel_tests;
mod layout;
#[cfg(target_os = "linux")]
mod linux;
mod saved;
mod setup;
mod watch;

pub use assignments::{Assignments, AxisControl, AxisUse, ButtonControl, Ends};
pub use follower::{Follower, Move};
pub use joystick::{Axis, AxisKind, Button, Direction, Joystick, JoystickKind, State};
pub use saved::{Borrowed, SavedAssignments};
pub use setup::{Calibration, Listener, Moved};
pub use watch::{Joysticks, Refused};
