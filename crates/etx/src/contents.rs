// SPDX-License-Identifier: GPL-3.0-or-later

//! What of a card belongs in an `.etx` file, and under which name.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::time::SystemTime;

use tx_workshop_archive::{CardPath, NewFile, key};
use tx_workshop_model::{Card, Model, RadioSettings, RadioType, read_all_settled};

use crate::checklists::{self, Checklist, beside, new_file};
use crate::error::{AtPath, Error, Result};
use crate::file::limit;

/// The files, by [`CardPath::key`].
pub type Files = BTreeMap<String, NewFile>;

#[derive(Debug, Default)]
pub struct Contents {
    pub files: Files,
    pub models: Vec<Entry>,
    /// The keys of the places in the folder that `files` come from.
    pub places: HashSet<String>,
    /// The names of pictures that models have, but the folder doesn't.
    pub missing_pictures: BTreeSet<String>,
    /// The files of models that have nothing in them.
    pub left_out: Vec<String>,
}

/// What this needs to know about a model.
#[derive(Debug)]
pub struct Entry {
    pub file: String,
    pub name: String,
    /// The names that its picture can have. None if it has no picture, or if the
    /// radio shows none.
    pictures: Vec<String>,
    pub checklist: Option<Checklist>,
}

/// A file that was read.
#[derive(Debug)]
pub struct Read {
    pub contents: Vec<u8>,
    pub changed: SystemTime,
}

impl Contents {
    /// Collects the files of a working folder. `others` are the ones to keep that
    /// belong to no model.
    pub fn of_folder(card: &Card, others: &[CardPath]) -> Result<Contents> {
        let mut contents = Contents::collect(card, false)?;
        contents.add_others(card, others)?;
        Ok(contents)
    }

    /// Collects the files of a card that a radio may be writing. Leaves out models
    /// that have nothing in them.
    pub fn of_card(card: &Card) -> Result<Contents> {
        Contents::collect(card, true)
    }

    fn collect(card: &Card, is_card: bool) -> Result<Contents> {
        let models = card.numbered_model_files()?;
        let mut paths = vec!["RADIO/radio.yml".to_owned()];
        paths.extend(models.iter().map(|file| format!("MODELS/{file}")));
        let labels = find(&names_in(card, "MODELS")?, "labels.yml").map(str::to_owned);
        paths.extend(labels.iter().map(|name| format!("MODELS/{name}")));

        let mut read = read_all(card, &paths, is_card)?.into_iter();
        let mut contents = Contents::default();
        let settings = read.next().filter(|file| !is_blank(&file.contents));
        let settings = settings.ok_or_else(|| Error::NoSettings(card.folder().to_owned()))?;
        let radio_settings = RadioSettings::from_bytes(&settings.contents);
        let radio = radio_settings.radio();
        contents.add_from("RADIO/radio.yml", "RADIO/radio.yml", settings);
        for (file, model_file) in models.into_iter().zip(&mut read) {
            if is_blank(&model_file.contents) {
                if !is_card {
                    return Err(Error::EmptyModel(file));
                }
                contents.left_out.push(file);
                continue;
            }
            let model = Model::from_bytes(&file, model_file.contents.clone());
            let place = format!("MODELS/{file}");
            let path = format!("MODELS/{}", file.to_ascii_lowercase());
            contents.add_from(&place, &path, model_file);
            let setup = model.setup(radio_settings.hardware().radio);
            contents.models.push(Entry {
                name: setup.name,
                pictures: picture_files(setup.picture, radio),
                file,
                checklist: None,
            });
        }
        if let Some((name, labels)) = labels.zip(read.next())
            && radio.is_none_or(RadioType::has_labels)
        {
            let place = format!("MODELS/{name}");
            // The radio makes a new one.
            if is_blank(&labels.contents) {
                contents.places.insert(key(&place));
            } else {
                contents.add_from(&place, "MODELS/labels.yml", labels);
            }
        }
        contents.add_checklists(card)?;
        contents.add_pictures(card)?;
        Ok(contents)
    }

    fn add_from(&mut self, place: &str, path: &str, file: Read) {
        if let Some(path) = CardPath::parse(path) {
            self.places.insert(key(place));
            self.add(NewFile {
                path,
                contents: file.contents,
                changed: file.changed,
            });
        }
    }

    /// Whether the file is now there. It isn't if another one has its name.
    fn add(&mut self, new: NewFile) -> bool {
        match self.files.get(&new.path.key()) {
            Some(old) => old.contents == new.contents,
            None => self.files.insert(new.path.key(), new).is_none(),
        }
    }

    fn add_checklists(&mut self, card: &Card) -> Result<()> {
        let mut models = std::mem::take(&mut self.models);
        checklists::find_all(card, &mut models)?;
        for (model, name) in models.iter().zip(checklists::names(&models)) {
            if let Some(checklist) = &model.checklist
                && let Some(path) = name.and_then(|name| path_in("MODELS", &name))
            {
                self.places
                    .insert(key(&format!("MODELS/{}", checklist.name)));
                self.add(new_file(path, checklist));
            }
        }
        self.models = models;
        Ok(())
    }

