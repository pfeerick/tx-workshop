// SPDX-License-Identifier: GPL-3.0-or-later

//! The table of a model's input lines, grouped by input.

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
    Amount, InputLineId, LineId, LineKind, MAX_INPUT_LINES, Part, PastePlace, RadioType, Side,
    Source, SourceKind,
};

use crate::describe::{self, InputRow};
use crate::document::Document;
use crate::form::{self, Closed};
use crate::input_editor::InputEditor;
use crate::lines::{self, LineTable, Selection};
use crate::mix_table::weight;

const INPUT_WIDTH: Pixels = px(84.);
const SOURCE_WIDTH: Pixels = px(140.);
const WEIGHT_WIDTH: Pixels = px(108.);
const OFFSET_WIDTH: Pixels = px(64.);
const SIDE_WIDTH: Pixels = px(104.);
const SWITCH_WIDTH: Pixels = px(108.);

pub struct InputTable {
    document: Entity<Document>,
    editor: Option<(Entity<InputEditor>, Subscription)>,
    selection: Selection,
    scroll: ScrollHandle,
    _observer: Subscription,
}

impl InputTable {
    pub fn new(document: Entity<Document>, cx: &mut Context<Self>) -> InputTable {
        let observer = cx.observe(&document, |_, _, cx| cx.notify());
        InputTable {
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

    fn open_line(&self, cx: &App) -> Option<InputLineId> {
        self.editor.as_ref().map(|(editor, _)| editor.read(cx).id())
    }

    fn open(&mut self, id: InputLineId, window: &mut Window, cx: &mut Context<Self>) {
        self.editor = InputEditor::open(&self.document, id, window, cx).map(|editor| {
            let closed = cx.subscribe(&editor, |this, _, _: &Closed, cx| {
                this.editor = None;
                cx.notify();
            });
            (editor, closed)
        });
        cx.notify();
    }

    /// Fills the open form again after the lines changed outside it.
    pub fn refresh_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selection.clear();
        if let Some(id) = self.open_line(cx) {
            self.open(id, window, cx);
        }
    }

    pub fn add(&mut self, input: u32, window: &mut Window, cx: &mut Context<Self>) {
        // Last, so that the lines that are there keep working. The buttons are
        // disabled when the model is full.
        let added = form::edit(&self.document, cx, |model| {
            model.add_input_line(input, usize::MAX, Source::NONE)
        });
        if let Some(id) = added {
            self.open(id, window, cx);
        }
    }

    fn add_menu(&self, full: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let table = cx.entity().downgrade();
        Button::new("add-input-line")
            .small()
            .outline()
            .icon(IconName::Plus)
            .label("Add line")
            .disabled(full)
            .dropdown_menu(move |menu, _, cx| {
                let Some(open) = table.upgrade() else {
                    return menu;
                };
                let document = open.read(cx).document.read(cx);
                let labels = lines::groups(LineKind::InputLine, document);
                (labels.into_iter()).fold(
                    menu.scrollable(true).max_h(px(320.)),
                    |menu, (input, label)| {
                        let table = table.clone();
                        menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            let _ = table.update(cx, |this, cx| this.add(input, window, cx));
                        }))
                    },
                )
            })
    }

    fn row(&self, index: usize, row: &InputRow, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let line = &row.line;
        let id = line.id;
        let muted = cx.theme().muted_foreground;
        let cell = |width: Pixels| div().w(width).flex_none().pr_2().truncate();
        let mut tags = Vec::new();
        if !line.name.is_empty() {
            tags.push(Tag::primary().outline().small().child(line.name.clone()));
        }
        tags.extend(
            (describe::input_extras(row).into_iter())
                .map(|text| Tag::secondary().small().child(text)),
        );
        let radio = self.document.read(cx).hardware().radio;

        let row = h_flex()
            .id(("input-line", index))
            .debug_selector(move || format!("input-line-{index}"))
            .min_h(px(36.))
            .px_3()
            .py_1()
            .cursor_pointer()
            .tab_index(0)
            .aria_label(SharedString::from(describe::input_summary(row)))
            .hover(|row| row.bg(cx.theme().accent.opacity(0.6)))
            .focus_visible(|row| row.bg(cx.theme().accent))
            .when(open, |row| row.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, event, window, cx| {
                if lines::click(this, LineId::InputLine(id), event, cx) {
                    return;
                }
                if this.open_line(cx) == Some(id) {
                    this.editor = None;
                    cx.notify();
                } else {
                    this.open(id, window, cx);
                }
            }))
            .child(
                form::source_cell(&line.source, &row.source, row.source_name.as_deref(), cx)
                    .w(SOURCE_WIDTH)
                    .flex_none()
                    .pr_2()
                    .children(warning(index, row, radio, cx)),
            )
            .child(div().w(WEIGHT_WIDTH).flex_none().pr_4().child(weight(
                &row.weight,
                &line.weight,
                cx,
            )))
            .child(
                cell(OFFSET_WIDTH)
                    .when(line.offset == Amount::Percent(0), |cell| {
                        cell.text_color(muted)
                    })
                    .child(row.offset.clone()),
            )
            .child(
                cell(SIDE_WIDTH)
                    .when(line.side == Side::Both, |cell| cell.text_color(muted))
                    .child(describe::side(line.side)),
            )
            .child(
                cell(SWITCH_WIDTH)
                    .when(line.switch.is_none(), |cell| cell.text_color(muted))
                    .child(row.switch.clone().unwrap_or_else(|| "Always".to_owned())),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .flex_wrap()
                    .gap_1()
                    .children(tags),
            )
            .child(lines::button(
                &format!("input-line-{index}"),
                LineId::InputLine(id),
                cx,
            ))
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .small()
                .text_color(muted),
            );
        lines::row(self, row, LineId::InputLine(id), cx)
    }

    /// Pastes to any channel or input, also one that has no lines yet.
    fn paste_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let copied = lines::count(lines::copied(LineKind::InputLine, cx)?.lines());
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
                let groups = lines::groups(LineKind::InputLine, open.read(cx).document.read(cx));
                let own = lines::paste_item("In their own inputs", &table, PastePlace::Own);
                let menu = menu.scrollable(true).max_h(px(320.)).item(own).separator();
                groups.into_iter().fold(menu, |menu, (group, label)| {
                    let position = usize::MAX;
                    let place = PastePlace::In { group, position };
                    menu.item(lines::paste_item(label, &table, place))
                })
            });
        Some(button)
    }

    fn input(
        &self,
        input: Option<u32>,
        rows: &[(usize, InputRow)],
        full: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.open_line(cx);
        let lines = rows.iter().enumerate().map(|(place, (index, row))| {
            let is_open = open == Some(row.line.id);
            let editor = (self.editor.as_ref())
                .filter(|_| is_open)
                .map(|(editor, _)| editor.clone());
            v_flex()
                .when(place > 0, |line| {
                    line.border_t_1()
                        .border_color(cx.theme().border.opacity(0.6))
                })
                .child(self.row(*index, row, is_open, cx))
                .children(lines::notes(self, LineId::InputLine(row.line.id), cx))
                .children(editor)
        });
        let lines: Vec<_> = lines.collect();
        let names = self.document.read(cx).source_names();
        let own = describe::input(input, names);
        let given = (input.and_then(|input| u8::try_from(input).ok()))
            .and_then(|input| names.get(&SourceKind::Input(input)))
            .map(str::to_owned);
        h_flex()
            .items_stretch()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .w(INPUT_WIDTH)
                    .flex_none()
                    .items_start()
                    .justify_between()
                    .pt_2()
                    .pb_1()
                    .pl_3()
                    .pr_1()
                    .bg(cx.theme().muted)
                    .child(form::group_name(own.clone(), given, cx))
                    .children(input.map(|input| {
                        Button::new(("add-to-input", input))
                            .xsmall()
                            .ghost()
                            .icon(IconName::Plus)
                            .disabled(full)
                            .accessibility_label(format!("Add a line to {own}"))
                            .tooltip(format!("Add a line to {own}"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add(input, window, cx);
                            }))
                    })),
            )
            .child(v_flex().flex_1().min_w_0().children(lines))
            .into_any_element()
    }
}

