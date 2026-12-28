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
    let mut files = read_all_settled_within(&[path.to_owned()], false, quiet, timeout)?;
    Ok(files.pop().unwrap_or_default())
}

/// Reads several files of a card once none of them changes any more, in about the
/// time that one takes. One that stays empty doesn't hold up the others: a radio
/// can leave such a file behind if it loses power.
pub fn read_all_settled(paths: &[PathBuf]) -> Result<Vec<Vec<u8>>, Error> {
    read_all_settled_within(paths, true, QUIET, TIMEOUT)
}

/// Whether a file has nothing in it. A radio that loses power can leave one that
/// is empty or full of zeros, and Companion writes such a checklist for a model
/// without one.
pub fn is_blank(contents: &[u8]) -> bool {
    (contents.iter()).all(|byte| *byte == 0 || byte.is_ascii_whitespace())
}

fn read_all_settled_within(
    paths: &[PathBuf],
    can_be_empty: bool,
    quiet: Duration,
    timeout: Duration,
) -> Result<Vec<Vec<u8>>, Error> {
    let read = || -> Result<Vec<Vec<u8>>, Error> {
        let files = paths.iter();
        let files = files.map(|path| fs::read(path).map_err(|e| Error::io(path, e)));
        files.collect()
    };
    let start = Instant::now();
    let mut last = read()?;
    loop {
        sleep(quiet);
        let now = read()?;
        let mut files = now.iter().zip(&last);
        let is_changing =
            |(now, last): (&Vec<u8>, &Vec<u8>)| now != last || (now.is_empty() && !can_be_empty);
        let Some(changing) = files.position(is_changing) else {
            return Ok(now);
        };
        if start.elapsed() >= timeout {
            return Err(Error::StillChanging(paths[changing].clone()));
        }
        last = now;
    }
}

/// Replaces a file in one step, so that a crash or a full card leaves the old
/// one intact. Fails if the file no longer holds `expected`; `None` means it
/// shouldn't exist.
pub(crate) fn replace(path: &Path, bytes: &[u8], expected: Option<&[u8]>) -> Result<(), Error> {
    let prepared = Prepared::write(path, bytes, expected)?;
    prepared.swap(expected)
}

/// A file to replace, as in [`replace`].
pub(crate) struct Replacement {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub expected: Option<Vec<u8>>,
}

