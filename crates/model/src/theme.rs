// SPDX-License-Identifier: GPL-3.0-or-later

//! The themes of radios with colour: what is in a theme's file, which pictures
//! come with it, and which themes a card has.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io::{self, ErrorKind::NotFound};
use std::path::{Path, PathBuf};

use crate::card::Card;
use crate::colour::ThemeColours;
use crate::error::Error;
use crate::radio::RadioSettings;
use crate::radios::RadioType;
use crate::text::{as_radio_reads, find, parse, split_lines};

/// The theme that every radio with colours has, without a file on the card.
pub(crate) const BUILT_IN_THEME: &str = "EdgeTX Default";
/// The radio cuts off the rest of a theme's name, also in its settings.
pub(crate) const THEME_NAME_BYTES: usize = 26;
const AUTHOR_BYTES: usize = 50;
const INFO_BYTES: usize = 255;
/// The radio doesn't find a theme in a folder with a longer name.
pub const MAX_THEME_FOLDER_BYTES: usize = 64;

/// The folder for themes on a card.
const THEMES: &str = "THEMES";
/// The folder in it with the pictures for the built-in theme.
const BUILT_IN_FOLDER: &str = "EdgeTX";
const THEME_FILE: &str = "theme.yml";

/// What a theme's file says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    /// What the radio's settings call it.
    pub name: String,
    pub author: String,
    /// A few words about it.
    pub info: String,
    pub colours: ThemeColours,
}

/// The theme that is built into the radio.
impl Default for Theme {
    fn default() -> Theme {
        Theme {
            name: BUILT_IN_THEME.to_owned(),
            author: String::new(),
            info: String::new(),
            colours: ThemeColours::default(),
        }
    }
}

/// Why a theme can't be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeProblem {
    /// Its folder has no `theme.yml`, or it can't be read.
    NoFile,
    NoName,
    /// The radio would cut off a part of a letter.
    CutName,
    /// Its name or that of its folder isn't written in UTF-8, so the app couldn't
    /// name it to the radio.
    BadName,
    /// The name of the built-in theme, which the radio then uses.
    BuiltInName,
    /// The theme in another folder, which is named here, has the same name. The
    /// radio uses that one.
    SameName(String),
    /// The radio doesn't look into a folder with such a long name.
    LongFolder,
}

/// Says it in a sentence.
impl fmt::Display for ThemeProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeProblem::NoFile => write!(f, "It has no file {THEME_FILE} that can be read."),
            ThemeProblem::NoName => write!(f, "Its {THEME_FILE} has no name for it."),
            ThemeProblem::CutName => write!(
                f,
                "Its name has more than {THEME_NAME_BYTES} bytes, and the radio would cut it in \
                 the middle of a letter."
            ),
            ThemeProblem::BadName => {
                write!(f, "Its name has letters that can't be read.")
            }
            ThemeProblem::BuiltInName => {
                write!(f, "It has the same name as the radio's own theme.")
            }
            ThemeProblem::SameName(folder) => write!(
                f,
                "It has the same name as the theme in the folder {folder}, which the radio uses."
            ),
            ThemeProblem::LongFolder => write!(
                f,
                "The name of its folder has more than {MAX_THEME_FOLDER_BYTES} bytes, so the \
                 radio doesn't find it."
            ),
        }
    }
}

impl Theme {
    /// Reads the `theme.yml` of a folder in `THEMES` as the radio does. `before`
    /// are the folders of the themes found before it, with the themes' names,
    /// because the radio takes the first of two with the same name.
    pub fn read_in<'a>(
        folder: &str,
        bytes: &[u8],
        mut before: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> Result<Theme, ThemeProblem> {
        let theme = Theme::read(bytes)?;
        if folder.len() > MAX_THEME_FOLDER_BYTES {
            return Err(ThemeProblem::LongFolder);
        }
        match before.find(|(_, name)| *name == theme.name) {
            Some((other, _)) => Err(ThemeProblem::SameName(other.to_owned())),
            None => Ok(theme),
        }
    }

