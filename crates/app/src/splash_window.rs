// SPDX-License-Identifier: GPL-3.0-or-later

//! The window to change the splash screen of a radio without colour. The picture
//! is a part of the firmware, so it needs a firmware file and no card.

mod text_tool;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, Context, Entity, FocusHandle, Focusable, HitboxBehavior, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    PathPromptOptions, Pixels, Point, PromptButton, PromptLevel, Render, RenderImage, SharedString,
    Styled, Subscription, Task, Window, canvas, div, img, prelude::*, px, rgb,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    radio::{Radio, RadioGroup},
    scroll::ScrollableElement,
    slider::{Slider, SliderEvent, SliderState},
    spinner::Spinner,
    v_flex,
};
use tx_workshop_firmware::Firmware;
use tx_workshop_splash::{
    Background, CannotStore, Conversion, Editor, Fit, Format, Look, Original, Picture, Position,
    Shape, Text, Tool,
};

use self::text_tool::Writing;
use crate::app::{APP_NAME, Redo, Save, Undo, in_main_window, open_window, window_with};
use crate::card_picture::for_screen;
use crate::firmware_window;
use crate::form::{conflict, hint, labelled};
use crate::reports;
use crate::splash_files::{Found, Opened, find_picture, write_file};
use crate::window_place::{Keeper, Which};
use crate::workspace::{Command, sentence};
use crate::zoom;

const SIDE_WIDTH: Pixels = px(272.);
/// Around the picture.
const GAP: f32 = 24.;
/// What is below the picture needs this much.
const FOOT: f32 = 72.;
/// Smaller dots, in dots of the screen, have no lines between them.
const SMALLEST_WITH_GRID: u32 = 5;
const MOST_WIDTH: u8 = 3;

/// Shows the window, which opens if it isn't there.
pub fn open(cx: &mut App) {
    open_with(None, cx);
}

/// Shows the window with this firmware. `path` is as for [`Opened::new`].
pub fn open_firmware(firmware: Firmware, path: PathBuf, cx: &mut App) {
    open_with(Some(Box::new((firmware, path))), cx);
}

fn open_with(firmware: Option<Box<(Firmware, PathBuf)>>, cx: &mut App) {
    if let Some(window) = window_with::<SplashWindow>(cx) {
        // This only fails if the window has just closed.
        let _ = window.update(cx, |root, window, cx| {
            window.activate_window();
            if let (Some(firmware), Ok(view)) =
                (firmware, root.view().clone().downcast::<SplashWindow>())
            {
                view.update(cx, |view, cx| {
                    let then = Then::Show(firmware.clone());
                    // Not while a file is being saved.
                    if view.job.is_none() && view.may_lose(then, window, cx) {
                        view.show_firmware(*firmware, cx);
                    }
                });
            }
        });
        return;
    }
    let title = format!("{APP_NAME} Splash screen");
    let opening = open_window(Which::Splash, &title, cx, move |window, cx| {
        let mut view = SplashWindow::new(window, cx);
        if let Some(firmware) = firmware {
            view.show_firmware(*firmware, cx);
        }
        view
    });
    cx.spawn(async move |_| {
        if let Err(error) = opening.await {
            eprintln!("The window for the splash screen couldn't be opened: {error:#}");
        }
    })
    .detach();
}

/// Whether there is a picture that isn't saved. Then its window asks what to do,
/// and quits if the person doesn't want to keep it.
pub fn asks_before_quitting(cx: &mut App) -> bool {
    let Some(window) = window_with::<SplashWindow>(cx) else {
        return false;
    };
    let asks = window.update(cx, |root, window, cx| {
        let Ok(view) = root.view().clone().downcast::<SplashWindow>() else {
            return false;
        };
        view.update(cx, |view, cx| {
            let asks = !view.may_lose(Then::Quit, window, cx);
            if asks {
                window.activate_window();
            }
            asks
        })
    });
    asks.unwrap_or(false)
}

/// What the person wants to do that loses the picture.
enum Then {
    Close,
    Quit,
    ChooseFirmware,
    Show(Box<(Firmware, PathBuf)>),
}

struct Open {
    opened: Opened,
    editor: Editor,
    /// As it is in a file.
    kept: Picture,
}

/// Another picture on its way to the radio's screen.
struct Fitting {
    original: Box<Original>,
    conversion: Conversion,
    picture: Picture,
    darkness: Entity<SliderState>,
    _change: Subscription,
}

/// What the mouse moves, from the dot where its button was pressed. The way counts
/// from there, because what stops at an edge would otherwise lose the mouse.
#[derive(Clone, Copy)]
enum Moving {
    Text {
        from: (i32, i32),
        place: (i32, i32),
    },
    Fitted {
        from: (i32, i32),
        conversion: Conversion,
    },
}

/// What the picture on the screen was made for.
struct Drawn {
    picture: Picture,
    dot: u32,
    image: Option<Arc<RenderImage>>,
    problem: Option<CannotStore>,
}

pub struct SplashWindow {
    open: Option<Open>,
    fitting: Option<Fitting>,
    tool: Tool,
    writing: Option<Writing>,
    /// The settings for the next text.
    last_text: Text,
    /// The button that draws or moves something now.
    drawing: Option<MouseButton>,
    moving: Option<Moving>,
    drawn: Option<Drawn>,
    /// Reads or writes a file.
    job: Option<Task<()>>,
    note: Option<SharedString>,
    /// The new firmware that the note is about.
    saved: Option<PathBuf>,
    error: Option<SharedString>,
    focus: FocusHandle,
    _place: Entity<Keeper>,
}

