// SPDX-License-Identifier: GPL-3.0-or-later

//! The Manage models screen: the models on a card, to create, copy and delete them, and
//! the deleted ones, to bring them back.

use gpui::{
    Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled,
    WeakEntity, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState},
    menu::PopupMenuItem,
    popover::Popover,
    tag::Tag,
    v_flex,
};
use tx_workshop_model::{
    Card, LabelMatch, ModelBackup, ModelCopy, ModelEntry, ModelList, ModelOrder, ModuleType,
    NewModel, RadioSettings, label_fits,
};

use crate::form::{self, Limit, hint, labelled};
use crate::labels;
use crate::radio_group::RadioGroup;
use crate::workspace::MainWindow;

/// What a card has, besides the open model.
#[derive(Clone, Debug)]
pub struct CardModels {
    pub list: ModelList,
    pub has_labels: bool,
    /// Whether they are in an `.etx` file.
    pub is_etx: bool,
    /// Whether the app has copies of models of this card.
    pub has_copies: bool,
    pub label_match: LabelMatch,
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
        // The open model can be read even if these can't.
        let list = card.model_list().unwrap_or_else(|_| ModelList {
            models: card.models().unwrap_or_default(),
            labels: Vec::new(),
            order: ModelOrder::NameUp,
        });
        CardModels {
            is_etx: false,
            has_copies: false,
            has_labels: match settings.radio() {
                Some(radio) => radio.has_labels(),
                None => !list.labels.is_empty(),
            },
            label_match: settings.label_match(),
            list,
            deleted: card.deleted_models().unwrap_or_default(),
            next_name: card.next_model_name().ok().filter(|_| has_files),
            longest_name: hardware.radio.model_name_bytes,
            internal_module: hardware.internal_module(None),
        }
    }
}

