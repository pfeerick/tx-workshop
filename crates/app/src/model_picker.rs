// SPDX-License-Identifier: GPL-3.0-or-later

//! The list of a card's models, with a field to search them by name.

use gpui::{
    App, Context, IntoElement, ParentElement, SharedString, Styled, Task, WeakEntity, Window, div,
    prelude::*,
};
use gpui_component::{
    ActiveTheme, IconName, IndexPath, h_flex,
    list::{ListDelegate, ListItem, ListState},
};
use tx_workshop_model::ModelEntry;

use crate::workspace::MainWindow;

pub struct ModelList {
    models: Vec<ModelEntry>,
    /// The places in `models` of those that match the search.
    shown: Vec<usize>,
    /// The file that is open now.
    current: Option<String>,
    /// The file that is selected on the radio.
    on_radio: Option<String>,
    highlighted: Option<IndexPath>,
    main: WeakEntity<MainWindow>,
}

impl ModelList {
    pub fn new(
        models: Vec<ModelEntry>,
        current: Option<String>,
        on_radio: Option<String>,
        main: WeakEntity<MainWindow>,
    ) -> ModelList {
        ModelList {
            shown: (0..models.len()).collect(),
            models,
            current,
            on_radio,
            highlighted: None,
            main,
        }
    }

    /// Where the open model is in the list.
    pub fn place(&self) -> Option<IndexPath> {
        let current = self.current.as_ref()?;
        let shown = |index: &usize| self.models[*index].file == *current;
        self.shown.iter().position(shown).map(IndexPath::new)
    }

    fn entry(&self, place: IndexPath) -> Option<&ModelEntry> {
        self.models.get(*self.shown.get(place.row)?)
    }

    /// Shows the models with `text` in their names, or all of them if it is
    /// empty. Ignores upper and lower case.
    fn search(&mut self, text: &str) {
        let text = text.to_lowercase();
        let models = self.models.iter().enumerate();
        self.shown = models
            .filter(|(_, model)| model.name.to_lowercase().contains(&text))
            .map(|(index, _)| index)
            .collect();
    }
}

impl ListDelegate for ModelList {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.search(query);
        cx.notify();
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.shown.len()
    }

    fn item_accessibility_label(&self, place: IndexPath, _: &App) -> Option<SharedString> {
        let entry = self.entry(place)?;
        Some(format!("{} {}", shown_name(entry), entry.file).into())
    }

    fn render_item(
        &mut self,
        place: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let entry = self.entry(place)?;
        let muted = cx.theme().muted_foreground;
        let on_radio = self.on_radio.as_ref() == Some(&entry.file);
        let line = h_flex()
            .w_full()
            .gap_2()
            .child(shown_name(entry).to_owned())
            .child(div().text_xs().text_color(muted).child(entry.file.clone()))
            .when(on_radio, |line| {
                line.child(div().flex_1()).child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("Selected on the radio"),
                )
            });
        Some(
            ListItem::new(place.row)
                .text_sm()
                .check_icon(IconName::Check)
                .confirmed(self.current.as_ref() == Some(&entry.file))
                .selected(self.highlighted == Some(place))
                .child(line),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
            .p_3()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("No model has that in its name.")
    }

    fn set_selected_index(
        &mut self,
        place: Option<IndexPath>,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        self.highlighted = place;
        cx.notify();
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(entry) = self.highlighted.and_then(|place| self.entry(place)) else {
            return;
        };
        let (main, file) = (self.main.clone(), entry.file.clone());
        window.defer(cx, move |window, cx| {
            let _ = main.update(cx, |main, cx| main.model_picked(file, window, cx));
        });
    }
}

fn shown_name(entry: &ModelEntry) -> &str {
    match entry.name.as_str() {
        "" => "No name",
        name => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_names_and_not_files() {
        let entry = |file: &str, name: &str| ModelEntry {
            file: file.into(),
            name: name.into(),
        };
        let models = vec![
            entry("model1.yml", "Big Wing"),
            entry("model2.yml", ""),
            entry("model3.yml", "Éclair"),
        ];
        let mut list = ModelList::new(
            models,
            Some("model3.yml".into()),
            None,
            WeakEntity::new_invalid(),
        );
        assert_eq!(list.place(), Some(IndexPath::new(2)));
        for (text, shown) in [
            ("wing", vec![0]),
            ("I", vec![0, 2]),
            ("éc", vec![2]),
            ("model", vec![]),
            ("No name", vec![]),
            ("", vec![0, 1, 2]),
        ] {
            list.search(text);
            assert_eq!(list.shown, shown, "{text}");
        }
    }
}
