// SPDX-License-Identifier: GPL-3.0-or-later

//! The themes of a radio with colour: those on its card, to choose one, and
//! those in EdgeTX's collection, to put more on the card.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, ObjectFit, ParentElement, Pixels,
    Render, RenderImage, SharedString, Styled, StyledImage, Subscription, Task, Window, div, img,
    prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    scroll::ScrollableElement,
    v_flex,
};
use tx_workshop_model::{
    Card, CardTheme, MockScreen, RadioType, RadioValue, Theme, ThemeColours, ThemeList,
};
use tx_workshop_report::Picture;
use tx_workshop_themes::{CardError, Error, GalleryTheme, PAGE, Plan, ThemeFile};

use crate::backups::CardBackups;
use crate::card_picture::for_screen;
use crate::download_all;
use crate::form::hint;
use crate::job::{Counts, Job, megabytes};
use crate::mock_up::{mock_up, size_in};
use crate::packs_view::{CardChanged, PacksView, notice, section, steps};
use crate::radio_document::RadioDocument;
use crate::themes::{Themes, report};
use crate::workspace::sentence;

/// The setting that names the radio's theme.
const SETTING: &str = "selectedTheme";

/// The most room for a mock-up in a list, and for one of a theme that is open.
const SMALL: (Pixels, Pixels) = (px(168.), px(126.));
const LARGE: (Pixels, Pixels) = (px(300.), px(220.));
/// A longer one isn't about the theme alone.
const MOST_NOTES: usize = 6000;

/// Where a picture is from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Source {
    Card(PathBuf),
    /// The theme's folder in the collection, and the file in it.
    Gallery(String, String),
}

/// `None` while it is on its way, or if it can't be shown.
type Pictures = HashMap<Source, Option<Arc<RenderImage>>>;

/// The theme that is shown large.
enum Opened {
    OnCard(CardTheme),
    InGallery {
        theme: Box<GalleryTheme>,
        /// What putting it on the card would do.
        plan: Option<Result<Plan, SharedString>>,
        notes: Option<SharedString>,
        error: Option<SharedString>,
        is_loading: bool,
        _work: Stop,
    },
}

/// Stops a download when the person goes on to something else.
struct Stop(Arc<AtomicBool>, #[allow(dead_code)] Task<()>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct OnCard {
    card: Card,
    document: Entity<RadioDocument>,
    packs: Entity<PacksView>,
    /// `None` until it was read.
    list: Option<Arc<ThemeList>>,
    reading: Option<Task<()>>,
    job: Option<Job>,
    note: Option<SharedString>,
    error: Option<SharedString>,
}

pub struct ThemesView {
    themes: Entity<Themes>,
    radio: &'static RadioType,
    card: Option<OnCard>,
    opened: Option<Opened>,
    pictures: Pictures,
    /// Whether the collection is in view. It is long, so the person asks for it.
    shows_collection: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CardChanged> for ThemesView {}

/// One theme takes the place of the list, or the other way round, so that the
/// page has to scroll.
pub enum Turned {
    ToTheme,
    ToList,
}

impl EventEmitter<Turned> for ThemesView {}

/// Decodes a picture away from the user interface.
fn decode(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let picture = Picture::read(bytes).ok()?;
    for_screen(picture.width(), picture.height(), picture.rgba().to_vec())
}

fn by_line(theme: &Theme) -> Option<String> {
    (!theme.author.is_empty()).then(|| format!("By {}", theme.author))
}

impl ThemesView {
    /// Only the collection, to download some for later.
    pub fn new(
        themes: Entity<Themes>,
        radio: &'static RadioType,
        cx: &mut Context<Self>,
    ) -> ThemesView {
        let follow = cx.observe(&themes, |_, _, cx| cx.notify());
        let release = cx.on_release(|this, cx| {
            for picture in this.pictures.drain().filter_map(|(_, picture)| picture) {
                cx.drop_image(picture, None);
            }
        });
        ThemesView {
            themes,
            radio,
            card: None,
            opened: None,
            pictures: HashMap::new(),
            shows_collection: true,
            _subscriptions: vec![follow, release],
        }
    }

