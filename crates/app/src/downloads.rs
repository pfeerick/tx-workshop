// SPDX-License-Identifier: GPL-3.0-or-later

//! The window with everything that the app downloads. Each part can also be used
//! where a person needs it, and shows the same list there.

use gpui::{
    AnyView, App, ClickEvent, Context, Entity, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    scroll::ScrollableElement,
    spinner::Spinner,
    v_flex,
};
use tx_workshop_model::{RadioType, T15};
use tx_workshop_packs::Kind;

use crate::firmware_window;
use crate::firmwares::{Firmwares, FirmwaresView};
use crate::form::{conflict, hint};
use crate::job::megabytes;
use crate::packs::Packs;
use crate::packs_view::PacksView;
use crate::simulators::{Simulators, SimulatorsView};
use crate::themes::Themes;
use crate::themes_view::{ThemesView, Turned};
use crate::window_place::{Keeper, Which};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Simulators,
    Cards,
    Voices,
    Themes,
    Firmware,
}

impl Part {
    const ALL: [Part; 5] = [
        Part::Simulators,
        Part::Cards,
        Part::Voices,
        Part::Themes,
        Part::Firmware,
    ];

    fn title(self) -> &'static str {
        match self {
            Part::Simulators => "Simulators",
            Part::Cards => "SD card packs",
            Part::Voices => "Voices",
            Part::Themes => "Themes",
            Part::Firmware => "Firmware",
        }
    }
}

/// What to say after a download's size.
pub fn newer_text(has_newer: Option<bool>) -> &'static str {
    match has_newer {
        Some(true) => ". There is a newer version",
        Some(false) => ". This is the newest version",
        None => "",
    }
}

/// Asks for newer versions, and says how that went.
pub fn check_line<T: 'static>(
    downloads: &Entity<T>,
    is_checking: bool,
    error: Option<SharedString>,
    check: fn(&mut T, &mut Context<T>),
    cx: &App,
) -> gpui::Div {
    let downloads = downloads.clone();
    let button = Button::new("check-newer")
        .small()
        .outline()
        .label("Check for newer versions")
        .debug_selector(|| "check-newer".into())
        .on_click(move |_: &ClickEvent, _, cx| downloads.update(cx, check));
    v_flex()
        .gap_2()
        .child(match is_checking {
            false => h_flex().child(button),
            true => h_flex()
                .gap_2()
                .child(Spinner::new().xsmall())
                .child(hint("Checking for newer versions…", cx)),
        })
        .children(
            error.map(|error| conflict(format!("Couldn't check for newer versions. {error}"), cx)),
        )
}

/// The page for themes.
struct ThemesPage {
    themes: Entity<Themes>,
    view: Entity<ThemesView>,
    scroll: ScrollHandle,
    /// Where the list was, while one theme is open.
    before: Option<gpui::Point<gpui::Pixels>>,
    _turning: Subscription,
}

impl ThemesPage {
    fn new(
        themes: Entity<Themes>,
        radio: &'static RadioType,
        cx: &mut Context<Self>,
    ) -> ThemesPage {
        let view = cx.new(|cx| ThemesView::new(themes.clone(), radio, cx));
        let turning = cx.subscribe(&view, |this, _, event, cx| {
            match event {
                Turned::ToTheme => {
                    this.before = Some(this.scroll.offset());
                    this.scroll.set_offset(gpui::Point::default());
                }
                Turned::ToList => {
                    if let Some(before) = this.before.take() {
                        this.scroll.set_offset(before);
                    }
                }
            }
            cx.notify();
        });
        ThemesPage {
            themes,
            view,
            scroll: ScrollHandle::new(),
            before: None,
            _turning: turning,
        }
    }
}

impl Render for ThemesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let themes = self.themes.read(cx);
        let ((_, bytes), is_busy) = (themes.size(), themes.is_busy());
        let remove = (bytes > 0).then(|| {
            h_flex().child(
                Button::new("remove-themes")
                    .small()
                    .outline()
                    .label("Remove all themes from this computer")
                    .debug_selector(|| "remove-themes".into())
                    .disabled(is_busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.themes.update(cx, Themes::remove_all);
                    })),
            )
        });
        let content = v_flex()
            .gap_4()
            .p_4()
            .child(self.view.clone())
            .children(remove);
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("themes")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(content),
            )
            .vertical_scrollbar(&self.scroll)
    }
}

/// The page for firmware.
struct FirmwarePage(Entity<FirmwaresView>);