    /// Reads a `theme.yml` as the radio does.
    pub fn read(bytes: &[u8]) -> Result<Theme, ThemeProblem> {
        let lines = split_lines(bytes);
        let nodes = parse(&lines);
        let text = |key: &str, longest: usize| {
            let node = find(&nodes, "summary")?.child(key)?;
            let start = node.value.as_ref()?.start;
            let mut text = as_radio_reads(&lines[node.line].text[start..])?;
            text.truncate(longest);
            Some(text)
        };
        let name = text("name", THEME_NAME_BYTES).filter(|name| !name.is_empty());
        let name = name.ok_or(ThemeProblem::NoName)?;
        let name = String::from_utf8(name).map_err(|problem| {
            // Cut in the middle of a letter, it could only be written in pieces.
            let is_cut = problem.as_bytes().len() == THEME_NAME_BYTES
                && problem.utf8_error().error_len().is_none();
            match is_cut {
                true => ThemeProblem::CutName,
                false => ThemeProblem::BadName,
            }
        })?;
        if name == BUILT_IN_THEME {
            return Err(ThemeProblem::BuiltInName);
        }
        let for_people = |key, longest| {
            let text = text(key, longest).unwrap_or_default();
            // The last letter may be cut.
            let text = String::from_utf8_lossy(&text);
            text.trim_end_matches('\u{FFFD}').trim().to_owned()
        };
        Ok(Theme {
            name,
            author: for_people("author", AUTHOR_BYTES),
            info: for_people("info", INFO_BYTES),
            colours: ThemeColours::read(&lines, &nodes),
        })
    }
}

/// The pictures of a theme. `T` is where each one is, such as a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemePictures<T> {
    /// What the radio shows in its list of themes.
    pub logo: Option<T>,
    /// By their numbers. There is no rule for how many there are, or for their
    /// size.
    pub screenshots: Vec<T>,
    /// By the size of the screen that each is for. `None` is for any.
    backgrounds: Vec<(Option<(u16, u16)>, T)>,
}

impl<T> ThemePictures<T> {
    /// Finds them among the files in a theme's folder, by their names.
    pub fn among<N: AsRef<str>>(files: impl IntoIterator<Item = (N, T)>) -> ThemePictures<T> {
        let (mut logo, mut backgrounds, mut screenshots) = (None, Vec::new(), Vec::new());
        for (name, place) in files {
            // Cards don't tell small letters from capitals.
            let name = name.as_ref().to_ascii_lowercase();
            let Some(name) = name.strip_suffix(".png") else {
                continue;
            };
            if name == "logo" {
                logo = Some(place);
            } else if name == "background" {
                backgrounds.push((None, place));
            } else if let Some(size) = name.strip_prefix("background_") {
                let size = size
                    .split_once('x')
                    .and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)));
                backgrounds.extend(size.map(|size| (Some(size), place)));
            } else if let Some(number) = name.strip_prefix("screenshot") {
                screenshots.extend(number.parse::<u32>().ok().map(|number| (number, place)));
            }
        }
        screenshots.sort_by_key(|(number, _)| *number);
        ThemePictures {
            logo,
            screenshots: screenshots.into_iter().map(|(_, place)| place).collect(),
            backgrounds,
        }
    }

    /// The theme's own picture behind the radio's main screens. `None` if it has
    /// none that the radio would use.
    pub fn background(&self, radio: &RadioType) -> Option<&T> {
        let for_screen = self.background_for(Some(radio.screen));
        for_screen.or_else(|| self.background_for(None))
    }

    fn background_for(&self, screen: Option<(u16, u16)>) -> Option<&T> {
        let mut backgrounds = self.backgrounds.iter();
        let (_, place) = backgrounds.find(|(size, _)| *size == screen)?;
        Some(place)
    }
}

/// A theme that the radio with a card can use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardTheme {
    pub theme: Theme,
    /// The name of its folder in `THEMES`. The built-in theme only has pictures
    /// there, if anything.
    pub folder: String,
    pub pictures: ThemePictures<PathBuf>,
}

/// The themes of a radio with its card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeList {
    /// The built-in one first, then those on the card by name.
    pub themes: Vec<CardTheme>,
    /// Folders with something that the radio can't use as a theme.
    pub left_out: Vec<(String, ThemeProblem)>,
}

impl ThemeList {
    /// The theme that the radio uses with these settings, which is the built-in
    /// one if the card doesn't have the one that they name.
    pub fn selected(&self, settings: &RadioSettings) -> &CardTheme {
        let name = settings.selected_theme();
        let selected = self.themes.iter().find(|theme| theme.theme.name == name);
        selected.unwrap_or(&self.themes[0])
    }

    /// The picture that the radio shows behind its main screens. `None` if there
    /// is only a colour, which is [`Colour::BACKGROUND`](crate::Colour::BACKGROUND).
    pub fn background<'a>(&'a self, theme: &'a CardTheme, radio: &RadioType) -> Option<&'a Path> {
        // For other themes, the built-in one's pictures for one size don't count.
        let usual = self.themes[0].pictures.background_for(None);
        let own = theme.pictures.background(radio);
        own.or(usual).map(PathBuf::as_path)
    }
}

