// SPDX-License-Identifier: GPL-3.0-or-later

//! The Models screen: the models on a card, to create, copy and delete them, and
//! the deleted ones, to bring them back.

use gpui::{
    Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState},
    tag::Tag,
    v_flex,
};
use tx_workshop_model::{Card, ModelCopy, ModelEntry, ModuleType, NewModel, RadioSettings};

use crate::form::{self, Limit, hint, labelled};
use crate::workspace::MainWindow;

/// What a card has, besides the open model.
#[derive(Clone, Debug)]
pub struct CardModels {
    pub models: Vec<ModelEntry>,
    deleted: Vec<ModelEntry>,
    /// What the radio would call the next one. `None` if the app can't make
    /// models for this radio.
    next_name: Option<String>,
    /// The longest name of a model, in bytes.
    longest_name: usize,
    /// The transmitter that is built into the radio.
    internal_module: Option<ModuleType>,
}

impl CardModels {
    pub fn read(card: &Card, settings: &RadioSettings) -> CardModels {
        let has_files = settings.radio().is_some() && settings.selected_model().is_some();
        let hardware = settings.hardware();
        CardModels {
            // The open model can be read even if these can't.
            models: card.models().unwrap_or_default(),
            deleted: card.deleted_models().unwrap_or_default(),
            next_name: card.next_model_name().ok().filter(|_| has_files),
            longest_name: hardware.radio.model_name_bytes,
            internal_module: hardware.internal_module(None),
        }
    }
}

/// Something to do with the files on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardChange {
    Create(NewModel),
    Copy(String, ModelCopy),
    Delete(String),
    Restore(String),
}

/// What the person asks for on this screen.
#[derive(Clone, Debug)]
pub enum Action {
    New,
    Open(String),
    Copy(ModelEntry),
    Delete(ModelEntry),
    Restore(String),
}

pub fn shown_name(entry: &ModelEntry) -> &str {
    match entry.name.as_str() {
        "" => "No name",
        name => name,
    }
}

/// The screen. `open` and `selected` are the files that are open here and
/// selected on the radio.
pub fn screen(
    card: &CardModels,
    open: Option<&str>,
    selected: Option<&str>,
    cx: &mut Context<MainWindow>,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let border = cx.theme().border;
    let count = match card.models.len() {
        1 => "1 model on the card".into(),
        count => format!("{count} models on the card"),
    };
    let can_change = card.next_name.is_some();
    let new = button("new-model".into(), "New model…", Action::New, cx)
        .icon(IconName::Plus)
        .disabled(!can_change);
    let line = |entry: &ModelEntry| {
        h_flex()
            .min_h(px(40.))
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .w(px(200.))
                    .flex_none()
                    .truncate()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(shown_name(entry).to_owned()),
            )
            .child(
                div()
                    .w(px(120.))
                    .flex_none()
                    .truncate()
                    .text_color(muted)
                    .child(entry.file.clone()),
            )
    };
    let mut models = Vec::new();
    for entry in &card.models {
        let file = &entry.file;
        let is_open = open == Some(file);
        let is_selected = selected.is_some_and(|selected| selected.eq_ignore_ascii_case(file));
        let tags = [
            (is_open, "Open here"),
            (is_selected, "Selected on the radio"),
        ];
        let tags = tags.into_iter().filter(|(shown, _)| *shown);
        let tags = tags.map(|(_, text)| Tag::secondary().small().child(text));
        // Every row has these buttons, so they say which model they are for.
        let about = |action: &str| format!("{action} {}", shown_name(entry));
        let id = |action: &str| format!("{action}-{file}");
        let delete = button(id("delete"), "Delete", Action::Delete(entry.clone()), cx)
            .accessibility_label(about("Delete"))
            .disabled(!can_change || is_selected)
            .when(is_selected, |button| {
                button.tooltip("Select another model on the radio first")
            });
        models.push(
            line(entry)
                .child(h_flex().flex_1().gap_1().children(tags))
                .child(
                    button(id("open"), "Open", Action::Open(file.clone()), cx)
                        .accessibility_label(about("Open"))
                        .disabled(is_open),
                )
                .child(
                    button(id("copy"), "Copy…", Action::Copy(entry.clone()), cx)
                        .accessibility_label(about("Copy"))
                        .disabled(!can_change),
                )
                .child(delete),
        );
    }
    let deleted = card.deleted.iter().map(|entry| {
        let file = &entry.file;
        let restore = Action::Restore(file.clone());
        line(entry).child(div().flex_1()).child(
            button(format!("restore-{file}"), "Bring back", restore, cx)
                .accessibility_label(format!("Bring back {}", shown_name(entry)))
                .disabled(!can_change),
        )
    });
    let deleted: Vec<_> = deleted.collect();

    v_flex()
        .size_full()
        .child(
            h_flex()
                .px_3()
                .py_2()
                .justify_between()
                .border_b_1()
                .border_color(border)
                .child(div().text_color(muted).child(count))
                .child(new),
        )
        .child(
            v_flex()
                .id("card-models")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(models)
                .when(!can_change, |list| {
                    list.child(div().p_3().child(hint(
                        "The app can't create, copy or delete models for this radio yet.",
                        cx,
                    )))
                })
                .when(!deleted.is_empty(), |list| {
                    list.child(
                        v_flex()
                            .px_3()
                            .pt_6()
                            .pb_2()
                            .gap_1()
                            .border_b_1()
                            .border_color(border)
                            .child("Deleted models")
                            .child(hint("They are still in MODELS/DELETED on the card.", cx)),
                    )
                    .children(deleted)
                }),
        )
}

