// SPDX-License-Identifier: GPL-3.0-or-later

//! What a transmitter's defaults and its card can both have, and the question
//! which of them to use.

use gpui::{
    Context, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme,
    button::{Button, ButtonVariants},
    h_flex,
    radio::{Radio, RadioGroup},
    v_flex,
};
use tx_workshop_model::{ModuleType, NewCard, RadioType, RadioValue, STICK_MODES};

use crate::form::{self, Choice, Choices, hint};
use crate::transmitters::{Asks, Transmitter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    StickMode,
    ChannelOrder,
    InternalModule,
}

impl Part {
    /// In the order of the forms.
    pub const ALL: [Part; 3] = [Part::StickMode, Part::ChannelOrder, Part::InternalModule];

    pub fn label(self) -> &'static str {
        match self {
            Part::StickMode => "Stick mode",
            Part::ChannelOrder => "Channel order",
            Part::InternalModule => "Internal module",
        }
    }

    /// The value in words.
    pub fn text(self, values: &NewCard, radio: &RadioType) -> String {
        match self {
            Part::StickMode => STICK_MODES
                .get(usize::from(values.stick_mode))
                .map_or_else(String::new, ToString::to_string),
            Part::ChannelOrder => {
                NewCard::channel_orders(radio).swap_remove(usize::from(values.channel_order))
            }
            Part::InternalModule => module_name(values.internal_module).to_owned(),
        }
    }

    pub fn is_same(self, a: &NewCard, b: &NewCard) -> bool {
        match self {
            Part::StickMode => a.stick_mode == b.stick_mode,
            Part::ChannelOrder => a.channel_order == b.channel_order,
            Part::InternalModule => a.internal_module == b.internal_module,
        }
    }

    fn take(self, values: &mut NewCard, from: &NewCard) {
        match self {
            Part::StickMode => values.stick_mode = from.stick_mode,
            Part::ChannelOrder => values.channel_order = from.channel_order,
            Part::InternalModule => values.internal_module = from.internal_module,
        }
    }

    /// The setting of the radio, and its value.
    pub fn setting(self, values: &NewCard) -> (&'static str, RadioValue) {
        let (name, code) = match self {
            Part::StickMode => ("stickMode", values.stick_mode.to_string()),
            Part::ChannelOrder => ("templateSetup", values.channel_order.to_string()),
            Part::InternalModule => {
                let module = values.internal_module;
                let name = module.map_or("TYPE_NONE", ModuleType::name_in_file);
                ("internalModule", name.to_owned())
            }
        };
        (name, RadioValue::Choice(code))
    }
}

fn module_name(module: Option<ModuleType>) -> &'static str {
    match module {
        Some(ModuleType::Crossfire) => "CRSF (or ExpressLRS)",
        Some(module) => module.label(),
        None => "None",
    }
}

pub fn differences(a: &NewCard, b: &NewCard) -> Vec<Part> {
    let mut parts = Part::ALL.to_vec();
    parts.retain(|part| !part.is_same(a, b));
    parts
}

/// The lists to choose the values from.
pub struct Lists {
    pub stick_mode: Choices<u8>,
    pub channel_order: Choices<u8>,
    pub internal_module: Choices<Option<ModuleType>>,
    _chosen: Vec<Subscription>,
}

impl Lists {
    /// Calls `chosen` with a change to the values.
    pub fn new<E: 'static>(
        radio: &RadioType,
        values: &NewCard,
        window: &mut Window,
        cx: &mut Context<E>,
        chosen: fn(&mut E, Part, &NewCard, &mut Context<E>),
    ) -> Lists {
        let modes = (0..).zip(STICK_MODES);
        let modes = modes.map(|(mode, label)| Choice::new(label, mode));
        let orders = (0..).zip(NewCard::channel_orders(radio));
        let orders = orders.map(|(order, label)| Choice::new(label, order));
        let modules = radio.internal_modules().iter().copied().map(Some);
        let modules = modules.chain([None]);
        let modules = modules.map(|module| Choice::new(module_name(module), module));
        let stick_mode = form::select(modes, Some(values.stick_mode), false, window, cx);
        let channel_order = form::select(orders, Some(values.channel_order), true, window, cx);
        let module = Some(values.internal_module);
        let internal_module = form::select(modules, module, false, window, cx);
        let usual = NewCard::usual(radio);
        let (for_modes, for_orders) = (usual.clone(), usual.clone());
        let subscriptions = vec![
            form::on_choice(&stick_mode, cx, move |this, stick_mode, cx| {
                let values = NewCard {
                    stick_mode,
                    ..for_modes.clone()
                };
                chosen(this, Part::StickMode, &values, cx);
            }),
            form::on_choice(&channel_order, cx, move |this, channel_order, cx| {
                let values = NewCard {
                    channel_order,
                    ..for_orders.clone()
                };
                chosen(this, Part::ChannelOrder, &values, cx);
            }),
            form::on_choice(&internal_module, cx, move |this, internal_module, cx| {
                let values = NewCard {
                    internal_module,
                    ..usual.clone()
                };
                chosen(this, Part::InternalModule, &values, cx);
            }),
        ];
        Lists {
            stick_mode,
            channel_order,
            internal_module,
            _chosen: subscriptions,
        }
    }
}

