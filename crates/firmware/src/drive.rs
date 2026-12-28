// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use crate::connection::{OnProgress, Report, Stage};
use crate::error::{Error, Result, WriteError};
use crate::file::FirmwareFile;
use crate::firmware::Firmware;
use crate::radio::Radio;

const INFO: &str = "INFO_UF2.TXT";
/// The radio makes this while it is read.
const CURRENT: &str = "CURRENT.UF2";
/// The radio doesn't keep files, so any name will do.
const NEW: &str = "FIRMWARE.UF2";
/// The longest that one can be, when the radio can't tell where its firmware ends.
const LARGEST: u64 = 32 * 1024 * 1024;
/// How much to hand to the radio before asking the computer to finish it. This is
/// how the progress shows what the radio has.
const PIECE: usize = 256 * 1024;

/// The drive that an STM32H7 radio shows while its bootloader runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uf2Drive {
    pub folder: PathBuf,
    /// The radio, as its bootloader says it. After firmware for another radio was
    /// written, this is that other one.
    pub radio: &'static Radio,
    /// The version of its bootloader.
    pub bootloader: String,
}

impl Uf2Drive {
    /// Looks at all drives of this computer. That can take a moment.
    pub fn find() -> Vec<Uf2Drive> {
        let disks = sysinfo::Disks::new_with_refreshed_list();
        let folders = disks.iter().map(|disk| disk.mount_point());
        folders.filter_map(Uf2Drive::at).collect()
    }

    /// The radio whose drive is at this place. Other devices have such drives too.
    pub(crate) fn at(folder: &Path) -> Option<Uf2Drive> {
        let mut info = Vec::new();
        let file = File::open(folder.join(INFO)).ok()?;
        file.take(4096).read_to_end(&mut info).ok()?;
        let info = String::from_utf8_lossy(&info);
        let line = |start: &str| {
            let mut lines = info.lines();
            lines.find_map(|line| Some(line.strip_prefix(start)?.trim().to_owned()))
        };
        let bootloader = line("UF2 Bootloader ")?;
        let radio = Radio::for_board(&line("Board-ID: ")?)?;
        radio.has_uf2_drive().then(|| Uf2Drive {
            folder: folder.to_owned(),
            radio,
            bootloader,
        })
    }