    /// `packs` is the page that also changes the card's files.
    pub fn of_card(
        themes: Entity<Themes>,
        card: Card,
        document: Entity<RadioDocument>,
        packs: Entity<PacksView>,
        cx: &mut Context<Self>,
    ) -> ThemesView {
        let radio = document.read(cx).settings().hardware().radio;
        let mut this = ThemesView::new(themes, radio, cx);
        this.shows_collection = false;
        this._subscriptions.extend([
            cx.observe(&document, |_, _, cx| cx.notify()),
            cx.observe(&packs, |_, _, cx| cx.notify()),
        ]);
        this.card = Some(OnCard {
            card,
            document,
            packs,
            list: None,
            reading: None,
            job: None,
            note: None,
            error: None,
        });
        this.read_card(cx);
        this
    }

    pub fn is_for(&self, radio: &RadioType) -> bool {
        self.radio.board == radio.board
    }

    /// Whether files on the card are being changed.
    pub fn is_writing(&self) -> bool {
        self.card.as_ref().is_some_and(|card| card.job.is_some())
    }

    /// Reads the card's themes again, as they may be others now.
    pub fn read_card(&mut self, cx: &mut Context<Self>) {
        let Some(own) = &mut self.card else { return };
        let (card, radio) = (own.card.clone(), self.radio);
        let work = cx.background_spawn(async move {
            let list = card.themes()?;
            // Their pictures belong to the mock-ups in the list.
            let paths = list.themes.iter();
            let paths = paths.filter_map(|theme| list.background(theme, radio));
            let mut pictures = Pictures::new();
            for path in paths {
                let source = Source::Card(path.to_owned());
                pictures.entry(source).or_insert_with(|| read_file(path));
            }
            Ok((list, pictures))
        });
        own.reading = Some(cx.spawn(async move |this, cx| {
            let read: Result<_, tx_workshop_model::Error> = work.await;
            let _ = this.update(cx, |this, cx| {
                let Some(own) = &mut this.card else { return };
                match read {
                    Ok((list, pictures)) => {
                        // An open theme can be another one now, or gone.
                        if let Some(Opened::OnCard(open)) = &mut this.opened {
                            let mut now = list.themes.iter();
                            let now = now.find(|own| own.theme.name == open.theme.name);
                            match now {
                                Some(now) => *open = now.clone(),
                                None => this.opened = None,
                            }
                        }
                        own.list = Some(Arc::new(list));
                        this.add_pictures(pictures, cx);
                    }
                    Err(error) => own.error = Some(sentence(&error)),
                }
                cx.notify();
            });
        }));
    }

    fn add_pictures(&mut self, new: Pictures, cx: &mut Context<Self>) {
        for (source, picture) in new {
            if let Some(Some(old)) = self.pictures.insert(source, picture) {
                cx.drop_image(old, None);
            }
        }
        cx.notify();
    }

    fn picture(&self, source: &Source) -> Option<Arc<RenderImage>> {
        self.pictures.get(source).cloned().flatten()
    }

    // The card's themes

