// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::io::{Cursor, Read};
use std::sync::Arc;
use std::time::SystemTime;

use jiff::civil;
use jiff::tz::TimeZone;
use zip::ZipArchive;

use crate::error::{Error, Result};
use crate::lookup::Contents;
use crate::path::{CardPath, key};

/// Far above what a real pack has, to stop at if a file is rubbish.
const MOST_FILES: usize = 20_000;
const LARGEST_FILE: u64 = 64 * 1024 * 1024;
const LARGEST_PACK: u64 = 1024 * 1024 * 1024;

/// The file at the top of a card with the version of its contents. Only people
/// and programs read it. The radio doesn't.
pub(crate) const VERSION_FILE: &str = "edgetx.sdcard.version";

/// A zip with files to put at the top of a card. All of it is in memory, so its
/// file can be replaced or removed meanwhile. A copy shares the memory.
#[derive(Clone, Debug)]
pub struct Pack {
    archive: ZipArchive<Cursor<Arc<[u8]>>>,
    files: Vec<PackFile>,
}

/// One file of a pack. Nothing was unpacked to know this much.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackFile {
    pub path: CardPath,
    pub size: u64,
    pub(crate) crc: u32,
    /// The date that the zip gives it, for a radio that compares the dates of a
    /// script and its compiled copy.
    pub(crate) changed: Option<SystemTime>,
    /// Its place in the zip.
    index: usize,
}

impl PackFile {
    pub(crate) fn contents(&self) -> Contents {
        Contents {
            size: self.size,
            crc: self.crc,
        }
    }
}

impl Pack {
    /// Looks through a zip. Refuses all of it if any name could lead out of the
    /// card or can't be stored on one.
    pub fn read(bytes: impl Into<Arc<[u8]>>) -> Result<Pack> {
        let mut archive = ZipArchive::new(Cursor::new(bytes.into())).map_err(bad)?;
        if archive.len() > MOST_FILES {
            return Err(bad("it has too many files"));
        }
        let mut files = Vec::new();
        let mut total = 0_u64;
        let mut taken = HashSet::new();
        let mut folders = HashMap::new();
        for index in 0..archive.len() {
            let entry = archive.by_index(index).map_err(bad)?;
            let name = entry.name().map_err(bad)?;
            if is_left_by_a_system(&name) {
                continue;
            }
            let without_slash = name.strip_suffix('/').filter(|_| entry.is_dir());
            let path = CardPath::parse(without_slash.unwrap_or(&name))
                .ok_or_else(|| bad(format!("a card can't have a file named {name:?}")))?;
            if entry.is_dir() {
                continue;
            }
            if !entry.is_file() {
                return Err(bad(format!("{path} isn't an ordinary file")));
            }
            let size = entry.size();
            total = total.saturating_add(size);
            if size > LARGEST_FILE || total > LARGEST_PACK {
                return Err(bad("it is too large"));
            }
            if !taken.insert(path.key()) {
                return Err(bad(format!("it has two files named {path}")));
            }
            for (end, _) in path.as_str().match_indices('/') {
                folders.insert(key(&path.as_str()[..end]), path.clone());
            }
            files.push(PackFile {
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
        Ok(Pack { archive, files })
    }

    pub fn files(&self) -> &[PackFile] {
        &self.files
    }

    /// Unpacks one of [`files`](Self::files), and checks it.
    pub fn contents(&self, file: &PackFile) -> Result<Vec<u8>> {
        let damaged = || bad(format!("{} is damaged", file.path));
        let mut archive = self.archive.clone();
        let entry = archive.by_index(file.index).map_err(bad)?;
        let mut bytes = Vec::with_capacity(file.size as usize);
        // A zip can hold more than it says.
        let read = entry.take(file.size + 1).read_to_end(&mut bytes);
        if read.is_err() || bytes.len() as u64 != file.size || crc32fast::hash(&bytes) != file.crc {
            return Err(damaged());
        }
        Ok(bytes)
    }

    /// Unpacks everything once, to find out if the zip is damaged.
    pub fn check(&self) -> Result<()> {
        (self.files.iter()).try_for_each(|file| self.contents(file).map(drop))
    }

    /// The version that a card pack gives itself, such as `2.12.3`.
    pub fn version(&self) -> Option<String> {
        let file = (self.files.iter()).find(|file| file.path.key() == VERSION_FILE)?;
        version_in(&self.contents(file).ok()?)
    }
}

/// Reads the file with the version, on a card or in a pack.
pub(crate) fn version_in(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?.lines().next()?.trim();
    let is_sound = !text.is_empty() && text.len() <= 32 && !text.contains(char::is_control);
    is_sound.then(|| text.to_owned())
}

/// A zip and a card both have local dates without a time zone. This gives a time
/// with which the card gets the same date as the zip, or one that is some hours
/// off, because systems convert dates on cards in different ways. That does no
/// harm, because the compiled copy of a replaced script goes too.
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

/// Files that macOS and Windows add to folders. They don't belong on a card.
fn is_left_by_a_system(name: &str) -> bool {
    name.split('/').any(|name| {
        matches!(name, "__MACOSX" | ".DS_Store" | "Thumbs.db") || name.starts_with("._")
    })
}

fn bad(reason: impl Display) -> Error {
    Error::BadPack(reason.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_files::{replace_everywhere, zip};

    fn problem(bytes: Vec<u8>) -> String {
        match Pack::read(bytes).and_then(|pack| pack.check()) {
            Err(Error::BadPack(reason)) => reason,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reads_files_and_their_dates() {
        let bytes = zip(&[
            ("SCRIPTS/", ""),
            ("SCRIPTS/a.lua", "return 1"),
            ("edgetx.sdcard.version", "2.12.3\n"),
            ("__MACOSX/SCRIPTS/._a.lua", "junk"),
        ]);
        let pack = Pack::read(bytes).unwrap();
        pack.check().unwrap();
        let paths: Vec<_> = pack.files().iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["SCRIPTS/a.lua", "edgetx.sdcard.version"]);
        assert_eq!(pack.contents(&pack.files()[0]).unwrap(), b"return 1");
        assert_eq!(pack.version().as_deref(), Some("2.12.3"));
        let changed: jiff::Timestamp = pack.files()[0].changed.unwrap().try_into().unwrap();
        let changed = TimeZone::system().to_datetime(changed);
        assert_eq!(changed, crate::test_files::DATE);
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
        assert!(Pack::read(whole[..whole.len() - 30].to_vec()).is_err());
        assert!(Pack::read(b"<html>".to_vec()).is_err());
        assert!(problem(zip(&[])).contains("empty"));
    }

    #[test]
    fn refuses_a_file_that_is_larger_than_the_zip_says() {
        let text = "a".repeat(5000);
        let mut bytes = zip(&[("a.txt", &text)]);
        replace_everywhere(&mut bytes, &5000_u32.to_le_bytes(), &50_u32.to_le_bytes());
        assert!(problem(bytes).contains("damaged"));
        let mut bytes = zip(&[("a.txt", &text)]);
        let huge = 2_000_000_000_u32.to_le_bytes();
        replace_everywhere(&mut bytes, &5000_u32.to_le_bytes(), &huge);
        assert!(problem(bytes).contains("too large"));
    }
}
