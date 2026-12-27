// SPDX-License-Identifier: GPL-3.0-or-later

//! A page with a section for each group of settings. Sections fold open in
//! place, and show a short summary while they are folded. The model's setup and
//! the radio's settings both look like this, as they do on the radio.

use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, io};

use crate::document::Document;
use crate::entry_table::{EntryTable, Page};
use crate::form;
use crate::global_functions::GlobalFunctions;
use crate::radio_document::{self, RadioDocument};
use crate::radio_group::{self, RadioGroup};
use crate::session::Places;
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable, button::Button, h_flex, scroll::ScrollableElement, v_flex,
};

const MODEL: &str = "model";
const RADIO: &str = "radio";
const RADIO_SETUP: &str = "Radio setup";
const GLOBAL_FUNCTIONS: &str = "Global functions";
/// Open until the person folds or opens something.
const FIRST_OPEN: &str = "model Name and labels";

enum Body {
    /// Part of the model, to edit.
    Table(Entity<EntryTable>),
    /// Some of the radio's settings.
    Settings(Entity<RadioGroup>),
    /// The radio's global functions, in a table that follows them.
    Functions {
        table: Entity<EntryTable>,
        _source: Entity<GlobalFunctions>,
    },
}

struct Section {
    /// Sections of the same page of the radio have one heading above them.
    page: Option<&'static str>,
    title: &'static str,
    body: Body,
}

/// The page's name and the title of each open section, for all pages.
struct OpenSections(BTreeSet<String>);

impl gpui::Global for OpenSections {}

pub struct SectionPage {
    /// Tells the sections of this page from others with the same title.
    name: &'static str,
    /// For the page with the radio's settings.
    radio: Option<Entity<RadioDocument>>,
    sections: Vec<Section>,
    scroll: ScrollHandle,
    _observer: Subscription,
}

/// The open sections. A file that isn't there is from before the first change.
fn read(file: &Path) -> BTreeSet<String> {
    match fs::read_to_string(file) {
        Ok(text) => text.lines().map(str::to_owned).collect(),
        Err(_) => BTreeSet::from([FIRST_OPEN.to_owned()]),
    }
}

fn write(file: &Path, open: &BTreeSet<String>) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let lines: Vec<_> = open.iter().map(|section| format!("{section}\n")).collect();
    fs::write(file, lines.concat())
}

