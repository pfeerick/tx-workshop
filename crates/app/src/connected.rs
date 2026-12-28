// SPDX-License-Identifier: GPL-3.0-or-later

//! Radios that are connected so that the computer can get at their firmware, and
//! the copies that the app keeps of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, SharedString};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use tx_workshop_firmware::{
    Backup, Backups, ConnectedRadio, Error, Firmware, FirmwareFile, OnProgress, Radio, Result,
    Timing, Uf2Drive, WriteError,
};
use tx_workshop_model::RadioType;

use crate::preferences::Preferences;
use crate::session::Places;
use crate::workspace::sentence;

/// How the computer reaches a radio's firmware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Dfu,
    /// Its bootloader shows a drive.
    Drive,
}

/// A radio whose firmware can be read and written. Everything here can take long.
pub trait Connected: Send {
    fn way(&self) -> Way;
    /// `None` if it doesn't say which radio it is.
    fn radio(&self) -> Option<&'static Radio>;
    /// What its bootloader says about its version.
    fn version(&self) -> Option<String>;
    /// The person says which radio it is.
    fn say_which(&mut self, radio: &'static Radio) -> Result<()>;
    fn read(&mut self, progress: OnProgress) -> Result<FirmwareFile>;
    fn write(&mut self, firmware: &Firmware, progress: OnProgress) -> Result<(), WriteError>;
    /// How long each part of the last reading or writing took, also if it failed.
    fn timings(&self) -> Vec<Timing> {
        Vec::new()
    }
}

impl Connected for ConnectedRadio {
    fn way(&self) -> Way {
        Way::Dfu
    }

    fn radio(&self) -> Option<&'static Radio> {
        ConnectedRadio::radio(self)
    }

    fn version(&self) -> Option<String> {
        self.name().map(|name| name.version.clone())
    }

    fn say_which(&mut self, radio: &'static Radio) -> Result<()> {
        ConnectedRadio::say_which(self, radio)
    }

    fn read(&mut self, progress: OnProgress) -> Result<FirmwareFile> {
        ConnectedRadio::read(self, progress)
    }

    fn write(&mut self, firmware: &Firmware, progress: OnProgress) -> Result<(), WriteError> {
        ConnectedRadio::write(self, firmware, progress)
    }

    fn timings(&self) -> Vec<Timing> {
        ConnectedRadio::timings(self).to_vec()
    }
}

impl Connected for Uf2Drive {
    fn way(&self) -> Way {
        Way::Drive
    }

    fn radio(&self) -> Option<&'static Radio> {
        Some(self.radio)
    }

    fn version(&self) -> Option<String> {
        let start = format!("edgetx-{}-", self.radio.board);
        let version = self.bootloader.strip_prefix(&start);
        Some(version.unwrap_or(&self.bootloader).to_owned())
    }

    fn say_which(&mut self, _: &'static Radio) -> Result<()> {
        Ok(())
    }

    fn read(&mut self, progress: OnProgress) -> Result<FirmwareFile> {
        Uf2Drive::read(self, progress)
    }

    fn write(&mut self, firmware: &Firmware, progress: OnProgress) -> Result<(), WriteError> {
        Uf2Drive::write(self, firmware, progress)
    }
}

pub type Found = Option<Box<dyn Connected>>;

/// Looks for the radio. The tests have a stand-in, so that they never touch a radio
/// that happens to be connected.
#[derive(Clone)]
pub struct Finder(Arc<dyn Fn(Look) -> Result<Found> + Send + Sync>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Usual,
    /// For a radio with damaged firmware that can't be read or written any more. Then
    /// all of its memory for firmware is erased first, without reading it.
    ToRepair,
}

impl gpui::Global for Finder {}

impl Finder {
    pub fn new(find: impl Fn(Look) -> Result<Found> + Send + Sync + 'static) -> Finder {
        Finder(Arc::new(find))
    }

