// SPDX-License-Identifier: GPL-3.0-or-later

//! The page of a transmitter in the app's settings. Changes count at once.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, ParentElement, PathPromptOptions,
    PromptButton, PromptLevel, Render, SharedString, Styled, Subscription, Window, div, prelude::*,
    px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState},
    radio::{Radio, RadioGroup},
    select::Select,
    v_flex,
};
use tx_workshop_model::{Card, Error, NewCard, RadioType};

use crate::app::in_main_window;
use crate::backups::{self, BackupChoice};
use crate::form::{self, Choice, Choices, hint, labelled};
use crate::preferences::{self, Preferences};
use crate::profile::{self, Lists, Part, differences, warning};
use crate::session::Places;
use crate::transmitters::{self, MAX_NAME, NAME_LIMIT, Transmitter};
use crate::workspace::sentence;

/// The transmitter isn't in the list any more.
pub struct Removed;

pub struct TransmitterForm {
    /// As it is in the list.
    transmitter: Transmitter,
    name: Entity<InputState>,
    /// To choose the type of radio, before there is a card.
    radios: Option<Choices<&'static RadioType>>,
    /// `None` for a radio that the app doesn't know.
    lists: Option<Lists>,
    /// What the card has now, if it is there.
    on_card: Option<NewCard>,
    has_card: bool,
    error: Option<SharedString>,
    /// A chosen folder is being read.
    reading: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Removed> for TransmitterForm {}

impl TransmitterForm {
    pub fn new(
        transmitter: Transmitter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TransmitterForm {
        let name = cx.new(|cx| {
            form::text_state(transmitter.name.clone(), Some(NAME_LIMIT), window, cx)
                .placeholder(transmitter.usual_name())
        });
        let mut subscriptions = vec![cx.subscribe(&name, |this, name, event, cx| {
            if let InputEvent::Change = event {
                let name = name.read(cx).value().trim().to_owned();
                if name.chars().count() <= MAX_NAME {
                    this.change(|transmitter| transmitter.name = name, cx);
                }
            }
        })];
        let radios = (!transmitter.has_folder()).then(|| {
            let mut all = RadioType::ALL.to_vec();
            all.sort_by_key(|radio| radio.name.to_lowercase());
            let all = all.into_iter().map(|radio| Choice::new(radio.name, radio));
            let radios = form::select(all, transmitter.radio(), true, window, cx);
            subscriptions.push(
                cx.subscribe_in(&radios, window, |this, _, event, window, cx| {
                    if let gpui_component::select::SelectEvent::Confirm(Some(radio)) = event {
                        this.choose_radio(radio, window, cx);
                    }
                }),
            );
            radios
        });
        let mut this = TransmitterForm {
            transmitter,
            name,
            radios,
            lists: None,
            on_card: None,
            has_card: false,
            error: None,
            reading: false,
            _subscriptions: subscriptions,
        };
        this.make_lists(window, cx);
        this.read_card(window, cx);
        this
    }

    pub fn transmitter(&self) -> &Transmitter {
        &self.transmitter
    }

    /// What a new card starts with.
    fn values(&self, cx: &App) -> Option<NewCard> {
        let radio = self.transmitter.radio()?;
        let own = self.transmitter.defaults.clone();
        let own = own.or_else(|| self.on_card.clone());
        Some(own.unwrap_or_else(|| cx.global::<Preferences>().new_card(radio)))
    }

    fn make_lists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lists = self.transmitter.radio().and_then(|radio| {
            let values = self.values(cx)?;
            let choose = |this: &mut Self, part, from: &NewCard, cx: &mut Context<Self>| {
                let Some(mut values) = this.values(cx) else {
                    return;
                };
                profile::change(&mut values, part, from);
                this.change(|transmitter| transmitter.defaults = Some(values), cx);
            };
            Some(Lists::new(radio, &values, window, cx, choose))
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Transmitter), cx: &mut Context<Self>) {
        let old = self.transmitter.clone();
        change(&mut self.transmitter);
        if self.transmitter != old {
            let list = &cx.global::<Places>().transmitters;
            match transmitters::change(list, &old, Some(self.transmitter.clone())) {
                Ok(()) => self.error = None,
                Err(error) => {
                    self.error = Some(format!("This change wasn't saved: {error}").into());
                }
            }
            cx.set_global(transmitters::Changed);
        }
        cx.notify();
    }

    fn choose_radio(
        &mut self,
        radio: &'static RadioType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The way the person holds the sticks doesn't depend on the radio.
        let usual = cx.global::<Preferences>().new_card(radio);
        let mode = self
            .values(cx)
            .map_or(usual.stick_mode, |now| now.stick_mode);
        let defaults = NewCard {
            stick_mode: mode,
            ..usual
        };
        self.change(
            |transmitter| {
                transmitter.board = Some(radio.board.to_owned());
                transmitter.defaults = Some(defaults);
            },
            cx,
        );
        self.name.update(cx, |name, cx| {
            name.set_placeholder(radio.name, window, cx);
        });
        self.make_lists(window, cx);
    }

    /// Looks what the card has now.
    fn read_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.transmitter.has_folder() {
            return;
        }
        let transmitter = self.transmitter.clone();
        let read = cx.background_spawn(async move {
            let settings = Card::open(&transmitter.folder).and_then(|card| card.radio_settings());
            let settings = settings.ok()?;
            let is_its = transmitters::board(&settings) == transmitter.board;
            is_its.then(|| NewCard::on_card(&settings))
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.has_card = found.is_some();
                this.on_card = found.flatten();
                if this.transmitter.defaults.is_none() {
                    this.make_lists(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(mut folders))) => {
                    if let Some(folder) = folders.pop() {
                        this.use_folder(folder, window, cx);
                    }
                }
                Ok(Err(error)) => {
                    this.error = Some(format!("Couldn't show the folder picker: {error}").into());
                    cx.notify();
                }
                Ok(Ok(None)) | Err(_) => {}
            });
        })
        .detach();
    }

    /// Takes a folder if it has a card of the same type of radio, or none yet.
    pub fn use_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.reading = true;
        self.error = None;
        cx.notify();
        let read = cx.background_spawn(async move {
            let board = transmitters::card_board(&folder);
            (folder, board)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (folder, board) = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading = false;
                cx.notify();
                let known = this.transmitter.board.clone();
                let board = match (board, known) {
                    (Ok(Some(there)), Some(known)) if there != known => {
                        let there = transmitters::radio_name(&there);
                        let known = transmitters::radio_name(&known);
                        this.error = Some(
                            format!(
                                "That card is from a {there}, and this transmitter is a {known}. \
                                 Open the card to add it as another transmitter."
                            )
                            .into(),
                        );
                        return;
                    }
                    (Ok(board), _) => board,
                    // A place for its first card.
                    (Err(Error::NotACard(_)), Some(known)) => Some(known),
                    (Err(error), _) => {
                        this.error = Some(sentence(&error));
                        return;
                    }
                };
                let folder = std::path::absolute(&folder).unwrap_or(folder);
                let list = transmitters::read(&cx.global::<Places>().transmitters);
                let is_there = |other: &&Transmitter| {
                    !other.is_same(&this.transmitter)
                        && other.folder == folder
                        && other.board == board
                };
                if let Some(other) = list.iter().find(is_there) {
                    let text = format!("{} has this folder already.", other.label());
                    this.error = Some(text.into());
                    return;
                }
                this.change(
                    |transmitter| {
                        transmitter.board = board;
                        transmitter.folder = folder;
                    },
                    cx,
                );
                this.radios = None;
                (this.has_card, this.on_card) = (false, None);
                this.make_lists(window, cx);
                this.read_card(window, cx);
            });
        })
        .detach();
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Remove “{}” from the list?", self.transmitter.label()),
            Some("This forgets what you chose for it here. Its card and its backups stay."),
            &[PromptButton::new("Remove"), PromptButton::cancel("Cancel")],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                let list = &cx.global::<Places>().transmitters;
                if let Err(error) = transmitters::change(list, &this.transmitter, None) {
                    this.error = Some(format!("It wasn't removed: {error}").into());
                    cx.notify();
                    return;
                }
                cx.emit(Removed);
                cx.set_global(transmitters::Changed);
            });
        })
        .detach();
    }

    // What it looks like

    fn card(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_folder = self.transmitter.has_folder();
        let folder = match has_folder {
            true => self.transmitter.folder.display().to_string(),
            false => "No card yet".to_owned(),
        };
        let (transmitter, new) = (self.transmitter.clone(), self.transmitter.clone());
        let buttons = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("choose-folder")
                    .small()
                    .outline()
                    .label(if has_folder {
                        "Change…"
                    } else {
                        "Choose a folder…"
                    })
                    .loading(self.reading)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            )
            .when(self.has_card, |line| {
                line.child(
                    Button::new("open-its-card")
                        .small()
                        .outline()
                        .label("Open it")
                        .debug_selector(|| "open-its-card".into())
                        .on_click(move |_, _, cx| {
                            let transmitter = transmitter.clone();
                            in_main_window(cx, |main, window, cx| {
                                main.open_card_of(transmitter, window, cx);
                            });
                        }),
                )
            })
            .when(
                !self.has_card && self.transmitter.radio().is_some(),
                |line| {
                    line.child(
                        Button::new("make-its-card")
                            .small()
                            .outline()
                            .label("Make a new card…")
                            .debug_selector(|| "make-its-card".into())
                            .on_click(move |_, _, cx| {
                                let transmitter = new.clone();
                                in_main_window(cx, |main, window, cx| {
                                    main.make_transmitter(Some(transmitter), window, cx);
                                });
                            }),
                    )
                },
            );
        let about = match (has_folder, self.has_card) {
            (true, true) => None,
            (true, false) => Some("This transmitter's card isn't there now."),
            (false, _) => Some(
                "Choose the folder of the radio's SD card when you have it. If you open a card of \
                 this type of radio that isn't in the list yet, it goes here too.",
            ),
        };
        labelled(
            "Card folder",
            v_flex().gap_2().child(div().child(folder)).child(buttons),
            cx,
        )
        .children(about.map(|text| hint(text, cx)))
        .into_any_element()
    }

    /// What a new card starts with, and what the card has instead.
    fn defaults(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (radio, lists) = (self.transmitter.radio()?, self.lists.as_ref()?);
        let width = px(235.);
        let mode = Select::new(&lists.stick_mode)
            .small()
            .w_full()
            .accessibility_label("Stick mode");
        let order = Select::new(&lists.channel_order)
            .small()
            .w(width)
            .accessibility_label("Channel order");
        let module = Select::new(&lists.internal_module)
            .small()
            .w(width)
            .accessibility_label("Internal module");
        let values = self.values(cx)?;
        let parts = (self.on_card.as_ref()).map(|on_card| (on_card, differences(&values, on_card)));
        let differs = parts.filter(|(_, parts)| !parts.is_empty());
        let differs = differs.map(|(on_card, parts)| {
            let lines = parts.iter().map(|part| {
                let text = part.text(on_card, radio);
                div().child(format!("{}: {text}", part.label()))
            });
            let lines: Vec<_> = lines.collect();
            let notes = parts.iter().map(|part| hint(warning(*part), cx));
            let notes: Vec<_> = notes.collect();
            let (on_card, to_card) = (on_card.clone(), values.clone());
            let transmitter = self.transmitter.clone();
            v_flex()
                .gap_2()
                .p_3()
                .rounded(cx.theme().radius)
                .bg(cx.theme().warning.opacity(0.12))
                .debug_selector(|| "card-differs".into())
                .child("The card has other values, and the radio uses those:")
                .children(lines)
                .children(notes)
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("take-from-card")
                                .small()
                                .outline()
                                .label("Use the card's here")
                                .debug_selector(|| "take-from-card".into())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let values = on_card.clone();
                                    this.change(|own| own.defaults = Some(values), cx);
                                    this.make_lists(window, cx);
                                })),
                        )
                        .child(
                            Button::new("put-on-card")
                                .small()
                                .outline()
                                .label("Put these on the card…")
                                .debug_selector(|| "put-on-card".into())
                                .on_click(move |_, _, cx| {
                                    let (transmitter, values) =
                                        (transmitter.clone(), to_card.clone());
                                    let parts = parts.clone();
                                    in_main_window(cx, |main, window, cx| {
                                        main.put_on_card(transmitter, values, parts, window, cx);
                                    });
                                }),
                        ),
                )
        });
        let body = v_flex()
            .gap_4()
            .child(heading("For a new card"))
            // A radio for cars has no sticks to swap.
            .when(!radio.is_for_cars(), |part| {
                part.child(labelled(Part::StickMode.label(), mode, cx))
            })
            .child(
                form::row()
                    .child(labelled(Part::ChannelOrder.label(), order, cx))
                    .child(labelled(Part::InternalModule.label(), module, cx)),
            )
            .child(hint(
                "A new card for this transmitter starts with these. A card that has settings \
                 already keeps its own.",
                cx,
            ))
            .children(differs);
        Some(body.into_any_element())
    }

    fn backups(&self, cx: &mut Context<Self>) -> AnyElement {
        let own = self.transmitter.backups.clone();
        let choices = RadioGroup::vertical("which-backups")
            .flex_none()
            .gap_1p5()
            .child(
                Radio::new("general")
                    .label("As chosen under General")
                    .debug_selector(|| "backups-general".into()),
            )
            .child(
                Radio::new("own")
                    .label("Its own choice")
                    .debug_selector(|| "backups-own".into()),
            )
            .selected_index(Some(usize::from(own.is_some())))
            .on_change(cx.listener(|this, chosen: &usize, _, cx| {
                let usual = cx.global::<Preferences>().backups.clone();
                this.change(|own| own.backups = (*chosen == 1).then_some(usual), cx);
            }));
        let controls = own.map(|own| backups::controls(&own, Self::set_backups, cx));
        v_flex()
            .gap_4()
            .child(heading("Backups"))
            .child(choices)
            .children(controls)
            .into_any_element()
    }

    fn set_backups(
        &mut self,
        choice: Result<BackupChoice, String>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            Ok(choice) => {
                if let Some(folder) = &choice.folder {
                    preferences::remember_backups(folder, cx);
                }
                self.change(|own| own.backups = Some(choice), cx);
            }
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }
}

