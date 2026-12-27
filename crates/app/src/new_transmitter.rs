// SPDX-License-Identifier: GPL-3.0-or-later

//! The form for a transmitter without a card. The simulated radio makes a card
//! for it.

use std::path::{Path, PathBuf};

use gpui::{
    Context, Entity, EventEmitter, IntoElement, ParentElement, PathPromptOptions, Render,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    select::Select,
    v_flex,
};
use tx_workshop_model::{ModuleType, NewCard, RadioType, STICK_MODES, T15};
use tx_workshop_packs::{FolderKind, StoredPack, folder_kind};

use crate::form::{self, Choice, Choices, hint, labelled};
use crate::packs::{self, Packs, language_name};
use crate::packs_view::tick;
use crate::session::{self, Places};
use crate::simulators::Simulators;
use crate::transmitters::{self, NAME_LIMIT, Transmitter};

pub enum NewEvent {
    /// Its card is made, and it is in the list.
    Made(Transmitter),
    Cancelled,
}

pub struct NewTransmitterForm {
    simulators: Entity<Simulators>,
    packs: Entity<Packs>,
    /// The packs that go on the new card.
    ticked: Vec<StoredPack>,
    name: Entity<InputState>,
    radio: &'static RadioType,
    choices: NewCard,
    /// The app's own folder for cards, if the person hasn't chosen another one.
    folder: Option<PathBuf>,
    /// That one isn't empty, and isn't a radio's card.
    has_other_files: bool,
    /// A place in the app's own folder that is free.
    usual_folder: PathBuf,
    error: Option<SharedString>,
    /// The card is being made.
    busy: bool,
    radios: Choices<&'static RadioType>,
    stick_mode: Choices<u8>,
    channel_order: Choices<u8>,
    internal_module: Choices<Option<ModuleType>>,
    _general: Vec<Subscription>,
    /// Those of the lists that depend on the radio.
    lists: Vec<Subscription>,
}

impl EventEmitter<NewEvent> for NewTransmitterForm {}

/// A folder in `cards` that isn't there yet, with a name like `wanted`.
fn free_folder(cards: &Path, wanted: &str) -> PathBuf {
    // Windows has the longest list of letters that it refuses.
    let refused = |letter: char| letter.is_control() || r#"<>:"/\|?*"#.contains(letter);
    let name: String = wanted.replace(refused, " ");
    // It doesn't take a dot or space at the end either.
    let name = name.trim().trim_matches('.').trim();
    let name = if name.is_empty() { "Card" } else { name };
    let numbered = (2..).map(|number| cards.join(format!("{name} {number}")));
    let mut folders = std::iter::once(cards.join(name)).chain(numbered);
    let free = folders.find(|folder| folder.symlink_metadata().is_err());
    free.expect("the numbers don't end")
}

type Lists = (Choices<u8>, Choices<u8>, Choices<Option<ModuleType>>);

/// The lists for a radio, with what `choices` has.
fn lists(
    radio: &RadioType,
    choices: &NewCard,
    window: &mut Window,
    cx: &mut Context<NewTransmitterForm>,
) -> Lists {
    let modes = (0..).zip(STICK_MODES);
    let modes = modes.map(|(mode, label)| Choice::new(label, mode));
    let orders = (0..).zip(NewCard::channel_orders(radio));
    let orders = orders.map(|(order, label)| Choice::new(label, order));
    let modules = radio.internal_modules().iter();
    let modules = modules.map(|module| {
        let label = match module {
            ModuleType::Crossfire => "CRSF (or ExpressLRS)",
            module => module.label(),
        };
        Choice::new(label, Some(*module))
    });
    let modules = modules.chain([Choice::new("None", None)]);
    (
        form::select(modes, Some(choices.stick_mode), false, window, cx),
        form::select(orders, Some(choices.channel_order), true, window, cx),
        form::select(modules, Some(choices.internal_module), false, window, cx),
    )
}

