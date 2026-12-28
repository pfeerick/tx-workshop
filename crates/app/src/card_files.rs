// SPDX-License-Identifier: GPL-3.0-or-later

//! What a card has beside its models that a model's screens can show.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use tx_workshop_model::{Card, FileKind, RadioSettings, RadioType, ThemeColours, WidgetTypes};

#[derive(Clone)]
pub struct CardFiles {
    folder: Option<PathBuf>,
    pub widgets: Arc<WidgetTypes>,
    pub theme: ThemeColours,
    /// Those that a telemetry screen can have.
    pub telemetry_scripts: Vec<String>,
}

impl CardFiles {
    pub fn read(card: &Card, settings: &RadioSettings) -> CardFiles {
        CardFiles {
            folder: Some(card.folder().to_owned()),
            widgets: Arc::new(card.widget_types(settings.hardware().radio)),
            theme: card.theme_colours(settings),
            telemetry_scripts: (card.file_list(FileKind::TelemetryScript, settings))
                .map_or_else(|_| Vec::new(), |scripts| scripts.names),
        }
    }

    /// What a radio has without a card.
    pub fn none(radio: &'static RadioType) -> CardFiles {
        CardFiles {
            folder: None,
            widgets: Arc::new(WidgetTypes::built_in(radio)),
            theme: ThemeColours::default(),
            telemetry_scripts: Vec::new(),
        }
    }

    /// The names of the files in a folder of the card, such as `/IMAGES`.
    pub fn names_in(&self, folder: &str) -> Vec<String> {
        let Some(card) = &self.folder else {
            return Vec::new();
        };
        // A script names the folder, so it must not lead out of the card.
        let parts = Path::new(folder).components();
        let parts = parts.filter(|part| matches!(part, Component::Normal(_)));
        let files = fs::read_dir(card.join(parts.collect::<PathBuf>()));
        let files = files.into_iter().flatten().flatten();
        let files = files.filter(|file| file.path().is_file());
        let names = files.filter_map(|file| file.file_name().into_string().ok());
        // macOS adds files that start with a dot to SD cards.
        let mut names: Vec<_> = names.filter(|name| !name.starts_with('.')).collect();
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_card::TestCard;

    #[test]
    fn lists_only_files_on_the_card() {
        let card = TestCard::new();
        let images = card.folder.join("IMAGES");
        fs::create_dir_all(images.join("more")).unwrap();
        for name in ["b.png", "A.png", "._b.png"] {
            fs::write(images.join(name), "").unwrap();
        }
        let card = Card::open(&card.folder).unwrap();
        let files = CardFiles::read(&card, &card.radio_settings().unwrap());
        assert_eq!(files.names_in("/IMAGES"), ["A.png", "b.png"]);
        assert_eq!(files.names_in("/RADIO/../IMAGES").len(), 0);
        assert_eq!(files.names_in("/../IMAGES"), ["A.png", "b.png"]);
        assert_eq!(files.names_in("/NONE").len(), 0);
    }
}
