// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use crate::error::{Error, Result};
use crate::file::{FirmwareFile, Format};
use crate::firmware::Firmware;
use crate::radio::Radio;

const TIME: &str = "%Y%m%d-%H%M%S";

/// A folder on the computer with firmware that was read from radios, to go back
/// to. Nothing is ever deleted from it by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backups {
    folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    pub radio: &'static Radio,
    pub made_at: Timestamp,
}

impl Backups {
    /// The folder is made when it is first needed.
    pub fn new(folder: impl Into<PathBuf>) -> Backups {
        Backups {
            folder: folder.into(),
        }
    }

    /// Keeps what was read from a radio, whatever it is. [`Backup::open`] then says
    /// whether this library can write it back, or why not.
    pub fn keep(
        &self,
        radio: &'static Radio,
        file: &FirmwareFile,
        now: Timestamp,
    ) -> Result<Backup> {
        if file.to_bytes().iter().all(|byte| *byte == 0xff) {
            return Err(Error::NoFirmware);
        }
        fs::create_dir_all(&self.folder).map_err(problem)?;
        let mut copy = tempfile::NamedTempFile::new_in(&self.folder).map_err(problem)?;
        copy.write_all(file.to_bytes()).map_err(problem)?;
        copy.as_file().sync_all().map_err(problem)?;
        if fs::read(copy.path()).map_err(problem)? != file.to_bytes() {
            return Err(Error::File("the copy differs from the firmware".into()));
        }
        let mut made_at = now;
        loop {
            let path = self.folder.join(file_name(radio, made_at));
            match copy.persist_noclobber(&path) {
                Ok(_) => {
                    // Without this, some systems can lose the name of a new file when
                    // the computer loses power. Not all file systems can do it.
                    #[cfg(unix)]
                    let _ = fs::File::open(&self.folder).and_then(|folder| folder.sync_all());
                    let made_at = parse(&file_name(radio, made_at)).map_or(now, |(_, time)| time);
                    return Ok(Backup {
                        path,
                        radio,
                        made_at,
                    });
                }
                Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
                    copy = error.file;
                    made_at += SignedDuration::from_secs(1);
                }
                Err(error) => return Err(problem(error.error)),
            }
        }
    }

    /// The ones for a radio, the latest first.
    pub fn of(&self, radio: &'static Radio) -> Result<Vec<Backup>> {
        let entries = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries.map_err(problem)?,
        };
        let mut backups = Vec::new();
        for entry in entries {
            let entry = entry.map_err(problem)?;
            let name = entry.file_name();
            if let Some((found, made_at)) = name.to_str().and_then(parse)
                && found == radio
            {
                let path = entry.path();
                backups.push(Backup {
                    path,
                    radio,
                    made_at,
                });
            }
        }
        backups.sort_by_key(|backup| std::cmp::Reverse(backup.made_at));
        Ok(backups)
    }
}

impl Backup {
    /// Reads it again and checks it, to write it to the radio that it is from. Fails
    /// if the radio had firmware for another radio, or only a part of its firmware as
    /// far as that shows: see [`Firmware::check_copy`].
    pub fn open(&self) -> Result<Firmware> {
        let bytes = fs::read(&self.path).map_err(problem)?;
        let file = FirmwareFile::open(bytes).map_err(|error| Error::File(error.to_string()))?;
        let firmware = Firmware::check_copy(file, self.radio);
        firmware.map_err(|error| Error::File(error.to_string()))
    }
}

fn problem(error: std::io::Error) -> Error {
    Error::File(error.to_string())
}

/// Such as `gx12-20261228-060133.bin`, with the time in UTC.
fn file_name(radio: &Radio, time: Timestamp) -> String {
    let end = radio.format().extension();
    format!("{}-{}.{end}", radio.board, time.strftime(TIME))
}

fn parse(name: &str) -> Option<(&'static Radio, Timestamp)> {
    let (board, rest) = name.split_once('-')?;
    let (time, end) = rest.split_once('.')?;
    let radio = Radio::for_board(board)?;
    let is_right_kind = [Format::Bin, Format::Uf2]
        .iter()
        .any(|format| radio.format() == *format && end == format.extension());
    let time = DateTime::strptime(TIME, time).ok()?;
    let time = TimeZone::UTC.to_timestamp(time).ok()?;
    is_right_kind.then_some((radio, time))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_files::TestFirmware;

    #[test]
    fn keeps_firmware_to_go_back_to() {
        let folder = tempfile::tempdir().unwrap();
        let backups = Backups::new(folder.path().join("firmware"));
        let gx12 = Radio::for_board("gx12").unwrap();
        let tx15 = Radio::for_board("tx15").unwrap();
        assert_eq!(backups.of(gx12), Ok(Vec::new()));

        let mut bytes = TestFirmware::new("gx12").bin(32 * 1024);
        bytes.resize(1024 * 1024, 0xff);
        let file = FirmwareFile::from_radio(0x0800_0000, bytes);
        let now = "2026-12-28T06:01:33.5Z".parse().unwrap();
        let first = backups.keep(gx12, &file, now).unwrap();
        let second = backups.keep(gx12, &file, now).unwrap();
        assert!(first.path.ends_with("gx12-20261228-060133.bin"));
        assert!(second.path.ends_with("gx12-20261228-060134.bin"));
        let other = FirmwareFile::open(TestFirmware::new("tx15").uf2()).unwrap();
        let third = backups.keep(tx15, &other, now).unwrap();
        assert!(third.path.ends_with("tx15-20261228-060133.uf2"));

        fs::write(backups.folder.join("gx12-notes.txt"), "").unwrap();
        let all = backups.of(gx12).unwrap();
        assert_eq!(all, [second, first]);
        assert!(all[0].open().unwrap().file().to_bytes() == file.to_bytes());
        assert_eq!(backups.of(tx15).unwrap()[0].open().unwrap().radio(), tx15);
    }

    #[test]
    fn says_what_could_not_be_written_back() {
        let folder = tempfile::tempdir().unwrap();
        let backups = Backups::new(folder.path());
        let gx12 = Radio::for_board("gx12").unwrap();
        let empty = FirmwareFile::from_radio(0x0800_0000, vec![0xff; 1024 * 1024]);
        let kept = backups.keep(gx12, &empty, Timestamp::UNIX_EPOCH);
        assert_eq!(kept, Err(Error::NoFirmware));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);

        let whole = |board| {
            let mut bytes = TestFirmware::new(board).bin(32 * 1024);
            bytes.resize(1024 * 1024, 0xff);
            FirmwareFile::from_radio(0x0800_0000, bytes)
        };
        let keep = |file: &FirmwareFile| backups.keep(gx12, file, Timestamp::UNIX_EPOCH).unwrap();
        // It had firmware for another radio by mistake. Perhaps that is still of use.
        let other = keep(&whole("boxer"));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        assert!(matches!(other.open(), Err(Error::File(_))));
        // A copy that lost its end later.
        let good = whole("gx12");
        let backup = keep(&good);
        assert!(backup.open().is_ok());
        fs::write(&backup.path, &good.to_bytes()[..1024 * 1024 - 4096]).unwrap();
        assert!(matches!(backup.open(), Err(Error::File(_))));
    }
}
