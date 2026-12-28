// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use tx_workshop_archive::{ArchiveFile, ArchiveList, key};
use tx_workshop_card::Contents;
use tx_workshop_model::{Theme, ThemePictures, ThemeProblem};

/// What a theme's folder has to have.
pub(crate) const THEME_FILE: &str = "theme.yml";

/// The themes that EdgeTX offers.
#[derive(Clone, Debug)]
pub struct Gallery {
    /// Sorted by name.
    pub themes: Vec<GalleryTheme>,
    /// Folders with something that a radio can't use as a theme.
    pub left_out: Vec<(String, ThemeProblem)>,
    /// When EdgeTX last changed the collection.
    pub published: Option<jiff::Timestamp>,
}

/// One of them. Only the name and the colours are here for sure.
#[derive(Clone, Debug)]
pub struct GalleryTheme {
    pub theme: Theme,
    /// The name of its folder in the collection.
    pub folder: String,
    pub pictures: ThemePictures<ThemeFile>,
    /// All of its files, in the order of the collection.
    pub files: Vec<ThemeFile>,
    pub(crate) source: Arc<Source>,
}

/// A file of a theme in the collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeFile {
    /// Its name in the theme's folder.
    pub name: String,
    pub(crate) file: ArchiveFile,
}

/// One version of the collection, which is a zip on GitHub.
#[derive(Debug)]
pub(crate) struct Source {
    pub list: ArchiveList,
    /// The server's name for this version.
    pub tag: Option<String>,
}

impl ThemeFile {
    pub fn bytes(&self) -> u64 {
        self.file.size
    }

    pub(crate) fn contents(&self) -> Contents {
        Contents {
            size: self.file.size,
            crc: self.file.crc,
        }
    }
}

impl GalleryTheme {
    /// How much space it takes.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(ThemeFile::bytes).sum()
    }

    /// What its author wrote about it, if there is anything. Some say here who
    /// may use it for what.
    pub fn notes(&self) -> impl Iterator<Item = &ThemeFile> {
        self.files.iter().filter(|file| {
            let name = file.name.to_ascii_lowercase();
            let (name, kind) = name.split_once('.').unwrap_or((&name, "txt"));
            ["readme", "license", "licence", "copying"].contains(&name)
                && ["txt", "md"].contains(&kind)
        })
    }
}

/// A folder in the collection with a `theme.yml`.
pub(crate) struct Folder {
    pub name: String,
    pub files: Vec<ThemeFile>,
}

impl Folder {
    pub fn theme_file(&self) -> Option<&ThemeFile> {
        let is_it = |file: &&ThemeFile| file.name.eq_ignore_ascii_case(THEME_FILE);
        self.files.iter().find(is_it)
    }

    /// The folders with themes in the collection.
    pub fn all(list: &ArchiveList) -> Vec<Folder> {
        let mut folders: Vec<Folder> = Vec::new();
        for file in list.files() {
            // Radios don't look into folders of folders.
            let names: Vec<_> = file.path.names().collect();
            let [top, folder, name] = names[..] else {
                continue;
            };
            if !top.eq_ignore_ascii_case("THEMES") || folder.starts_with('.') {
                continue;
            }
            let new = ThemeFile {
                name: name.to_owned(),
                file: file.clone(),
            };
            // It is one folder on a card if only the capitals differ.
            let mut same = (folders.iter_mut()).filter(|own| key(&own.name) == key(folder));
            match same.next() {
                Some(own) => own.files.push(new),
                None => folders.push(Folder {
                    name: folder.to_owned(),
                    files: vec![new],
                }),
            }
        }
        folders.retain(|folder| folder.theme_file().is_some());
        folders
    }
}

impl Gallery {
    /// `read` gives the contents of a folder's `theme.yml`.
    pub(crate) fn new<E>(
        source: &Arc<Source>,
        published: Option<jiff::Timestamp>,
        read: impl Fn(&ThemeFile) -> Result<Vec<u8>, E>,
    ) -> Result<Gallery, E> {
        let (mut themes, mut left_out) = (Vec::<GalleryTheme>::new(), Vec::new());
        for folder in Folder::all(&source.list) {
            let Some(file) = folder.theme_file() else {
                continue;
            };
            let before = (themes.iter())
                .map(|other: &GalleryTheme| (other.folder.as_str(), other.theme.name.as_str()));
            match Theme::read_in(&folder.name, &read(file)?, before) {
                Ok(theme) => themes.push(GalleryTheme {
                    theme,
                    pictures: ThemePictures::among(
                        folder.files.iter().map(|file| (&file.name, file.clone())),
                    ),
                    folder: folder.name,
                    files: folder.files,
                    source: Arc::clone(source),
                }),
                Err(problem) => left_out.push((folder.name, problem)),
            }
        }
        themes.sort_by_cached_key(|theme| (theme.theme.name.to_lowercase(), theme.folder.clone()));
        Ok(Gallery {
            themes,
            left_out,
            published,
        })
    }
}