impl LineTable for InputTable {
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
        let rows = self.document.read(cx).inputs().iter();
        rows.map(|row| LineId::InputLine(row.line.id)).collect()
    }

    fn open_form(&mut self, line: LineId, window: &mut Window, cx: &mut Context<Self>) {
        if let LineId::InputLine(id) = line {
            self.open(id, window, cx);
        }
    }

    fn reveal(&self, line: LineId, cx: &App) {
        let document = self.document.read(cx);
        let mut groups = document
            .inputs()
            .chunk_by(|a, b| a.line.input == b.line.input);
        let is_it = |one: &InputRow| LineId::InputLine(one.line.id) == line;
        if let Some(place) = groups.position(|group| group.iter().any(is_it)) {
            self.scroll.scroll_to_item(place);
        }
    }

    fn refill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.open_line(cx) {
            self.open(id, window, cx);
        }
    }
}

impl Render for InputTable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        if let Some(problem) = document.model().problem(Part::Inputs) {
            return form::problem(problem, cx);
        }
        let rows: Vec<_> = document.inputs().iter().cloned().enumerate().collect();
        let muted = cx.theme().muted_foreground;
        let full = rows.len() >= MAX_INPUT_LINES;
        let groups: Vec<_> = rows
            .chunk_by(|(_, a), (_, b)| a.line.input == b.line.input)
            .map(|rows| self.input(rows[0].1.line.input, rows, full, cx))
            .collect();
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
                    .child(div().min_w_0().text_sm().text_color(muted).child(format!(
                        "{} of {MAX_INPUT_LINES} lines. An input uses its first line that applies.",
                        rows.len()
                    )))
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
                    .child(heading(INPUT_WIDTH + px(12.), "Input").pl_3())
                    .child(heading(SOURCE_WIDTH, "Source"))
                    .child(heading(WEIGHT_WIDTH, "Weight"))
                    .child(heading(OFFSET_WIDTH, "Offset"))
                    .child(heading(SIDE_WIDTH, "Works on"))
                    .child(heading(SWITCH_WIDTH, "Used when"))
                    .child("More"),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("inputs")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(groups)
                            .when(rows.is_empty(), |table| {
                                table.child(
                                    div().p_6().text_color(muted).child(
                                        "This model has no inputs yet. Add a line to start.",
                                    ),
                                )
                            }),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

/// A sign on a line that won't do what it seems to.
fn warning(index: usize, row: &InputRow, radio: &RadioType, cx: &App) -> Option<AnyElement> {
    let line = &row.line;
    let text = if let Some(text) = form::missing(&line.missing_on(radio), radio) {
        text
    } else if line.side == Side::Never {
        "The radio never uses this line, because it works on neither side of its source.".into()
    } else if row.never_reached {
        "The radio never uses this line, because one above it always applies first. Give that \
         one a condition, or move this one up."
            .into()
    } else if line.source.is_none() {
        "This line has no source yet.".into()
    } else {
        return None;
    };
    Some(form::sign(("input-warning", index), text, cx))
}