    pub fn of_this_computer() -> Finder {
        Finder::new(|look| {
            if cfg!(test) {
                panic!("a test must have a stand-in");
            }
            if look == Look::ToRepair {
                let found = ConnectedRadio::find_to_repair()?;
                return Ok(found.map(|radio| Box::new(radio) as Box<dyn Connected>));
            }
            let mut drives = Uf2Drive::find();
            let drive = drives.pop();
            if !drives.is_empty() {
                let text = "More than one radio shows its drive. Unplug all but one";
                return Err(Error::File(text.into()));
            }
            if let Some(drive) = drive {
                return Ok(Some(Box::new(drive)));
            }
            let found = ConnectedRadio::find()?;
            Ok(found.map(|radio| Box::new(radio) as Box<dyn Connected>))
        })
    }

    /// Changes nothing on the radio.
    pub fn find(&self, look: Look) -> Result<Found> {
        (self.0)(look)
    }
}

/// How to connect a radio for its firmware, in steps. The manual has the same.
pub fn steps(radio: &Radio) -> &'static [&'static str] {
    const OFF: &str = "Switch the radio off, and connect it to the computer with a USB cable.";
    match radio.board {
        "gx12" => &[
            OFF,
            "Hold SG, press the power button briefly, and then let go of SG.",
        ],
        "gx10" | "gx15" | "tx15" | "tx16smk3" => &[OFF, "Press SYS briefly."],
        _ => &[
            "Switch the radio off.",
            "Connect it to the computer with a USB cable. Some radios have a DFU button to hold \
             while you do that. The manual says how it is on yours.",
        ],
    }
}

/// Its name, as people know it.
pub fn name(radio: &Radio) -> &'static str {
    RadioType::for_board(radio.board).map_or(radio.board, |radio| radio.name)
}

/// Where the app keeps copies of radios' firmware. New ones go into the first.
#[derive(Clone, Debug)]
pub struct Copies {
    folders: Vec<PathBuf>,
    /// The folder that the person chose, which has to be there.
    chosen: Option<PathBuf>,
}

/// A copy, and what is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub path: PathBuf,
    pub radio: &'static Radio,
    pub made_at: SharedString,
    pub bytes: u64,
    /// The version of its firmware, or why it can't be written back.
    pub version: Result<SharedString, SharedString>,
    backup: Backup,
}

impl Copy {
    fn of(backup: Backup) -> Copy {
        let zone = TimeZone::system();
        let made_at = backup.made_at.to_zoned_datetime(zone);
        Copy {
            made_at: made_at.strftime("%-d %B %Y, %H:%M:%S").to_string().into(),
            bytes: std::fs::metadata(&backup.path).map_or(0, |data| data.len()),
            version: match backup.open() {
                Ok(firmware) => Ok(firmware.version().to_owned().into()),
                Err(error) => Err(sentence(&error)),
            },
            radio: backup.radio,
            path: backup.path.clone(),
            backup,
        }
    }

    /// To write it back.
    pub fn open(&self) -> Result<Firmware> {
        self.backup.open()
    }
}

impl Copies {
    pub fn new(cx: &App) -> Copies {
        let (preferences, places) = (cx.global::<Preferences>(), cx.global::<Places>());
        let inside = |folder: &PathBuf| folder.join("Firmware");
        let chosen = preferences.backups.folder.clone();
        let mut folders: Vec<_> = chosen.iter().map(inside).collect();
        folders.push(places.firmware_backups.clone());
        for folder in preferences.backup_folders.iter().map(inside) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        Copies { folders, chosen }
    }

    pub fn folder(&self) -> &Path {
        &self.folders[0]
    }

    /// Why nothing can be kept now.
    pub fn check(&self) -> Result<(), SharedString> {
        match &self.chosen {
            // A drive that isn't connected. A new folder there would hide it.
            Some(chosen) if !chosen.is_dir() => Err(format!(
                "The folder for backups isn't there now: {}. Connect its drive, or choose another \
                 folder in the app's settings.",
                chosen.display()
            )
            .into()),
            _ => Ok(()),
        }
    }

    pub fn keep(&self, radio: &'static Radio, file: &FirmwareFile) -> Result<Copy, SharedString> {
        self.check()?;
        let kept = Backups::new(self.folder()).keep(radio, file, Timestamp::now());
        kept.map(Copy::of).map_err(|error| sentence(&error))
    }

