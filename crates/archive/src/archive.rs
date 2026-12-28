// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;
use std::time::SystemTime;

use jiff::Timestamp;
use jiff::civil;
use jiff::tz::TimeZone;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{Result, bad};
use crate::path::{CardPath, key};

/// The most that a zip can have, to stop at if it is rubbish or a trap. It should
/// be far above what a real one has.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub files: usize,
    /// Bytes in one unpacked file.
    pub file: u64,
    /// Bytes in all unpacked files.
    pub total: u64,
}

/// The most names in a path. Cards have fewer than ten folders inside each other.
/// Without an end, a small zip could make hundreds of thousands of folders.
const DEEPEST: usize = 20;

/// A zip with files for a card. All of it is in memory, so its file can be
/// replaced or removed meanwhile. A copy shares the memory.
#[derive(Clone, Debug)]
pub struct Archive {
    zip: ZipArchive<Cursor<Arc<[u8]>>>,
    files: Vec<ArchiveFile>,
}

/// One file in a zip. Nothing was unpacked to know this much.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveFile {
    pub path: CardPath,
    pub size: u64,
    pub crc: u32,
    /// The date that the zip gives it.
    pub changed: Option<SystemTime>,
    /// Its place in the zip.
    index: usize,
}

/// A file to put in a zip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFile {
    pub path: CardPath,
    pub contents: Vec<u8>,
    pub changed: SystemTime,
}

impl Archive {
    /// Looks through a zip. Refuses all of it if any name could lead out of the
    /// card or can't be stored on one.
    pub fn read(bytes: impl Into<Arc<[u8]>>, limits: &Limits) -> Result<Archive> {
        let mut zip = ZipArchive::new(Cursor::new(bytes.into())).map_err(bad)?;
        if zip.len() > limits.files {
            return Err(bad("it has too many files"));
        }
        if zip.has_duplicate_names() {
            // Programs disagree on which one counts.
            return Err(bad("it has two files with the same name"));
        }
        let mut files = Vec::new();
        let mut total = 0_u64;
        let mut taken = HashSet::new();
        let mut folders = HashMap::new();
        for index in 0..zip.len() {
            let entry = zip.by_index(index).map_err(bad)?;
            let name = entry.name().map_err(bad)?;
            if is_left_by_a_system(&name) {
                continue;
            }
            let without_slash = name.strip_suffix('/').filter(|_| entry.is_dir());
            let path = CardPath::parse(without_slash.unwrap_or(&name))
                .ok_or_else(|| bad(format!("a card can't have a file named {name:?}")))?;
            if path.names().count() > DEEPEST {
                return Err(bad("it has too many folders inside each other"));
            }
            if entry.is_dir() {
                continue;
            }
            if !entry.is_file() {
                return Err(bad(format!("{path} isn't an ordinary file")));
            }
            let size = entry.size();
            total = total.saturating_add(size);
            if size > limits.file || total > limits.total {
                return Err(bad("it is too large"));
            }
            if !taken.insert(path.key()) {
                return Err(bad(format!("it has two files named {path}")));
            }
            for (end, _) in path.as_str().match_indices('/') {
                folders.insert(key(&path.as_str()[..end]), path.clone());
            }
            files.push(ArchiveFile {
                size,
                crc: entry.crc32(),
                changed: entry.last_modified().and_then(local_time),
                index,
                path,
            });
        }
        if let Some((_, inside)) = folders.iter().find(|(folder, _)| taken.contains(*folder)) {
            return Err(bad(format!("{inside} is inside another file")));
        }
        if files.is_empty() {
            return Err(bad("it is empty"));
        }
        Ok(Archive { zip, files })
    }

    pub fn files(&self) -> &[ArchiveFile] {
        &self.files
    }

    /// Unpacks one of [`files`](Self::files), and checks it.
    pub fn contents(&self, file: &ArchiveFile) -> Result<Vec<u8>> {
        let mut zip = self.zip.clone();
        let entry = zip.by_index(file.index).map_err(bad)?;
        let mut bytes = Vec::with_capacity(file.size as usize);
        // A zip can hold more than it says.
        let read = entry.take(file.size + 1).read_to_end(&mut bytes);
        if read.is_err() || bytes.len() as u64 != file.size || crc32fast::hash(&bytes) != file.crc {
            return Err(bad(format!("{} is damaged", file.path)));
        }
        Ok(bytes)
    }

