// SPDX-License-Identifier: GPL-3.0-or-later

//! The themes here were made up for these tests.

use std::fs;
use std::path::{Path, PathBuf};

use tx_workshop_model::{
    Card, Colour, MAX_THEME_FOLDER_BYTES, RadioType, RadioValue, Theme, ThemePictures, ThemeProblem,
};

struct TestCard(PathBuf);

impl TestCard {
    fn new(name: &str) -> TestCard {
        let folder = std::env::temp_dir().join(format!("txw-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let card = TestCard(folder);
        card.write("RADIO/radio.yml", "board: t15\nselectedTheme: \"Night\"\n");
        card
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn theme(&self, folder: &str, name: &str) {
        let text = format!("---\nsummary:\n  name: {name}\ncolors:\n  FOCUS: 0x111111 # dark\n");
        self.write(&format!("THEMES/{folder}/theme.yml"), &text);
    }

    fn open(&self) -> Card {
        Card::open(&self.0).unwrap()
    }
}

impl Drop for TestCard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn radio(board: &str) -> &'static RadioType {
    RadioType::for_board(board).unwrap()
}

/// The names of these files.
fn names<'a>(paths: impl IntoIterator<Item = &'a (impl AsRef<Path> + 'a)>) -> Vec<&'a str> {
    let name = |path: &'a Path| path.file_name()?.to_str();
    let paths = paths.into_iter().map(AsRef::as_ref);
    paths.map(|path| name(path).unwrap()).collect()
}

#[test]
fn reads_what_a_theme_says() {
    let theme = Theme::read(
        "---\r\nsummary:\r\n  name: \"Lake: blue\"\r\n  author: Somebody \r\n  description: A \
         long one\r\n  info: For #1 days\r\ncolors:\r\n  EDIT: 0x010203\r\n"
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(theme.name, "Lake: blue");
    assert_eq!(theme.author, "Somebody");
    assert_eq!(theme.info, "For #1 days");
    assert_eq!(Colour::Own(7).in_theme(&theme.colours), 0x010203);

    // The radio cuts long texts, here in the middle of a letter.
    let text = format!(
        "summary:\n  name: {}\n  author: {}ä\n  info: {}\n",
        "n".repeat(30),
        "a".repeat(49),
        "i".repeat(300),
    );
    let theme = Theme::read(text.as_bytes()).unwrap();
    assert_eq!(theme.name, "n".repeat(26));
    assert_eq!(theme.author, "a".repeat(49));
    assert_eq!(theme.info, "i".repeat(255));
    assert_eq!(theme.colours, Theme::default().colours);

    let problem = |text: &str| Theme::read(text.as_bytes()).unwrap_err();
    assert_eq!(problem("rubbish"), ThemeProblem::NoName);
    assert_eq!(problem("summary:\n  author: Me\n"), ThemeProblem::NoName);
    // The radio doesn't take tabs for indentation.
    assert_eq!(problem("summary:\n\tname: Tab\n"), ThemeProblem::NoName);
    let cut = format!("summary:\n  name: {}ä\n", "n".repeat(25));
    assert_eq!(problem(&cut), ThemeProblem::CutName);
    let foreign = Theme::read(b"summary:\n  name: Gr\xFCn\n");
    assert_eq!(foreign, Err(ThemeProblem::BadName));
    let own = "summary:\n  name: EdgeTX Default\n";
    assert_eq!(problem(own), ThemeProblem::BuiltInName);
}

#[test]
fn lists_the_themes_of_a_card() {
    let card = TestCard::new("themes-list");
    let long = "f".repeat(MAX_THEME_FOLDER_BYTES + 1);
    for (folder, name) in [
        ("Second", "Night"),
        ("First", "Day"),
        (&long[1..], "Long"),
        (&long, "Longer"),
        (".Hidden", "Hidden"),
        ("Nameless", ""),
        ("Own", "EdgeTX Default"),
    ] {
        card.theme(folder, name);
    }
    card.write("THEMES/Empty/logo.png", "");
    card.write("THEMES/readme.txt", "");
    card.write("THEMES/EdgeTX/background.png", "");
    let settings = card.open().radio_settings().unwrap();

    let list = card.open().themes().unwrap();
    let found = list.themes.iter();
    let found: Vec<_> = found
        .map(|theme| (theme.folder.as_str(), theme.theme.name.as_str()))
        .collect();
    let expected = [
        ("EdgeTX", "EdgeTX Default"),
        ("First", "Day"),
        (&long[1..], "Long"),
        ("Second", "Night"),
    ];
    assert_eq!(found, expected);
    let left_out = [
        ("Empty", ThemeProblem::NoFile),
        ("Nameless", ThemeProblem::NoName),
        ("Own", ThemeProblem::BuiltInName),
        (&long, ThemeProblem::LongFolder),
    ];
    assert_eq!(
        list.left_out,
        left_out.map(|(name, why)| (name.into(), why))
    );
    assert_eq!(list.selected(&settings).folder, "Second");
    let colours = card.open().theme_colours(&settings);
    assert_eq!(colours, list.themes[3].theme.colours);
    assert_eq!(Colour::Own(6).in_theme(&colours), 0x111111);

    fs::remove_dir_all(card.0.join("THEMES/Second")).unwrap();
    let list = card.open().themes().unwrap();
    assert_eq!(list.selected(&settings).theme, Theme::default());
    fs::remove_dir_all(card.0.join("THEMES")).unwrap();
    let list = card.open().themes().unwrap();
    assert_eq!((list.themes.len(), list.left_out.len()), (1, 0));
    let open = card.open();
    fs::remove_dir_all(&card.0).unwrap();
    assert!(open.themes().is_err());
}

#[test]
fn only_one_of_two_themes_with_the_same_name_counts() {
    let card = TestCard::new("themes-same");
    // The file system decides which one the radio finds first.
    card.theme("A", "Night");
    card.theme("B", "\"Night\"");
    let list = card.open().themes().unwrap();
    assert_eq!((list.themes.len(), list.left_out.len()), (2, 1));
    let used = list.themes[1].folder.clone();
    let (other, problem) = &list.left_out[0];
    assert_ne!(*other, used);
    assert!(problem.to_string().contains(&format!("folder {used},")));
    assert_eq!(*problem, ThemeProblem::SameName(used));
}

#[test]
fn finds_the_pictures_of_a_theme() {
    let card = TestCard::new("themes-pictures");
    card.theme("Night", "Night");
    card.theme("Plain", "Plain");
    for file in [
        "Night/Logo.PNG",
        "Night/screenshot10.png",
        "Night/screenshot2.png",
        "Night/Screenshot1.png",
        "Night/._screenshot3.png",
        "Night/screenshot.txt",
        "Night/screenshot4.png/folder.txt",
        "Night/background_480x320.png",
        "Night/background_large.png",
        "Night/background.png",
        "EdgeTX/background.png",
        "EdgeTX/background_480x320.png",
    ] {
        card.write(&format!("THEMES/{file}"), "");
    }
    let list = card.open().themes().unwrap();
    let [built_in, night, plain] = &list.themes[..] else {
        panic!("{list:?}");
    };
    assert_eq!(names(&night.pictures.logo), ["Logo.PNG"]);
    let screenshots = ["Screenshot1.png", "screenshot2.png", "screenshot10.png"];
    assert_eq!(names(&night.pictures.screenshots), screenshots);
    assert!(plain.pictures.screenshots.is_empty() && plain.pictures.logo.is_none());

    let background = |theme, board| {
        let path = list.background(theme, radio(board)).unwrap();
        let path = path.strip_prefix(card.0.join("THEMES")).unwrap();
        path.to_str().unwrap().replace('\\', "/")
    };
    assert_eq!(background(night, "t15"), "Night/background_480x320.png");
    assert_eq!(background(night, "tx16smk3"), "Night/background.png");
    // As the simulated T15 and TX16S MK3 do it.
    assert_eq!(background(built_in, "t15"), "EdgeTX/background_480x320.png");
    assert_eq!(background(built_in, "tx16smk3"), "EdgeTX/background.png");
    assert_eq!(background(plain, "t15"), "EdgeTX/background.png");
    assert_eq!(plain.pictures.background(radio("t15")), None);
    fs::remove_file(card.0.join("THEMES/EdgeTX/background.png")).unwrap();
    let list = card.open().themes().unwrap();
    assert_eq!(list.background(&list.themes[2], radio("t15")), None);

    let none = ThemePictures::among([("background_axb.png", 1), ("screenshot-1.png", 2)]);
    assert!(none.screenshots.is_empty() && none.background(radio("t15")).is_none());
}

#[test]
fn a_new_theme_can_be_chosen_without_losing_changes() {
    let card = TestCard::new("themes-new");
    let open = card.open();
    let mut file = open.radio_file().unwrap();
    let night = RadioValue::Choice("Night".into());
    let lake = RadioValue::Choice("Lake".into());
    assert!(file.set(&["selectedTheme"], &lake).is_err());
    let before = file.settings();
    let selected = || open.themes().unwrap().selected(&before).folder.clone();
    assert_eq!(selected(), "EdgeTX");
    card.theme("Night", "Night");
    // The settings don't know yet that the card has it now.
    assert_eq!(selected(), "Night");
    fs::remove_dir_all(card.0.join("THEMES/Night")).unwrap();
    card.theme("Lake", "Lake");
    open.update_choices(&mut file);
    assert!(!file.has_changes());
    file.set(&["selectedTheme"], &lake).unwrap();
    card.theme("Night", "Night");
    open.update_choices(&mut file);
    assert!(file.has_changes());
    let chosen = file.settings();
    let value = |settings: &tx_workshop_model::RadioSettings| {
        settings.setting(&["selectedTheme"]).unwrap().value.clone()
    };
    assert_eq!(value(&before), "Night (not on this card)");
    assert_eq!(value(&chosen), "Lake");
    file.set(&["selectedTheme"], &night).unwrap();
    assert!(!file.has_changes());
}

/// macOS gives the letters of names on cards in pieces.
#[cfg(target_os = "macos")]
#[test]
fn counts_letters_as_they_are_on_the_card() {
    let card = TestCard::new("letters");
    let pieces = "u\u{308}".repeat(30);
    assert!(pieces.len() > MAX_THEME_FOLDER_BYTES);
    card.theme(&pieces, "Umlauts");
    let list = card.open().themes().unwrap();
    assert_eq!(list.themes[1].theme.name, "Umlauts");
    assert!(list.left_out.is_empty());
}
