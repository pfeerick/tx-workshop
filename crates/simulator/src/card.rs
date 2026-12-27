// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::Path;

use tempfile::TempDir;

use crate::error::{AtPath, Result};

/// Folders that can be large and that the radio doesn't need to run. `SOUNDS`
/// can go once the app plays the radio's sound.
const SKIPPED: [&str; 4] = ["FIRMWARE", "LOGS", "SCREENSHOTS", "SOUNDS"];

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

    pub fn path(&self) -> &Path {
        self.folder.path()
    }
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
            fs::create_dir(&target).at(&target)?;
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
}
