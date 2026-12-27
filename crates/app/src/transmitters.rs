// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's transmitters, each with the folder of its card. The one opened
//! last comes first. They are kept in a text file with one on each line.

use std::fs;
use std::io::Result;
use std::path::{Path, PathBuf};

use crate::form::Limit;
use tx_workshop_model::{Card, RadioSettings, RadioType};

/// The names that the app shows are short. This only keeps the file sensible.
pub const MAX_NAME: usize = 60;
pub const NAME_LIMIT: Limit = Limit::Letters(MAX_NAME);

/// One of the person's transmitters. Different ones can have the same folder,
/// because a card reader shows every card in the same place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transmitter {
    /// Empty if the person hasn't chosen one.
    pub name: String,
    /// The type of radio, as in [`RadioType::board`]. `None` if the card hasn't
    /// been opened since it was put in the list.
    pub board: Option<String>,
    pub folder: PathBuf,
}

/// What is in a transmitter's folder now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Card,
    /// The card of another type of radio.
    OtherRadio(String),
    /// A folder without a radio's settings that can be read.
    NoCard,
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub transmitter: Transmitter,
    pub found: Found,
}

/// What the app calls a type of radio.
pub fn radio_name(board: &str) -> String {
    RadioType::for_board(board).map_or_else(|| board.to_owned(), |radio| radio.name.to_owned())
}

/// The type of radio that a card is from.
pub fn board(settings: &RadioSettings) -> Option<String> {
    let known = settings.radio().map(|radio| radio.board);
    known.or(settings.board()).map(str::to_owned)
}

impl Transmitter {
    /// What to call it if the person hasn't chosen a name.
    pub fn usual_name(&self) -> String {
        if let Some(board) = &self.board {
            return radio_name(board);
        }
        let folder = &self.folder;
        let name = folder.file_name().unwrap_or(folder.as_os_str());
        name.to_string_lossy().into_owned()
    }

    pub fn label(&self) -> String {
        if self.name.is_empty() {
            self.usual_name()
        } else {
            self.name.clone()
        }
    }

    fn is_same(&self, other: &Transmitter) -> bool {
        self.folder == other.folder && self.board == other.board
    }

    /// `None` if the folder can't be written as a line of text.
    fn line(&self) -> Option<String> {
        let folder = self.folder.to_str()?;
        let board = self.board.as_deref().unwrap_or_default();
        if folder.contains(['\n', '\r']) || board.contains(char::is_whitespace) {
            return None;
        }
        let name = self.name.replace(char::is_control, " ");
        Some(format!("{board}\t{name}\t{folder}\n"))
    }

    fn parse(line: &str) -> Option<Transmitter> {
        let mut parts = line.splitn(3, '\t');
        let board = parts.next()?;
        let name = parts.next()?;
        let folder = parts.next().filter(|folder| !folder.is_empty())?;
        Some(Transmitter {
            name: name.to_owned(),
            board: (!board.is_empty()).then(|| board.to_owned()),
            folder: folder.into(),
        })
    }

    fn look(&self) -> Found {
        if !self.folder.is_dir() {
            return Found::Nothing;
        }
        match card_board(&self.folder) {
            Ok(there) if self.board.is_none() || there == self.board => Found::Card,
            Ok(Some(there)) => Found::OtherRadio(radio_name(&there)),
            Ok(None) | Err(_) => Found::NoCard,
        }
    }
}

/// The type of radio that the card in a folder is from.
pub fn card_board(folder: &Path) -> std::result::Result<Option<String>, tx_workshop_model::Error> {
    Ok(board(&Card::open(folder)?.radio_settings()?))
}

/// Reads the list and looks for each card. That can take a while for a folder
/// on another computer.
pub fn look(list: &Path) -> Vec<Entry> {
    let look = |transmitter: Transmitter| Entry {
        found: transmitter.look(),
        transmitter,
    };
    read(list).into_iter().map(look).collect()
}

/// Puts a card that was opened at the top of the list, and adds it if it is new.
pub fn opened(list: &Path, folder: &Path, board: Option<String>) -> Result<()> {
    let folder = std::path::absolute(folder)?;
    let mut all = read(list);
    let is_it = |known: &Transmitter| known.folder == folder && known.board == board;
    // One that was never opened gets its type of radio now.
    let is_new = |known: &Transmitter| known.folder == folder && known.board.is_none();
    let place = (all.iter().position(is_it)).or_else(|| all.iter().position(is_new));
    let name = place.map(|place| all.remove(place).name);
    let transmitter = Transmitter {
        name: name.unwrap_or_default(),
        board,
        folder,
    };
    all.insert(0, transmitter);
    write(list, &all)
}

