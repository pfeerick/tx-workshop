// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulator modules, one for each type of radio, and the list of them.

use std::path::PathBuf;

use gpui::{
    App, Context, Entity, IntoElement, ParentElement, PathPromptOptions, Render, SharedString,
    Styled, Subscription, Task, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    scroll::ScrollableElement,
    spinner::Spinner,
    v_flex,
};
use tx_workshop_model::{RadioType, TX16S_MK3};
use tx_workshop_simulator::{Firmware, ModuleStore};

use crate::download_all::{self, All, Everything, Item};
use crate::downloads::{check_line, newer_text};
use crate::job::{Reporter, megabytes};
use crate::session::{Installed, Places};
use crate::workspace::sentence;

/// The radios that the app was tried with a real card of. The others were only
/// tried with cards that their simulator made.
const TRIED_WITH_REAL_CARDS: [&RadioType; 1] = [&TX16S_MK3];

/// What is known about one radio's module.
struct Entry {
    radio: &'static RadioType,
    installed: Option<Installed>,
    /// The module once it is loaded. Loading it takes a while.
    firmware: Option<Firmware>,
    /// What is being done in the background, in words.
    busy: Option<SharedString>,
    error: Option<SharedString>,
    /// Counts new and removed modules, so that one that was being loaded
    /// meanwhile isn't taken for the current one.
    changes: u64,
    /// Whether the server had another one when the app last asked.
    has_newer: Option<bool>,
    /// The app asked, but doesn't know which version is here.
    is_unknown: bool,
}

