// SPDX-License-Identifier: GPL-3.0-or-later

//! Copies of `radio.yml`, made before it is replaced, and of the models that change
//! with it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::Error;
use crate::storage::{Replacement, replace};

/// The oldest ones go when there are more.
const MOST_BACKUPS: usize = 20;
const DAY: u64 = 24 * 60 * 60;

/// A folder on the computer with copies of one card's `radio.yml`, and of models
/// from before the app changed several at once. They have everything that the
/// files have, so also what identifies the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioBackups {
    folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioBackup {
    pub path: PathBuf,
    pub made_at: SystemTime,
}

impl RadioBackups {
    /// Give each card its own folder. It is made when it is first needed.
    pub fn new(folder: impl Into<PathBuf>) -> RadioBackups {
        RadioBackups {
            folder: folder.into(),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The latest one first.
    pub fn all(&self) -> Result<Vec<RadioBackup>, Error> {
        let found = self.find(parse_file_name)?.into_iter();
        Ok(found
            .map(|(made_at, path)| RadioBackup { path, made_at })
            .collect())
    }

    /// Whether there are copies of models.
    /// [`Card::model_backups`](crate::Card::model_backups) lists them.
    pub fn has_models(&self) -> bool {
        self.model_folders().is_ok_and(|all| !all.is_empty())
    }

    /// The folders of [`keep_models`](Self::keep_models), the latest one first.
    pub(crate) fn model_folders(&self) -> Result<Vec<(SystemTime, PathBuf)>, Error> {
        let mut found = self.find(|name| parse_name("models-", name))?;
        found.retain(|(_, path)| path.is_dir());
        Ok(found)
    }

    /// What has a name with a time in it, the latest one first.
    fn find(
        &self,
        parse: impl Fn(&str) -> Option<(SystemTime, u32)>,
    ) -> Result<Vec<(SystemTime, PathBuf)>, Error> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::io(&self.folder, e)),
        };
        let mut found = Vec::new();
        for entry in entries {
            let path = entry.map_err(|e| Error::io(&self.folder, e))?.path();
            let name = path.file_name().and_then(|name| name.to_str());
            if let Some((made_at, number)) = name.and_then(&parse) {
                found.push((made_at, number, path));
            }
        }
        found.sort_by_key(|(made_at, number, _)| std::cmp::Reverse((*made_at, *number)));
        let found = found.into_iter();
        Ok(found.map(|(made_at, _, path)| (made_at, path)).collect())
    }

    /// Keeps a copy, unless the latest one is the same. Returns the one that has
    /// it. [`RadioFile`](crate::RadioFile) does this by itself.
    pub fn keep(&self, bytes: &[u8], now: SystemTime) -> Result<PathBuf, Error> {
        fs::create_dir_all(&self.folder).map_err(|e| Error::io(&self.folder, e))?;
        if let Some(latest) = self.all()?.into_iter().next()
            && fs::read(&latest.path).is_ok_and(|other| other == bytes)
        {
            return Ok(latest.path);
        }
        let mut number = 1;
        let path = loop {
            let path = self.folder.join(file_name(now, number));
            if !path.exists() {
                break path;
            }
            number += 1;
        };
        write(&path, bytes)?;
        Ok(path)
    }

    /// Keeps a copy of each model file as it is, in a new folder such as
    /// `models-20261227-101530`. Leaves out what has a copy already, and what has
    /// nothing in it. These stay until a person removes them: a card hardly ever
    /// needs this. [`Card::restore_models`](crate::Card::restore_models) puts them
    /// back.
    pub(crate) fn keep_models(&self, files: &[Replacement], now: SystemTime) -> Result<(), Error> {
        let copies = self.model_folders()?;
        let is_new = |file: &&Replacement| {
            let (name, bytes) = (file.path.file_name(), file.expected.as_ref());
            let (Some(name), Some(bytes)) = (name, bytes.filter(|bytes| !bytes.is_empty())) else {
                return false;
            };
            let mut same = copies.iter().map(|(_, folder)| fs::read(folder.join(name)));
            !same.any(|copy| copy.is_ok_and(|copy| copy == *bytes))
        };
        let files: Vec<_> = files.iter().filter(is_new).collect();
        if files.is_empty() {
            return Ok(());
        }
        let mut numbers = (1..).map(|number| self.folder.join(name("models", now, number)));
        let folder = numbers.find(|folder| !folder.exists()).unwrap_or_default();
        fs::create_dir_all(&folder).map_err(|e| Error::io(&folder, e))?;
        for file in files {
            if let (Some(name), Some(bytes)) = (file.path.file_name(), &file.expected) {
                write(&folder.join(name), bytes)?;
            }
        }
        Ok(())
    }

    /// Removes the oldest ones. Do this only once the card has its new file, as
    /// that can come from one of them. `kept` was made last, so those with a later
    /// time are from before the computer's clock was set back.
    pub fn remove_oldest(&self, kept: &Path) {
        let mut all = self.all().unwrap_or_default();
        let Some(place) = all.iter().position(|backup| backup.path == kept) else {
            return;
        };
        all.rotate_left(place);
        for old in all.into_iter().skip(MOST_BACKUPS) {
            // Too many is no reason to stop.
            let _ = fs::remove_file(old.path);
        }
    }
}

