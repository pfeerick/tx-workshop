// SPDX-License-Identifier: GPL-3.0-or-later

//! What the radio's Manage Models page shows: the labels and models of a card,
//! and how they are sorted.
//!
//! A model's labels are in its own file. The radio's index, `labels.yml`, has
//! the order of the labels, those that no model has, how to sort the models and
//! when each was last selected. The radio reads both when it starts, so change
//! them while it is off or connected as a USB drive.

use std::fs;
use std::io;
use std::path::Path;

use crate::card::{Card, INDEX, ModelEntry};
use crate::codes::codes;
use crate::error::Error;
use crate::labels::{FAVORITES, Label, UNLABELED};
use crate::model::{Model, Overwrite, SaveOutcome};
use crate::radio::RadioSettings;
use crate::setup::SetupEdit;
use crate::storage::{Replacement, read_all_settled, replace_all};
use crate::text::{Line, Node, find, join_lines, parse, split_lines};

codes! {
    /// How the radio sorts its models.
    ModelOrder {
        /// Name A-Z. Capitals make no difference.
        NameUp = "1",
        /// Name Z-A.
        NameDown = "2",
        /// Least used. This is about when a model was last selected, not about
        /// how often. Models that never were come first.
        LongestAgo = "3",
        /// Most used, which is the last one selected.
        LatestFirst = "4",
    }
}

/// The models and labels of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelList {
    /// In the order of their files.
    pub models: Vec<ModelEntry>,
    /// In the order of the radio, with those that no model has. The radio shows
    /// [`UNLABELED`] after them if there are models without a label.
    pub labels: Vec<String>,
    pub order: ModelOrder,
}

impl ModelList {
    /// The models that have a label.
    pub fn models_with(&self, label: &str) -> impl Iterator<Item = &ModelEntry> {
        let has_it = move |model: &&ModelEntry| model.labels.iter().any(|other| other == label);
        self.models.iter().filter(has_it)
    }

    /// The models as the radio's page shows them while the labels `chosen` are
    /// ticked there, which can be none or only [`UNLABELED`].
    pub fn shown(
        &self,
        chosen: &[String],
        matching: LabelMatch,
        order: ModelOrder,
    ) -> Vec<&ModelEntry> {
        let models = self.models.iter();
        let mut shown: Vec<_> = models
            .filter(|model| matching.accepts(&model.labels, chosen))
            .collect();
        let by_name = |a: &ModelEntry, b: &ModelEntry| {
            let name = |model: &ModelEntry| model.name.to_ascii_lowercase();
            name(a).cmp(&name(b))
        };
        shown.sort_by(|a, b| match order {
            ModelOrder::NameUp => by_name(a, b),
            ModelOrder::NameDown => by_name(b, a),
            ModelOrder::LongestAgo => a.selected_at.cmp(&b.selected_at).then(by_name(a, b)),
            ModelOrder::LatestFirst => b.selected_at.cmp(&a.selected_at).then(by_name(a, b)),
        });
        shown
    }
}

/// Which models the radio shows for the labels that are ticked on its page. The
/// radio's settings decide, see [`RadioSettings::label_match`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LabelMatch {
    /// Whether ticking a label takes the tick off the others.
    pub only_one: bool,
    /// Whether a model needs only one of the labels, not all of them.
    pub any: bool,
    /// Whether [`FAVORITES`] counts like any other label. Otherwise, a model
    /// needs it as well as one of the others. Makes no difference without `any`.
    pub favorites_optional: bool,
}

impl LabelMatch {
    /// Whether to show a model with these labels.
    pub fn accepts(&self, labels: &[String], chosen: &[String]) -> bool {
        if chosen.iter().any(|label| label == UNLABELED) {
            return labels.is_empty();
        }
        let has = |label: &&String| labels.contains(label);
        if !self.any {
            return chosen.iter().all(|label| has(&label));
        }
        let (needed, others): (Vec<_>, Vec<_>) = chosen
            .iter()
            .partition(|label| !self.favorites_optional && *label == FAVORITES);
        needed.iter().all(has) && (others.is_empty() || others.iter().any(has))
    }

