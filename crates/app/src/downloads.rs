// SPDX-License-Identifier: GPL-3.0-or-later

//! The window with everything that the app downloads. Each part can also be used
//! where a person needs it, and shows the same list there.

use gpui::{
    AnyView, App, ClickEvent, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Selectable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    spinner::Spinner,
    v_flex,
};
use tx_workshop_model::RadioType;
use tx_workshop_packs::Kind;

use crate::form::{conflict, hint};
use crate::job::megabytes;
use crate::packs::Packs;
use crate::packs_view::PacksView;
use crate::simulators::{Simulators, SimulatorsView};
use crate::window_place::{Keeper, Which};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Simulators,
    Cards,
    Voices,
}

impl Part {
    const ALL: [Part; 3] = [Part::Simulators, Part::Cards, Part::Voices];

    fn title(self) -> &'static str {
        match self {
            Part::Simulators => "Simulators",
            Part::Cards => "SD card packs",
            Part::Voices => "Voices",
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

pub struct DownloadsWindow {
    part: Part,
    simulators: Entity<Simulators>,
    packs: Entity<Packs>,
    /// In the order of [`Part::ALL`].
    pages: [AnyView; 3],
    _changes: [Subscription; 2],
    _place: Entity<Keeper>,
}

impl DownloadsWindow {
    /// `radio` is the one to offer SD card packs for.
    pub fn new(
        part: Part,
        simulators: Entity<Simulators>,
        packs: Entity<Packs>,
        radio: &'static RadioType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DownloadsWindow {
        simulators.update(cx, Simulators::check);
        packs.update(cx, Packs::check);
        let list = cx.new(|cx| SimulatorsView::new(simulators.clone(), cx));
        let [cards, voices] = [Kind::Card, Kind::Voice]
            .map(|kind| cx.new(|cx| PacksView::new(packs.clone(), kind, radio, window, cx)));
        DownloadsWindow {
            part,
            pages: [list.into(), cards.into(), voices.into()],
            _changes: [
                cx.observe(&simulators, |_, _, cx| cx.notify()),
                cx.observe(&packs, |_, _, cx| cx.notify()),
            ],
            simulators,
            packs,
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
        }
    }

    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut all = 0;
        let rows = Part::ALL.map(|part| {
            let (count, bytes) = self.size(part, cx);
            all += bytes;
            let about = match count {
                0 => "None yet".to_owned(),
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
    use tx_workshop_model::T15;

    use super::*;
    use crate::packs::tests::{seed, seed_lists};
    use crate::session::Places;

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
        // Only the card pack has a newer release.
        let list = r#"[{"tag_name": "v3.1.1", "prerelease": false, "assets": []}]"#;
        std::fs::write(folder.join("releases-card.txt"), list).unwrap();

        cx.update(|cx| {
            cx.set_global(Places::in_folder(&place));
            crate::app::set_up(cx);
        });
        let simulators = cx.update(|cx| cx.new(|cx| Simulators::new(cx)));
        let packs = cx.update(|cx| cx.new(|cx| Packs::new(cx)));
        let shown = packs.clone();
        let window = cx.add_window(|window, cx| {
            let part = Part::Simulators;
            let view = cx.new(|cx| DownloadsWindow::new(part, simulators, shown, &T15, window, cx));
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
        click("downloads-Voices", cx);
        assert!(cx.debug_bounds("pack-0").is_none());
        click("remove-pack-1", cx);
        packs.read_with(cx, |packs, _| {
            assert_eq!(packs.size(Kind::Voice), (0, 0));
            assert_eq!(packs.size(Kind::Card).0, 1);
        });
        let _ = std::fs::remove_dir_all(place);
    }
}
