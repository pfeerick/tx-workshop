// SPDX-License-Identifier: GPL-3.0-or-later

//! The app's own settings, and the window to change them. They have nothing to
//! do with the settings of a radio.

use std::fs;
use std::io::Result;
use std::path::{Path, PathBuf};

use gpui::{
    App, Context, Entity, Global, IntoElement, Render, SharedString, Subscription, Window,
    WindowAppearance, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, IconName, Selectable, Sizable, Theme,
    button::{Button, ButtonVariants},
    h_flex,
    radio::{Radio, RadioGroup},
    select::Select,
    v_flex,
};
use tx_workshop_model::{NewCard, RadioType, T15};

use crate::backups::{self, BackupChoice};
use crate::form::{self, Choices, hint, labelled};
use crate::profile::{Lists, Part};
use crate::session::Places;
use crate::transmitter_form::{Removed, TransmitterForm, heading};
use crate::transmitters::{self, Asks, Transmitter};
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preferences {
    pub appearance: Appearance,
    /// For the transmitters without a choice of their own.
    pub backups: BackupChoice,
    /// Every folder that was ever chosen for backups, so that the app still finds
    /// what is there.
    pub backup_folders: Vec<PathBuf>,
    /// What new transmitters start with.
    stick_mode: u8,
    channel_order: u8,
}

impl Global for Preferences {}

impl Preferences {
    /// What a new card for a radio starts with, unless its transmitter says
    /// otherwise.
    pub fn new_card(&self, radio: &RadioType) -> NewCard {
        let usual = NewCard::usual(radio);
        match radio.is_for_cars() {
            // It has another list of orders, and no sticks to swap.
            true => usual,
            false => NewCard {
                stick_mode: self.stick_mode,
                channel_order: self.channel_order,
                ..usual
            },
        }
    }

    fn read(file: &Path) -> Preferences {
        let text = fs::read_to_string(file).unwrap_or_default();
        let values = |name: &'static str| {
            let lines = text.lines().filter_map(|line| line.split_once(' '));
            lines.filter(move |line| line.0 == name).map(|line| line.1)
        };
        let value = |name| values(name).next();
        let appearance = value("appearance").and_then(|label| {
            let mut all = Appearance::ALL.into_iter();
            all.find(|appearance| appearance.label() == label)
        });
        let backups = value("keep-backups");
        let backups = backups.map(|keep| BackupChoice::read(keep, value("backup-folder")));
        let number = |name, end: u8| {
            let number = value(name).and_then(|number| number.parse().ok());
            number.filter(|number| *number < end).unwrap_or_default()
        };
        Preferences {
            stick_mode: number("stick-mode", 4),
            channel_order: number("channel-order", 24),
            appearance: appearance.unwrap_or_default(),
            backups: backups.unwrap_or_default(),
            backup_folders: values("had-backups").map(PathBuf::from).collect(),
        }
    }

    fn write(&self, file: &Path) -> Result<()> {
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let (keep, folder) = self.backups.words();
        let mut text = format!(
            "appearance {}\nkeep-backups {keep}\nstick-mode {}\nchannel-order {}\n",
            self.appearance.label(),
            self.stick_mode,
            self.channel_order
        );
        // Only folders that fit in a line can be chosen.
        if let Some(folder) = folder {
            text += &format!("backup-folder {folder}\n");
        }
        for folder in self.backup_folders.iter().filter_map(|it| it.to_str()) {
            text += &format!("had-backups {folder}\n");
        }
        fs::write(file, text)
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
    keep(|preferences| preferences.appearance = appearance, cx);
    apply_appearance(cx);
}

/// Makes the app find the backups in this folder from now on.
pub fn remember_backups(folder: &Path, cx: &mut App) {
    let folders = &cx.global::<Preferences>().backup_folders;
    if !folders.iter().any(|known| known == folder) {
        keep(|now| now.backup_folders.push(folder.to_owned()), cx);
    }
}

