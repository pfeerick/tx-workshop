// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};

use tx_workshop_card::{
    CardPath, Change, Contents, Error as CardError, Lookup, NewFile, OnStep, Place, Written,
};
use tx_workshop_model::{Card, MAX_THEME_FOLDER_BYTES, ThemeList};

use crate::error::{AtPath, Error, Result};
use crate::gallery::{GalleryTheme, ThemeFile};
use crate::store::ThemeStore;

/// What putting a theme on a card would do. Making a plan changes nothing, and
/// needs no download.
///
/// A theme that the card has with the same name is brought up to date in its own
/// folder. Files there that aren't in EdgeTX's collection stay.
#[derive(Clone, Debug)]
pub struct Plan {
    card: PathBuf,
    /// The folder on the card, such as `THEMES/Dark`.
    pub folder: CardPath,
    /// Whether the card has a theme with this name already.
    pub is_on_card: bool,
    /// Files that the card doesn't have.
    pub added: Vec<CardPath>,
    /// Files that are different on the card. The person may have changed them,
    /// or they are from an older version of the theme. Copies of them are kept on
    /// the computer.
    pub replaced: Vec<CardPath>,
    changes: Vec<Change<ThemeFile>>,
}

impl Plan {
    /// Compares a theme with a card. `themes` are the card's own, from
    /// [`Card::themes`]. Reads the files of the theme with the same name, so call
    /// it away from the user interface thread.
    pub fn new(theme: &GalleryTheme, card: &Card, themes: &ThemeList) -> Result<Plan> {
        // The first one is built in.
        let mut others = themes.themes.iter().skip(1);
        let same = others.find(|own| own.theme.name == theme.theme.name);
        let mut lookup = Lookup::new(card.folder());
        // A copy of a card on a computer can have names that no card can.
        let on_card = |path: String| CardPath::parse(&path).ok_or(CardError::InTheWay(path));
        let folder = match same {
            Some(own) => on_card(format!("THEMES/{}", own.folder))?,
            None => free_folder(&mut lookup, &theme.folder)?,
        };
        let mut plan = Plan {
            card: card.folder().to_owned(),
            folder,
            is_on_card: same.is_some(),
            added: Vec::new(),
            replaced: Vec::new(),
            changes: Vec::new(),
        };
        for file in &theme.files {
            let path = on_card(format!("{}/{}", plan.folder, file.name))?;
            let (path, old) = match lookup.find(&path)? {
                Place::Free(path) => (path, None),
                Place::File(path) => {
                    let on_card = plan.card.join(path.as_str());
                    (path, Some(Contents::of(&on_card).at(on_card)?))
                }
            };
            if old == Some(file.contents()) {
                continue;
            }
            match old {
                None => plan.added.push(path.clone()),
                Some(_) => plan.replaced.push(path.clone()),
            }
            plan.changes.push(Change {
                path,
                new: Some(NewFile {
                    contents: file.contents(),
                    changed: file.file.changed,
                    source: file.clone(),
                }),
                old,
                keeps_copy: old.is_some(),
            });
        }
        Ok(plan)
    }

    /// Whether the card has all of it already.
    pub fn is_done(&self) -> bool {
        self.changes.is_empty()
    }

    /// How much free space the card needs, and how much it has, in bytes.
    pub fn space(&self) -> Result<(u64, u64)> {
        Ok(tx_workshop_card::space(&self.card, &self.changes)?)
    }

    /// Does it, all of it or nothing. The theme has to be
    /// [downloaded](ThemeStore::download) first. `backups` is a folder on the
    /// computer for copies of files that are replaced. See
    /// [`write`](tx_workshop_card::write()) about cancelling and errors.
    ///
    /// The radio's settings still name another theme then. Before choosing the
    /// new one there, call [`Card::update_choices`].
    pub fn write(&self, store: &ThemeStore, backups: &Path, progress: OnStep) -> Result<Written> {
        let contents = |file: &ThemeFile| store.contents(file);
        tx_workshop_card::write(&self.card, &self.changes, contents, backups, progress)
    }
}

/// A folder for a new theme: the one that it has in the collection, or the same
/// with a number if the card has that already, with whatever is in it.
fn free_folder(lookup: &mut Lookup, name: &str) -> Result<CardPath> {
    for number in 1..1000 {
        let name = match number {
            1 => name.to_owned(),
            _ => {
                let end = format!(" {number}");
                let length = name.floor_char_boundary(MAX_THEME_FOLDER_BYTES - end.len());
                name[..length].to_owned() + &end
            }
        };
        // The radio has its own theme's pictures there.
        if name.eq_ignore_ascii_case("EdgeTX") {
            continue;
        }
        let problem = || Error::BadCollection(format!("a card can't have a folder {name:?}"));
        let folder = CardPath::parse(&format!("THEMES/{name}")).ok_or_else(problem)?;
        match lookup.find(&folder) {
            Ok(Place::Free(folder)) => return Ok(folder),
            Ok(Place::File(_)) => {}
            // `THEMES` itself would be in the way of every name.
            Err(CardError::InTheWay(path)) if path.contains('/') => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(CardError::InTheWay(format!("THEMES/{name}")).into())
}
