// SPDX-License-Identifier: GPL-3.0-or-later

//! The window for the radio's log files. It lists those on a card, and also opens
//! any other.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, PathPromptOptions, Render,
    SharedString, Styled, Subscription, Task, Window, div, prelude::*, px, uniform_list,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Root, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState},
    spinner::Spinner,
    v_flex,
};
use tx_workshop_logs::{Log, LogFile, duration_text};

use crate::app::{APP_NAME, open_window, window_with};
use crate::form::{conflict, hint};
use crate::job::megabytes;
use crate::log_view::LogView;
use crate::window_place::{Keeper, Which};
use crate::workspace::sentence;

/// Shows the window, which opens if it isn't there, with the logs of a card.
pub fn open(card: Option<PathBuf>, cx: &mut App) {
    if let Some(window) = window_with::<LogWindow>(cx) {
        // This only fails if the window has just closed.
        let _ = window.update(cx, |root: &mut Root, window, cx| {
            if let Ok(view) = root.view().clone().downcast::<LogWindow>()
                && let Some(card) = card
            {
                view.update(cx, |view, cx| view.show_card(card, cx));
            }
            window.activate_window();
        });
        return;
    }
    let title = format!("{APP_NAME} Logs");
    let opening = open_window(Which::Logs, &title, cx, move |window, cx| {
        LogWindow::new(card, window, cx)
    });
    cx.spawn(async move |_| {
        if let Err(error) = opening.await {
            eprintln!("The window with the logs couldn't be opened: {error:#}");
        }
    })
    .detach();
}

struct OpenLog {
    title: SharedString,
    view: Entity<LogView>,
}

pub struct LogWindow {
    card: Option<PathBuf>,
    /// The logs on the card. `None` until they are read.
    files: Option<Arc<[LogFile]>>,
    /// Those that the person looks for, by their places in `files`.
    found: Arc<[usize]>,
    /// How long each log is, once it was in view. `None` while it isn't known.
    lengths: HashMap<PathBuf, Option<SharedString>>,
    search: Entity<InputState>,
    open: Option<OpenLog>,
    listing: Option<Task<()>>,
    reading: Option<Task<()>>,
    error: Option<SharedString>,
    _searching: Subscription,
    _place: Entity<Keeper>,
}