impl Render for FirmwarePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let to_radio = Button::new("firmware-to-radio")
            .small()
            .link()
            .label("Put firmware on a radio")
            .on_click(|_, _, cx| cx.defer(|cx| firmware_window::open(None, cx)));
        let content = v_flex()
            .gap_4()
            .p_4()
            .child(self.0.clone())
            .child(h_flex().child(to_radio))
            .child(hint(
                "The copies that you saved of a radio's firmware aren't here. They are in the \
                 Firmware window.",
                cx,
            ));
        div().size_full().child(content).overflow_y_scrollbar()
    }
}

pub struct DownloadsWindow {
    part: Part,
    simulators: Entity<Simulators>,
    packs: Entity<Packs>,
    themes: Entity<Themes>,
    firmwares: Entity<Firmwares>,
    /// In the order of [`Part::ALL`].
    pages: [AnyView; 5],
    _changes: [Subscription; 4],
    _place: Entity<Keeper>,
}

impl DownloadsWindow {
    /// `radio` is the one to offer SD card packs for.
    pub fn new(
        part: Part,
        simulators: Entity<Simulators>,
        packs: Entity<Packs>,
        themes: Entity<Themes>,
        radio: &'static RadioType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DownloadsWindow {
        simulators.update(cx, Simulators::check);
        packs.update(cx, Packs::check);
        let list = cx.new(|cx| SimulatorsView::new(simulators.clone(), cx));
        let [cards, voices] = [Kind::Card, Kind::Voice]
            .map(|kind| cx.new(|cx| PacksView::new(packs.clone(), kind, radio, window, cx)));
        // Themes only change how colour screens look.
        let colour = if radio.has_colour_screen { radio } else { &T15 };
        let gallery = cx.new(|cx| ThemesPage::new(themes.clone(), colour, cx));
        let firmwares = Firmwares::shared(cx);
        let board = tx_workshop_firmware::Radio::for_board(radio.board);
        let board = board.unwrap_or(&tx_workshop_firmware::Radio::ALL[0]);
        let shown = firmwares.clone();
        let firmware = cx.new(|cx| FirmwaresView::new(shown, board, true, window, cx));
        let firmware = cx.new(|_| FirmwarePage(firmware));
        DownloadsWindow {
            part,
            pages: [
                list.into(),
                cards.into(),
                voices.into(),
                gallery.into(),
                firmware.into(),
            ],
            _changes: [
                cx.observe(&simulators, |_, _, cx| cx.notify()),
                cx.observe(&packs, |_, _, cx| cx.notify()),
                cx.observe(&themes, |_, _, cx| cx.notify()),
                cx.observe(&firmwares, |_, _, cx| cx.notify()),
            ],
            firmwares,
            simulators,
            packs,
            themes,
            _place: cx.new(|cx| Keeper::new(Which::Downloads, window, cx)),
        }
    }

    pub fn show(&mut self, part: Part, cx: &mut Context<Self>) {
        self.part = part;
        cx.notify();
    }

    /// The number of downloads of a part, and their size.
    fn size(&self, part: Part, cx: &App) -> (usize, u64) {
        match part {
            Part::Simulators => self.simulators.read(cx).size(),
            Part::Cards => self.packs.read(cx).size(Kind::Card),
            Part::Voices => self.packs.read(cx).size(Kind::Voice),
            Part::Themes => self.themes.read(cx).size(),
            Part::Firmware => self.firmwares.read(cx).size(),
        }
    }

    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut all = 0;
        let rows = Part::ALL.map(|part| {
            let (count, bytes) = self.size(part, cx);
            all += bytes;
            let about = match count {
                0 if bytes == 0 => "None yet".to_owned(),
                // The list of themes.
                0 => megabytes(bytes),
                count => format!("{count}, {}", megabytes(bytes)),
            };
            let title = part.title();
            Button::new(title)
                .ghost()
                .w_full()
                .h(px(48.))
                .justify_start()
                .selected(part == self.part)
                .accessibility_label(format!("{title}: {about}"))
                .debug_selector(move || format!("downloads-{title}"))
                .child(
                    v_flex()
                        .w_full()
                        .items_start()
                        .text_sm()
                        .child(title)
                        .child(hint(about, cx)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.show(part, cx)))
        });
        v_flex()
            .w(px(196.))
            .h_full()
            .flex_none()
            .p_2()
            .gap_0p5()
            .border_r_1()
            .border_color(cx.theme().border)
            .children(rows)
            .child(
                v_flex()
                    .pt_3()
                    .px_3()
                    .gap_2()
                    .child(hint(format!("{} in all", megabytes(all)), cx))
                    .child(hint(
                        "Removing a download never changes a card or a backup.",
                        cx,
                    )),
            )
    }
}

