// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

use serde::{Deserialize, Serialize};

/// The most that a card's file system stores in one name, and in a whole path.
const LONGEST: usize = 255;

/// The place of a file on a card, such as `SCRIPTS/TOOLS/readme.txt`. It can't
/// lead out of the card, and all systems and radios can store its names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CardPath(String);

impl CardPath {
    /// Takes a path with `/` between the names, or returns `None` if it isn't
    /// safe.
    pub fn parse(path: &str) -> Option<CardPath> {
        let is_safe = path.len() <= LONGEST && path.split('/').all(is_safe_name);
        is_safe.then(|| CardPath(path.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The folder that it is in, or `None` at the top of the card.
    pub(crate) fn folder(&self) -> Option<&str> {
        Some(self.0.rsplit_once('/')?.0)
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// The same for paths that are one file on a card, where capital and small
    /// letters are the same.
    pub(crate) fn key(&self) -> String {
        key(&self.0)
    }
}

impl TryFrom<String> for CardPath {
    type Error = String;

    fn try_from(path: String) -> Result<CardPath, String> {
        CardPath::parse(&path).ok_or_else(|| format!("{path:?} isn't a place on a card"))
    }
}

impl From<CardPath> for String {
    fn from(path: CardPath) -> String {
        path.0
    }
}

impl fmt::Display for CardPath {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) fn key(path: &str) -> String {
    path.to_lowercase()
}

fn is_safe_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let is_device = ["con", "prn", "aux", "nul"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || (stem.len() == 4
            && stem.is_char_boundary(3)
            && ["com", "lpt"]
                .iter()
                .any(|device| stem[..3].eq_ignore_ascii_case(device))
            && stem.ends_with(|digit: char| digit.is_ascii_digit()));
    // Windows leaves out dots and spaces at the end, which also covers `..`.
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(|c: char| c.is_control() || r#"\:*?"<>|"#.contains(c))
        && !is_device
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_paths_inside_the_card() {
        for good in [
            "edgetx.sdcard.version",
            "TEMPLATES/3.SoarETX/F3K RE.txt",
            "SOUNDS/de/SYSTEM/größe.wav",
            "SCRIPTS/console.lua",
            "a/.hidden",
            "COM/com10.txt",
        ] {
            assert!(CardPath::parse(good).is_some(), "{good}");
        }
        let long = "x/".repeat(130);
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a/./x",
            "a//x",
            "a/",
            "C:/x",
            "C:x",
            r"a\..\x",
            r"\\server\x",
            "a/nul",
            "AUX.txt",
            "com1.lua",
            "a./x",
            "a /x",
            "a\0b",
            "a\nb",
            "what?",
            &long,
        ] {
            assert_eq!(CardPath::parse(bad), None, "{bad:?}");
        }
    }
}
