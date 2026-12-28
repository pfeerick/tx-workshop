// SPDX-License-Identifier: GPL-3.0-or-later

//! What is on a card that the radio's settings can name: its themes and models.

use crate::card::Card;
use crate::theme::theme_names;

/// What to choose from. The names are as they were when the card was read.
#[derive(Clone, Debug)]
pub(crate) struct OnCard {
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
            themes: theme_names(card.folder()),
            models: models.collect(),
        }
    }
}
