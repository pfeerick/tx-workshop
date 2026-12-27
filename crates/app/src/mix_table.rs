// SPDX-License-Identifier: GPL-3.0-or-later

//! The table of a model's mixes, grouped by channel.

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Pixels, Render, ScrollHandle,
    SharedString, Styled, Subscription, Window, div, prelude::*, px, relative,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    menu::{DropdownMenu, PopupMenuItem},
    scroll::ScrollableElement,
    tag::Tag,
    tooltip::Tooltip,
    v_flex,
};
use tx_workshop_model::{Amount, CHANNELS, MAX_MIXES, MixId, RadioType, Source};

use crate::describe::{self, Line};
use crate::document::Document;
use crate::mix_editor::{Closed, MixEditor};

const CHANNEL_WIDTH: Pixels = px(72.);
const COMBINE_WIDTH: Pixels = px(84.);
const SOURCE_WIDTH: Pixels = px(156.);
const WEIGHT_WIDTH: Pixels = px(116.);
const OFFSET_WIDTH: Pixels = px(68.);
const SWITCH_WIDTH: Pixels = px(116.);

pub struct MixTable {
    document: Entity<Document>,
    editor: Option<(Entity<MixEditor>, Subscription)>,
    scroll: ScrollHandle,
    _observer: Subscription,
}

impl MixTable {
    pub fn new(document: Entity<Document>, cx: &mut Context<Self>) -> MixTable {
        let observer = cx.observe(&document, |_, _, cx| cx.notify());
        MixTable {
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

    fn open_mix(&self, cx: &App) -> Option<MixId> {
        self.editor.as_ref().map(|(editor, _)| editor.read(cx).id())
    }

    fn open(&mut self, id: MixId, window: &mut Window, cx: &mut Context<Self>) {
        self.editor = MixEditor::open(&self.document, id, window, cx).map(|editor| {
            let closed = cx.subscribe(&editor, |this, _, _: &Closed, cx| {
                this.editor = None;
                cx.notify();
            });
            (editor, closed)
        });
        cx.notify();
    }

    /// Fills the open form again after the mixes changed outside it.
    pub fn refresh_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.open_mix(cx) {
            self.open(id, window, cx);
        }
    }

    pub fn add(&mut self, channel: u32, window: &mut Window, cx: &mut Context<Self>) {
        // It starts without a source, so it does nothing until the person
        // picks one.
        let added = self.document.update(cx, |document, cx| {
            cx.notify();
            document.edit(|model| model.add_mix(channel, usize::MAX, Source::NONE))
        });
        match added {
            Ok(id) => self.open(id, window, cx),
            // The buttons are disabled when the model is full.
            Err(error) => eprintln!("Could not add a mix: {error}"),
        }
    }

    fn add_menu(&self, full: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let table = cx.entity().downgrade();
        Button::new("add-mix")
            .small()
            .outline()
            .icon(IconName::Plus)
            .label("Add mix")
            .disabled(full)
            .dropdown_menu(move |menu, _, cx| {
                let used: Vec<_> = table
                    .upgrade()
                    .map(|table| {
                        let document = table.read(cx).document.read(cx);
                        (document.lines().iter()).map(|l| l.mix.channel).collect()
                    })
                    .unwrap_or_default();
                (0..CHANNELS).fold(menu.scrollable(true).max_h(px(320.)), |menu, channel| {
                    let table = table.clone();
                    let name = describe::channel(Some(channel));
                    let label = match used.contains(&Some(channel)) {
                        true => name,
                        false => format!("{name} (unused)"),
                    };
                    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = table.update(cx, |this, cx| this.add(channel, window, cx));
                    }))
                })
            })
    }

    fn row(
        &self,
        index: usize,
        line: &Line,
        open: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = line.mix.id;
        let muted = cx.theme().muted_foreground;
        let mix = &line.mix;
        let cell = |width: Pixels| div().w(width).flex_none().pr_2().truncate();
        let no_offset = mix.offset == Amount::Percent(0);

        let mut tags = Vec::new();
        if !mix.name.is_empty() {
            tags.push(Tag::primary().outline().small().child(mix.name.clone()));
        }
        tags.extend(
            describe::extras(mix)
                .into_iter()
                .map(|text| Tag::secondary().small().child(text)),
        );

        h_flex()
            .id(("mix", index))
            .debug_selector(move || format!("mix-{index}"))
            .min_h(px(36.))
            .px_3()
            .py_1()
            .cursor_pointer()
            .tab_index(0)
            .aria_label(SharedString::from(describe::summary(line)))
            .hover(|row| row.bg(cx.theme().accent.opacity(0.6)))
            .focus_visible(|row| row.bg(cx.theme().accent))
            .when(open, |row| row.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.open_mix(cx) == Some(id) {
                    this.editor = None;
                    cx.notify();
                } else {
                    this.open(id, window, cx);
                }
            }))
            .child(
                cell(COMBINE_WIDTH)
                    .when(line.first, |cell| cell.text_color(muted))
                    .child(describe::combine(line)),
            )
            .child(
                h_flex()
                    .w(SOURCE_WIDTH)
                    .flex_none()
                    .gap_1()
                    .pr_2()
                    .child(
                        div()
                            .when(line.source_name.is_some(), |cell| cell.flex_none())
                            .truncate()
                            .when(mix.source.is_none(), |cell| cell.text_color(muted))
                            .when(!mix.source.is_none(), |cell| {
                                cell.font_weight(gpui::FontWeight::MEDIUM)
                            })
                            .child(if mix.source.is_none() {
                                "---".to_owned()
                            } else {
                                line.source.clone()
                            }),
                    )
                    .children(line.source_name.clone().map(|name| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(name)
                    }))
                    .children(warning(
                        index,
                        line,
                        self.document.read(cx).hardware().radio,
                        cx,
                    )),
            )
            .child(
                div()
                    .w(WEIGHT_WIDTH)
                    .flex_none()
                    .pr_4()
                    .child(weight(line, cx)),
            )
            .child(
                cell(OFFSET_WIDTH)
                    .when(no_offset, |cell| cell.text_color(muted))
                    .child(line.offset.clone()),
            )
            .child(
                cell(SWITCH_WIDTH)
                    .when(mix.switch.is_none(), |cell| cell.text_color(muted))
                    .child(match mix.switch.is_none() {
                        true => "Always".to_owned(),
                        false => line.switch.clone().unwrap_or_default(),
                    }),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .flex_wrap()
                    .gap_1()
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
            )
    }

    fn channel(
        &self,
        channel: Option<u32>,
        lines: &[(usize, Line)],
        full: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.open_mix(cx);
        let rows = lines.iter().map(|(index, line)| {
            let is_open = open == Some(line.mix.id);
            let editor = (self.editor.as_ref())
                .filter(|_| is_open)
                .map(|(editor, _)| editor.clone());
            v_flex()
                .when(!line.first, |row| {
                    row.border_t_1()
                        .border_color(cx.theme().border.opacity(0.6))
                })
                .child(self.row(*index, line, is_open, cx))
                .children(editor)
        });
        let rows: Vec<_> = rows.collect();
        let name = describe::channel(channel);
        h_flex()
            .items_stretch()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .group("channel")
                    .w(CHANNEL_WIDTH)
                    .flex_none()
                    .items_start()
                    .justify_between()
                    .pt_2()
                    .pl_3()
                    .pr_1()
                    .bg(cx.theme().muted)
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .children(channel.map(|channel| {
                        Button::new(("add-to", channel))
                            .xsmall()
                            .ghost()
                            .icon(IconName::Plus)
                            .disabled(full)
                            .accessibility_label(format!("Add a mix to {name}"))
                            .tooltip(format!("Add a mix to {name}"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add(channel, window, cx);
                            }))
                    })),
            )
            .child(v_flex().flex_1().min_w_0().children(rows))
            .into_any_element()
    }
}

