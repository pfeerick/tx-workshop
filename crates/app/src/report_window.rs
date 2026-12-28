// SPDX-License-Identifier: GPL-3.0-or-later

//! The window that shows a report as it will be on paper, with what a person can
//! choose about it.

use std::collections::BTreeMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, Entity, Global, IntoElement, ParentElement, PathPromptOptions,
    Pixels, Render, RenderImage, SharedString, Styled, Subscription, Task, UniformListScrollHandle,
    Window, div, img, prelude::*, px, rgb, uniform_list,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    radio::{Radio, RadioGroup},
    scroll::ScrollableElement,
    spinner::Spinner,
    v_flex,
};
use tx_workshop_report::{Choices, Colour, LOOK, Paper, Picture, Preview, Report, TextSize};

use crate::app::{open_window, window_with};
use crate::card_picture::for_screen;
use crate::form;
use crate::reports::{self, Kind, Target};
use crate::session::Places;
use crate::window_place::{Keeper, Which};

const SIDE_WIDTH: Pixels = px(272.);
/// Around the pages.
const GAP: f32 = 20.;
/// A page as large as on paper has 794. A bit more is easier to read.
const WIDEST_PAGE: f32 = 960.;
/// So many pages before and after those in view are kept.
const NEAR: usize = 2;

/// What the person chose for all reports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub choices: Choices,
    /// A style sheet of their own, for web pages.
    pub style: Option<PathBuf>,
}

impl Global for Look {}

impl Look {
    fn read(file: &Path) -> Look {
        let text = fs::read_to_string(file).unwrap_or_default();
        let style = text.lines().find_map(|line| line.strip_prefix("style "));
        Look {
            choices: Choices::read(&text),
            style: style.map(PathBuf::from),
        }
    }

    fn write(&self, file: &Path) -> std::io::Result<()> {
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut text = self.choices.to_string();
        let style = self.style.as_ref().and_then(|style| style.to_str());
        if let Some(style) = style.filter(|style| !style.contains(['\n', '\r'])) {
            text += &format!("style {style}\n");
        }
        fs::write(file, text)
    }
}

/// Reads the choices from last time.
pub fn set_up(cx: &mut App) {
    let look = Look::read(&cx.global::<Places>().report);
    cx.set_global(look);
}

/// A report, and the file of the picture to show in it.
type Content = (Report, Option<PathBuf>);
/// Makes the report again. `None` if what it is about isn't open any more.
type Source = Box<dyn Fn(&App) -> Option<Content>>;

/// Shows a report in the window for them, which opens if it isn't there.
pub fn open(
    source: impl Fn(&App) -> Option<Content> + 'static,
    cx: &mut App,
) -> Task<gpui::Result<()>> {
    let Some(content) = source(cx) else {
        return Task::ready(Ok(()));
    };
    let source: Source = Box::new(source);
    let Some(shown) = window_with::<ReportWindow>(cx) else {
        let title = title(&content.0);
        let opening = open_window(Which::Report, &title, cx, |window, cx| {
            ReportWindow::new(source, content, window, cx)
        });
        return cx.spawn(async move |_| opening.await.map(|_| ()));
    };
    Task::ready(shown.update(cx, |root, window, cx| {
        if let Ok(view) = root.view().clone().downcast::<ReportWindow>() {
            view.update(cx, |view, cx| view.show(source, content, window, cx));
        }
        window.activate_window();
    }))
}

/// What a page was drawn for: the preview's number, and dots for each point.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    preview: u64,
    scale: f32,
}

pub struct ReportWindow {
    source: Source,
    report: Report,
    /// The picture's file, until it was read.
    picture: Option<PathBuf>,
    /// `None` until the first one is ready.
    preview: Option<Arc<Preview>>,
    /// Goes up with each new preview.
    number: u64,
    making: Option<Task<()>>,
    pages: BTreeMap<usize, (Drawn, Arc<RenderImage>)>,
    drawing: BTreeMap<usize, (Drawn, Task<()>)>,
    scroll: UniformListScrollHandle,
    /// A report on its way to a file.
    writing: Option<Task<()>>,
    note: Option<SharedString>,
    error: Option<SharedString>,
    _active: Subscription,
    _place: Entity<Keeper>,
}

