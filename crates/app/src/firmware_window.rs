// SPDX-License-Identifier: GPL-3.0-or-later

//! The window for a radio's firmware. It finds a connected radio, keeps a copy of
//! what it has, and gives it other firmware.

mod writing;

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, IntoElement, ParentElement, PromptButton,
    PromptLevel, Render, SharedString, Styled, Subscription, Task, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    progress::Progress as Bar,
    scroll::ScrollableElement,
    select::Select,
    spinner::Spinner,
    v_flex,
};
use tx_workshop_firmware::{Error, LINUX_RULE, Processor, Progress, Radio, Stage, Timing};
use tx_workshop_model::RadioType;

use self::writing::Chosen;
use crate::app::{APP_NAME, open_window, window_with};
use crate::connected::{Connected, Copies, Copy, Finder, Look, Way, name, steps};
use crate::firmwares::{Firmwares, FirmwaresView, radio_choices};
use crate::form::{Choices, conflict, hint, notice, on_choice, select};
use crate::job::megabytes;
use crate::unfinished::Unfinished;
use crate::window_place::{Keeper, Which};
use crate::workspace::sentence;

const MANUAL: &str = "https://manual.edgetx.org/edgetx-how-to/access-dfu-and-bootloader-mode";
const RULE_FILE: &str = "/etc/udev/rules.d/70-tx-workshop.rules";
const REFRESH: Duration = Duration::from_millis(100);

/// Shows the window, which opens if it isn't there. `radio` is the one to explain
/// first how to connect.
pub fn open(radio: Option<&'static RadioType>, cx: &mut App) {
    open_with(radio, None, cx);
}

/// Shows the window with a file to write to the radio.
pub fn open_file(file: PathBuf, cx: &mut App) {
    open_with(None, Some(file), cx);
}

/// Whether a radio is being written, so that the app has to stay open.
pub fn is_writing(cx: &mut App) -> bool {
    let Some(window) = window_with::<FirmwareWindow>(cx) else {
        return false;
    };
    let is_writing = window.read(cx).ok().and_then(|root| {
        let view = root.view().clone().downcast::<FirmwareWindow>().ok()?;
        Some(view.read(cx).is_writing())
    });
    is_writing.unwrap_or(false)
}

fn open_with(radio: Option<&'static RadioType>, file: Option<PathBuf>, cx: &mut App) {
    if let Some(window) = window_with::<FirmwareWindow>(cx) {
        // This only fails if the window has just closed.
        let _ = window.update(cx, |root, window, cx| {
            window.activate_window();
            if let (Some(file), Ok(view)) = (file, root.view().clone().downcast::<FirmwareWindow>())
            {
                view.update(cx, |view, cx| view.choose_file(file, cx));
            }
        });
        return;
    }
    let title = format!("{APP_NAME} Firmware");
    let opening = open_window(Which::Firmware, &title, cx, move |window, cx| {
        let mut view = FirmwareWindow::new(radio, window, cx);
        if let Some(file) = file {
            view.choose_file(file, cx);
        }
        view
    });
    cx.spawn(async move |_| {
        if let Err(error) = opening.await {
            eprintln!("The window for firmware couldn't be opened: {error:#}");
        }
    })
    .detach();
}

