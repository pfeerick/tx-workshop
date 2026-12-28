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
    /// A folder that has to be there already, for example on another drive, and
    /// the card, which it can't be on.
    root: Option<(PathBuf, PathBuf)>,
    /// Folders that had this card's copies before, or that may have some.
    others: Vec<PathBuf>,
    keep: Keep,
}

/// Which copies stay. The latest one of each kind always does, except with
/// [`Nothing`](Keep::Nothing).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keep {
    /// The latest 20 of the radio's settings, and all of the models.
    #[default]
    Usual,
    /// Those that aren't older.
    Days(u32),
    Always,
    /// Copies are only there while the card's files change, in case that goes
    /// wrong. Those from before stay.
    Nothing,
}

/// What was copied before a change.
#[derive(Debug)]
pub(crate) struct Kept {
    settings: Option<PathBuf>,
    /// Those that weren't there before.
    new: Vec<PathBuf>,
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
            root: None,
            others: Vec::new(),
            keep: Keep::Usual,
        }
    }

    /// Makes no copies, and so changes nothing, unless this folder is there and
    /// isn't on the card itself.
    pub fn only_if_there(self, root: impl Into<PathBuf>, card: impl Into<PathBuf>) -> RadioBackups {
        RadioBackups {
            root: Some((root.into(), card.into())),
            ..self
        }
    }

    /// Also finds the copies in these folders. They stay as they are.
    pub fn also_in(self, others: impl IntoIterator<Item = PathBuf>) -> RadioBackups {
        let others = others.into_iter().filter(|other| *other != self.folder);
        RadioBackups {
            others: others.collect(),
            ..self
        }
    }

    pub fn keeping(self, keep: Keep) -> RadioBackups {
        RadioBackups { keep, ..self }
    }

    pub fn keeps(&self) -> Keep {
        self.keep
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The latest one first.
    pub fn all(&self) -> Result<Vec<RadioBackup>, Error> {
        let found = self.find_everywhere(parse_file_name)?.into_iter();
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
        let mut found = self.find_everywhere(parse_models_name)?;
        found.retain(|(_, path)| path.is_dir());
        Ok(found)
    }

    /// Those that this makes and removes.
    fn own(&self, parse: Parse) -> Result<Vec<(SystemTime, PathBuf)>, Error> {
        Ok(sorted(find(&self.folder, parse)?))
    }

    /// Fails only if there is nothing that can be read.
    fn find_everywhere(&self, parse: Parse) -> Result<Vec<(SystemTime, PathBuf)>, Error> {
        let own = find(&self.folder, parse);
        let others = self.others.iter().map(|folder| find(folder, parse));
        let mut found: Vec<_> = others.filter_map(Result::ok).flatten().collect();
        match own {
            Ok(own) => found.extend(own),
            Err(error) if found.is_empty() => return Err(error),
            Err(_) => {}
        }
        Ok(sorted(found))
    }

    /// Whether the folder for new copies can be used.
    pub fn check(&self) -> Result<(), Error> {
        let Some((root, card)) = self.root.as_ref().filter(|_| self.keep != Keep::Nothing) else {
            return Ok(());
        };
        if !root.is_dir() {
            return Err(Error::NoBackupFolder(root.clone()));
        }
        let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        match real(root).starts_with(real(card)) {
            true => Err(Error::BackupsOnCard(root.clone())),
            false => Ok(()),
        }
    }

    /// Keeps a copy of the settings and of each model file as they are, before they
    /// are replaced.
    pub(crate) fn before(
        &self,
        settings: Option<&[u8]>,
        models: &[Replacement],
        now: SystemTime,
    ) -> Result<Kept, Error> {
        let mut kept = Kept {
            settings: None,
            new: Vec::new(),
        };
        kept.new.extend(self.keep_models(models, now)?);
        if let Some(bytes) = settings {
            let (path, is_new) = self.keep_settings(bytes, now)?;
            if is_new {
                kept.new.push(path.clone());
            }
            kept.settings = Some(path);
        }
        Ok(kept)
    }

    /// Keeps a copy, unless the latest one is the same. Returns the one that has
    /// it. [`RadioFile`](crate::RadioFile) does this by itself. Call
    /// [`remove_old`](Self::remove_old) once the card has its new file.
    pub fn keep(&self, bytes: &[u8], now: SystemTime) -> Result<RadioCopy, Error> {
        self.before(Some(bytes), &[], now).map(RadioCopy)
    }

    fn keep_settings(&self, bytes: &[u8], now: SystemTime) -> Result<(PathBuf, bool), Error> {
        self.check()?;
        fs::create_dir_all(&self.folder).map_err(|e| Error::io(&self.folder, e))?;
        if let Some((_, latest)) = self.own(parse_file_name)?.into_iter().next()
            && fs::read(&latest).is_ok_and(|other| other == bytes)
        {
            return Ok((latest, false));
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
        Ok((path, true))
    }

    /// Keeps a copy of each model file as it is, in a new folder such as
    /// `models-20261227-101530`, and returns that. Leaves out what has a copy
    /// already that stays, and what has nothing in it.
    /// [`Card::restore_models`](crate::Card::restore_models) puts them back.
    fn keep_models(
        &self,
        files: &[Replacement],
        now: SystemTime,
    ) -> Result<Option<PathBuf>, Error> {
        if files.is_empty() {
            return Ok(None);
        }
        self.check()?;
        let mut copies = self.own(parse_models_name)?;
        copies.retain(|(made_at, _)| !self.is_old(*made_at, now));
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
            return Ok(None);
        }
        let mut numbers = (1..).map(|number| self.folder.join(name("models", now, number)));
        let folder = numbers.find(|folder| !folder.exists()).unwrap_or_default();
        fs::create_dir_all(&folder).map_err(|e| Error::io(&folder, e))?;
        for file in files {
            if let (Some(name), Some(bytes)) = (file.path.file_name(), &file.expected) {
                write(&folder.join(name), bytes)?;
            }
        }
        Ok(Some(folder))
    }

    fn is_old(&self, made_at: SystemTime, now: SystemTime) -> bool {
        let Keep::Days(days) = self.keep else {
            return false;
        };
        let age = now.duration_since(made_at).unwrap_or_default();
        age > Duration::from_secs(u64::from(days) * DAY)
    }

    /// Removes the copies that needn't stay. Do this only once the card has its new
    /// file, as that can come from one of them.
    pub fn remove_old(&self, copy: &RadioCopy, now: SystemTime) {
        self.after(&copy.0, now);
    }

    pub(crate) fn after(&self, kept: &Kept, now: SystemTime) {
        // Too many is no reason to stop, so nothing here fails.
        let remove = |path: &Path| {
            let _ = match path.is_dir() {
                true => fs::remove_dir_all(path),
                false => fs::remove_file(path),
            };
        };
        if self.keep == Keep::Nothing {
            kept.new.iter().for_each(|path| remove(path));
            return;
        }
        let mut settings = self.own(parse_file_name).unwrap_or_default();
        // The one of now was made last, so those with a later time are from before
        // the computer's clock was set back.
        let is_kept = |(_, path): &(SystemTime, PathBuf)| kept.settings.as_ref() == Some(path);
        let place = settings.iter().position(is_kept);
        settings.rotate_left(place.unwrap_or(0));
        let old_settings = settings.into_iter().enumerate();
        let old_settings = old_settings.filter(|(place, (made_at, _))| match self.keep {
            // Without one of now, none became too many.
            Keep::Usual => kept.settings.is_some() && *place >= MOST_BACKUPS,
            _ => *place > 0 && self.is_old(*made_at, now),
        });
        let models = self.own(parse_models_name).unwrap_or_default().into_iter();
        let old_models = models.skip(1).filter(|(made_at, path)| {
            self.is_old(*made_at, now) && !kept.new.contains(path) && path.is_dir()
        });
        let old_settings = old_settings.map(|(_, (_, path))| path);
        for path in old_settings.chain(old_models.map(|(_, path)| path)) {
            remove(&path);
        }
    }
}