impl LogWindow {
    pub fn new(card: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> LogWindow {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a model"));
        let searching = cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.find(cx);
            }
        });
        let mut this = LogWindow {
            card: None,
            files: None,
            found: Arc::new([]),
            lengths: HashMap::new(),
            search,
            open: None,
            listing: None,
            reading: None,
            error: None,
            _searching: searching,
            _place: cx.new(|cx| Keeper::new(Which::Logs, window, cx)),
        };
        if let Some(card) = card {
            this.show_card(card, cx);
        }
        this
    }

    /// Reads the list again, as the card can have new logs. A log that is open
    /// stays.
    fn show_card(&mut self, card: PathBuf, cx: &mut Context<Self>) {
        if self.card.as_ref() != Some(&card) {
            self.files = None;
            self.found = Arc::new([]);
            self.open = None;
            self.reading = None;
        }
        self.lengths.clear();
        self.error = None;
        self.card = Some(card.clone());
        let work = cx.background_spawn(async move { LogFile::list(&card) });
        self.listing = Some(cx.spawn(async move |this, cx| {
            let files = work.await;
            let _ = this.update(cx, |this, cx| {
                this.listing = None;
                match files {
                    Ok(files) => this.files = Some(files.into()),
                    Err(error) => this.error = Some(sentence(&error)),
                }
                this.find(cx);
            });
        }));
        cx.notify();
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let wanted = self.search.read(cx).value().trim().to_lowercase();
        let files = self.files.iter().flat_map(|files| files.iter()).enumerate();
        let found = files.filter(|(_, file)| file.model.to_lowercase().contains(&wanted));
        self.found = found.map(|(index, _)| index).collect();
        cx.notify();
    }

    /// Looks up how long logs are that came into view. Reading all of them could
    /// take long, for example if they are on a slow card.
    fn look_up(&mut self, files: &[LogFile], cx: &mut Context<Self>) {
        for file in files {
            if self.lengths.contains_key(&file.path) {
                continue;
            }
            self.lengths.insert(file.path.clone(), None);
            let (file, path) = (file.clone(), file.path.clone());
            let work = cx.background_spawn(async move {
                let times = file.times().ok()??;
                let length = times.last.duration_since(times.first);
                Some(duration_text(length.as_secs_f64(), false))
            });
            cx.spawn(async move |this, cx| {
                let length = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.lengths.insert(path, length.map(Into::into));
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub fn read(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let known = self.files.iter().flat_map(|files| files.iter());
        let known = known.clone().find(|file| file.path == path);
        let title = match known {
            Some(file) => [file.model.clone(), when(file)].join("  "),
            None => name_of(&path),
        };
        let work = cx.background_spawn(async move { Log::open(&path) });
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let log = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading = None;
                match log {
                    Ok(log) => {
                        this.open = Some(OpenLog {
                            title: title.into(),
                            view: cx.new(|cx| LogView::new(Arc::new(log), window, cx)),
                        });
                    }
                    Err(error) => {
                        this.error = Some(format!("{title}: {}", sentence(&error)).into());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(mut files))) => {
                    if let Some(file) = files.pop() {
                        this.read(file, window, cx);
                    }
                }
                Ok(Err(error)) => {
                    let error = format!("Couldn't show the file picker: {error}");
                    this.error = Some(error.into());
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    // What it shows

    fn top(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let button = Button::new("open-log")
            .small()
            .outline()
            .label("Open a log file…")
            .debug_selector(|| "open-log".into())
            .disabled(self.reading.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx)));
        let line = h_flex()
            .flex_none()
            .gap_3()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border);
        let line = match &self.open {
            Some(open) => line
                .child(
                    Button::new("back-to-logs")
                        .small()
                        .ghost()
                        .icon(IconName::ArrowLeft)
                        .label("All logs")
                        .debug_selector(|| "back-to-logs".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(open.title.clone()),
                ),
            None if self.files.is_some() => line
                .child(
                    div()
                        .w(px(240.))
                        .child(Input::new(&self.search).small().aria_label("Find a model")),
                )
                .child(hint(self.count(), cx).flex_1()),
            None => line.child(div().flex_1()),
        };
        line.children(self.reading.is_some().then(|| Spinner::new().small()))
            .child(button)
    }

    fn count(&self) -> String {
        let all = self.files.as_ref().map_or(0, |files| files.len());
        match (self.found.len(), all) {
            (found, all) if found < all => format!("{found} of {all} logs"),
            (_, 1) => "1 log".into(),
            (_, all) => format!("{all} logs"),
        }
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let explain = |text: &'static str| {
            v_flex()
                .size_full()
                .justify_center()
                .items_center()
                .child(div().w(px(420.)).max_w_full().child(text))
                .into_any_element()
        };
        if self.listing.is_some() && self.files.is_none() {
            return (h_flex().size_full().justify_center())
                .child(Spinner::new())
                .into_any_element();
        }
        let Some(files) = self.files.clone() else {
            return explain(
                "The radio writes a log file while its special function SD Logs is on. Open one \
                 here to see its values on graphs. If you open a card first, this shows a list of \
                 the logs on it.",
            );
        };
        if files.is_empty() {
            return explain(
                "There are no logs on this card. The radio writes them to its folder LOGS while \
                 the special function SD Logs is on.",
            );
        }
        if self.found.is_empty() {
            return explain("No log is from a model with such a name.");
        }
        let view = cx.entity();
        let found = self.found.clone();
        let rows = uniform_list("logs", found.len(), move |range, _, cx| {
            view.update(cx, |this, cx| {
                let shown: Vec<LogFile> = (found[range.clone()].iter())
                    .map(|index| files[*index].clone())
                    .collect();
                this.look_up(&shown, cx);
                let rows = shown.into_iter().zip(range);
                rows.map(|(file, index)| this.row(index, file, cx))
                    .collect::<Vec<_>>()
            })
        });
        let head = |width: f32, name: &'static str| div().w(px(width)).flex_none().child(name);
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .gap_4()
                    .px_4()
                    .py_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(div().flex_1().child("Model"))
                    .child(head(WHEN, "Started"))
                    .child(head(LENGTH, "Length"))
                    .child(head(SIZE, "Size")),
            )
            .child(rows.flex_1().min_h_0())
            .into_any_element()
    }

    fn row(&self, index: usize, file: LogFile, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let length = self.lengths.get(&file.path).cloned().flatten();
        let cell = |width: f32| div().w(px(width)).flex_none();
        let (when, size) = (when(&file), megabytes(file.bytes));
        let name = SharedString::from(file.model.clone());
        let hover = cx.theme().accent;
        h_flex()
            .id(("log", index))
            .debug_selector(move || format!("log-{index}"))
            .aria_label(format!("{name}, {when}"))
            .tab_index(0)
            .h(px(32.))
            .w_full()
            .px_4()
            .gap_4()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(cell(WHEN).child(when))
            .child(cell(LENGTH).children(length))
            .child(cell(SIZE).child(size))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.read(file.path.clone(), window, cx);
            }))
    }

    #[cfg(test)]
    pub fn open_view(&self) -> Option<Entity<LogView>> {
        self.open.as_ref().map(|open| open.view.clone())
    }
}

const WHEN: f32 = 160.;
const LENGTH: f32 = 80.;
const SIZE: f32 = 80.;