impl CardModels {
    /// The models with these labels, sorted as on the radio.
    pub fn shown(&self, chosen: &[String]) -> Vec<&ModelEntry> {
        match self.has_labels {
            true => self.list.shown(chosen, self.label_match, self.list.order),
            false => self.list.models.iter().collect(),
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
    /// Puts back copies that the app made: the files with these names.
    PutBack(ModelBackup, Vec<String>),
    /// Gives a model a label, or takes it away.
    Label(String, String, bool),
    AddLabel(String),
    /// The label, and its new name.
    RenameLabel(String, String),
    DeleteLabel(String),
    /// The label, and its new place from 0.
    MoveLabel(String, usize),
    Sort(ModelOrder),
}

impl CardChange {
    pub fn is_about_labels(&self) -> bool {
        !matches!(
            self,
            CardChange::Create(_)
                | CardChange::Copy(..)
                | CardChange::Delete(_)
                | CardChange::Restore(_)
                | CardChange::PutBack(..)
        )
    }
}

/// What the person asks for on this screen.
#[derive(Clone, Debug)]
pub enum Action {
    New,
    Open(String),
    /// Makes it the model that the radio starts with.
    Select(String),
    ShowSettings,
    Copy(ModelEntry),
    Delete(ModelEntry),
    Restore(String),
    /// Lists the copies that the app made.
    ShowCopies,
    /// Ticks a label to see only the models with it, or takes the tick away.
    ClickLabel(String),
    NewLabel,
    RenameLabel(String),
    DeleteLabel(String),
    Change(CardChange),
}

pub fn shown_name(entry: &ModelEntry) -> &str {
    match entry.name.as_str() {
        "" => "No name",
        name => name,
    }
}

/// The models that matter more than others, by their files.
pub struct Special<'a> {
    pub open: Option<&'a str>,
    /// Selected on the radio, as the card says.
    pub selected: Option<&'a str>,
    /// The same with the changes that aren't saved yet.
    pub next: Option<&'a str>,
}

/// The screen. `ticked` are the labels to show the models of.
pub fn screen(
    card: &CardModels,
    special: Special,
    ticked: &[String],
    // With a line about saving them.
    settings: Option<(Entity<RadioGroup>, &'static str)>,
    cx: &mut Context<MainWindow>,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let border = cx.theme().border;
    let shown = card.shown(ticked);
    let place = if card.is_etx {
        "in the file"
    } else {
        "on the card"
    };
    let count = match (shown.len(), card.list.models.len()) {
        (some, all) if some != all => format!("{some} of {all} models {place}"),
        (_, 1) => format!("1 model {place}"),
        (_, count) => format!("{count} models {place}"),
    };
    let where_deleted = match card.is_etx {
        true => "They aren't saved in the file. Until you close it, you can bring them back.",
        false => "They are still in MODELS/DELETED on the card.",
    };
    let can_change = card.next_name.is_some();
    let new = button("new-model".into(), "New model…", Action::New, cx)
        .icon(IconName::Plus)
        .disabled(!can_change);
    // The buttons stay in reach in a small window, so the name gives way.
    let line = |entry: &ModelEntry, tags: Vec<Tag>| {
        let mut more = vec![entry.file.clone()];
        if card.has_labels && !entry.labels.is_empty() {
            more.push(entry.labels.join(", "));
        }
        h_flex()
            .flex_none()
            .min_h(px(44.))
            .px_3()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .pr_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_x_2()
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(shown_name(entry).to_owned()),
                            )
                            .children(tags),
                    )
                    .child(div().text_xs().text_color(muted).child(more.join(" · "))),
            )
    };
    let mut models = Vec::new();
    for entry in shown {
        let file = &entry.file;
        let is = |other: Option<&str>| other.is_some_and(|own| own.eq_ignore_ascii_case(file));
        let is_open = special.open == Some(file);
        let (is_selected, is_next) = (is(special.selected), is(special.next));
        let tags = [
            (is_open, "Open here"),
            (is_selected, "Selected on the radio"),
            (is_next && !is_selected, "Selected once you save"),
        ];
        let tags = tags.into_iter().filter(|(shown, _)| *shown);
        let tags = tags
            .map(|(_, text)| Tag::secondary().small().child(text))
            .collect();
        // Every row has these buttons, so they say which model they are for.
        let about = |action: &str| format!("{action} {}", shown_name(entry));
        let id = |action: &str| format!("{action}-{file}");
        let delete = button(id("delete"), "Delete", Action::Delete(entry.clone()), cx)
            .accessibility_label(about("Delete"))
            .disabled(!can_change || is_selected || is_next)
            .when(is_selected || is_next, |button| {
                button.tooltip("Select another model first, and save the radio's settings")
            });
        models.push(
            line(entry, tags)
                .child(
                    button(id("open"), "Open", Action::Open(file.clone()), cx)
                        .accessibility_label(about("Open"))
                        .disabled(is_open),
                )
                .when(special.next.is_some(), |line| {
                    let select = Action::Select(file.clone());
                    line.child(
                        button(id("select"), "Select", select, cx)
                            .accessibility_label(about("Select"))
                            .tooltip("Makes it the model that the radio starts with")
                            .disabled(is_next),
                    )
                })
                .child(
                    button(id("copy"), "Copy…", Action::Copy(entry.clone()), cx)
                        .accessibility_label(about("Copy"))
                        .disabled(!can_change),
                )
                .when(card.has_labels && !card.list.labels.is_empty(), |line| {
                    line.child(labels_of(entry, &card.list.labels, cx))
                })
                .child(delete),
        );
    }
    let deleted = card.deleted.iter().map(|entry| {
        let file = &entry.file;
        let restore = Action::Restore(file.clone());
        line(entry, Vec::new()).child(
            button(format!("restore-{file}"), "Bring back", restore, cx)
                .accessibility_label(format!("Bring back {}", shown_name(entry)))
                .disabled(!can_change),
        )
    });
    let deleted: Vec<_> = deleted.collect();

    let is_pending = special.next.is_some()
        && !(special.next.zip(special.selected))
            .is_some_and(|(next, now)| next.eq_ignore_ascii_case(now));
    let has_none = models.is_empty() && !ticked.is_empty();
    let list = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(
            h_flex()
                .px_3()
                .py_2()
                .justify_between()
                .border_b_1()
                .border_color(border)
                .child(div().text_color(muted).child(count))
                .child(
                    h_flex()
                        .gap_2()
                        .when(card.has_copies, |buttons| {
                            let id = "model-copies".into();
                            buttons.child(button(id, "Put back copies…", Action::ShowCopies, cx))
                        })
                        .child(new),
                ),
        )
        .when(is_pending, |list| {
            let text = "The other model is selected once you save the radio's settings.";
            let show = Action::ShowSettings;
            list.child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .border_b_1()
                    .border_color(border)
                    .child(hint(text, cx))
                    .child(button(
                        "show-settings".into(),
                        "Go to Radio settings",
                        show,
                        cx,
                    )),
            )
        })
        .child(
            v_flex()
                .id("card-models")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(models)
                .when(has_none, |list| {
                    list.child(
                        div()
                            .p_3()
                            .child(hint("No model has the labels that are ticked.", cx)),
                    )
                })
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
                            .child(hint(where_deleted, cx)),
                    )
                    .children(deleted)
                }),
        );
    h_flex()
        .size_full()
        .items_start()
        .when(card.has_labels, |screen| {
            screen.child(labels::column(card, ticked, settings, cx))
        })
        .child(list)
}