    /// Those of a radio, the latest first.
    pub fn of(&self, radio: &'static Radio) -> Vec<Copy> {
        let folders = self.folders.iter();
        let mut backups: Vec<_> = folders
            .filter_map(|folder| Backups::new(folder).of(radio).ok())
            .flatten()
            .collect();
        backups.sort_by_key(|backup| std::cmp::Reverse(backup.made_at));
        backups.into_iter().map(Copy::of).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use std::ops::ControlFlow;
    use std::sync::Mutex;
    use std::time::Duration;

    use tx_workshop_firmware::{Progress, Stage};

    use super::*;

    /// A radio that isn't there.
    pub struct StandIn {
        /// What its bootloader says that it is.
        pub board: Option<&'static str>,
        /// What it has, or why that can't be read.
        pub firmware: Result<Vec<u8>>,
        pub way: Way,
        /// Writing changes it, and then ends with this.
        pub writes: Result<()>,
        /// What was written to it.
        pub written: Arc<Mutex<Vec<Firmware>>>,
    }

    impl StandIn {
        /// A GX12 with made-up firmware.
        pub fn gx12() -> StandIn {
            // A copy has the whole memory.
            let mut bytes = crate::splash_files::tests::made_up_firmware();
            bytes.resize(1024 * 1024, 0xff);
            StandIn {
                board: Some("gx12"),
                firmware: Ok(bytes),
                way: Way::Dfu,
                writes: Ok(()),
                written: Arc::default(),
            }
        }
    }

    impl Connected for StandIn {
        fn way(&self) -> Way {
            self.way
        }

        fn radio(&self) -> Option<&'static Radio> {
            self.board.and_then(Radio::for_board)
        }

        fn version(&self) -> Option<String> {
            self.board.map(|_| "v3.0.0-rc1 (0123abcd)".into())
        }

        fn say_which(&mut self, radio: &'static Radio) -> Result<()> {
            self.board = Some(radio.board);
            Ok(())
        }

        fn read(&mut self, progress: OnProgress) -> Result<FirmwareFile> {
            let bytes = self.firmware.clone()?;
            let mut done = 0;
            for piece in bytes.chunks(2048) {
                done += piece.len() as u64;
                let now = Progress {
                    stage: Stage::Reading,
                    done,
                    total: bytes.len() as u64,
                    can_stop: true,
                };
                if let ControlFlow::Break(()) = progress(now) {
                    return Err(Error::Cancelled);
                }
            }
            Ok(FirmwareFile::open(bytes).expect("firmware"))
        }

        fn write(&mut self, firmware: &Firmware, progress: OnProgress) -> Result<(), WriteError> {
            for (stage, can_stop) in [(Stage::Comparing, true), (Stage::Writing, false)] {
                let now = Progress {
                    stage,
                    done: 0,
                    total: 1,
                    can_stop,
                };
                if progress(now).is_break() && can_stop {
                    return Err(WriteError {
                        error: Error::Cancelled,
                        is_changed: false,
                    });
                }
            }
            self.written.lock().unwrap().push(firmware.clone());
            self.writes.clone().map_err(|error| WriteError {
                error,
                is_changed: true,
            })
        }

        fn timings(&self) -> Vec<Timing> {
            let timing = |stage, bytes, seconds, wanted| Timing {
                stage,
                bytes,
                time: Duration::from_secs(seconds),
                wanted: Duration::from_secs(wanted),
            };
            vec![
                timing(Stage::Comparing, 1_048_576, 3, 0),
                timing(Stage::Writing, 552_000, 8, 34),
            ]
        }
    }

    /// Finds these, one each time.
    pub fn finder(found: Vec<Result<Option<StandIn>>>) -> Finder {
        let found = Mutex::new(found.into_iter());
        Finder::new(move |_| {
            let next = found.lock().unwrap().next();
            let next = next.expect("another radio")?;
            Ok(next.map(|radio| Box::new(radio) as Box<dyn Connected>))
        })
    }

    #[test]
    fn every_radio_has_a_name_and_steps() {
        for radio in Radio::ALL {
            assert_ne!(name(radio), radio.board);
            assert!(steps(radio).len() > 1);
        }
    }
}
