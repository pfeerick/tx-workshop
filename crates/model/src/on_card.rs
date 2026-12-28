// SPDX-License-Identifier: GPL-3.0-or-later

//! What is on a card that the radio's settings can name: its themes and models.

use std::fs;
use std::path::Path;

use crate::card::Card;
use crate::colour::ThemeColours;

/// The theme that every radio with colours has, without a file on the card.
pub(crate) const BUILT_IN_THEME: &str = "EdgeTX Default";
/// The radio cuts off the rest of a theme's name, also in its settings.
pub(crate) const THEME_NAME_BYTES: usize = 26;

/// What to choose from. The names are as they were when the card was read.
#[derive(Clone, Debug)]
pub(crate) struct OnCard {
    pub card: Card,
    /// Without the built-in one.
    pub themes: Vec<String>,
    pub models: Vec<ModelOnCard>,
}

#[derive(Clone, Debug)]
pub(crate) struct ModelOnCard {
    pub file: String,
    /// The model's own name, or that of its file if it has none. If two have the
    /// same name, each has its file behind it.
    pub name: String,
}

impl OnCard {
    pub fn read(card: &Card) -> OnCard {
        let themes = themes(card.folder()).into_iter();
        let models = card.models().unwrap_or_default();
        let names: Vec<_> = models.iter().map(|model| model.name.clone()).collect();
        let is_alone = |name: &String| names.iter().filter(|other| *other == name).count() == 1;
        let models = models.into_iter().map(|model| ModelOnCard {
            name: match model.name {
                name if name.is_empty() => model.file.clone(),
                name if is_alone(&name) => name,
                name => format!("{name} ({})", model.file),
            },
            file: model.file,
        });
        OnCard {
            card: card.clone(),
            themes: themes.map(|(name, _)| name).collect(),
            models: models.collect(),
        }
    }
}

/// The card's themes by name, as in the radio's list, with their names as the
/// radio reads them. Leaves out those that its settings can't tell from another
/// one: without a name, or with one that a theme before them has too.
pub(crate) fn themes(card: &Path) -> Vec<(String, ThemeColours)> {
    let folders = fs::read_dir(card.join("THEMES"))
        .into_iter()
        .flatten()
        .flatten();
    let mut themes: Vec<_> = folders
        .filter(|folder| !folder.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|folder| fs::read(folder.path().join("theme.yml")).ok())
        .filter_map(|bytes| {
            let (name, colours) = ThemeColours::read(&bytes);
            let mut name = name?;
            name.truncate(THEME_NAME_BYTES);
            // Cut in the middle of a letter, it could only be written in pieces.
            let name = String::from_utf8(name).ok()?;
            Some((name, colours))
        })
        .filter(|(name, _)| !name.is_empty() && name != BUILT_IN_THEME)
        .collect();
    themes.sort_by(|(a, _), (b, _)| a.cmp(b));
    themes.dedup_by(|(a, _), (b, _)| a == b);
    themes
}
