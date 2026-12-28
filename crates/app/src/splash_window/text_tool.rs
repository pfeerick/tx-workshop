// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes words on the start-up picture. They can be changed and moved until they
//! are put there, and are only dots after that.

use gpui::{
    Context, Entity, Focusable, IntoElement, ParentElement, SharedString, Styled, Subscription,
    Window, div, prelude::*, relative,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::{InputEvent, InputState},
    slider::{Slider, SliderEvent, SliderState},
    v_flex,
};
use tx_workshop_splash::{Editor, Text};

use super::SplashWindow;
use crate::form::{Limit, labelled, notice, text_field_of_width, text_state};

/// More never fits, and each change draws all of them again.
const LONGEST: usize = 100;

pub struct Writing {
    pub text: Text,
    /// Where the first capital letter starts, in dots.
    pub place: (i32, i32),
    /// Until the person moves it, the text stays in the middle.
    pub is_moved: bool,
    pub words: Entity<InputState>,
    height: Entity<SliderState>,
    _changes: [Subscription; 2],
}

impl SplashWindow {
    pub(super) fn start_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(writing) = &self.writing {
            return writing.words.focus_handle(cx).focus(window, cx);
        }
        let Some(open) = self.open.as_ref().filter(|_| self.fitting.is_none()) else {
            return;
        };
        let format = open.editor.format();
        let mut text = self.last_text.clone();
        text.words.clear();
        text.shade = self.tool.shade;
        let highest = (*Text::HEIGHTS.end()).min(format.height as u8);
        text.height = text.height.min(highest);
        let limit = Some(Limit::Letters(LONGEST));
        let words = cx.new(|cx| text_state(String::new(), limit, window, cx));
        words.focus_handle(cx).focus(window, cx);
        let typed = cx.subscribe_in(&words, window, |this, words, event, window, cx| {
            match event {
                InputEvent::Change => {
                    let words = words.read(cx).value().to_string();
                    this.change_text(|text| text.words = words, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.finish_text(cx);
                    // For the shortcuts, as the field is gone.
                    this.focus.focus(window, cx);
                }
                _ => {}
            }
        });
        let height = cx.new(|_| {
            let slider = SliderState::new()
                .min(f32::from(*Text::HEIGHTS.start()))
                .max(f32::from(highest))
                .step(1.);
            slider.default_value(f32::from(text.height))
        });
        let sized = cx.subscribe(&height, |this, _, event, cx| {
            let (SliderEvent::Change(to) | SliderEvent::Release(to)) = event;
            let to = to.end().round() as u8;
            this.change_text(|text| text.height = to, cx);
        });
        self.drawing = None;
        self.writing = Some(Writing {
            place: text.middle(format),
            text,
            is_moved: false,
            words,
            height,
            _changes: [typed, sized],
        });
        cx.notify();
    }

    pub(super) fn change_text(&mut self, change: impl FnOnce(&mut Text), cx: &mut Context<Self>) {
        if let Some(writing) = &mut self.writing {
            change(&mut writing.text);
            self.last_text = writing.text.clone();
            self.show_text(cx);
        }
    }

    pub(super) fn move_text(&mut self, place: (i32, i32), cx: &mut Context<Self>) {
        if let Some(writing) = &mut self.writing {
            writing.is_moved = true;
            writing.place = place;
            self.show_text(cx);
        }
    }

    fn show_text(&mut self, cx: &mut Context<Self>) {
        let (Some(writing), Some(open)) = (&mut self.writing, &self.open) else {
            return;
        };
        if !writing.is_moved {
            writing.place = writing.text.middle(open.editor.format());
        }
        let (text, (x, y)) = (writing.text.clone(), writing.place);
        self.edit(|editor| editor.write(&text, x, y), cx);
    }

    /// Makes the text a part of the picture.
    pub(super) fn finish_text(&mut self, cx: &mut Context<Self>) {
        if self.writing.take().is_some() {
            self.drawing = None;
            self.edit(Editor::release, cx);
        }
    }

    /// Whether there was a text to take back.
    pub(super) fn cancel_text(&mut self, cx: &mut Context<Self>) -> bool {
        let is_writing = self.writing.take().is_some();
        if is_writing {
            self.drawing = None;
            self.edit(Editor::cancel, cx);
        }
        is_writing
    }

    /// The settings of the text, in the place of those for drawing.
    pub(super) fn text_settings(
        &self,
        writing: &Writing,
        black: u8,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let text = &writing.text;
        let missing = text.missing();
        let missing = (!missing.is_empty()).then(|| {
            let missing: Vec<_> = missing.iter().map(char::to_string).collect();
            let text = format!("These can't be written: {}", missing.join(" "));
            notice(text, cx).debug_selector(|| "text-missing".into())
        });
        let check = |id: &'static str, label: &'static str, on: bool| {
            let check = Checkbox::new(id).small().label(label).checked(on);
            (check, move || id.to_owned())
        };
        let (bold, bold_name) = check("text-bold", "Bold", text.is_bold);
        let edge = match text.shade > black / 2 {
            true => "White edge",
            false => "Black edge",
        };
        let (edge, edge_name) = check("text-edge", edge, text.has_edge);
        let height: SharedString = format!("Height of capitals: {} dots", text.height).into();
        let slider = Slider::new(&writing.height).accessibility_label("Height of capitals");
        let limit = Some(Limit::Letters(LONGEST));
        let field = text_field_of_width(relative(1.), &writing.words, "Text", "", limit, false, cx);
        v_flex()
            .gap_4()
            .child(labelled("Text", field, cx))
            .children(missing)
            .child(labelled(height, slider, cx))
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        div()
                            .debug_selector(bold_name)
                            .child(bold.on_click(cx.listener(|this, on: &bool, _, cx| {
                                let on = *on;
                                this.change_text(|text| text.is_bold = on, cx);
                            }))),
                    )
                    .child(
                        div()
                            .debug_selector(edge_name)
                            .child(edge.on_click(cx.listener(|this, on: &bool, _, cx| {
                                let on = *on;
                                this.change_text(|text| text.has_edge = on, cx);
                            }))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("put-text")
                            .small()
                            .primary()
                            .label("Put it there")
                            .debug_selector(|| "put-text".into())
                            .disabled(text.words.trim().is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.finish_text(cx);
                                this.focus.focus(window, cx);
                            })),
                    )
                    .child(
                        Button::new("cancel-text")
                            .small()
                            .outline()
                            .label("Cancel")
                            .debug_selector(|| "cancel-text".into())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_text(cx);
                                this.focus.focus(window, cx);
                            })),
                    ),
            )
    }
}
