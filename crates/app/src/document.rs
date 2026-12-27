// SPDX-License-Identifier: GPL-3.0-or-later

//! The open model, with undo and redo.

use tx_workshop_model::{Error, Hardware, MixId, Model, RadioSettings, SourceNames};

use crate::describe::{Line, lines};

/// The setting that an edit changes. Typing in one field gives many edits, and
/// they are undone together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Weight,
    Offset,
    DelayUp,
    DelayDown,
    SlowUp,
    SlowDown,
    Name,
}

pub struct Document {
    model: Model,
    /// The names in the radio's settings.
    radio_names: SourceNames,
    hardware: Hardware,
    lines: Vec<Line>,
    undo: Vec<Model>,
    redo: Vec<Model>,
    typing: Option<(MixId, Field)>,
}

impl Document {
    pub fn new(model: Model, settings: &RadioSettings) -> Document {
        Document {
            lines: lines(&model, settings.names()),
            model,
            radio_names: settings.names().clone(),
            hardware: settings.hardware().clone(),
            undo: Vec::new(),
            redo: Vec::new(),
            typing: None,
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Another copy of the model in words, with the same names as this one.
    pub fn lines_of(&self, other: &Model) -> Vec<Line> {
        lines(other, &self.radio_names)
    }

    /// The names of this model's sources.
    pub fn source_names(&self) -> SourceNames {
        self.model.source_names(&self.radio_names)
    }

    /// The controls of the radio that the model is for.
    pub fn hardware(&self) -> &Hardware {
        &self.hardware
    }

    pub fn set_radio(&mut self, settings: &RadioSettings) {
        self.hardware = settings.hardware().clone();
        if self.radio_names != *settings.names() {
            self.radio_names = settings.names().clone();
            self.lines = lines(&self.model, &self.radio_names);
        }
    }

    pub fn line(&self, id: MixId) -> Option<&Line> {
        self.lines.iter().find(|line| line.mix.id == id)
    }

    /// The place of a mix among its channel's mixes, and how many there are.
    pub fn place(&self, id: MixId) -> Option<(usize, usize)> {
        let channel = self.line(id)?.mix.channel;
        let mut ids = (self.lines.iter())
            .filter(|line| line.mix.channel == channel)
            .map(|line| line.mix.id);
        let count = ids.clone().count();
        Some((ids.position(|other| other == id)?, count))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Makes a change that can be undone. If it fails, nothing changes.
    pub fn edit<T>(
        &mut self,
        change: impl FnOnce(&mut Model) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.typing = None;
        self.apply(change)
    }

    /// Like [`edit`](Document::edit), for typing in a field.
    pub fn type_in(
        &mut self,
        mix: MixId,
        field: Field,
        change: impl FnOnce(&mut Model) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let continued = self.typing == Some((mix, field));
        let steps = self.undo.len();
        let result = self.apply(change);
        if self.undo.len() > steps {
            if continued {
                self.undo.pop();
            }
            self.typing = Some((mix, field));
        }
        result
    }

    /// Goes back to before the typing in this field. For text that has become
    /// invalid: half of it, such as the 60 of 600, must not stay in the model.
    pub fn cancel_typing(&mut self, mix: MixId, field: Field) {
        if self.typing == Some((mix, field))
            && let Some(model) = self.undo.pop()
        {
            self.model = model;
            self.after_step();
        }
    }

    fn apply<T>(
        &mut self,
        change: impl FnOnce(&mut Model) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut changed = self.model.clone();
        let result = change(&mut changed)?;
        if changed.to_bytes() != self.model.to_bytes() {
            self.undo.push(std::mem::replace(&mut self.model, changed));
            self.redo.clear();
            self.lines = lines(&self.model, &self.radio_names);
        }
        Ok(result)
    }

    pub fn undo(&mut self) {
        if let Some(model) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.model, model));
            self.after_step();
        }
    }

    pub fn redo(&mut self) {
        if let Some(model) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.model, model));
            self.after_step();
        }
    }

    fn after_step(&mut self) {
        self.typing = None;
        self.lines = lines(&self.model, &self.radio_names);
    }

    /// Continues from the file as it is now. `sent` is the content that was
    /// given to the save; mixes edited since then stay edited.
    pub fn saved(&mut self, saved: Model, sent: &Model) {
        let edited_since = self.model.to_bytes() != sent.to_bytes();
        self.rebase_steps(&saved);
        self.model = if edited_since {
            rebased(&self.model, &saved)
        } else {
            saved
        };
        self.after_step();
    }

    /// Takes over the model as it is in the file. Undo brings the replaced
    /// mixes back.
    pub fn take_from_disk(&mut self, on_disk: Model) {
        self.rebase_steps(&on_disk);
        self.undo.push(rebased(&self.model, &on_disk));
        self.redo.clear();
        self.model = on_disk;
        self.after_step();
    }

    /// Each step holds the whole file, so bring its other settings up to date.
    /// Otherwise undoing past a save would forget what the file holds.
    fn rebase_steps(&mut self, base: &Model) {
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            *step = rebased(step, base);
        }
    }
}

