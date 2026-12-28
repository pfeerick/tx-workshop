// SPDX-License-Identifier: GPL-3.0-or-later

//! The part of the window that gives the radio other firmware.

use std::path::PathBuf;

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, PathPromptOptions, PromptButton, PromptLevel,
    SharedString, Styled, Window, prelude::*,
};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    h_flex, v_flex,
};
use tx_workshop_firmware::{Error, Firmware, FirmwareFile, Processor, Radio, WriteError};

use super::{FirmwareWindow, Said, Work, heading};
use crate::connected::{Copy, Look, Way, name};
use crate::firmwares::Use;
use crate::form::{conflict, hint, notice};
use crate::job::megabytes;
use crate::splash_files::{has_splash, read_file};
use crate::splash_window;
use crate::unfinished::Unfinished;
use crate::workspace::sentence;

/// The firmware that the person chose for the radio. It was checked.
#[derive(Clone)]
pub struct Chosen {
    pub firmware: Firmware,
    /// Where it is from.
    from: SharedString,
    /// Whether the file can be for an X9E with the other kind of sticks.
    is_unsure_of_sticks: bool,
    /// For its splash screen, if that can be changed: its file, or only a name.
    splash: Option<PathBuf>,
}

/// What a write to the radio led to.
pub enum Wrote {
    Done,
    /// The radio is as it was.
    NotBegun(SharedString),
    Failed(WriteError),
}

impl Chosen {
    /// `path` is its file, or what to call one. Only for the file of a person, it
    /// can be unsure which sticks it is for.
    fn new(firmware: Firmware, from: String, path: PathBuf) -> Chosen {
        Chosen {
            splash: has_splash(&firmware).then_some(path),
            firmware,
            from: from.into(),
            is_unsure_of_sticks: false,
        }
    }

    fn title(&self) -> String {
        let version = match self.firmware.version() {
            "" => "firmware that isn’t EdgeTX’s",
            version => version,
        };
        format!("{} {version}", name(self.firmware.radio()))
    }

    fn from_file(path: PathBuf) -> Result<Chosen, String> {
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        let wrong = |why: String| format!("{file_name} can't be used: {why}");
        let bytes = read_file(&path).map_err(|error| wrong(error.to_string()))?;
        let file = FirmwareFile::open(bytes).map_err(|error| wrong(error.to_string()))?;
        let firmware = Firmware::check(file).map_err(|error| wrong(error.to_string()))?;
        let from = format!("From the file {file_name}");
        Ok(Chosen {
            is_unsure_of_sticks: firmware.radio().board == "x9e",
            ..Chosen::new(firmware, from, path.clone())
        })
    }
}

/// Writes the firmware, and remembers on disk that this was begun until all of it
/// is there. The window can be gone when it ends.
pub fn write(
    connected: &mut dyn crate::connected::Connected,
    firmware: &Firmware,
    unfinished: &Unfinished,
    progress: tx_workshop_firmware::OnProgress,
) -> Wrote {
    let radio = firmware.radio();
    let was_unfinished = unfinished.has(radio);
    if let Err(error) = unfinished.begin(firmware) {
        return Wrote::NotBegun(
            format!("The app couldn't keep a note of it, which it needs: {error}").into(),
        );
    }
    let written = connected.write(firmware, progress);
    let is_whole = match &written {
        // Only the radio's own screen says whether it has everything.
        Ok(()) => connected.way() == Way::Dfu,
        Err(error) => !error.is_changed && !was_unfinished,
    };
    if is_whole && let Err(error) = unfinished.end(radio) {
        // The window then still says that the radio isn't complete, and the person
        // can tell it otherwise.
        eprintln!("The note about the radio's firmware couldn't be removed: {error}");
    }
    match written {
        Ok(()) => Wrote::Done,
        Err(error) => Wrote::Failed(error),
    }
}

impl FirmwareWindow {
    /// Whether closing the window or the app could harm the radio.
    pub(super) fn is_writing(&self) -> bool {
        self.work.as_ref().is_some_and(|work| work.is_write)
    }

    /// Whether the radio has only a part of its firmware.
    pub(super) fn is_unfinished(&self, radio: &'static Radio) -> bool {
        self.unfinished.contains(&radio)
    }

