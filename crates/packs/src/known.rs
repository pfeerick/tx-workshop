// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;

use tx_workshop_archive::{CardPath, key};

use crate::pack::Pack;

/// The files of every pack that the app has had, also of those that it no longer
/// has. A file on a card that is one of them is EdgeTX's own and unchanged, so
/// replacing it loses nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// In small letters, with the size and the checksum.
    files: BTreeSet<(String, u64, u32)>,
}

impl Known {
    pub fn add(&mut self, pack: &Pack) {
        let files = pack.files().iter();
        (self.files).extend(files.map(|file| (file.path.key(), file.size, file.crc)));
    }

    pub(crate) fn has(&self, path: &str, size: u64, crc: u32) -> bool {
        self.files.contains(&(key(path), size, crc))
    }

    /// The paths, in small letters. A path that had different contents comes
    /// more than once.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|(path, _, _)| path.as_str())
    }

    pub(crate) fn to_text(&self) -> String {
        (self.files.iter())
            .map(|(path, size, crc)| format!("{crc:08x} {size} {path}\n"))
            .collect()
    }

    /// Leaves out what it can't read. Those files are then only unknown.
    pub(crate) fn from_text(text: &str) -> Known {
        let read = |line: &str| {
            let (crc, rest) = line.split_once(' ')?;
            let (size, path) = rest.split_once(' ')?;
            let crc = u32::from_str_radix(crc, 16).ok()?;
            Some((CardPath::parse(path)?.key(), size.parse().ok()?, crc))
        };
        Known {
            files: text.lines().filter_map(read).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_files::zip;

    #[test]
    fn remembers_packs_in_a_file() {
        let mut known = Known::default();
        for text in ["one", "two"] {
            let pack = zip(&[("THEMES/My theme/theme.yml", text)]);
            known.add(&Pack::read(pack).unwrap());
        }
        let text = known.to_text();
        assert_eq!(text.lines().count(), 2);
        let read = Known::from_text(&format!("rubbish\n0 1 ../x\n{text}"));
        assert_eq!(read, known);
        let has = |text: &str| {
            let crc = crc32fast::hash(text.as_bytes());
            read.has("themes/MY THEME/theme.yml", text.len() as u64, crc)
        };
        assert!(has("one") && has("two") && !has("own"));
    }
}