/// The mixes of one copy with everything else from `base`.
fn rebased(mixes: &Model, base: &Model) -> Model {
    let mut model = base.clone();
    // This only fails if `base` has mixes that can't be edited. Keep the old
    // copy then: saving it fails too, and says why.
    match model.replace_mixes(mixes) {
        Ok(()) => model,
        Err(_) => mixes.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tx_workshop_model::{Amount, MixEdit, Overwrite, SaveOutcome, Source};

    use crate::test_card::TestCard;

    fn weights(document: &Document) -> Vec<&str> {
        (document.lines().iter())
            .map(|line| line.weight.as_str())
            .collect()
    }

    fn set_weight(document: &mut Document, percent: i32) {
        let id = document.lines()[0].mix.id;
        document
            .type_in(id, Field::Weight, |model| {
                model.edit_mix(id, MixEdit::Weight(Amount::Percent(percent)))
            })
            .unwrap();
    }

    #[test]
    fn undoes_typing_in_one_step() {
        let card = TestCard::new();
        let mut document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        let original = document.model().to_bytes();
        for percent in [5, 50, 5] {
            set_weight(&mut document, percent);
        }
        let id = document.lines()[0].mix.id;
        document.edit(|model| model.delete_mix(id)).unwrap();
        assert_eq!(document.lines().len(), 2);
        document.undo();
        assert_eq!(weights(&document), ["5%", "50%", "100%"]);
        document.undo();
        assert_eq!(document.model().to_bytes(), original);
        assert!(!document.can_undo());
        document.redo();
        assert_eq!(weights(&document), ["5%", "50%", "100%"]);
    }

    #[test]
    fn cancelled_typing_leaves_the_old_value() {
        let card = TestCard::new();
        let mut document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        let id = document.lines()[0].mix.id;
        set_weight(&mut document, 60);
        document.cancel_typing(id, Field::Offset);
        assert_eq!(document.lines()[0].weight, "60%");
        document.cancel_typing(id, Field::Weight);
        assert_eq!(document.lines()[0].weight, "100%");
        document.cancel_typing(id, Field::Weight);
        assert!(!document.can_undo() && !document.model().has_changes());
    }

    #[test]
    fn a_failed_or_empty_edit_leaves_no_step() {
        let card = TestCard::new();
        let mut document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        let id = document.lines()[0].mix.id;
        let edit = |percent| {
            move |model: &mut Model| model.edit_mix(id, MixEdit::Weight(Amount::Percent(percent)))
        };
        assert!(document.edit(edit(501)).is_err());
        document.edit(edit(100)).unwrap();
        assert!(!document.can_undo());
    }

    #[test]
    fn undo_after_saving_can_be_saved_again() {
        let card = TestCard::new();
        let original = card.read();
        let mut document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        set_weight(&mut document, 70);
        let sent = document.model().clone();
        let mut saved = sent.clone();
        assert!(matches!(saved.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
        // Edited while the file was being written.
        document
            .edit(|model| model.add_mix(4, 0, Source::NONE))
            .unwrap();
        document.saved(saved, &sent);
        assert_eq!(weights(&document), ["70%", "50%", "100%", "100%"]);
        assert!(document.model().has_changes());
        document.undo();
        assert!(!document.model().has_changes());
        document.undo();
        assert!(document.model().has_changes());
        let mut again = document.model().clone();
        assert!(matches!(again.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
        assert_eq!(card.read(), original);
    }

    #[test]
    fn undo_brings_back_mixes_replaced_from_disk() {
        let card = TestCard::new();
        let mut document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        set_weight(&mut document, 70);
        card.write(&card.read().replace("weight: 50", "weight: 25"));
        document.take_from_disk(card.model());
        assert_eq!(weights(&document), ["100%", "25%", "100%"]);
        assert!(!document.model().has_changes());
        document.undo();
        assert_eq!(weights(&document), ["70%", "50%", "100%"]);
        assert!(document.model().has_changes());
    }
}