/// A module to get, and [`Entry::changes`] when the app looked for it.
#[derive(Clone)]
pub struct Wanted(&'static RadioType, u64);

pub struct Simulators {
    places: Places,
    is_checking: bool,
    /// Why the app doesn't know whether there are newer ones.
    check_error: Option<SharedString>,
    all: All<Wanted>,
    entries: Vec<Entry>,
}

impl Simulators {
    pub fn new(cx: &App) -> Simulators {
        let places = cx.global::<Places>().clone();
        let entries = (RadioType::ALL.iter().copied())
            .map(|radio| Entry {
                installed: places.installed(radio),
                radio,
                firmware: None,
                busy: None,
                error: None,
                changes: 0,
                has_newer: None,
                is_unknown: false,
            })
            .collect();
        Simulators {
            places,
            is_checking: false,
            check_error: None,
            all: All::default(),
            entries,
        }
    }

    fn entry(&self, radio: &RadioType) -> &Entry {
        let entry = self.entries.iter().find(|entry| entry.radio == radio);
        entry.expect("there is an entry for every radio")
    }

    fn entry_mut(&mut self, radio: &RadioType) -> &mut Entry {
        let entry = self.entries.iter_mut().find(|entry| entry.radio == radio);
        entry.expect("there is an entry for every radio")
    }

    pub fn has(&self, radio: &RadioType) -> bool {
        self.entry(radio).installed.is_some()
    }

    pub fn installed(&self, radio: &RadioType) -> Option<&Installed> {
        self.entry(radio).installed.as_ref()
    }

    pub fn busy(&self, radio: &RadioType) -> Option<SharedString> {
        self.entry(radio).busy.clone()
    }

    pub fn error(&self, radio: &RadioType) -> Option<SharedString> {
        self.entry(radio).error.clone()
    }

    /// The module if it is loaded already, and what to give
    /// [`keep`](Self::keep) if it isn't.
    pub fn firmware(&self, radio: &RadioType) -> (Option<Firmware>, u64) {
        let entry = self.entry(radio);
        (entry.firmware.clone(), entry.changes)
    }

    /// Keeps a module that was loaded, unless there has been another since.
    pub fn keep(&mut self, radio: &RadioType, firmware: &Firmware, changes: u64) {
        let entry = self.entry_mut(radio);
        if entry.changes == changes {
            entry.firmware = Some(firmware.clone());
        }
    }

    pub fn download(&mut self, radio: &'static RadioType, cx: &mut Context<Self>) {
        self.install(
            radio,
            "Downloading the module and trying it",
            |store| {
                let go_on = &mut |_| std::ops::ControlFlow::Continue(());
                store.download(radio.simulator_address, go_on)
            },
            cx,
        );
    }

    /// Asks for a file, and installs it.
    pub fn choose(
        &mut self,
        radio: &'static RadioType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(files))) => {
                    if let Some(file) = files.into_iter().next() {
                        this.import(radio, file, cx);
                    }
                }
                Ok(Err(error)) => {
                    let text = format!("Couldn't show the file picker: {error}");
                    this.entry_mut(radio).error = Some(text.into());
                    cx.notify();
                }
                Ok(Ok(None)) | Err(_) => {}
            });
        })
        .detach();
    }

    pub fn import(&mut self, radio: &'static RadioType, file: PathBuf, cx: &mut Context<Self>) {
        self.install(
            radio,
            "Trying the module",
            move |store| store.import(&file),
            cx,
        );
    }

    /// A radio that is on keeps running with the module that it has.
    fn install(
        &mut self,
        radio: &'static RadioType,
        what: &'static str,
        fetch: impl FnOnce(&ModuleStore) -> tx_workshop_simulator::Result<PathBuf> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.entry(radio).busy.is_some() {
            return;
        }
        let work = self.try_out(radio, what, fetch, true, cx);
        cx.spawn(async move |this, cx| {
            if let Err(error) = work.await {
                let _ = this.update(cx, |this, cx| {
                    this.entry_mut(radio).error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// `is_used_soon` keeps the module loaded, which takes memory.
    fn try_out(
        &mut self,
        radio: &'static RadioType,
        what: &'static str,
        fetch: impl FnOnce(&ModuleStore) -> tx_workshop_simulator::Result<PathBuf> + Send + 'static,
        is_used_soon: bool,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let entry = self.entry_mut(radio);
        entry.busy = Some(what.into());
        entry.error = None;
        cx.notify();
        let places = self.places.clone();
        let work = cx.background_spawn(async move {
            let result = places.install(radio, fetch);
            (result, places.installed(radio))
        });
        cx.spawn(async move |this, cx| {
            let (result, installed) = work.await;
            let updated = this.update(cx, |this, cx| {
                let entry = this.entry_mut(radio);
                entry.busy = None;
                entry.installed = installed;
                cx.notify();
                let firmware = result?;
                entry.changes += 1;
                (entry.has_newer, entry.is_unknown) = (None, false);
                entry.firmware = is_used_soon.then_some(firmware);
                Ok(())
            });
            // The app is closing if it isn't there any more.
            updated.unwrap_or(Ok(()))
        })
    }

    /// The number of modules on this computer, and their size.
    pub fn size(&self) -> (usize, u64) {
        let installed = self.entries.iter().filter_map(|e| e.installed.as_ref());
        installed.fold((0, 0), |(count, bytes), module| {
            (count + 1, bytes + module.bytes)
        })
    }

    /// Asks the server whether it has newer modules than those that are here.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        let installed = self.entries.iter().filter(|e| e.installed.is_some());
        let asked: Vec<_> = installed
            .map(|entry| (entry.radio, entry.changes))
            .collect();
        if self.is_checking || asked.is_empty() {
            return;
        }
        self.is_checking = true;
        self.check_error = None;
        cx.notify();
        let places = self.places.clone();
        let work = cx.background_spawn(async move {
            let ask = |(radio, changes): (&'static RadioType, u64)| {
                let newer = places.store(radio).has_newer(radio.simulator_address)?;
                Ok((radio, changes, newer))
            };
            let answers = asked.into_iter().map(ask);
            answers.collect::<tx_workshop_simulator::Result<Vec<_>>>()
        });
        cx.spawn(async move |this, cx| {
            let answers = work.await;
            let _ = this.update(cx, |this, cx| {
                this.is_checking = false;
                match answers {
                    Ok(answers) => {
                        for (radio, changes, newer) in answers {
                            let entry = this.entry_mut(radio);
                            if entry.changes == changes {
                                entry.has_newer = newer;
                                entry.is_unknown = newer.is_none();
                            }
                        }
                    }
                    Err(error) => this.check_error = Some(error.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn remove(&mut self, radio: &'static RadioType, cx: &mut Context<Self>) {
        if self.entry(radio).busy.is_some() {
            return;
        }
        let result = self.places.store(radio).remove();
        let installed = self.places.installed(radio);
        let entry = self.entry_mut(radio);
        entry.changes += 1;
        (entry.has_newer, entry.is_unknown) = (None, false);
        entry.firmware = None;
        entry.installed = installed;
        entry.error = result.err().map(|error| error.to_string().into());
        cx.notify();
    }
}

impl Everything for Simulators {
    type What = Wanted;
    const ONE: &'static str = "simulator";
    const SIZE: &'static str = "5 to 7 MB each";

    fn all(&self) -> &All<Wanted> {
        &self.all
    }

    fn all_mut(&mut self) -> &mut All<Wanted> {
        &mut self.all
    }

    fn is_working(&self) -> bool {
        false
    }

    /// A module from a file stays, because nobody knows whether the server's is
    /// newer.
    fn find(
        &mut self,
        reporter: Reporter,
        cx: &mut Context<Self>,
    ) -> Task<Result<Vec<Item<Wanted>>, SharedString>> {
        let entries = self.entries.iter().filter(|entry| entry.busy.is_none());
        let entries: Vec<_> = entries
            .map(|entry| (entry.radio, entry.changes, entry.installed.is_some()))
            .collect();
        let places = self.places.clone();
        cx.background_spawn(async move {
            let mut items = Vec::new();
            for (radio, changes, is_here) in entries {
                if reporter.report(0, None).is_break() {
                    break;
                }
                if is_here {
                    let newer = places.store(radio).has_newer(radio.simulator_address);
                    if newer.map_err(|error| sentence(&error))? != Some(true) {
                        continue;
                    }
                }
                items.push(Item {
                    what: Wanted(radio, changes),
                    name: radio.name.into(),
                    bytes: None,
                });
            }
            Ok(items)
        })
    }

    fn get(
        &mut self,
        Wanted(radio, changes): Wanted,
        reporter: Reporter,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let entry = self.entry(radio);
        if entry.changes != changes {
            // The person got or removed it meanwhile.
            return Task::ready(Ok(()));
        }
        if entry.busy.is_some() {
            return Task::ready(Err("It is being downloaded already.".into()));
        }
        let is_loaded = entry.firmware.is_some();
        self.try_out(
            radio,
            "Downloading the module and trying it",
            move |store| {
                store.download(radio.simulator_address, &mut |step| {
                    reporter.report(step.received, step.expected)
                })
            },
            is_loaded,
            cx,
        )
    }
}

/// The list of radios with what can be done about each one's module.
pub struct SimulatorsView {
    simulators: Entity<Simulators>,
    /// Those with a module first. They stay where they are while the list is
    /// open.
    radios: Vec<&'static RadioType>,
    _observer: Subscription,
}

impl SimulatorsView {
    pub fn new(simulators: Entity<Simulators>, cx: &mut Context<Self>) -> SimulatorsView {
        let mut radios = RadioType::ALL.to_vec();
        radios.sort_by_key(|radio| !simulators.read(cx).has(radio));
        SimulatorsView {
            radios,
            _observer: cx.observe(&simulators, |_, _, cx| cx.notify()),
            simulators,
        }
    }

    fn row(&self, entry: &Entry, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let radio = entry.radio;
        let is_working = entry.busy.is_some();
        let is_busy = is_working || self.simulators.read(cx).all.is_busy();
        let status = match (&entry.busy, &entry.installed) {
            (Some(busy), _) => format!("{busy}…"),
            (None, Some(installed)) => {
                let newer = match entry.is_unknown {
                    true => ". Update it once, and the app can tell when there is a newer one",
                    false => newer_text(entry.has_newer),
                };
                format!("{installed}, {}{newer}", megabytes(installed.bytes))
            }
            (None, None) => "Not installed".into(),
        };
        let is_tested = TRIED_WITH_REAL_CARDS.contains(&radio);
        let button = |action: &'static str, label: &'static str| {
            Button::new(SharedString::from(format!("{action}-{}", radio.board)))
                .small()
                .label(label)
                .accessibility_label(format!("{label}, {}", radio.name))
                .debug_selector(|| format!("{action}-{}", radio.board))
                .disabled(is_busy)
        };
        let act = |act: fn(&mut Simulators, &'static RadioType, &mut Context<Simulators>)| {
            let simulators = self.simulators.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                simulators.update(cx, |simulators, cx| act(simulators, radio, cx));
            }
        };
        let simulators = self.simulators.clone();
        let choose = button("choose", "Choose a file").outline().on_click(
            move |_, window: &mut Window, cx: &mut App| {
                simulators.update(cx, |simulators, cx| simulators.choose(radio, window, cx));
            },
        );
        let buttons = if entry.installed.is_some() {
            vec![
                button("download", "Update")
                    .map(|button| match entry.has_newer {
                        Some(true) => button.primary(),
                        _ => button.outline(),
                    })
                    .disabled(is_busy || entry.has_newer == Some(false))
                    .on_click(act(Simulators::download)),
                choose,
                (button("remove", "Remove").outline()).on_click(act(Simulators::remove)),
            ]
        } else {
            vec![
                (button("download", "Download").primary()).on_click(act(Simulators::download)),
                choose,
            ]
        };
        v_flex()
            .gap_2()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(radio.name),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .when(is_working, |status| {
                                        status.child(Spinner::new().xsmall())
                                    })
                                    .child(div().flex_1().min_w_0().child(status)),
                            )
                            .when(!is_tested, |names| {
                                names.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("Only tested with the simulator"),
                                )
                            }),
                    )
                    .children(buttons),
            )
            .children(entry.error.clone().map(|error| {
                div()
                    .p_2()
                    .rounded(theme.radius)
                    .bg(theme.danger.opacity(0.12))
                    .child(error)
            }))
    }
}

impl Render for SimulatorsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let simulators = self.simulators.read(cx);
        let entries = self.radios.iter().map(|radio| simulators.entry(radio));
        let rows: Vec<_> = entries.map(|entry| self.row(entry, cx)).collect();
        let (is_checking, check_error) = (simulators.is_checking, simulators.check_error.clone());
        let label = "Download all simulators";
        let about = "One for each type of radio. The app tries each one, which takes a while.";
        let all = download_all::part(&self.simulators, label, about, |_, _| {}, cx);
        let page = v_flex()
            .gap_3()
            .max_w(px(680.))
            .child(
                "To simulate a radio, the app needs EdgeTX's simulator module for it. It is the \
                 radio's real firmware. The EdgeTX project makes these modules, under the GPL \
                 version 2, and they aren't part of TX Workshop.",
            )
            .child(check_line(
                &self.simulators,
                is_checking,
                check_error,
                Simulators::check,
                cx,
            ))
            .child(all)
            .child(v_flex().children(rows))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        "Downloads come from sim.edgetx.org and are 5 to 7 MB each. EdgeTX \
                         rebuilds them every night. The app keeps yours until a new one has \
                         started properly.",
                    ),
            );
        let page = div().size_full().text_sm().p_4().child(page);
        page.overflow_y_scrollbar()
    }
}
