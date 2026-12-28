// SPDX-License-Identifier: GPL-3.0-or-later

//! The picture that a radio without colour shows when it is switched on, which
//! is a part of its firmware. Has no user interface.
//!
//! 1. [`Format::of`] says what it is like on a radio.
//! 2. [`read_picture`] gets it out of a firmware file.
//! 3. [`Original::convert`] makes one from any picture, with a [`Conversion`]
//!    that a person can change while looking at the result.
//! 4. An [`Editor`] changes it dot by dot, writes [`Text`] on it, and can undo
//!    that.
//! 5. [`write_picture`] puts it in a firmware file.

mod convert;
mod editor;
mod firmware;
mod picture;
mod text;

pub use convert::{Background, Conversion, Fit, Look, Original, Position};
pub use editor::{Editor, Shape, Tool};
pub use firmware::{CannotStore, CannotWrite, NotFound, read_picture, write_picture};
pub use picture::{Format, Picture};
pub use text::Text;