    /// The name of the theme that the radio uses.
    fn selected<'a>(&'a self, cx: &App) -> Option<&'a str> {
        let card = self.card.as_ref()?;
        let settings = card.document.read(cx).settings();
        Some(&card.list.as_ref()?.selected(settings).theme.name)
    }

    fn select(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(card) = &mut self.card else { return };
        let value = RadioValue::Choice(name);
        let result = card.document.update(cx, |document, cx| {
            cx.notify();
            document.set(&[SETTING.to_owned()], &value)
        });
        card.note = None;
        card.error = result.err().map(|error| sentence(&error));
        cx.notify();
    }

    fn open_own(&mut self, theme: CardTheme, cx: &mut Context<Self>) {
        let paths: Vec<_> = theme.pictures.screenshots.clone();
        let work = cx.background_spawn(async move {
            let pictures = paths.into_iter().map(|path| {
                let picture = read_file(&path);
                (Source::Card(path), picture)
            });
            pictures.collect::<Pictures>()
        });
        cx.spawn(async move |this, cx| {
            let pictures = work.await;
            let _ = this.update(cx, |this, cx| this.add_pictures(pictures, cx));
        })
        .detach();
        self.opened = Some(Opened::OnCard(theme));
        cx.emit(Turned::ToTheme);
        cx.notify();
    }

    // The collection

    /// Shows a theme large, and gets its pictures and notes.
    fn open_from_gallery(&mut self, theme: GalleryTheme, cx: &mut Context<Self>) {
        let stop = Arc::new(AtomicBool::new(false));
        let files = theme.pictures.background(self.radio).into_iter();
        let files = files.chain(&theme.pictures.screenshots);
        let files: Vec<ThemeFile> = files.chain(theme.notes()).cloned().collect();
        let notes: Vec<String> = theme.notes().map(|file| file.name.clone()).collect();
        let (store, own, stopped) = (
            self.themes.read(cx).store.clone(),
            theme.clone(),
            stop.clone(),
        );
        let work = cx.spawn(async move |this, cx| {
            let mut error = None;
            for file in files {
                let (store, own, stopped) = (store.clone(), own.clone(), stopped.clone());
                let (name, is_text) = (file.name.clone(), notes.contains(&file.name));
                let read = cx.background_spawn(async move {
                    let go_on = &mut |_| match stopped.load(Ordering::Relaxed) {
                        true => std::ops::ControlFlow::Break(()),
                        false => std::ops::ControlFlow::Continue(()),
                    };
                    let bytes = store.get(&own, &file, go_on)?;
                    Ok(match is_text {
                        true => (Some(String::from_utf8_lossy(&bytes).into_owned()), None),
                        false => (None, decode(&bytes)),
                    })
                });
                let read: Result<_, Error> = read.await;
                let folder = theme_folder(&this, cx);
                match (read, folder) {
                    (Ok((text, picture)), Some(folder)) => {
                        let _ = this.update(cx, |this, cx| {
                            if let (Some(text), Some(Opened::InGallery { notes, .. })) =
                                (text, &mut this.opened)
                            {
                                *notes = Some(shorten(&text).into());
                            } else {
                                let source = Source::Gallery(folder, name);
                                this.add_pictures([(source, picture)].into(), cx);
                            }
                            cx.notify();
                        });
                    }
                    (Err(problem), _) => {
                        error = Some(sentence(&problem));
                        break;
                    }
                    (_, None) => break,
                }
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(Opened::InGallery {
                    is_loading,
                    error: shown,
                    ..
                }) = &mut this.opened
                {
                    *is_loading = false;
                    *shown = error;
                }
                this.themes.update(cx, Themes::measure);
                cx.notify();
            });
        });
        self.opened = Some(Opened::InGallery {
            theme: Box::new(theme),
            plan: None,
            notes: None,
            error: None,
            is_loading: true,
            _work: Stop(stop, work),
        });
        if let Some(card) = &mut self.card {
            card.note = None;
            card.error = None;
        }
        self.make_plan(cx);
        cx.emit(Turned::ToTheme);
        cx.notify();
    }

    /// Compares the open theme with the card.
    fn make_plan(&mut self, cx: &mut Context<Self>) {
        let (Some(Opened::InGallery { theme, plan, .. }), Some(card)) =
            (&mut self.opened, &self.card)
        else {
            return;
        };
        *plan = None;
        let (theme, card) = (theme.clone(), card.card.clone());
        let folder = theme.folder.clone();
        let work = cx.background_spawn(async move {
            let themes = card.themes()?;
            Plan::new(&theme, &card, &themes)
        });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(Opened::InGallery { theme, plan, .. }) = &mut this.opened
                    && theme.folder == folder
                {
                    *plan = Some(made.map_err(|error| sentence(&error)));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Downloads the open theme and puts it on the card.
    fn write(&mut self, cx: &mut Context<Self>) {
        let (Some(Opened::InGallery { theme, plan, .. }), Some(card)) =
            (&mut self.opened, &mut self.card)
        else {
            return;
        };
        if card.job.is_some() || card.packs.read(cx).is_writing() {
            return;
        }
        let backups = CardBackups::of_card(card.card.folder(), cx);
        if let Err(error) = backups.check() {
            card.error = Some(error);
            cx.notify();
            return;
        }
        let Some(Ok(own_plan)) = plan.take() else {
            return;
        };
        let job = Job::new(
            "Getting the theme and putting it on the card",
            Counts::Bytes,
            cx,
        );
        let reporter = job.reporter();
        card.job = Some(job);
        card.note = None;
        card.error = None;
        card.packs
            .update(cx, |packs, cx| packs.set_blocked(true, cx));
        let (theme, store) = (theme.clone(), self.themes.read(cx).store.clone());
        let name = theme.theme.name.clone();
        let work = cx.background_spawn(async move {
            store.download(&theme, &mut |step| report(&reporter, step))?;
            let written =
                own_plan.write(&store, backups.files(), &mut |step| steps(&reporter, step))?;
            Ok(backups.files_written(written.backup))
        });
        cx.spawn(async move |this, cx| {
            let written: Result<Option<PathBuf>, Error> = work.await;
            let _ = this.update(cx, |this, cx| this.written(&name, written, cx));
        })
        .detach();
        cx.notify();
    }

    fn written(
        &mut self,
        name: &str,
        written: Result<Option<PathBuf>, Error>,
        cx: &mut Context<Self>,
    ) {
        let Some(own) = &mut self.card else { return };
        own.job = None;
        own.packs
            .update(cx, |packs, cx| packs.set_blocked(false, cx));
        match written {
            Ok(backup) => {
                let copies = backup.map(|folder| {
                    let folder = folder.display();
                    format!(" The files that it replaced are in {folder}.")
                });
                let copies = copies.unwrap_or_default();
                own.note = Some(format!("{name} is on the card.{copies}").into());
                // The settings can name it from now on.
                let card = own.card.clone();
                own.document.update(cx, |document, cx| {
                    let _ = document.edit(|file| {
                        card.update_choices(file);
                        Ok(())
                    });
                    cx.notify();
                });
                cx.emit(CardChanged);
            }
            Err(Error::Cancelled) => {
                own.note = Some("Cancelled. The card is as it was.".into());
            }
            Err(Error::Card(CardError::Interrupted)) => {
                own.packs.update(cx, |packs, cx| packs.interrupted(cx));
                own.error = Some(
                    "The change was interrupted. Put the card back in, and finish it on the page \
                     SD card before you use the card in the radio."
                        .into(),
                );
            }
            Err(error) => own.error = Some(sentence(&error)),
        }
        self.themes.update(cx, Themes::measure);
        self.read_card(cx);
        self.make_plan(cx);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.opened = None;
        cx.emit(Turned::ToList);
        if let Some(card) = &mut self.card {
            card.note = None;
            card.error = None;
        }
        // Those of the collection can be many.
        let (gone, stay) = self
            .pictures
            .drain()
            .partition(|(source, _)| matches!(source, Source::Gallery(..)));
        self.pictures = stay;
        let gone: Pictures = gone;
        for picture in gone.into_values().flatten() {
            cx.drop_image(picture, None);
        }
        cx.notify();
    }

    // What it shows

    fn mock(
        &self,
        screen: MockScreen,
        colours: &ThemeColours,
        background: Option<&Source>,
        (width, height): (Pixels, Pixels),
        cx: &App,
    ) -> impl IntoElement + use<> {
        let picture = background.and_then(|source| self.picture(source));
        let place = size_in(self.radio, width, height);
        div()
            .flex_none()
            .border_1()
            .border_color(cx.theme().border)
            .child(mock_up(self.radio, screen, colours.clone(), picture, place))
    }

    /// A theme in a list, which opens it.
    fn tile(
        &self,
        id: SharedString,
        theme: &Theme,
        background: Option<&Source>,
        state: Option<AnyElement>,
        open: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let name = SharedString::from(theme.name.clone());
        let hover = cx.theme().accent;
        let screens = [MockScreen::Main, MockScreen::Mixes];
        let screens =
            screens.map(|screen| self.mock(screen, &theme.colours, background, SMALL, cx));
        v_flex()
            .p_2()
            .gap_2()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(
                v_flex()
                    .id(id.clone())
                    .debug_selector(move || id.to_string())
                    .gap_2()
                    .cursor_pointer()
                    .tab_index(0)
                    .aria_label(name.clone())
                    .hover(move |tile| tile.bg(hover))
                    .focus_visible(move |tile| tile.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| open(this, cx)))
                    .child(h_flex().gap_2().children(screens)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .min_h(px(26.))
                    .w(size_in(self.radio, SMALL.0, SMALL.1).width * 2. + px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(name),
                    )
                    .children(state),
            )
    }

    fn use_button(&self, name: &str, label: &'static str, cx: &mut Context<Self>) -> Button {
        let name = name.to_owned();
        let id = SharedString::from(format!("use-theme-{name}"));
        let selector = id.clone();
        Button::new(id)
            .small()
            .label(label)
            .accessibility_label(format!("Use the theme {name}"))
            .debug_selector(move || selector.to_string())
            .on_click(cx.listener(move |this, _, _, cx| this.select(name.clone(), cx)))
    }

    fn own_themes(&self, card: &OnCard, cx: &mut Context<Self>) -> AnyElement {
        let Some(list) = card.list.clone() else {
            return hint("Reading the card's themes…", cx).into_any_element();
        };
        let selected = self.selected(cx).unwrap_or_default().to_owned();
        let settings = card.document.read(cx).settings();
        let setting = settings.setting(&[SETTING.to_owned()]);
        let wanted = setting.and_then(|setting| setting.control.as_ref()?.value());
        let missing = match wanted {
            Some(RadioValue::Choice(wanted)) if wanted != selected => {
                Some(notice(false, cx).child(format!(
                    "The settings name the theme {wanted}, which isn’t on the card. So the radio \
                     uses {selected}."
                )))
            }
            _ => None,
        };
        let tiles = list.themes.iter().enumerate().map(|(index, own)| {
            let is_used = own.theme.name == selected;
            let state = match is_used {
                true => div()
                    .text_color(cx.theme().primary)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("In use")
                    .into_any_element(),
                false => self
                    .use_button(&own.theme.name, "Use", cx)
                    .outline()
                    .into_any_element(),
            };
            let background = list.background(own, self.radio);
            let background = background.map(|path| Source::Card(path.to_owned()));
            let theme = own.clone();
            let id = SharedString::from(format!("theme-{index}"));
            let open = move |this: &mut Self, cx: &mut Context<Self>| {
                this.open_own(theme.clone(), cx);
            };
            let tile = self.tile(id, &own.theme, background.as_ref(), Some(state), open, cx);
            tile.when(is_used, |tile| tile.border_color(cx.theme().primary))
        });
        let tiles: Vec<_> = tiles.collect();
        let left_out = list.left_out.iter().map(|(folder, problem)| {
            hint(
                format!("The radio can’t use the folder {folder}. {problem}"),
                cx,
            )
        });
        let left_out: Vec<_> = left_out.collect();
        v_flex()
            .gap_3()
            .children(missing)
            .child(h_flex().flex_wrap().items_start().gap_3().children(tiles))
            .children(left_out)
            .into_any_element()
    }

    /// The collection as it was when the app last asked, or a button to ask.
    fn collection(&self, cx: &mut Context<Self>) -> AnyElement {
        let themes = self.themes.read(cx);
        let is_busy = themes.is_busy() || self.is_writing();
        let gallery = themes.gallery.clone();
        let error = themes.error.clone();
        let label = match gallery.is_some() {
            true => "Refresh",
            false => "Look for themes",
        };
        let line = self.themes.update(cx, |themes, cx| {
            let job = themes.job.as_ref()?;
            Some(job.line(Themes::cancel, cx))
        });
        let all = match self.card {
            None => {
                let label = "Download all themes";
                let about = "To put them on a card later, also without a connection.";
                Some(download_all::part(
                    &self.themes,
                    label,
                    about,
                    |_, _| {},
                    cx,
                ))
            }
            // It keeps the buttons of this page from working.
            Some(_) => download_all::progress(&self.themes, cx),
        };
        let mut on_card = Vec::new();
        if let Some(list) = self.card.as_ref().and_then(|card| card.list.as_ref()) {
            on_card.extend(list.themes.iter().map(|own| own.theme.name.clone()));
        }
        let published = gallery.as_ref().and_then(|gallery| gallery.published);
        let zone = jiff::tz::TimeZone::system();
        let published = published.map(|time| {
            let date = time.to_zoned_datetime(zone).strftime("%-d %B %Y");
            format!("Last changed on {date}.")
        });
        let look = Button::new("look-for-themes")
            .small()
            .label(label)
            .debug_selector(|| "look-for-themes".into())
            .map(|button| match gallery.is_some() {
                true => button.outline(),
                false => button.primary(),
            })
            .disabled(is_busy)
            .on_click(cx.listener(|this, _, _, cx| {
                this.themes.update(cx, Themes::look);
            }));
        let tiles = gallery.iter().flat_map(|gallery| gallery.themes.iter());
        let tiles = tiles.enumerate().map(|(index, own)| {
            let is_there = on_card.contains(&own.theme.name);
            let state = is_there.then(|| hint("On the card", cx).into_any_element());
            let theme = own.clone();
            let id = SharedString::from(format!("gallery-{index}"));
            let open = move |this: &mut Self, cx: &mut Context<Self>| {
                this.open_from_gallery(theme.clone(), cx);
            };
            self.tile(id, &own.theme, None, state, open, cx)
        });
        let tiles: Vec<_> = tiles.collect();
        v_flex()
            .gap_3()
            .child(div().max_w(px(680.)).child(
                "Many people made these themes for EdgeTX’s collection. They aren’t part of TX \
                 Workshop, and the collection has no licence for all of them.",
            ))
            .child(
                h_flex()
                    .gap_3()
                    .child(look)
                    .child(
                        Button::new("theme-page")
                            .small()
                            .link()
                            .label("Open the collection’s page")
                            .on_click(|_, _, cx| cx.open_url(PAGE)),
                    )
                    .children(published.map(|published| hint(published, cx))),
            )
            .children(all)
            .children(line)
            .children(error.map(|error| notice(true, cx).child(error)))
            .when(!tiles.is_empty(), |part| {
                part.child(hint(
                    "The pictures show each theme’s colours. Open one to also see its background \
                     and screenshots.",
                    cx,
                ))
            })
            .child(h_flex().flex_wrap().items_start().gap_3().children(tiles))
            .into_any_element()
    }

    fn opened(&self, opened: &Opened, cx: &mut Context<Self>) -> AnyElement {
        let (theme, background, screenshots) = match opened {
            Opened::OnCard(own) => {
                let list = self.card.as_ref().and_then(|card| card.list.as_ref());
                let background = list.and_then(|list| list.background(own, self.radio));
                let source = |path: &Path| Source::Card(path.to_owned());
                let screenshots = own.pictures.screenshots.iter();
                (
                    &own.theme,
                    background.map(source),
                    screenshots.map(|path| source(path)).collect::<Vec<_>>(),
                )
            }
            Opened::InGallery { theme, .. } => {
                let source =
                    |file: &ThemeFile| Source::Gallery(theme.folder.clone(), file.name.clone());
                (
                    &theme.theme,
                    theme.pictures.background(self.radio).map(source),
                    theme.pictures.screenshots.iter().map(source).collect(),
                )
            }
        };
        let screens = MockScreen::ALL.into_iter().map(|screen| {
            v_flex()
                .gap_1()
                .child(self.mock(screen, &theme.colours, background.as_ref(), LARGE, cx))
                .child(hint(screen.label(), cx))
        });
        let screens: Vec<_> = screens.collect();
        let shots = screenshots.iter().filter_map(|source| {
            let picture = self.picture(source)?;
            let shot = img(picture).size_full().object_fit(ObjectFit::Contain);
            Some(div().flex_none().w(LARGE.0).h(px(200.)).child(shot))
        });
        let shots: Vec<_> = shots.collect();
        let actions = match opened {
            Opened::OnCard(own) => self.use_line(&own.theme.name, cx),
            Opened::InGallery { theme, plan, .. } => self.get_line(theme, plan.as_ref(), cx),
        };
        let (notes, error, is_loading) = match opened {
            Opened::OnCard(_) => (None, None, false),
            Opened::InGallery {
                notes,
                error,
                is_loading,
                ..
            } => (notes.clone(), error.clone(), *is_loading),
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        Button::new("back-to-themes")
                            .small()
                            .ghost()
                            .icon(IconName::ArrowLeft)
                            .label("All themes")
                            .debug_selector(|| "back-to-themes".into())
                            .disabled(self.is_writing())
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(theme.name.clone()),
                    )
                    .children(by_line(theme).map(|line| hint(line, cx))),
            )
            .children((!theme.info.is_empty()).then(|| theme.info.clone()))
            .child(actions)
            .child(h_flex().flex_wrap().items_start().gap_3().children(screens))
            .when(is_loading, |part| {
                part.child(hint("Getting the theme’s pictures…", cx))
            })
            .children(error.map(|error| {
                notice(true, cx).child(format!("Couldn’t get the theme’s pictures. {error}"))
            }))
            .when(!shots.is_empty(), |part| {
                part.child(section("Screenshots by its author", cx))
                    .child(h_flex().flex_wrap().items_start().gap_3().children(shots))
            })
            .children(notes.map(|notes| {
                let notes = div()
                    .max_h(px(240.))
                    .child(div().pr_4().child(notes).overflow_y_scrollbar());
                v_flex()
                    .gap_2()
                    .max_w(px(680.))
                    .child(section("Notes by its author", cx))
                    .child(notes)
            }))
            .into_any_element()
    }

    fn use_line(&self, name: &str, cx: &mut Context<Self>) -> AnyElement {
        match self.selected(cx) == Some(name) {
            true => hint("The radio uses this theme.", cx).into_any_element(),
            false => h_flex()
                .child(self.use_button(name, "Use this theme", cx).primary())
                .into_any_element(),
        }
    }

    /// To put a theme from the collection on the card.
    fn get_line(
        &self,
        theme: &GalleryTheme,
        plan: Option<&Result<Plan, SharedString>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = megabytes(theme.bytes());
        let Some(card) = &self.card else {
            let download = theme.clone();
            let is_busy = self.themes.read(cx).is_busy();
            return h_flex()
                .gap_3()
                .child(
                    Button::new("download-theme")
                        .small()
                        .primary()
                        .label("Download")
                        .debug_selector(|| "download-theme".into())
                        .disabled(is_busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let theme = download.clone();
                            this.themes
                                .update(cx, |themes, cx| themes.download(theme, cx));
                        })),
                )
                .child(hint(
                    format!(
                        "{size}. To put it on a card, open the card and go to Themes in its \
                         radio settings."
                    ),
                    cx,
                ))
                .into_any_element();
        };
        let is_busy = card.job.is_some() || card.packs.read(cx).is_writing();
        let button = |label: &'static str, cx: &mut Context<Self>| {
            Button::new("add-theme")
                .small()
                .primary()
                .label(label)
                .debug_selector(|| "add-theme".into())
                .disabled(is_busy)
                .on_click(cx.listener(|this, _, _, cx| this.write(cx)))
        };
        let line = h_flex().gap_3();
        match plan {
            None if card.job.is_some() => line,
            None => line.child(hint("Comparing with the card…", cx)),
            Some(Err(error)) => line.child(notice(true, cx).child(error.clone())),
            Some(Ok(plan)) if !plan.is_on_card => line
                .child(button("Add to the card", cx))
                .child(hint(size, cx)),
            Some(Ok(plan)) if plan.is_done() => line
                .child(hint("It is on the card.", cx))
                .child(self.use_line(&theme.theme.name, cx)),
            Some(Ok(plan)) => {
                let count = plan.replaced.len();
                let differ = match count {
                    0 => "Some of its files aren’t on the card.".to_owned(),
                    1 => "One of its files is different on the card, perhaps because you changed \
                          it. The app keeps a copy of that one, unless you turned backups off."
                        .to_owned(),
                    count => format!(
                        "{count} of its files are different on the card, perhaps because you \
                         changed them. The app keeps copies of those, unless you turned backups \
                         off."
                    ),
                };
                line.child(button("Update on the card", cx))
                    .child(hint(differ, cx).flex_1().min_w_0())
            }
        }
        .into_any_element()
    }

    /// How a change to the card goes or went.
    fn progress(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(card) = &self.card else {
            return Vec::new();
        };
        let line = card.job.as_ref().map(|job| {
            job.line(
                |this: &mut Self| {
                    if let Some(job) = this.card.as_ref().and_then(|card| card.job.as_ref()) {
                        job.cancel();
                    }
                },
                cx,
            )
        });
        let note = card.note.clone();
        let note = note.map(|note| notice(false, cx).child(note).into_any_element());
        let error = card.error.clone();
        let error = error.map(|error| notice(true, cx).child(error).into_any_element());
        [line, note, error].into_iter().flatten().collect()
    }
}