/// Puts a new transmitter at the top of the list.
pub fn add(list: &Path, new: &Transmitter) -> Result<()> {
    let mut all = read(list);
    all.retain(|known| !known.is_same(new));
    all.insert(0, new.clone());
    write(list, &all)
}

/// Changes a transmitter in the list, or takes it out. This never touches its
/// card.
pub fn change(list: &Path, old: &Transmitter, new: Option<Transmitter>) -> Result<()> {
    let mut all = read(list);
    let Some(place) = all.iter().position(|known| known.is_same(old)) else {
        return Ok(());
    };
    all.remove(place);
    if let Some(new) = new {
        // It may now have the folder of another one that was in the list.
        all.retain(|known| !known.is_same(&new));
        all.insert(place.min(all.len()), new);
    }
    write(list, &all)
}

fn write(list: &Path, all: &[Transmitter]) -> Result<()> {
    let text: String = all.iter().filter_map(Transmitter::line).collect();
    if let Some(parent) = list.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(list, text)
}

/// Another copy of the app may have changed the list, so read it before every
/// change.
fn read(list: &Path) -> Vec<Transmitter> {
    match fs::read_to_string(list) {
        Ok(text) => text.lines().filter_map(Transmitter::parse).collect(),
        Err(_) => recent_cards(list),
    }
}

/// Earlier versions of the app had a list of folders instead.
fn recent_cards(list: &Path) -> Vec<Transmitter> {
    let text = fs::read_to_string(list.with_file_name("recent-cards.txt")).unwrap_or_default();
    let folders = text.lines().filter(|line| !line.is_empty());
    let transmitter = |folder: &str| Transmitter {
        name: String::new(),
        board: card_board(Path::new(folder)).ok().flatten(),
        folder: folder.into(),
    };
    folders.map(transmitter).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::own_folder;
    use crate::test_card::TestCard;

    fn labels(list: &Path) -> Vec<String> {
        let all = look(list).into_iter();
        all.map(|entry| entry.transmitter.label()).collect()
    }

    #[test]
    fn keeps_each_transmitter_once() {
        let place = own_folder();
        let list = place.join("new/transmitters.txt");
        let t15 = Some("t15".to_owned());
        let mk3 = Some("tx16smk3".to_owned());
        assert!(look(&list).is_empty());

        let card = TestCard::new();
        opened(&list, &card.folder, t15.clone()).unwrap();
        opened(&list, &place.join("é"), mk3.clone()).unwrap();
        assert_eq!(labels(&list), ["RadioMaster TX16S MK3", "Jumper T15"]);
        let entries = look(&list);
        assert_eq!(entries[0].found, Found::Nothing);
        assert_eq!(entries[1].found, Found::Card);

        // Another radio's card in the same place is another transmitter.
        opened(&list, &card.folder, mk3.clone()).unwrap();
        let entries = look(&list);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].found, Found::OtherRadio("Jumper T15".into()));

        let old = entries[2].transmitter.clone();
        let named = Transmitter {
            name: "Glider\tradio".into(),
            ..old.clone()
        };
        change(&list, &old, Some(named)).unwrap();
        opened(&list, &card.folder, t15).unwrap();
        assert_eq!(labels(&list)[0], "Glider radio");
        assert_eq!(look(&list).len(), 3);

        // Taking one out leaves its card alone.
        let old = look(&list)[0].transmitter.clone();
        change(&list, &old, None).unwrap();
        assert_eq!(look(&list).len(), 2);
        assert_eq!(card_board(&card.folder).unwrap().as_deref(), Some("t15"));

        // One that gets the folder of another replaces that one.
        let (first, second) = (&look(&list)[0].transmitter, &look(&list)[1].transmitter);
        let moved = Transmitter {
            folder: second.folder.clone(),
            ..first.clone()
        };
        change(&list, first, Some(moved.clone())).unwrap();
        let entries = look(&list);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].transmitter, moved);
        let _ = fs::remove_dir_all(place);
    }

    #[test]
    fn takes_over_the_recent_cards() {
        let place = own_folder();
        let list = place.join("transmitters.txt");
        let card = TestCard::new();
        let gone = place.join("My card");
        let text = format!("{}\n{}\n", card.folder.display(), gone.display());
        fs::write(place.join("recent-cards.txt"), text).unwrap();
        assert_eq!(labels(&list), ["Jumper T15", "My card"]);

        opened(&list, &gone, Some("t15".into())).unwrap();
        assert_eq!(labels(&list), ["Jumper T15", "Jumper T15"]);
        assert_eq!(look(&list)[0].transmitter.folder, gone);

        // They stay out once they are taken out.
        for entry in look(&list) {
            change(&list, &entry.transmitter, None).unwrap();
        }
        assert!(look(&list).is_empty());
        let _ = fs::remove_dir_all(place);
    }
}
