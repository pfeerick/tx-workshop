// SPDX-License-Identifier: GPL-3.0-or-later

//! The window for a radio's firmware. It finds a connected radio, and keeps a copy
//! of what it has.

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, IntoElement, ParentElement, PromptButton,
    PromptLevel, Render, SharedString, Styled, Subscription, Task, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    progress::Progress as Bar,
    scroll::ScrollableElement,
    select::Select,
    spinner::Spinner,
    v_flex,
};
use tx_workshop_firmware::{Error, LINUX_RULE, Processor, Progress, Radio, Stage};
use tx_workshop_model::RadioType;

use crate::app::{APP_NAME, open_window, window_with};
use crate::connected::{Connected, Copies, Copy, Finder, Way, name, steps};
use crate::form::{Choice, Choices, conflict, hint, notice, on_choice, select};
use crate::job::megabytes;
use crate::window_place::{Keeper, Which};
use crate::workspace::sentence;

const MANUAL: &str = "https://manual.edgetx.org/edgetx-how-to/access-dfu-and-bootloader-mode";
const RULE_FILE: &str = "/etc/udev/rules.d/70-tx-workshop.rules";
const REFRESH: Duration = Duration::from_millis(100);

/// Shows the window, which opens if it isn't there. `radio` is the one to explain
/// first how to connect.
pub fn open(radio: Option<&'static RadioType>, cx: &mut App) {
    if let Some(window) = window_with::<FirmwareWindow>(cx) {
        // This only fails if the window has just closed.
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let title = format!("{APP_NAME} Firmware");
    let opening = open_window(Which::Firmware, &title, cx, move |window, cx| {
        FirmwareWindow::new(radio, window, cx)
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
    _refresh: Task<()>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Work {
    fn new(cx: &mut Context<FirmwareWindow>) -> Work {
        Work {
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
            _ => "Reading the radio's firmware",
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
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(text))
                    .child(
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
                            })),
                    ),
            )
            .child(bar)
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
    /// The copies of the radio that is on the screen. `None` until they are read.
    copies: Option<Vec<Copy>>,
    listing: Option<Task<()>>,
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
        let mut all: Vec<_> = Radio::ALL.iter().collect();
        all.sort_by_key(|radio| name(radio).to_lowercase());
        let all = all.into_iter().map(|radio| Choice::new(name(radio), radio));
        let choices = select(all, Some(chosen), true, window, cx);
        let choosing = on_choice(&choices, cx, |this, radio, cx| {
            this.chosen = radio;
            this.list(cx);
        });
        let mut this = FirmwareWindow {
            chosen,
            choices,
            known: None,
            connected: None,
            looking: None,
            work: None,
            said: None,
            copies: None,
            listing: None,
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

    /// Lists the copies of the radio.
    fn list(&mut self, cx: &mut Context<Self>) {
        let (copies, radio) = (Copies::new(cx), self.radio());
        self.copies = None;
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

    fn look(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        // It can only be opened once.
        self.forget();
        self.said = None;
        let finder = cx.global::<Finder>().clone();
        let work = cx.background_spawn(async move { finder.find() });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.looking = None;
                match found {
                    Ok(Some(connected)) => this.hold(connected),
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
        if self.is_busy() {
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
        let work = Work::new(cx);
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
            .on_click(cx.listener(|this, _, _, cx| this.look(cx)))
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
        .child(match &self.work {
            Some(work) => work.line(cx),
            None => h_flex()
                .child(
                    Button::new("copy-firmware")
                        .small()
                        .primary()
                        .label("Save a copy of its firmware")
                        .debug_selector(|| "copy-firmware".into())
                        .disabled(self.is_busy())
                        .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                )
                .into_any_element(),
        })
    }

    fn said(&self, cx: &App) -> Option<AnyElement> {
        let said = match self.said.as_ref()? {
            Said::NothingFound => notice(
                "No radio was found. Check that it is in DFU mode, and that the cable isn't one \
                 that only charges. Then look again.",
                cx,
            ),
            Said::NotKept(problem) => conflict(format!("No copy was kept. {problem}"), cx),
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
                    text += " You can unplug the radio now.";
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
        Some(said.into_any_element())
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
                .children(folder.map(|folder| {
                    Button::new(("show-copy", index))
                        .small()
                        .outline()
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
            .child(first)
            .children(self.said(cx))
            .child(self.copies(cx));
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
}
