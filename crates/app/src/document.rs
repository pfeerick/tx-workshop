// SPDX-License-Identifier: GPL-3.0-or-later

//! The open model, with undo and redo.

use tx_workshop_model::{
    Error, Hardware, InputLineId, LabelLanguage, MixId, Model, Page, PageChoice, Part,
    RadioSettings, SourceNames, Switch,
};

use crate::card_files::CardFiles;
use crate::describe::{self, Described, InputRow, Line, OutputRow};
use crate::parts;

/// A setting that people type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Weight,
    Offset,
    DelayUp,
    DelayDown,
    SlowUp,
    SlowDown,
    Name,
    InputName,
    Curve,
    Scale,
    Min,
    Max,
    Subtrim,
    Center,
}

/// The field that someone types in. Typing in one field gives many edits, and
/// they are undone together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typing {
    Mix(MixId, Field),
    InputLine(InputLineId, Field),
    /// The name of an input, counted from 0.
    InputName(u32),
    /// A channel, counted from 0.
    Output(u32, Field),
    /// The number of a flight mode, global variable, logical switch or special
    /// function, and the title of the field.
    Entry(Part, u8, &'static str),
}

#[cfg_attr(test, derive(Clone))]
pub struct Document {
    model: Model,
    settings: RadioSettings,
    /// The names in the radio's settings.
    radio_names: SourceNames,
    /// Whether this holds the radio's global functions instead of a model.
    is_global: bool,
    hardware: Hardware,
    /// The pages that the radio hides for models that leave it to the radio.
    hidden_pages: Vec<Page>,
    /// All labels on the card, in the radio's order.
    card_labels: Vec<String>,
    label_language: LabelLanguage,
    /// The rest of the card.
    files: CardFiles,
    described: Described,
    undo: Vec<Model>,
    redo: Vec<Model>,
    typing: Option<Typing>,
}

fn hidden_pages(settings: &RadioSettings) -> Vec<Page> {
    let mut pages = Page::ALL.to_vec();
    pages.retain(|page| settings.hides(*page));
    pages
}

impl Document {
    pub fn new(model: Model, settings: &RadioSettings) -> Document {
        Document {
            described: Described::new(&model, settings.names(), settings.hardware()),
            model,
            settings: settings.clone(),
            is_global: false,
            radio_names: settings.names().clone(),
            hardware: settings.hardware().clone(),
            hidden_pages: hidden_pages(settings),
            card_labels: Vec::new(),
            label_language: settings.label_match().language,
            files: CardFiles::none(settings.hardware().radio),
            undo: Vec::new(),
            redo: Vec::new(),
            typing: None,
        }
    }

    /// For a made-up model that has the radio's global functions.
    pub fn of_global_functions(model: Model, settings: &RadioSettings) -> Document {
        Document {
            is_global: true,
            ..Document::new(model, settings)
        }
    }

    /// Whether the functions are the radio's, for every model.
    pub fn is_global(&self) -> bool {
        self.is_global
    }

    /// Every condition worth offering, except for a function.
    pub fn switch_choices(&self) -> Vec<Switch> {
        self.model.switch_choices(&self.hardware)
    }

    /// Every condition worth offering for a special or global function.
    pub fn function_switch_choices(&self) -> Vec<Switch> {
        match self.is_global {
            true => self.hardware.global_switch_choices(),
            false => self.model.function_switch_choices(&self.hardware),
        }
    }

    pub fn card_labels(&self) -> &[String] {
        &self.card_labels
    }

    pub fn label_language(&self) -> LabelLanguage {
        self.label_language
    }

    pub fn set_card_labels(&mut self, labels: Vec<String>) {
        self.card_labels = labels;
    }

    /// The settings of the radio.
    pub fn settings(&self) -> &RadioSettings {
        &self.settings
    }

    pub fn files(&self) -> &CardFiles {
        &self.files
    }