impl SectionPage {
    /// For parts of the model, each with its title.
    pub fn of_model(
        document: &Entity<Document>,
        pages: &[(&'static str, &'static Page)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionPage {
        let sections = pages.iter().map(|(title, page)| Section {
            page: None,
            title,
            body: Body::Table(cx.new(|cx| EntryTable::in_section(document.clone(), page, cx))),
        });
        let sections = sections.collect();
        let observer = cx.observe(document, |_, _, cx| cx.notify());
        let mut this = SectionPage::new(MODEL, None, sections, observer, cx);
        this.show(window, cx);
        this
    }

    pub fn of_radio(radio: &Entity<RadioDocument>, cx: &mut Context<Self>) -> SectionPage {
        let observer = cx.observe(radio, |this, _, cx| {
            this.follow_radio(cx);
            cx.notify();
        });
        let mut this = SectionPage::new(RADIO, Some(radio.clone()), Vec::new(), observer, cx);
        this.follow_radio(cx);
        this
    }

    /// Makes a section for each group of the radio's settings that hasn't got
    /// one yet.
    fn follow_radio(&mut self, cx: &mut Context<Self>) {
        let Some(radio) = self.radio.clone() else {
            return;
        };
        let groups = radio.read(cx).settings().groups().iter();
        let mut groups: Vec<_> = groups.map(|group| (group.page, group.title)).collect();
        // This has its own table, also for a radio that has none yet.
        let has_table = radio.read(cx).file().can_edit_global_functions();
        if has_table && !groups.iter().any(|(_, title)| *title == GLOBAL_FUNCTIONS) {
            let trainer = groups.iter().position(|(_, title)| *title == "Trainer");
            let setup = groups.iter().rposition(|(page, _)| *page == RADIO_SETUP);
            let place = trainer.or(setup.map(|last| last + 1));
            groups.insert(
                place.unwrap_or(groups.len()),
                (RADIO_SETUP, GLOBAL_FUNCTIONS),
            );
        }
        let mut old = std::mem::take(&mut self.sections);
        for (page, title) in groups {
            let old = old
                .iter()
                .position(|section| {
                    let is_table = matches!(section.body, Body::Functions { .. });
                    section.title == title && is_table == (has_table && title == GLOBAL_FUNCTIONS)
                })
                .map(|i| old.remove(i));
            self.sections.push(old.unwrap_or_else(|| Section {
                page: Some(page),
                title,
                body: match has_table && title == GLOBAL_FUNCTIONS {
                    true => {
                        let functions = cx.new(|cx| GlobalFunctions::new(radio.clone(), cx));
                        let table = functions.read(cx).table.clone();
                        Body::Functions {
                            table,
                            _source: functions,
                        }
                    }
                    false => Body::Settings(cx.new(|cx| RadioGroup::new(radio.clone(), title, cx))),
                },
            }));
        }
    }

    fn new(
        name: &'static str,
        radio: Option<Entity<RadioDocument>>,
        sections: Vec<Section>,
        observer: Subscription,
        cx: &mut App,
    ) -> SectionPage {
        if !cx.has_global::<OpenSections>() {
            let open = read(&cx.global::<Places>().sections);
            cx.set_global(OpenSections(open));
        }
        SectionPage {
            name,
            radio,
            sections,
            scroll: ScrollHandle::new(),
            _observer: observer,
        }
    }

    #[cfg(test)]
    pub fn group(&self, title: &str) -> Option<Entity<RadioGroup>> {
        let section = self
            .sections
            .iter()
            .find(|section| section.title == title)?;
        match &section.body {
            Body::Settings(group) => Some(group.clone()),
            _ => None,
        }
    }

    /// The titles, for a list to jump from, with the page that each starts.
    pub fn titles(&self) -> Vec<(Option<&'static str>, &'static str)> {
        let mut last = None;
        let titles = self.sections.iter().map(|section| {
            let page = section.page.filter(|page| last != Some(*page));
            last = section.page;
            (page, section.title)
        });
        titles.collect()
    }

    fn key(&self, index: usize) -> String {
        format!("{} {}", self.name, self.sections[index].title)
    }

    fn is_open(&self, index: usize, cx: &App) -> bool {
        cx.global::<OpenSections>().0.contains(&self.key(index))
    }

    fn set_open(&mut self, index: usize, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key(index);
        let file = cx.global::<Places>().sections.clone();
        let sections = &mut cx.global_mut::<OpenSections>().0;
        if open {
            sections.insert(key);
        } else {
            sections.remove(&key);
        }
        let written = write(&file, sections);
        if open {
            self.get_ready(index, window, cx);
        }
        if let Err(error) = written {
            eprintln!("Could not remember the open sections: {error}");
        }
        cx.notify();
    }

    fn get_ready(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A field with an error keeps what was typed.
        if let Body::Table(table) | Body::Functions { table, .. } = &self.sections[index].body
            && !table.read(cx).has_errors(cx)
        {
            table.update(cx, |table, cx| table.show(window, cx));
        }
    }

    /// Opens a section and brings it to the top.
    pub fn jump(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.sections.len() {
            if !self.is_open(index, cx) {
                self.set_open(index, true, window, cx);
            }
            self.scroll.scroll_to_top_of_item(index);
            cx.notify();
        }
    }

    fn tables(&self) -> impl Iterator<Item = (usize, &Entity<EntryTable>)> {
        let sections = self.sections.iter().enumerate();
        sections.filter_map(|(index, section)| match &section.body {
            Body::Table(table) | Body::Functions { table, .. } => Some((index, table)),
            Body::Settings(_) => None,
        })
    }

    pub fn has_errors(&self, cx: &App) -> bool {
        self.tables()
            .any(|(_, table)| table.read(cx).has_errors(cx))
    }

    /// Shows the first form that holds something that isn't valid.
    pub fn show_errors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let with_errors = (self.tables()).find(|(_, table)| table.read(cx).has_errors(cx));
        if let Some((index, _)) = with_errors {
            self.jump(index, window, cx);
        }
    }

    pub fn refresh_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tables: Vec<_> = self.tables().map(|(_, table)| table.clone()).collect();
        for table in tables {
            table.update(cx, |table, cx| table.refresh_editor(window, cx));
        }
    }