    /// Gets the firmware in the background and chooses it.
    fn choose(
        &mut self,
        work: impl FnOnce() -> Result<Chosen, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.choose_error = None;
        let work = cx.background_spawn(async move { work() });
        self.choosing_firmware = Some(cx.spawn(async move |this, cx| {
            let chosen = work.await;
            let _ = this.update(cx, |this, cx| {
                this.choosing_firmware = None;
                match chosen {
                    Ok(chosen) => {
                        // Explain how to connect the right one.
                        if this.known.is_none() && this.work.is_none() {
                            this.chosen = chosen.firmware.radio();
                        }
                        this.new = Some(chosen);
                        this.list(cx);
                    }
                    Err(error) => this.choose_error = Some(sentence(&error)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn choose_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.is_writing() {
            self.choose(move || Chosen::from_file(path), cx);
        }
    }

    pub(super) fn choose_download(&mut self, stored: &Use, cx: &mut Context<Self>) {
        let store = self.firmwares.read(cx).store.clone();
        let stored = stored.0.clone();
        self.choose(
            move || {
                let firmware = store.open(&stored).map_err(|error| error.to_string())?;
                let from = format!("From EdgeTX's release {}", stored.release);
                let sticks = if stored.is_for_hall_sticks {
                    "-hall"
                } else {
                    ""
                };
                let (board, release) = (&stored.board, &stored.release);
                let ending = firmware.file().format().extension();
                let name = format!("{board}{sticks}-{release}.{ending}");
                Ok(Chosen::new(firmware, from, name.into()))
            },
            cx,
        );
    }

    pub(super) fn choose_copy(&mut self, copy: &Copy, cx: &mut Context<Self>) {
        let copy = copy.clone();
        self.choose(
            move || {
                let firmware = copy.open().map_err(|error| error.to_string())?;
                let from = format!("The copy from {}", copy.made_at);
                Ok(Chosen::new(firmware, from, copy.path))
            },
            cx,
        );
    }

    fn choose_unfinished(&mut self, radio: &'static Radio, cx: &mut Context<Self>) {
        let unfinished = Unfinished::new(cx);
        self.choose(
            move || {
                let firmware = unfinished.firmware(radio).ok_or(
                    "The firmware that it should get isn't on this computer any more. Choose it \
                     again",
                )?;
                let from = "What it should have got the last time".to_owned();
                let ending = firmware.file().format().extension();
                let name = format!("{}.{ending}", radio.board);
                Ok(Chosen::new(firmware, from, name.into()))
            },
            cx,
        );
    }

    fn ask_for_file(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(mut files))) => {
                    if let Some(file) = files.pop() {
                        this.choose_file(file, cx);
                    }
                }
                Ok(Err(error)) => {
                    let error = format!("Couldn't show the file picker: {error}");
                    this.choose_error = Some(error.into());
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    /// Asks before the radio gets the chosen firmware.
    fn ask_to_write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known.as_ref().and_then(|known| known.radio);
        let (Some(radio), Some(new)) = (known, self.new.clone()) else {
            return;
        };
        if self.is_busy() || new.firmware.radio() != radio || window.has_active_prompt() {
            return;
        }
        let no_unplugging = "Don't unplug the radio, and leave the app open, until it is done.";
        let has_no_copy = !self.is_unfinished(radio) && self.copied != Some(radio);
        let mut buttons = vec![PromptButton::ok("Write it")];
        let detail = if has_no_copy {
            buttons = vec![PromptButton::new("Write it without a copy")];
            if !self.cannot_copy {
                buttons.insert(0, PromptButton::ok("Save a copy first"));
            }
            let why = match self.cannot_copy {
                true => "The firmware that the radio has now can't be copied",
                false => "There is no new copy of the firmware that the radio has now",
            };
            format!("{why}, so you couldn't go back to it. {no_unplugging}")
        } else {
            format!("This replaces the radio's firmware. {no_unplugging}")
        };
        buttons.push(PromptButton::cancel("Cancel"));
        let write = buttons.len() - 2;
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Write {} to the radio?", new.title()),
            Some(&detail),
            &buttons,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = answer.await else { return };
            let _ = this.update(cx, |this, cx| {
                if answer == write {
                    this.write(new.firmware, cx);
                } else if answer < write {
                    this.copy(cx);
                }
            });
        })
        .detach();
    }

    fn write(&mut self, firmware: Firmware, cx: &mut Context<Self>) {
        let radio = firmware.radio();
        let known = self.known.as_ref();
        let Some(way) = known.filter(|known| known.radio == Some(radio)) else {
            return;
        };
        let way = way.way;
        if self.is_busy() {
            return;
        }
        let Some(mut connected) = self.connected.take() else {
            return;
        };
        self.said = None;
        let work = Work::new(true, cx);
        let mut reporter = work.reporter();
        self.work = Some(work);
        let unfinished = Unfinished::new(cx);
        let written = cx.background_spawn(async move {
            let wrote = write(&mut *connected, &firmware, &unfinished, &mut reporter);
            (connected, wrote)
        });
        cx.spawn(async move |this, cx| {
            let (connected, wrote) = written.await;
            let _ = this.update(cx, |this, cx| {
                this.timings = connected.timings();
                this.work = None;
                let is_as_before = match &wrote {
                    Wrote::NotBegun(_) => true,
                    Wrote::Failed(error) => !error.is_changed && error.error == Error::Cancelled,
                    Wrote::Done => false,
                };
                if is_as_before {
                    this.hold(connected);
                } else {
                    this.forget();
                    this.chosen = radio;
                }
                this.said = match wrote {
                    Wrote::Done => {
                        this.copied = None;
                        this.new = None;
                        Some(Said::Written { radio, way })
                    }
                    Wrote::NotBegun(problem) => Some(Said::NotWritten(problem)),
                    Wrote::Failed(error) if is_as_before => {
                        debug_assert_eq!(error.error, Error::Cancelled);
                        None
                    }
                    Wrote::Failed(error) => Some(Said::Failed(error.error)),
                };
                this.list(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// The radio works after all, or it was another one.
    fn ask_to_forget(
        &mut self,
        radio: &'static Radio,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() || window.has_active_prompt() {
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Does the {} have all of its firmware?", name(radio)),
            Some(
                "Say so only if it starts and works, for example because you wrote its firmware \
                 in another way.",
            ),
            &[
                PromptButton::new("It works"),
                PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.end_unfinished(radio, cx);
            });
        })
        .detach();
    }

    fn end_unfinished(&mut self, radio: &'static Radio, cx: &mut Context<Self>) {
        if let Err(error) = Unfinished::new(cx).end(radio) {
            self.choose_error = Some(sentence(&error));
        }
        self.list(cx);
    }

    // What it shows

    /// The radios that don't work now.
    pub(super) fn warnings(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.is_writing() {
            return Vec::new();
        }
        let failed = matches!(&self.said, Some(Said::Failed(error)) if may_need_repair(error));
        // The person is just asked about this one.
        let asked = match &self.said {
            Some(Said::Written { radio, .. }) => Some(*radio),
            _ => None,
        };
        let radios = self.unfinished.iter().enumerate();
        let radios = radios.filter(|(_, radio)| Some(**radio) != asked);
        let warnings = radios.map(|(index, radio)| {
            let radio = *radio;
            let is_chosen = (self.new.as_ref()).is_some_and(|new| new.firmware.radio() == radio);
            let actions = h_flex()
                .gap_2()
                .flex_wrap()
                .when(!is_chosen, |line| {
                    line.child(
                        Button::new(("choose-unfinished", index))
                            .small()
                            .outline()
                            .label("Choose that firmware again")
                            .debug_selector(move || format!("choose-unfinished-{index}"))
                            .disabled(self.is_busy())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_unfinished(radio, cx);
                            })),
                    )
                })
                .child(
                    Button::new(("forget-unfinished", index))
                        .small()
                        .outline()
                        .label("It works now…")
                        .debug_selector(move || format!("forget-unfinished-{index}"))
                        .disabled(self.is_busy())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.ask_to_forget(radio, window, cx);
                        })),
                );
            let warning = v_flex()
                .gap_2()
                .debug_selector(move || format!("unfinished-{index}"))
                .child(conflict(
                    format!(
                        "The {} may have only a part of its new firmware, and doesn't work until \
                         it has all of it. Its DFU mode is still there: connect it as below, and \
                         write the firmware again.",
                        name(radio)
                    ),
                    cx,
                ))
                .child(actions);
            let repair = failed && self.known.is_none() && radio == self.chosen;
            warning
                .when(repair, |warning| warning.child(self.repair(cx)))
                .into_any_element()
        });
        warnings.collect()
    }

    /// For when some memory of the radio can't even be read any more.
    fn repair(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .gap_2()
            .child(
                "If this fails each time, the radio may have memory that can't be read any more. \
                 Then start its DFU mode again and look for it to repair it. Writing first erases \
                 all of its firmware, without reading it.",
            )
            .child(
                h_flex().child(
                    Button::new("look-to-repair")
                        .small()
                        .outline()
                        .label("Look for it to repair it")
                        .debug_selector(|| "look-to-repair".into())
                        .disabled(self.is_busy())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.look(Look::ToRepair, cx);
                        })),
                ),
            )
    }

    /// The firmware to write, or what there is to choose from.
    pub(super) fn new_firmware(&self, cx: &mut Context<Self>) -> gpui::Div {
        let error = self.choose_error.clone();
        let error = error.map(|error| conflict(error, cx));
        let section = v_flex().gap_3().child(heading("New firmware"));
        let Some(new) = &self.new else {
            return section
                .child(self.offered.clone())
                .child(
                    h_flex().child(
                        Button::new("firmware-file")
                            .small()
                            .outline()
                            .label("Choose a file…")
                            .debug_selector(|| "firmware-file".into())
                            .disabled(self.choosing_firmware.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.ask_for_file(cx))),
                    ),
                )
                .children(error);
        };
        let radio = new.firmware.radio();
        let known = self.known.as_ref();
        let is_other = known.is_some_and(|known| known.radio.is_some_and(|known| known != radio));
        let can_write = known.is_some_and(|known| known.radio == Some(radio));
        let bytes = new.firmware.file().to_bytes().len() as u64;
        section
            .child(
                v_flex()
                    .debug_selector(|| "new-firmware".into())
                    .child(new.title())
                    .child(hint(format!("{}, {}", new.from, megabytes(bytes)), cx)),
            )
            .when(new.is_unsure_of_sticks, |section| {
                section.child(notice(
                    "There can be two files for the X9E, one of them for hall sticks. Nothing in \
                     a file says which one it is, so check that this is the right one.",
                    cx,
                ))
            })
            .when(is_other, |section| {
                section.child(conflict(
                    format!(
                        "This is only for the {}, and another radio is connected.",
                        name(radio)
                    ),
                    cx,
                ))
            })
            .when(known.is_none(), |section| {
                section.child(hint(
                    "Connect the radio and look for it, to write this to it.",
                    cx,
                ))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("write-firmware")
                            .small()
                            .primary()
                            .label("Write it to the radio…")
                            .debug_selector(|| "write-firmware".into())
                            .disabled(self.is_busy() || !can_write)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_to_write(window, cx);
                            })),
                    )
                    .children(new.splash.clone().map(|path| {
                        let firmware = new.firmware.clone();
                        Button::new("change-splash")
                            .small()
                            .outline()
                            .label("Change its splash screen…")
                            .debug_selector(|| "change-splash".into())
                            .disabled(self.is_busy())
                            .on_click(move |_, _, cx| {
                                let (firmware, path) = (firmware.clone(), path.clone());
                                cx.defer(|cx| splash_window::open_firmware(firmware, path, cx));
                            })
                    }))
                    .child(
                        Button::new("other-firmware")
                            .small()
                            .outline()
                            .label("Choose other firmware")
                            .debug_selector(|| "other-firmware".into())
                            .disabled(self.is_busy())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.new = None;
                                this.choose_error = None;
                                cx.notify();
                            })),
                    ),
            )
            .children(error)
    }
}

