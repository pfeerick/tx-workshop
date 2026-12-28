// SPDX-License-Identifier: GPL-3.0-or-later

//! The logs on a card.

use std::cmp::Reverse;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use jiff::civil::{Date, DateTime, Time};

use crate::error::{Error, Result};
use crate::field;
use crate::heading::Heading;
use crate::lines::time_of;

const FOLDER: &str = "LOGS";
/// More than the longest line of headings, and than a few lines at the end.
const PIECE: u64 = 16 * 1024;

/// A log on a card, by what its name says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogFile {
    pub path: PathBuf,
    /// The model's name. The radio writes `_` for signs that a file can't have in
    /// its name, and its own name for a model without one.
    pub model: String,
    /// The day it was started. `None` for radios without a clock.
    pub date: Option<Date>,
    /// `None` also if the radio keeps one log a day.
    pub time: Option<Time>,
    pub bytes: u64,
}

/// The first and last time in a log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    pub first: DateTime,
    pub last: DateTime,
}

impl LogFile {
    /// All logs on a card, with the newest first. A card without a folder for
    /// them has none.
    pub fn list(card: &Path) -> Result<Vec<LogFile>> {
        let failed = |path: &Path| {
            let path = path.to_owned();
            move |source| Error::Read { path, source }
        };
        // Capital and small letters are the same on a card.
        let mut files = Vec::new();
        for folder in fs::read_dir(card).map_err(failed(card))? {
            let folder = folder.map_err(failed(card))?;
            let is_ours = folder.file_name().eq_ignore_ascii_case(FOLDER);
            if !is_ours || !folder.path().is_dir() {
                continue;
            }
            let folder = folder.path();
            for file in fs::read_dir(&folder).map_err(failed(&folder))? {
                let file = file.map_err(failed(&folder))?;
                // Unlike `DirEntry::metadata`, this follows links. One that leads
                // nowhere is no log.
                match fs::metadata(file.path()) {
                    Ok(details) if details.is_file() => {
                        files.extend(LogFile::named(file.path(), details.len()));
                    }
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        return Err(failed(&file.path())(error));
                    }
                    _ => {}
                }
            }
        }
        files.sort_by_key(|file| {
            let start = Reverse((file.date, file.time));
            (start, file.model.to_lowercase(), file.path.clone())
        });
        Ok(files)
    }

    /// `None` if the name isn't one of a log.
    fn named(path: PathBuf, bytes: u64) -> Option<LogFile> {
        let is_csv = path.extension()?.eq_ignore_ascii_case("csv");
        let name = path.file_stem()?.to_string_lossy().into_owned();
        // A Mac leaves such files beside its own on a card.
        if !is_csv || name.starts_with("._") {
            return None;
        }
        // Cuts off a dash and as many characters as the date or time has.
        let cut = |name: &str, length: usize| {
            let at = name.len().checked_sub(length + 1)?;
            let (start, end) = (name.get(..at)?, name.get(at..)?);
            Some((start.to_owned(), end.strip_prefix('-')?.to_owned()))
        };
        let dated = |name: &str| {
            let (model, date) = cut(name, 10)?;
            Some((model, field::date(&date)?))
        };
        let timed = || {
            let (rest, time) = cut(&name, 6)?;
            let time = field::whole(&time)?;
            let part = |divider: i32| i8::try_from(time / divider % 100).ok();
            let time = Time::new(part(10_000)?, part(100)?, part(1)?, 0).ok()?;
            let (model, date) = dated(&rest)?;
            Some((model, Some(date), Some(time)))
        };
        let (model, date, time) = timed()
            .or_else(|| dated(&name).map(|(model, date)| (model, Some(date), None)))
            .unwrap_or((name.clone(), None, None));
        Some(LogFile {
            path,
            model,
            date,
            time,
            bytes,
        })
    }

    /// Looks up the first and last time without reading the whole file, to show
    /// in a list how long each log is. `None` if it has no lines with a date.
    pub fn times(&self) -> Result<Option<Times>> {
        let failed = |source| Error::Read {
            path: self.path.clone(),
            source,
        };
        times(&self.path).map_err(failed)
    }
}

fn times(path: &Path) -> io::Result<Option<Times>> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut piece = |from: u64| {
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.by_ref().take(PIECE).read_to_end(&mut bytes)?;
        Ok::<_, io::Error>(String::from_utf8_lossy(&bytes).into_owned())
    };
    let start = piece(0)?;
    let end = piece(length.saturating_sub(PIECE))?;
    let mut lines = start.trim_start_matches('\u{feff}').lines();
    let heading = lines.next().and_then(Heading::parse);
    let Some(heading) = heading.filter(|heading| heading.telemetry_start == 2) else {
        return Ok(None);
    };
    let time = |line: &str| time_of(line, &heading);
    let first = lines.find_map(time);
    let last = end.lines().rev().find_map(time);
    Ok(first.zip(last).map(|(first, last)| Times { first, last }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_names_of_logs() {
        let named = |name: &str| {
            let file = LogFile::named(PathBuf::from(name), 0)?;
            let date = file.date.map(|date| date.to_string());
            let time = file.time.map(|time| time.to_string());
            Some((
                file.model,
                date.unwrap_or_default(),
                time.unwrap_or_default(),
            ))
        };
        let log = |model: &str, date: &str, time: &str| {
            Some((model.to_owned(), date.to_owned(), time.to_owned()))
        };
        let expected = log("Ventus-3", "2026-12-28", "05:55:11");
        assert_eq!(named("Ventus-3-2026-12-28-055511.csv"), expected);
        assert_eq!(
            named("Ünï 日本-2026-12-28.CSV"),
            log("Ünï 日本", "2026-12-28", "")
        );
        // A radio without a clock.
        assert_eq!(named("Car.csv"), log("Car", "", ""));
        assert_eq!(named("X-2026-13-28.csv"), log("X-2026-13-28", "", ""));
        assert_eq!(
            named("X-2026-12-28-256011.csv"),
            log("X-2026-12-28-256011", "", "")
        );
        assert_eq!(named("日本日本日.csv"), log("日本日本日", "", ""));
        for other in ["readme.txt", "._X-2026-12-28.csv", "csv"] {
            assert_eq!(named(other), None);
        }
    }
}
