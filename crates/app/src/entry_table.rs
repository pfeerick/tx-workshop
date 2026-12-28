// SPDX-License-Identifier: GPL-3.0-or-later

//! The table for a part of a model that has a fixed number of entries, such as
//! its 64 logical switches.

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable, button::Button, h_flex,
    scroll::ScrollableElement, tag::Tag, v_flex,
};
use tx_workshop_model::{CustomCurve, Error, LineId, Model, Part, RadioType};

use crate::curve_drawing;
use crate::document::Document;
use crate::entry_form::{EntryForm, FormEvent, Layout};
use crate::form;
use crate::lines::{self, LineTable, Selection};

/// What sets one of these tables apart from the others.
pub struct Page {
    pub part: Part,
    /// For the names of the rows in tests.
    pub id: &'static str,
    /// Their titles and widths. A width of 0 takes what is left.
    pub columns: &'static [(&'static str, f32)],
    /// Above the table.
    pub heading: fn(&Document) -> String,
    pub rows: fn(&Document) -> Vec<Row>,
    pub form: fn(&Document, u8) -> Layout,
    pub add: Option<Add>,
    /// What each entry is, if they can be copied.
    pub line: Option<fn(u8) -> LineId>,
}

/// A button that adds an entry.
pub struct Add {
    pub label: &'static str,
    pub is_full: fn(&Document) -> bool,
    /// Returns the number of the new one.
    pub add: fn(&mut Model, &RadioType) -> Result<u8, Error>,
}

pub struct Row {
    pub number: u8,
    /// One for each column.
    pub cells: Vec<String>,
    /// After the last column.
    pub tags: Vec<String>,
    pub warnings: Vec<String>,
    /// What is wrong between this entry and others. It is always in sight.
    pub conflict: Option<String>,
    /// A small drawing at the end of the row.
    pub curve: Option<CustomCurve>,
    /// Whether the entry does anything.
    pub used: bool,
    /// The whole entry on one line.
    pub summary: String,
}

impl Row {
    /// For a group of settings: its label, and what it says now.
    pub fn setting(number: u8, label: String, text: String) -> Row {
        Row {
            number,
            summary: match label.is_empty() {
                true => text.clone(),
                false => format!("{label}: {text}"),
            },
            cells: vec![label, text],
            tags: Vec::new(),
            warnings: Vec::new(),
            conflict: None,
            curve: None,
            used: true,
        }
    }
}

pub struct EntryTable {
    document: Entity<Document>,
    page: &'static Page,
    /// Whether it is part of a longer page, which scrolls and has the title.
    in_section: bool,
    form: Option<(Entity<EntryForm>, Subscription)>,
    selection: Selection,
    scroll: ScrollHandle,
    _observer: Subscription,
}

impl EntryTable {
    pub fn new(
        document: Entity<Document>,
        page: &'static Page,
        cx: &mut Context<Self>,
    ) -> EntryTable {
        let observer = cx.observe(&document, |_, _, cx| cx.notify());
        EntryTable {
            document,
            page,
            in_section: false,
            form: None,
            selection: Selection::default(),
            scroll: ScrollHandle::new(),
            _observer: observer,
        }
    }

    pub fn in_section(
        document: Entity<Document>,
        page: &'static Page,
        cx: &mut Context<Self>,
    ) -> EntryTable {
        EntryTable {
            in_section: true,
            ..EntryTable::new(document, page, cx)
        }
    }

    /// What the entries say, on one line, and their warnings.
    pub fn summary(&self, cx: &App) -> (String, Vec<String>) {
        let document = self.document.read(cx);
        if document.model().problem(self.page.part).is_some() {
            return ("Can't be shown or edited".into(), Vec::new());
        }
        let mut rows = (self.page.rows)(document);
        let warnings = rows.iter_mut().flat_map(|row| row.warnings.drain(..));
        let warnings = warnings.collect();
        let summary = match rows.as_mut_slice() {
            // The label would repeat the section's title.
            [row] if row.cells.len() == 2 => std::mem::take(&mut row.cells[1]),
            rows => {
                // In a short list, it is worth knowing that one is off.
                let all = rows.len() <= 2;
                let used = rows.iter_mut().filter(|row| all || row.used);
                let texts = used.map(|row| std::mem::take(&mut row.summary));
                texts.collect::<Vec<_>>().join("; ")
            }
        };
        (summary, warnings)
    }

    /// Which entries get in each other's way.
    pub fn conflict(&self, cx: &App) -> Option<String> {
        let rows = (self.page.rows)(self.document.read(cx)).into_iter();
        let rows = rows.filter(|row| row.conflict.is_some());
        let names: Vec<_> = rows.map(|mut row| row.cells.swap_remove(0)).collect();
        (!names.is_empty()).then(|| format!("{} overlap", crate::parts::joined(&names)))
    }