fn keep(change: impl FnOnce(&mut Preferences), cx: &mut App) {
    let mut preferences = cx.global::<Preferences>().clone();
    change(&mut preferences);
    cx.set_global(preferences.clone());
    if let Err(error) = preferences.write(&cx.global::<Places>().preferences) {
        eprintln!("The app's settings weren't saved: {error}");
    }
}

/// What the window shows.
enum Page {
    General,
    Transmitter(Entity<TransmitterForm>),
}

pub struct PreferencesWindow {
    page: Page,
    /// For the page of a transmitter.
    _removed: Option<Subscription>,
    transmitters: Vec<Transmitter>,
    stick_mode: Choices<u8>,
    channel_order: Choices<u8>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
    _lists: Lists,
    _place: Entity<Keeper>,
}

impl PreferencesWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> PreferencesWindow {
        let usual = cx.global::<Preferences>().new_card(&T15);
        let lists = Lists::new(
            &T15,
            &usual,
            window,
            cx,
            |_: &mut Self, part, values, cx| {
                keep(
                    |now| match part {
                        Part::StickMode => now.stick_mode = values.stick_mode,
                        Part::ChannelOrder => now.channel_order = values.channel_order,
                        Part::InternalModule => {}
                    },
                    cx,
                );
            },
        );
        let transmitters = transmitters::read(&cx.global::<Places>().transmitters);
        PreferencesWindow {
            page: Page::General,
            _removed: None,
            transmitters,
            stick_mode: lists.stick_mode.clone(),
            channel_order: lists.channel_order.clone(),
            error: None,
            _subscriptions: vec![
                cx.observe_global_in::<transmitters::Changed>(window, Self::list_changed),
                cx.observe_global::<Preferences>(|_, cx| cx.notify()),
            ],
            _lists: lists,
            _place: cx.new(|cx| Keeper::new(Which::Preferences, window, cx)),
        }
    }

    /// Shows the page of a transmitter.
    pub fn show(&mut self, transmitter: Transmitter, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| TransmitterForm::new(transmitter, window, cx));
        self._removed = Some(cx.subscribe(&form, |this, _, _: &Removed, cx| {
            this.page = Page::General;
            cx.notify();
        }));
        self.page = Page::Transmitter(form);
        self.error = None;
        cx.notify();
    }

    fn list_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.transmitters = transmitters::read(&cx.global::<Places>().transmitters);
        cx.notify();
        let Page::Transmitter(form) = &self.page else {
            return;
        };
        let shown = form.read(cx).transmitter().clone();
        // One that got its first card has another folder now.
        let is_it = |known: &&Transmitter| {
            known.is_same(&shown) || (shown.number > 0 && known.number == shown.number)
        };
        match self.transmitters.iter().find(is_it).cloned() {
            Some(known) if known == shown => {}
            Some(known) => self.show(known, window, cx),
            None => self.page = Page::General,
        }
    }

    /// Adds one that has no card yet.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let radio = self.transmitters.first().and_then(Transmitter::radio);
        let radio = radio.unwrap_or(&T15);
        let new = Transmitter {
            defaults: Some(cx.global::<Preferences>().new_card(radio)),
            asks: Asks::Yes,
            ..Transmitter::new(Some(radio.board.to_owned()), PathBuf::new())
        };
        match transmitters::add(&cx.global::<Places>().transmitters, &new) {
            Ok(new) => {
                self.show(new, window, cx);
                cx.set_global(transmitters::Changed);
            }
            Err(error) => {
                self.error = Some(format!("The list wasn't saved: {error}").into());
                cx.notify();
            }
        }
    }

    fn set_backups(
        &mut self,
        choice: std::result::Result<BackupChoice, String>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        match choice {
            Ok(choice) => {
                if let Some(folder) = &choice.folder {
                    remember_backups(folder, cx);
                }
                keep(|now| now.backups = choice, cx);
            }
            Err(error) => self.error = Some(error.into()),
        }
        cx.notify();
    }

    fn general(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let now = cx.global::<Preferences>().clone();
        let choices = Appearance::ALL.map(|appearance| {
            let label = appearance.label();
            Radio::new(label)
                .label(label)
                .debug_selector(move || format!("appearance-{label}"))
        });
        let place = |choice: &Appearance| *choice == now.appearance;
        let appearance = RadioGroup::vertical("appearance")
            .flex_none()
            .gap_1p5()
            .children(choices)
            .selected_index(Appearance::ALL.iter().position(place))
            .on_change(cx.listener(|_, index: &usize, _, cx| {
                set_appearance(Appearance::ALL[*index], cx);
                cx.notify();
            }));
        let mode = Select::new(&self.stick_mode)
            .small()
            .w_full()
            .accessibility_label("Stick mode");
        let order = Select::new(&self.channel_order)
            .small()
            .w(px(235.))
            .accessibility_label("Channel order");
        v_flex()
            .gap_5()
            .child(
                v_flex()
                    .gap_2()
                    .child(heading("Appearance"))
                    .child(appearance)
                    .child(hint(
                        "Automatic follows your computer's light or dark mode.",
                        cx,
                    )),
            )
            .child(
                v_flex()
                    .gap_4()
                    .child(heading("Backups"))
                    .child(backups::controls(&now.backups, Self::set_backups, cx))
                    .child(hint(
                        "This is for every transmitter that has no choice of its own on its page.",
                        cx,
                    )),
            )
            .child(
                v_flex()
                    .gap_4()
                    .child(heading("New transmitters"))
                    .child(labelled(Part::StickMode.label(), mode, cx))
                    .child(labelled(Part::ChannelOrder.label(), order, cx))
                    .child(hint(
                        "A new transmitter starts with these. You can change them for each one.",
                        cx,
                    )),
            )
    }

    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = match &self.page {
            Page::General => None,
            Page::Transmitter(form) => Some(form.read(cx).transmitter().clone()),
        };
        let line = |id: SharedString, label: String, is_shown: bool| {
            let selector = id.clone();
            Button::new(id)
                .small()
                .ghost()
                .w_full()
                .justify_start()
                .selected(is_shown)
                .debug_selector(move || selector.to_string())
                .accessibility_label(label.clone())
                .child(div().w_full().truncate().child(label))
        };
        let rows = self.transmitters.iter().enumerate().map(|(index, known)| {
            let is_shown = shown.as_ref().is_some_and(|shown| shown.is_same(known));
            let id = format!("page-{index}").into();
            let known = known.clone();
            line(id, known.label(), is_shown).on_click(cx.listener(move |this, _, window, cx| {
                this.show(known.clone(), window, cx);
            }))
        });
        let rows: Vec<_> = rows.collect();
        let general = line("page-general".into(), "General".into(), shown.is_none());
        v_flex()
            .id("pages")
            .w(px(196.))
            .h_full()
            .flex_none()
            .p_2()
            .gap_0p5()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(general.on_click(cx.listener(|this, _, _, cx| {
                this.page = Page::General;
                this.error = None;
                cx.notify();
            })))
            .child(hint("Transmitters", cx).pt_3().px_2())
            .children(rows)
            .child(
                h_flex().pt_2().px_2().child(
                    Button::new("add-transmitter")
                        .small()
                        .outline()
                        .icon(IconName::Plus)
                        .label("Add")
                        .accessibility_label("Add a transmitter")
                        .debug_selector(|| "add-transmitter".into())
                        .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                ),
            )
    }
}