/// Writes a new file, and checks that it is as it should be.
fn write(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    replace(path, bytes, None)?;
    let read = fs::read(path).map_err(|e| Error::io(path, e))?;
    match read == bytes {
        true => Ok(()),
        false => Err(Error::NotAsWritten(path.to_owned())),
    }
}

fn file_name(time: SystemTime, number: u32) -> String {
    name("radio", time, number) + ".yml"
}

/// Such as `radio-20261227-101530`, in UTC. A second one in the same second ends
/// with `-2`.
fn name(start: &str, time: SystemTime, number: u32) -> String {
    let seconds = (time.duration_since(UNIX_EPOCH)).map_or(0, |since| since.as_secs());
    let (year, month, day) = date(seconds / DAY);
    let time = seconds % DAY;
    let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
    let again = match number {
        1 => String::new(),
        _ => format!("-{number}"),
    };
    format!("{start}-{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}{again}")
}

fn parse_file_name(name: &str) -> Option<(SystemTime, u32)> {
    parse_name("radio-", name.strip_suffix(".yml")?)
}

fn parse_name(start: &str, name: &str) -> Option<(SystemTime, u32)> {
    let mut parts = name.strip_prefix(start)?.split('-');
    let mut digits = |count: usize| {
        let part = parts.next()?;
        let is_good = part.len() == count && part.bytes().all(|b| b.is_ascii_digit());
        part.parse::<u64>().ok().filter(|_| is_good)
    };
    let (date, time) = (digits(8)?, digits(6)?);
    let number = match parts.next() {
        Some(number) => number.parse().ok()?,
        None => 1,
    };
    // Anything more is a name that a person gave it.
    if parts.next().is_some() {
        return None;
    }
    let days = days_until(date / 10_000, date / 100 % 100, date % 100)?;
    let seconds = days * DAY + time / 10_000 * 3600 + time / 100 % 100 * 60 + time % 100;
    Some((UNIX_EPOCH + Duration::from_secs(seconds), number))
}

fn is_leap(year: u64) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

fn days_in(year: u64, month: u64) -> u64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn days_in_year(year: u64) -> u64 {
    if is_leap(year) { 366 } else { 365 }
}

/// The year, month and day this many days after the start of 1970.
fn date(mut days: u64) -> (u64, u64, u64) {
    let (mut year, mut month) = (1970, 1);
    while days >= days_in_year(year) {
        days -= days_in_year(year);
        year += 1;
    }
    while days >= days_in(year, month) {
        days -= days_in(year, month);
        month += 1;
    }
    (year, month, days + 1)
}

