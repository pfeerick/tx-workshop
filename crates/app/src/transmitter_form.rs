// SPDX-License-Identifier: GPL-3.0-or-later

//! The form for a transmitter's name and card folder.

use gpui::{
    Context, Entity, EventEmitter, IntoElement, ParentElement, PathPromptOptions, Render,
    SharedString, Styled, Window, div, prelude::*,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputState},
    v_flex,
};

use crate::form;
use crate::transmitters::{self, MAX_NAME, NAME_LIMIT, Transmitter};
use crate::workspace::sentence;

pub enum FormEvent {
    /// The transmitter as it should be from now on, or `None` to take it out of
    /// the list.
    Done(Option<Transmitter>),
    Cancelled,
}

pub struct TransmitterForm {
    transmitter: Transmitter,
    name: Entity<InputState>,
    error: Option<SharedString>,
    /// A chosen folder is being read.
    reading: bool,
}

impl EventEmitter<FormEvent> for TransmitterForm {}

impl TransmitterForm {
    pub fn new(
        transmitter: Transmitter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TransmitterForm {
        let name = cx.new(|cx| {
            form::text_state(transmitter.name.clone(), Some(NAME_LIMIT), window, cx)
                .placeholder(transmitter.usual_name())
        });
        TransmitterForm {
            transmitter,
            name,
            error: None,
            reading: false,
        }
    }

    fn done(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.chars().count() > MAX_NAME {
            self.error = Some(format!("A name can have up to {MAX_NAME} characters.").into());
            cx.notify();
            return;
        }
        let transmitter = Transmitter {
            name,
            ..self.transmitter.clone()
        };
        cx.emit(FormEvent::Done(Some(transmitter)));
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(mut folders))) => {
                    if let Some(folder) = folders.pop() {
                        this.use_folder(folder, cx);
                    }
                }
                Ok(Err(error)) => {
                    this.error = Some(format!("Couldn't show the folder picker: {error}").into());
                    cx.notify();
                }
                Ok(Ok(None)) | Err(_) => {}
            });
        })
        .detach();
    }

    /// Takes a folder if it has a card of the same type of radio.
    pub fn use_folder(&mut self, folder: std::path::PathBuf, cx: &mut Context<Self>) {
        self.reading = true;
        self.error = None;
        cx.notify();
        let read = cx.background_spawn(async move {
            let board = transmitters::card_board(&folder);
            (folder, board)
        });
        cx.spawn(async move |this, cx| {
            let (folder, board) = read.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = false;
                match (board, &this.transmitter.board) {
                    (Err(error), _) => this.error = Some(sentence(&error)),
                    (Ok(Some(there)), Some(known)) if there != *known => {
                        let there = transmitters::radio_name(&there);
                        let known = transmitters::radio_name(known);
                        this.error = Some(
                            format!(
                                "That card is from a {there}, and this transmitter is a {known}. \
                                 Open the card to add it as another transmitter."
                            )
                            .into(),
                        );
                    }
                    (Ok(board), _) => {
                        this.transmitter.board = board;
                        this.transmitter.folder = folder;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for TransmitterForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let title = |title: &'static str| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(title)
        };
        let radio = self.transmitter.board.as_deref();
        let radio = radio.map_or(
            "Not known until you open it".into(),
            transmitters::radio_name,
        );
        let name = Input::new(&self.name).small().aria_label("Name");
        let name = form::paste_what_fits(name, &self.name, NAME_LIMIT);
        v_flex()
            .gap_4()
            .text_sm()
            .child(
                v_flex().gap_1().child(title("Name")).child(
                    div()
                        .debug_selector(|| "transmitter-name".into())
                        .child(name),
                ),
            )
            .child(v_flex().gap_1().child(title("Radio")).child(radio))
            .child(
                v_flex().gap_1().child(title("Card folder")).child(
                    h_flex()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.transmitter.folder.display().to_string()),
                        )
                        .child(
                            Button::new("choose-folder")
                                .small()
                                .outline()
                                .label("Change…")
                                .loading(self.reading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_folder(window, cx);
                                })),
                        ),
                ),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .p_2()
                    .rounded(theme.radius)
                    .bg(theme.danger.opacity(0.12))
                    .child(error)
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("remove-transmitter")
                            .small()
                            .danger()
                            .outline()
                            .label("Remove from the list")
                            .tooltip("Nothing on the card is deleted")
                            .debug_selector(|| "remove-transmitter".into())
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FormEvent::Done(None)))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("cancel-transmitter")
                            .small()
                            .outline()
                            .label("Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FormEvent::Cancelled))),
                    )
                    .child(
                        Button::new("save-transmitter")
                            .small()
                            .primary()
                            .label("Save")
                            .disabled(self.reading)
                            .debug_selector(|| "save-transmitter".into())
                            .on_click(cx.listener(|this, _, _, cx| this.done(cx))),
                    ),
            )
    }
}
