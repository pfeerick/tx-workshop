// SPDX-License-Identifier: GPL-3.0-or-later

//! The labels on the Manage models screen: a list to tick, to see only the models that
//! have them, and the form for the name of one.

use gpui::{
    Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, IconName, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::DropdownMenu,
    v_flex,
};
use tx_workshop_model::{LabelLanguage, ModelOrder};

use crate::form::{self, Limit, hint, labelled};
use crate::models::{self, Action, CardChange, CardModels, FormEvent, menu_item};
use crate::radio_group::RadioGroup;
use crate::workspace::{MainWindow, sentence};

/// The name that the radio has for it.
fn order_name(order: ModelOrder) -> &'static str {
    match order {
        ModelOrder::NameUp => "Name A-Z",
        ModelOrder::NameDown => "Name Z-A",
        ModelOrder::LongestAgo => "Least used",
        ModelOrder::LatestFirst => "Most used",
    }
}

/// The ticks that still mean something for these models.
pub fn still_there(ticked: &mut Vec<String>, card: &CardModels) {
    let has_unlabeled = has_unlabeled(card);
    ticked.retain(|label| match label == card.label_match.language.unlabeled {
        true => has_unlabeled,
        false => card.list.labels.contains(label),
    });
}

fn has_unlabeled(card: &CardModels) -> bool {
    card.list.models.iter().any(|model| model.labels.is_empty())
}

/// A label on its way to another place in the list.
#[derive(Clone)]
struct DraggedLabel(SharedString);

impl Render for DraggedLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_xs()
            .child(self.0.clone())
    }
}

/// The column with all labels and the order of the models.
pub fn column(
    card: &CardModels,
    ticked: &[String],
    settings: Option<(Entity<RadioGroup>, &'static str)>,
    cx: &mut Context<MainWindow>,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let mut rows = Vec::new();
    let labels = &card.list.labels;
    let row = |label: &str, count: usize, cx: &mut Context<MainWindow>| {
        let (name, id) = (label.to_owned(), label.to_owned());
        let check = Checkbox::new(SharedString::from(format!("label-{label}")))
            .small()
            .label(label.to_owned())
            .checked(ticked.iter().any(|other| other == label))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.model_action(Action::ClickLabel(name.clone()), window, cx);
            }));
        h_flex()
            .min_h(px(28.))
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(move || format!("label-{id}"))
                    .child(check),
            )
            .child(div().text_xs().text_color(muted).child(count.to_string()))
    };
    for (place, label) in labels.iter().enumerate() {
        let count = card.list.models_with(label).count();
        let menu = label_menu(label, place, labels.len(), cx);
        let menu = h_flex().w_6().flex_none().justify_center().child(menu);
        let dragged = DraggedLabel(label.clone().into());
        let drop = cx.theme().drop_target;
        let line = row(label, count, cx)
            .id(("label-row", place))
            .rounded(cx.theme().radius)
            .child(menu)
            .on_drag(dragged, |dragged, _, _, cx| {
                let dragged = dragged.clone();
                cx.new(|_| dragged)
            })
            .drag_over::<DraggedLabel>(move |style, _, _, _| style.bg(drop))
            .on_drop(
                cx.listener(move |this, dragged: &DraggedLabel, window, cx| {
                    let change = CardChange::MoveLabel(dragged.0.to_string(), place);
                    this.model_action(Action::Change(change), window, cx);
                }),
            );
        rows.push(line.into_any_element());
    }
    if has_unlabeled(card) {
        let models = card.list.models.iter();
        let count = models.filter(|model| model.labels.is_empty()).count();
        // The others have a menu here.
        rows.push(
            row(card.label_match.language.unlabeled, count, cx)
                .child(div().w_6().flex_none())
                .into_any_element(),
        );
    }
    let matching = match (card.label_match.only_one, card.label_match.any) {
        (true, _) => "Tick a label to see only its models.",
        (_, true) => "Shows the models with any of the ticked labels.",
        (_, false) => "Shows the models with all of the ticked labels.",
    };
    let main = cx.entity().downgrade();
    let order = card.list.order;
    let sort = Button::new("sort-models")
        .small()
        .outline()
        .label(order_name(order))
        .accessibility_label(format!("Sorted by {}", order_name(order)))
        .dropdown_caret(true)
        .on_click(|_, _, _| {})
        .dropdown_menu(move |menu, _, _| {
            ModelOrder::ALL.iter().fold(menu, |menu, each| {
                let action = Action::Change(CardChange::Sort(*each));
                menu.item(menu_item(order_name(*each), action, &main).checked(*each == order))
            })
        });
    v_flex()
        .id("card-labels")
        .w(px(210.))
        .flex_none()
        .h_full()
        .p_3()
        .gap_4()
        .overflow_y_scroll()
        .border_r_1()
        .border_color(cx.theme().border)
        .child(
            v_flex()
                .gap_1()
                .child("Labels")
                .children(rows)
                .child(hint(matching, cx))
                .child(
                    h_flex().pt_1().child(
                        models::button("new-label".into(), "New label…", Action::NewLabel, cx)
                            .icon(IconName::Plus),
                    ),
                ),
        )
        .child(
            v_flex()
                .gap_1()
                .child("Sort by")
                .child(h_flex().child(sort))
                .children(
                    matches!(order, ModelOrder::LongestAgo | ModelOrder::LatestFirst).then(|| {
                        hint(
                            "The radio goes by when a model was last selected, not by how often.",
                            cx,
                        )
                    }),
                ),
        )
        .children(settings.map(|(settings, settings_note)| {
            v_flex()
                .gap_1()
                .child("On the radio")
                .child(hint(settings_note, cx))
                .child(settings)
        }))
}

