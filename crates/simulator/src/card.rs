// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use tempfile::TempDir;

use crate::controls::Controls;
use crate::error::{AtPath, Error, Result};
use crate::firmware::Firmware;
use crate::simulator::{Simulator, StartOptions};

/// The radio needs a few milliseconds to make its files.
const FILL_LIMIT: Duration = Duration::from_secs(20);
const SETTINGS: &str = "RADIO/radio.yml";
/// What the radio calls settings that it refused.
const REFUSED: &str = "RADIO/radio_error.yml";
/// Some time after 1980, where the times of some file systems start.
const LONG_AGO: Duration = Duration::from_secs(1_000_000_000);

/// Folders that can be large and that the radio doesn't need to run. Of the
/// sounds, it needs only one language, see [`WorkingCard::copy_sounds`].
const SKIPPED: [&str; 4] = ["FIRMWARE", "LOGS", "SCREENSHOTS", SOUNDS];
const SOUNDS: &str = "SOUNDS";

/// A temporary copy of an SD card for the simulator to write to. It is deleted
/// when dropped.
pub struct WorkingCard {
    folder: TempDir,
}

impl WorkingCard {
    /// An empty card, on which the radio creates its default settings.
    pub fn empty() -> Result<Self> {
        let folder = tempfile::Builder::new()
            .prefix("tx-workshop-")
            .tempdir()
            .at(std::env::temp_dir())?;
        Ok(Self { folder })
    }

    /// Copies a card. Logs, screenshots, sounds and firmware files are left out.
    pub fn copy_of(card: &Path) -> Result<Self> {
        let copy = Self::empty()?;
        copy_folder(card, copy.path(), &SKIPPED)?;
        Ok(copy)
    }

    /// Copies the sounds of one language from a card, after
    /// [`copy_of`](Self::copy_of) left them out. `folder` is the language's
    /// folder in `SOUNDS`, such as `en`, which `voice_folder` in the packs crate
    /// gives. Returns how many files there were, which is 0 for a card without
    /// them. A voice can have 50 MB.
    pub fn copy_sounds(&self, card: &Path, folder: &str) -> Result<usize> {
        let Some(from) = folder_in(card, SOUNDS)?.map(|sounds| folder_in(&sounds, folder)) else {
            return Ok(0);
        };
        let Some(from) = from? else {
            return Ok(0);
        };
        // Spelled as the radio asks for it, because this computer may care.
        let to = self.path().join(SOUNDS).join(folder);
        fs::create_dir_all(&to).at(&to)?;
        copy_folder(&from, &to, &[])?;
        let mut files = Vec::new();
        list_files(&to, Path::new(""), &mut files)?;
        Ok(files.len())
    }

    /// Runs a radio with this card for a moment, without showing it. It makes
    /// its settings and a first model, if the card doesn't have them. Call this
    /// away from the user interface thread.
    ///
    /// To make a card with other settings than the radio's own, change them
    /// after this, remove the model, and call this again.
    pub fn let_radio_fill(&self, firmware: &Firmware) -> Result<()> {
        self.run_until(firmware, || self.is_filled())?;
        match self.is_filled() {
            true => Ok(()),
            false => Err(Error::TimedOut("making the card")),
        }
    }

    /// Tries settings in a radio, on a card with nothing else, without showing
    /// it. Takes the contents of a `radio.yml`, and returns what the radio saved
    /// after it started with them. `None` means that it refused them: it put the
    /// file aside and started with its default settings. Call this away from the
    /// user interface thread.
    pub fn try_settings(firmware: &Firmware, settings: &[u8]) -> Result<Option<Vec<u8>>> {
        let card = Self::empty()?;
        for folder in ["RADIO", "MODELS"] {
            let folder = card.path().join(folder);
            fs::create_dir(&folder).at(&folder)?;
        }
        let path = card.path().join(SETTINGS);
        let mut file = fs::File::create(&path).at(&path)?;
        file.write_all(settings).at(&path)?;
        // Shows whether the radio saves them, also if it changes nothing.
        file.set_modified(SystemTime::UNIX_EPOCH + LONG_AGO)
            .at(&path)?;
        drop(file);
        let modified = || path.metadata().and_then(|file| file.modified());
        let written = modified().at(&path)?;
        let is_saved = || modified().is_ok_and(|now| now != written);
        let is_refused = || card.path().join(REFUSED).exists();
        // Some radios save only what has changed, and only when they are switched
        // off. After a second they have counted how long they were on.
        for longest in [Duration::from_millis(1500), Duration::from_secs(5)] {
            let mut filled = None;
            let result = card.run_until(firmware, || {
                if card.is_filled() {
                    filled.get_or_insert_with(Instant::now);
                }
                let has_time = |filled: Instant| filled.elapsed() < longest;
                is_refused() || filled.is_some_and(|filled| is_saved() || !has_time(filled))
            });
            if is_refused() {
                return Ok(None);
            }
            result?;
            if is_saved() {
                return fs::read(&path).at(&path).map(Some);
            }
            if filled.is_none() {
                break;
            }
        }
        Err(Error::TimedOut("reading the settings"))
    }