/// By the radio's clock.
fn when(file: &LogFile) -> String {
    let date = file.date.map(|date| date.to_string());
    let time = file.time.map(|time| time.strftime("%H:%M:%S").to_string());
    let parts: Vec<String> = date.into_iter().chain(time).collect();
    parts.join(" ")
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl Render for LogWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self.error.clone().map(|error| {
            div()
                .flex_none()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(conflict(error, cx))
        });
        let content = match &self.open {
            Some(open) => open.view.clone().into_any_element(),
            None => self.list(cx),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.top(cx))
            .children(error)
            .child(div().flex_1().min_h_0().w_full().child(content))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext};
    use gpui::{VisualTestContext, point, size};

    use super::*;
    use crate::log_view::{Paint, tests::made_up_log};
    use crate::session::Places;

    fn click(what: &'static str, cx: &mut VisualTestContext) {
        let place = cx.debug_bounds(what).expect(what).center();
        cx.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn lists_logs_and_shows_one(cx: &mut TestAppContext) {
        let folder = crate::session::tests::own_folder();
        cx.update(|cx| {
            cx.set_global(Places::in_folder(&folder));
            crate::app::set_up(cx);
        });
        let logs = folder.join("card/LOGS");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("Wing-2026-12-27-100000.csv"), made_up_log()).unwrap();
        fs::write(logs.join("Glider-2026-12-26-100000.csv"), "no log").unwrap();
        let mut shown = None;
        let card = folder.join("card");
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| LogWindow::new(Some(card), window, cx));
            shown = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = shown.unwrap();
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.run_until_parked();

        // The newest is first. The other isn't a log, whatever its name says.
        click("log-1", cx);
        view.read_with(cx, |view, _| {
            assert!(view.error.as_ref().unwrap().starts_with("Glider"));
            assert!(view.open.is_none());
            let mut lengths: Vec<_> = view.lengths.values().flatten().cloned().collect();
            assert_eq!(lengths.pop().as_deref(), Some("30:49"));
        });
        let search = view.read_with(cx, |view, _| view.search.clone());
        search.update_in(cx, |search, window, cx| {
            search.set_value("wing", window, cx);
        });
        view.update(cx, |view, cx| view.find(cx));
        assert_eq!(view.read_with(cx, |view, _| view.count()), "1 of 2 logs");
        cx.run_until_parked();
        click("log-0", cx);

        let log = view.read_with(cx, |view, _| view.open_view()).unwrap();
        let state = |cx: &mut VisualTestContext| log.read_with(cx, |log, _| log.state());
        assert_eq!(state(cx), (0, 0, 0., 99., 2));
        cx.simulate_keystrokes("right right left");
        assert_eq!(state(cx).1, 1);

        // The mouse shows the values where it is, and chooses a range.
        let graph = cx.debug_bounds("log-graph-0").unwrap();
        let at = |part: f32| graph.origin + point(graph.size.width * part, px(20.));
        cx.simulate_mouse_move(at(0.5), None, Modifiers::none());
        assert_eq!(state(cx).1, 49);
        cx.simulate_mouse_down(at(0.25), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(0.75), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at(0.75), MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        let (_, _, from, to, _) = state(cx);
        assert!(
            (from - 24.75).abs() < 0.2 && (to - 74.25).abs() < 0.2,
            "{from} {to}"
        );
        // A click alone changes nothing.
        cx.simulate_click(at(0.5), Modifiers::none());
        assert_eq!(state(cx).2, from);
        cx.simulate_event(ScrollEvent {
            position: at(0.5),
            delta: ScrollDelta::Pixels(point(px(0.), px(100.))),
            ..Default::default()
        });
        assert!(state(cx).3 - state(cx).2 < to - from);
        click("log-whole", cx);
        assert_eq!((state(cx).2, state(cx).3), (0., 99.));

        // All lines are in one graph, until the person splits them.
        assert!(cx.debug_bounds("log-graph-1").is_none());
        click("log-split", cx);
        assert!(cx.debug_bounds("log-graph-1").is_some());
        let left = |cx: &mut VisualTestContext| cx.debug_bounds("log-graph-0").unwrap().left();
        let with_axes = left(cx);
        click("log-axes", cx);
        cx.run_until_parked();
        assert_eq!(left(cx), with_axes, "the flight mode's name is still there");
        click("log-axes", cx);
        click("log-split", cx);
        assert!(left(cx) > with_axes);

        // A colour can be chosen, also for the next log.
        assert!(cx.debug_bounds("log-colour-1").is_some());
        log.update(cx, |log, cx| log.choose_colour(1, 0x12_3456, cx));
        cx.run_until_parked();
        let paints = log.read_with(cx, |log, _| log.paints());
        assert_eq!(paints[1], Paint::Chosen(0x12_3456));
        let kept = fs::read_to_string(folder.join("logs.txt")).unwrap();
        assert!(kept.starts_with("123456 "), "{kept}");
        click("log-own-colours", cx);
        assert_eq!(fs::read_to_string(folder.join("logs.txt")).unwrap(), "");

        click("log-highest-1", cx);
        assert_eq!(state(cx).1, 19);
        click("log-part-1", cx);
        assert_eq!(state(cx), (1, 100, 0., 49., 2));
        click("back-to-logs", cx);
        assert!(view.read_with(cx, |view, _| view.open.is_none()));
        fs::remove_dir_all(folder).unwrap();
    }
}