impl SplashWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> SplashWindow {
        let focus = cx.focus_handle();
        // For the shortcuts to undo and save.
        focus.focus(window, cx);
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_lose(Then::Close, window, cx))
                .unwrap_or(true)
        });
        SplashWindow {
            open: None,
            fitting: None,
            tool: Tool {
                shape: Shape::Pencil,
                shade: 1,
                width: 1,
            },
            writing: None,
            last_text: Text {
                words: String::new(),
                height: 10,
                is_bold: false,
                shade: 1,
                has_edge: false,
            },
            drawing: None,
            moving: None,
            drawn: None,
            job: None,
            note: None,
            saved: None,
            error: None,
            focus,
            _place: cx.new(|cx| Keeper::new(Which::Splash, window, cx)),
        }
    }

    // Files

    #[cfg(test)]
    pub fn has_picture(&self) -> bool {
        self.open.is_some()
    }

    fn has_unsaved(&self) -> bool {
        let is_other = |open: &Open| *open.editor.picture() != open.kept;
        self.open.as_ref().is_some_and(is_other)
    }

    /// Asks first if the picture isn't saved, and does `then` after that.
    fn may_lose(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if window.has_active_prompt() {
            return false;
        }
        if !self.has_unsaved() {
            return true;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Lose the changes to the splash screen?",
            Some("They aren't in a file yet. To keep them, save the firmware or the picture."),
            &[
                PromptButton::new("Lose them"),
                PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                match then {
                    // The changes stay until there is another file.
                    Then::ChooseFirmware => return this.ask_for_firmware(cx),
                    Then::Show(firmware) => return this.show_firmware(*firmware, cx),
                    Then::Close => window.remove_window(),
                    Then::Quit => in_main_window(cx, |main, window, cx| {
                        main.command(Command::Quit, window, cx);
                    }),
                }
                if let Some(open) = &mut this.open {
                    open.kept = open.editor.picture().clone();
                }
            });
        })
        .detach();
        false
    }

    fn choose_firmware(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_lose(Then::ChooseFirmware, window, cx) {
            self.ask_for_firmware(cx);
        }
    }

    fn ask_for_firmware(&mut self, cx: &mut Context<Self>) {
        self.ask_for_file("Open", Self::read_firmware, cx);
    }

    /// `then` gets the file that the person chooses.
    fn ask_for_file(
        &mut self,
        button: &'static str,
        then: fn(&mut Self, PathBuf, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(button.into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(mut files))) => {
                    if let Some(file) = files.pop() {
                        then(this, file, cx);
                    }
                }
                Ok(Err(error)) => {
                    this.end_job(Err(format!("Couldn't show the file picker: {error}")), cx);
                }
                _ => {}
            });
        })
        .detach();
    }

    /// Does `work` in the background, and `then` gives what to say about it.
    fn start_job<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) -> Result<Option<String>, String> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.note = None;
        self.saved = None;
        self.error = None;
        let work = cx.background_spawn(async move { work() });
        self.job = Some(cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                let said = then(this, done, cx);
                this.end_job(said, cx);
            });
        }));
        cx.notify();
    }

    fn end_job(&mut self, said: Result<Option<String>, String>, cx: &mut Context<Self>) {
        self.job = None;
        match said {
            Ok(note) => self.note = note.map(Into::into),
            Err(error) => self.error = Some(sentence(&error)),
        }
        cx.notify();
    }

    pub fn read_firmware(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_with(move || Opened::read(path), cx);
    }

    fn show_firmware(&mut self, (firmware, path): (Firmware, PathBuf), cx: &mut Context<Self>) {
        self.open_with(move || Opened::new(firmware, path), cx);
    }

    fn open_with(
        &mut self,
        read_it: impl FnOnce() -> Result<(Opened, Picture), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let read =
            |this: &mut Self, read: Result<(Opened, Picture), String>, _: &mut Context<Self>| {
                let (opened, picture) =
                    read.map_err(|error| format!("This file can't be used: {error}"))?;
                this.tool.shade = picture.format().black;
                this.drawing = None;
                this.moving = None;
                this.writing = None;
                this.fitting = None;
                this.open = Some(Open {
                    opened,
                    kept: picture.clone(),
                    editor: Editor::new(picture),
                });
                Ok(None)
            };
        self.start_job(read_it, read, cx);
    }

    pub fn read_picture(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let format = open.editor.format();
        let work = move || {
            let found = find_picture(&path, format)?;
            Ok(match found {
                Found::Fits(picture) => (picture, None),
                Found::Other(original, conversion) => {
                    let picture = original.convert(format, conversion);
                    (picture, Some((original, conversion)))
                }
            })
        };
        type Read = Result<(Picture, Option<(Box<Original>, Conversion)>), String>;
        let read = |this: &mut Self, read: Read, cx: &mut Context<Self>| {
            let (picture, other) =
                read.map_err(|error| format!("This picture can't be used: {error}"))?;
            match other {
                None => {
                    this.change(|now| *now = picture, cx);
                    Ok(Some(
                        "It has the right size, so it was used as it is.".into(),
                    ))
                }
                Some((original, conversion)) => {
                    this.fit(original, conversion, picture, cx);
                    Ok(None)
                }
            }
        };
        self.start_job(work, read, cx);
    }

    /// Shows how another picture would be on the radio, with ways to change that.
    fn fit(
        &mut self,
        original: Box<Original>,
        conversion: Conversion,
        picture: Picture,
        cx: &mut Context<Self>,
    ) {
        self.finish_text(cx);
        self.stop_drawing(cx);
        let darkness = cx.new(|_| {
            let slider = SliderState::new().min(-100.).max(100.).step(5.);
            slider.default_value(f32::from(conversion.darkness))
        });
        let change = cx.subscribe(&darkness, |this, _, event, cx| {
            let (SliderEvent::Change(to) | SliderEvent::Release(to)) = event;
            let to = to.end().round() as i8;
            this.convert(|conversion| conversion.darkness = to, cx);
        });
        self.fitting = Some(Fitting {
            original,
            conversion,
            picture,
            darkness,
            _change: change,
        });
    }

    fn convert(&mut self, change: impl FnOnce(&mut Conversion), cx: &mut Context<Self>) {
        let (Some(open), Some(fitting)) = (&self.open, &mut self.fitting) else {
            return;
        };
        let before = fitting.conversion;
        change(&mut fitting.conversion);
        if fitting.conversion != before {
            let format = open.editor.format();
            fitting.picture = fitting.original.convert(format, fitting.conversion);
            cx.notify();
        }
    }

    fn use_fitted(&mut self, cx: &mut Context<Self>) {
        if let Some(fitting) = self.fitting.take() {
            self.change(|picture| *picture = fitting.picture, cx);
        }
    }

    /// Asks for a name for a new file, next to the firmware.
    fn ask_for_name(
        &mut self,
        ending: &'static str,
        then: fn(&mut Self, PathBuf, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &self.open else { return };
        let folder = open.opened.path.parent().unwrap_or(&open.opened.path);
        let name = open.opened.new_name(ending);
        let chosen = cx.prompt_for_new_path(folder, Some(&name));
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(path))) => then(this, reports::with_ending(path, ending), cx),
                Ok(Err(error)) => {
                    this.end_job(Err(format!("Couldn't ask for a place: {error}")), cx);
                }
                _ => {}
            });
        })
        .detach();
    }

    fn can_save(&self) -> bool {
        self.open.is_some() && self.fitting.is_none() && self.job.is_none()
    }

    fn save_firmware(&mut self, cx: &mut Context<Self>) {
        self.finish_text(cx);
        let picture = self.open.as_ref().map(|open| open.editor.picture());
        let fits = picture.is_some_and(|picture| picture.check().is_ok());
        if let Some(open) = self.open.as_ref().filter(|_| fits && self.can_save()) {
            self.ask_for_name(open.opened.ending(), Self::write_firmware, cx);
        }
    }

    fn write_firmware(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let picture = open.editor.picture().clone();
        let new = open.opened.with_picture(&picture, path);
        let done = |this: &mut Self, written: Result<PathBuf, String>, _: &mut Context<Self>| {
            let file = written.map_err(|error| format!("The firmware wasn't saved: {error}"))?;
            this.keep(picture);
            this.saved = Some(file.clone());
            Ok(Some(format!(
                "Saved as {}. To put it on the radio, connect the radio, or copy the file to the \
                 FIRMWARE folder of its SD card and choose it in the menu of its bootloader.",
                file.display()
            )))
        };
        self.start_job(move || new.write(), done, cx);
    }

    fn save_picture(&mut self, cx: &mut Context<Self>) {
        self.finish_text(cx);
        if self.can_save() {
            self.ask_for_name("png", Self::write_picture, cx);
        }
    }

    fn write_picture(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let picture = open.editor.picture().clone();
        let bytes = picture.to_png();
        let work = move || {
            let written = write_file(&path, &bytes);
            written.map(|()| path).map_err(|error| error.to_string())
        };
        let done = |this: &mut Self, written: Result<PathBuf, String>, _: &mut Context<Self>| {
            let file = written.map_err(|error| format!("The picture wasn't saved: {error}"))?;
            this.keep(picture);
            Ok(Some(format!("Saved as {}.", file.display())))
        };
        self.start_job(work, done, cx);
    }

    fn keep(&mut self, picture: Picture) {
        if let Some(open) = &mut self.open {
            open.kept = picture;
        }
    }

    // Drawing

    fn edit(&mut self, edit: impl FnOnce(&mut Editor), cx: &mut Context<Self>) {
        // Another picture is on the screen, so the person wouldn't see it.
        if let Some(open) = self.open.as_mut().filter(|_| self.fitting.is_none()) {
            edit(&mut open.editor);
            self.note = None;
            self.saved = None;
            cx.notify();
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Picture), cx: &mut Context<Self>) {
        self.finish_text(cx);
        self.drawing = None;
        self.edit(|editor| editor.change(change), cx);
    }

    pub fn invert(&mut self, cx: &mut Context<Self>) {
        self.change(Picture::invert, cx);
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.cancel_text(cx) {
            return;
        }
        self.drawing = None;
        self.edit(Editor::undo, cx);
    }

    fn redo(&mut self, cx: &mut Context<Self>) {
        self.edit(Editor::redo, cx);
    }

    fn press(&mut self, button: MouseButton, (x, y): (i32, i32), cx: &mut Context<Self>) {
        if self.drawing.is_some() {
            return;
        }
        let moving = match (&self.fitting, &self.writing) {
            (Some(fitting), _) => Some(Moving::Fitted {
                from: (x, y),
                conversion: fitting.conversion,
            }),
            (None, Some(writing)) => Some(Moving::Text {
                from: (x, y),
                place: writing.place,
            }),
            (None, None) => None,
        };
        if moving.is_some() {
            if button == MouseButton::Left {
                self.drawing = Some(button);
                self.moving = moving;
            }
            return;
        }
        let mut tool = self.tool;
        if button == MouseButton::Right {
            tool.shade = 0;
        }
        self.drawing = Some(button);
        self.edit(|editor| editor.press(tool, x, y), cx);
    }

    fn drag(&mut self, (x, y): (i32, i32), cx: &mut Context<Self>) {
        match self.moving {
            Some(Moving::Text { from, place }) => {
                self.move_text((place.0 + x - from.0, place.1 + y - from.1), cx);
            }
            Some(Moving::Fitted { from, conversion }) => {
                self.move_fitted(conversion, (x - from.0, y - from.1), cx);
            }
            None => self.edit(|editor| editor.drag(x, y), cx),
        }
    }

    /// Moves another picture from where `before` has it.
    fn move_fitted(
        &mut self,
        before: Conversion,
        (right, down): (i32, i32),
        cx: &mut Context<Self>,
    ) {
        let (Some(open), Some(fitting)) = (&self.open, &self.fitting) else {
            return;
        };
        let format = open.editor.format();
        let position = fitting.original.moved(format, before, right, down);
        self.convert(|conversion| conversion.position = position, cx);
    }

    /// Escape takes a text back, and the arrows move what can be moved. The fields
    /// and sliders have their own use for the arrows.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.modifiers.modified() {
            return;
        }
        if keys.key == "escape" && self.cancel_text(cx) {
            self.focus.focus(window, cx);
            return cx.stop_propagation();
        }
        let way = match &keys.key[..] {
            "left" => (-1, 0),
            "right" => (1, 0),
            "up" => (0, -1),
            "down" => (0, 1),
            _ => return,
        };
        if let Some(fitting) = self
            .fitting
            .as_ref()
            .filter(|_| self.focus.is_focused(window))
        {
            self.move_fitted(fitting.conversion, way, cx);
            cx.stop_propagation();
        }
    }

    fn stop_drawing(&mut self, cx: &mut Context<Self>) {
        self.drawing = None;
        // What was moved can still be changed.
        if self.moving.take().is_some() {
            return;
        }
        self.edit(Editor::release, cx);
    }

    // What it shows

    /// Makes the image again if the picture or its size is another one.
    fn draw(&mut self, dot: u32, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let picture = match &self.fitting {
            Some(fitting) => &fitting.picture,
            None => open.editor.picture(),
        };
        let is_same = |drawn: &Drawn| drawn.dot == dot && drawn.picture == *picture;
        if self.drawn.as_ref().is_some_and(is_same) {
            return;
        }
        let Format { width, height, .. } = picture.format();
        let line = if dot >= SMALLEST_WITH_GRID { line } else { 0 };
        let dots = with_grid(&picture.to_rgba(), width, dot, line);
        let new = Drawn {
            image: for_screen(width * dot, height * dot, dots),
            problem: picture.check().err(),
            picture: picture.clone(),
            dot,
        };
        if let Some(old) = self.drawn.replace(new).and_then(|old| old.image) {
            cx.drop_image(old, Some(window));
        }
    }

    /// Follows the mouse from a press on the picture until the release, also
    /// outside it. `dot` is the size of one.
    fn drawing_area(&self, dot: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseDownEvent, phase, window, cx| {
                        let draws = matches!(event.button, MouseButton::Left | MouseButton::Right);
                        if phase.bubble() && draws && hitbox.is_hovered(window) {
                            let at = dot_at(event.position, bounds, dot);
                            this.update(cx, |this, cx| {
                                match &this.writing {
                                    // For more words after moving them.
                                    Some(writing) => {
                                        writing.words.focus_handle(cx).focus(window, cx);
                                    }
                                    None => this.focus.focus(window, cx),
                                }
                                window.prevent_default();
                                this.press(event.button, at, cx);
                            });
                        }
                    }
                });
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        let Some(button) = this.read(cx).drawing.filter(|_| phase.capture()) else {
                            return;
                        };
                        this.update(cx, |this, cx| {
                            // The release can happen outside the window.
                            if event.pressed_button == Some(button) {
                                this.drag(dot_at(event.position, bounds, dot), cx);
                            } else {
                                this.stop_drawing(cx);
                            }
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && this.read(cx).drawing == Some(event.button) {
                        this.update(cx, |this, cx| this.stop_drawing(cx));
                    }
                });
            },
        )
        // Without a place, it would come after what its parent already shows.
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn picture(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = &self.open else {
            return self.start(cx).into_any_element();
        };
        let format = open.editor.format();
        let Format { width, height, .. } = format;
        let (room, scale) = (window.viewport_size(), window.scale_factor());
        let across = f32::from(room.width - SIDE_WIDTH) - 2. * GAP;
        let down = f32::from(room.height) - 2. * GAP - FOOT;
        let dot = (across / width as f32).min(down / height as f32) * scale;
        // All dots have the same size.
        let dot = dot.floor().clamp(1., 32.) as u32;
        self.draw(dot, scale.round().max(1.) as u32, window, cx);
        let drawn = self.drawn.as_ref();
        let image = drawn.and_then(|drawn| drawn.image.clone());
        let problem = drawn.and_then(|drawn| drawn.problem);
        let size = |dots: u32| px((dots * dot) as f32 / scale);
        // Whether something can be moved here, and otherwise drawn.
        let moves = match &self.fitting {
            Some(fitting) => {
                let (across, down) = fitting.original.can_move(format, fitting.conversion);
                Some(across || down)
            }
            None => self.writing.as_ref().map(|_| true),
        };
        let about = match (&self.fitting, moves) {
            (Some(_), Some(true)) => {
                "This is how it will look. Drag the picture to move it, change it on the left, \
                 and then use it."
            }
            (Some(_), _) => "This is how it will look. Change it on the left, then use it.",
            (None, Some(_)) => "Type on the left, and drag the text to move it.",
            (None, None) => "The left button draws, and the right button draws white.",
        };
        v_flex()
            .size_full()
            .justify_center()
            .items_center()
            .gap_3()
            .child(
                div()
                    .debug_selector(|| "splash-picture".into())
                    .relative()
                    .flex_none()
                    .w(size(width))
                    .h(size(height))
                    .shadow_md()
                    .children(image.map(|image| img(image).size_full()))
                    .map(|place| match moves {
                        None => place.cursor_crosshair(),
                        Some(true) if self.moving.is_some() => place.cursor_grabbing(),
                        Some(true) => place.cursor_grab(),
                        Some(false) => place,
                    })
                    .child(self.drawing_area(dot as f32 / scale, cx)),
            )
            .child(
                div()
                    .w(size(width).max(px(320.)))
                    .min_h(px(FOOT - 12.))
                    .child(match problem {
                        Some(problem) => conflict(sentence(&problem), cx)
                            .debug_selector(|| "splash-problem".into()),
                        None => hint(about, cx),
                    }),
            )
            .into_any_element()
    }

    /// In the place of the picture until there is one.
    fn start(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex().size_full().justify_center().items_center().child(
            v_flex()
                .w(px(400.))
                .max_w_full()
                .gap_3()
                .child(
                    "Radios without a colour screen show a picture when they start. It is a \
                         part of their firmware, so open a firmware file for your radio to \
                         change it.",
                )
                .child(hint(
                    "A file from a download is best. The file that you open stays as it is: \
                         the new picture goes into a new file.",
                    cx,
                ))
                .child(h_flex().child(self.open_button("open-firmware-first", cx).primary())),
        )
    }

    fn open_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .small()
            .label("Open a firmware file…")
            .debug_selector(move || id.into())
            .disabled(self.job.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.choose_firmware(window, cx)))
    }

    fn shades(&self, format: Format, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let border = cx.theme().foreground;
        // From black to white, and with greys in two rows.
        let shades: Vec<u8> = (0..=format.black).rev().collect();
        let rows: Vec<_> = (shades.chunks(8))
            .map(|row| {
                h_flex().gap_1().children(row.iter().map(|shade| {
                    let shade = *shade;
                    let light = 255 - u32::from(shade) * 255 / u32::from(format.black);
                    let name: SharedString = match shade {
                        0 => "White".into(),
                        _ if shade == format.black => "Black".into(),
                        _ => format!("Grey {shade}").into(),
                    };
                    let is_chosen = self.tool.shade == shade;
                    div()
                        .id(name.clone())
                        .debug_selector(move || format!("shade-{shade}"))
                        .aria_label(name)
                        .aria_selected(is_chosen)
                        .tab_index(0)
                        .size(px(26.))
                        .p(px(3.))
                        .rounded_full()
                        .border_2()
                        .border_color(border.opacity(if is_chosen { 1. } else { 0. }))
                        .cursor_pointer()
                        .child(
                            div()
                                .size_full()
                                .rounded_full()
                                .bg(rgb(light * 0x01_0101))
                                .border_1()
                                .border_color(border.opacity(0.35)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tool.shade = shade;
                            this.change_text(|text| text.shade = shade, cx);
                            cx.notify();
                        }))
                }))
            })
            .collect();
        v_flex().gap_1().children(rows)
    }

    fn tools(&self, open: &Open, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let format = open.editor.format();
        let has_width = !matches!(self.tool.shape, Shape::Box | Shape::Fill);
        let shapes = Shape::ALL.map(|shape| {
            let name = shape_name(shape);
            Button::new(name)
                .small()
                .outline()
                .label(name)
                .debug_selector(move || format!("shape-{name}"))
                .selected(self.writing.is_none() && self.tool.shape == shape)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.finish_text(cx);
                    this.tool.shape = shape;
                    cx.notify();
                }))
        });
        let write = Button::new("Text")
            .small()
            .outline()
            .label("Text")
            .debug_selector(|| "shape-Text".into())
            .selected(self.writing.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.start_text(window, cx)));
        let widths =
            (1..=MOST_WIDTH).map(|width| Radio::new(usize::from(width)).label(dots(width)));
        let width = RadioGroup::horizontal("splash-width")
            .children(widths)
            .selected_index(Some(usize::from(self.tool.width - 1)))
            .disabled(!has_width)
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                this.tool.width = *index as u8 + 1;
                cx.notify();
            }));
        let move_what = match self.writing {
            Some(_) => "Move the text",
            None => "Move everything",
        };
        let moves = [
            ("Left", IconName::ArrowLeft, (-1, 0)),
            ("Right", IconName::ArrowRight, (1, 0)),
            ("Up", IconName::ArrowUp, (0, -1)),
            ("Down", IconName::ArrowDown, (0, 1)),
        ];
        let moves = moves.map(|(name, icon, (right, down))| {
            let label = format!("{move_what} {}", name.to_lowercase());
            Button::new(name)
                .small()
                .outline()
                .icon(icon)
                .debug_selector(move || format!("move-{name}"))
                .accessibility_label(label.clone())
                .tooltip(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some((x, y)) = this.writing.as_ref().map(|writing| writing.place) {
                        return this.move_text((x + right, y + down), cx);
                    }
                    this.change(|picture| picture.shift(right, down), cx);
                }))
        });
        let button = |id: &'static str, label: &'static str| {
            let button = Button::new(id).small().outline().label(label);
            button.debug_selector(move || id.into())
        };
        v_flex()
            .gap_4()
            .child(labelled(
                "Draw",
                h_flex().flex_wrap().gap_1().children(shapes).child(write),
                cx,
            ))
            .map(|tools| match &self.writing {
                Some(writing) => tools.child(self.text_settings(writing, format.black, cx)),
                None => tools.child(labelled("Width", width, cx)),
            })
            .child(labelled("Colour", self.shades(format, cx), cx))
            .child(labelled(move_what, h_flex().gap_1().children(moves), cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        button("splash-undo", "Undo")
                            .disabled(!open.editor.can_undo())
                            .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                    )
                    .child(
                        button("splash-redo", "Redo")
                            .disabled(!open.editor.can_redo())
                            .on_click(cx.listener(|this, _, _, cx| this.redo(cx))),
                    )
                    .child(
                        button("splash-invert", "Invert")
                            .on_click(cx.listener(|this, _, _, cx| this.invert(cx))),
                    )
                    .child(button("splash-clear", "Clear").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.change(|picture| *picture = Picture::new(format), cx);
                        },
                    ))),
            )
    }

    fn fitting(&self, fitting: &Fitting, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let conversion = fitting.conversion;
        let fit = RadioGroup::vertical("splash-fit")
            .children(Fit::ALL.map(|fit| Radio::new(fit_name(fit)).label(fit_name(fit))))
            .selected_index(Fit::ALL.iter().position(|fit| *fit == conversion.fit))
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                let fit = Fit::ALL[*index];
                this.convert(|conversion| conversion.fit = fit, cx);
            }));
        let look = RadioGroup::vertical("splash-look")
            .children(Look::ALL.map(|look| Radio::new(look_name(look)).label(look_name(look))))
            .selected_index(Look::ALL.iter().position(|look| *look == conversion.look))
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                let look = Look::ALL[*index];
                this.convert(|conversion| conversion.look = look, cx);
            }));
        let name = |background| match background {
            Background::White => "White",
            Background::Black => "Black",
        };
        let is_now = |background: &Background| *background == conversion.background;
        let background = RadioGroup::horizontal("splash-background")
            .children(Background::ALL.map(|it| Radio::new(name(it)).label(name(it))))
            .selected_index(Background::ALL.iter().position(is_now))
            .on_change(cx.listener(|this, index: &usize, _, cx| {
                let background = Background::ALL[*index];
                this.convert(|conversion| conversion.background = background, cx);
            }));
        let check = |id: &'static str, label: &'static str, on: bool| {
            Checkbox::new(id).small().label(label).checked(on)
        };
        let darkness = Slider::new(&fitting.darkness).accessibility_label("Darkness");
        let darkness = h_flex()
            .gap_3()
            .child(hint("Lighter", cx).flex_none())
            .child(div().flex_1().child(darkness))
            .child(hint("Darker", cx).flex_none());
        let format = self.open.as_ref().map(|open| open.editor.format());
        let can_move = format.is_some_and(|format| {
            let (across, down) = fitting.original.can_move(format, conversion);
            across || down
        });
        let to_middle = Button::new("fitted-to-middle")
            .small()
            .outline()
            .label("Back to the middle")
            .debug_selector(|| "fitted-to-middle".into())
            .disabled(!can_move || conversion.position == Position::MIDDLE)
            .on_click(cx.listener(|this, _, _, cx| {
                this.convert(|conversion| conversion.position = Position::MIDDLE, cx);
            }));
        v_flex()
            .gap_4()
            .child(labelled("Size", fit, cx))
            .child(h_flex().child(to_middle))
            .child(div().debug_selector(|| "splash-trim".into()).child(
                check("splash-trim", "Leave out empty edges", conversion.trim).on_click(
                    cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.convert(|conversion| conversion.trim = on, cx);
                    }),
                ),
            ))
            .child(labelled("Around and behind it", background, cx))
            .child(labelled("Look", look, cx))
            .child(labelled("Darkness", darkness, cx))
            .child(
                div().debug_selector(|| "splash-inverted".into()).child(
                    check(
                        "splash-inverted",
                        "Swap black and white",
                        conversion.inverted,
                    )
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.convert(|conversion| conversion.inverted = on, cx);
                    })),
                ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("use-fitted")
                            .small()
                            .primary()
                            .label("Use it")
                            .debug_selector(|| "use-fitted".into())
                            .on_click(cx.listener(|this, _, _, cx| this.use_fitted(cx))),
                    )
                    .child(
                        Button::new("cancel-fitted")
                            .small()
                            .outline()
                            .label("Cancel")
                            .debug_selector(|| "cancel-fitted".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.fitting = None;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn side(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let open = self.open.as_ref()?;
        let is_busy = self.job.is_some();
        let fits = open.editor.picture().check().is_ok();
        let button = |id: &'static str, label: &'static str| {
            let button = Button::new(id).small().label(label).disabled(is_busy);
            button.debug_selector(move || id.into())
        };
        let about = format!("{}, {}", open.opened.radio.name, open.opened.version());
        let name = open.opened.path.file_name().unwrap_or_default();
        let head = v_flex()
            .gap_1()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(about))
            .child(hint(name.to_string_lossy().into_owned(), cx));
        let content = v_flex().gap_4().child(head);
        let content = match &self.fitting {
            Some(fitting) => content.child(self.fitting(fitting, cx)),
            None => content
                .child(
                    v_flex()
                        .gap_2()
                        .items_start()
                        .child(
                            button("save-firmware", "Save new firmware file…")
                                .primary()
                                .disabled(is_busy || !fits)
                                .on_click(cx.listener(|this, _, _, cx| this.save_firmware(cx))),
                        )
                        .child(button("use-picture", "Use a picture…").outline().on_click(
                            cx.listener(|this, _, _, cx| {
                                this.ask_for_file("Use", Self::read_picture, cx);
                            }),
                        ))
                        .child(
                            button("save-picture", "Save the picture…")
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| this.save_picture(cx))),
                        )
                        .child(self.open_button("open-firmware", cx).outline()),
                )
                .child(self.tools(open, cx)),
        };
        let side = div()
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
            );
        Some(side)
    }

    /// What happened to a file.
    fn said(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let said = match (&self.job, &self.error, &self.note) {
            (Some(_), ..) => Spinner::new().into_any_element(),
            (None, Some(error), _) => conflict(error.clone(), cx).into_any_element(),
            (None, None, Some(note)) => v_flex()
                .gap_2()
                .child(note.clone())
                .children(self.saved.clone().map(|file| {
                    h_flex().child(
                        Button::new("write-to-radio")
                            .small()
                            .outline()
                            .label("Write it to a connected radio…")
                            .debug_selector(|| "write-to-radio".into())
                            .on_click(move |_, _, cx| {
                                let file = file.clone();
                                cx.defer(move |cx| firmware_window::open_file(file, cx));
                            }),
                    )
                }))
                .into_any_element(),
            (None, None, None) => return None,
        };
        Some(
            div()
                .flex_none()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(said),
        )
    }
}