impl Render for MixTable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        let problem = document.model().mix_list_problem();
        let lines: Vec<_> = document.lines().iter().cloned().enumerate().collect();
        let muted = cx.theme().muted_foreground;
        if let Some(problem) = problem {
            return v_flex()
                .p_6()
                .gap_1()
                .child("These mixes can't be shown or edited.")
                .child(div().text_sm().text_color(muted).child(format!(
                    "The app isn't sure how to read them: {problem}. The file is left as it is."
                )));
        }
        let full = lines.len() >= MAX_MIXES;
        let groups: Vec<_> = lines
            .chunk_by(|(_, a), (_, b)| a.mix.channel == b.mix.channel)
            .map(|lines| self.channel(lines[0].1.mix.channel, lines, full, cx))
            .collect();
        let heading = |width: Pixels, text: &'static str| div().w(width).flex_none().child(text);

        v_flex()
            .size_full()
            .min_w_0()
            .child(
                h_flex()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(format!("{} of {MAX_MIXES} mixes", lines.len())),
                    )
                    .child(self.add_menu(full, cx)),
            )
            .child(
                h_flex()
                    .py_1p5()
                    .border_y_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(muted)
                    .child(heading(CHANNEL_WIDTH + px(12.), "Channel").pl_3())
                    .child(heading(COMBINE_WIDTH, "Combine"))
                    .child(heading(SOURCE_WIDTH, "Source"))
                    .child(heading(WEIGHT_WIDTH, "Weight"))
                    .child(heading(OFFSET_WIDTH, "Offset"))
                    .child(heading(SWITCH_WIDTH, "On when"))
                    .child("More"),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("mixes")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(groups)
                            .when(lines.is_empty(), |table| {
                                table.child(
                                    div()
                                        .p_6()
                                        .text_color(muted)
                                        .child("This model has no mixes yet. Add one to start."),
                                )
                            }),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

/// A sign on a mix that won't do what it seems to.
fn warning(index: usize, line: &Line, radio: &RadioType, cx: &App) -> Option<impl IntoElement> {
    let missing = line.mix.missing_on(radio);
    let text = if missing.is_empty() {
        line.mix
            .source
            .is_none()
            .then(|| "This mix has no effect until it has a source.".to_owned())?
    } else {
        format!(
            "The {} doesn't have {}. The radio will replace that with nothing the next time it \
             saves this model.",
            radio.short_name,
            missing.join(" or ")
        )
    };
    Some(
        div()
            .id(("warning", index))
            .flex_none()
            .child(
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(cx.theme().warning),
            )
            .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx)),
    )
}

/// The weight as text, over a bar that starts in the middle and is full at
/// 100% either way.
fn weight(line: &Line, cx: &App) -> impl IntoElement {
    let bar = match line.mix.weight {
        Amount::Percent(percent) => {
            let length = percent.unsigned_abs().min(100) as f32 / 200.;
            let start = if percent < 0 { 0.5 - length } else { 0.5 };
            Some((start, length))
        }
        Amount::Source(_) => None,
    };
    v_flex()
        .gap_1()
        .child(div().truncate().child(line.weight.clone()))
        .children(bar.map(|(start, length)| {
            div()
                .relative()
                .h(px(3.))
                .w_full()
                .rounded_full()
                .bg(cx.theme().border)
                .child(
                    div()
                        .absolute()
                        .h_full()
                        .left(relative(start))
                        .w(relative(length))
                        .bg(cx.theme().primary),
                )
        }))
}
