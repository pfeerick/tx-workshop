// SPDX-License-Identifier: GPL-3.0-or-later

//! What a card has beside its models that a model's screens can show. It is all
//! read at once, away from the screens, because cards can be slow.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use tx_workshop_model::{
    Card, FileKind, FileList, RadioSettings, RadioType, ThemeColours, WidgetSettingKind,
    WidgetTypes,
};

const KINDS: [FileKind; 5] = [
    FileKind::Track,
    FileKind::FunctionScript,
    FileKind::LightScript,
    FileKind::TelemetryScript,
    FileKind::Picture,
];

#[derive(Clone)]
pub struct CardFiles {
    pub widgets: Arc<WidgetTypes>,
    pub theme: ThemeColours,
    /// The folder that the lists of tracks are for.
    voice_folder: &'static str,
    card: Option<Card>,
    /// Whether that is the working folder of an `.etx` file.
    is_etx: bool,
    /// The files in the folder of the models' pictures.
    pictures: Arc<Vec<String>>,
    /// One for each kind that could be read.
    lists: Arc<Vec<(FileKind, FileList)>>,
    /// The files in the folders that widgets name.
    widget_files: Arc<BTreeMap<String, Vec<String>>>,
}

impl CardFiles {
    /// Blocks while it reads the card.
    pub fn read(card: &Card, settings: &RadioSettings) -> CardFiles {
        let widgets = card.widget_types(settings.hardware().radio);
        let settings_of_widgets = widgets.all().iter().flat_map(|own| own.settings.iter());
        let folders = settings_of_widgets
            .flatten()
            .filter_map(|own| match &own.kind {
                WidgetSettingKind::File { folder } => Some(folder.clone()),
                _ => None,
            });
        let widget_files = folders.map(|folder| {
            let names = names_in(card.folder(), &folder);
            (folder, names)
        });
        let lists = KINDS.into_iter();
        let lists = lists.filter_map(|kind| Some((kind, card.file_list(kind, settings).ok()?)));
        CardFiles {
            widget_files: Arc::new(widget_files.collect()),
            theme: card.theme_colours(settings),
            voice_folder: settings.voice_folder(),
            card: Some(card.clone()),
            is_etx: false,
            pictures: Arc::new(names_in(card.folder(), "/IMAGES")),
            lists: Arc::new(lists.collect()),
            widgets: Arc::new(widgets),
        }
    }

    /// The same for the working folder of an `.etx` file, which has pictures but
    /// no other files that a setting can name.
    pub fn read_etx(card: &Card, settings: &RadioSettings) -> CardFiles {
        let mut files = CardFiles::read(card, settings);
        let lists = files.lists.iter();
        let pictures = lists.filter(|(kind, _)| *kind == FileKind::Picture);
        files.lists = Arc::new(pictures.cloned().collect());
        files.is_etx = true;
        files
    }

    pub fn is_etx(&self) -> bool {
        self.is_etx
    }

    /// What a radio has without a card.
    pub fn none(radio: &'static RadioType) -> CardFiles {
        CardFiles {
            widgets: Arc::new(WidgetTypes::built_in(radio)),
            theme: ThemeColours::default(),
            voice_folder: "",
            card: None,
            is_etx: false,
            pictures: Arc::default(),
            lists: Arc::default(),
            widget_files: Arc::default(),
        }
    }

    /// Whether the radio with these settings looks for tracks somewhere else.
    pub fn is_for_another_voice(&self, settings: &RadioSettings) -> bool {
        self.card.is_some() && self.voice_folder != settings.voice_folder()
    }

    /// The files to choose from, or `None` if the card couldn't be read.
    pub fn list(&self, kind: FileKind) -> Option<&FileList> {
        let mut lists = self.lists.iter();
        lists.find(|(own, _)| *own == kind).map(|(_, list)| list)
    }

    /// Says so if the card doesn't have the file that a setting names.
    pub fn missing(&self, kind: FileKind, name: &str) -> Option<String> {
        let list = self.list(kind)?;
        if name.is_empty() || list.find(name).is_some() {
            return None;
        }
        let ending = match kind {
            FileKind::Track => ".wav",
            // A colour radio's setting has it already.
            FileKind::Picture if name.contains('.') => "",
            FileKind::Picture => ".bmp",
            _ => ".lua",
        };
        let place = if self.is_etx { "file" } else { "card" };
        Some(format!(
            "The {place} has no {name}{ending} in {}.",
            list.folder
        ))
    }

    /// The model's picture, if the card has it.
    pub fn picture(&self, name: &str) -> Option<PathBuf> {
        self.list(FileKind::Picture)?.find(name)?;
        let own = match name.contains('.') {
            true => name.to_owned(),
            false => format!("{name}.bmp"),
        };
        let mut files = self.pictures.iter();
        let file = files.find(|file| file.eq_ignore_ascii_case(&own))?;
        Some(self.card.as_ref()?.folder().join("IMAGES").join(file))
    }

    pub fn card(&self) -> Option<&Card> {
        self.card.as_ref()
    }

    /// The names of the files in a folder that a widget's setting names, such as
    /// `/IMAGES`.
    pub fn widget_files(&self, folder: &str) -> &[String] {
        self.widget_files.get(folder).map_or(&[], Vec::as_slice)
    }
}

fn names_in(card: &Path, folder: &str) -> Vec<String> {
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
        let names = |folder| names_in(&card.folder, folder);
        assert_eq!(names("/IMAGES"), ["A.png", "b.png"]);
        assert_eq!(names("/RADIO/../IMAGES").len(), 0);
        assert_eq!(names("/../IMAGES"), ["A.png", "b.png"]);
        assert_eq!(names("/NONE").len(), 0);
    }

    #[test]
    fn says_what_the_card_lacks() {
        let card = TestCard::new();
        let folder = card.folder.join("SOUNDS/en");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Hello.WAV"), "").unwrap();
        fs::create_dir_all(card.folder.join("IMAGES")).unwrap();
        fs::write(card.folder.join("IMAGES/Jet.png"), "").unwrap();
        let open = Card::open(&card.folder).unwrap();
        let files = CardFiles::read(&open, &open.radio_settings().unwrap());
        assert_eq!(files.missing(FileKind::Track, ""), None);
        assert_eq!(files.missing(FileKind::Track, "hello"), None);
        let missing = files.missing(FileKind::Track, "bye").unwrap();
        assert_eq!(missing, "The card has no bye.wav in SOUNDS/en.");
        assert!(files.picture("jet.png").unwrap().is_file());
        assert_eq!(files.picture("plane.png"), None);
        // Without a card, there is nothing to say.
        let none = CardFiles::none(open.radio_settings().unwrap().hardware().radio);
        assert_eq!(none.missing(FileKind::Track, "bye"), None);
    }
}