/// Changes one part of the values.
pub fn change(values: &mut NewCard, part: Part, from: &NewCard) {
    part.take(values, from);
}

/// Asks which values to use when a transmitter with defaults gets its first card.
pub struct Question {
    transmitter: Transmitter,
    radio: &'static RadioType,
    defaults: NewCard,
    on_card: NewCard,
    /// Whether to use the card's.
    choices: Vec<(Part, bool)>,
}

/// The transmitter as it should be now, and the parts that go on the card.
pub struct Answer {
    pub transmitter: Transmitter,
    pub to_card: Vec<Part>,
}

impl EventEmitter<Answer> for Question {}

impl Question {
    /// `None` if there is nothing to ask.
    pub fn new(transmitter: Transmitter, on_card: NewCard) -> Option<Question> {
        let radio = transmitter.radio()?;
        let defaults = transmitter.defaults.clone()?;
        let parts = differences(&defaults, &on_card).into_iter();
        // The module has to be the one that is really there. A new radio has none
        // of the person's other choices yet.
        let choices: Vec<_> = parts
            .map(|part| (part, part == Part::InternalModule))
            .collect();
        (!choices.is_empty()).then_some(Question {
            transmitter,
            radio,
            defaults,
            on_card,
            choices,
        })
    }

    fn answer(&self) -> Answer {
        let mut defaults = self.defaults.clone();
        for (part, _) in self.choices.iter().filter(|(_, of_card)| *of_card) {
            part.take(&mut defaults, &self.on_card);
        }
        let to_card = differences(&defaults, &self.on_card);
        Answer {
            transmitter: self.with(defaults),
            to_card,
        }
    }

    /// The transmitter after the person has seen the card's values.
    fn with(&self, defaults: NewCard) -> Transmitter {
        let asks = match defaults == self.on_card {
            true => Asks::No,
            false => Asks::Not(defaults.clone(), self.on_card.clone()),
        };
        Transmitter {
            defaults: Some(defaults),
            asks,
            ..self.transmitter.clone()
        }
    }
}

/// What changing a part on a card does.
pub fn warning(part: Part) -> &'static str {
    match part {
        Part::StickMode => {
            "Another stick mode changes which stick does what, in every model on the card. Check \
             the controls before you fly."
        }
        Part::ChannelOrder => "The channel order is only for models that you make from now on.",
        Part::InternalModule => {
            "The internal module has to be the one that is really built into the radio."
        }
    }
}

impl Render for Question {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let rows = self
            .choices
            .iter()
            .enumerate()
            .map(|(index, (part, of_card))| {
                let own = format!("{} (profile)", part.text(&self.defaults, self.radio));
                let card = format!("{} (radio)", part.text(&self.on_card, self.radio));
                let name = part.label();
                let choice = |of: &'static str, label: String| {
                    Radio::new(of)
                        .label(label)
                        .debug_selector(move || format!("{of}-{name}"))
                };
                let choices = RadioGroup::vertical(SharedString::from(format!("which-{name}")))
                    .flex_none()
                    .gap_1p5()
                    .child(choice("profile", own))
                    .child(choice("radio", card))
                    .selected_index(Some(usize::from(*of_card)))
                    .on_change(cx.listener(move |this, chosen: &usize, _, cx| {
                        this.choices[index].1 = *chosen == 1;
                        cx.notify();
                    }));
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(name))
                    .child(choices)
                    .child(hint(warning(*part), cx))
            });
        let rows: Vec<_> = rows.collect();
        let goes_on_card = self.choices.iter().any(|(_, of_card)| !of_card);
        v_flex()
            .gap_4()
            .text_sm()
            .child(format!(
                "You made the profile “{}” before you opened its card, and the radio has other \
                 settings. Which ones do you want to use?",
                self.transmitter.label()
            ))
            .children(rows)
            .child(match goes_on_card {
                true => {
                    "What you take from the profile isn't on the card until you save it with the \
                     radio's settings."
                }
                false => "The card stays as it is.",
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("decide-later")
                            .label("Decide later")
                            .debug_selector(|| "decide-later".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.emit(Answer {
                                    transmitter: this.with(this.defaults.clone()),
                                    to_card: Vec::new(),
                                });
                            })),
                    )
                    .child(
                        Button::new("use-values")
                            .primary()
                            .label("Use these")
                            .debug_selector(|| "use-values".into())
                            .min_w(px(80.))
                            .on_click(cx.listener(|this, _, _, cx| cx.emit(this.answer()))),
                    ),
            )
    }
}