    /// Reads the radio's firmware. [`Error::NoFirmware`] if it isn't complete.
    pub fn read(&self, progress: OnProgress) -> Result<FirmwareFile> {
        let mut file = File::open(self.folder.join(CURRENT)).map_err(from_file)?;
        let length = file.metadata().map_err(from_file)?.len();
        if length > LARGEST {
            return Err(Error::NoFirmware);
        }
        let mut bytes = Vec::with_capacity(length as usize);
        let mut report = Report::new(Stage::Reading, length as usize, true, progress)?;
        let mut piece = vec![0; PIECE];
        loop {
            let count = file.read(&mut piece).map_err(from_file)?;
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&piece[..count]);
            report.add(count)?;
        }
        let file = FirmwareFile::open(bytes).map_err(|_| Error::NoFirmware)?;
        match Firmware::check(file.clone()) {
            Ok(firmware) if firmware.radio() == self.radio => Ok(file),
            _ => Err(Error::NoFirmware),
        }
    }

    /// Copies firmware to the radio. It can't be stopped once it has begun. This
    /// keeps no copy of what was there, so offer [`read`](Self::read) first.
    ///
    /// This returns when the computer has sent everything. Only the radio's screen
    /// says whether it is written, or [`has`](Self::has) after the radio was
    /// unplugged and its drive is there again.
    pub fn write(&self, firmware: &Firmware, progress: OnProgress) -> Result<(), WriteError> {
        self.write_if(self.room(), firmware, progress)
    }

    /// The free space, if the computer says it.
    fn room(&self) -> Option<u64> {
        let disks = sysinfo::Disks::new_with_refreshed_list();
        let mut disks = disks.iter();
        let disk = disks.find(|disk| disk.mount_point() == self.folder)?;
        Some(disk.available_space())
    }

    fn write_if(
        &self,
        room: Option<u64>,
        firmware: &Firmware,
        progress: OnProgress,
    ) -> Result<(), WriteError> {
        let mut is_changed = false;
        let result = self.write_all(room, firmware, &mut is_changed, progress);
        result.map_err(|error| WriteError { error, is_changed })
    }

    fn write_all(
        &self,
        room: Option<u64>,
        firmware: &Firmware,
        is_changed: &mut bool,
        progress: OnProgress,
    ) -> Result<()> {
        if firmware.radio() != self.radio {
            return Err(Error::OtherRadio {
                firmware: firmware.radio().board,
                radio: self.radio.board,
            });
        }
        // Another radio can be there by now.
        if Uf2Drive::at(&self.folder).as_ref() != Some(self) {
            return Err(Error::Gone);
        }
        let bytes = firmware.file().to_bytes();
        // The radio writes each block as it arrives, so a copy that stops because
        // the drive is full would leave it with half of its firmware.
        if room.is_some_and(|room| room < bytes.len() as u64) {
            return Err(Error::DriveFull);
        }
        let mut report = Report::new(Stage::Writing, bytes.len(), true, progress)?;
        report.can_stop = false;
        let mut file = File::create(self.folder.join(NEW)).map_err(from_file)?;
        for piece in bytes.chunks(PIECE) {
            *is_changed = true;
            file.write_all(piece).map_err(from_file)?;
            file.sync_all().map_err(from_file)?;
            report.add(piece.len())?;
        }
        Ok(())
    }

    /// Whether the radio has this firmware now. The computer can answer from its own
    /// copy of the drive, so ask only after the radio was unplugged.
    pub fn has(&self, firmware: &Firmware, progress: OnProgress) -> Result<bool> {
        match self.read(progress) {
            Ok(file) => Ok(firmware.is_in(&file)),
            Err(Error::NoFirmware) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

fn from_file(error: std::io::Error) -> Error {
    match error.kind() {
        ErrorKind::NotFound => Error::Gone,
        ErrorKind::StorageFull => Error::DriveFull,
        _ => Error::File(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::ops::ControlFlow;

    use super::*;
    use crate::connection::quietly;
    use crate::test_files::TestFirmware;

    fn firmware(test: &TestFirmware) -> Firmware {
        Firmware::check(FirmwareFile::open(test.uf2()).unwrap()).unwrap()
    }

    fn unchanged(error: Error) -> Result<(), WriteError> {
        Err(WriteError {
            error,
            is_changed: false,
        })
    }

    fn drive(board: &str, current: &[u8]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let info = format!(
            "UF2 Bootloader edgetx-{board}-v2.12.6\r\nBoard-ID: {board}\r\nDate: 2026-10-12\r\n"
        );
        fs::write(folder.path().join(INFO), info).unwrap();
        fs::write(folder.path().join(CURRENT), current).unwrap();
        folder
    }

    #[test]
    fn recognises_only_radios_with_such_a_drive() {
        let folder = drive("tx15", &[]);
        let found = Uf2Drive::at(folder.path()).unwrap();
        assert_eq!(found.radio.board, "tx15");
        assert_eq!(found.bootloader, "edgetx-tx15-v2.12.6");
        assert_eq!(Uf2Drive::at(drive("gx12", &[]).path()), None);
        assert_eq!(Uf2Drive::at(drive("RPI-RP2", &[]).path()), None);
        assert_eq!(Uf2Drive::at(tempfile::tempdir().unwrap().path()), None);
        let other = "UF2 Bootloader v3.0\r\nModel: Raspberry Pi RP2\r\nBoard-ID: RPI-RP2\r\n";
        fs::write(folder.path().join(INFO), other).unwrap();
        assert_eq!(Uf2Drive::at(folder.path()), None);
        // It must not fail, whatever this computer has.
        Uf2Drive::find();
    }

    #[test]
    fn copies_firmware_for_this_radio() {
        let folder = drive("tx15", &[]);
        let found = Uf2Drive::at(folder.path()).unwrap();
        let new = firmware(&TestFirmware::new("tx15"));
        let mut last = None;
        let result = found.write(&new, &mut |progress| {
            last = Some(progress);
            ControlFlow::Continue(())
        });
        result.unwrap();
        let last = last.unwrap();
        assert_eq!((last.done, last.can_stop), (last.total, false));
        assert!(fs::read(folder.path().join(NEW)).unwrap() == new.file().to_bytes());

        let other = found.write(&firmware(&TestFirmware::new("gx15")), &mut quietly);
        let error = Error::OtherRadio {
            firmware: "gx15",
            radio: "tx15",
        };
        assert_eq!(other, unchanged(error));
        drop(folder);
        assert_eq!(found.write(&new, &mut quietly), unchanged(Error::Gone));
    }

    #[test]
    fn another_radio_can_take_the_place_of_the_first() {
        let folder = drive("tx15", &[]);
        let found = Uf2Drive::at(folder.path()).unwrap();
        let info = "UF2 Bootloader v2\r\nBoard-ID: gx15\r\n";
        fs::write(folder.path().join(INFO), info).unwrap();
        let new = firmware(&TestFirmware::new("tx15"));
        assert_eq!(found.write(&new, &mut quietly), unchanged(Error::Gone));
        assert!(!folder.path().join(NEW).exists());
    }

    #[test]
    fn a_drive_without_enough_room_gets_nothing() {
        let folder = drive("tx15", &[]);
        let found = Uf2Drive::at(folder.path()).unwrap();
        let new = firmware(&TestFirmware::new("tx15"));
        let size = new.file().to_bytes().len() as u64;
        for room in [0, size - 1] {
            let result = found.write_if(Some(room), &new, &mut quietly);
            assert_eq!(result, unchanged(Error::DriveFull));
            assert!(!folder.path().join(NEW).exists());
        }
        found.write_if(Some(size), &new, &mut quietly).unwrap();
        assert!(folder.path().join(NEW).exists());
    }

    #[test]
    fn stopping_before_it_begins_writes_nothing() {
        let folder = drive("tx15", &[]);
        let found = Uf2Drive::at(folder.path()).unwrap();
        let new = firmware(&TestFirmware::new("tx15"));
        let result = found.write(&new, &mut |_| ControlFlow::Break(()));
        assert_eq!(result, unchanged(Error::Cancelled));
        assert!(!folder.path().join(NEW).exists());
    }

    #[test]
    fn reads_the_current_firmware_and_compares_it() {
        let test = TestFirmware::new("tx15");
        let new = firmware(&test);
        let folder = drive("tx15", new.file().to_bytes());
        let found = Uf2Drive::at(folder.path()).unwrap();
        assert!(found.read(&mut quietly).unwrap() == *new.file());
        assert_eq!(found.has(&new, &mut quietly), Ok(true));
        let other = firmware(&TestFirmware { seed: 8, ..test });
        assert_eq!(found.has(&other, &mut quietly), Ok(false));

        for current in [&[0xff; 4096][..], &TestFirmware::new("gx15").uf2()] {
            fs::write(folder.path().join(CURRENT), current).unwrap();
            assert_eq!(found.read(&mut quietly).err(), Some(Error::NoFirmware));
            assert_eq!(found.has(&new, &mut quietly), Ok(false));
        }
    }
}