impl Render for DownloadsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = Part::ALL.iter().position(|part| *part == self.part);
        let page = self.pages[page.unwrap_or_default()].clone();
        h_flex()
            .size_full()
            .items_start()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.side(cx))
            .child(div().flex_1().min_w_0().h_full().child(page))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    use super::*;
    use crate::packs::tests::{seed, seed_lists};
    use crate::session::Places;
    use crate::themes::tests::seed_themes;

    fn click(what: &'static str, cx: &mut VisualTestContext) {
        let place = cx.debug_bounds(what).expect(what).center();
        cx.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn shows_what_is_here_and_what_is_newer(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        let folder = place.join("packs");
        seed(&folder, "card", "c480x320", &[("SCRIPTS/new.lua", "new")]);
        seed(
            &folder,
            "voice",
            "en_gb-made-up",
            &[("SOUNDS/en/x.wav", "x")],
        );
        seed_lists(&folder);
        let radios = r#"{"targets": [["A", "t15-", "c480x320"], ["B", "x7-", "bw128x64"]]}"#;
        std::fs::write(folder.join("v3.1.1-sdcard.txt"), radios).unwrap();
        // Only the card pack has a newer release.
        let list = r#"[{"tag_name": "v3.1.1", "prerelease": false, "assets": []}]"#;
        std::fs::write(folder.join("releases-card.txt"), list).unwrap();

        cx.update(|cx| {
            cx.set_global(Places::in_folder(&place));
            crate::app::set_up(cx);
        });
        let simulators = cx.update(|cx| cx.new(|cx| Simulators::new(cx)));
        let packs = cx.update(|cx| cx.new(|cx| Packs::new(cx)));
        seed_themes(&place.join("themes"));
        crate::firmwares::tests::seed_firmware(&place.join("firmware"));
        crate::firmwares::tests::seed_another(&place.join("firmware"));
        let themes = cx.update(|cx| cx.new(Themes::new));
        let shown = packs.clone();
        let window = cx.add_window(|window, cx| {
            let part = Part::Simulators;
            let view = cx
                .new(|cx| DownloadsWindow::new(part, simulators, shown, themes, &T15, window, cx));
            Root::new(view, window, cx)
        });
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.simulate_resize(gpui::size(px(900.), px(900.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("download-t15").is_some());
        packs.read_with(cx, |packs, _| {
            assert_eq!(packs.check_error, None);
            let newer = packs.stored.iter().map(|pack| packs.has_newer(pack));
            assert_eq!(newer.collect::<Vec<_>>(), [Some(true), Some(false)]);
        });

        click("downloads-SD card packs", cx);
        assert!(cx.debug_bounds("pack-0").is_some());
        assert!(cx.debug_bounds("pack-1").is_none());
        assert!(cx.debug_bounds("start-all").is_none());
        // It has one of the two, but in an older release.
        click("download-all", cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(cx.debug_bounds("start-all").is_some());
        click("close-all", cx);
        assert!(cx.debug_bounds("start-all").is_none());
        click("downloads-Voices", cx);
        assert!(cx.debug_bounds("pack-0").is_none());
        click("remove-pack-1", cx);
        packs.read_with(cx, |packs, _| {
            assert_eq!(packs.size(Kind::Voice), (0, 0));
            assert_eq!(packs.size(Kind::Card).0, 1);
        });

        click("downloads-Themes", cx);
        click("gallery-1", cx);
        assert!(cx.debug_bounds("download-theme").is_some());
        click("back-to-themes", cx);
        assert!(cx.debug_bounds("gallery-0").is_some());
        click("remove-themes", cx);
        assert!(cx.debug_bounds("gallery-0").is_none());
        assert!(cx.debug_bounds("remove-themes").is_none());

        click("downloads-Firmware", cx);
        assert!(cx.debug_bounds("use-firmware-0").is_none());
        // The radios of one release are folded.
        assert!(cx.debug_bounds("firmware-0").is_none());
        click("unfold-release-0", cx);
        click("remove-firmware-1", cx);
        assert!(cx.debug_bounds("firmware-1").is_none());
        // One radio needs no folding.
        assert!(cx.debug_bounds("unfold-release-0").is_none());
        click("remove-firmware-0", cx);
        assert!(cx.debug_bounds("firmware-0").is_none());
        assert!(cx.debug_bounds("look-for-releases").is_some());
        let _ = std::fs::remove_dir_all(place);
    }
}