fn days_until(year: u64, month: u64, day: u64) -> Option<u64> {
    let is_date =
        year >= 1970 && (1..=12).contains(&month) && (1..=days_in(year, month)).contains(&day);
    is_date.then(|| {
        let years: u64 = (1970..year).map(days_in_year).sum();
        let months: u64 = (1..month).map(|month| days_in(year, month)).sum();
        years + months + day - 1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_the_time() {
        for (seconds, name) in [
            (0, "radio-19700101-000000.yml"),
            (951_827_696, "radio-20000229-123456.yml"),
            (1_798_366_530, "radio-20261227-101530.yml"),
            (1_798_761_599, "radio-20261231-235959.yml"),
        ] {
            let time = UNIX_EPOCH + Duration::from_secs(seconds);
            assert_eq!(file_name(time, 1), name);
            assert_eq!(parse_file_name(name), Some((time, 1)));
        }
        let second = parse_file_name("radio-19700101-000001-2.yml");
        assert_eq!(second, Some((UNIX_EPOCH + Duration::from_secs(1), 2)));
        for other in [
            "radio.yml",
            "radio-20260230-000000.yml",
            "radio-2026-000000.yml",
            "radio-20260101-000000-2-good.yml",
        ] {
            assert_eq!(parse_file_name(other), None, "{other}");
        }
    }

    #[test]
    fn keeps_the_latest_ones() {
        let folder = std::env::temp_dir().join(format!("txw-{}-backups", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let backups = RadioBackups::new(&folder);
        assert_eq!(backups.all().unwrap(), []);
        let time = |n: u64| UNIX_EPOCH + Duration::from_secs(1_800_000_000 + n / 2);
        for n in 0..30 {
            let kept = backups.keep(n.to_string().as_bytes(), time(n)).unwrap();
            // The same again makes no other copy.
            let again = backups.keep(n.to_string().as_bytes(), time(40)).unwrap();
            assert_eq!(again, kept);
            backups.remove_oldest(&kept);
        }
        let all = backups.all().unwrap();
        assert_eq!(all.len(), MOST_BACKUPS);
        assert_eq!(fs::read(&all[0].path).unwrap(), b"29");
        assert_eq!(fs::read(&all[19].path).unwrap(), b"10");
        assert_eq!(all[0].made_at, time(29));

        // Copies of models are apart from these, also those of the same second.
        let model = |bytes: &[u8]| Replacement {
            path: "MODELS/model1.yml".into(),
            bytes: Vec::new(),
            expected: Some(bytes.to_vec()),
        };
        backups.keep_models(&[], time(0)).unwrap();
        backups.keep_models(&[model(b"a")], time(0)).unwrap();
        backups.keep_models(&[model(b"b")], time(1)).unwrap();
        for (name, bytes) in [
            ("models-20270115-080000", b"a"),
            ("models-20270115-080000-2", b"b"),
        ] {
            let copy = folder.join(name).join("model1.yml");
            assert_eq!(fs::read(copy).unwrap(), bytes, "{name}");
        }
        assert_eq!(backups.all().unwrap(), all);

        // With the clock set back, the new copies stay all the same.
        for n in 0..5 {
            let time = UNIX_EPOCH + Duration::from_secs(n);
            let kept = backups.keep(format!("early {n}").as_bytes(), time);
            backups.remove_oldest(&kept.unwrap());
        }
        let all = backups.all().unwrap();
        let texts = all.iter().map(|backup| fs::read(&backup.path).unwrap());
        let expected = (15..30).rev().map(|n| n.to_string());
        let early = (0..5).rev().map(|n| format!("early {n}"));
        let expected: Vec<_> = expected.chain(early).map(String::into_bytes).collect();
        assert_eq!(texts.collect::<Vec<_>>(), expected);
        fs::remove_dir_all(&folder).unwrap();
    }
}
