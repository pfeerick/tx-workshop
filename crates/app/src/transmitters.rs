// SPDX-License-Identifier: GPL-3.0-or-later

//! The person's transmitters, each with the folder of its card and what the person
//! chose for it. The one opened last comes first. They are kept in a text file
//! with one on each line.

use std::fs;
use std::io::Result;
use std::path::{Path, PathBuf};

use crate::backups::BackupChoice;
use crate::form::Limit;
use tx_workshop_model::{Card, ModuleType, NewCard, RadioSettings, RadioType};

/// The list was changed by the app. Set it again after each change.
pub struct Changed;

impl gpui::Global for Changed {}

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
    /// Empty if there is no card yet.
    pub folder: PathBuf,
    /// Tells those without a card apart. 0 for one that always had a card.
    pub number: u32,
    /// `None` to do as chosen for the app.
    pub backups: Option<BackupChoice>,
    /// What a new card for it starts with. `None` if nobody chose anything and its
    /// card hasn't been opened since the app keeps these.
    pub defaults: Option<NewCard>,
    pub asks: Asks,
}

/// Whether to ask which values to use, those of the transmitter's defaults or of
/// its card, when that has others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Asks {
    /// The defaults and the card were the same once.
    #[default]
    No,
    /// Someone chose the defaults before the card was opened.
    Yes,
    /// The person has seen that these defaults and the card's values differ.
    Not(NewCard, NewCard),
}

fn write_card(values: &NewCard) -> String {
    let module = (values.internal_module).map_or("TYPE_NONE", ModuleType::name_in_file);
    format!("{} {} {module}", values.stick_mode, values.channel_order)
}

/// `None` if the radio doesn't offer these.
fn read_card(text: &str, radio: &RadioType) -> Option<NewCard> {
    let mut words = text.split(' ');
    let stick_mode = words.next()?.parse().ok().filter(|mode| *mode <= 3)?;
    let channel_order: u8 = words.next()?.parse().ok()?;
    let module = words.next()?;
    let mut offered = radio.internal_modules().iter();
    let internal_module = match module {
        "TYPE_NONE" => None,
        _ => Some(*offered.find(|kind| kind.name_in_file() == module)?),
    };
    let is_offered = usize::from(channel_order) < NewCard::channel_orders(radio).len();
    is_offered.then_some(NewCard {
        stick_mode,
        channel_order,
        internal_module,
    })
}

/// What can come after the folder in the file.
const CHOICES: [&str; 6] = ["number", "defaults", "ask", "seen", "keep", "backups"];