fn list_subscriptions(
    (modes, orders, modules): &Lists,
    cx: &mut Context<NewTransmitterForm>,
) -> Vec<Subscription> {
    vec![
        form::on_choice(modes, cx, |this, mode, _| this.choices.stick_mode = mode),
        form::on_choice(orders, cx, |this, order, _| {
            this.choices.channel_order = order;
        }),
        form::on_choice(modules, cx, |this, module, _| {
            this.choices.internal_module = module;
        }),
    ]
}

impl NewTransmitterForm {
    pub fn new(
        simulators: Entity<Simulators>,
        packs: Entity<Packs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NewTransmitterForm {
        // Most likely one that the person has a simulator for.
        let mut radios = RadioType::ALL.iter().copied();
        let radio = radios.find(|radio| simulators.read(cx).has(radio));
        let radio = radio.unwrap_or(&T15);
        let choices = NewCard::usual(radio);
        let name = cx.new(|cx| {
            form::text_state(String::new(), Some(NAME_LIMIT), window, cx).placeholder(radio.name)
        });
        let mut radios = RadioType::ALL.to_vec();
        radios.sort_by_key(|radio| radio.name.to_lowercase());
        let radios = radios.iter().map(|radio| Choice::new(radio.name, *radio));
        let radios = form::select(radios, Some(radio), true, window, cx);
        let made = lists(radio, &choices, window, cx);
        let general = vec![
            cx.observe(&simulators, |_, _, cx| cx.notify()),
            cx.subscribe(&name, |this, _, event, cx| {
                if let InputEvent::Change = event {
                    this.look_for_folder(cx);
                }
            }),
            cx.subscribe_in(&radios, window, |this, _, event, window, cx| {
                if let gpui_component::select::SelectEvent::Confirm(Some(radio)) = event {
                    this.choose_radio(radio, window, cx);
                }
            }),
        ];
        let lists = list_subscriptions(&made, cx);
        let (stick_mode, channel_order, internal_module) = made;
        let mut this = NewTransmitterForm {
            simulators,
            packs,
            ticked: Vec::new(),
            name,
            radio,
            choices,
            folder: None,
            has_other_files: false,
            usual_folder: PathBuf::new(),
            error: None,
            busy: false,
            radios,
            stick_mode,
            channel_order,
            internal_module,
            _general: general,
            lists,
        };
        this.tick_packs(cx);
        this.look_for_folder(cx);
        this
    }

    fn choose_radio(
        &mut self,
        radio: &'static RadioType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.radio = radio;
        self.error = None;
        // The way the person holds the sticks doesn't depend on the radio.
        self.choices = NewCard {
            stick_mode: self.choices.stick_mode,
            ..NewCard::usual(radio)
        };
        let made = lists(radio, &self.choices, window, cx);
        self.lists = list_subscriptions(&made, cx);
        (self.stick_mode, self.channel_order, self.internal_module) = made;
        self.tick_packs(cx);
        self.name.update(cx, |name, cx| {
            name.set_placeholder(radio.name, window, cx);
        });
        self.look_for_folder(cx);
    }

    /// A new radio speaks English, so other voices are for the person to tick.
    fn tick_packs(&mut self, cx: &mut Context<Self>) {
        self.ticked.clear();
        for pack in self.packs.read(cx).for_radio(self.radio.board) {
            if pack.language().is_none_or(|language| language == "en") {
                tick(&mut self.ticked, &pack);
            }
        }
    }

    fn typed_name(&self, cx: &Context<Self>) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn look_for_folder(&mut self, cx: &mut Context<Self>) {
        let name = self.typed_name(cx);
        let name = if name.is_empty() {
            self.radio.name
        } else {
            &name
        };
        self.usual_folder = free_folder(&cx.global::<Places>().cards, name);
        cx.notify();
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
            let _ = this.update(cx, |this, cx| {
                match chosen {
                    Ok(Ok(Some(mut folders))) => {
                        this.folder = folders.pop();
                        let kind = this.folder.as_deref().map(folder_kind);
                        this.has_other_files = matches!(kind, Some(Ok(FolderKind::Other)));
                        this.error = None;
                    }
                    Ok(Err(error)) => {
                        let text = format!("Couldn't show the folder picker: {error}");
                        this.error = Some(text.into());
                    }
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        let name = self.typed_name(cx);
        let radio = self.radio;
        let (firmware, changes) = self.simulators.read(cx).firmware(radio);
        let places = cx.global::<Places>().clone();
        let choices = self.choices.clone();
        let packs = self.ticked.clone();
        let transmitter = Transmitter {
            name,
            board: Some(radio.board.to_owned()),
            folder: self.folder.clone().unwrap_or(self.usual_folder.clone()),
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        let work = cx.background_spawn(async move {
            let firmware = match firmware {
                Some(firmware) => firmware,
                None => places.load(radio)?,
            };
            let folder = &transmitter.folder;
            session::make_card(&firmware, radio, &choices, folder, &packs, &places)?;
            if let Err(error) = transmitters::add(&places.transmitters, &transmitter) {
                // It gets in the list, without its name, when it opens.
                eprintln!("The list of transmitters wasn't saved: {error}");
            }
            Ok::<_, String>((firmware, transmitter))
        });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match made {
                    Ok((firmware, transmitter)) => {
                        this.simulators.update(cx, |simulators, _| {
                            simulators.keep(radio, &firmware, changes);
                        });
                        cx.emit(NewEvent::Made(transmitter));
                    }
                    Err(error) => {
                        this.error = Some(format!("The card wasn't made. {error}").into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The downloaded packs that can go on the card.
    fn packs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let packs = self.packs.read(cx).for_radio(self.radio.board);
        let text = match packs.is_empty() {
            true => {
                "Without EdgeTX's packs, the card has no scripts, widgets or voice. You can add \
                 them later on the page \"SD card\"."
            }
            false => "More are on the start page, under \"SD card and sound packs\".",
        };
        let other = self.ticked.iter().filter_map(StoredPack::language);
        let mut other = other.filter(|language| *language != "en");
        let other = other.next().map(|language| {
            let name = language_name(language);
            format!("The radio speaks {name} after you change its voice language.")
        });
        let ticks = packs.into_iter().enumerate().map(|(index, pack)| {
            let is_ticked = self.ticked.contains(&pack);
            let label = format!("{}, {}", packs::title(&pack), packs::release_line(&pack));
            Checkbox::new(("new-pack", index))
                .small()
                .label(label)
                .checked(is_ticked)
                .disabled(self.busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    match is_ticked {
                        true => this.ticked.retain(|other| *other != pack),
                        false => tick(&mut this.ticked, &pack),
                    }
                    cx.notify();
                }))
        });
        let ticks: Vec<_> = ticks.collect();
        labelled("Packs to put on it", v_flex().gap_1().children(ticks), cx)
            .child(hint(text, cx))
            .children(other.map(|text| hint(text, cx)))
    }

    /// What to do about the module, if the app doesn't have it.
    fn simulator(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let radio = self.radio;
        let simulators = self.simulators.read(cx);
        if simulators.has(radio) {
            return None;
        }
        let (busy, error) = (simulators.busy(radio), simulators.error(radio));
        let theme = cx.theme();
        Some(
            v_flex()
                .gap_2()
                .p_3()
                .rounded(theme.radius)
                .bg(theme.accent)
                .child(format!(
                    "The simulated radio makes the card, so the app first needs EdgeTX's \
                     simulator module for the {}. It comes from sim.edgetx.org and is 5 to 7 MB.",
                    radio.name
                ))
                .children(error.map(|error| div().text_color(theme.danger).child(error)))
                .child(
                    h_flex().child(
                        Button::new("download-for-new")
                            .small()
                            .primary()
                            .label("Download")
                            .loading(busy.is_some())
                            .debug_selector(|| "download-for-new".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.simulators.update(cx, |simulators, cx| {
                                    simulators.download(radio, cx);
                                });
                            })),
                    ),
                ),
        )
    }
}

impl Render for NewTransmitterForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_simulator = self.simulators.read(cx).has(self.radio);
        let simulator = self.simulator(cx).map(IntoElement::into_any_element);
        let packs = self.packs(cx);
        let has_other_files = self.has_other_files;
        let folder = self.folder.as_ref().unwrap_or(&self.usual_folder);
        let folder = folder.display().to_string();
        let width = px(235.);
        let name = Input::new(&self.name).small().aria_label("Name");
        let name = form::paste_what_fits(name, &self.name, NAME_LIMIT);
        let radio = Select::new(&self.radios)
            .small()
            .w(width)
            .disabled(self.busy)
            .accessibility_label("Radio");
        let mode = Select::new(&self.stick_mode)
            .small()
            .w_full()
            .accessibility_label("Stick mode");
        let order = Select::new(&self.channel_order)
            .small()
            .w(width)
            .accessibility_label("Channel order");
        let module = Select::new(&self.internal_module)
            .small()
            .w(width)
            .accessibility_label("Internal module");
        let row = || h_flex().items_start().gap_6();
        v_flex()
            .gap_4()
            .text_sm()
            .child(
                row()
                    .child(
                        labelled("Name", name, cx)
                            .w(width)
                            .debug_selector(|| "new-name".into()),
                    )
                    .child(labelled("Radio", radio, cx).debug_selector(|| "new-radio".into())),
            )
            // A radio for cars has no sticks to swap.
            .when(!self.radio.is_for_cars(), |form| {
                form.child(labelled("Stick mode", mode, cx))
            })
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        row()
                            .child(labelled("Channel order", order, cx))
                            .child(labelled("Internal module", module, cx)),
                    )
                    .child(hint(
                        "New models get their first channels in this order. The module has to be \
                         the one that is really built into the radio.",
                        cx,
                    )),
            )
            .child(
                labelled(
                    "Card folder",
                    h_flex()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(folder))
                        .child(
                            Button::new("choose-new-folder")
                                .small()
                                .outline()
                                .label("Change…")
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_folder(window, cx);
                                })),
                        ),
                    cx,
                )
                .child(hint(
                    match has_other_files {
                        true => {
                            "This folder has other files. They stay, but it doesn't look like an \
                             empty SD card. Is it the right one?"
                        }
                        false => {
                            "This can also be a real SD card that no radio has used yet. Nothing \
                             on it is replaced."
                        }
                    },
                    cx,
                )),
            )
            .child(packs)
            .children(simulator)
            .children(self.error.clone().map(|error| {
                div()
                    .p_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().danger.opacity(0.12))
                    .child(error)
            }))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("cancel-new")
                            .small()
                            .outline()
                            .label("Cancel")
                            .disabled(self.busy)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(NewEvent::Cancelled))),
                    )
                    .child(
                        Button::new("make-new")
                            .small()
                            .primary()
                            .label("Make it")
                            .loading(self.busy)
                            .disabled(!has_simulator)
                            .debug_selector(|| "make-new".into())
                            .on_click(cx.listener(|this, _, _, cx| this.make(cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::own_folder;

    #[test]
    fn a_new_card_gets_its_own_folder() {
        let cards = own_folder();
        assert_eq!(free_folder(&cards, "Glider"), cards.join("Glider"));
        std::fs::create_dir_all(cards.join("Glider")).unwrap();
        std::fs::write(cards.join("Glider 2"), "").unwrap();
        assert_eq!(free_folder(&cards, "Glider"), cards.join("Glider 3"));
        assert_eq!(free_folder(&cards, "../a:b. "), cards.join("a b"));
        assert_eq!(free_folder(&cards, " .. "), cards.join("Card"));
        let _ = std::fs::remove_dir_all(cards);
    }
}