/// How far the work with the radio is. Dropping it stops the work, if that can
/// still be stopped.
struct Work {
    now: Arc<Mutex<Option<Progress>>>,
    is_cancelled: Arc<AtomicBool>,
    is_write: bool,
    _refresh: Task<()>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Work {
    fn new(is_write: bool, cx: &mut Context<FirmwareWindow>) -> Work {
        Work {
            is_write,
            now: Arc::default(),
            is_cancelled: Arc::default(),
            _refresh: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(REFRESH).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }),
        }
    }

    /// For the thread that does the work.
    fn reporter(&self) -> impl FnMut(Progress) -> ControlFlow<()> + Send + 'static {
        let (now, is_cancelled) = (self.now.clone(), self.is_cancelled.clone());
        move |progress| {
            if let Ok(mut now) = now.lock() {
                *now = Some(progress);
            }
            match is_cancelled.load(Ordering::Relaxed) {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        }
    }

    fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    fn line(&self, cx: &mut Context<FirmwareWindow>) -> AnyElement {
        let now = self.now.lock().ok().and_then(|now| *now);
        let is_cancelled = self.is_cancelled.load(Ordering::Relaxed);
        let stage = now.map(|now| now.stage);
        let what = match stage {
            _ if is_cancelled => "Stopping",
            Some(Stage::Restarting) => "Waiting for the radio to restart",
            Some(Stage::Comparing) => "Comparing it with the new firmware",
            Some(Stage::Erasing) => "Erasing the old firmware",
            Some(Stage::Writing) => "Writing the new firmware",
            Some(Stage::Checking) => "Checking the new firmware",
            Some(Stage::Reading) | None => "Reading the radio's firmware",
        };
        let (text, part) = match now {
            Some(now) if stage != Some(Stage::Restarting) && now.total > 0 => {
                let (done, total) = (megabytes(now.done), megabytes(now.total));
                let part = now.done as f32 / now.total as f32;
                (format!("{what}: {done} of {total}"), Some(part * 100.))
            }
            _ => (format!("{what}…"), None),
        };
        let bar = Bar::new("firmware-progress").accessibility_label(what);
        let bar = match part {
            Some(part) => bar.value(part),
            None => bar.loading(true),
        };
        let can_stop = !is_cancelled && now.is_none_or(|now| now.can_stop);
        let must_wait = now.is_some_and(|now| !now.can_stop);
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .min_h(px(24.))
                    .child(div().flex_1().min_w_0().child(text))
                    .children((!must_wait).then(|| {
                        Button::new("stop")
                            .small()
                            .outline()
                            .label("Stop")
                            .debug_selector(|| "stop".into())
                            .disabled(!can_stop)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(work) = &this.work {
                                    work.cancel();
                                }
                                cx.notify();
                            }))
                    })),
            )
            .child(bar)
            .children(must_wait.then(|| {
                notice(
                    "Don't unplug the radio, and leave the app open, until this is done.",
                    cx,
                )
            }))
            .into_any_element()
    }
}

/// What the app says about a radio that it found.
#[derive(Clone)]
struct Known {
    radio: Option<&'static Radio>,
    version: Option<String>,
    way: Way,
}

impl Known {
    fn of(connected: &dyn Connected) -> Known {
        Known {
            radio: connected.radio(),
            version: connected.version(),
            way: connected.way(),
        }
    }
}

/// How the last thing went.
enum Said {
    NothingFound,
    Failed(Error),
    /// Reading worked, but the copy couldn't be kept.
    NotKept(SharedString),
    NotWritten(SharedString),
    Written {
        radio: &'static Radio,
        way: Way,
    },
    /// `restarted` if the radio did that by itself.
    Kept {
        copy: Copy,
        restarted: bool,
    },
}

pub struct FirmwareWindow {
    /// The radio to explain, or the one that the person says it is.
    chosen: &'static Radio,
    choices: Choices<&'static Radio>,
    known: Option<Known>,
    /// Away while it is being read.
    connected: Option<Box<dyn Connected>>,
    looking: Option<Task<()>>,
    work: Option<Work>,
    said: Option<Said>,
    /// How long each part of it took.
    timings: Vec<Timing>,
    shows_timings: bool,
    /// The copies of the radio that is on the screen. `None` until they are read.
    copies: Option<Vec<Copy>>,
    listing: Option<Task<()>>,
    /// The radio whose firmware was just copied, so that it is safe to replace.
    copied: Option<&'static Radio>,
    /// The radio said that its firmware can't be copied.
    cannot_copy: bool,
    /// Radios with only a part of their firmware.
    unfinished: Vec<&'static Radio>,
    /// What to write to the radio.
    new: Option<Chosen>,
    choosing_firmware: Option<Task<()>>,
    choose_error: Option<SharedString>,
    firmwares: Entity<Firmwares>,
    offered: Entity<FirmwaresView>,
    _using: Subscription,
    _choosing: Subscription,
    _place: Entity<Keeper>,
}

