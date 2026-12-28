// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

use crate::error::{AtPath, Result};

const PREFIX: &str = "etx-";
/// Locked while the folder is in use.
const LOCK: &str = "lock";
const CARD: &str = "card";
/// How long a folder stays that a crash left behind, in case someone wants what
/// was in it.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// A folder with the files of an open `.etx` file. It is deleted at the end.
///
/// It isn't in the system's folder for temporary files, because systems delete
/// files there that nobody used for some days. The app can stay open for longer.
#[derive(Debug)]
pub struct WorkFolder {
    // Closed first, because Windows doesn't delete a file that is open.
    lock: File,
    folder: TempDir,
}

impl WorkFolder {
    /// Makes an empty one in `place`, which is a folder for nothing else.
    pub fn new(place: &Path) -> Result<WorkFolder> {
        fs::create_dir_all(place).at(place)?;
        remove_leftovers(place);
        let folder = tempfile::Builder::new().prefix(PREFIX).tempdir_in(place);
        let folder = folder.at(place)?;
        let path = folder.path().join(LOCK);
        let lock = File::create(&path).at(path)?;
        // Where this doesn't work, it doesn't work for deleting old ones either.
        let _ = lock.lock();
        let folder = WorkFolder { lock, folder };
        fs::create_dir(folder.card()).at(folder.card())?;
        Ok(folder)
    }

    /// The folder for the card's files.
    pub fn card(&self) -> PathBuf {
        self.folder.path().join(CARD)
    }

    /// Notes that someone works with it, for [`KEPT`].
    pub fn touch(&self) {
        let _ = self.lock.set_modified(SystemTime::now());
    }
}

/// Deletes the old folders that nobody uses any more. Leaves one if in doubt.
fn remove_leftovers(place: &Path) {
    for entry in fs::read_dir(place).into_iter().flatten().flatten() {
        let is_ours = entry.file_name().to_string_lossy().starts_with(PREFIX)
            && entry.file_type().is_ok_and(|kind| kind.is_dir());
        let folder = entry.path();
        if is_ours && is_leftover(&folder).unwrap_or(false) {
            let _ = fs::remove_dir_all(folder);
        }
    }
}

fn is_leftover(folder: &Path) -> std::io::Result<bool> {
    // Without a lock, this makes one, and the folder goes some other day.
    let lock = File::options()
        .create(true)
        // Windows doesn't lock a file that is only open for adding to it.
        .read(true)
        .append(true)
        .open(folder.join(LOCK))?;
    let used = lock.metadata()?.modified()?;
    let is_old = used.elapsed().is_ok_and(|age| age > KEPT);
    Ok(is_old && lock.try_lock().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_only_old_folders_that_nobody_uses() {
        let place = tempfile::tempdir().unwrap();
        let long_ago = SystemTime::now() - KEPT - Duration::from_secs(60);
        let used = WorkFolder::new(place.path()).unwrap();
        used.lock.set_modified(long_ago).unwrap();
        for (name, age) in [("etx-old", long_ago), ("etx-new", SystemTime::now())] {
            let folder = place.path().join(name);
            fs::create_dir_all(folder.join(CARD)).unwrap();
            let lock = File::create(folder.join(LOCK)).unwrap();
            lock.set_modified(age).unwrap();
        }
        fs::create_dir(place.path().join("etx-without-lock")).unwrap();
        fs::create_dir(place.path().join("something else")).unwrap();

        let second = WorkFolder::new(place.path()).unwrap();
        let there = |name: &str| place.path().join(name).exists();
        assert!(used.card().is_dir() && second.card().is_dir());
        assert!(!there("etx-old"));
        assert!(there("etx-new") && there("etx-without-lock") && there("something else"));
        let path = used.folder.path().to_owned();
        drop(used);
        assert!(!path.exists());
    }
}
