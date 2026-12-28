// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use tx_workshop_archive::{CardPath, key};

use crate::error::{AtPath, Error, Result};

/// Finds files on a card, where capital and small letters are the same, also if
/// the card is a folder on a computer that tells them apart.
pub struct Lookup {
    card: PathBuf,
    /// The folders that were read, by their path. Names are listed by their key.
    folders: HashMap<String, HashMap<String, Vec<Item>>>,
}

struct Item {
    name: String,
    kind: ItemKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    File,
    Folder,
    /// Links could lead out of the card.
    Other,
}

/// What a card has at a path. Both give the path in the card's own spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Free(CardPath),
    File(CardPath),
}

impl Lookup {
    pub fn new(card: &Path) -> Lookup {
        Lookup {
            card: card.to_owned(),
            folders: HashMap::new(),
        }
    }

    /// Fails if a file, a link or a folder is in the way.
    pub fn find(&mut self, path: &CardPath) -> Result<Place> {
        let in_the_way = |path: String| Err(Error::InTheWay(path));
        let mut names = path.names().peekable();
        let mut so_far = String::new();
        while let Some(name) = names.next() {
            let is_last = names.peek().is_none();
            let item = self.item(&so_far, name)?;
            let kind = item.map(|item| item.kind);
            let slash = if so_far.is_empty() { "" } else { "/" };
            so_far += slash;
            so_far += item.map_or(name, |item| &item.name);
            match kind {
                Some(ItemKind::Folder) if !is_last => {}
                Some(ItemKind::File) if is_last => {
                    return CardPath::parse(&so_far)
                        .map_or_else(|| in_the_way(so_far), |path| Ok(Place::File(path)));
                }
                Some(_) => return in_the_way(so_far),
                None => {
                    for name in names.by_ref() {
                        so_far += "/";
                        so_far += name;
                    }
                }
            }
        }
        CardPath::parse(&so_far).map_or_else(|| in_the_way(so_far), |path| Ok(Place::Free(path)))
    }

    fn item(&mut self, folder: &str, name: &str) -> Result<Option<&Item>> {
        if !self.folders.contains_key(folder) {
            let items = read_folder(&self.card.join(folder))?;
            self.folders.insert(folder.to_owned(), items);
        }
        let items = self.folders[folder].get(&key(name));
        // Some systems can have two names that differ only in capitals.
        let exact = |items: &&Vec<Item>| items.iter().position(|item| item.name == name);
        Ok(items.map(|items| &items[exact(&items).unwrap_or(0)]))
    }
}

fn read_folder(path: &Path) -> Result<HashMap<String, Vec<Item>>> {
    let mut items: HashMap<String, Vec<Item>> = HashMap::new();
    for entry in fs::read_dir(path).at(path)? {
        let entry = entry.at(path)?;
        let kind = entry.file_type().at(entry.path())?;
        // Nobody looks for a name that isn't Unicode.
        if let Ok(name) = entry.file_name().into_string() {
            let kind = match () {
                () if kind.is_file() => ItemKind::File,
                () if kind.is_dir() => ItemKind::Folder,
                () => ItemKind::Other,
            };
            items
                .entry(key(&name))
                .or_default()
                .push(Item { name, kind });
        }
    }
    Ok(items)
}

/// Tells the contents of files apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Contents {
    pub size: u64,
    pub crc: u32,
}

impl Contents {
    pub fn of_bytes(bytes: &[u8]) -> Contents {
        Contents {
            size: bytes.len() as u64,
            crc: crc32fast::hash(bytes),
        }
    }

    /// Reads a file.
    pub fn of(path: &Path) -> std::io::Result<Contents> {
        let mut file = fs::File::open(path)?;
        let mut hasher = crc32fast::Hasher::new();
        let mut size = 0;
        let mut piece = vec![0; 64 * 1024];
        loop {
            let length = file.read(&mut piece)?;
            if length == 0 {
                let crc = hasher.finalize();
                return Ok(Contents { size, crc });
            }
            hasher.update(&piece[..length]);
            size += length as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::tests::link;

    #[test]
    fn finds_files_in_the_cards_own_spelling() {
        let card = tempfile::tempdir().unwrap();
        fs::create_dir_all(card.path().join("Scripts/tools")).unwrap();
        fs::write(card.path().join("Scripts/tools/Info.LUA"), "").unwrap();
        let mut lookup = Lookup::new(card.path());
        let mut find = |path| lookup.find(&CardPath::parse(path).unwrap());
        let path = |path| CardPath::parse(path).unwrap();
        let there = Place::File(path("Scripts/tools/Info.LUA"));
        assert_eq!(find("SCRIPTS/TOOLS/info.lua").unwrap(), there);
        let free = Place::Free(path("Scripts/tools/New/a.lua"));
        assert_eq!(find("SCRIPTS/TOOLS/New/a.lua").unwrap(), free);
        assert_eq!(find("a.txt").unwrap(), Place::Free(path("a.txt")));
        for path in ["SCRIPTS", "SCRIPTS/TOOLS/info.lua/more"] {
            assert!(matches!(find(path), Err(Error::InTheWay(_))), "{path}");
        }
        // As macOS gives it.
        fs::create_dir_all(card.path().join("Ga\u{308}rten")).unwrap();
        let mut lookup = Lookup::new(card.path());
        let place = lookup.find(&path("g\u{e4}rten"));
        assert!(matches!(place, Err(Error::InTheWay(_))));
        if link(card.path(), &card.path().join("SOUNDS")) {
            let mut lookup = Lookup::new(card.path());
            let result = lookup.find(&path("SOUNDS/en/a.wav"));
            assert!(matches!(result, Err(Error::InTheWay(_))));
        }
    }
}