fn button(id: String, label: &'static str, action: Action, cx: &mut Context<MainWindow>) -> Button {
    let id = SharedString::from(id);
    Button::new(id.clone())
        .small()
        .outline()
        .label(label)
        .debug_selector(move || id.to_string())
        .on_click(cx.listener(move |this, _, window, cx| {
            this.model_action(action.clone(), window, cx);
        }))
}

pub enum FormEvent {
    Done(CardChange),
    Cancelled,
}

/// The form for a new model, or for a copy of one.
pub struct ModelForm {
    /// The model to copy, if it is one.
    source: Option<ModelEntry>,
    name: Entity<InputState>,
    /// If the person leaves the name empty.
    usual_name: String,
    limit: Limit,
    internal_module: Option<ModuleType>,
    has_internal_module: bool,
    has_new_receivers: bool,
    resets_values: bool,
}

impl EventEmitter<FormEvent> for ModelForm {}

impl ModelForm {
    pub fn new(
        card: &CardModels,
        source: Option<ModelEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ModelForm {
        let limit = Limit::Radio(card.longest_name);
        let usual_name = card.next_name.clone().unwrap_or_default();
        let text = source.as_ref().map(|source| source.name.clone());
        let name = cx.new(|cx| {
            form::text_state(text.unwrap_or_default(), Some(limit), window, cx)
                .placeholder(usual_name.clone())
        });
        ModelForm {
            source,
            name,
            usual_name,
            limit,
            internal_module: card.internal_module,
            has_internal_module: false,
            has_new_receivers: false,
            resets_values: false,
        }
    }

    pub fn title(&self) -> String {
        match &self.source {
            Some(source) => format!("Copy {}", shown_name(source)),
            None => "New model".into(),
        }
    }

    fn done(&self, cx: &mut Context<Self>) {
        let typed = self.name.read(cx).value().trim().to_owned();
        let name = match typed.is_empty() {
            true => self.usual_name.clone(),
            false => typed,
        };
        let change = match &self.source {
            Some(source) => CardChange::Copy(
                source.file.clone(),
                ModelCopy {
                    name,
                    has_new_receivers: self.has_new_receivers,
                    resets_values: self.resets_values,
                },
            ),
            None => CardChange::Create(NewModel {
                name,
                has_internal_module: self.has_internal_module,
            }),
        };
        cx.emit(FormEvent::Done(change));
    }
}

/// A check box with a line about it.
fn check(
    id: &'static str,
    label: &'static str,
    about: String,
    checked: bool,
    cx: &mut Context<ModelForm>,
    set: fn(&mut ModelForm, bool),
) -> impl IntoElement + use<> {
    let set = cx.listener(move |this, checked: &bool, _, cx| {
        set(this, *checked);
        cx.notify();
    });
    let check = Checkbox::new(id).label(label).checked(checked);
    v_flex()
        .gap_1()
        .child(
            div()
                .debug_selector(move || id.into())
                .child(check.on_click(set)),
        )
        .child(hint(about, cx).pl_6())
}

impl Render for ModelForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = Input::new(&self.name).small().aria_label("Name");
        let name = form::paste_what_fits(name, &self.name, self.limit);
        let is_copy = self.source.is_some();
        let mut checks = Vec::new();
        if is_copy {
            checks.push(
                check(
                    "new-receivers",
                    "Give it its own receiver number",
                    "Do this for another aircraft, and bind its receiver. With the same number, \
                     the same receiver obeys both models."
                        .into(),
                    self.has_new_receivers,
                    cx,
                    |this, on| this.has_new_receivers = on,
                )
                .into_any_element(),
            );
            checks.push(
                check(
                    "reset-values",
                    "Start its timers and telemetry at 0",
                    "Otherwise it takes over the values that the radio has saved.".into(),
                    self.resets_values,
                    cx,
                    |this, on| this.resets_values = on,
                )
                .into_any_element(),
            );
        } else if let Some(module) = self.internal_module {
            checks.push(
                check(
                    "internal-module",
                    "Turn on the internal transmitter",
                    format!(
                        "The real radio ({}) then transmits as soon as you select this model.",
                        module.label()
                    ),
                    self.has_internal_module,
                    cx,
                    |this, on| this.has_internal_module = on,
                )
                .into_any_element(),
            );
        }
        let about = match is_copy {
            true => "The copy has everything else, with the checklist.",
            false => {
                "It gets an input and a mix for each stick, in the radio's channel order, and all \
                 its switches are checked before a flight."
            }
        };
        v_flex()
            .gap_4()
            .text_sm()
            .child(labelled("Name", name, cx).debug_selector(|| "model-name".into()))
            .children(checks)
            .child(hint(about, cx))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("cancel-model")
                            .small()
                            .outline()
                            .label("Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FormEvent::Cancelled))),
                    )
                    .child(
                        Button::new("make-model")
                            .small()
                            .primary()
                            .label(if is_copy { "Copy" } else { "Create" })
                            .debug_selector(|| "make-model".into())
                            .on_click(cx.listener(|this, _, _, cx| this.done(cx))),
                    ),
            )
    }
}

/// The question before deleting a model.
pub fn delete_question(entry: &ModelEntry, has_changes: bool) -> (String, String) {
    let mut detail =
        "It moves to the card's folder for deleted models, and you can bring it back here."
            .to_owned();
    if has_changes {
        detail += " Your unsaved changes to it are lost.";
    }
    (format!("Delete {}?", shown_name(entry)), detail)
}