    /// Unpacks everything once, to find out if the zip is damaged.
    pub fn check(&self) -> Result<()> {
        (self.files.iter()).try_for_each(|file| self.contents(file).map(drop))
    }

    /// Makes a zip of these files, in this order.
    pub fn write<'a>(files: impl IntoIterator<Item = &'a NewFile>) -> Result<Vec<u8>> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for file in files {
            let options = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .last_modified_time(zip_time(file.changed).unwrap_or_default())
                .unix_permissions(0o644);
            writer
                .start_file(file.path.as_str(), options)
                .map_err(bad)?;
            writer.write_all(&file.contents).map_err(bad)?;
        }
        Ok(writer.finish().map_err(bad)?.into_inner())
    }
}

/// A zip and a card both have local dates without a time zone. This gives a time
/// with which the card gets the same date as the zip, or one that is some hours
/// off, because systems convert dates on cards in different ways.
fn local_time(date: zip::DateTime) -> Option<SystemTime> {
    let date = civil::DateTime::new(
        date.year().try_into().ok()?,
        date.month().try_into().ok()?,
        date.day().try_into().ok()?,
        date.hour().try_into().ok()?,
        date.minute().try_into().ok()?,
        date.second().try_into().ok()?,
        0,
    );
    let time = TimeZone::system().to_timestamp(date.ok()?).ok()?;
    time.try_into().ok()
}

/// The opposite. `None` for a date that a zip can't have, such as one before
/// 1980.
fn zip_time(time: SystemTime) -> Option<zip::DateTime> {
    let date = TimeZone::system().to_datetime(Timestamp::try_from(time).ok()?);
    zip::DateTime::from_date_and_time(
        date.year().try_into().ok()?,
        date.month().try_into().ok()?,
        date.day().try_into().ok()?,
        date.hour().try_into().ok()?,
        date.minute().try_into().ok()?,
        date.second().try_into().ok()?,
    )
    .ok()
}