impl FirmwareWindow {
    pub fn new(
        radio: Option<&'static RadioType>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FirmwareWindow {
        let chosen = radio.and_then(|radio| Radio::for_board(radio.board));
        let chosen = chosen.unwrap_or(&Radio::ALL[0]);
        // A radio that doesn't work comes first.
        let unfinished = Unfinished::new(cx).all();
        let chosen = match unfinished.contains(&chosen) {
            true => chosen,
            false => unfinished.first().copied().unwrap_or(chosen),
        };
        let choices = select(radio_choices(), Some(chosen), true, window, cx);
        let choosing = on_choice(&choices, cx, |this, radio, cx| {
            this.chosen = radio;
            this.list(cx);
        });
        let firmwares = Firmwares::shared(cx);
        let shown = firmwares.clone();
        let offered = cx.new(|cx| FirmwaresView::new(shown, chosen, false, window, cx));
        let using = cx.subscribe(&offered, |this, _, stored, cx| {
            this.choose_download(stored, cx);
        });
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let is_writing = view.read_with(cx, |this, _| this.is_writing());
            let may_close = !is_writing.unwrap_or(false);
            if !may_close && !window.has_active_prompt() {
                drop(window.prompt(
                    PromptLevel::Info,
                    "The radio is still being written.",
                    Some("Close the window when that is done."),
                    &[PromptButton::ok("OK")],
                    cx,
                ));
            }
            may_close
        });
        let mut this = FirmwareWindow {
            chosen,
            choices,
            known: None,
            connected: None,
            looking: None,
            work: None,
            said: None,
            timings: Vec::new(),
            shows_timings: false,
            copies: None,
            listing: None,
            copied: None,
            cannot_copy: false,
            unfinished,
            new: None,
            choosing_firmware: None,
            choose_error: None,
            firmwares,
            offered,
            _using: using,
            _choosing: choosing,
            _place: cx.new(|cx| Keeper::new(Which::Firmware, window, cx)),
        };
        this.list(cx);
        this
    }

    fn is_busy(&self) -> bool {
        self.work.is_some() || self.looking.is_some()
    }

    /// The radio that is connected, or else the one that is explained.
    fn radio(&self) -> &'static Radio {
        let known = self.known.as_ref().and_then(|known| known.radio);
        known.unwrap_or(self.chosen)
    }

    /// Lists what there is for the radio.
    fn list(&mut self, cx: &mut Context<Self>) {
        let (copies, radio) = (Copies::new(cx), self.radio());
        self.copies = None;
        self.unfinished = Unfinished::new(cx).all();
        self.offered
            .update(cx, |offered, cx| offered.set_radio(radio, cx));
        let work = cx.background_spawn(async move { copies.of(radio) });
        self.listing = Some(cx.spawn(async move |this, cx| {
            let copies = work.await;
            let _ = this.update(cx, |this, cx| {
                this.copies = Some(copies);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn forget(&mut self) {
        self.connected = None;
        self.known = None;
    }

    fn look(&mut self, look: Look, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        // It can only be opened once.
        self.forget();
        self.said = None;
        self.cannot_copy = false;
        let finder = cx.global::<Finder>().clone();
        let work = cx.background_spawn(async move { finder.find(look) });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.looking = None;
                match found {
                    Ok(Some(connected)) => {
                        this.hold(connected);
                        // An STM32H7 radio has to be connected again after a copy. Others
                        // don't, so this can be another one of the same kind.
                        let known = this.known.as_ref().and_then(|known| known.radio);
                        this.copied = this.copied.filter(|copied| {
                            known == Some(*copied) && copied.processor == Processor::H7
                        });
                    }
                    Ok(None) => this.said = Some(Said::NothingFound),
                    Err(error) => this.said = Some(Said::Failed(error)),
                }
                this.list(cx);
            });
        }));
        cx.notify();
    }

    fn hold(&mut self, connected: Box<dyn Connected>) {
        self.known = Some(Known::of(&*connected));
        self.connected = Some(connected);
    }

    /// Asks whether the radio is the chosen one, as nothing else tells.
    fn say_which(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_prompt() {
            return;
        }
        let radio = self.chosen;
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Is it really a {}?", name(radio)),
            Some(
                "The app can't check this. With the wrong radio, its firmware is copied wrongly, \
                 and it could later get firmware that doesn't work on it.",
            ),
            &[
                PromptButton::new(format!("It is a {}", name(radio))),
                PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(connected) = &mut this.connected {
                    this.said = connected.say_which(radio).err().map(Said::Failed);
                    this.known = Some(Known::of(&**connected));
                    this.list(cx);
                }
            });
        })
        .detach();
    }

    /// Reads the radio's firmware and keeps it.
    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(radio) = self.known.as_ref().and_then(|known| known.radio) else {
            return;
        };
        if self.is_busy() || self.is_unfinished(radio) {
            return;
        }
        let copies = Copies::new(cx);
        if let Err(problem) = copies.check() {
            self.said = Some(Said::NotKept(problem));
            cx.notify();
            return;
        }
        let Some(mut connected) = self.connected.take() else {
            return;
        };
        self.said = None;
        let work = Work::new(false, cx);
        let mut reporter = work.reporter();
        self.work = Some(work);
        let read = cx.background_spawn(async move {
            // An STM32H7 radio does this in the middle, and starts its own firmware
            // in the end.
            let mut restarted = false;
            let read = connected.read(&mut |progress| {
                restarted |= progress.stage == Stage::Restarting;
                reporter(progress)
            });
            let kept = read.map(|file| copies.keep(radio, &file));
            (connected, restarted, kept)
        });
        cx.spawn(async move |this, cx| {
            let (connected, restarted, kept) = read.await;
            let _ = this.update(cx, |this, cx| {
                this.timings = connected.timings();
                this.work = None;
                let is_well = matches!(kept, Ok(_) | Err(Error::Cancelled | Error::CannotCopy));
                match is_well && !restarted {
                    true => this.hold(connected),
                    // The person has to connect it again, but it is still this one.
                    false => {
                        this.forget();
                        this.chosen = radio;
                    }
                }
                if let Ok(Ok(copy)) = &kept {
                    this.copied = copy.version.is_ok().then_some(radio);
                }
                this.cannot_copy = matches!(
                    kept,
                    Ok(Ok(Copy {
                        version: Err(_),
                        ..
                    })) | Err(Error::CannotCopy | Error::NoFirmware)
                );
                this.said = match kept {
                    Ok(Ok(copy)) => Some(Said::Kept { copy, restarted }),
                    Ok(Err(problem)) => Some(Said::NotKept(problem)),
                    Err(Error::Cancelled) if restarted => {
                        Some(Said::NotKept("The radio has restarted.".into()))
                    }
                    Err(Error::Cancelled) => None,
                    Err(error) => Some(Said::Failed(error)),
                };
                this.list(cx);
            });
        })
        .detach();
        cx.notify();
    }

    // What it shows

    fn chooser(&self) -> impl IntoElement + use<> {
        div()
            .w(px(260.))
            .debug_selector(|| "firmware-radio".into())
            .child(
                Select::new(&self.choices)
                    .small()
                    .w_full()
                    .disabled(self.is_busy())
                    .accessibility_label("Radio"),
            )
    }

    /// How to connect the radio.
    fn guide(&self, cx: &mut Context<Self>) -> gpui::Div {
        let steps = steps(self.chosen).iter().enumerate();
        let steps = steps.map(|(index, step)| {
            h_flex()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .w(px(16.))
                        .child(format!("{}.", index + 1)),
                )
                .child(div().flex_1().min_w_0().child(*step))
        });
        let has_drive = self.chosen.has_uf2_drive();
        v_flex()
            .gap_3()
            .child(heading("Connect the radio"))
            .child(self.chooser())
            .child(v_flex().gap_1().children(steps))
            .when(has_drive, |guide| {
                guide.child(hint(
                    "This radio can also show a drive with its firmware: hold the bootloader keys \
                     while you switch it on, and then connect it.",
                    cx,
                ))
            })
            .child(
                h_flex()
                    .gap_3()
                    .child(self.look_button("Look for the radio", true, cx))
                    .child(
                        Button::new("manual")
                            .small()
                            .link()
                            .label("The keys of each radio in EdgeTX’s manual")
                            .on_click(|_, _, cx| cx.open_url(MANUAL)),
                    )
                    .children(self.looking.as_ref().map(|_| Spinner::new().small())),
            )
    }

    fn look_button(
        &self,
        label: &'static str,
        is_main: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        Button::new("look")
            .small()
            .when(is_main, |button| button.primary())
            .when(!is_main, |button| button.outline())
            .label(label)
            .debug_selector(|| "look".into())
            .disabled(self.is_busy())
            .on_click(cx.listener(|this, _, _, cx| this.look(Look::Usual, cx)))
    }

    /// The radio that was found.
    fn found(&self, known: &Known, cx: &mut Context<Self>) -> gpui::Div {
        let version = match &known.version {
            Some(version) => format!("Bootloader {version}"),
            None => "Its version isn't known".into(),
        };
        let way = match known.way {
            Way::Dfu => "connected in DFU mode",
            Way::Drive => "connected as a drive",
        };
        let title = known.radio.map_or("A radio, or something else", name);
        let page = v_flex().gap_3().child(
            h_flex()
                .gap_3()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(heading(title))
                        .child(hint(format!("{version}, {way}"), cx)),
                )
                .child(self.look_button("Look again", false, cx)),
        );
        if known.radio.is_none() {
            return page
                .child(notice(
                    "It doesn't say which radio it is. It can have other firmware than EdgeTX, or \
                     none. A flight controller in DFU mode looks the same, so go on only if you \
                     are sure what is connected.",
                    cx,
                ))
                .child(
                    h_flex().gap_2().child(self.chooser()).child(
                        Button::new("say-which")
                            .small()
                            .outline()
                            .label("It is this radio…")
                            .debug_selector(|| "say-which".into())
                            .disabled(self.is_busy())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.say_which(window, cx);
                            })),
                    ),
                );
        }
        if self.work.is_some() {
            return page.children(self.work.as_ref().map(|work| work.line(cx)));
        }
        if known.radio.is_some_and(|radio| self.is_unfinished(radio)) {
            // There is nothing to go back to in it.
            return page;
        }
        let restarts = known.way == Way::Dfu
            && (known.radio).is_some_and(|radio| radio.processor == Processor::H7);
        page.child(
            "Save a copy of the firmware that the radio has now, to have a way back. This changes \
             nothing on the radio.",
        )
        .when(restarts, |page| {
            page.child(hint(
                "The radio restarts while it is read, and once more at the end. Leave the cable in.",
                cx,
            ))
        })
        .child(
            h_flex().child(
                Button::new("copy-firmware")
                    .small()
                    // Then writing is the main thing to do.
                    .when(self.new.is_none(), |button| button.primary())
                    .when(self.new.is_some(), |button| button.outline())
                    .label("Save a copy of its firmware")
                    .debug_selector(|| "copy-firmware".into())
                    .disabled(self.is_busy())
                    .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
            ),
        )
    }

    fn said(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let said = match self.said.as_ref()? {
            Said::NothingFound => notice(
                "No radio was found. Check that it is in DFU mode, and that the cable isn't one \
                 that only charges. Then look again.",
                cx,
            ),
            Said::NotKept(problem) => conflict(format!("No copy was kept. {problem}"), cx),
            Said::NotWritten(problem) => {
                conflict(format!("The radio wasn't changed. {problem}"), cx)
            }
            Said::Written { radio, way } => {
                let written = v_flex().gap_2().child(writing::written(radio, *way, cx));
                return Some(written.children(self.times(cx)).into_any_element());
            }
            Said::Failed(Error::NoPermission) => v_flex()
                .gap_2()
                .child(conflict(
                    "Linux doesn't let the app use the radio yet. Make this file as an \
                     administrator, with the line below in it. Then restart the computer.",
                    cx,
                ))
                .child(div().font_family("monospace").text_sm().child(RULE_FILE))
                .child(
                    div()
                        .font_family("monospace")
                        .text_sm()
                        .child(LINUX_RULE.trim_end()),
                )
                .child(
                    h_flex().child(
                        Button::new("copy-rule")
                            .small()
                            .outline()
                            .label("Copy the line")
                            .on_click(|_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(LINUX_RULE.into()));
                            }),
                    ),
                ),
            Said::Failed(Error::NoDriver) => conflict(
                "Windows has no driver for the radio in DFU mode. It needs the driver WinUSB, \
                 which you can install with a program such as Zadig. Then look again.",
                cx,
            ),
            Said::Failed(error) => conflict(sentence(error), cx),
            Said::Kept { copy, restarted } => {
                let mut text = format!("Saved as {}.", copy.path.display());
                if *restarted {
                    text += " The radio has restarted. To connect it once more, start its DFU mode \
                             again.";
                } else {
                    text += " You can unplug the radio now, or choose new firmware for it.";
                }
                let kept = v_flex()
                    .gap_2()
                    .debug_selector(|| "copy-kept".into())
                    .child(text);
                match &copy.version {
                    Ok(_) => kept,
                    Err(problem) => kept.child(notice(
                        format!("This copy couldn't be written back to the radio. {problem}"),
                        cx,
                    )),
                }
            }
        };
        let has_times = !matches!(self.said, Some(Said::NothingFound | Said::NotWritten(_)));
        let times = has_times.then(|| self.times(cx)).flatten();
        let said = v_flex().gap_2().child(said).children(times);
        Some(said.into_any_element())
    }

    /// How long the last reading or writing took, folded away.
    fn times(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if self.timings.is_empty() {
            return None;
        }
        let lines: Vec<_> = self.timings.iter().map(Timing::to_string).collect();
        let text = lines.join("\n");
        let is_open = self.shows_timings;
        let icon = match is_open {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let fold = Button::new("times")
            .small()
            .ghost()
            .icon(icon)
            .label("How long it took")
            .debug_selector(|| "times".into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.shows_timings = !this.shows_timings;
                cx.notify();
            }));
        let copy = Button::new("copy-times")
            .small()
            .outline()
            .label("Copy")
            .accessibility_label("Copy how long it took")
            .debug_selector(|| "copy-times".into())
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            });
        let times = v_flex().gap_1().child(h_flex().child(fold));
        Some(times.when(is_open, |times| {
            let lines = lines.into_iter().map(|line| hint(line, cx));
            let lines = v_flex().pl_3().gap_1().children(lines);
            times.child(lines.child(h_flex().pt_1().child(copy)))
        }))
    }

    fn copies(&self, cx: &mut Context<Self>) -> gpui::Div {
        let radio = self.radio();
        let list = v_flex()
            .gap_2()
            .child(heading(format!("Copies from a {}", name(radio))));
        let copies = match &self.copies {
            None => return list.child(Spinner::new().small()),
            Some(copies) if copies.is_empty() => {
                return list.child(hint("None yet.", cx));
            }
            Some(copies) => copies,
        };
        let border = cx.theme().border;
        let rows = copies.iter().enumerate().map(|(index, copy)| {
            let what = match &copy.version {
                Ok(version) if version.is_empty() => "Firmware that isn't EdgeTX's".into(),
                Ok(version) => version.clone(),
                Err(problem) => format!("Can't be written back. {problem}").into(),
            };
            let folder = copy.path.parent().map(|folder| folder.to_owned());
            let can_choose = copy.version.is_ok() && !self.is_busy();
            let chosen = copy.clone();
            h_flex()
                .gap_3()
                .py_2()
                .border_t_1()
                .border_color(border)
                .debug_selector(move || format!("copy-{index}"))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(copy.made_at.clone())
                        .child(hint(format!("{what}, {}", megabytes(copy.bytes)), cx)),
                )
                .child(
                    Button::new(("choose-copy", index))
                        .small()
                        .outline()
                        .label("Choose")
                        .accessibility_label(format!("Choose the copy from {}", copy.made_at))
                        .debug_selector(move || format!("choose-copy-{index}"))
                        .disabled(!can_choose)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_copy(&chosen, cx);
                        })),
                )
                .children(folder.map(|folder| {
                    Button::new(("show-copy", index))
                        .small()
                        .ghost()
                        .label("Show in its folder")
                        .on_click(move |_, _, cx| cx.open_with_system(&folder))
                }))
        });
        list.child(v_flex().children(rows))
    }
}

