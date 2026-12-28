// SPDX-License-Identifier: GPL-3.0-or-later

//! The list of the copies that the app made of a card's models, to put some of
//! them back.

use gpui::{
    AnyElement, App, Context, EventEmitter, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    scroll::ScrollableElement,
    v_flex,
};
use tx_workshop_model::{CopiedModel, CopyState, ModelBackup};

use crate::form;
use crate::models::shown_name;
use crate::radio_saving::time_text;

/// The copies to put back, and the names of their files.
pub struct PutBack(pub ModelBackup, pub Vec<String>);

pub struct ModelCopies {
    backups: Vec<ModelBackup>,
    /// Whether the files that are replaced get a copy.
    is_kept: bool,
    /// The copies that were made together and have a tick, and their files. Only
    /// one version of a model can go back, so they all come from one time.
    ticked: Option<(usize, Vec<String>)>,
}

impl EventEmitter<PutBack> for ModelCopies {}

impl ModelCopies {
    pub fn new(backups: Vec<ModelBackup>, is_kept: bool) -> ModelCopies {
        ModelCopies {
            backups,
            is_kept,
            ticked: None,
        }
    }

    fn is_ticked(&self, place: usize, file: &str) -> bool {
        (self.ticked.as_ref())
            .is_some_and(|(own, files)| *own == place && files.iter().any(|own| own == file))
    }

    fn tick(&mut self, place: usize, files: Vec<String>, on: bool, cx: &mut Context<Self>) {
        let mut now = match self.ticked.take() {
            Some((own, now)) if own == place => now,
            _ => Vec::new(),
        };
        now.retain(|own| !files.contains(own));
        if on {
            now.extend(files);
        }
        self.ticked = (!now.is_empty()).then_some((place, now));
        cx.notify();
    }

    fn row(&self, place: usize, copy: &CopiedModel, cx: &mut Context<Self>) -> AnyElement {
        let file = copy.model.file.clone();
        let id = SharedString::from(format!("copy-{place}-{file}"));
        let selector = id.to_string();
        let own = shown_name(&copy.model);
        let mut caution = None;
        let about = match &copy.on_card {
            CopyState::Same => "The card has the same.".to_owned(),
            CopyState::Missing => "It isn't on the card any more.".to_owned(),
            CopyState::Changed { model, loses_id } => {
                if *loses_id {
                    caution = Some(
                        "The copy has no ID of its own for its receivers, so the radio gives it \
                         the present owner's ID. Receivers that know the model by another ID \
                         won't connect. To change only the ID, use Model setup, RF modules.",
                    );
                }
                match shown_name(model) {
                    now if now == own => "The card has another version of it.".to_owned(),
                    now => format!("It replaces “{now}”, which has this file now."),
                }
            }
        };
        let is_same = copy.on_card == CopyState::Same;
        v_flex()
            .py_1p5()
            .child(
                div().debug_selector(move || selector).child(
                    Checkbox::new(id)
                        .small()
                        .label(own.to_owned())
                        .checked(self.is_ticked(place, &file))
                        .disabled(is_same)
                        .on_click(cx.listener({
                            let file = file.clone();
                            move |this, on: &bool, _, cx| {
                                this.tick(place, vec![file.clone()], *on, cx);
                            }
                        })),
                ),
            )
            .child(
                v_flex()
                    // Under the name and not under the tick.
                    .pl_6()
                    .child(form::hint(format!("{file} · {about}"), cx))
                    .children(caution.map(|text| form::notice(text, cx))),
            )
            .into_any_element()
    }

    fn group(&self, place: usize, backup: &ModelBackup, cx: &mut Context<Self>) -> AnyElement {
        let can_go: Vec<_> = (backup.models.iter())
            .filter(|copy| copy.on_card != CopyState::Same)
            .map(|copy| copy.model.file.clone())
            .collect();
        let has_all = can_go.iter().all(|file| self.is_ticked(place, file));
        let all = (can_go.len() > 1).then(|| {
            Button::new(("all-copies", place))
                .xsmall()
                .outline()
                .label(if has_all { "None" } else { "All" })
                .debug_selector(move || format!("all-copies-{place}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tick(place, can_go.clone(), !has_all, cx);
                }))
        });
        let rows = backup.models.iter().map(|copy| self.row(place, copy, cx));
        let rows: Vec<_> = rows.collect();
        v_flex()
            .py_2()
            .pr_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(time_text(backup.made_at)),
                    )
                    .children(all),
            )
            .children(rows)
            .into_any_element()
    }

    fn put_back(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((place, files)) = self.ticked.clone() {
            cx.emit(PutBack(self.backups[place].clone(), files));
        }
    }
}

impl Render for ModelCopies {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let groups = self.backups.iter().enumerate();
        let groups: Vec<_> = groups
            .map(|(place, backup)| self.group(place, backup, cx))
            .collect();
        let count = self.ticked.as_ref().map_or(0, |(_, files)| files.len());
        v_flex()
            .gap_3()
            .text_sm()
            .child(match self.is_kept {
                true => {
                    "The app made these copies before it changed the files on the card. What \
                         was changed in a model since then goes too, but the file that is there \
                         now is kept as a new copy."
                }
                false => {
                    "The app made these copies before it changed the files on the card. What \
                         was changed in a model since then is lost, because backups are turned \
                         off."
                }
            })
            .child(
                "The radio has to be off, or connected as a USB drive. Models that go back \
                 together have to be from the same time.",
            )
            .child(
                v_flex()
                    .max_h(px(360.))
                    .overflow_y_scrollbar()
                    .children(groups),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("no-model-copies").label("Cancel").on_click(
                        |_, window: &mut Window, cx: &mut App| {
                            window.close_dialog(cx);
                        },
                    ))
                    .child(
                        Button::new("put-back-models")
                            .primary()
                            .label(match count {
                                0 => "Put back".to_owned(),
                                1 => "Put back 1 model".to_owned(),
                                count => format!("Put back {count} models"),
                            })
                            .disabled(count == 0)
                            .debug_selector(|| "put-back-models".into())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.put_back(window, cx);
                            })),
                    ),
            )
    }
}
