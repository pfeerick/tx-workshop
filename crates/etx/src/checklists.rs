// SPDX-License-Identifier: GPL-3.0-or-later

//! Which model a checklist belongs to, and what it is named.
//!
//! In an `.etx` file, a checklist has the name of its model, so it would be lost
//! when the model gets another name. In a working folder it has the name of the
//! model's file, and gets the model's name only when the file is saved.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::iter::once;

use tx_workshop_archive::{CardPath, NewFile, key};
use tx_workshop_model::Card;

use crate::contents::{Entry, Read, path_in, put, read};
use crate::error::{AtPath, Result};

/// A model's checklist.
#[derive(Debug)]
pub struct Checklist {
    /// Its name in `MODELS`.
    pub name: String,
    pub file: Read,
}

/// The checklists that couldn't keep their name from a zip, by that name as from
/// [`usual`].
pub type Renamed = HashMap<String, String>;

/// Finds the checklist of each model.
pub fn find_all(card: &Card, models: &mut [Entry], renamed: &Renamed) -> Result<()> {
    let mut all = Vec::new();
    for model in &*models {
        if let Some(name) = renamed.get(&usual_file(model)) {
            all.push((Some(name.clone()), true));
            continue;
        }
        let shown = card.checklist(&model.file)?;
        let shown = shown.and_then(|path| Some(path.file_name()?.to_str()?.to_owned()));
        let is_by_name = |shown: &String| usual(shown) == usual_file(model);
        let by_name = shown.as_ref().is_some_and(is_by_name);
        all.push((shown, by_name));
    }
    // A radio also shows the checklist of another model if that happens to have
    // the name of this one's file. It doesn't belong to this one.
    let by_name: HashSet<_> = (all.iter())
        .filter(|(_, by_name)| *by_name)
        .filter_map(|(shown, _)| shown.as_deref().map(key))
        .collect();
    for (model, (shown, is_by_name)) in models.iter_mut().zip(all) {
        let own = shown.filter(|shown| is_by_name || !by_name.contains(&key(shown)));
        if let Some(name) = own
            && let Some(file) = read(&card.folder().join("MODELS").join(&name))?
        {
            model.checklist = Some(Checklist { name, file });
        }
    }
    Ok(())
}

/// The name for each model's checklist in an `.etx` file or on a card. That is the
/// model's name if it is good, because other programs find no other one. If models
/// with the same name have different checklists, theirs are named after their
/// files, or a radio would show one of them for all.
pub fn names(models: &[Entry], is_good: impl Fn(&str) -> bool) -> Vec<Option<String>> {
    let texts = models.iter().map(|model| model.checklist.as_ref());
    let texts: Vec<_> = texts
        .map(|checklist| Some(&*checklist?.file.contents))
        .collect();
    let mut by_name: HashMap<_, HashSet<_>> = HashMap::new();
    for (model, text) in models.iter().zip(&texts) {
        by_name.entry(usual(&model.name)).or_default().insert(*text);
    }
    let mut taken = HashMap::new();
    let mut can_take = |name: &str, text| *taken.entry(key(name)).or_insert(text) == text;
    let own = |model: &Entry| {
        let own = (!model.name.is_empty()).then(|| usual_file(model));
        own.filter(|own| is_good(own))
    };
    let mut names = vec![None; models.len()];
    for ((name, model), text) in names.iter_mut().zip(models).zip(&texts) {
        if text.is_some() && by_name[&usual(&model.name)].len() == 1 {
            *name = own(model).filter(|name| can_take(name, *text));
        }
    }
    for ((name, model), text) in names.iter_mut().zip(models).zip(&texts) {
        if name.is_none() && text.is_some() {
            // Better one that a model without a checklist shows too than one that
            // no radio finds.
            let mut names = beside(&by_file(model));
            let mut names = names.next().into_iter().chain(own(model)).chain(names);
            *name = names.find(|name| can_take(name, *text));
        }
    }
    names
}

/// The most bytes in a checklist's name that a card can't have. Far above what a
/// radio's model has, and far below what [`CardPath`] has room for.
const LONGEST: usize = 100;

