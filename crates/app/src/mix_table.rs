// SPDX-License-Identifier: GPL-3.0-or-later

//! The table of a model's mixes, grouped by channel.

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Pixels, Render, ScrollHandle,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    menu::{DropdownMenu, PopupMenuItem},
    scroll::ScrollableElement,
    tag::Tag,
    v_flex,
};
use tx_workshop_model::{
    Amount, LineId, LineKind, MAX_MIXES, MixId, Part, PastePlace, RadioType, Source,
};

use crate::describe::{self, Line};
use crate::document::Document;
use crate::form::{self, Closed};
use crate::lines::{self, LineTable, Selection};
use crate::mix_editor::MixEditor;

const CHANNEL_WIDTH: Pixels = px(84.);
const COMBINE_WIDTH: Pixels = px(84.);
const SOURCE_WIDTH: Pixels = px(156.);
const WEIGHT_WIDTH: Pixels = px(116.);
const OFFSET_WIDTH: Pixels = px(68.);
const SWITCH_WIDTH: Pixels = px(116.);

pub struct MixTable {
    document: Entity<Document>,
    editor: Option<(Entity<MixEditor>, Subscription)>,
    selection: Selection,
    scroll: ScrollHandle,
    _observer: Subscription,
}

impl MixTable {
    pub fn new(document: Entity<Document>, cx: &mut Context<Self>) -> MixTable {
        let observer = cx.observe(&document, |_, _, cx| cx.notify());
        MixTable {
            document,
            editor: None,
            selection: Selection::default(),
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
        self.selection.clear();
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
                let Some(open) = table.upgrade() else {
                    return menu;
                };
                let document = open.read(cx).document.read(cx);
                let labels = lines::groups(LineKind::Mix, document);
                let menu = menu.scrollable(true).max_h(px(320.));
                labels.into_iter().fold(menu, |menu, (channel, label)| {
                    let table = table.clone();
                    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = table.update(cx, |this, cx| this.add(channel, window, cx));
                    }))
                })
            })
    }

    fn row(&self, index: usize, line: &Line, open: bool, cx: &mut Context<Self>) -> AnyElement {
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
            describe::extras(line)
                .into_iter()
                .map(|text| Tag::secondary().small().child(text)),
        );

        let row = h_flex()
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
            .on_click(cx.listener(move |this, event, window, cx| {
                if lines::click(this, LineId::Mix(id), event, cx) {
                    return;
                }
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
                form::source_cell(&mix.source, &line.source, line.source_name.as_deref(), cx)
                    .w(SOURCE_WIDTH)
                    .flex_none()
                    .pr_2()
                    .children(warning(
                        index,
                        line,
                        self.document.read(cx).hardware().radio,
                        cx,
                    )),
            )
            .child(div().w(WEIGHT_WIDTH).flex_none().pr_4().child(weight(
                &line.weight,
                &line.mix.weight,
                cx,
            )))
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
            .child(lines::button(&format!("mix-{index}"), LineId::Mix(id), cx))
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .small()
                .text_color(muted),
            );
        lines::row(self, row, LineId::Mix(id), cx)
    }

    /// Pastes to any channel or input, also one that has no lines yet.
    fn paste_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let copied = lines::count(lines::copied(LineKind::Mix, cx)?.lines());
        let table = cx.entity().downgrade();
        let button = Button::new("paste")
            .small()
            .outline()
            .icon(IconName::Copy)
            .label(format!("Paste {copied}"))
            .debug_selector(|| "paste".into())
            .dropdown_menu(move |menu, _, cx| {
                let Some(open) = table.upgrade() else {
                    return menu;
                };
                let groups = lines::groups(LineKind::Mix, open.read(cx).document.read(cx));
                let own = lines::paste_item("In their own channels", &table, PastePlace::Own);
                let menu = menu.scrollable(true).max_h(px(320.)).item(own).separator();
                groups.into_iter().fold(menu, |menu, (group, label)| {
                    let position = usize::MAX;
                    let place = PastePlace::In { group, position };
                    menu.item(lines::paste_item(label, &table, place))
                })
            });
        Some(button)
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
                .children(lines::notes(self, LineId::Mix(line.mix.id), cx))
                .children(editor)
        });
        let rows: Vec<_> = rows.collect();
        let name = describe::channel(channel);
        let given = channel.and_then(|channel| self.document.read(cx).channel_name(channel));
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
                    .pb_1()
                    .pl_3()
                    .pr_1()
                    .bg(cx.theme().muted)
                    .child(form::group_name(name.clone(), given, cx))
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

impl LineTable for MixTable {
    fn document(&self) -> &Entity<Document> {
        &self.document
    }

    fn selection(&self) -> &Selection {
        &self.selection
    }

    fn selection_mut(&mut self) -> &mut Selection {
        &mut self.selection
    }

    fn lines(&self, cx: &App) -> Vec<LineId> {
        let lines = self.document.read(cx).lines().iter();
        lines.map(|line| LineId::Mix(line.mix.id)).collect()
    }

    fn open_form(&mut self, line: LineId, window: &mut Window, cx: &mut Context<Self>) {
        if let LineId::Mix(id) = line {
            self.open(id, window, cx);
        }
    }

    fn reveal(&self, line: LineId, cx: &App) {
        let document = self.document.read(cx);
        let mut groups = document
            .lines()
            .chunk_by(|a, b| a.mix.channel == b.mix.channel);
        let is_it = |one: &Line| LineId::Mix(one.mix.id) == line;
        if let Some(place) = groups.position(|group| group.iter().any(is_it)) {
            self.scroll.scroll_to_item(place);
        }
    }

    fn refill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.open_mix(cx) {
            self.open(id, window, cx);
        }
    }
}

impl Render for MixTable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        let problem = document.model().problem(Part::Mixes);
        let lines: Vec<_> = document.lines().iter().cloned().enumerate().collect();
        let muted = cx.theme().muted_foreground;
        if let Some(problem) = problem {
            return form::problem(problem, cx);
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
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .children(self.paste_menu(cx))
                            .child(self.add_menu(full, cx)),
                    ),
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
fn warning(index: usize, line: &Line, radio: &RadioType, cx: &App) -> Option<AnyElement> {
    let mut texts = Vec::new();
    if line.unreached {
        texts.push(format!(
            "The {} never gets to this mix, because it stops at one above that has no source \
             it can use.",
            radio.short_name
        ));
    }
    texts.extend(form::missing(&line.mix.missing_on(radio), radio));
    if line.mix.source.is_none() {
        texts.push("This mix has no effect until it has a source.".to_owned());
        if !radio.has_colour_screen {
            texts.push("The mixes after it have none either.".to_owned());
        }
    }
    if texts.is_empty() {
        return None;
    }
    let text = texts.join(" ");
    Some(form::sign(("warning", index), text, cx))
}

/// The weight as text, over a bar.
pub fn weight(text: &str, weight: &Amount, cx: &App) -> impl IntoElement + use<> {
    let bar = match weight {
        Amount::Percent(percent) => Some(form::bar(*percent, cx)),
        Amount::Source(_) => None,
    };
    v_flex()
        .gap_1()
        .child(div().truncate().child(text.to_owned()))
        .children(bar)
}