fn shape_name(shape: Shape) -> &'static str {
    match shape {
        Shape::Pencil => "Pencil",
        Shape::Line => "Line",
        Shape::Rectangle => "Rectangle",
        Shape::Box => "Filled box",
        Shape::Fill => "Fill an area",
    }
}

fn fit_name(fit: Fit) -> &'static str {
    match fit {
        Fit::Whole => "All of it",
        Fit::Fill => "Fill the screen",
        Fit::OwnSize => "Dot for dot",
    }
}

fn look_name(look: Look) -> &'static str {
    match look {
        Look::Sharp => "Sharp, for logos and text",
        Look::Shaded => "Shaded, for photos",
        Look::Lines => "Only lines",
    }
}

fn dots(count: u8) -> String {
    match count {
        1 => "1 dot".into(),
        _ => count.to_string(),
    }
}

/// Which dot of the picture is there. This can be outside it.
fn dot_at(position: Point<Pixels>, bounds: Bounds<Pixels>, dot: f32) -> (i32, i32) {
    let from = position - bounds.origin;
    let place = |length: Pixels| (f32::from(length) / dot).floor() as i32;
    (place(from.x), place(from.y))
}

/// Each dot `dot` times as large, with lines between them that can be seen on
/// black and on white.
fn with_grid(rgba: &[u8], width: u32, dot: u32, line: u32) -> Vec<u8> {
    let mut larger = zoom::repeat(rgba, width, dot);
    let (row, dot) = ((width * dot) as usize, dot as usize);
    let start = dot - line as usize;
    for (index, pixel) in larger.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if (index % row) % dot >= start || (index / row) % dot >= start {
            for colour in &mut pixel[..3] {
                *colour = ((u16::from(*colour) * 3 + 128) / 4) as u8;
            }
        }
    }
    larger
}