    /// The ticks after someone clicks a label. [`UNLABELED`] never has a tick
    /// together with others.
    pub fn after_click(&self, chosen: &[String], label: &str) -> Vec<String> {
        let mut chosen = chosen.to_vec();
        let had_it = chosen.iter().any(|other| other == label);
        chosen.retain(|other| other != label);
        if !had_it {
            if self.only_one || label == UNLABELED {
                chosen.clear();
            }
            chosen.retain(|other| other != UNLABELED);
            chosen.push(label.to_owned());
        }
        chosen
    }
}

/// These need a radio that [has labels](crate::RadioType::has_labels). Save a
/// model that is open before renaming or deleting a label, and read it again
/// after.
impl Card {
    /// Reads all models and labels. Doesn't wait for the files to settle.
    pub fn model_list(&self) -> Result<ModelList, Error> {
        let models = self.models()?;
        let index = Index::open(&self.models_folder())?;
        let mut labels = index.labels();
        for label in models.iter().flat_map(|model| &model.labels) {
            if !labels.contains(label) {
                labels.push(label.clone());
            }
        }
        Ok(ModelList {
            models,
            labels,
            order: index.order(),
        })
    }

    /// Gives a model a label or takes it away, and saves the model.
    pub fn label_model(&self, file: &str, label: &str, on: bool) -> Result<(), Error> {
        let settings = self.settings_with_labels()?;
        let mut model = Model::open(self.model_path(file)?)?;
        model.edit_setup(
            SetupEdit::Label(label.to_owned(), on),
            settings.hardware().radio,
        )?;
        match model.save(Overwrite::Ask)? {
            SaveOutcome::Saved | SaveOutcome::NothingToSave => Ok(()),
            SaveOutcome::ChangedOnDisk { on_disk, .. } => {
                Err(Error::StillChanging(on_disk.path().to_owned()))
            }
        }
    }

    /// Adds a label that no model has yet, after the others.
    pub fn add_label(&self, name: &str) -> Result<(), Error> {
        let new = Label::new(name)?;
        self.change_labels(|labels, _| {
            if labels.iter().any(|label| label.is(name)) {
                return Err(Error::BadValue("the card already has this label"));
            }
            labels.push(new);
            Ok(())
        })
    }

    /// Renames a label on all models that have it, or on none if one can't be
    /// saved. Nothing else in their files changes.
    ///
    /// If the card already has a label `new`, the two become one, as on the
    /// radio. Ask first, because that can't be undone by renaming it back.
    pub fn rename_label(&self, label: &str, new: &str) -> Result<(), Error> {
        if label == new {
            return Ok(());
        }
        self.replace_label(label, Some(new))
    }

    /// Deletes a label and takes it off all models, or off none if one can't be
    /// saved. The models stay.
    pub fn delete_label(&self, label: &str) -> Result<(), Error> {
        self.replace_label(label, None)
    }

    /// Moves a label to a place in [`ModelList::labels`], counted from 0.
    pub fn move_label(&self, label: &str, place: usize) -> Result<(), Error> {
        self.change_labels(|labels, _| {
            let from = labels.iter().position(|other| other.is(label));
            let moved = labels.remove(from.ok_or(NO_LABEL)?);
            labels.insert(place.min(labels.len()), moved);
            Ok(())
        })
    }

    /// Changes how the radio sorts its models.
    pub fn set_model_order(&self, order: ModelOrder) -> Result<(), Error> {
        self.change_index(|index, _| {
            index.set_order(order);
            Ok(())
        })
    }

    fn replace_label(&self, label: &str, new: Option<&str>) -> Result<(), Error> {
        self.change_labels(|labels, models| {
            let on_card = |name| labels.iter().find(|other| other.is(name)).cloned();
            let new = new.map(|name| on_card(name).map_or_else(|| Label::new(name), Ok));
            let new = new.transpose()?;
            replace_in(labels, label, new.as_ref())?;
            for model in models {
                let mut labels = model.label_list();
                if labels.iter().any(|other| other.is(label)) {
                    replace_in(&mut labels, label, new.as_ref())?;
                    model
                        .set_label_list(&labels)
                        .map_err(|e| in_model(model, e))?;
                }
            }
            Ok(())
        })
    }