/// What is in a transmitter's folder now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Card,
    /// There is no card yet.
    NoFolder,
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
    pub fn new(board: Option<String>, folder: PathBuf) -> Transmitter {
        Transmitter {
            name: String::new(),
            board,
            folder,
            number: 0,
            backups: None,
            defaults: None,
            asks: Asks::No,
        }
    }

    pub fn has_folder(&self) -> bool {
        !self.folder.as_os_str().is_empty()
    }

    pub fn radio(&self) -> Option<&'static RadioType> {
        RadioType::for_board(self.board.as_deref()?)
    }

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

    /// Whether this is the same one, perhaps with other choices.
    pub fn is_same(&self, other: &Transmitter) -> bool {
        self.folder == other.folder
            && match self.has_folder() {
                true => self.board == other.board,
                false => self.number == other.number,
            }
    }

    /// Notes what its card has. Returns what is on the card if the person has to
    /// choose between that and the defaults.
    fn compare(&mut self, on_card: Option<&NewCard>) -> Option<NewCard> {
        let on_card = on_card?;
        let Some(defaults) = &self.defaults else {
            self.defaults = Some(on_card.clone());
            return None;
        };
        if defaults == on_card {
            self.asks = Asks::No;
            return None;
        }
        let is_asked = match &self.asks {
            Asks::No => false,
            Asks::Yes => true,
            Asks::Not(seen, card) => (seen, card) != (defaults, on_card),
        };
        is_asked.then(|| on_card.clone())
    }

    /// `None` if the folder can't be written as a line of text.
    fn line(&self) -> Option<String> {
        let folder = self.folder.to_str()?;
        let board = self.board.as_deref().unwrap_or_default();
        if folder.contains(['\n', '\r']) || board.contains(char::is_whitespace) {
            return None;
        }
        let name = self.name.replace(char::is_control, " ");
        let mut line = format!("{board}\t{name}\t{folder}");
        if self.number > 0 {
            line += &format!("\tnumber={}", self.number);
        }
        if let Some(defaults) = &self.defaults {
            line += &format!("\tdefaults={}", write_card(defaults));
        }
        match &self.asks {
            Asks::No => {}
            Asks::Yes => line += "\task=yes",
            Asks::Not(defaults, card) => {
                line += &format!("\tseen={} {}", write_card(defaults), write_card(card));
            }
        }
        if let Some(backups) = &self.backups {
            let (keep, folder) = backups.words();
            line += &format!("\tkeep={keep}");
            // Only folders that fit in a line can be chosen.
            line += &folder.map_or(String::new(), |folder| format!("\tbackups={folder}"));
        }
        Some(line + "\n")
    }

    fn parse(line: &str) -> Option<Transmitter> {
        let mut parts = line.splitn(3, '\t');
        let board = parts.next()?;
        let name = parts.next()?;
        let mut folder = parts.next()?;
        // The choices come after the folder, which can have tabs in its name. The
        // first versions of the app had none.
        let mut own = Vec::new();
        while let Some((rest, last)) = folder.rsplit_once('\t') {
            let Some(choice) = (last.split_once('=')).filter(|(name, _)| CHOICES.contains(name))
            else {
                break;
            };
            own.push(choice);
            folder = rest;
        }
        let value = |name: &str| own.iter().find(|own| own.0 == name).map(|own| own.1);
        let board = (!board.is_empty()).then(|| board.to_owned());
        let radio = board.as_deref().and_then(RadioType::for_board);
        let card = |text: &str| read_card(text, radio?);
        let seen = value("seen").and_then(|text| {
            let middle = text.match_indices(' ').nth(2)?.0;
            Some(Asks::Not(
                card(&text[..middle])?,
                card(&text[middle + 1..])?,
            ))
        });
        let number = value("number").and_then(|number| number.parse().ok());
        let transmitter = Transmitter {
            name: name.to_owned(),
            number: number.unwrap_or_default(),
            backups: value("keep").map(|keep| BackupChoice::read(keep, value("backups"))),
            defaults: value("defaults").and_then(card),
            asks: match value("ask") {
                Some(_) => Asks::Yes,
                None => seen.unwrap_or_default(),
            },
            ..Transmitter::new(board, folder.into())
        };
        (transmitter.has_folder() || transmitter.number > 0).then_some(transmitter)
    }

    fn look(&self) -> Found {
        if !self.has_folder() {
            return Found::NoFolder;
        }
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

/// The folders of all cards in the list.
pub fn folders(list: &Path) -> Vec<PathBuf> {
    let all = read(list).into_iter().map(|known| known.folder);
    all.filter(|folder| !folder.as_os_str().is_empty())
        .collect()
}

/// What was chosen for the backups of a card. This looks at the card if that
/// depends on which radio it is from.
pub fn backup_choice(list: &Path, card: &Path) -> Option<BackupChoice> {
    let folder = std::path::absolute(card).ok()?;
    let mut known = read(list);
    known.retain(|known| known.folder == folder && known.backups.is_some());
    if known.is_empty() {
        return None;
    }
    let board = card_board(&folder).ok()?;
    let own = known.into_iter().find(|known| known.board == board)?;
    own.backups
}

/// Puts a card that was opened at the top of the list, and adds it if it is new.
/// `on_card` is what it has of the things that a transmitter has defaults for.
/// Returns the transmitter with these values if the person has to choose between
/// the two.
pub fn opened(
    list: &Path,
    folder: &Path,
    board: Option<String>,
    on_card: Option<&NewCard>,
) -> Result<Option<(Transmitter, NewCard)>> {
    let folder = std::path::absolute(folder)?;
    let mut all = read(list);
    let is_it = |known: &Transmitter| known.folder == folder && known.board == board;
    // One that was never opened gets its type of radio now.
    let is_new = |known: &Transmitter| known.folder == folder && known.board.is_none();
    // One that had no card yet gets the first card of its type of radio.
    let is_waiting =
        |known: &Transmitter| !known.has_folder() && known.board.is_some() && known.board == board;
    let place = (all.iter().position(is_it))
        .or_else(|| all.iter().position(is_new))
        .or_else(|| all.iter().position(is_waiting));
    let known = place.map(|place| all.remove(place));
    let mut transmitter = Transmitter {
        board: board.clone(),
        folder: folder.clone(),
        ..known.unwrap_or_else(|| Transmitter::new(None, PathBuf::new()))
    };
    let differs = transmitter.compare(on_card);
    all.insert(0, transmitter.clone());
    write(list, &all)?;
    Ok(differs.map(|on_card| (transmitter, on_card)))
}

/// Puts a new transmitter at the top of the list. One without a card gets a
/// number.
pub fn add(list: &Path, new: &Transmitter) -> Result<Transmitter> {
    let mut all = read(list);
    let mut new = new.clone();
    if !new.has_folder() && new.number == 0 {
        let last = all.iter().map(|known| known.number).max();
        new.number = last.unwrap_or_default() + 1;
    }
    all.retain(|known| !known.is_same(&new));
    all.insert(0, new.clone());
    write(list, &all)?;
    Ok(new)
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
pub fn read(list: &Path) -> Vec<Transmitter> {
    match fs::read_to_string(list) {
        Ok(text) => text.lines().filter_map(Transmitter::parse).collect(),
        Err(_) => recent_cards(list),
    }
}

/// Earlier versions of the app had a list of folders instead.
fn recent_cards(list: &Path) -> Vec<Transmitter> {
    let text = fs::read_to_string(list.with_file_name("recent-cards.txt")).unwrap_or_default();
    let folders = text.lines().filter(|line| !line.is_empty());
    let transmitter = |folder: &str| {
        let board = card_board(Path::new(folder)).ok().flatten();
        Transmitter::new(board, folder.into())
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
        opened(&list, &card.folder, t15.clone(), None).unwrap();
        opened(&list, &place.join("é"), mk3.clone(), None).unwrap();
        assert_eq!(labels(&list), ["RadioMaster TX16S MK3", "Jumper T15"]);
        let entries = look(&list);
        assert_eq!(entries[0].found, Found::Nothing);
        assert_eq!(entries[1].found, Found::Card);

        // Another radio's card in the same place is another transmitter.
        opened(&list, &card.folder, mk3.clone(), None).unwrap();
        let entries = look(&list);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].found, Found::OtherRadio("Jumper T15".into()));

        let old = entries[2].transmitter.clone();
        let named = Transmitter {
            name: "Glider\tradio".into(),
            ..old.clone()
        };
        change(&list, &old, Some(named)).unwrap();
        opened(&list, &card.folder, t15, None).unwrap();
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

        opened(&list, &gone, Some("t15".into()), None).unwrap();
        assert_eq!(labels(&list), ["Jumper T15", "Jumper T15"]);
        assert_eq!(look(&list)[0].transmitter.folder, gone);

        // They stay out once they are taken out.
        for entry in look(&list) {
            change(&list, &entry.transmitter, None).unwrap();
        }
        assert!(look(&list).is_empty());
        let _ = fs::remove_dir_all(place);
    }

    fn values(stick_mode: u8, channel_order: u8) -> NewCard {
        NewCard {
            stick_mode,
            channel_order,
            internal_module: Some(ModuleType::Multi),
        }
    }

    #[test]
    fn remembers_the_choices() {
        let place = own_folder();
        let list = place.join("transmitters.txt");
        let tabs = place.join("My\tcard\tx=1");
        // As earlier versions of the app wrote it.
        fs::write(&list, format!("t15\tGlider\t{}\n", tabs.display())).unwrap();
        let plain = Transmitter {
            name: "Glider".into(),
            ..Transmitter::new(Some("t15".into()), tabs)
        };
        assert_eq!(read(&list), std::slice::from_ref(&plain));

        let backups = BackupChoice {
            folder: Some("/my backups/a=b".into()),
            keep: tx_workshop_model::Keep::Days(90),
        };
        for asks in [Asks::No, Asks::Yes, Asks::Not(values(0, 1), values(1, 17))] {
            let full = Transmitter {
                backups: Some(backups.clone()),
                defaults: Some(values(1, 20)),
                asks,
                ..plain.clone()
            };
            change(&list, &plain, Some(full.clone())).unwrap();
            assert_eq!(read(&list), [full]);
        }

        // Two that have no card yet, and are the same otherwise.
        let waiting = Transmitter::new(Some("t15".into()), PathBuf::new());
        let first = add(&list, &waiting).unwrap();
        let second = add(&list, &waiting).unwrap();
        assert_eq!(read(&list).len(), 3);
        assert_eq!(look(&list)[0].found, Found::NoFolder);
        change(&list, &first, None).unwrap();
        assert_eq!(read(&list)[0], second);
        assert_eq!(folders(&list), [plain.folder]);
        let _ = fs::remove_dir_all(place);
    }

    #[test]
    fn asks_about_a_new_radios_card() {
        let place = own_folder();
        let list = place.join("transmitters.txt");
        let t15 = Some("t15".to_owned());
        let open = |folder: &str, on_card: NewCard| {
            opened(&list, &place.join(folder), t15.clone(), Some(&on_card)).unwrap()
        };
        // Without a profile, the card's values are the defaults, also later.
        assert_eq!(open("first", values(0, 0)), None);
        assert_eq!(read(&list)[0].defaults, Some(values(0, 0)));
        assert_eq!(open("first", values(1, 0)), None);
        assert_eq!(read(&list)[0].defaults, Some(values(0, 0)));

        let profile = Transmitter {
            name: "New toy".into(),
            defaults: Some(values(1, 17)),
            asks: Asks::Yes,
            ..Transmitter::new(t15.clone(), PathBuf::new())
        };
        add(&list, &profile).unwrap();
        // The one that is known stays apart.
        assert_eq!(open("first", values(0, 0)), None);
        let (asked, on_card) = open("toy", values(0, 0)).unwrap();
        assert_eq!((asked.name.as_str(), &on_card), ("New toy", &values(0, 0)));
        assert_eq!(asked.folder, place.join("toy"));

        let seen = Transmitter {
            asks: Asks::Not(values(1, 17), on_card),
            ..asked.clone()
        };
        change(&list, &asked, Some(seen)).unwrap();
        assert_eq!(open("toy", values(0, 0)), None);
        assert!(open("toy", values(0, 5)).is_some());
        // Once they are the same, there is nothing more to ask.
        assert_eq!(open("toy", values(1, 17)), None);
        assert_eq!(open("toy", values(0, 5)), None);
        assert_eq!(read(&list).len(), 2);
        let _ = fs::remove_dir_all(place);
    }
}