    /// Adds the picture of each model, under the name that the model has for it.
    fn add_pictures(&mut self, card: &Card) -> Result<()> {
        let there = names_in(card, "IMAGES")?;
        let pictures = self.models.iter().map(|model| model.pictures.clone());
        for pictures in pictures.collect::<Vec<_>>() {
            let found = pictures.iter().find_map(|name| {
                let place = format!("IMAGES/{}", find(&there, name)?);
                Some((path_in("IMAGES", name)?, place))
            });
            match found {
                Some((path, _)) if self.files.contains_key(&path.key()) => {}
                Some((path, place)) => {
                    if let Some(file) = read(&card.folder().join(&place))? {
                        self.add_from(&place, path.as_str(), file);
                    }
                }
                None => self.missing_pictures.extend(pictures.into_iter().next()),
            }
        }
        Ok(())
    }

    /// Adds files that belong to no model, those that are still there. One gets
    /// another name if a model's file has its name, or if a radio would now show
    /// it as the checklist of a model.
    pub fn add_others(&mut self, card: &Card, others: &[CardPath]) -> Result<()> {
        for path in others {
            let Some(file) = read(&card.folder().join(path.as_str()))? else {
                continue;
            };
            let is_checklist = |path: &String| {
                let name = path.strip_prefix("MODELS/");
                name.is_some_and(|name| checklists::is_by_name(name, &self.models))
            };
            let is_free = |path: &CardPath| {
                let old = self.files.get(&path.key());
                old.is_none_or(|old| old.contents == file.contents)
            };
            let names = beside(path.as_str()).filter(|name| !is_checklist(name));
            let path = names.map_while(|name| CardPath::parse(&name)).find(is_free);
            if let Some(path) = path {
                self.add(NewFile {
                    path,
                    contents: file.contents,
                    changed: file.changed,
                });
            }
        }
        Ok(())
    }
}

/// Whether two sets have the same files, whatever their dates.
pub fn are_same(a: &Files, b: &Files) -> bool {
    a.len() == b.len()
        && (a.values().zip(b.values())).all(|(a, b)| a.path == b.path && a.contents == b.contents)
}

/// Whether a file has nothing in it. A radio that loses power can leave one that
/// is empty or full of zeros.
pub fn is_blank(contents: &[u8]) -> bool {
    (contents.iter()).all(|byte| *byte == 0 || byte.is_ascii_whitespace())
}

/// Where a picture can be in `IMAGES`. Two places if the radio isn't known.
fn picture_files(picture: String, radio: Option<&RadioType>) -> Vec<String> {
    let with_ending = format!("{picture}.bmp");
    match radio {
        _ if picture.is_empty() => Vec::new(),
        Some(radio) if radio.has_colour_screen => vec![picture],
        Some(radio) if radio.has_model_pictures() => vec![with_ending],
        Some(_) => Vec::new(),
        None => vec![picture, with_ending],
    }
}

/// `None` for a name that a file can't have, or that macOS uses for its own files,
/// which [`Archive`](tx_workshop_archive::Archive) skips. Names of models can have
/// anything in them.
pub fn path_in(folder: &str, name: &str) -> Option<CardPath> {
    let path = CardPath::parse(&format!("{folder}/{name}"));
    path.filter(|_| !name.contains('/') && !name.starts_with("._"))
}

/// Cards don't tell capitals from small letters. The computer's own file system
/// may have both, though.
fn find<'a>(names: &'a [String], name: &str) -> Option<&'a str> {
    let exact = names.iter().find(|there| *there == name);
    let any = || names.iter().find(|there| key(there) == key(name));
    exact.or_else(any).map(String::as_str)
}

/// The names of the files in one of the card's folders, in a fixed order. None
/// without the folder.
fn names_in(card: &Card, folder: &str) -> Result<Vec<String>> {
    let folder = card.folder().join(folder);
    let entries = match fs::read_dir(&folder) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.at(&folder)?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.at(&folder)?;
        if entry.path().is_file()
            && let Ok(name) = entry.file_name().into_string()
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Reads files that have to be there. On a card, waits until none changes any
/// more.
fn read_all(card: &Card, paths: &[String], is_card: bool) -> Result<Vec<Read>> {
    let paths: Vec<_> = (paths.iter())
        .map(|path| card.folder().join(path))
        .collect();
    let dates = paths.iter().map(|path| changed(path));
    let dates = dates.collect::<Result<Vec<_>>>()?;
    let contents = match is_card {
        true => read_all_settled(&paths)?,
        false => {
            let contents = paths.iter().map(|path| fs::read(path).at(path));
            contents.collect::<Result<_>>()?
        }
    };
    let files = contents.into_iter().zip(dates);
    Ok(files
        .map(|(contents, changed)| Read { contents, changed })
        .collect())
}

/// Reads a file, or returns `None` if it isn't there.
pub fn read(path: &Path) -> Result<Option<Read>> {
    if !path.is_file() {
        return Ok(None);
    }
    let changed = changed(path)?;
    let contents = fs::read(path).at(path)?;
    Ok(Some(Read { contents, changed }))
}

/// When a file was changed. Fails if it is too large to be read.
fn changed(path: &Path) -> Result<SystemTime> {
    let metadata = fs::metadata(path).at(path)?;
    if metadata.len() > limit(path) {
        return Err(Error::TooLarge(path.to_owned()));
    }
    Ok(metadata.modified().unwrap_or_else(|_| SystemTime::now()))
}

/// Writes a new file into a working folder.
pub fn put(folder: &Path, file: &NewFile) -> Result<()> {
    let path = folder.join(file.path.as_str());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).at(parent)?;
    }
    let mut new = fs::File::create_new(&path).at(&path)?;
    new.write_all(&file.contents).at(&path)?;
    // Not every file system lets us.
    let _ = new.set_modified(file.changed);
    Ok(())
}