/// A list to tick a model's labels in, which stays open for more of them.
fn labels_of(
    entry: &ModelEntry,
    labels: &[String],
    cx: &mut Context<MainWindow>,
) -> impl IntoElement + use<> {
    let (entry, labels) = (entry.clone(), labels.to_vec());
    let main = cx.entity().downgrade();
    let button = Button::new(SharedString::from(format!("labels-{}", entry.file)))
        .small()
        .outline()
        .label("Labels")
        .accessibility_label(format!("Labels of {}", shown_name(&entry)))
        .on_click(|_, _, _| {});
    let area = format!("labels-{}", entry.file);
    let list = Popover::new(SharedString::from(format!("labels-of-{}", entry.file)))
        .anchor(gpui::Anchor::TopRight)
        .trigger(button)
        .content(move |_, _, cx| {
            let mut is_full = false;
            let ticks = labels.iter().map(|label| {
                let on = entry.labels.contains(label);
                let fits = on || label_fits(&entry.labels, label);
                is_full |= !fits;
                let action =
                    Action::Change(CardChange::Label(entry.file.clone(), label.clone(), !on));
                let (main, id) = (main.clone(), label.clone());
                div()
                    .debug_selector(move || format!("label-of-{id}"))
                    .child(
                        Checkbox::new(SharedString::from(format!("label-of-{label}")))
                            .small()
                            .label(label.clone())
                            .checked(on)
                            .disabled(!fits)
                            .on_click(move |_, window, cx| {
                                let _ = main.update(cx, |main, cx| {
                                    main.model_action(action.clone(), window, cx);
                                });
                            }),
                    )
            });
            let ticks: Vec<_> = ticks.collect();
            v_flex()
                .id("labels-of")
                .min_w(px(160.))
                .max_w(px(260.))
                .max_h(px(360.))
                .overflow_y_scroll()
                .gap_2()
                .text_sm()
                .children(ticks)
                .when(is_full, |list| {
                    list.child(hint(
                        "The radio has no room for the grey ones in this model.",
                        cx,
                    ))
                })
        });
    div().debug_selector(move || area).child(list)
}

pub fn menu_item(
    label: impl Into<SharedString>,
    action: Action,
    main: &WeakEntity<MainWindow>,
) -> PopupMenuItem {
    let main = main.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = main.update(cx, |main, cx| main.model_action(action.clone(), window, cx));
    })
}

pub fn button(
    id: String,
    label: &'static str,
    action: Action,
    cx: &mut Context<MainWindow>,
) -> Button {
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
pub fn delete_question(entry: &ModelEntry, is_etx: bool, has_changes: bool) -> (String, String) {
    let mut detail = match is_etx {
        true => "You can bring it back here until you close the file.",
        false => {
            "It moves to the card's folder for deleted models, and you can bring it back here."
        }
    }
    .to_owned();
    if has_changes {
        detail += " Your unsaved changes to it are lost.";
    }
    (format!("Delete {}?", shown_name(entry)), detail)
}