impl Render for PreferencesWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (page, name) = match &self.page {
            Page::General => (self.general(cx).into_any_element(), "general"),
            Page::Transmitter(form) => (form.clone().into_any_element(), "transmitter"),
        };
        h_flex()
            .size_full()
            .items_start()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.side(cx))
            .child(
                div()
                    .id(name)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .gap_4()
                            .p_4()
                            .max_w(px(620.))
                            .children((self.error.clone()).map(|error| form::conflict(error, cx)))
                            .child(page),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    use super::*;
    use crate::app;
    use tx_workshop_model::Keep;

    #[test]
    fn remembers() {
        let folder = crate::session::tests::own_folder();
        let file = folder.join("new/preferences.txt");
        assert_eq!(Preferences::read(&file), Preferences::default());
        for appearance in Appearance::ALL {
            let preferences = Preferences {
                appearance,
                backups: BackupChoice {
                    folder: Some("/my backups ".into()),
                    keep: Keep::Days(90),
                },
                backup_folders: vec!["/my backups ".into(), "/old".into()],
                stick_mode: 3,
                channel_order: 23,
            };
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

    fn window(cx: &mut TestAppContext) -> &mut VisualTestContext {
        cx.update(app::set_up);
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| PreferencesWindow::new(window, cx));
            Root::new(view, window, cx)
        });
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.simulate_resize(gpui::size(px(820.), px(1400.)));
        cx.run_until_parked();
        cx
    }

    fn click(what: &'static str, cx: &mut VisualTestContext) {
        let place = cx.debug_bounds(what).expect(what).center();
        cx.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn has_a_page_for_each_transmitter(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        let list = Places::in_folder(&place).transmitters;
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = crate::test_card::TestCard::new();
        card.change_radio(
            "stickMode: 1",
            "stickMode: 1\ntemplateSetup: 0\ninternalModule: TYPE_CROSSFIRE",
        );
        transmitters::opened(&list, &card.folder, Some("t15".into()), None).unwrap();
        let cx = window(cx);

        // The app's choice first, then the transmitter's own.
        click("keep-90", cx);
        assert!(cx.debug_bounds("card-differs").is_none());
        click("page-0", cx);
        assert!(cx.debug_bounds("open-its-card").is_some());
        assert!(cx.debug_bounds("keep-off").is_none());
        click("backups-own", cx);
        click("keep-off", cx);
        let own = || transmitters::read(&list)[0].clone();
        assert_eq!(own().backups.unwrap().keep, Keep::Nothing);
        cx.update(|_, cx| {
            let app = cx.global::<Preferences>().backups.clone();
            assert_eq!(app.keep, Keep::Days(90));
        });
        click("backups-general", cx);
        assert_eq!(own().backups, None);

        // Other defaults than the card has. They can go back to those.
        let on_card = NewCard::usual(&T15);
        let other = NewCard {
            stick_mode: 2,
            ..on_card.clone()
        };
        let differing = Transmitter {
            defaults: Some(other),
            ..own()
        };
        transmitters::change(&list, &own(), Some(differing)).unwrap();
        cx.update(|_, cx| cx.set_global(transmitters::Changed));
        cx.run_until_parked();
        assert!(cx.debug_bounds("card-differs").is_some());
        click("take-from-card", cx);
        assert_eq!(own().defaults.unwrap().stick_mode, 1);
        assert!(cx.debug_bounds("card-differs").is_none());

        // A new one has no card yet, and starts with the app's values.
        click("add-transmitter", cx);
        assert_eq!(transmitters::read(&list).len(), 2);
        assert!(!own().has_folder());
        assert_eq!(own().asks, Asks::Yes);
        assert!(cx.debug_bounds("make-its-card").is_some());
        click("transmitter-name", cx);
        cx.simulate_input("New toy");
        assert_eq!(own().name, "New toy");
        click("remove-transmitter", cx);
        cx.simulate_prompt_answer("Remove");
        cx.run_until_parked();
        assert_eq!(transmitters::read(&list).len(), 1);
        assert!(cx.debug_bounds("keep-off").is_some());
        fs::remove_dir_all(place).unwrap();
    }
}