fn heading(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(text.into())
}

impl Render for FirmwareWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = match self.known.clone() {
            Some(known) => self.found(&known, cx),
            None => self.guide(cx),
        };
        let content = v_flex()
            .max_w(px(720.))
            .gap_5()
            .p_5()
            .children(self.warnings(cx))
            .child(first)
            .children(self.said(cx))
            .when(!self.is_writing(), |page| {
                page.child(self.new_firmware(cx)).child(self.copies(cx))
            });
        div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(div().size_full().child(content).overflow_y_scrollbar())
    }
}

#[cfg(test)]
pub mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    use super::*;
    use crate::connected::tests::{StandIn, finder};
    use crate::session::Places;

    fn click(selector: &'static str, cx: &mut VisualTestContext) {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    }

    type Radios = Vec<Result<Option<StandIn>, Error>>;

    fn start(
        radios: Radios,
        cx: &mut TestAppContext,
    ) -> (
        Entity<FirmwareWindow>,
        std::path::PathBuf,
        &mut VisualTestContext,
    ) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| {
            cx.set_global(Places::in_folder(&place));
            cx.set_global(finder(radios));
            crate::app::set_up(cx);
        });
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let radio = RadioType::for_board("gx12");
            let own = cx.new(|cx| FirmwareWindow::new(radio, window, cx));
            view = Some(own.clone());
            Root::new(own, window, cx)
        });
        cx.run_until_parked();
        (view.unwrap(), place, cx)
    }

    #[gpui::test]
    async fn keeps_a_copy_of_a_radios_firmware(cx: &mut TestAppContext) {
        let radios = vec![
            Ok(None),
            Err(Error::NoPermission),
            Ok(Some(StandIn::gx12())),
        ];
        let (view, place, cx) = start(radios, cx);
        for wanted in ["nothing", "no permission"] {
            click("look", cx);
            view.read_with(cx, |view, _| {
                let is_wanted = match &view.said {
                    Some(Said::NothingFound) => wanted == "nothing",
                    Some(Said::Failed(Error::NoPermission)) => wanted == "no permission",
                    _ => false,
                };
                assert!(is_wanted, "{wanted}");
            });
            assert!(cx.debug_bounds("copy-firmware").is_none());
        }
        click("look", cx);
        assert!(cx.debug_bounds("copy-0").is_none());
        click("copy-firmware", cx);
        assert!(cx.debug_bounds("copy-kept").is_some());
        assert!(cx.debug_bounds("copy-0").is_some());
        let files = std::fs::read_dir(place.join("firmware-backups")).unwrap();
        let files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        let made_up = StandIn::gx12().firmware.unwrap();
        assert_eq!(files.len(), 1);
        assert!(std::fs::read(&files[0]).unwrap() == made_up);
        view.read_with(cx, |view, _| {
            let copy = &view.copies.as_ref().unwrap()[0];
            assert!(copy.version.is_ok(), "{:?}", copy.version);
        });
        // The radio is still there, for another one.
        click("copy-firmware", cx);
        assert!(cx.debug_bounds("copy-1").is_some());
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn asks_which_radio_it_is(cx: &mut TestAppContext) {
        let unknown = StandIn {
            board: None,
            firmware: Err(Error::Gone),
            ..StandIn::gx12()
        };
        let (view, place, cx) = start(vec![Ok(Some(unknown))], cx);
        click("look", cx);
        assert!(cx.debug_bounds("copy-firmware").is_none());
        click("say-which", cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert!(cx.debug_bounds("copy-firmware").is_none());
        click("say-which", cx);
        cx.simulate_prompt_answer("It is a RadioMaster GX12");
        cx.run_until_parked();
        // It is unplugged now.
        click("copy-firmware", cx);
        view.read_with(cx, |view, _| {
            assert!(matches!(view.said, Some(Said::Failed(Error::Gone))));
            assert!(view.known.is_none());
        });
        assert!(!place.join("firmware-backups").exists());
        let _ = std::fs::remove_dir_all(place);
    }

    /// Gives an answer to the question before a write.
    fn answer(answer: &str, cx: &mut VisualTestContext) {
        click("write-firmware", cx);
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn writes_firmware_after_a_copy(cx: &mut TestAppContext) {
        let radio = StandIn::gx12();
        let written = radio.written.clone();
        let (view, place, cx) = start(vec![Ok(Some(radio))], cx);
        crate::firmwares::tests::seed_firmware(&place.join("firmware"));
        let firmwares = view.read_with(cx, |view, _| view.firmwares.clone());
        firmwares.update(cx, |firmwares, _| {
            firmwares.stored = firmwares.store.stored_releases()
        });
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        click("use-firmware-0", cx);
        assert!(cx.debug_bounds("new-firmware").is_some());
        // There is no radio yet.
        click("write-firmware", cx);
        assert!(!cx.has_pending_prompt());

        click("look", cx);
        answer("Cancel", cx);
        assert!(written.lock().unwrap().is_empty());
        answer("Save a copy first", cx);
        assert!(cx.debug_bounds("copy-0").is_some());
        assert!(written.lock().unwrap().is_empty());
        answer("Write it", cx);
        let made_up = crate::splash_files::tests::made_up_firmware();
        assert!(written.lock().unwrap()[0].file().to_bytes() == made_up);
        assert!(cx.debug_bounds("firmware-written").is_some());
        assert!(cx.debug_bounds("unfinished-0").is_none());
        view.read_with(cx, |view, _| {
            assert!(view.known.is_none() && view.new.is_none());
        });
        assert!(cx.debug_bounds("copy-times").is_none());
        click("times", cx);
        click("copy-times", cx);
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        let lines = "Comparing 1049 KB: 3.0 s\n\
                     Writing 552 KB: 8.0 s (the radio asked for 34.0 s of pauses)";
        assert_eq!(copied.as_deref(), Some(lines));
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn remembers_a_radio_that_is_not_complete(cx: &mut TestAppContext) {
        let breaks = StandIn {
            writes: Err(Error::Gone),
            ..StandIn::gx12()
        };
        let unknown = StandIn {
            board: None,
            ..StandIn::gx12()
        };
        let written = unknown.written.clone();
        let (view, place, cx) = start(vec![Ok(Some(breaks)), Ok(Some(unknown))], cx);
        let file = place.join("new.bin");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(&file, crate::splash_files::tests::made_up_firmware()).unwrap();
        view.update(cx, |view, cx| view.choose_file(file, cx));
        cx.run_until_parked();
        // Its splash screen can be changed first.
        click("change-splash", cx);
        let splash = cx.update(|_, cx| window_with::<crate::splash_window::SplashWindow>(cx));
        splash
            .expect("its window")
            .update(cx, |root, window, cx| {
                let view = root.view().clone();
                let view = view.downcast::<crate::splash_window::SplashWindow>();
                assert!(view.unwrap().read(cx).has_picture());
                window.remove_window();
            })
            .unwrap();
        click("look", cx);
        answer("Write it without a copy", cx);
        assert!(cx.debug_bounds("unfinished-0").is_some());
        assert!(cx.debug_bounds("look-to-repair").is_some());

        // The window is opened again, for another radio.
        let mut again = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let radio = RadioType::for_board("t15");
            let own = cx.new(|cx| FirmwareWindow::new(radio, window, cx));
            again = Some(own.clone());
            Root::new(own, window, cx)
        });
        let view = again.unwrap();
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |view, _| view.chosen.board), "gx12");
        assert!(cx.debug_bounds("unfinished-0").is_some());
        click("choose-unfinished-0", cx);
        click("look", cx);
        click("say-which", cx);
        cx.simulate_prompt_answer("It is a RadioMaster GX12");
        cx.run_until_parked();
        // What it has now is nothing to keep.
        assert!(cx.debug_bounds("copy-firmware").is_none());
        answer("Write it", cx);
        assert_eq!(written.lock().unwrap().len(), 1);
        assert!(cx.debug_bounds("firmware-written").is_some());
        assert!(cx.debug_bounds("unfinished-0").is_none());
        let left = std::fs::read_dir(place.join("unfinished-firmware")).unwrap();
        assert_eq!(left.count(), 0);
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn only_the_radio_says_that_its_drive_is_done(cx: &mut TestAppContext) {
        let radio = StandIn {
            way: Way::Drive,
            ..StandIn::gx12()
        };
        let (view, place, cx) = start(vec![Ok(Some(radio))], cx);
        let file = place.join("new.bin");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(&file, crate::splash_files::tests::made_up_firmware()).unwrap();
        view.update(cx, |view, cx| view.choose_file(file, cx));
        cx.run_until_parked();
        click("look", cx);
        answer("Write it without a copy", cx);
        assert_eq!(view.read_with(cx, |view, _| view.unfinished.len()), 1);
        assert!(cx.debug_bounds("unfinished-0").is_none());
        click("drive-is-done", cx);
        assert_eq!(view.read_with(cx, |view, _| view.unfinished.len()), 0);
        assert!(cx.debug_bounds("firmware-written").is_none());
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn does_not_write_firmware_for_another_radio(cx: &mut TestAppContext) {
        let radio = StandIn {
            board: Some("boxer"),
            ..StandIn::gx12()
        };
        let written = radio.written.clone();
        let (view, place, cx) = start(vec![Ok(Some(radio))], cx);
        let file = place.join("new.bin");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(&file, crate::splash_files::tests::made_up_firmware()).unwrap();
        click("look", cx);
        view.update(cx, |view, cx| view.choose_file(file, cx));
        cx.run_until_parked();
        click("write-firmware", cx);
        assert!(!cx.has_pending_prompt());
        assert!(written.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(place);
    }
}