pub fn heading(text: &'static str) -> gpui::Div {
    div().font_weight(gpui::FontWeight::SEMIBOLD).child(text)
}

impl Render for TransmitterForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let radio = match &self.radios {
            Some(radios) => Select::new(radios)
                .small()
                .w(px(235.))
                .accessibility_label("Radio")
                .into_any_element(),
            None => {
                let radio = self
                    .transmitter
                    .board
                    .as_deref()
                    .map(transmitters::radio_name);
                let radio = radio.unwrap_or_else(|| "Not known until you open it".into());
                div().child(radio).into_any_element()
            }
        };
        let name = Input::new(&self.name).small().aria_label("Name");
        let name = form::paste_what_fits(name, &self.name, NAME_LIMIT);
        let (card, defaults, backups) = (self.card(cx), self.defaults(cx), self.backups(cx));
        v_flex()
            .gap_5()
            .text_sm()
            .children(self.error.clone().map(|error| form::conflict(error, cx)))
            .child(
                form::row()
                    .child(
                        labelled("Name", name, cx)
                            .w(px(235.))
                            .debug_selector(|| "transmitter-name".into()),
                    )
                    .child(labelled("Radio", radio, cx).debug_selector(|| "its-radio".into())),
            )
            .child(card)
            .children(defaults)
            .child(backups)
            .child(
                h_flex().child(
                    Button::new("remove-transmitter")
                        .small()
                        .danger()
                        .outline()
                        .label("Remove from the list…")
                        .disabled(self.reading)
                        .debug_selector(|| "remove-transmitter".into())
                        .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx))),
                ),
            )
    }
}