impl Card {
    /// The themes that a radio with colour can use with this card, with their
    /// pictures. An error means that the card can't be read.
    pub fn themes(&self) -> Result<ThemeList, Error> {
        let folder = self.folder().join(THEMES);
        let (found, left_out, error) = find_themes(self.folder());
        // Without the card, there would be no themes to speak of.
        let has_none = |e: &io::Error| e.kind() == NotFound && self.folder().is_dir();
        if let Some(e) = error.filter(|e| !has_none(e)) {
            return Err(Error::io(&folder, e));
        }
        let built_in = (BUILT_IN_FOLDER.to_owned(), Theme::default());
        let themes = [built_in].into_iter().chain(found);
        Ok(ThemeList {
            themes: themes
                .map(|(name, theme)| CardTheme {
                    theme,
                    pictures: pictures_in(&folder.join(&name)),
                    folder: name,
                })
                .collect(),
            left_out,
        })
    }
}

type Found = (
    Vec<(String, Theme)>,
    Vec<(String, ThemeProblem)>,
    Option<io::Error>,
);

/// The card's themes with the names of their folders, sorted by their own names,
/// the folders with something else, and why there may be more.
fn find_themes(card: &Path) -> Found {
    let (mut themes, mut left_out) = (Vec::<(String, Theme)>::new(), Vec::new());
    let mut error = None;
    let entries = match fs::read_dir(card.join(THEMES)) {
        Ok(entries) => entries,
        Err(e) => return (themes, left_out, Some(e)),
    };
    // The radio takes the first of two with the same name, in this order.
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                error = Some(e);
                break;
            }
        };
        let name = entry.file_name();
        let folder = name.to_string_lossy().into_owned();
        // This also leaves out what macOS adds.
        if folder.starts_with('.') || !entry.path().is_dir() {
            continue;
        }
        let before = (themes.iter()).map(|(folder, theme)| (folder.as_str(), theme.name.as_str()));
        let theme = match fs::read(entry.path().join(THEME_FILE)) {
            Ok(_) if name.to_str().is_none() => Err(ThemeProblem::BadName),
            Ok(bytes) => Theme::read_in(&on_card(&folder), &bytes, before),
            Err(_) if folder.eq_ignore_ascii_case(BUILT_IN_FOLDER) => continue,
            Err(_) => Err(ThemeProblem::NoFile),
        };
        match theme {
            Ok(theme) => themes.push((folder, theme)),
            Err(problem) => left_out.push((folder, problem)),
        }
    }
    themes.sort_by(|(_, a), (_, b)| a.name.cmp(&b.name));
    left_out.sort_by(|(a, _), (b, _)| a.cmp(b));
    (themes, left_out, error)
}

/// A folder's name as it is on the card, where the radio reads it. macOS gives an
/// accented letter in pieces, which makes a name longer than it is.
fn on_card(folder: &str) -> String {
    #[cfg(target_os = "macos")]
    let folder = unicode_normalization::UnicodeNormalization::nfc(folder);
    #[cfg(not(target_os = "macos"))]
    let folder = folder.chars();
    folder.collect()
}

/// The name of the theme that the radio looks for, by its setting for it.
pub(crate) fn theme_in_use(setting: &str) -> &str {
    match setting {
        "" => BUILT_IN_THEME,
        _ => &setting[..setting.floor_char_boundary(THEME_NAME_BYTES)],
    }
}

/// The names of the card's themes, without the built-in one, as in the radio's
/// list.
pub(crate) fn theme_names(card: &Path) -> Vec<String> {
    let (themes, ..) = find_themes(card);
    themes.into_iter().map(|(_, theme)| theme.name).collect()
}

/// The colours of the card's theme with this name, or else of the built-in one.
pub(crate) fn theme_colours(card: &Path, name: &str) -> ThemeColours {
    let (themes, ..) = find_themes(card);
    let mut themes = themes.into_iter().map(|(_, theme)| theme);
    let found = themes.find(|theme| theme.name == name);
    found.unwrap_or_default().colours
}

/// None if the folder isn't there.
fn pictures_in(folder: &Path) -> ThemePictures<PathBuf> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|file| file.path()).filter(|path| path.is_file());
    ThemePictures::among(files.map(|path| {
        let name = path.file_name().map(OsStr::to_string_lossy);
        (name.unwrap_or_default().into_owned(), path)
    }))
}