/// Whether a zip can have a checklist with this name. A card can't have all of
/// these, such as `trainer:_master.txt`, but Companion writes them and looks for
/// them.
pub fn is_good_in_zip(name: &str) -> bool {
    !name.contains(|c: char| c.is_control() || r"/\".contains(c))
        && !name.starts_with("._")
        && name.len() <= LONGEST
}

/// The name of a file in `MODELS` that can be a checklist, from its whole name in a
/// zip.
pub fn from_zip(name: &str) -> Option<&str> {
    let (folder, name) = name.split_once('/')?;
    let is_checklist = folder.eq_ignore_ascii_case("MODELS")
        && !name.contains('/')
        && name.to_ascii_lowercase().ends_with(".txt");
    is_checklist.then_some(name)
}

/// The place for a checklist whose name a card can't have. It doesn't end in
/// `.txt`, or it could be the checklist of another model.
pub fn safe_path(name: &str, is_free: impl Fn(&CardPath) -> bool) -> Option<CardPath> {
    let is_bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    // With `_` in front, it isn't the name of a device either.
    let name = format!("_{}.renamed", name.replace(is_bad, "_"));
    let mut paths = beside(&name).map_while(|name| path_in("MODELS", &name));
    paths.find(is_free)
}

/// Whether a radio would show this file in `MODELS` for one of the models because
/// of its name.
pub fn is_by_name(file: &str, models: &[Entry]) -> bool {
    let name = usual(file);
    let mut models = models.iter().filter(|model| !model.name.is_empty());
    models.any(|model| name == usual_file(model))
}

/// Names the checklists in a working folder after the files of their models.
/// `others` are files there that belong to no model, in case one is in the way.
pub fn name_by_file(card: &Card, models: &[Entry], others: &mut [CardPath]) -> Result<()> {
    remove_all(card, models)?;
    for model in models {
        let Some(checklist) = &model.checklist else {
            continue;
        };
        let Some(path) = path_in("MODELS", &by_file(model)) else {
            continue;
        };
        if let Some(other) = others.iter_mut().find(|other| other.key() == path.key()) {
            let from = card.folder().join(other.as_str());
            let mut names = beside(&by_file(model)).filter_map(|name| path_in("MODELS", &name));
            if let Some(free) = names.find(|name| !card.folder().join(name.as_str()).exists()) {
                fs::rename(&from, card.folder().join(free.as_str())).at(from)?;
                *other = free;
            }
        }
        put(card.folder(), &new_file(path, checklist))?;
    }
    Ok(card.set_checklists_by_file(true)?)
}

/// The opposite, for a radio.
pub fn name_by_model(card: &Card, models: &[Entry]) -> Result<()> {
    remove_all(card, models)?;
    let is_good = |name: &str| path_in("MODELS", name).is_some();
    for (model, name) in models.iter().zip(names(models, is_good)) {
        if let Some(checklist) = &model.checklist
            && let Some(path) = name.and_then(|name| path_in("MODELS", &name))
            && !card.folder().join(path.as_str()).exists()
        {
            put(card.folder(), &new_file(path, checklist))?;
        }
    }
    Ok(card.set_checklists_by_file(false)?)
}

fn remove_all(card: &Card, models: &[Entry]) -> Result<()> {
    let checklists = models.iter().filter_map(|model| model.checklist.as_ref());
    let names: HashSet<_> = checklists.map(|checklist| &checklist.name).collect();
    for name in names {
        let path = card.folder().join("MODELS").join(name);
        fs::remove_file(&path).at(path)?;
    }
    Ok(())
}

pub fn new_file(path: CardPath, checklist: &Checklist) -> NewFile {
    NewFile {
        path,
        name: None,
        contents: checklist.file.contents.clone(),
        changed: checklist.file.changed,
    }
}

fn by_file(model: &Entry) -> String {
    let stem = model.file.rsplit_once('.');
    let stem = stem.map_or(&*model.file, |(stem, _)| stem);
    format!("{}.txt", stem.to_ascii_lowercase())
}

/// The name, and then others like it for when it is taken.
pub fn beside(name: &str) -> impl Iterator<Item = String> + use<> {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem.to_owned(), format!(".{extension}")),
        None => (name.to_owned(), String::new()),
    };
    once(name.to_owned()).chain((2..).map(move |n| format!("{stem}-{n}{extension}")))
}

fn usual_file(model: &Entry) -> String {
    format!("{}.txt", usual(&model.name))
}

/// How other programs write a model's name for a checklist. Capitals make no
/// difference to a radio, but only those without accents.
pub fn usual(name: &str) -> String {
    name.to_ascii_lowercase().replace(' ', "_")
}
