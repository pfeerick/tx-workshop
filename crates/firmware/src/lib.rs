// SPDX-License-Identifier: GPL-3.0-or-later

//! Opens firmware files, and reads and writes a radio's firmware over USB. Has no
//! user interface.
//!
//! To give a radio other firmware:
//!
//! 1. Get a file from a [`FirmwareStore`], or let the person choose one, and check it
//!    with [`Firmware::check`].
//! 2. Find the radio with [`ConnectedRadio::find`]. If it doesn't say which one it
//!    is, ask the person. Or find the drive of one that has it with
//!    [`Uf2Drive::find`].
//! 3. Offer to read what it has, and keep that with [`Backups::keep`].
//! 4. Write. An STM32H7 radio restarts after it was read over DFU, so its DFU mode
//!    has to be started again before this.
//!
//! All of this takes a while, so it doesn't belong in the thread of the user
//! interface.

mod backups;
mod connected;
mod connection;
mod dfu;
mod drive;
mod error;
mod file;
mod firmware;
mod memory;
mod names;
mod radio;
mod releases;
mod store;
#[cfg(test)]
mod test_device;
#[cfg(test)]
mod test_files;
mod uf2;
mod usb;

pub use backups::{Backup, Backups};
pub use connected::ConnectedRadio;
pub use connection::{OnProgress, Progress, Stage, Timing};
pub use drive::Uf2Drive;
pub use error::{Error, Result, WriteError};
pub use file::{BadFile, CannotReplace, FirmwareFile, Format, Part};
pub use firmware::{Firmware, Unsuitable};
pub use names::Name;
pub use radio::{Processor, Radio};
pub use releases::{Release, Releases};
pub use store::{
    DownloadedAll, FirmwareStore, OnDownload, StoreError, StoredFirmware, StoredRelease,
};
pub use tx_workshop_download::Progress as DownloadProgress;

/// What Linux needs to let the person at the computer use radios in DFU mode. It
/// goes into `/etc/udev/rules.d/70-tx-workshop.rules`. The number has to be below
/// 73, because that is where the rules are that act on it.
pub const LINUX_RULE: &str = concat!(
    r#"SUBSYSTEM=="usb", ATTR{idVendor}=="0483", ATTR{idProduct}=="df11", TAG+="uaccess""#,
    "\n"
);