/// Files that macOS and Windows add to folders. They don't belong on a card.
fn is_left_by_a_system(name: &str) -> bool {
    name.split('/').any(|name| {
        matches!(name, "__MACOSX" | ".DS_Store" | "Thumbs.db") || name.starts_with("._")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        files: 5,
        file: 10_000,
        total: 20_000,
    };
    /// The date of every file in these zips. A zip counts seconds in twos.
    const DATE: civil::DateTime = civil::datetime(2026, 5, 4, 3, 2, 6, 0);

    /// Written by hand for this project. Names that end in a slash become
    /// folders.
    fn zip(files: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let date = zip::DateTime::from_date_and_time(2026, 5, 4, 3, 2, 6).unwrap();
        let options = SimpleFileOptions::default().last_modified_time(date);
        for (name, text) in files {
            if name.ends_with('/') {
                writer.add_directory(*name, options).unwrap();
            } else {
                writer.start_file(*name, options).unwrap();
                writer.write_all(text.as_bytes()).unwrap();
            }
        }
        writer.finish().unwrap().into_inner()
    }

    /// Changes a zip into one that a proper program wouldn't write.
    fn replace_everywhere(bytes: &mut [u8], old: &[u8], new: &[u8]) {
        assert_eq!(old.len(), new.len());
        let places: Vec<_> = (0..=bytes.len() - old.len())
            .filter(|place| bytes[*place..].starts_with(old))
            .collect();
        assert!(!places.is_empty());
        for place in places {
            bytes[place..place + new.len()].copy_from_slice(new);
        }
    }

    fn read(bytes: Vec<u8>) -> Result<Archive> {
        Archive::read(bytes, &LIMITS)
    }

    fn problem(bytes: Vec<u8>) -> String {
        match read(bytes).and_then(|archive| archive.check()) {
            Err(problem) => problem.to_string(),
            Ok(()) => panic!("it was fine"),
        }
    }

    #[test]
    fn reads_files_and_their_dates() {
        let bytes = zip(&[
            ("SCRIPTS/", ""),
            ("SCRIPTS/a.lua", "return 1"),
            ("notes.txt", "hello\n"),
            ("__MACOSX/SCRIPTS/._a.lua", "junk"),
        ]);
        let archive = read(bytes).unwrap();
        archive.check().unwrap();
        let files = archive.files();
        let paths: Vec<_> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["SCRIPTS/a.lua", "notes.txt"]);
        assert_eq!(archive.contents(&files[0]).unwrap(), b"return 1");
        let changed = Timestamp::try_from(files[0].changed.unwrap()).unwrap();
        assert_eq!(TimeZone::system().to_datetime(changed), DATE);
    }

    #[test]
    fn writes_what_it_reads() {
        let changed = TimeZone::system().to_timestamp(DATE).unwrap();
        let changed = SystemTime::try_from(changed).unwrap();
        let file = |path: &str, contents: &[u8]| NewFile {
            path: CardPath::parse(path).unwrap(),
            contents: contents.into(),
            changed,
        };
        let mut files = [
            file("RADIO/radio.yml", b"board: t15\r\n"),
            file("IMAGES/größe.png", &[0, 255, 13, 10]),
            file("MODELS/empty.yml", b""),
        ];
        // Zips start in 1980.
        files[2].changed = SystemTime::UNIX_EPOCH;
        let archive = read(Archive::write(&files).unwrap()).unwrap();
        assert_eq!(archive.files().len(), files.len());
        for (read, written) in archive.files().iter().zip(&files) {
            assert_eq!(read.path, written.path);
            assert_eq!(archive.contents(read).unwrap(), written.contents);
        }
        assert_eq!(archive.files()[0].changed, Some(files[0].changed));
        assert!(Archive::write(&[files[0].clone(), files[0].clone()]).is_err());
    }

    #[test]
    fn refuses_names_that_lead_elsewhere() {
        for evil in ["../ab", "/a/bc", "..\\ab", "c:/ab", "a/../"] {
            let mut bytes = zip(&[("aa/bb", "text"), ("good", "text")]);
            replace_everywhere(&mut bytes, b"aa/bb", evil.as_bytes());
            assert!(problem(bytes).contains("can't have a file"), "{evil}");
        }
    }

    #[test]
    fn refuses_files_that_are_in_each_others_way() {
        let twice = zip(&[("Themes/a.yml", ""), ("THEMES/A.YML", "")]);
        assert!(problem(twice).contains("two files"));
        let mut twice = zip(&[("model1.yml", "one"), ("model2.yml", "two")]);
        replace_everywhere(&mut twice, b"model2.yml", b"model1.yml");
        assert!(problem(twice).contains("two files"));
        let inside = zip(&[("sounds", "a file"), ("SOUNDS/en/a.wav", "")]);
        assert!(problem(inside).contains("inside another file"));
    }

    #[test]
    fn refuses_links_and_damaged_or_empty_zips() {
        let mut link = zip(&[("a", "/etc/passwd")]);
        // In the zip's list, 3 stands for Unix, and then the high half of the
        // attributes is the mode.
        let list = link.windows(4).position(|four| four == b"PK\x01\x02");
        link[list.unwrap() + 5] = 3;
        link[list.unwrap() + 41] = 0o120000_u16.to_be_bytes()[0];
        assert!(problem(link).contains("ordinary"));

        let whole = zip(&[("a.txt", &"some text ".repeat(50))]);
        let mut damaged = whole.clone();
        damaged[45] ^= 0x55;
        assert!(problem(damaged).contains("damaged"));
        assert!(read(whole[..whole.len() - 30].to_vec()).is_err());
        assert!(read(b"<html>".to_vec()).is_err());
        assert!(problem(zip(&[])).contains("empty"));
    }

    #[test]
    fn refuses_more_than_the_limits() {
        let text = "a".repeat(5000);
        let mut bytes = zip(&[("a.txt", &text)]);
        replace_everywhere(&mut bytes, &5000_u32.to_le_bytes(), &50_u32.to_le_bytes());
        assert!(problem(bytes).contains("damaged"));

        let large = "a".repeat(10_001);
        assert!(problem(zip(&[("a.txt", &large)])).contains("too large"));
        let large = "a".repeat(9_000);
        let three = [("a", &*large), ("b", &*large), ("c", &*large)];
        assert!(problem(zip(&three)).contains("too large"));
        let six = ["a", "b", "c", "d", "e", "f"].map(|name| (name, ""));
        assert!(problem(zip(&six)).contains("too many"));
        read(zip(&six[1..])).unwrap();
        let deep = "a/".repeat(DEEPEST);
        assert!(problem(zip(&[(&(deep.clone() + "b/"), "")])).contains("folders"));
        assert!(problem(zip(&[(&(deep.clone() + "b"), "")])).contains("folders"));
        read(zip(&[(&(deep[2..].to_owned() + "b"), "")])).unwrap();
    }
}