fn label_menu(
    label: &str,
    place: usize,
    count: usize,
    cx: &mut Context<MainWindow>,
) -> impl IntoElement + use<> {
    let main = cx.entity().downgrade();
    let label = label.to_owned();
    Button::new(SharedString::from(format!("menu-{label}")))
        .xsmall()
        .ghost()
        .icon(IconName::Ellipsis)
        .accessibility_label(format!("Change {label}"))
        .on_click(|_, _, _| {})
        .dropdown_menu(move |menu, _, _| {
            let to = |place| Action::Change(CardChange::MoveLabel(label.clone(), place));
            menu.item(menu_item(
                "Rename…",
                Action::RenameLabel(label.clone()),
                &main,
            ))
            .item(menu_item("Move up", to(place.saturating_sub(1)), &main).disabled(place == 0))
            .item(menu_item("Move down", to(place + 1), &main).disabled(place + 1 == count))
            .separator()
            .item(menu_item(
                "Delete…",
                Action::DeleteLabel(label.clone()),
                &main,
            ))
        })
}

/// The form for a new label, or for another name of one.
pub struct LabelForm {
    /// The label to rename, if it is one.
    label: Option<String>,
    others: Vec<String>,
    language: LabelLanguage,
    name: Entity<InputState>,
    error: Option<SharedString>,
    _entered: Subscription,
}

/// Leaves out what the radio left of a letter that it cut, such as `\xC3`.
fn without_cut_letter(label: &str) -> &str {
    let mut label = label;
    while let Some((rest, code)) = label.rsplit_once("\\x")
        && code.len() == 2
        && code.bytes().all(|digit| digit.is_ascii_hexdigit())
    {
        label = rest;
    }
    label
}

impl EventEmitter<FormEvent> for LabelForm {}

impl LabelForm {
    pub fn new(
        label: Option<String>,
        others: Vec<String>,
        language: LabelLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LabelForm {
        let text = label.as_deref().map(without_cut_letter);
        let text = text.unwrap_or_default().to_owned();
        let limit = Limit::Label(language);
        let name = cx.new(|cx| form::text_state(text, Some(limit), window, cx));
        name.update(cx, |name, cx| {
            name.focus(window, cx);
            // Typing replaces the old name.
            name.set_selections(vec![(0..name.value().len(), false)], cx);
        });
        LabelForm {
            label,
            others,
            language,
            _entered: cx.subscribe(&name, |this, _, event, cx| match event {
                InputEvent::PressEnter { .. } => this.done(cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            }),
            name,
            error: None,
        }
    }

    pub fn title(&self) -> String {
        match &self.label {
            Some(label) => format!("Rename {label}"),
            None => "New label".into(),
        }
    }

    fn done(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if self.label.as_ref() == Some(&name) {
            cx.emit(FormEvent::Cancelled);
            return;
        }
        let exists = self.others.contains(&name);
        // One that is on the card already may have a name that a new one can't.
        let result = match (&self.label, exists) {
            (None, true) => Err("The card already has this label.".into()),
            (Some(_), true) => Ok(()),
            (_, false) => (self.language.check_label(&name)).map_err(|error| sentence(&error)),
        };
        match result {
            Ok(()) => cx.emit(FormEvent::Done(match self.label.clone() {
                Some(label) => CardChange::RenameLabel(label, name),
                None => CardChange::AddLabel(name),
            })),
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }
}

impl Render for LabelForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = Input::new(&self.name).small().aria_label("Name");
        let name = form::paste_what_fits(name, &self.name, Limit::Label(self.language));
        let is_new = self.label.is_none();
        v_flex()
            .gap_4()
            .text_sm()
            .child(labelled("Name", name, cx).debug_selector(|| "label-name".into()))
            .children(
                (self.error.clone()).map(|error| div().text_color(cx.theme().danger).child(error)),
            )
            .when(!is_new, |form| {
                form.child(hint("All models with this label get the new name.", cx))
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("cancel-label")
                            .small()
                            .outline()
                            .label("Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FormEvent::Cancelled))),
                    )
                    .child(
                        Button::new("save-label")
                            .small()
                            .primary()
                            .label(if is_new { "Add" } else { "Rename" })
                            .debug_selector(|| "save-label".into())
                            .on_click(cx.listener(|this, _, _, cx| this.done(cx))),
                    ),
            )
    }
}

/// The question before two labels become one.
pub fn merge_question(label: &str, other: &str) -> (String, String) {
    (
        format!("Put {label} and {other} together?"),
        format!(
            "The card already has the label {other}. The models with {label} get that one instead, \
             and {label} goes away. You can't undo this."
        ),
    )
}

/// The question before deleting a label.
pub fn delete_question(label: &str, card: &CardModels) -> (String, String) {
    let detail = match card.list.models_with(label).count() {
        0 => "No model has it.".to_owned(),
        1 => "One model has it. The model stays, without this label.".to_owned(),
        count => format!("{count} models have it. The models stay, without this label."),
    };
    (format!("Delete the label {label}?"), detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_letter_is_left_out() {
        assert_eq!(without_cut_letter("Caf\\xC3"), "Caf");
        assert_eq!(without_cut_letter("Caf\\xE2\\x82"), "Caf");
        assert_eq!(without_cut_letter("Boxen"), "Boxen");
    }
}