    /// Fills the open sections as the page comes into view.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for index in 0..self.sections.len() {
            if self.is_open(index, cx) {
                self.get_ready(index, window, cx);
            }
        }
    }

    fn section(&self, index: usize, heading: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let section = &self.sections[index];
        let title = section.title;
        let open = self.is_open(index, cx);
        let muted = cx.theme().muted_foreground;
        let (summary, warnings) = match &section.body {
            Body::Table(table) | Body::Functions { table, .. } => {
                let (summary, warnings) = table.read(cx).summary(cx);
                // The first entry can have the same name as the section.
                let start = format!("{title}: ");
                let summary = summary.strip_prefix(&start).unwrap_or(&summary);
                (summary.to_owned(), warnings)
            }
            Body::Settings(group) => {
                let summary = radio_group::summary(group.read(cx).settings(cx));
                (summary, Vec::new())
            }
        };
        let warning = (!warnings.is_empty()).then(|| {
            let id = SharedString::from(format!("section-warning-{title}"));
            form::sign(id, warnings.join(" "), cx)
        });
        let body = open.then(|| match &section.body {
            Body::Table(table) | Body::Functions { table, .. } => {
                div().pl_6().child(table.clone()).into_any_element()
            }
            Body::Settings(group) => div().px_3().pb_3().child(group.clone()).into_any_element(),
        });
        let label = SharedString::from(format!("{title}: {summary}"));
        let chevron = match open {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };

        v_flex()
            .flex_none()
            .children(heading.map(|heading| {
                div()
                    .px_3()
                    .pt_5()
                    .pb_2()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(heading.to_owned())
            }))
            .child(
                h_flex()
                    .id(("section", index))
                    .debug_selector(move || format!("section-{title}"))
                    .min_h(px(40.))
                    .pl_3()
                    // Clear of the scroll bar.
                    .pr_5()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .cursor_pointer()
                    .tab_index(0)
                    .aria_label(label)
                    .aria_expanded(open)
                    .hover(|row| row.bg(cx.theme().accent.opacity(0.6)))
                    .focus_visible(|row| row.bg(cx.theme().accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_open(index, !open, window, cx);
                    }))
                    .child(Icon::new(chevron).small().text_color(muted))
                    .child(
                        div()
                            .flex_none()
                            .min_w(px(170.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .when(!open, |text| text.child(summary)),
                    )
                    .children(warning),
            )
            .children(body)
            .into_any_element()
    }
}

impl Render for SectionPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let titles = self.titles().into_iter().enumerate();
        let sections = titles.map(|(index, (heading, _))| self.section(index, heading, cx));
        let sections: Vec<_> = sections.collect();
        let note = self.radio.clone().map(|radio| radio_note(&radio, cx));
        v_flex().size_full().min_w_0().children(note).child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    v_flex()
                        .id(self.name)
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .children(sections),
                )
                .vertical_scrollbar(&self.scroll),
        )
    }
}

/// Says what happens to changes of the radio's settings.
fn radio_note(radio: &Entity<RadioDocument>, cx: &App) -> gpui::Div {
    let file = radio.read(cx).file();
    let changes = file.changes();
    let note = match file.is_damaged() {
        true => {
            "The radio's settings file, RADIO/radio.yml, is damaged: a part of it is missing, or \
             it was changed without a new checksum. So nothing can be changed here. If you have \
             a copy of the file, put it on the card in place of this one."
        }
        false => {
            "Changes here are for the simulated radio only. The app doesn't save them to the \
             card, so they are gone when you close it."
        }
    };
    let line = v_flex()
        .flex_1()
        .min_w_0()
        .text_color(match file.is_damaged() {
            true => cx.theme().foreground,
            false => cx.theme().muted_foreground,
        })
        .child(note)
        .when(!changes.is_empty(), |line| {
            line.child(format!("Changed: {}", radio_document::names(&changes)))
        });
    let discard = (!changes.is_empty()).then(|| {
        let radio = radio.clone();
        Button::new("discard-radio-settings")
            .small()
            .outline()
            .label("Undo all")
            .debug_selector(|| "discard-radio-settings".into())
            .on_click(move |_, _, cx| {
                radio.update(cx, |radio, cx| {
                    radio.discard();
                    cx.notify();
                });
            })
    });
    h_flex()
        .px_3()
        .py_2()
        .gap_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(line)
        .children(discard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_open_sections() {
        let folder = crate::session::tests::own_folder();
        let file = folder.join("some/sections.txt");
        assert_eq!(read(&file), BTreeSet::from([FIRST_OPEN.to_owned()]));
        for open in [&["model Trims", "radio Sound"][..], &[]] {
            let open: BTreeSet<_> = open.iter().map(|&section| section.to_owned()).collect();
            write(&file, &open).unwrap();
            assert_eq!(read(&file), open);
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
