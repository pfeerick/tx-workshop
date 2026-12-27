// SPDX-License-Identifier: GPL-3.0-or-later

//! The app's own questions, for systems that have none. GPUI's stand-in lets the
//! mouse through to the window behind it, and cuts off long texts.

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, IntoElement, KeyBinding, KeyDownEvent,
    ParentElement, PromptButton, PromptResponse, Render, SharedString, Styled, Window, actions,
    div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme,
    button::{Button, ButtonVariants},
    h_flex, v_flex,
};

const CONTEXT: &str = "Question";

actions!(question, [NextAnswer, PreviousAnswer]);

struct Question {
    title: SharedString,
    detail: Option<SharedString>,
    answers: Vec<PromptButton>,
    /// The answer that Enter gives.
    marked: usize,
    focus: FocusHandle,
}

/// Shows questions inside the window instead of through the system.
pub fn use_own(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextAnswer, Some(CONTEXT)),
        KeyBinding::new("right", NextAnswer, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousAnswer, Some(CONTEXT)),
        KeyBinding::new("left", PreviousAnswer, Some(CONTEXT)),
    ]);
    cx.set_prompt_builder(|_, title, detail, answers, handle, window, cx| {
        let question = cx.new(|cx| Question::new(title, detail, answers, cx));
        handle.with_view(question, window, cx)
    });
}

impl Question {
    fn new(
        title: &str,
        detail: Option<&str>,
        answers: &[PromptButton],
        cx: &mut Context<Self>,
    ) -> Question {
        // Without a safe answer, Enter does nothing that can't be undone.
        let is_ok = |answer: &PromptButton| matches!(answer, PromptButton::Ok(_));
        let marked = (answers.iter().position(is_ok))
            .or_else(|| answers.iter().position(PromptButton::is_cancel));
        Question {
            title: title.to_owned().into(),
            detail: detail.map(|detail| detail.to_owned().into()),
            answers: answers.to_vec(),
            marked: marked.unwrap_or(0),
            focus: cx.focus_handle(),
        }
    }

    fn press(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => {
                if let Some(cancel) = self.answers.iter().position(PromptButton::is_cancel) {
                    cx.emit(PromptResponse(cancel));
                }
            }
            "enter" | "space" => cx.emit(PromptResponse(self.marked)),
            _ => {}
        }
        cx.stop_propagation();
    }

    /// Marks the answer that is so many places on.
    fn mark(&mut self, places: usize, cx: &mut Context<Self>) {
        self.marked = (self.marked + places) % self.answers.len();
        cx.notify();
    }
}

impl EventEmitter<PromptResponse> for Question {}

impl Focusable for Question {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Question {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let answers = self.answers.iter().enumerate().map(|(index, answer)| {
            let label = answer.label().clone();
            let selector = format!("answer-{label}");
            Button::new(("answer", index))
                .label(label)
                .debug_selector(move || selector)
                .map(|button| match index == self.marked {
                    true => button.primary(),
                    false => button.outline(),
                })
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(index))))
        });
        let answers: Vec<_> = answers.collect();
        div()
            .id("question")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            // Nothing behind it can be used.
            .occlude()
            .bg(gpui::black().opacity(0.5))
            .font_family(cx.theme().font_family.clone())
            .text_color(cx.theme().foreground)
            .text_sm()
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &NextAnswer, _, cx| this.mark(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousAnswer, _, cx| {
                this.mark(this.answers.len() - 1, cx);
            }))
            .on_key_down(cx.listener(|this, event, _, cx| this.press(event, cx)))
            .child(
                v_flex()
                    .w(px(420.))
                    .max_w(gpui::relative(0.9))
                    .p_5()
                    .gap_3()
                    .rounded(cx.theme().radius_lg)
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .shadow_lg()
                    .debug_selector(|| "question".into())
                    .child(
                        div()
                            .w_full()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.title.clone()),
                    )
                    .children((self.detail.clone()).map(|detail| div().w_full().child(detail)))
                    .child(
                        h_flex()
                            .pt_2()
                            .gap_2()
                            .flex_wrap()
                            .justify_end()
                            .children(answers),
                    ),
            )
    }
}