    /// Changes the list of all labels, and any models.
    fn change_labels(
        &self,
        change: impl FnOnce(&mut Vec<Label>, &mut [Model]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.change_index(|index, models| {
            let mut labels: Vec<_> = index
                .labels()
                .iter()
                .map(|name| Label::known(name))
                .collect();
            for label in models.iter().flat_map(Model::label_list) {
                if !labels.iter().any(|other| other.is(&label.name())) {
                    labels.push(label);
                }
            }
            change(&mut labels, models)?;
            index.set_labels(&labels);
            Ok(())
        })
    }

    /// Saves all changed files, or none. The index comes last: until then, a
    /// label that is renamed or deleted is still there to do it again.
    fn change_index(
        &self,
        change: impl FnOnce(&mut Index, &mut [Model]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.settings_with_labels()?;
        let files = self.model_files()?;
        let mut paths = files
            .iter()
            .map(|file| self.model_path(file))
            .collect::<Result<Vec<_>, _>>()?;
        let index_path = self.models_folder().join(INDEX);
        let has_index = index_path.is_file();
        if has_index {
            paths.push(index_path.clone());
        }
        let mut contents = read_all_settled(&paths)?;
        let old_index = has_index.then(|| contents.pop()).flatten();
        let mut index = Index::new(old_index.as_deref().unwrap_or_default());
        let mut models: Vec<_> = paths
            .into_iter()
            .zip(contents.clone())
            .map(|(path, bytes)| Model::from_bytes(path, bytes))
            .collect();
        change(&mut index, &mut models)?;
        let changed = models
            .iter()
            .zip(contents)
            .filter(|(model, _)| model.has_changes());
        let mut files: Vec<_> = changed
            .map(|(model, old)| Replacement {
                path: model.path().to_owned(),
                bytes: model.to_bytes(),
                expected: Some(old),
            })
            .collect();
        let bytes = index.to_bytes();
        if old_index.as_ref() != Some(&bytes) {
            files.push(Replacement {
                path: index_path,
                bytes,
                expected: old_index,
            });
        }
        replace_all(&files)
    }

    fn settings_with_labels(&self) -> Result<RadioSettings, Error> {
        let settings = self.radio_settings()?;
        let has_labels = match settings.radio() {
            Some(radio) => radio.has_labels(),
            // Only radios with labels make an index.
            None => self.models_folder().join(INDEX).is_file(),
        };
        match has_labels {
            true => Ok(settings),
            false => Err(Error::BadValue("this radio has no labels for models")),
        }
    }
}

const NO_LABEL: Error = Error::BadValue("the card no longer has this label");

/// Renames or removes a label in a list. One that is there already stays where
/// it is.
fn replace_in(labels: &mut Vec<Label>, old: &str, new: Option<&Label>) -> Result<(), Error> {
    let place = labels.iter().position(|label| label.is(old));
    let place = place.ok_or(NO_LABEL)?;
    match new {
        Some(new) if !labels.contains(new) => labels[place] = new.clone(),
        _ => {
            labels.remove(place);
        }
    }
    Ok(())
}

fn in_model(model: &Model, source: Error) -> Error {
    let file = model.path().file_name().unwrap_or_default();
    let file = file.to_string_lossy();
    Error::InModel {
        model: match model.name() {
            name if name.is_empty() => file.into_owned(),
            name => format!("{name} ({file})"),
        },
        source: Box::new(source),
    }
}

/// The radio's own index of the models, `labels.yml`. Only what is changed here
/// changes in the file. The radio itself reads a model's name and labels again
/// when the model's file has changed.
#[derive(Default)]
pub(crate) struct Index {
    lines: Vec<Line>,
}

impl Index {
    /// Empty if there is none. The radio then makes a new one.
    pub fn open(models: &Path) -> Result<Index, Error> {
        let path = models.join(INDEX);
        match fs::read(&path) {
            Ok(bytes) => Ok(Index::new(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Index::default()),
            Err(e) => Err(Error::io(&path, e)),
        }
    }

    fn new(bytes: &[u8]) -> Index {
        Index {
            lines: split_lines(bytes),
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        join_lines(self.lines.iter(), self.ending())
    }

    fn ending(&self) -> &'static str {
        let first = self.lines.first().map(|line| line.ending);
        first.filter(|ending| !ending.is_empty()).unwrap_or("\r\n")
    }

    /// The names of all labels, in the order of the radio.
    fn labels(&self) -> Vec<String> {
        let nodes = parse(&self.lines);
        let entries = find(&nodes, LABELS).map_or(&[][..], |labels| &labels.children);
        let mut names = Vec::new();
        for name in entries.iter().filter_map(|entry| entry.key.as_ref()) {
            if !name.is_empty() && name != UNLABELED && !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }

    fn set_labels(&mut self, labels: &[Label]) {
        let is_same = |(name, label): (&String, &Label)| label.is(name);
        let now = self.labels();
        if now.len() == labels.len() && now.iter().zip(labels).all(is_same) {
            return;
        }
        let nodes = parse(&self.lines);
        let heading = match find(&nodes, LABELS) {
            Some(heading) => heading.clone(),
            None => {
                let text = format!("{LABELS}:").into_bytes();
                let ending = self.ending();
                self.lines.insert(0, Line { text, ending });
                parse(&self.lines).swap_remove(0)
            }
        };
        let entries: &[Node] = &heading.children;
        let end = heading.last_line() + 1;
        let place = |index: usize| entries.get(index).map_or(end, |entry| entry.line);
        let column = entries.first().map_or(2, |entry| entry.col);
        let mut lines = self.lines[heading.line + 1..place(0)].to_vec();
        for label in labels {
            let old = entries
                .iter()
                .position(|entry| entry.key.as_deref().is_some_and(|name| label.is(name)));
            match old {
                Some(index) => lines.extend_from_slice(&self.lines[place(index)..place(index + 1)]),
                // It would break the file. The model still has it.
                None if label.name().contains(char::is_control) => {}
                None => lines.push(Line {
                    // The radio writes them like this, without escapes.
                    text: [&b" ".repeat(column), &b"\""[..], label.bytes(), b"\":"].concat(),
                    ending: self.ending(),
                }),
            }
        }
        self.lines.splice(heading.line + 1..end, lines);
    }

    fn order(&self) -> ModelOrder {
        let nodes = parse(&self.lines);
        let order = find(&nodes, SORT).map(|node| node.text(&self.lines));
        (order.as_deref().and_then(ModelOrder::parse)).unwrap_or(ModelOrder::NameUp)
    }

    fn set_order(&mut self, order: ModelOrder) {
        if order == self.order() {
            return;
        }
        let nodes = parse(&self.lines);
        let line = Line {
            text: format!("{SORT}: {}", order.code()).into_bytes(),
            ending: self.ending(),
        };
        match (find(&nodes, SORT), find(&nodes, LABELS)) {
            (Some(sort), _) => self.lines[sort.line] = line,
            (None, Some(labels)) => self.lines.insert(labels.last_line() + 1, line),
            (None, None) => self.lines.insert(0, line),
        }
    }

    /// When a model was last selected on the radio.
    pub fn selected_at(&self, file: &str) -> Option<i64> {
        let nodes = parse(&self.lines);
        let models = &find(&nodes, "Models")?.children;
        let is_it = |name: &str| name.eq_ignore_ascii_case(file);
        let model = models
            .iter()
            .find(|model| model.key.as_deref().is_some_and(is_it))?;
        let time: i64 = model.child_text(&self.lines, "lastopen")?.parse().ok()?;
        (time > 0).then_some(time)
    }
}

const LABELS: &str = "Labels";
const SORT: &str = "Sort";