/// The folder of the open theme, unless another one or none is open.
fn theme_folder(this: &gpui::WeakEntity<ThemesView>, cx: &mut gpui::AsyncApp) -> Option<String> {
    this.update(cx, |this, _| match &this.opened {
        Some(Opened::InGallery { theme, .. }) => Some(theme.folder.clone()),
        _ => None,
    })
    .ok()
    .flatten()
}

fn read_file(path: &Path) -> Option<Arc<RenderImage>> {
    let picture = Picture::open(path).ok()?;
    for_screen(picture.width(), picture.height(), picture.rgba().to_vec())
}

fn shorten(text: &str) -> String {
    match text.len() > MOST_NOTES {
        true => format!("{}…", &text[..text.floor_char_boundary(MOST_NOTES)]),
        false => text.to_owned(),
    }
}

impl Render for ThemesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let progress = self.progress(cx);
        let page = v_flex().gap_3().children(progress);
        if let Some(opened) = &self.opened {
            return page.child(self.opened(opened, cx));
        }
        let own = self.card.as_ref().map(|card| self.own_themes(card, cx));
        page.children(own)
            .when(self.card.is_some(), |page| {
                let label = match self.shows_collection {
                    true => "Hide EdgeTX’s collection",
                    false => "Show EdgeTX’s collection",
                };
                let button = Button::new("show-collection")
                    .small()
                    .outline()
                    .label(label)
                    .debug_selector(|| "show-collection".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shows_collection = !this.shows_collection;
                        cx.notify();
                    }));
                page.child(section("More themes", cx))
                    .child(h_flex().child(button))
            })
            .when(self.shows_collection, |page| {
                page.child(self.collection(cx))
            })
    }
}