/// Whether erasing everything can help against it.
fn may_need_repair(error: &Error) -> bool {
    matches!(
        error,
        Error::NoAnswer
            | Error::Gone
            | Error::DidNotReturn
            | Error::CannotRead
            | Error::CannotWrite
            | Error::Refused(_)
            | Error::Differs(_)
            | Error::Usb(_)
    )
}

/// What to do after the radio was written.
pub fn written_text(radio: &Radio, way: Way) -> &'static str {
    match (way, radio.processor) {
        (Way::Drive, _) => {
            "The computer has sent all of the firmware. Look at the radio's own screen: leave the \
             cable in until it says that it is done."
        }
        (Way::Dfu, Processor::H7) => {
            "The new firmware is on the radio and was checked. The radio restarts by itself."
        }
        (Way::Dfu, _) => {
            "The new firmware is on the radio and was checked. Unplug the radio, and switch it on."
        }
    }
}

pub fn written(radio: &'static Radio, way: Way, cx: &mut Context<FirmwareWindow>) -> AnyElement {
    v_flex()
        .gap_2()
        .debug_selector(|| "firmware-written".into())
        .child(written_text(radio, way))
        .when(way == Way::Drive, |text| {
            text.child(
                h_flex().child(
                    Button::new("drive-is-done")
                        .small()
                        .outline()
                        .label("Its screen says that it is done")
                        .debug_selector(|| "drive-is-done".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.said = None;
                            this.end_unfinished(radio, cx);
                        })),
                ),
            )
        })
        .child(hint(
            "A card with files from another version of EdgeTX can need a newer SD card pack. The \
             Downloads window has them.",
            cx,
        ))
        .into_any_element()
}
