// SPDX-License-Identifier: GPL-3.0-or-later

//! The app's own settings, and the window to change them. They have nothing to
//! do with the settings of a radio.

use std::fs;
use std::io::Result;
use std::path::Path;

use gpui::{
    App, Context, Entity, Global, IntoElement, Render, Window, WindowAppearance, div, prelude::*,
    px,
};
use gpui_component::{
    ActiveTheme, Theme,
    radio::{Radio, RadioGroup},
    v_flex,
};

use tx_workshop_report::Paper;

use crate::session::Places;
use crate::window_place::{Keeper, Which};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// What the system uses, also when that changes.
    #[default]
    Automatic,
    Light,
    Dark,
}

impl Appearance {
    const ALL: [Appearance; 3] = [Appearance::Automatic, Appearance::Light, Appearance::Dark];

    fn label(self) -> &'static str {
        match self {
            Appearance::Automatic => "Automatic",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    fn of_windows(self) -> Option<WindowAppearance> {
        match self {
            Appearance::Automatic => None,
            Appearance::Light => Some(WindowAppearance::Light),
            Appearance::Dark => Some(WindowAppearance::Dark),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preferences {
    pub appearance: Appearance,
    /// For reports.
    pub paper: Paper,
}

impl Global for Preferences {}

impl Preferences {
    fn read(file: &Path) -> Preferences {
        let text = fs::read_to_string(file).unwrap_or_default();
        let value = |name: &str| {
            let mut lines = text.lines().filter_map(|line| line.split_once(' '));
            lines.find(|line| line.0 == name).map(|line| line.1.trim())
        };
        let appearance = value("appearance").and_then(|label| {
            let mut all = Appearance::ALL.into_iter();
            all.find(|appearance| appearance.label() == label)
        });
        let paper = value("paper").and_then(|name| {
            let mut all = Paper::ALL.into_iter();
            all.find(|paper| paper.name() == name)
        });
        Preferences {
            appearance: appearance.unwrap_or_default(),
            paper: paper.unwrap_or_default(),
        }
    }

    fn write(self, file: &Path) -> Result<()> {
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let (appearance, paper) = (self.appearance.label(), self.paper.name());
        fs::write(file, format!("appearance {appearance}\npaper {paper}\n"))
    }
}

/// Reads the settings from last time, and uses them.
pub fn set_up(cx: &mut App) {
    let preferences = Preferences::read(&cx.global::<Places>().preferences);
    cx.set_global(preferences);
    apply_appearance(cx);
}

/// The colours of all windows.
fn apply_appearance(cx: &mut App) {
    let own = cx.global::<Preferences>().appearance.of_windows();
    // This is for what the system draws, such as title bars, where it can be set.
    cx.set_window_appearance(own);
    match own {
        Some(appearance) => Theme::change(appearance, None, cx),
        None => Theme::sync_system_appearance(None, cx),
    }
}

/// For when the system changed between light and dark.
pub fn system_appearance_changed(window: &mut Window, cx: &mut App) {
    if cx.global::<Preferences>().appearance == Appearance::Automatic {
        Theme::sync_system_appearance(Some(window), cx);
    }
}

fn set_appearance(appearance: Appearance, cx: &mut App) {
    let old = *cx.global::<Preferences>();
    keep(Preferences { appearance, ..old }, cx);
    apply_appearance(cx);
}

pub fn set_paper(paper: Paper, cx: &mut App) {
    let old = *cx.global::<Preferences>();
    keep(Preferences { paper, ..old }, cx);
}

fn keep(preferences: Preferences, cx: &mut App) {
    cx.set_global(preferences);
    if let Err(error) = preferences.write(&cx.global::<Places>().preferences) {
        eprintln!("The app's settings weren't saved: {error}");
    }
}

pub struct PreferencesWindow {
    _place: Entity<Keeper>,
}

impl PreferencesWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> PreferencesWindow {
        PreferencesWindow {
            _place: cx.new(|cx| Keeper::new(Which::Preferences, window, cx)),
        }
    }
}

impl Render for PreferencesWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.global::<Preferences>().appearance;
        let choices = Appearance::ALL.map(|appearance| {
            let label = appearance.label();
            Radio::new(label)
                .label(label)
                .debug_selector(move || format!("appearance-{label}"))
        });
        v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Appearance"),
            )
            .child(
                RadioGroup::vertical("appearance")
                    .flex_none()
                    .gap_2()
                    .children(choices)
                    .selected_index(Appearance::ALL.iter().position(|&choice| choice == now))
                    .on_change(cx.listener(|_, index: &usize, _, cx| {
                        set_appearance(Appearance::ALL[*index], cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .max_w(px(420.))
                    .text_color(cx.theme().muted_foreground)
                    .child("Automatic follows your computer's light or dark mode."),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    use super::*;
    use crate::app;

    #[test]
    fn remembers() {
        let folder = crate::session::tests::own_folder();
        let file = folder.join("new/preferences.txt");
        assert_eq!(Preferences::read(&file), Preferences::default());
        let papers = Paper::ALL.into_iter().cycle();
        for (appearance, paper) in Appearance::ALL.into_iter().zip(papers) {
            let preferences = Preferences { appearance, paper };
            preferences.write(&file).unwrap();
            assert_eq!(Preferences::read(&file), preferences);
        }
        fs::write(&file, "appearance Purple\n").unwrap();
        assert_eq!(Preferences::read(&file), Preferences::default());
        fs::remove_dir_all(folder).unwrap();
    }

    #[gpui::test]
    async fn changes_the_colours_at_once(cx: &mut TestAppContext) {
        cx.update(app::set_up);
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| PreferencesWindow::new(window, cx));
            Root::new(view, window, cx)
        });
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        for (choice, dark) in [
            ("appearance-Dark", true),
            ("appearance-Light", false),
            ("appearance-Dark", true),
            // The system of the tests is light.
            ("appearance-Automatic", false),
        ] {
            cx.run_until_parked();
            let place = cx.debug_bounds(choice).expect(choice).center();
            cx.simulate_click(place, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(
                cx.update(|_, cx| cx.theme().mode.is_dark()),
                dark,
                "{choice}"
            );
        }
    }
}
