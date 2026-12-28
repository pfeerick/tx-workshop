// SPDX-License-Identifier: GPL-3.0-or-later

//! Radios whose new firmware wasn't written to the end. They don't work until it
//! is, so the app remembers them on disk, also when it or the computer stopped in
//! the middle.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;

use gpui::App;
use tx_workshop_firmware::{Firmware, FirmwareFile, Radio};

use crate::session::Places;
use crate::splash_files::{read_file, write_file};

/// A folder with the firmware that each of them should get, named after the radio.
#[derive(Clone, Debug)]
pub struct Unfinished {
    folder: PathBuf,
}

impl Unfinished {
    pub fn new(cx: &App) -> Unfinished {
        let folder = cx.global::<Places>().unfinished_firmware.clone();
        Unfinished { folder }
    }

    fn path(&self, radio: &Radio) -> PathBuf {
        let end = radio.format().extension();
        self.folder.join(format!("{}.{end}", radio.board))
    }

    pub fn has(&self, radio: &Radio) -> bool {
        self.path(radio).exists()
    }

    pub fn all(&self) -> Vec<&'static Radio> {
        Radio::ALL.iter().filter(|radio| self.has(radio)).collect()
    }

    /// The firmware that the radio should get. `None` if it is damaged, and the
    /// person has to choose it again.
    pub fn firmware(&self, radio: &'static Radio) -> Option<Firmware> {
        let file = FirmwareFile::open(read_file(&self.path(radio)).ok()?).ok()?;
        // What was copied from the radio can have other names in it.
        let firmware = Firmware::check(file.clone()).or_else(|_| Firmware::check_copy(file, radio));
        firmware.ok().filter(|firmware| firmware.radio() == radio)
    }

    /// Call this before the radio is changed.
    pub fn begin(&self, firmware: &Firmware) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        write_file(&self.path(firmware.radio()), firmware.file().to_bytes())
    }

    /// The radio is complete.
    pub fn end(&self, radio: &Radio) -> io::Result<()> {
        match fs::remove_file(self.path(radio)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_what_a_radio_should_get() {
        let folder = crate::session::tests::own_folder();
        let unfinished = Unfinished {
            folder: folder.join("unfinished"),
        };
        let bytes = crate::splash_files::tests::made_up_firmware();
        let firmware = Firmware::check(FirmwareFile::open(bytes).unwrap()).unwrap();
        let radio = firmware.radio();
        assert!(unfinished.all().is_empty());
        unfinished.end(radio).unwrap();
        unfinished.begin(&firmware).unwrap();
        assert_eq!(unfinished.all(), [radio]);
        assert_eq!(unfinished.firmware(radio), Some(firmware));
        // It is still remembered if what is there can't be used.
        fs::write(unfinished.path(radio), "damaged").unwrap();
        assert_eq!(unfinished.all(), [radio]);
        assert_eq!(unfinished.firmware(radio), None);
        unfinished.end(radio).unwrap();
        assert!(unfinished.all().is_empty());
        fs::remove_dir_all(folder).unwrap();
    }
}