/// Replaces several files, in this order, or none of them. Nothing changes until
/// all the new ones are written in full. If one can't be put in its place after
/// that, those before it become what they were.
pub(crate) fn replace_all(files: &[Replacement]) -> Result<(), Error> {
    let prepared = files
        .iter()
        .map(|file| Prepared::write(&file.path, &file.bytes, file.expected.as_deref()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut waiting = prepared.into_iter();
    for (index, file) in files.iter().enumerate() {
        let Some(next) = waiting.next() else { break };
        if let Err(error) = next.swap(file.expected.as_deref()) {
            // Makes room on a full card.
            drop(waiting);
            let changed = undo(&files[..index]);
            return Err(match changed.is_empty() {
                true => error,
                false => Error::PartlyChanged {
                    changed,
                    source: Box::new(error),
                },
            });
        }
    }
    Ok(())
}

/// Does the same, and then reads each file to see that it is as it was written.
pub(crate) fn replace_all_and_check(files: &[Replacement]) -> Result<(), Error> {
    replace_all(files)?;
    let is_wrong =
        |file: &&Replacement| !fs::read(&file.path).is_ok_and(|bytes| bytes == file.bytes);
    match files.iter().find(is_wrong) {
        Some(file) => Err(Error::NotAsWritten(file.path.clone())),
        None => Ok(()),
    }
}

/// Gives replaced files their old contents, and returns those where that failed.
fn undo(files: &[Replacement]) -> Vec<PathBuf> {
    let failed = files.iter().rev().filter(|file| {
        let result = match &file.expected {
            Some(old) => replace(&file.path, old, Some(&file.bytes)),
            None => fs::remove_file(&file.path).map_err(|e| Error::io(&file.path, e)),
        };
        result.is_err()
    });
    failed.map(|file| file.path.clone()).collect()
}

/// A new file next to the one that it will replace. It is deleted if that
/// doesn't happen.
struct Prepared {
    target: PathBuf,
    temporary: PathBuf,
}

impl Prepared {
    fn write(path: &Path, bytes: &[u8], expected: Option<&[u8]>) -> Result<Prepared, Error> {
        // Follow a link rather than replacing it.
        let target = match expected {
            Some(_) => fs::canonicalize(path).map_err(|e| Error::io(path, e))?,
            None => path.to_owned(),
        };
        let permissions = match expected {
            Some(_) => {
                let metadata = fs::metadata(&target).map_err(|e| Error::io(&target, e))?;
                if metadata.permissions().readonly() {
                    let source =
                        io::Error::new(io::ErrorKind::PermissionDenied, "file is read-only");
                    return Err(Error::io(&target, source));
                }
                Some(metadata.permissions())
            }
            None => None,
        };
        let temporary = temporary_path(&target);
        let prepared = Prepared { target, temporary };
        let write = || -> io::Result<()> {
            let mut file = File::create(&prepared.temporary)?;
            file.write_all(bytes)?;
            file.sync_all()
        };
        write().map_err(|e| Error::io(&prepared.temporary, e))?;
        if let Some(permissions) = permissions {
            // SD card file systems may not store permissions.
            let _ = fs::set_permissions(&prepared.temporary, permissions);
        }
        Ok(prepared)
    }

    fn swap(self, expected: Option<&[u8]>) -> Result<(), Error> {
        let target = &self.target;
        let unchanged = match (fs::read(target), expected) {
            (Ok(now), Some(expected)) => now == expected,
            (Err(e), None) => e.kind() == io::ErrorKind::NotFound,
            (Err(e), Some(_)) => return Err(Error::io(target, e)),
            (Ok(_), None) => false,
        };
        if !unchanged {
            return Err(Error::StillChanging(target.to_owned()));
        }
        fs::rename(&self.temporary, target).map_err(|e| Error::io(target, e))
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        // It is no longer there if it became the target.
        let _ = fs::remove_file(&self.temporary);
    }
}

fn temporary_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    target.with_file_name(name)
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

    /// All files, without those that macOS makes for its own notes on a card.
    fn files_in(folder: &Path) -> Vec<PathBuf> {
        let files = fs::read_dir(folder).unwrap();
        let mut files: Vec<_> = files.map(|entry| entry.unwrap().path()).collect();
        files.retain(|path| {
            !path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("._")
        });
        files.sort();
        files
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
        assert_eq!(files_in(&folder).len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn replaces_all_files_or_none() {
        let folder = folder("replace-all");
        let path = |name: &str| folder.join(name);
        let change = |name: &str, expected: Option<&str>| Replacement {
            path: path(name),
            bytes: b"new".into(),
            expected: expected.map(|text| text.into()),
        };
        let contents = || {
            let names = files_in(&folder);
            let texts = names.iter().map(|path| fs::read_to_string(path).unwrap());
            texts.collect::<Vec<_>>()
        };
        fs::write(path("a"), "one").unwrap();
        fs::write(path("b"), "two").unwrap();

        // The last one fails before anything changes, or after the others did.
        fs::create_dir(path("in-the-way")).unwrap();
        let missing = change("in-the-way/x/c", None);
        let files = [change("a", Some("one")), change("b", Some("two")), missing];
        assert!(matches!(replace_all(&files), Err(Error::Io { .. })));
        fs::remove_dir(path("in-the-way")).unwrap();
        assert_eq!(contents(), ["one", "two"]);
        let files = [
            change("c", None),
            change("a", Some("one")),
            change("b", Some("2")),
        ];
        assert!(matches!(replace_all(&files), Err(Error::StillChanging(_))));
        assert_eq!(contents(), ["one", "two"]);

        let files = [
            change("a", Some("one")),
            change("c", None),
            change("b", Some("two")),
        ];
        replace_all(&files).unwrap();
        assert_eq!(contents(), ["new", "new", "new"]);

        // A file that someone changed in the meantime isn't touched again.
        fs::write(path("a"), "theirs").unwrap();
        assert_eq!(undo(&files), [path("a")]);
        assert_eq!(contents(), ["theirs", "two"]);
        fs::remove_dir_all(folder).unwrap();
    }
}
