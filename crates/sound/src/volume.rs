// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::{fs, io};

/// How loud the app plays the radio, on top of the radio's own volume.
///
/// Every copy is the same volume, and changes are heard at once.
#[derive(Clone)]
pub struct Volume {
    settings: Arc<Settings>,
    /// This copy doesn't follow the muting.
    plays_muted: bool,
}

struct Settings {
    percent: AtomicU8,
    muted: AtomicBool,
}

impl Default for Volume {
    /// As loud as the radio makes it.
    fn default() -> Self {
        Self::new(100, false)
    }
}

impl Volume {
    fn new(percent: u8, muted: bool) -> Self {
        Self {
            settings: Arc::new(Settings {
                percent: AtomicU8::new(percent),
                muted: AtomicBool::new(muted),
            }),
            plays_muted: false,
        }
    }

    /// From 0 to 100. Muting doesn't change it.
    pub fn percent(&self) -> u8 {
        self.settings.percent.load(Ordering::Relaxed)
    }

    pub fn set_percent(&self, percent: u8) {
        self.settings
            .percent
            .store(percent.min(100), Ordering::Relaxed);
    }

    pub fn is_muted(&self) -> bool {
        self.settings.muted.load(Ordering::Relaxed)
    }

    pub fn set_muted(&self, muted: bool) {
        self.settings.muted.store(muted, Ordering::Relaxed);
    }

    /// The same volume for something that also plays while this is muted.
    pub(crate) fn without_mute(&self) -> Self {
        Self {
            plays_muted: true,
            ..self.clone()
        }
    }

    /// What to multiply the samples by. People hear steps in loudness as even
    /// when the numbers grow faster and faster.
    pub(crate) fn gain(&self) -> f32 {
        let is_silent = self.is_muted() && !self.plays_muted;
        let percent = if is_silent { 0 } else { self.percent() };
        (f32::from(percent) / 100.).powi(2)
    }

    /// Reads what [`save`](Self::save) wrote. What is missing or unreadable is
    /// as it was the first time.
    pub fn load(file: &Path) -> Self {
        let volume = Self::default();
        let text = fs::read_to_string(file).unwrap_or_default();
        for line in text.lines() {
            match line.split_once(' ') {
                Some(("volume", percent)) => {
                    if let Ok(percent) = percent.parse() {
                        volume.set_percent(percent);
                    }
                }
                Some(("muted", muted)) => volume.set_muted(muted == "yes"),
                _ => {}
            }
        }
        volume
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let muted = if self.is_muted() { "yes" } else { "no" };
        fs::write(file, format!("volume {}\nmuted {muted}\n", self.percent()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_remembered() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("not there yet/sound.txt");
        let volume = Volume::load(&file);
        assert_eq!((volume.percent(), volume.is_muted()), (100, false));
        volume.set_percent(35);
        volume.set_muted(true);
        volume.save(&file).unwrap();
        let volume = Volume::load(&file);
        assert_eq!((volume.percent(), volume.is_muted()), (35, true));
    }

    #[test]
    fn a_damaged_file_does_no_harm() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("sound.txt");
        for (text, percent, muted) in [
            ("", 100, false),
            ("volume 250\nmuted maybe\n", 100, false),
            ("volume 999\nmuted yes", 100, true),
            ("volume -3\r\nmuted\n\0\nvolume 20", 20, false),
        ] {
            fs::write(&file, text).unwrap();
            let volume = Volume::load(&file);
            assert_eq!((volume.percent(), volume.is_muted()), (percent, muted));
        }
        fs::write(&file, b"volume 5\n\xFF\xFE").unwrap();
        assert_eq!(Volume::load(&file).percent(), 100);
    }

    #[test]
    fn it_goes_from_silent_to_as_loud_as_the_radio() {
        let volume = Volume::default();
        assert_eq!(volume.gain(), 1.);
        volume.set_percent(0);
        assert_eq!(volume.gain(), 0.);
        volume.set_percent(50);
        let half = volume.gain();
        assert!(half > 0.1 && half < 0.5);
        volume.set_muted(true);
        assert_eq!(volume.gain(), 0.);
        assert_eq!(volume.without_mute().gain(), half);
    }
}
