// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the checklists of new models go on a card, so that each model shows its
//! own, and no other model shows another one than before.

use std::collections::HashMap;
use std::sync::Arc;

use tx_workshop_archive::key;
use tx_workshop_model::checklist_names;

use crate::card_files::{Item, Texts};
use crate::checklists::usual;
use crate::contents::path_in;

type Text = Arc<[u8]>;

/// A model as it will be on the card.
pub struct FinalModel {
    pub file: String,
    pub name: String,
    pub origin: Origin,
}

pub enum Origin {
    /// It stays as it is.
    Card,
    /// It comes from the file, in the place of a model that had this name if there
    /// was one.
    File {
        /// The place of the model in the file.
        source: usize,
        checklist: Option<Text>,
        old_name: Option<String>,
    },
}

/// Where the checklists are after the change. The numbers are places in the list of
/// models.
pub struct Placed {
    pub texts: Texts,
    /// The new models that can't show their checklist.
    pub lost: Vec<usize>,
    /// The new models without a checklist that show one of the card.
    pub kept: Vec<usize>,
}

/// `gone` are the files of models that go away.
pub fn place(texts: &Texts, folder: &str, models: &[FinalModel], gone: &[&str]) -> Placed {
    let mut card = OnCard::new(texts, models);
    // A checklist that is named after a file belongs to the model that was there. One
    // with the same name keeps it: older `.etx` files have no checklists.
    let replaced = models.iter().filter_map(|model| match &model.origin {
        Origin::File { old_name, .. } if old_name.as_ref()? != &model.name => Some(&*model.file),
        _ => None,
    });
    for file in replaced.chain(gone.iter().copied()) {
        card.change(&by_file(file), None);
    }

    let mut same_names: HashMap<String, usize> = HashMap::new();
    for model in models {
        *same_names.entry(usual(&model.name)).or_default() += 1;
    }
    let mut lost = Vec::new();
    for (place, model) in models.iter().enumerate() {
        let Origin::File {
            checklist: Some(checklist),
            ..
        } = &model.origin
        else {
            continue;
        };
        let shown = card.shown(place);
        if shown.is_some_and(|item| item.bytes == *checklist) {
            card.wanted[place] = Some(Some(checklist.clone()));
            continue;
        }
        let shown = shown.map(|item| item.name().to_owned());
        // Companion finds only this one.
        let own = (!model.name.is_empty()).then(|| format!("{}.txt", usual(&model.name)));
        let mut names: Vec<_> = shown.into_iter().chain(own).collect();
        // Another model with the same name would show the others too.
        let is_only_one = same_names[&usual(&model.name)] == 1;
        let last = if is_only_one { names.len() } else { 0 };
        names.insert(last, by_file(&model.file));

        card.wanted[place] = Some(Some(checklist.clone()));
        let found = names.iter().any(|name| {
            let path = match card.texts.get(&key(name)) {
                Some(old) => Some(old.path.clone()),
                None => path_in(folder, name),
            };
            path.is_some_and(|path| {
                let bytes = checklist.clone();
                card.change(name, Some(Item { path, bytes }))
            })
        });
        if !found {
            card.wanted[place] = None;
            lost.push(place);
        }
    }
    let has_none = |model: &FinalModel| {
        matches!(
            model.origin,
            Origin::File {
                checklist: None,
                ..
            }
        )
    };
    let kept = (0..models.len()).filter(|place| has_none(&models[*place]));
    let kept = kept.filter(|place| card.shown(*place).is_some());
    Placed {
        kept: kept.collect(),
        lost,
        texts: card.texts,
    }
}

/// The texts of the card while they get their places.
struct OnCard {
    texts: Texts,
    /// The keys of the names that the checklist of each model can have, the first
    /// one first.
    names: Vec<Vec<String>>,
    /// The models that have each of these keys.
    models: HashMap<String, Vec<usize>>,
    /// What each model has to show. The outer `None` is for one that can show
    /// anything for now.
    wanted: Vec<Option<Option<Text>>>,
}

impl OnCard {
    fn new(texts: &Texts, models: &[FinalModel]) -> OnCard {
        let mut card = OnCard {
            texts: texts.clone(),
            names: Vec::new(),
            models: HashMap::new(),
            wanted: Vec::new(),
        };
        for (place, model) in models.iter().enumerate() {
            let names = checklist_names(&model.file, &model.name);
            let names: Vec<_> = names.iter().map(|name| key(name)).collect();
            for name in &names {
                card.models.entry(name.clone()).or_default().push(place);
            }
            card.names.push(names);
            let shown = card.shown(place).map(|item| item.bytes.clone());
            card.wanted.push(match model.origin {
                Origin::Card => Some(shown),
                Origin::File { .. } => None,
            });
        }
        card
    }

    fn shown(&self, model: usize) -> Option<&Item> {
        let mut names = self.names[model].iter();
        names.find_map(|name| self.texts.get(name))
    }

    /// Puts a text there or takes it away, unless a model would then show another
    /// one than it has to. Says whether it did.
    fn change(&mut self, name: &str, new: Option<Item>) -> bool {
        let name = key(name);
        let put = |texts: &mut Texts, item| match item {
            Some(item) => texts.insert(name.clone(), item),
            None => texts.remove(&name),
        };
        let old = put(&mut self.texts, new);
        let mut models = self.models.get(&name).into_iter().flatten();
        let is_good = models.all(|model| {
            let shown = self.shown(*model).map(|item| &item.bytes);
            (self.wanted[*model].as_ref()).is_none_or(|wanted| wanted.as_ref() == shown)
        });
        if !is_good {
            put(&mut self.texts, old);
        }
        is_good
    }
}

/// The checklist that is named after a model's file.
fn by_file(file: &str) -> String {
    checklist_names(file, "").remove(0)
}
