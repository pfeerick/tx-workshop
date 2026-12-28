// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::Path;

use tx_workshop_archive::{CardPath, key};
use tx_workshop_card::{Lookup, Place};

use crate::error::{AtPath, Result};
use crate::pack::{VERSION_FILE, version_in};
use crate::releases::voice_folder;

/// What a folder that a person chose looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderKind {
    /// It has a folder or file that only a radio's card has.
    Card,
    /// Nothing is in it, apart from what systems put on every card.
    Empty,
    /// It has other files. Ask before putting packs there.
    Other,
}

/// Looks only at the names in the folder itself.
pub fn folder_kind(folder: &Path) -> Result<FolderKind> {
    let mut kind = FolderKind::Empty;
    for entry in fs::read_dir(folder).at(folder)? {
        let name = key(&entry.at(folder)?.file_name().to_string_lossy());
        match name.as_str() {
            "radio" | "models" | "sounds" | VERSION_FILE => return Ok(FolderKind::Card),
            "system volume information" | "$recycle.bin" | "lost.dir" | "lost+found" => {}
            // Such as .Trashes and .Spotlight-V100 of macOS.
            hidden if hidden.starts_with('.') => {}
            _ => kind = FolderKind::Other,
        }
    }
    Ok(kind)
}

/// The version of the card pack that a card says it has, such as `2.12.3`. It is
/// only a note. The pack that follows EdgeTX's development says less than it
/// could, and nothing stops people from mixing packs.
pub fn card_version(card: &Path) -> Option<String> {
    match Lookup::new(card)
        .find(&CardPath::parse(VERSION_FILE)?)
        .ok()?
    {
        Place::File(path) => version_in(&fs::read(card.join(path.as_str())).ok()?),
        Place::Free(_) => None,
    }
}

/// Whether a card has the radio's own messages in a language, which is the value
/// of `ttsLanguage` in the radio's settings. Without them, the radio says
/// nothing. Sounds that the person added don't count.
pub fn has_voice(card: &Path, language: &str) -> bool {
    // Any name leads to the folder, in the card's own spelling.
    let path = format!("SOUNDS/{}/SYSTEM/x", voice_folder(language));
    let place = CardPath::parse(&path).map(|path| Lookup::new(card).find(&path));
    let Some(Ok(Place::Free(path) | Place::File(path))) = place else {
        return false;
    };
    let folder = card.join(path.folder().unwrap_or_default());
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let name = key(&entry.file_name().to_string_lossy());
            name.ends_with(".wav") && !name.starts_with('.')
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_files::card;

    #[test]
    fn tells_folders_apart() {
        let kind = |files: &[(&str, &str)]| folder_kind(card(files).path()).unwrap();
        assert_eq!(kind(&[]), FolderKind::Empty);
        let of_systems = [("System Volume Information/x", ""), (".Trashes/x", "")];
        assert_eq!(kind(&of_systems), FolderKind::Empty);
        assert_eq!(
            kind(&[("photo.jpg", ""), ("Radio/radio.yml", "")]),
            FolderKind::Card
        );
        assert_eq!(kind(&[("photo.jpg", "")]), FolderKind::Other);
        assert!(folder_kind(Path::new("/not there")).is_err());
    }

    #[test]
    fn reads_the_version() {
        let version = |files: &[(&str, &str)]| card_version(card(files).path());
        let note = version(&[("EdgeTX.sdcard.version", "2.12.3\r\n")]);
        assert_eq!(note.as_deref(), Some("2.12.3"));
        assert_eq!(version(&[(VERSION_FILE, "\n")]), None);
        assert_eq!(version(&[]), None);
    }

    #[test]
    fn finds_a_voice() {
        let card = card(&[
            ("sounds/DE/system/A.WAV", ""),
            ("sounds/en/mine.wav", ""),
            ("sounds/en/SYSTEM/._a.wav", ""),
        ]);
        let has = |language| has_voice(card.path(), language);
        assert!(has("de") && !has("en") && !has("fr") && !has("xx"));
    }
}
