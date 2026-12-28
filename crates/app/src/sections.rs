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
use crate::previews::Previews;
use crate::radio_document::RadioDocument;
use crate::radio_group::{self, RadioGroup, Search};
use crate::radio_saving::RadioSaving;
use crate::session::Places;
use crate::themes_view::{ThemesView, Turned};
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable, h_flex,
    input::{Escape, Input, InputEvent, InputState},
    scroll::ScrollableElement,
    v_flex,
};

const MODEL: &str = "model";
const RADIO: &str = "radio";
const RADIO_SETUP: &str = "Radio setup";
const GLOBAL_FUNCTIONS: &str = "Global functions";
const THEMES: &str = "Themes";
/// Open until the person folds or opens something.
const FIRST_OPEN: &str = "model Name and labels";

enum Body {
    /// Part of the model, to edit.
    Table(Entity<EntryTable>),
    /// Some of the radio's settings.
    Settings(Entity<RadioGroup>),
    /// The card's themes. The group says which one the radio uses.
    Themes {
        view: Entity<ThemesView>,
        group: Entity<RadioGroup>,
    },
    /// The radio's global functions, in a table that follows them.
    Functions {
        table: Entity<EntryTable>,
        _source: Entity<GlobalFunctions>,
    },
}

/// Says more than the title, which also has to fit in the list at the side.
fn long_title(title: &'static str) -> &'static str {
    match title {
        "Flexible switches" => "Flexible switches (switches from analogs)",
        _ => title,
    }
}

struct Section {
    /// Sections of the same page of the radio have one heading above them.
    page: Option<&'static str>,
    title: &'static str,
    body: Body,
}

/// The page's name and the title of each open section, for all pages. Also the
/// headings that are folded, as those are open at first.
struct OpenSections(BTreeSet<String>);

impl gpui::Global for OpenSections {}

pub struct SectionPage {
    /// Tells the sections of this page from others with the same title.
    name: &'static str,
    /// For the page with the radio's settings.
    radio: Option<Entity<RadioDocument>>,
    /// For a card of a radio with colour.
    themes: Option<Entity<ThemesView>>,
    /// Above the radio's settings.
    saving: Option<Entity<RadioSaving>>,
    /// The field to look for a setting, on the page with the radio's settings.
    field: Option<Entity<InputState>>,
    search: Search,
    sections: Vec<Section>,
    scroll: ScrollHandle,
    /// Where the list of themes was, while one of them is open.
    before_theme: Option<gpui::Point<gpui::Pixels>>,
    _turning: Option<Subscription>,
    _observer: Subscription,
    _typing: Option<Subscription>,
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

    pub fn of_radio(
        radio: &Entity<RadioDocument>,
        saving: Entity<RadioSaving>,
        themes: Option<Entity<ThemesView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionPage {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Find a setting"));
        let typing = cx.subscribe_in(&field, window, |this, field, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                let search = Search::new(&field.read(cx).value());
                this.look_for(search, window, cx);
            }
        });
        let observer = cx.observe(radio, |this, _, cx| {
            this.follow_radio(cx);
            cx.notify();
        });
        let mut this = SectionPage::new(RADIO, Some(radio.clone()), Vec::new(), observer, cx);
        this.saving = Some(saving);
        this._turning = themes.as_ref().map(|themes| {
            cx.subscribe(themes, |this, _, event, cx| {
                this.turn(event);
                cx.notify();
            })
        });
        this.themes = themes;
        this.field = Some(field);
        this._typing = Some(typing);
        this.follow_radio(cx);
        this
    }

    /// Shows the start of a theme, or the list as it was before.
    fn turn(&mut self, event: &Turned) {
        let mut sections = self.sections.iter();
        let themes = sections.position(|section| section.title == THEMES);
        match event {
            Turned::ToTheme => {
                self.before_theme = Some(self.scroll.offset());
                self.scroll.scroll_to_top_of_item(themes.unwrap_or(0));
            }
            Turned::ToList => {
                if let Some(before) = self.before_theme.take() {
                    self.scroll.set_offset(before);
                }
            }
        }
    }

    /// Makes a section for each group of the radio's settings that hasn't got
    /// one yet.
    fn follow_radio(&mut self, cx: &mut Context<Self>) {
        let Some(radio) = self.radio.clone() else {
            return;
        };
        let groups = radio.read(cx).settings().shown_groups().iter();
        let mut groups: Vec<_> = groups.map(|group| (group.page, group.title)).collect();
        // This has its own table, also for a radio that has none yet.
        let has_table = radio.read(cx).file().can_edit_global_functions();
        if has_table && !groups.iter().any(|(_, title)| *title == GLOBAL_FUNCTIONS) {
            let trainer = groups.iter().position(|(_, title)| *title == "Trainer");
            let setup = groups.iter().rposition(|(page, _)| *page == RADIO_SETUP);
            let place = trainer.or(setup.map(|last| last + 1));
            groups.insert(
                place.unwrap_or(groups.len()),
                (GLOBAL_FUNCTIONS, GLOBAL_FUNCTIONS),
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
                    false => {
                        let group = cx.new(|cx| RadioGroup::new(radio.clone(), title, cx));
                        match self.themes.clone().filter(|_| title == THEMES) {
                            Some(view) => Body::Themes { view, group },
                            None => Body::Settings(group),
                        }
                    }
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
            themes: None,
            saving: None,
            field: None,
            search: Search::default(),
            sections,
            scroll: ScrollHandle::new(),
            before_theme: None,
            _turning: None,
            _observer: observer,
            _typing: None,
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

    #[cfg(test)]
    pub fn search_field(&self) -> Option<Entity<InputState>> {
        self.field.clone()
    }

    fn look_for(&mut self, search: Search, window: &mut Window, cx: &mut Context<Self>) {
        if self.search == search {
            return;
        }
        self.search = search;
        self.scroll.set_offset(gpui::Point::default());
        for index in 0..self.sections.len() {
            // What it finds is open.
            if !self.search.is_empty() && self.is_found(index, cx) {
                self.get_ready(index, window, cx);
            }
        }
        cx.notify();
    }

    fn stop_searching(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = &self.field {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.look_for(Search::default(), window, cx);
    }

    /// What is left to find inside a section, after the words in its own name.
    fn search_in(&self, index: usize) -> Search {
        let section = &self.sections[index];
        let search = self.search.without(long_title(section.title));
        match section.page {
            // It would find most of the settings.
            None | Some(RADIO_SETUP) => search,
            Some(page) => search.without(page),
        }
    }

    fn is_found(&self, index: usize, cx: &App) -> bool {
        let search = self.search_in(index);
        match &self.sections[index].body {
            Body::Settings(group) | Body::Themes { group, .. } => {
                search.finds_any(group.read(cx).settings(cx))
            }
            Body::Table(table) | Body::Functions { table, .. } => {
                search.is_empty() || search.without(&table.read(cx).summary(cx).0).is_empty()
            }
        }
    }

    fn key(&self, index: usize) -> String {
        format!("{} {}", self.name, self.sections[index].title)
    }

    fn is_open(&self, index: usize, cx: &App) -> bool {
        cx.global::<OpenSections>().0.contains(&self.key(index))
    }

    fn heading_key(&self, heading: &str) -> String {
        format!("{} folded {heading}", self.name)
    }

    /// Whether the sections below this heading are out of sight.
    pub fn is_folded(&self, heading: &str, cx: &App) -> bool {
        let folded = &cx.global::<OpenSections>().0;
        folded.contains(&self.heading_key(heading))
    }

    pub fn set_folded(&mut self, heading: &str, folded: bool, cx: &mut Context<Self>) {
        self.remember(self.heading_key(heading), folded, cx);
    }

    /// The heading above a section, unless the section is the whole page.
    fn heading(&self, index: usize) -> Option<&'static str> {
        let section = &self.sections[index];
        section.page.filter(|page| *page != section.title)
    }

    /// Adds a line to the file, or removes it.
    fn remember(&mut self, key: String, is_there: bool, cx: &mut Context<Self>) {
        let file = cx.global::<Places>().sections.clone();
        let sections = &mut cx.global_mut::<OpenSections>().0;
        if is_there {
            sections.insert(key);
        } else {
            sections.remove(&key);
        }
        if let Err(error) = write(&file, sections) {
            eprintln!("Could not remember the open sections: {error}");
        }
        cx.notify();
    }

    fn set_open(&mut self, index: usize, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.remember(self.key(index), open, cx);
        if !open {
            // Its button to stop is out of sight now.
            Previews::stop_all(cx);
        }
        if open {
            self.get_ready(index, window, cx);
        }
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
            self.stop_searching(window, cx);
            if let Some(heading) = self.heading(index)
                && self.is_folded(heading, cx)
            {
                self.set_folded(heading, false, cx);
            }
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
            Body::Settings(_) | Body::Themes { .. } => None,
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

    /// Folds what is below it.
    fn heading_row(&self, heading: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let is_search = !self.search.is_empty();
        let folded = self.is_folded(heading, cx);
        let chevron = match folded {
            true => IconName::ChevronRight,
            false => IconName::ChevronDown,
        };
        let row = h_flex()
            .id(SharedString::from(format!("heading-{heading}")))
            .debug_selector(move || format!("heading-{heading}"))
            .mt_4()
            .px_3()
            .py_1()
            .mb_1()
            .gap_2()
            .text_lg()
            .font_weight(gpui::FontWeight::SEMIBOLD);
        // A search shows all that it finds.
        row.when(!is_search, |row| {
            row.cursor_pointer()
                .tab_index(0)
                .aria_label(heading)
                .aria_expanded(!folded)
                .hover(|row| row.bg(cx.theme().accent.opacity(0.6)))
                .focus_visible(|row| row.bg(cx.theme().accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_folded(heading, !folded, cx);
                }))
                .child(
                    Icon::new(chevron)
                        .small()
                        .text_color(cx.theme().muted_foreground),
                )
        })
        .child(heading)
    }

    fn section(
        &self,
        index: usize,
        heading: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let section = &self.sections[index];
        let title = section.title;
        // A page with one section of the same name needs no heading above it.
        let is_whole_page = section.page == Some(title);
        let heading = heading.filter(|_| !is_whole_page);
        let is_search = !self.search.is_empty();
        let heading = heading.map(|heading| self.heading_row(heading, cx).into_any_element());
        let is_folded = (self.heading(index)).is_some_and(|above| self.is_folded(above, cx));
        if is_folded && !is_search {
            // Each section has its place in the list, to scroll to it.
            return v_flex().flex_none().children(heading).into_any_element();
        }
        let open = is_search || self.is_open(index, cx);
        let muted = cx.theme().muted_foreground;
        let (summary, warnings) = match &section.body {
            Body::Table(table) | Body::Functions { table, .. } => {
                let (summary, warnings) = table.read(cx).summary(cx);
                // The first entry can have the same name as the section.
                let start = format!("{title}: ");
                let summary = summary.strip_prefix(&start).unwrap_or(&summary);
                (summary.to_owned(), warnings)
            }
            Body::Settings(group) | Body::Themes { group, .. } => {
                let summary = radio_group::summary(group.read(cx).settings(cx));
                (summary, Vec::new())
            }
        };
        // Once it is open, each entry says it.
        let conflict = match &section.body {
            Body::Table(table) if !open => table.read(cx).conflict(cx),
            _ => None,
        };
        let conflict = conflict.map(|text| form::conflict(text, cx).flex_none());
        let warning = (!warnings.is_empty()).then(|| {
            let id = SharedString::from(format!("section-warning-{title}"));
            form::sign(id, warnings.join(" "), cx)
        });
        let body = open.then(|| match &section.body {
            Body::Table(table) | Body::Functions { table, .. } => {
                div().pl_6().child(table.clone()).into_any_element()
            }
            Body::Settings(group) => div().px_3().pb_3().child(group.clone()).into_any_element(),
            Body::Themes { view, .. } => div().px_3().pb_3().child(view.clone()).into_any_element(),
        });
        let label = SharedString::from(format!("{title}: {summary}"));
        let chevron = match open {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };

        v_flex()
            .flex_none()
            .when(is_whole_page, |section| section.pt_5())
            .children(heading)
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
                    .aria_label(label)
                    // A search shows all that it finds.
                    .when(!is_search, |row| {
                        row.cursor_pointer()
                            .tab_index(0)
                            .aria_expanded(open)
                            .hover(|row| row.bg(cx.theme().accent.opacity(0.6)))
                            .focus_visible(|row| row.bg(cx.theme().accent))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_open(index, !open, window, cx);
                            }))
                            .child(Icon::new(chevron).small().text_color(muted))
                    })
                    .child(
                        div()
                            .flex_none()
                            .min_w(px(170.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .when(is_whole_page, |title| title.text_lg())
                            .child(long_title(title)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .when(!open, |text| text.child(summary)),
                    )
                    .children(conflict)
                    .children(warning),
            )
            .children(body)
            .into_any_element()
    }
}

impl Render for SectionPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut sections = Vec::new();
        let mut last = None;
        for index in 0..self.sections.len() {
            if !self.search.is_empty() && !self.is_found(index, cx) {
                continue;
            }
            let search = self.search_in(index);
            let section = &self.sections[index];
            let page = section.page;
            if let Body::Settings(group) = &section.body {
                group.update(cx, |group, cx| group.search(search, cx));
            }
            let heading = page.filter(|page| last != Some(*page));
            last = page;
            sections.push(self.section(index, heading, cx));
        }
        if sections.is_empty() && !self.search.is_empty() {
            let none = div().debug_selector(|| "nothing-found".into()).p_3();
            let none = none.text_color(cx.theme().muted_foreground);
            sections.push(none.child("No setting has this name.").into_any_element());
        }
        let field = self.field.as_ref().map(|field| {
            let icon = Icon::new(IconName::Search).small();
            let input = Input::new(field).small().cleanable(true).prefix(icon);
            let bar = div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(cx.theme().border);
            bar.on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.stop_searching(window, cx);
            }))
            .child(div().w(px(280.)).child(input.aria_label("Find a setting")))
        });
        v_flex()
            .size_full()
            .min_w_0()
            .children(self.saving.clone())
            .children(field)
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