/// A copy of the settings from before a change.
#[derive(Debug)]
pub struct RadioCopy(Kept);

/// Reads the time and the number in a name.
type Parse = fn(&str) -> Option<(SystemTime, u32)>;
type Found = (SystemTime, u32, PathBuf);

/// What has a name with a time in it.
fn find(folder: &Path, parse: Parse) -> Result<Vec<Found>, Error> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io(folder, e)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| Error::io(folder, e))?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        if let Some((made_at, number)) = name.and_then(parse) {
            found.push((made_at, number, path));
        }
    }
    Ok(found)
}

/// The latest one first.
fn sorted(mut found: Vec<Found>) -> Vec<(SystemTime, PathBuf)> {
    found.sort_by_key(|(made_at, number, _)| std::cmp::Reverse((*made_at, *number)));
    let found = found.into_iter();
    found.map(|(made_at, _, path)| (made_at, path)).collect()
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

fn parse_models_name(name: &str) -> Option<(SystemTime, u32)> {
    parse_name("models-", name)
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
            assert_eq!(again.0.settings, kept.0.settings);
            assert!(again.0.new.is_empty());
            backups.remove_old(&kept, time(n));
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
            backups.remove_old(&kept.unwrap(), time);
        }
        let all = backups.all().unwrap();
        let texts = all.iter().map(|backup| fs::read(&backup.path).unwrap());
        let expected = (15..30).rev().map(|n| n.to_string());
        let early = (0..5).rev().map(|n| format!("early {n}"));
        let expected: Vec<_> = expected.chain(early).map(String::into_bytes).collect();
        assert_eq!(texts.collect::<Vec<_>>(), expected);
        fs::remove_dir_all(&folder).unwrap();
    }

    fn own_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("txw-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    fn day(n: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000 + n * DAY)
    }

    fn model(name: &str, bytes: &[u8]) -> Replacement {
        Replacement {
            path: Path::new("MODELS").join(name),
            bytes: Vec::new(),
            expected: Some(bytes.to_vec()),
        }
    }

    fn texts(backups: &RadioBackups) -> Vec<String> {
        let all = backups.all().unwrap().into_iter();
        all.map(|backup| fs::read_to_string(backup.path).unwrap())
            .collect()
    }

    #[test]
    fn removes_what_is_too_old() {
        let folder = own_folder("days");
        let always = RadioBackups::new(&folder).keeping(Keep::Always);
        for n in 0..30 {
            let models = [model("model1.yml", format!("model {n}").as_bytes())];
            let kept = always.before(Some(format!("{n}").as_bytes()), &models, day(n));
            always.after(&kept.unwrap(), day(n));
        }
        assert_eq!(texts(&always).len(), 30);
        assert_eq!(always.model_folders().unwrap().len(), 30);

        // An old copy of a model doesn't stay, so it gets another one.
        let days = always.clone().keeping(Keep::Days(10));
        let models = [model("model1.yml", b"model 3"), model("model2.yml", b"")];
        let kept = days.before(Some(b"30"), &models, day(30)).unwrap();
        assert_eq!(kept.new.len(), 2);
        days.after(&kept, day(30));
        assert_eq!(texts(&days).len(), 11);
        assert_eq!(days.model_folders().unwrap().len(), 11);
        let latest = &days.model_folders().unwrap()[0].1;
        assert_eq!(fs::read(latest.join("model1.yml")).unwrap(), b"model 3");

        // The latest ones stay, however old they are.
        let kept = days.before(None, &[], day(900)).unwrap();
        days.after(&kept, day(900));
        assert_eq!(texts(&days), ["30"]);
        assert_eq!(days.model_folders().unwrap().len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn copies_only_for_the_change() {
        let folder = own_folder("off");
        let on = RadioBackups::new(&folder);
        on.keep(b"before", day(0)).unwrap();
        let off = on.clone().keeping(Keep::Nothing);
        for text in ["other", "before"] {
            let models = [model("model1.yml", b"a")];
            let kept = off.before(Some(text.as_bytes()), &models, day(1)).unwrap();
            assert!(texts(&off).contains(&text.to_owned()));
            assert_eq!(off.model_folders().unwrap().len(), 1);
            off.after(&kept, day(1));
            // What was there before stays.
            assert_eq!(texts(&off), ["before"]);
            assert!(!off.has_models());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_copies_in_other_folders() {
        let place = own_folder("places");
        let old = RadioBackups::new(place.join("old/card"));
        old.keep(b"old", day(0)).unwrap();
        old.keep_models(&[model("model1.yml", b"a")], day(0))
            .unwrap();
        let drive = place.join("drive");
        let new = RadioBackups::new(drive.join("card"))
            .only_if_there(&drive, place.join("the card"))
            .also_in([
                place.join("old/card"),
                place.join("gone"),
                drive.join("card"),
            ])
            .keeping(Keep::Days(1));
        assert_eq!(texts(&new), ["old"]);
        assert!(new.has_models());

        // It doesn't make the drive's folder, so there is no copy.
        for result in [
            new.before(Some(b"new"), &[], day(9)),
            new.before(None, &[model("model1.yml", b"a")], day(9)),
        ] {
            assert!(matches!(result, Err(Error::NoBackupFolder(at)) if at == drive));
        }
        assert!(!drive.exists());

        fs::create_dir(&drive).unwrap();
        let kept = new.keep(b"new", day(9)).unwrap();
        new.remove_old(&kept, day(9));
        // Only its own folder has copies that it removes.
        assert_eq!(texts(&new), ["new", "old"]);
        let on_card = new.only_if_there(&drive, &place).check();
        assert!(matches!(on_card, Err(Error::BackupsOnCard(_))));
        fs::remove_dir_all(place).unwrap();
    }
}
