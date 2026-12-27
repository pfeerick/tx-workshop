// SPDX-License-Identifier: GPL-3.0-or-later

//! A page with a section for each group of settings. Sections fold open in
//! place, and show a short summary while they are folded. The model's setup and
//! the radio's settings both look like this, as they do on the radio.

use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, io};

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable, h_flex, scroll::ScrollableElement, v_flex,
};
use tx_workshop_model::{RadioSettings, Setting};

use crate::document::Document;
use crate::entry_table::{EntryTable, Page};
use crate::form;
use crate::session::Places;

const MODEL: &str = "model";
const RADIO: &str = "radio";
/// Open until the person folds or opens something.
const FIRST_OPEN: &str = "model Name and labels";

enum Body {
    /// Part of the model, to edit.
    Table(Entity<EntryTable>),
    /// To read only.
    Settings(Vec<Setting>),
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
    note: Option<&'static str>,
    sections: Vec<Section>,
    scroll: ScrollHandle,
    _observer: Option<Subscription>,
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

fn sections_of(settings: &RadioSettings) -> Vec<Section> {
    let groups = settings.groups().iter();
    let sections = groups.map(|group| Section {
        page: Some(group.page),
        title: group.title,
        body: Body::Settings(group.settings.clone()),
    });
    sections.collect()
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
        let mut this = SectionPage::new(MODEL, None, sections, Some(observer), cx);
        this.show(window, cx);
        this
    }

    pub fn of_radio(settings: &RadioSettings, cx: &mut App) -> SectionPage {
        let note = "These can only be changed on the radio.";
        SectionPage::new(RADIO, Some(note), sections_of(settings), None, cx)
    }

    fn new(
        name: &'static str,
        note: Option<&'static str>,
        sections: Vec<Section>,
        observer: Option<Subscription>,
        cx: &mut App,
    ) -> SectionPage {
        if !cx.has_global::<OpenSections>() {
            let open = read(&cx.global::<Places>().sections);
            cx.set_global(OpenSections(open));
        }
        SectionPage {
            name,
            note,
            sections,
            scroll: ScrollHandle::new(),
            _observer: observer,
        }
    }

    /// Shows the radio's settings again after they changed.
    pub fn set_settings(&mut self, settings: &RadioSettings, cx: &mut Context<Self>) {
        self.sections = sections_of(settings);
        cx.notify();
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
        if let Body::Table(table) = &self.sections[index].body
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
            Body::Table(table) => Some((index, table)),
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
            Body::Table(table) => {
                let (summary, warnings) = table.read(cx).summary(cx);
                // The first entry can have the same name as the section.
                let start = format!("{title}: ");
                let summary = summary.strip_prefix(&start).unwrap_or(&summary);
                (summary.to_owned(), warnings)
            }
            Body::Settings(settings) => (summary(settings), Vec::new()),
        };
        let warning = (!warnings.is_empty()).then(|| {
            let id = SharedString::from(format!("section-warning-{title}"));
            form::sign(id, warnings.join(" "), cx)
        });
        let body = open.then(|| match &section.body {
            Body::Table(table) => div().pl_6().child(table.clone()).into_any_element(),
            Body::Settings(settings) => {
                let mut rows = Vec::new();
                for setting in settings {
                    add_rows(setting, 0, &mut rows, cx);
                }
                v_flex().px_3().pb_3().children(rows).into_any_element()
            }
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
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .min_w_0()
            .children(self.note.map(|note| {
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .text_color(muted)
                    .child(note)
            }))
            .child(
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

/// The settings inside another one on one line, or `None` if they have some of
/// their own.
fn on_one_line(setting: &Setting) -> Option<String> {
    let children = &setting.children;
    if children.is_empty() || children.iter().any(|child| !child.children.is_empty()) {
        return None;
    }
    if let [child] = children.as_slice() {
        return Some(child.value.clone());
    }
    let children = children.iter().filter(|child| !child.value.is_empty());
    let parts = children.map(|child| format!("{} {}", child.label, child.value));
    Some(parts.collect::<Vec<_>>().join(", "))
}

fn summary(settings: &[Setting]) -> String {
    let is_simple = settings.iter().all(|setting| setting.children.is_empty());
    let parts = settings.iter().map(|setting| {
        if setting.children.is_empty() {
            return format!("{} {}", setting.label, setting.value);
        }
        let inside = on_one_line(setting).unwrap_or_else(|| summary(&setting.children));
        format!("{}: {inside}", setting.label)
    });
    let parts: Vec<_> = parts.collect();
    parts.join(if is_simple { ", " } else { "; " })
}

/// Adds a row for the setting, and one for each setting nested in it.
fn add_rows(setting: &Setting, depth: u8, rows: &mut Vec<AnyElement>, cx: &App) {
    let inside = on_one_line(setting);
    let value = inside.clone().unwrap_or_else(|| setting.value.clone());
    let row = h_flex()
        .items_start()
        .gap_4()
        .py_1p5()
        .pl(px(24.))
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(px(240.))
                .flex_none()
                .pl(px(18.) * f32::from(depth))
                .when(depth > 0, |label| {
                    label.text_color(cx.theme().muted_foreground)
                })
                .child(setting.label.clone()),
        )
        .child(div().flex_1().min_w_0().child(value));
    rows.push(row.into_any_element());
    if inside.is_none() {
        for child in &setting.children {
            add_rows(child, depth + 1, rows, cx);
        }
    }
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

    #[test]
    fn sums_up_settings() {
        let text =
            b"beepMode: mode_all\nspeakerVolume: 9\nswitchConfig:\n  SA:\n    type: 3POS\n    \
                     name: \"\"\n  SF:\n    type: TOGGLE\n    name: Trn\n";
        let settings = RadioSettings::from_bytes(text);
        let summaries = settings
            .groups()
            .iter()
            .map(|group| summary(&group.settings));
        assert_eq!(
            summaries.collect::<Vec<_>>(),
            [
                "Mode All, Volume 9 of 23",
                "SA: Type 3POS; SF: Type Toggle, Name Trn"
            ]
        );
    }
}
