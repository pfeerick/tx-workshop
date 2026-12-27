// SPDX-License-Identifier: GPL-3.0-or-later

//! The table of a model's output channels.

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Pixels, Render, ScrollHandle,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable, checkbox::Checkbox, h_flex, scroll::ScrollableElement,
    tag::Tag, v_flex,
};
use tx_workshop_model::{Limit, Part};

use crate::describe::{self, OutputRow};
use crate::document::Document;
use crate::form::{self, Closed};
use crate::output_editor::{OutputEditor, Reset};

const CHANNEL_WIDTH: Pixels = px(72.);
const NAME_WIDTH: Pixels = px(96.);
const LIMIT_WIDTH: Pixels = px(92.);
const DIRECTION_WIDTH: Pixels = px(96.);

pub struct OutputTable {
    document: Entity<Document>,
    editor: Option<(Entity<OutputEditor>, [Subscription; 2])>,
    scroll: ScrollHandle,
    _observer: Subscription,
}

impl OutputTable {
    pub fn new(document: Entity<Document>, cx: &mut Context<Self>) -> OutputTable {
        let observer = cx.observe(&document, |_, _, cx| cx.notify());
        OutputTable {
            document,
            editor: None,
            scroll: ScrollHandle::new(),
            _observer: observer,
        }
    }

    /// Whether the open form holds something that isn't valid.
    pub fn has_errors(&self, cx: &App) -> bool {
        (self.editor.as_ref()).is_some_and(|(editor, _)| editor.read(cx).has_errors())
    }

    fn open_channel(&self, cx: &App) -> Option<u32> {
        (self.editor.as_ref()).map(|(editor, _)| editor.read(cx).channel())
    }

    fn open(&mut self, channel: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.editor = OutputEditor::open(&self.document, channel, window, cx).map(|editor| {
            let closed = cx.subscribe(&editor, |this, _, _: &Closed, cx| {
                this.editor = None;
                cx.notify();
            });
            let reset = cx.subscribe_in(&editor, window, |this, _, _: &Reset, window, cx| {
                this.refresh_editor(window, cx);
            });
            (editor, [closed, reset])
        });
        cx.notify();
    }

    /// Fills the open form again after the outputs changed outside it.
    pub fn refresh_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(channel) = self.open_channel(cx) {
            self.open(channel, window, cx);
        }
    }

    fn row(&self, row: &OutputRow, cx: &mut Context<Self>) -> AnyElement {
        let output = &row.output;
        let channel = output.channel;
        let open = self.open_channel(cx) == Some(channel);
        let muted = cx.theme().muted_foreground;
        let radio = self.document.read(cx).hardware().radio;
        let cell = |width: Pixels, quiet: bool| {
            let cell = div().w(width).flex_none().pr_2().truncate();
            cell.when(quiet, |cell| cell.text_color(muted))
        };
        let tags = (describe::output_extras(output).into_iter())
            .map(|text| Tag::secondary().small().child(text));
        let tags: Vec<_> = tags.collect();
        let title = describe::channel(Some(channel));
        let summary = format!("{title}: {}", describe::output_summary(row));
        let warning = form::missing(&output.missing_on(radio), radio)
            .map(|text| form::sign(("output-warning", channel), text, cx));
        let editor = (self.editor.as_ref())
            .filter(|_| open)
            .map(|(editor, _)| editor.clone());

        v_flex()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .id(("output", channel))
                    .debug_selector(move || format!("output-{channel}"))
                    .min_h(px(36.))
                    .pr_3()
                    .cursor_pointer()
                    .tab_index(0)
                    .aria_label(SharedString::from(summary))
                    .hover(|row| row.bg(cx.theme().accent.opacity(0.6)))
                    .focus_visible(|row| row.bg(cx.theme().accent))
                    .when(open, |row| row.bg(cx.theme().accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.open_channel(cx) == Some(channel) {
                            this.editor = None;
                            cx.notify();
                        } else {
                            this.open(channel, window, cx);
                        }
                    }))
                    .child(
                        cell(CHANNEL_WIDTH, !row.used)
                            .pl_3()
                            .when(row.used, |cell| {
                                cell.font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .child(title),
                    )
                    .child(cell(NAME_WIDTH, false).child(output.name.clone()))
                    .child(
                        cell(LIMIT_WIDTH, output.subtrim == Limit::Tenths(0))
                            .child(row.subtrim.clone()),
                    )
                    .child(cell(LIMIT_WIDTH, !row.used).child(row.min.clone()))
                    .child(cell(LIMIT_WIDTH, !row.used).child(row.max.clone()))
                    .child(
                        cell(DIRECTION_WIDTH, !output.reversed).child(match output.reversed {
                            true => "Reversed",
                            false => "Normal",
                        }),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .flex_wrap()
                            .gap_1()
                            .children(warning)
                            .children(tags),
                    )
                    .child(
                        Icon::new(if open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .small()
                        .text_color(muted),
                    ),
            )
            .children(editor)
            .into_any_element()
    }
}

impl Render for OutputTable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        if let Some(problem) = document.model().problem(Part::Outputs) {
            return form::problem(problem, cx);
        }
        let extended = document.described().extended_limits;
        let rows = document.outputs().to_vec();
        let used = rows.iter().filter(|row| row.used).count();
        let muted = cx.theme().muted_foreground;
        let rows: Vec<_> = rows.iter().map(|row| self.row(row, cx)).collect();
        let heading = |width: Pixels, text: &'static str| div().w(width).flex_none().child(text);

        v_flex()
            .size_full()
            .min_w_0()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(muted)
                            .child(format!("{used} of {} channels have mixes", rows.len())),
                    )
                    .child(
                        Checkbox::new("extended-limits")
                            .small()
                            .label("Allow limits up to 150%")
                            .checked(extended)
                            .on_click(cx.listener(|this, on: &bool, window, cx| {
                                let on = *on;
                                form::edit(&this.document, cx, |model| {
                                    model.set_extended_limits(on)
                                });
                                // A limit that was too far may be valid now.
                                this.refresh_editor(window, cx);
                            })),
                    ),
            )
            .child(
                h_flex()
                    .py_1p5()
                    .border_y_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(muted)
                    .child(heading(CHANNEL_WIDTH, "Channel").pl_3())
                    .child(heading(NAME_WIDTH, "Name"))
                    .child(heading(LIMIT_WIDTH, "Subtrim"))
                    .child(heading(LIMIT_WIDTH, "Min"))
                    .child(heading(LIMIT_WIDTH, "Max"))
                    .child(heading(DIRECTION_WIDTH, "Direction"))
                    .child("More"),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("outputs")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(rows),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}