impl ReportWindow {
    fn new(
        source: Source,
        content: Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ReportWindow {
        let (report, picture) = content;
        let mut this = ReportWindow {
            source,
            report,
            picture,
            preview: None,
            number: 0,
            making: None,
            pages: BTreeMap::new(),
            drawing: BTreeMap::new(),
            scroll: UniformListScrollHandle::new(),
            writing: None,
            note: None,
            error: None,
            _active: cx.observe_window_activation(window, Self::refresh),
            _place: cx.new(|cx| Keeper::new(Which::Report, window, cx)),
        };
        this.make(cx);
        this
    }

    /// Shows another report.
    fn show(
        &mut self,
        source: Source,
        (report, picture): Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.set_window_title(&title(&report));
        self.source = source;
        self.report = report;
        self.picture = picture;
        self.note = None;
        self.error = None;
        self.preview = None;
        self.forget_pages(|_| false, window, cx);
        self.scroll = UniformListScrollHandle::new();
        self.make(cx);
    }

    /// Takes the changes that were made in the main window meanwhile.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            return;
        }
        let Some((mut report, picture)) = (self.source)(cx) else {
            return;
        };
        // The picture isn't read for this.
        report.picture.clone_from(&self.report.picture);
        if report != self.report {
            window.set_window_title(&title(&report));
            report.picture = None;
            self.report = report;
            self.picture = picture;
            self.note = None;
            self.make(cx);
        }
    }

    /// Lays out the pages again. The old ones stay until the new ones are ready.
    fn make(&mut self, cx: &mut Context<Self>) {
        let mut report = self.report.clone();
        let picture = self.picture.clone();
        let choices = cx.global::<Look>().choices.clone();
        let work = cx.background_spawn(async move {
            if let Some(file) = picture {
                // The report is as good without a picture that can't be read.
                report.picture = Picture::open(&file).ok();
            }
            let preview = report.preview(&choices);
            (Arc::new(preview), report.picture)
        });
        self.making = Some(cx.spawn(async move |this, cx| {
            let (preview, picture) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.report.picture = picture;
                this.picture = None;
                this.preview = Some(preview);
                this.number += 1;
                this.drawing.clear();
                this.making = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose(&mut self, choose: impl FnOnce(&mut Look), cx: &mut Context<Self>) {
        let mut look = cx.global::<Look>().clone();
        choose(&mut look);
        if look == *cx.global::<Look>() {
            return;
        }
        if let Err(error) = look.write(&cx.global::<Places>().report) {
            eprintln!("The choices for reports weren't saved: {error}");
        }
        let is_other = look.choices != cx.global::<Look>().choices;
        cx.set_global(look);
        self.note = None;
        if is_other {
            self.make(cx);
        }
        cx.notify();
    }

    fn forget_pages(
        &mut self,
        stays: impl Fn(usize) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drawing.retain(|page, _| stays(*page));
        let gone = self.pages.extract_if(.., |page, _| !stays(*page));
        for (_, (_, image)) in gone.collect::<Vec<_>>() {
            cx.drop_image(image, Some(&mut *window));
        }
    }

    /// Draws the pages that came into view, or that are different now.
    fn draw(
        &mut self,
        range: Range<usize>,
        scale: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = &self.preview else { return };
        let wanted = Drawn {
            preview: self.number,
            scale,
        };
        for page in range.clone() {
            let has = self
                .pages
                .get(&page)
                .is_some_and(|(drawn, _)| *drawn == wanted);
            let is_on_it = self
                .drawing
                .get(&page)
                .is_some_and(|(drawn, _)| *drawn == wanted);
            if has || is_on_it {
                continue;
            }
            let preview = preview.clone();
            let work = cx.background_spawn(async move {
                let page = preview.draw(page, scale)?;
                for_screen(page.width, page.height, page.rgba)
            });
            let task = cx.spawn(async move |this, cx| {
                let image = work.await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(image) = image
                        && let Some((_, old)) = this.pages.insert(page, (wanted, image))
                    {
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
            });
            self.drawing.insert(page, (wanted, task));
        }
        let near = range.start.saturating_sub(NEAR)..range.end + NEAR;
        self.forget_pages(|page| near.contains(&page), window, cx);
    }

    // Files

    fn save(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let folder = dirs::document_dir().or_else(dirs::home_dir);
        let name = self.report.file_name(kind.ending());
        let chosen = cx.prompt_for_new_path(&folder.unwrap_or_default(), Some(&name));
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(file))) => this.write(kind, Target::File(file), cx),
                Ok(Err(error)) => this.fail(format!("Couldn't ask for a place: {error}"), cx),
                _ => {}
            });
        })
        .detach();
    }

    fn print(&mut self, cx: &mut Context<Self>) {
        let folder = cx.global::<Places>().prints.clone();
        self.write(Kind::Pdf, Target::Print(folder), cx);
    }

    fn write(&mut self, kind: Kind, target: Target, cx: &mut Context<Self>) {
        let mut report = self.report.clone();
        let look = cx.global::<Look>().clone();
        // It isn't in the report before it was read.
        let picture = self.picture.clone();
        let is_print = matches!(target, Target::Print(_));
        self.note = None;
        self.error = None;
        let work = cx.background_spawn(async move {
            if let Some(file) = picture {
                report.picture = Picture::open(&file).ok();
            }
            let style = look.style.as_deref().filter(|_| kind == Kind::WebPage);
            reports::write(&report, &look.choices, kind, style, target)
        });
        // An earlier one goes on, as its file was asked for too.
        let earlier = self.writing.take();
        self.writing = Some(cx.spawn(async move |this, cx| {
            if let Some(earlier) = earlier {
                earlier.await;
            }
            let written = work.await;
            let _ = this.update(cx, |this, cx| {
                this.writing = None;
                match written {
                    // GPUI can't print, but whatever shows PDF files can.
                    Ok(file) if is_print => cx.open_with_system(&file),
                    Ok(file) => this.note = Some(format!("Saved as {}.", file.display()).into()),
                    Err(error) => {
                        this.fail(format!("The report couldn't be made: {error}"), cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        cx.notify();
    }

    fn choose_style(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use".into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(mut files))) => {
                    let file = files.pop();
                    this.choose(|look| look.style = file.or(look.style.take()), cx);
                }
                Ok(Err(error)) => this.fail(format!("Couldn't show the file picker: {error}"), cx),
                _ => {}
            });
        })
        .detach();
    }

    /// Saves the app's own style sheet, which says how to change it.
    fn save_own_style(&mut self, cx: &mut Context<Self>) {
        let folder = dirs::document_dir().or_else(dirs::home_dir);
        let chosen = cx.prompt_for_new_path(&folder.unwrap_or_default(), Some("report.css"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(file))) = chosen.await else {
                return;
            };
            let file = reports::with_ending(file, "css");
            let write = cx.background_spawn(async move { fs::write(&file, LOOK).map(|()| file) });
            let written = write.await;
            let _ = this.update(cx, |this, cx| match written {
                Ok(file) => {
                    this.note = Some(format!("Saved as {}.", file.display()).into());
                    cx.notify();
                }
                Err(error) => this.fail(format!("The style sheet wasn't saved: {error}"), cx),
            });
        })
        .detach();
    }

    // What it shows

    /// How many pages there are, and how many of them are drawn.
    #[cfg(test)]
    pub fn pages_shown(&self) -> (usize, usize) {
        let all = self.preview.as_ref().map_or(0, |preview| preview.pages());
        (all, self.pages.len())
    }

    #[cfg(test)]
    pub fn says(&self, text: &str) -> bool {
        self.report
            .to_web_page(&Choices::default(), "")
            .contains(text)
    }

    #[cfg(test)]
    pub fn error_text(&self) -> Option<SharedString> {
        self.error.clone()
    }

    fn colours(&self, now: Colour, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let border = cx.theme().foreground;
        let named = Colour::NAMED.map(|(name, colour)| {
            let Colour(red, green, blue) = colour;
            let fill = rgb(u32::from_be_bytes([0, red, green, blue]));
            div()
                .id(name)
                .debug_selector(move || format!("report-colour-{name}"))
                .aria_label(name)
                .aria_selected(colour == now)
                .tab_index(0)
                .size(px(26.))
                .p(px(3.))
                .rounded_full()
                .border_2()
                .border_color(border.opacity(if colour == now { 1. } else { 0. }))
                .cursor_pointer()
                .child(
                    div()
                        .size_full()
                        .rounded_full()
                        .bg(fill)
                        // Black would be lost in dark mode.
                        .border_1()
                        .border_color(border.opacity(0.35)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose(|look| look.choices.colour = colour, cx);
                }))
        });
        h_flex().gap_1().children(named)
    }

    fn shown(&self, choices: &Choices, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let picture = self.report.picture.as_ref().map(|_| {
            div().debug_selector(|| "report-picture".into()).child(
                Checkbox::new("report-picture")
                    .small()
                    .label("Model's picture")
                    .checked(choices.picture)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.choose(|look| look.choices.picture = on, cx);
                    })),
            )
        });
        let titles: Vec<String> = self.report.section_titles().map(str::to_owned).collect();
        let sections: Vec<_> = (titles.into_iter())
            .map(|title| {
                let selector = format!("report-section-{title}");
                div()
                    .debug_selector({
                        let selector = selector.clone();
                        move || selector
                    })
                    .child(
                        Checkbox::new(SharedString::from(selector))
                            .small()
                            .label(title.clone())
                            .checked(!choices.left_out.contains(&title))
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                let (on, title) = (*on, title.clone());
                                this.choose(
                                    |look| {
                                        match on {
                                            true => look.choices.left_out.remove(&title),
                                            false => look.choices.left_out.insert(title),
                                        };
                                    },
                                    cx,
                                );
                            })),
                    )
            })
            .collect();
        v_flex().gap_2().children(picture).children(sections)
    }

    fn style(&self, style: Option<&PathBuf>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = style.map(|style| {
            let name = style.file_name().unwrap_or(style.as_os_str());
            name.to_string_lossy().into_owned()
        });
        let is_own = name.is_some();
        v_flex()
            .gap_2()
            .child(form::hint(
                match name {
                    Some(name) => format!("Web pages have the look of {name}."),
                    None => "A web page can have a look of your own, from a style sheet (CSS)."
                        .to_owned(),
                },
                cx,
            ))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("choose-style")
                            .xsmall()
                            .outline()
                            .label("Choose a style sheet…")
                            .on_click(cx.listener(|this, _, _, cx| this.choose_style(cx))),
                    )
                    .when(is_own, |line| {
                        line.child(
                            Button::new("no-style")
                                .xsmall()
                                .outline()
                                .label("Don't use it")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.choose(|look| look.style = None, cx);
                                })),
                        )
                    }),
            )
            .child(
                h_flex().child(
                    Button::new("own-style")
                        .xsmall()
                        .outline()
                        .label("Save one to start from…")
                        .on_click(cx.listener(|this, _, _, cx| this.save_own_style(cx))),
                ),
            )
    }

    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let look = cx.global::<Look>().clone();
        let choices = &look.choices;
        let is_writing = self.writing.is_some();
        let title = |title: &'static str| {
            div()
                .pt_2()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title)
        };
        let button = |id: &'static str, label: &'static str| {
            Button::new(id)
                .small()
                .label(label)
                .debug_selector(move || id.into())
                .disabled(is_writing)
        };
        let sizes = TextSize::ALL.map(|size| Radio::new(size.name()).label(size.name()));
        let papers = Paper::ALL.map(|paper| Radio::new(paper.name()).label(paper.name()));
        let content = v_flex()
            .gap_2()
            .child(
                button("print-report", "Open PDF to print…")
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| this.print(cx))),
            )
            .child(
                button("save-pdf", "Save as PDF…")
                    .outline()
                    .on_click(cx.listener(|this, _, _, cx| this.save(Kind::Pdf, cx))),
            )
            .child(
                button("save-web-page", "Save as web page…")
                    .outline()
                    .on_click(cx.listener(|this, _, _, cx| this.save(Kind::WebPage, cx))),
            )
            .children(self.note.clone().map(|note| form::hint(note, cx)))
            .children(self.error.clone().map(|error| form::conflict(error, cx)))
            .child(title("Colour"))
            .child(self.colours(choices.colour, cx))
            .child(title("Text size"))
            .child(
                RadioGroup::horizontal("report-text")
                    .children(sizes)
                    .selected_index(TextSize::ALL.iter().position(|it| *it == choices.text_size))
                    .on_change(cx.listener(|this, index: &usize, _, cx| {
                        let size = TextSize::ALL[*index];
                        this.choose(|look| look.choices.text_size = size, cx);
                    })),
            )
            .child(title("Paper"))
            .child(
                RadioGroup::horizontal("report-paper")
                    .children(papers)
                    .selected_index(Paper::ALL.iter().position(|it| *it == choices.paper))
                    .on_change(cx.listener(|this, index: &usize, _, cx| {
                        let paper = Paper::ALL[*index];
                        this.choose(|look| look.choices.paper = paper, cx);
                    })),
            )
            .child(title("Show"))
            .child(self.shown(choices, cx))
            .child(title("Web page"))
            .child(self.style(look.style.as_ref(), cx));
        div()
            .w(SIDE_WIDTH)
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .size_full()
                    .p_4()
                    .child(content)
                    .overflow_y_scrollbar(),
            )
    }

    fn paper(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(preview) = &self.preview else {
            return (h_flex().size_full().justify_center())
                .child(Spinner::new())
                .into_any_element();
        };
        let (across, down) = preview.page_size();
        let room = f32::from(window.viewport_size().width - SIDE_WIDTH) - 2. * GAP;
        let width = room.clamp(200., WIDEST_PAGE).floor();
        let height = (width * down / across).round();
        let scale = width / across * window.scale_factor();
        let view = cx.entity();
        uniform_list("report-pages", preview.pages(), move |range, window, cx| {
            view.update(cx, |this, cx| {
                this.draw(range.clone(), scale, window, cx);
                let pages = range.map(|page| {
                    let image = this.pages.get(&page).map(|(_, image)| image.clone());
                    h_flex()
                        .w_full()
                        .h(px(height + GAP))
                        .pt(px(GAP))
                        .justify_center()
                        .child(
                            div()
                                .debug_selector(move || format!("report-page-{page}"))
                                .w(px(width))
                                .h(px(height))
                                .flex_none()
                                // Paper is white in dark mode too.
                                .bg(gpui::white())
                                .shadow_md()
                                .children(image.map(|image| img(image).size_full())),
                        )
                });
                pages.collect::<Vec<_>>()
            })
        })
        .track_scroll(&self.scroll)
        .size_full()
        .into_any_element()
    }
}

/// Of the window.
fn title(report: &Report) -> String {
    match report.title.is_empty() {
        true => "Report".to_owned(),
        false => format!("Report: {}", report.title),
    }
}

impl Render for ReportWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .items_start()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.side(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(cx.theme().muted)
                    .child(self.paper(window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers() {
        let folder = crate::session::tests::own_folder();
        let file = folder.join("new/report.txt");
        assert_eq!(Look::read(&file), Look::default());
        let look = Look {
            choices: Choices {
                paper: Paper::Letter,
                left_out: ["Curves".to_owned()].into(),
                ..Choices::default()
            },
            style: Some("/some folder/own.css".into()),
        };
        look.write(&file).unwrap();
        assert_eq!(Look::read(&file), look);
        fs::remove_dir_all(folder).unwrap();
    }
}
