// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading files the radio may be writing, and replacing them safely.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::error::Error;

/// How long a file must stay the same before it counts as complete.
const QUIET: Duration = Duration::from_millis(250);
const TIMEOUT: Duration = Duration::from_secs(5);

/// Reads a file once it has stopped changing. The radio rewrites files in
/// place, so an empty file counts as one that is still being written.
pub(crate) fn read_settled(path: &Path) -> Result<Vec<u8>, Error> {
    read_settled_within(path, QUIET, TIMEOUT)
}

fn read_settled_within(path: &Path, quiet: Duration, timeout: Duration) -> Result<Vec<u8>, Error> {
    let read = || fs::read(path).map_err(|e| Error::io(path, e));
    let start = Instant::now();
    let mut last = read()?;
    loop {
        sleep(quiet);
        let now = read()?;
        if now == last && !now.is_empty() {
            return Ok(now);
        }
        if start.elapsed() >= timeout {
            return Err(Error::StillChanging(path.to_owned()));
        }
        last = now;
    }
}

/// Replaces a file in one step, so that a crash or a full card leaves the old
/// one intact. Fails if the file no longer holds `expected`; `None` means it
/// shouldn't exist.
pub(crate) fn replace(path: &Path, bytes: &[u8], expected: Option<&[u8]>) -> Result<(), Error> {
    // Follow a link rather than replacing it.
    let target = match expected {
        Some(_) => fs::canonicalize(path).map_err(|e| Error::io(path, e))?,
        None => path.to_owned(),
    };
    let temporary = temporary_path(&target);
    let result = write_and_swap(&target, &temporary, bytes, expected);
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn temporary_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    target.with_file_name(name)
}

fn write_and_swap(
    target: &Path,
    temporary: &Path,
    bytes: &[u8],
    expected: Option<&[u8]>,
) -> Result<(), Error> {
    let permissions = match expected {
        Some(_) => {
            let metadata = fs::metadata(target).map_err(|e| Error::io(target, e))?;
            if metadata.permissions().readonly() {
                let source = io::Error::new(io::ErrorKind::PermissionDenied, "file is read-only");
                return Err(Error::io(target, source));
            }
            Some(metadata.permissions())
        }
        None => None,
    };
    let write = || -> io::Result<()> {
        let mut file = File::create(temporary)?;
        file.write_all(bytes)?;
        file.sync_all()
    };
    write().map_err(|e| Error::io(temporary, e))?;
    if let Some(permissions) = permissions {
        // SD card file systems may not store permissions.
        let _ = fs::set_permissions(temporary, permissions);
    }
    let unchanged = match (fs::read(target), expected) {
        (Ok(now), Some(expected)) => now == expected,
        (Err(e), None) => e.kind() == io::ErrorKind::NotFound,
        (Err(e), Some(_)) => return Err(Error::io(target, e)),
        (Ok(_), None) => false,
    };
    if !unchanged {
        return Err(Error::StillChanging(target.to_owned()));
    }
    fs::rename(temporary, target).map_err(|e| Error::io(target, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("txw-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn waits_for_a_file_that_is_being_written() {
        let folder = folder("settle");
        let path = folder.join("model1.yml");
        fs::write(&path, "").unwrap();
        let writer = std::thread::spawn({
            let path = path.clone();
            move || {
                sleep(Duration::from_millis(300));
                fs::write(path, "whole").unwrap();
            }
        });
        let read = read_settled_within(&path, Duration::from_millis(100), TIMEOUT).unwrap();
        assert_eq!(read, b"whole");
        writer.join().unwrap();

        fs::write(&path, "").unwrap();
        let short = Duration::from_millis(1);
        assert!(matches!(
            read_settled_within(&path, short, short),
            Err(Error::StillChanging(_))
        ));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn replaces_only_what_was_read() {
        let folder = folder("replace");
        let path = folder.join("model1.yml");
        fs::write(&path, "newer").unwrap();
        assert!(replace(&path, b"mine", Some(b"older")).is_err());
        assert!(replace(&path, b"mine", None).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"newer");
        replace(&path, b"mine", Some(b"newer")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mine");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