    pub fn set_files(&mut self, files: CardFiles) {
        self.files = files;
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn lines(&self) -> &[Line] {
        &self.described.mixes
    }

    pub fn inputs(&self) -> &[InputRow] {
        &self.described.inputs
    }

    /// One for each channel.
    pub fn outputs(&self) -> &[OutputRow] {
        &self.described.outputs
    }

    /// The name that the person gave a channel on the Outputs screen.
    pub fn channel_name(&self, channel: u32) -> Option<String> {
        let row = self.outputs().get(usize::try_from(channel).ok()?)?;
        let name = row.output.name.trim();
        (!name.is_empty()).then(|| name.to_owned())
    }

    /// Both names of a channel, such as `CH2 Flap`.
    pub fn channel_label(&self, channel: u32) -> String {
        let own = describe::channel(Some(channel));
        match self.channel_name(channel) {
            Some(name) => format!("{own} {name}"),
            None => own,
        }
    }

    /// The model in words.
    pub fn described(&self) -> &Described {
        &self.described
    }

    /// Another copy of the model in words, with the same radio's names.
    pub fn describe(&self, other: &Model) -> Described {
        Described::new(other, &self.radio_names, &self.hardware)
    }

    /// The names of this model's sources.
    pub fn source_names(&self) -> &SourceNames {
        &self.described.names
    }

    /// The controls of the radio that the model is for.
    pub fn hardware(&self) -> &Hardware {
        &self.hardware
    }

    /// Whether the radio hides a page of models that leave it to the radio.
    pub fn radio_hides(&self, page: Page) -> bool {
        self.hidden_pages.contains(&page)
    }

    /// Whether the radio hides a page of this model.
    pub fn is_hidden(&self, page: Page) -> bool {
        match self.model.page(page) {
            PageChoice::Radio => self.radio_hides(page),
            PageChoice::Show => false,
            PageChoice::Hide => true,
        }
    }

    pub fn set_radio(&mut self, settings: &RadioSettings) {
        self.settings = settings.clone();
        self.hidden_pages = hidden_pages(settings);
        self.label_language = settings.label_match().language;
        let changed =
            self.hardware != *settings.hardware() || self.radio_names != *settings.names();
        self.hardware = settings.hardware().clone();
        if changed {
            self.radio_names = settings.names().clone();
            self.described = self.describe(&self.model);
        }
    }

    pub fn line(&self, id: MixId) -> Option<&Line> {
        self.lines().iter().find(|line| line.mix.id == id)
    }

    /// The place of a mix among its channel's mixes, and how many there are.
    pub fn place(&self, id: MixId) -> Option<(usize, usize)> {
        place(self.lines().iter().map(|l| (l.mix.channel, l.mix.id)), id)
    }

    pub fn input(&self, id: InputLineId) -> Option<&InputRow> {
        self.inputs().iter().find(|row| row.line.id == id)
    }

    /// The place of a line among its input's lines, and how many there are.
    pub fn input_place(&self, id: InputLineId) -> Option<(usize, usize)> {
        place(self.inputs().iter().map(|r| (r.line.input, r.line.id)), id)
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

    /// Like [`edit`](Document::edit), for typing in a field. `change` is what
    /// the text asks for, or why it isn't valid. Then the model goes back to
    /// what it had before the typing, because half of a text, such as the 60 of
    /// 600, must not stay in it.
    pub fn type_text(
        &mut self,
        typing: Typing,
        change: Result<impl FnOnce(&mut Model) -> Result<(), Error>, String>,
    ) -> Result<(), String> {
        let result = change
            .and_then(|change| (self.type_in(typing, change)).map_err(|error| error.to_string()));
        if result.is_err() {
            self.cancel_typing(typing);
        }
        result
    }

    fn type_in(
        &mut self,
        typing: Typing,
        change: impl FnOnce(&mut Model) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let continued = self.typing == Some(typing);
        let steps = self.undo.len();
        let result = self.apply(change);
        if self.undo.len() > steps {
            if continued {
                self.undo.pop();
            }
            self.typing = Some(typing);
        }
        result
    }

    /// What is typed next can be undone on its own, even if it is in the same
    /// field.
    pub fn stop_typing(&mut self) {
        self.typing = None;
    }

    /// Goes back to before the typing in this field.
    fn cancel_typing(&mut self, typing: Typing) {
        if self.typing == Some(typing)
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
            self.described = self.describe(&self.model);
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
        self.described = self.describe(&self.model);
    }

    /// Continues from the file as it is now. `sent` is the content that was
    /// given to the save; what was edited since then stays edited.
    pub fn saved(&mut self, saved: Model, sent: &Model) {
        // If the file has something else in a part, the radio changed that
        // part, and older copies of it must not come back.
        let as_sent = parts_where(|part| saved.has_same_part(part, sent));
        self.rebase_steps(&saved, &as_sent);
        self.model = if self.model.to_bytes() != sent.to_bytes() {
            let own = parts_where(|part| {
                as_sent.contains(&part) || !self.model.has_same_part(part, sent)
            });
            rebased(&self.model, &saved, &own)
        } else {
            saved
        };
        self.after_step();
    }

    /// Takes over the model as it is in the file, except for what was edited
    /// here in parts other than `replaced`. Undo brings the replaced ones back.
    pub fn take_from_disk(&mut self, on_disk: &Model, replaced: &[Part]) {
        let mut edited = self.model.changed_parts();
        let own =
            parts_where(|part| edited.contains(&part) || self.model.has_same_part(part, on_disk));
        self.rebase_steps(on_disk, &own);
        self.undo.push(rebased(&self.model, on_disk, &own));
        self.redo.clear();
        edited.retain(|part| !replaced.contains(part));
        self.model = rebased(&self.model, on_disk, &edited);
        self.after_step();
    }

    /// Each step holds the whole file, so bring everything but its `own` parts
    /// up to date. Otherwise undoing past a save would forget what the file
    /// holds.
    fn rebase_steps(&mut self, base: &Model, own: &[Part]) {
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            *step = rebased(step, base, own);
        }
    }
}

fn parts_where(keep: impl Fn(Part) -> bool) -> Vec<Part> {
    Part::ALL.into_iter().filter(|part| keep(*part)).collect()
}

/// These parts of one copy with everything else from `base`.
fn rebased(model: &Model, base: &Model, own: &[Part]) -> Model {
    let mut own = own.to_vec();
    // Nobody can have edited these here.
    own.retain(|part| model.problem(*part).is_none());
    let mut result = base.clone();
    // This only fails if `base` has a part that can't be edited. Keep the old
    // copy then: saving it fails too, and says why.
    match parts::take(&mut result, &own, model) {
        Ok(()) => result,
        Err(_) => model.clone(),
    }
}

/// The place of an item in its group, and how many there are.
fn place<Id: PartialEq>(
    items: impl Iterator<Item = (Option<u32>, Id)> + Clone,
    id: Id,
) -> Option<(usize, usize)> {
    let (group, _) = items.clone().find(|(_, other)| *other == id)?;
    let mut group = items.filter(|(other, _)| *other == group);
    let count = group.clone().count();
    Some((group.position(|(_, other)| other == id)?, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tx_workshop_model::{
        Amount, InputEdit, Limit, MixEdit, OutputEdit, Overwrite, SaveOutcome, Source,
    };

    use crate::test_card::TestCard;

    fn weights(document: &Document) -> Vec<&str> {
        (document.lines().iter())
            .map(|line| line.weight.as_str())
            .collect()
    }

    fn set_weight(document: &mut Document, percent: i32) {
        let id = document.lines()[0].mix.id;
        document
            .type_in(Typing::Mix(id, Field::Weight), |model| {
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
        document.cancel_typing(Typing::Mix(id, Field::Offset));
        assert_eq!(document.lines()[0].weight, "60%");
        document.cancel_typing(Typing::Mix(id, Field::Weight));
        assert_eq!(document.lines()[0].weight, "100%");
        document.cancel_typing(Typing::Mix(id, Field::Weight));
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
        document.take_from_disk(&card.model(), &[Part::Mixes]);
        assert_eq!(weights(&document), ["100%", "25%", "100%"]);
        assert!(!document.model().has_changes());
        document.undo();
        assert_eq!(weights(&document), ["70%", "50%", "100%"]);
        assert!(document.model().has_changes());
    }

    fn set_max(document: &mut Document, tenths: i32) {
        let edit = OutputEdit::Max(Limit::Tenths(tenths));
        document.edit(|model| model.edit_output(0, edit)).unwrap();
    }

    fn maximum(document: &Document) -> &str {
        &document.outputs()[0].max
    }

    /// Saves as the app does.
    fn save(document: &mut Document) {
        let sent = document.model().clone();
        let mut saved = sent.clone();
        assert!(matches!(saved.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
        document.saved(saved, &sent);
    }

    #[test]
    fn undo_after_saving_covers_every_part() {
        let card = TestCard::new();
        let mut document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        let line = document.inputs()[0].line.id;
        let edit = InputEdit::Weight(Amount::Percent(40));
        (document.edit(|model| model.edit_input_line(line, edit))).unwrap();
        set_max(&mut document, 500);
        save(&mut document);
        document.undo();
        assert_eq!(maximum(&document), "100%");
        assert_eq!(document.inputs()[0].weight, "40%");
        document.undo();
        assert_eq!(document.inputs()[0].weight, "0%");
        document.redo();
        document.redo();
        assert_eq!(maximum(&document), "50%");
        assert!(!document.model().has_changes());
    }

    #[test]
    fn undo_after_saving_keeps_what_the_radio_changed() {
        let card = TestCard::new();
        let mut document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        set_weight(&mut document, 70);
        // The radio changes an output, which is no reason to ask anything.
        card.write(&format!(
            "{}limitData:\n   0:\n      max: -300\n",
            card.read()
        ));
        save(&mut document);
        assert_eq!(maximum(&document), "70%");
        document.undo();
        assert_eq!(weights(&document)[0], "100%");
        assert_eq!(maximum(&document), "70%");
        save(&mut document);
        assert!(card.read().contains("max: -300"));
    }

    #[test]
    fn taking_a_part_from_disk_leaves_other_edits() {
        let card = TestCard::new();
        let mut document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        set_weight(&mut document, 70);
        set_max(&mut document, 500);
        card.write(&card.read().replace("weight: 50", "weight: 25"));
        document.take_from_disk(&card.model(), &[Part::Mixes]);
        assert_eq!(weights(&document), ["100%", "25%", "100%"]);
        assert_eq!(maximum(&document), "50%");
        assert_eq!(document.model().changed_parts(), [Part::Outputs]);
        document.undo();
        assert_eq!(weights(&document), ["70%", "50%", "100%"]);
        assert_eq!(maximum(&document), "50%");
    }
}