    /// Runs a radio with this card until something is done, or for as long as
    /// that may take, and switches it off.
    fn run_until(&self, firmware: &Firmware, mut is_done: impl FnMut() -> bool) -> Result<()> {
        let options = StartOptions {
            card: self.path().to_owned(),
            startup_warnings: false,
            utc_offset_seconds: 0,
            controls: Controls::new(0, 0),
        };
        let (radio, _events) = Simulator::start(firmware, options)?;
        let deadline = Instant::now() + FILL_LIMIT;
        while !is_done() && radio.is_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        radio.stop()
    }

    fn is_filled(&self) -> bool {
        let has_text = |path: &Path| path.metadata().is_ok_and(|file| file.len() > 0);
        has_text(&self.path().join(SETTINGS))
            && models_in(self.path()).is_ok_and(|models| models.iter().any(|path| has_text(path)))
    }

    /// Copies a card that a radio has filled to its place, which can already
    /// have the sounds, scripts and pictures of a full card. Fails before it
    /// copies anything if there are settings or models already, and leaves
    /// nothing behind if it fails later.
    pub fn copy_to_new(&self, folder: &Path) -> Result<()> {
        if let Some(model) = models_in(folder)?.into_iter().next() {
            return Err(Error::AlreadyThere(model));
        }
        let mut files = Vec::new();
        list_files(self.path(), Path::new(""), &mut files)?;
        // The settings go last, because a folder without them isn't a card.
        files.sort_by_key(|file| file == Path::new(SETTINGS));
        for file in &files {
            let target = folder.join(file);
            if target.symlink_metadata().is_ok() {
                return Err(Error::AlreadyThere(target));
            }
        }
        let mut copied = Vec::new();
        let result = files.iter().try_for_each(|file| {
            let target = folder.join(file);
            let parent = target.parent().unwrap_or(folder);
            fs::create_dir_all(parent).at(parent)?;
            let bytes = fs::read(self.path().join(file)).at(file)?;
            let mut new = fs::File::create_new(&target).at(&target)?;
            copied.push(target.clone());
            new.write_all(&bytes).at(&target)
        });
        if result.is_err() {
            // Otherwise a second try would refuse the files of the first.
            for file in copied {
                let _ = fs::remove_file(file);
            }
        }
        result
    }

    pub fn path(&self) -> &Path {
        self.folder.path()
    }
}

/// The models of a card, or none if it has no folder for them.
fn models_in(card: &Path) -> Result<Vec<PathBuf>> {
    let folder = card.join("MODELS");
    if !folder.exists() {
        return Ok(Vec::new());
    }
    let mut models = Vec::new();
    for entry in fs::read_dir(&folder).at(&folder)? {
        let entry = entry.at(&folder)?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("model") && name.ends_with(".yml") {
            models.push(entry.path());
        }
    }
    Ok(models)
}

