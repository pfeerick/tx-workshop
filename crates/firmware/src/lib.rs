// SPDX-License-Identifier: GPL-3.0-or-later

//! Opens and saves firmware files. Has no user interface.

mod file;
#[cfg(test)]
mod test_files;
mod uf2;

pub use file::{BadFile, CannotReplace, FirmwareFile, Format, Part, Restart, Step};