    /// Whether the open form holds something that isn't valid.
    pub fn has_errors(&self, cx: &App) -> bool {
        (self.form.as_ref()).is_some_and(|(form, _)| form.read(cx).has_errors())
    }

    fn open_number(&self, cx: &App) -> Option<u8> {
        (self.form.as_ref()).map(|(form, _)| form.read(cx).number())
    }

    fn open(&mut self, number: u8, window: &mut Window, cx: &mut Context<Self>) {
        let (document, page) = (self.document.clone(), self.page);
        let alone = self.in_section && self.has_one_entry(cx);
        let form = cx.new(|cx| {
            let mut form = EntryForm::new(document, page, number, window, cx);
            form.set_alone(alone);
            form
        });
        let events = cx.subscribe_in(&form, window, |this, _, event, window, cx| match event {
            FormEvent::Closed => {
                this.form = None;
                cx.notify();
            }
            FormEvent::Added(number) => this.open_new(*number, window, cx),
        });
        self.form = Some((form, events));
        cx.notify();
    }

    /// Opens an entry that wasn't there before, and brings it into view.
    fn open_new(&mut self, number: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.open(number, window, cx);
        let rows = (self.page.rows)(self.document.read(cx));
        if let Some(place) = rows.iter().position(|row| row.number == number) {
            self.scroll.scroll_to_item(place);
        }
    }

    fn add(&mut self, add: &Add, window: &mut Window, cx: &mut Context<Self>) {
        let added = self.document.update(cx, |document, cx| {
            cx.notify();
            let radio = document.hardware().radio;
            document.edit(|model| (add.add)(model, radio))
        });
        match added {
            Ok(number) => self.open_new(number, window, cx),
            // The button is disabled when the model is full.
            Err(error) => eprintln!("Could not add an entry: {error}"),
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        cx.notify();
    }

    /// Fills the open form again after the model changed outside it.
    pub fn refresh_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selection.clear();
        let Some(number) = self.open_number(cx) else {
            return;
        };
        let rows = (self.page.rows)(self.document.read(cx));
        if rows.iter().any(|row| row.number == number) {
            self.open(number, window, cx);
        } else {
            self.form = None;
            cx.notify();
        }
    }

    /// Fills the form as the screen comes into view. If the page has only one
    /// entry, there is nothing to choose, so its form opens.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_editor(window, cx);
        if self.form.is_none() && self.page.add.is_none() {
            let rows = (self.page.rows)(self.document.read(cx));
            if let [row] = rows.as_slice() {
                self.open(row.number, window, cx);
            }
        }
    }

    /// If there is only ever one, there is nothing to choose.
    fn has_one_entry(&self, cx: &App) -> bool {
        self.page.add.is_none() && (self.page.rows)(self.document.read(cx)).len() == 1
    }

    /// What an entry is, if it can be copied.
    fn line(&self, number: u8) -> Option<LineId> {
        // The groups of settings under the sensors have numbers past theirs.
        let is_setting =
            self.page.part == Part::Telemetry && number >= crate::describe::telemetry::ALARMS;
        (self.page.line.filter(|_| !is_setting)).map(|line| line(number))
    }

    fn row(&self, row: Row, cx: &mut Context<Self>) -> AnyElement {
        let number = row.number;
        let id = self.page.id;
        let open = self.open_number(cx) == Some(number);
        let muted = cx.theme().muted_foreground;
        let cells = (self.page.columns.iter().zip(row.cells).enumerate()).map(
            |(index, ((_, width), text))| {
                div()
                    .map(|cell| match *width {
                        0. => cell.flex_1().min_w_0(),
                        width => cell.w(px(width)).flex_none(),
                    })
                    .pr_2()
                    .truncate()
                    .when(index == 0, |cell| cell.pl_3())
                    .when(index == 0 && row.used, |cell| {
                        cell.font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .when(!row.used, |cell| cell.text_color(muted))
                    .child(text)
            },
        );
        let cells: Vec<_> = cells.collect();
        let tags = (row.tags.into_iter()).map(|text| Tag::secondary().small().child(text));
        let tags: Vec<_> = tags.collect();
        let warning = (!row.warnings.is_empty()).then(|| {
            let id = SharedString::from(format!("{id}-warning-{number}"));
            form::sign(id, row.warnings.join(" "), cx)
        });
        let conflict = row.conflict.map(|text| {
            div()
                .debug_selector(move || format!("{id}-conflict-{number}"))
                .flex_none()
                .child(form::conflict(text, cx))
        });
        let drawing = row.curve.map(|curve| {
            div()
                .w(px(44.))
                .h(px(28.))
                .mr_2()
                .flex_none()
                .child(curve_drawing::drawing(curve, false, cx))
        });
        // One that takes what is left must not share that with the tags.
        let has_wide = self.page.columns.iter().any(|(_, width)| *width == 0.);
        let form = (self.form.as_ref())
            .filter(|_| open)
            .map(|(form, _)| form.clone());

        let line = self.line(number);
        let row = h_flex()
            .id(SharedString::from(format!("{id}-{number}")))
            .debug_selector(move || format!("{id}-{number}"))
            .min_h(px(36.))
            .pr_3()
            .cursor_pointer()
            .tab_index(0)
            .aria_label(SharedString::from(row.summary))
            .hover(|row| row.bg(cx.theme().accent.opacity(0.6)))
            .focus_visible(|row| row.bg(cx.theme().accent))
            .when(open, |row| row.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, event, window, cx| {
                if line.is_some_and(|line| lines::click(this, line, event, cx)) {
                    return;
                }
                if this.open_number(cx) == Some(number) {
                    this.form = None;
                    cx.notify();
                } else {
                    this.open(number, window, cx);
                }
            }))
            .children(cells)
            .child(
                h_flex()
                    .when(!has_wide, |more| more.flex_1().min_w_0().flex_wrap())
                    .gap_1()
                    .children(conflict)
                    .children(warning)
                    .children(tags),
            )
            .children(drawing)
            .children(line.map(|line| lines::button(&format!("{id}-{number}"), line, cx)))
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .small()
                .text_color(muted),
            );
        let row = match line {
            Some(line) => lines::row(self, row, line, cx),
            None => row.into_any_element(),
        };
        v_flex()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(row)
            .children(line.and_then(|line| lines::notes(self, line, cx)))
            .children(form)
            .into_any_element()
    }
}