impl Render for SplashWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let picture = self.picture(window, cx);
        h_flex()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.redo(cx)))
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save_firmware(cx)))
            .items_start()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .children(self.side(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(self.said(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .p(px(GAP))
                            .bg(cx.theme().muted)
                            .child(picture),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point, size};
    use gpui_component::Root;

    use super::*;
    use crate::session::Places;
    use crate::splash_files::tests::made_up_firmware;

    fn click(what: &'static str, cx: &mut VisualTestContext) {
        let place = cx.debug_bounds(what).expect(what).center();
        cx.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    }

    /// The middle of a dot of the picture.
    fn place(x: f32, y: f32, cx: &mut VisualTestContext) -> Point<Pixels> {
        let picture = cx.debug_bounds("splash-picture").unwrap();
        let dot = picture.size.width / 128.;
        picture.origin + point(dot * (x + 0.5), dot * (y + 0.5))
    }

    fn stroke(from: (f32, f32), to: (f32, f32), button: MouseButton, cx: &mut VisualTestContext) {
        let (from, to) = (place(from.0, from.1, cx), place(to.0, to.1, cx));
        cx.simulate_mouse_down(from, button, Modifiers::none());
        cx.simulate_mouse_move(to, button, Modifiers::none());
        cx.simulate_mouse_up(to, button, Modifiers::none());
        cx.run_until_parked();
    }

    fn setup(cx: &mut TestAppContext) -> (PathBuf, Entity<SplashWindow>, &mut VisualTestContext) {
        let folder = crate::session::tests::own_folder();
        cx.update(|cx| {
            cx.set_global(Places::in_folder(&folder));
            crate::app::set_up(cx);
        });
        let mut shown = None;
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| SplashWindow::new(window, cx));
            shown = Some(view.clone());
            Root::new(view, window, cx)
        });
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.simulate_resize(size(px(1100.), px(1000.)));
        cx.run_until_parked();
        (folder, shown.unwrap(), cx)
    }

    #[gpui::test]
    async fn draws_and_saves(cx: &mut TestAppContext) {
        let (folder, view, cx) = setup(cx);
        assert!(cx.debug_bounds("open-firmware-first").is_some());
        let file = folder.join("gx12-0123abc.bin");
        std::fs::write(&file, made_up_firmware()).unwrap();
        view.update(cx, |view, cx| view.read_firmware(file, cx));
        cx.run_until_parked();
        let dot = |x, y, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| {
                view.open.as_ref().unwrap().editor.picture().dot(x, y)
            })
        };
        assert_eq!((dot(0, 0, cx), dot(1, 0, cx)), (Some(1), Some(0)));

        // To the edge and beyond, and then white over a part of it.
        stroke((120., 10.), (140., 10.), MouseButton::Left, cx);
        assert_eq!((dot(119, 10, cx), dot(127, 10, cx)), (Some(0), Some(1)));
        stroke((125., 10.), (127., 10.), MouseButton::Right, cx);
        assert_eq!((dot(124, 10, cx), dot(125, 10, cx)), (Some(1), Some(0)));
        cx.dispatch_action(Undo);
        assert_eq!(dot(125, 10, cx), Some(1));
        cx.dispatch_action(Redo);
        assert_eq!(dot(125, 10, cx), Some(0));

        click("shape-Filled box", cx);
        stroke((20., 20.), (30., 25.), MouseButton::Left, cx);
        assert_eq!((dot(25, 22, cx), dot(31, 22, cx)), (Some(1), Some(0)));
        click("move-Right", cx);
        assert_eq!((dot(20, 22, cx), dot(31, 22, cx)), (Some(0), Some(1)));
        click("splash-invert", cx);
        assert_eq!((dot(20, 22, cx), dot(31, 22, cx)), (Some(1), Some(0)));

        // It isn't in a file yet.
        let may_close = |cx: &mut VisualTestContext| {
            let may = view.update_in(cx, |view, window, cx| {
                view.may_lose(Then::Close, window, cx)
            });
            cx.run_until_parked();
            may
        };
        assert!(!may_close(cx));
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        click("save-firmware", cx);
        let new = folder.join("new.bin");
        cx.simulate_new_path_selection(|_| Some(new.clone()));
        cx.run_until_parked();
        let (_, saved) = Opened::read(new).unwrap();
        assert_eq!((saved.dot(20, 22), saved.dot(31, 22)), (Some(1), Some(0)));
        assert!(may_close(cx));

        // All of it is in view in the smallest window.
        let smallest = Which::Splash.smallest();
        cx.simulate_resize(smallest);
        cx.run_until_parked();
        let picture = cx.debug_bounds("splash-picture").unwrap();
        assert!(picture.left() >= SIDE_WIDTH && picture.right() <= smallest.width);
        assert!(picture.top() >= px(0.) && picture.bottom() <= smallest.height);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui::test]
    async fn uses_other_pictures(cx: &mut TestAppContext) {
        let (folder, view, cx) = setup(cx);
        let file = folder.join("gx12-0123abc.bin");
        std::fs::write(&file, made_up_firmware()).unwrap();
        view.update(cx, |view, cx| view.read_firmware(file, cx));
        cx.run_until_parked();
        let black = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| {
                let picture = view.open.as_ref().unwrap().editor.picture();
                let dots = (0..64).flat_map(|y| (0..128).map(move |x| (x, y)));
                dots.filter(|(x, y)| picture.dot(*x, *y) == Some(1)).count()
            })
        };
        assert_eq!(black(cx), 1);

        // A black square in the middle of white.
        let logo = image::RgbaImage::from_fn(400, 400, |x, y| {
            let is_logo = (100..300).contains(&x) && (100..300).contains(&y);
            image::Rgba(if is_logo { [0, 0, 0, 255] } else { [255; 4] })
        });
        let path = folder.join("logo.png");
        logo.save(&path).unwrap();
        view.update(cx, |view, cx| view.read_picture(path.clone(), cx));
        cx.run_until_parked();
        // Nothing is drawn on it, and the old picture is still there.
        stroke((2., 2.), (9., 2.), MouseButton::Left, cx);
        assert_eq!(black(cx), 1);
        click("splash-trim", cx);
        click("use-fitted", cx);
        assert_eq!(black(cx), 32 * 32);
        cx.dispatch_action(Undo);
        assert_eq!(black(cx), 1);
        view.update(cx, |view, cx| view.read_picture(path, cx));
        cx.run_until_parked();
        click("cancel-fitted", cx);
        assert_eq!(black(cx), 1);

        // One that was saved here comes back as it was.
        click("splash-invert", cx);
        click("save-picture", cx);
        let path = folder.join("own.png");
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, _| !view.has_unsaved()));
        click("splash-clear", cx);
        assert_eq!(black(cx), 0);
        view.update(cx, |view, cx| view.read_picture(path, cx));
        cx.run_until_parked();
        assert_eq!(black(cx), 128 * 64 - 1);
        assert!(view.read_with(cx, |view, _| view.fitting.is_none()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui::test]
    async fn moves_a_large_picture(cx: &mut TestAppContext) {
        let (folder, view, cx) = setup(cx);
        let file = folder.join("gx12-0123abc.bin");
        std::fs::write(&file, made_up_firmware()).unwrap();
        view.update(cx, |view, cx| view.read_firmware(file, cx));
        // For a wider screen, with a line at the left and one at the right. They have a gap,
        // or they would be an empty edge.
        let wide = image::RgbaImage::from_fn(212, 64, |x, y| {
            let is_line = (x == 0 || x == 211) && y < 40;
            image::Rgba(if is_line { [0, 0, 0, 255] } else { [255; 4] })
        });
        let path = folder.join("wide.png");
        wide.save(&path).unwrap();
        cx.run_until_parked();
        view.update(cx, |view, cx| view.read_picture(path, cx));
        cx.run_until_parked();
        let black = |cx: &mut VisualTestContext| -> Vec<i32> {
            view.read_with(cx, |view, _| {
                let picture = &view.fitting.as_ref().unwrap().picture;
                (0..128).filter(|x| picture.dot(*x, 9) == Some(1)).collect()
            })
        };
        assert!(black(cx).is_empty());
        // Not with the other button.
        stroke((10., 30.), (120., 30.), MouseButton::Right, cx);
        assert!(black(cx).is_empty());
        stroke((10., 30.), (50., 30.), MouseButton::Left, cx);
        assert!(black(cx).is_empty());
        // It stops at its edge, and the arrows go on from there.
        stroke((10., 30.), (90., 30.), MouseButton::Left, cx);
        assert_eq!(black(cx), [0]);
        cx.simulate_keystrokes("right left left");
        assert!(black(cx).is_empty());
        click("fitted-to-middle", cx);
        stroke((100., 30.), (50., 30.), MouseButton::Left, cx);
        assert_eq!(black(cx), [127]);
        click("use-fitted", cx);
        view.read_with(cx, |view, _| {
            let editor = &view.open.as_ref().unwrap().editor;
            assert_eq!(editor.picture().dot(127, 9), Some(1));
        });
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui::test]
    async fn writes_a_text(cx: &mut TestAppContext) {
        let (folder, view, cx) = setup(cx);
        let file = folder.join("gx12-0123abc.bin");
        std::fs::write(&file, made_up_firmware()).unwrap();
        view.update(cx, |view, cx| view.read_firmware(file, cx));
        cx.run_until_parked();
        click("splash-clear", cx);
        // The first and last column and row with black dots.
        let black = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| {
                let picture = view.open.as_ref().unwrap().editor.picture();
                let dots = (0..64).flat_map(|y| (0..128).map(move |x| (x, y)));
                let black: Vec<_> = dots
                    .filter(|(x, y)| picture.dot(*x, *y) == Some(1))
                    .collect();
                let (xs, ys) = (black.iter().map(|at| at.0), black.iter().map(|at| at.1));
                Some((xs.clone().min()?, xs.max()?, ys.clone().min()?, ys.max()?))
            })
        };
        click("shape-Text", cx);
        cx.simulate_input("HI");
        cx.run_until_parked();
        let (left, right, top, bottom) = black(cx).unwrap();
        assert_eq!(bottom - top, 9);
        assert!(left.abs_diff(127 - right) <= 2 && top.abs_diff(63 - bottom) <= 1);
        // It can be dragged, and typing goes on.
        stroke((60., 30.), (70., 40.), MouseButton::Left, cx);
        let moved = (left + 10, right + 10, top + 10, bottom + 10);
        assert_eq!(black(cx), Some(moved));
        cx.simulate_input("H\u{1f600}");
        cx.run_until_parked();
        let longer = black(cx).unwrap();
        assert!(longer.0 == moved.0 && longer.1 > moved.1);
        assert!(cx.debug_bounds("text-missing").is_some());
        click("move-Up", cx);
        assert_eq!(black(cx).unwrap().2, moved.2 - 1);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(black(cx), None);
        assert!(view.read_with(cx, |view, _| view.writing.is_none()));

        // It is one step to undo once it is there.
        click("shape-Text", cx);
        cx.simulate_input("HI");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("put-text").is_none());
        assert_eq!(black(cx), Some((left, right, top, bottom)));
        cx.dispatch_action(Undo);
        assert_eq!(black(cx), None);
        cx.dispatch_action(Redo);
        assert_eq!(black(cx), Some((left, right, top, bottom)));

        // Another tool puts it there too, and undo takes back one that isn't.
        click("shape-Text", cx);
        cx.simulate_input("W");
        click("shape-Line", cx);
        assert!(view.read_with(cx, |view, _| view.writing.is_none()));
        view.update(cx, |view, cx| view.undo(cx));
        click("shape-Text", cx);
        cx.simulate_input("W");
        view.update(cx, |view, cx| view.undo(cx));
        assert!(view.read_with(cx, |view, _| view.writing.is_none()));
        assert_eq!(black(cx), Some((left, right, top, bottom)));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn has_lines_between_dots() {
        let larger = with_grid(&[0, 0, 0, 255, 255, 255, 255, 255], 2, 3, 1);
        let light: Vec<u8> = larger.as_chunks::<4>().0.iter().map(|dot| dot[0]).collect();
        let row = [0, 0, 32, 255, 255, 223];
        assert_eq!(light, [row, row, [32, 32, 32, 223, 223, 223]].concat());
    }
}
