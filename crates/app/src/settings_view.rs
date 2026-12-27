// SPDX-License-Identifier: GPL-3.0-or-later

//! The radio's own settings, to read only.

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, Render, ScrollHandle, Styled, Window,
    div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    scroll::ScrollableElement,
    v_flex,
};
use tx_workshop_model::{RadioSettings, Setting};

pub struct SettingsView {
    settings: RadioSettings,
    scroll: ScrollHandle,
}

impl SettingsView {
    pub fn new(settings: RadioSettings) -> SettingsView {
        SettingsView {
            settings,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn settings(&self) -> &RadioSettings {
        &self.settings
    }

    pub fn show(&mut self, settings: RadioSettings, cx: &mut Context<Self>) {
        if self.settings != settings {
            self.settings = settings;
            cx.notify();
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let links = self
            .settings
            .groups()
            .iter()
            .enumerate()
            .map(|(index, group)| {
                Button::new(("group", index))
                    .small()
                    .ghost()
                    .label(group.title)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.scroll.scroll_to_top_of_item(index);
                        cx.notify();
                    }))
            });
        let links: Vec<_> = links.collect();
        let groups = self.settings.groups().iter().map(|group| {
            let mut rows = Vec::new();
            for setting in &group.settings {
                add_rows(setting, 0, &mut rows, cx);
            }
            v_flex()
                .flex_none()
                .max_w(px(680.))
                .pb_8()
                .child(
                    div()
                        .pb_2()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(group.title),
                )
                .children(rows)
        });
        let groups: Vec<_> = groups.collect();

        h_flex()
            .size_full()
            .items_stretch()
            .child(
                v_flex()
                    .w(px(260.))
                    .flex_none()
                    .p_3()
                    .gap_1()
                    .items_start()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .children(links)
                    .child(
                        div()
                            .pt_4()
                            .px_2()
                            .text_xs()
                            .text_color(muted)
                            .child("These can only be changed on the radio."),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .child(
                        v_flex()
                            .id("settings")
                            .size_full()
                            .px_6()
                            .pt_4()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(groups),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

/// Adds a row for the setting, and one for each setting nested in it.
fn add_rows(setting: &Setting, depth: u8, rows: &mut Vec<AnyElement>, cx: &App) {
    let row = h_flex()
        .items_start()
        .gap_4()
        .py_1p5()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(px(300.))
                .flex_none()
                .pl(px(18.) * f32::from(depth))
                .when(depth > 0, |label| {
                    label.text_color(cx.theme().muted_foreground)
                })
                .child(setting.label.clone()),
        )
        .child(div().flex_1().min_w_0().child(setting.value.clone()));
    rows.push(row.into_any_element());
    for child in &setting.children {
        add_rows(child, depth + 1, rows, cx);
    }
}