fn titles_row(titles: impl Iterator<Item = gpui::Div>, cx: &App) -> gpui::Div {
    h_flex()
        .py_1p5()
        .pr_3()
        .border_y_1()
        .border_color(cx.theme().border)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .children(titles)
}

impl LineTable for EntryTable {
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
        let rows = (self.page.rows)(self.document.read(cx)).into_iter();
        rows.filter_map(|row| self.line(row.number)).collect()
    }

    fn open_form(&mut self, line: LineId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(number) = self.lines(cx).iter().position(|own| *own == line) {
            let rows = (self.page.rows)(self.document.read(cx));
            self.open_new(rows[number].number, window, cx);
        }
    }

    fn reveal(&self, line: LineId, cx: &App) {
        let place = self.lines(cx).iter().position(|own| *own == line);
        if let Some(place) = place {
            self.scroll.scroll_to_item(place);
        }
    }

    fn refill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(number) = self.open_number(cx) {
            self.open(number, window, cx);
        }
    }
}

impl Render for EntryTable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        if let Some(problem) = document.model().problem(self.page.part) {
            return form::problem(problem, cx);
        }
        let heading = (self.page.heading)(document);
        let rows = (self.page.rows)(document);
        let one_form = (self.form.as_ref()).filter(|_| self.in_section && self.has_one_entry(cx));
        if let Some((form, _)) = one_form {
            return v_flex().child(form.clone());
        }
        let add = self.page.add.as_ref().map(|add| {
            Button::new("add")
                .small()
                .outline()
                .flex_none()
                .icon(IconName::Plus)
                .label(add.label)
                .debug_selector(|| "add-entry".into())
                .disabled((add.is_full)(document))
                .on_click(cx.listener(|this, _, window, cx| this.add(add, window, cx)))
        });
        let muted = cx.theme().muted_foreground;
        let rows: Vec<_> = rows.into_iter().map(|row| self.row(row, cx)).collect();
        let titles = (self.page.columns.iter().enumerate()).map(|(index, (title, width))| {
            div()
                .map(|cell| match *width {
                    0. => cell.flex_1().min_w_0(),
                    width => cell.w(px(width)).flex_none(),
                })
                .when(index == 0, |cell| cell.pl_3())
                .child(*title)
        });
        // Over the menu and the arrow at the end of each row.
        let end = div().flex_none().w(px(match self.page.line {
            Some(_) => 34.,
            None => 14.,
        }));
        let titles = titles.chain([end]);

        let table = v_flex().min_w_0();
        if self.in_section {
            return table
                .pb_3()
                .child(div().px_3().pb_2().text_color(muted).child(heading))
                .child(titles_row(titles, cx))
                .children(rows);
        }
        table
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .justify_between()
                    .child(div().text_sm().text_color(muted).child(heading))
                    .children(add),
            )
            .child(titles_row(titles, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id(self.page.id)
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(rows),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}