/// Finds a folder by its name in capital or small letters, which are the same on
/// a card.
fn folder_in(folder: &Path, name: &str) -> Result<Option<PathBuf>> {
    for entry in fs::read_dir(folder).at(folder)? {
        let entry = entry.at(folder)?;
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_folder && entry.file_name().eq_ignore_ascii_case(name) {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Lists the files in `folder` of a card, and in the folders inside it.
fn list_files(card: &Path, folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let path = card.join(folder);
    for entry in fs::read_dir(&path).at(&path)? {
        let entry = entry.at(&path)?;
        let inside = folder.join(entry.file_name());
        if entry.file_type().at(&path)?.is_dir() {
            list_files(card, &inside, files)?;
        } else {
            files.push(inside);
        }
    }
    Ok(())
}

fn copy_folder(from: &Path, to: &Path, skipped: &[&str]) -> Result<()> {
    for entry in fs::read_dir(from).at(from)? {
        let entry = entry.at(from)?;
        let name = entry.file_name();
        if skipped.iter().any(|skip| name.eq_ignore_ascii_case(skip)) {
            continue;
        }
        let source = entry.path();
        let target = to.join(&name);
        let kind = entry.file_type().at(&source)?;
        // Links are left out: a card has none, and they could lead anywhere.
        if kind.is_dir() {
            fs::create_dir_all(&target).at(&target)?;
            copy_folder(&source, &target, &[])?;
        } else if kind.is_file() {
            // Not fs::copy, which would also copy a card's read-only mark.
            let mut reader = fs::File::open(&source).at(&source)?;
            let mut writer = fs::File::create(&target).at(&target)?;
            std::io::copy(&mut reader, &mut writer).at(&source)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_settings_and_leaves_out_logs() {
        let card = tempfile::tempdir().unwrap();
        for folder in ["MODELS", "LOGS", "SCRIPTS/LOGS"] {
            fs::create_dir_all(card.path().join(folder)).unwrap();
            fs::write(card.path().join(folder).join("file"), folder).unwrap();
        }
        let copy = WorkingCard::copy_of(card.path()).unwrap();
        let read = |name: &str| fs::read_to_string(copy.path().join(name)).ok();
        assert_eq!(read("MODELS/file").as_deref(), Some("MODELS"));
        assert_eq!(read("SCRIPTS/LOGS/file").as_deref(), Some("SCRIPTS/LOGS"));
        assert_eq!(read("LOGS/file"), None);

        let path = copy.path().to_owned();
        drop(copy);
        assert!(!path.exists());
    }

    #[test]
    fn copies_the_sounds_of_one_language() {
        let card = tempfile::tempdir().unwrap();
        for folder in ["Sounds/DE/SYSTEM", "Sounds/en"] {
            fs::create_dir_all(card.path().join(folder)).unwrap();
            fs::write(card.path().join(folder).join("a.wav"), folder).unwrap();
        }
        let copy = WorkingCard::copy_of(card.path()).unwrap();
        assert_eq!(copy.copy_sounds(card.path(), "fr").unwrap(), 0);
        assert!(!copy.path().join("SOUNDS").exists());
        assert_eq!(copy.copy_sounds(card.path(), "de").unwrap(), 1);
        assert!(copy.path().join("SOUNDS/de/SYSTEM/a.wav").exists());
        assert_eq!(copy.copy_sounds(card.path(), "de").unwrap(), 1);
        assert!(!copy.path().join("SOUNDS/en").exists());
        let without = tempfile::tempdir().unwrap();
        assert_eq!(copy.copy_sounds(without.path(), "de").unwrap(), 0);
    }

    #[test]
    fn a_new_card_replaces_nothing() {
        let working = WorkingCard::empty().unwrap();
        for file in ["RADIO/radio.yml", "MODELS/model1.yml", "MODELS/labels.yml"] {
            let path = working.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "new").unwrap();
        }
        let place = tempfile::tempdir().unwrap();
        // A full card has a note in each folder.
        fs::create_dir(place.path().join("MODELS")).unwrap();
        fs::write(place.path().join("MODELS/readme.txt"), "note").unwrap();
        fs::write(place.path().join("MODELS/model7.yml"), "mine").unwrap();
        let settings = place.path().join(SETTINGS);
        let result = working.copy_to_new(place.path());
        assert!(matches!(result, Err(Error::AlreadyThere(path)) if path.ends_with("model7.yml")));
        assert!(!settings.exists());

        fs::remove_file(place.path().join("MODELS/model7.yml")).unwrap();
        working.copy_to_new(place.path()).unwrap();
        assert_eq!(fs::read_to_string(&settings).unwrap(), "new");
        assert!(place.path().join("MODELS/model1.yml").exists());
        let note = fs::read_to_string(place.path().join("MODELS/readme.txt"));
        assert_eq!(note.unwrap(), "note");

        fs::write(&settings, "mine").unwrap();
        fs::remove_file(place.path().join("MODELS/model1.yml")).unwrap();
        fs::remove_file(place.path().join("MODELS/labels.yml")).unwrap();
        let result = working.copy_to_new(place.path());
        assert!(matches!(result, Err(Error::AlreadyThere(path)) if path == settings));
        assert_eq!(fs::read_to_string(&settings).unwrap(), "mine");
        assert!(!place.path().join("MODELS/model1.yml").exists());

        let elsewhere = place.path().join("a/new/folder");
        working.copy_to_new(&elsewhere).unwrap();
        assert!(elsewhere.join(SETTINGS).exists());
    }
}
