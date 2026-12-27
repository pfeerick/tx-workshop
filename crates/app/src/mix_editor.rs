// SPDX-License-Identifier: GPL-3.0-or-later

//! The form that opens under a mix to edit it.
//!
//! Every valid change goes into the open model at once. Nothing reaches the
//! card before the person saves.

use std::collections::BTreeMap;

use gpui::{
    Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Selectable, Sizable,
    button::{Button, ButtonGroup, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
    v_flex,
};
use tx_workshop_model::{
    Amount, CHANNELS, Error, Hardware, MAX_NAME_BYTES, MAX_PERCENT, Mix, MixEdit, MixId, Model,
    Multiplex, Source, SourceKind, SourceNames, Switch, SwitchKind,
};

use crate::document::{Document, Field};
use crate::times;

#[derive(Clone)]
struct Choice<T> {
    label: SharedString,
    value: T,
}

impl<T: Clone + PartialEq> SelectItem for Choice<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &T {
        &self.value
    }
}

type Choices<T> = Entity<SelectState<SearchableVec<Choice<T>>>>;

/// Where a weight or an offset comes from.
#[derive(Clone, PartialEq)]
enum AmountKind {
    Percent,
    Source(SourceKind),
}

pub struct Closed;

pub struct MixEditor {
    document: Entity<Document>,
    id: MixId,
    channel: Choices<u32>,
    source: Choices<SourceKind>,
    weight: Choices<AmountKind>,
    offset: Choices<AmountKind>,
    switch: Choices<SwitchKind>,
    warning: Choices<i32>,
    inputs: BTreeMap<Field, Entity<InputState>>,
    errors: BTreeMap<Field, SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Closed> for MixEditor {}

impl MixEditor {
    /// `None` if the document no longer has this mix.
    pub fn open(
        document: &Entity<Document>,
        id: MixId,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<Entity<MixEditor>> {
        let mix = document.read(cx).line(id)?.mix.clone();
        Some(cx.new(|cx| MixEditor::new(document.clone(), mix, window, cx)))
    }

    fn new(
        document: Entity<Document>,
        mix: Mix,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MixEditor {
        let model = document.read(cx).model().clone();
        let names = document.read(cx).source_names();
        let hardware = document.read(cx).hardware().clone();
        let sources = source_choices(&model, &hardware, &names);
        let mut subscriptions = vec![cx.observe(&document, |_, _, cx| cx.notify())];

        let channels = (0..CHANNELS).map(|channel| Choice {
            label: format!("CH{}", channel + 1).into(),
            value: channel,
        });
        let channel = select(channels, mix.channel, true, window, cx);
        subscriptions.push(cx.subscribe(&channel, |this, _, event, cx| {
            if let SelectEvent::Confirm(Some(channel)) = event {
                let (id, channel) = (this.id, *channel);
                if this.mix(cx).is_some_and(|m| m.channel != Some(channel)) {
                    this.edit(cx, |model| model.move_mix(id, channel, usize::MAX));
                }
            }
        }));

        let current = mix.source.kind.clone();
        let choices = with_current(sources.clone(), current.clone(), || {
            names.label(&current.clone().into())
        });
        let source = select(choices, Some(current), true, window, cx);
        subscriptions.push(cx.subscribe(&source, |this, _, event, cx| {
            if let (SelectEvent::Confirm(Some(kind)), Some(mix)) = (event, this.mix(cx)) {
                let source = Source {
                    inverted: mix.source.inverted && *kind != SourceKind::None,
                    kind: kind.clone(),
                };
                this.set(cx, MixEdit::Source(source));
            }
        }));

        let weight = amount_select(&names, &sources, &mix.weight, window, cx);
        let offset = amount_select(&names, &sources, &mix.offset, window, cx);
        for (state, field) in [(&weight, Field::Weight), (&offset, Field::Offset)] {
            subscriptions.push(cx.subscribe(state, move |this, _, event, cx| {
                if let SelectEvent::Confirm(Some(kind)) = event {
                    this.choose_amount(field, kind.clone(), cx);
                }
            }));
        }

        let switches = hardware.switch_choices().into_iter().map(|switch| Choice {
            label: match switch.is_none() {
                true => "Always on".into(),
                false => names.switch_label(&switch).into(),
            },
            value: switch.kind,
        });
        let current = mix.switch.kind.clone();
        let choices = with_current(switches.collect(), current.clone(), || {
            names.switch_label(&current.clone().into())
        });
        let switch = select(choices, Some(current), true, window, cx);
        subscriptions.push(cx.subscribe(&switch, |this, _, event, cx| {
            if let (SelectEvent::Confirm(Some(kind)), Some(mix)) = (event, this.mix(cx)) {
                let switch = Switch {
                    inverted: mix.switch.inverted && *kind != SwitchKind::None,
                    kind: kind.clone(),
                };
                this.set(cx, MixEdit::Switch(switch));
            }
        }));

        let sounds = (0..=3).map(|sound| Choice {
            label: match sound {
                0 => "None".into(),
                sound => format!("Sound {sound}").into(),
            },
            value: sound,
        });
        let choices = with_current(sounds.collect(), mix.warning, || mix.warning.to_string());
        let warning = select(choices, Some(mix.warning), false, window, cx);
        subscriptions.push(cx.subscribe(&warning, |this, _, event, cx| {
            if let SelectEvent::Confirm(Some(sound)) = event
                && let Ok(sound) = u8::try_from(*sound)
            {
                this.set(cx, MixEdit::Warning(sound));
            }
        }));

        let percent = |amount: &Amount, otherwise: i32| match amount {
            Amount::Percent(percent) => percent.to_string(),
            Amount::Source(_) => otherwise.to_string(),
        };
        let texts = [
            (Field::Weight, percent(&mix.weight, 100)),
            (Field::Offset, percent(&mix.offset, 0)),
            (Field::DelayUp, times::seconds(mix.delay_up, mix.delay_unit)),
            (
                Field::DelayDown,
                times::seconds(mix.delay_down, mix.delay_unit),
            ),
            (Field::SlowUp, times::seconds(mix.speed_up, mix.speed_unit)),
            (
                Field::SlowDown,
                times::seconds(mix.speed_down, mix.speed_unit),
            ),
            (Field::Name, mix.name.clone()),
        ];
        let mut inputs = BTreeMap::new();
        for (field, text) in texts {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
            subscriptions.push(cx.subscribe(&input, move |this, input, event, cx| {
                if let InputEvent::Change = event {
                    let text = input.read(cx).value();
                    this.type_in(field, &text, cx);
                }
            }));
            inputs.insert(field, input);
        }

        MixEditor {
            document,
            id: mix.id,
            channel,
            source,
            weight,
            offset,
            switch,
            warning,
            inputs,
            errors: BTreeMap::new(),
            _subscriptions: subscriptions,
        }
    }

    pub fn id(&self) -> MixId {
        self.id
    }

    /// Whether a field holds something that isn't in the model, because it
    /// isn't valid.
    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    fn mix(&self, cx: &gpui::App) -> Option<Mix> {
        self.document
            .read(cx)
            .line(self.id)
            .map(|line| line.mix.clone())
    }

    fn edit<T>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Model) -> Result<T, Error>,
    ) {
        self.document.update(cx, |document, cx| {
            // The controls only offer values that the library accepts.
            if let Err(error) = document.edit(change) {
                eprintln!("Could not change the mix: {error}");
            }
            cx.notify();
        });
    }

    fn set(&mut self, cx: &mut Context<Self>, edit: MixEdit) {
        let id = self.id;
        self.edit(cx, |model| model.edit_mix(id, edit));
    }

    fn choose_amount(&mut self, field: Field, kind: AmountKind, cx: &mut Context<Self>) {
        match kind {
            AmountKind::Percent => {
                let text = self.inputs[&field].read(cx).value();
                self.type_in(field, &text, cx);
            }
            AmountKind::Source(kind) => {
                self.errors.remove(&field);
                let inverted = match self.mix(cx).map(|mix| amount(&mix, field).clone()) {
                    Some(Amount::Source(source)) => source.inverted,
                    _ => false,
                };
                self.set_amount(field, Amount::Source(Source { inverted, kind }), cx);
            }
        }
    }

    fn set_amount(&mut self, field: Field, amount: Amount, cx: &mut Context<Self>) {
        self.set(cx, amount_edit(field, amount));
    }

    fn type_in(&mut self, field: Field, text: &str, cx: &mut Context<Self>) {
        let Some(mix) = self.mix(cx) else { return };
        let result = edits(field, text, &mix).and_then(|edits| {
            let id = self.id;
            self.document.update(cx, |document, cx| {
                cx.notify();
                document
                    .type_in(id, field, |model| {
                        edits.into_iter().try_for_each(|e| model.edit_mix(id, e))
                    })
                    .map_err(|error| error.to_string())
            })
        });
        match result {
            Ok(()) => self.errors.remove(&field),
            Err(error) => {
                let id = self.id;
                self.document.update(cx, |document, cx| {
                    document.cancel_typing(id, field);
                    cx.notify();
                });
                self.errors.insert(field, error.into())
            }
        };
        cx.notify();
    }

    /// Moves the mix within its channel.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let id = self.id;
        let document = self.document.read(cx);
        let channel = document.line(id).and_then(|line| line.mix.channel);
        let (Some(channel), Some((position, count))) = (channel, document.place(id)) else {
            return;
        };
        let position = match down {
            true if position + 1 < count => position + 1,
            false if position > 0 => position - 1,
            _ => return,
        };
        self.edit(cx, |model| model.move_mix(id, channel, position));
    }

    fn input(&self, field: Field, unit: &'static str, cx: &mut Context<Self>) -> gpui::Div {
        let error = self.errors.contains_key(&field);
        div().w(px(92.)).flex_none().child(
            Input::new(&self.inputs[&field])
                .small()
                .w_full()
                .aria_label(field_name(field))
                .when(!unit.is_empty(), |input| {
                    input.suffix(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(unit),
                    )
                })
                .when(error, |input| input.border_color(cx.theme().danger)),
        )
    }

    fn amount_field(&self, field: Field, mix: &Mix, cx: &mut Context<Self>) -> gpui::Div {
        let (state, title) = match field {
            Field::Weight => (&self.weight, "Weight"),
            _ => (&self.offset, "Offset"),
        };
        let inverted = match amount(mix, field) {
            Amount::Percent(_) => None,
            Amount::Source(source) => Some(source.inverted),
        };
        let id = SharedString::from(format!("invert-{title}"));
        labelled(
            title,
            h_flex()
                .gap_2()
                .child(
                    Select::new(state)
                        .small()
                        .w(px(130.))
                        .accessibility_label(title),
                )
                .map(|row| match inverted {
                    None => row.child(self.input(field, "%", cx)),
                    Some(inverted) => row.child(
                        Checkbox::new(id)
                            .small()
                            .label("Invert")
                            .checked(inverted)
                            .on_click(cx.listener(move |this, inverted: &bool, _, cx| {
                                let now = this.mix(cx).map(|mix| amount(&mix, field).clone());
                                if let Some(Amount::Source(mut source)) = now {
                                    source.inverted = *inverted;
                                    this.set_amount(field, Amount::Source(source), cx);
                                }
                            })),
                    ),
                }),
            cx,
        )
    }

    fn times_field(
        &self,
        title: &'static str,
        fields: [Field; 2],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let word = |text: &'static str| {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let (up, down) = (word("Up"), word("Down").ml_1());
        labelled(
            title,
            h_flex()
                .gap_1p5()
                .child(up)
                .child(self.input(fields[0], "s", cx))
                .child(down)
                .child(self.input(fields[1], "s", cx)),
            cx,
        )
    }

    fn combine_field(&self, first: bool, mix: &Mix, cx: &mut Context<Self>) -> gpui::Div {
        let ways = [
            ("Add", Multiplex::Add),
            ("Multiply", Multiplex::Multiply),
            ("Replace", Multiplex::Replace),
        ];
        let buttons = ways.iter().map(|(label, way)| {
            Button::new(*label)
                .label(*label)
                .selected(mix.multiplex == *way)
        });
        let editor = cx.entity().downgrade();
        let group = ButtonGroup::new("combine")
            .outline()
            .small()
            .children(buttons)
            .on_click(move |selected: &Vec<usize>, _, cx| {
                if let Some((_, way)) = selected.first().and_then(|index| ways.get(*index)) {
                    let edit = MixEdit::Multiplex(way.clone());
                    let _ = editor.update(cx, |this, cx| this.set(cx, edit));
                }
            });
        let field = labelled("Combine with the lines above", group, cx);
        if first {
            field.child(hint(
                "This is the channel's first line, so it always sets the value.",
                cx,
            ))
        } else {
            field
        }
    }

    fn flight_modes_field(&self, mix: &Mix, cx: &mut Context<Self>) -> gpui::Div {
        let modes = mix.flight_modes;
        let buttons = modes.iter().enumerate().map(|(mode, on)| {
            Button::new(("flight-mode", mode))
                .xsmall()
                .label(format!("FM{mode}"))
                .map(|button| {
                    if *on {
                        button.primary()
                    } else {
                        button.outline()
                    }
                })
                .toggled(*on)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let mut modes = modes;
                    modes[mode] = !modes[mode];
                    this.set(cx, MixEdit::FlightModes(modes));
                }))
        });
        labelled(
            "Works in flight modes",
            h_flex().h_6().gap_1().children(buttons),
            cx,
        )
    }
}

impl Render for MixEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        let Some(line) = document.line(self.id).cloned() else {
            return div();
        };
        let (position, count) = document.place(self.id).unwrap_or((0, 1));
        let mix = line.mix;
        let movable = mix.channel.is_some();
        let row = || h_flex().items_start().flex_wrap().gap_x_6().gap_y_3();

        let source = labelled(
            "Source",
            h_flex()
                .gap_2()
                .child(
                    Select::new(&self.source)
                        .small()
                        .w(px(160.))
                        .accessibility_label("Source"),
                )
                .child(
                    Checkbox::new("invert-source")
                        .small()
                        .label("Invert")
                        .checked(mix.source.inverted)
                        .disabled(mix.source.is_none())
                        .on_click(cx.listener(|this, inverted: &bool, _, cx| {
                            if let Some(mut mix) = this.mix(cx) {
                                mix.source.inverted = *inverted;
                                this.set(cx, MixEdit::Source(mix.source));
                            }
                        })),
                ),
            cx,
        );
        let channel = labelled(
            "Channel",
            Select::new(&self.channel)
                .small()
                .w(px(96.))
                .accessibility_label("Channel"),
            cx,
        );
        let switch = labelled(
            "On when",
            h_flex()
                .gap_2()
                .child(
                    Select::new(&self.switch)
                        .small()
                        .w(px(160.))
                        .accessibility_label("On when"),
                )
                .child(
                    Checkbox::new("invert-switch")
                        .small()
                        .label("Not")
                        .checked(mix.switch.inverted)
                        .disabled(mix.switch.is_none())
                        .on_click(cx.listener(|this, inverted: &bool, _, cx| {
                            if let Some(mut mix) = this.mix(cx) {
                                mix.switch.inverted = *inverted;
                                this.set(cx, MixEdit::Switch(mix.switch));
                            }
                        })),
                ),
            cx,
        );
        let name = labelled("Name", self.input(Field::Name, "", cx), cx);
        let warning = labelled(
            "Warning while on",
            Select::new(&self.warning)
                .small()
                .w(px(110.))
                .accessibility_label("Warning while on"),
            cx,
        );
        let trim = labelled(
            "Trim",
            h_flex().h_6().child(
                Checkbox::new("trim")
                    .small()
                    .label("Include the stick's trim")
                    .checked(mix.includes_trim)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.set(cx, MixEdit::IncludesTrim(*on));
                    })),
            ),
            cx,
        );
        let errors = self.errors.iter().map(|(field, error)| {
            div()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(format!("{}: {error}", field_name(*field)))
        });
        let errors = v_flex().children(errors);
        let actions = h_flex()
            .gap_2()
            .pt_1()
            .child(
                Button::new("move-up")
                    .small()
                    .outline()
                    .label("Move up")
                    .disabled(!movable || position == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
            )
            .child(
                Button::new("move-down")
                    .small()
                    .outline()
                    .label("Move down")
                    .disabled(!movable || position + 1 >= count)
                    .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
            )
            .child(
                Button::new("delete")
                    .small()
                    .danger()
                    .label("Delete mix")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let id = this.id;
                        this.edit(cx, |model| model.delete_mix(id));
                        cx.emit(Closed);
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("done")
                    .small()
                    .label("Done")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
            );

        v_flex()
            .gap_4()
            .px_4()
            .py_4()
            .bg(cx.theme().muted)
            .child(
                row()
                    .child(source)
                    .child(channel)
                    .child(self.combine_field(line.first, &mix, cx)),
            )
            .child(
                row()
                    .child(self.amount_field(Field::Weight, &mix, cx))
                    .child(self.amount_field(Field::Offset, &mix, cx)),
            )
            .child(row().child(switch).child(self.flight_modes_field(&mix, cx)))
            .child(
                row()
                    .child(self.times_field("Delay", [Field::DelayUp, Field::DelayDown], cx))
                    .child(self.times_field(
                        "Slow (time from -100% to 100%)",
                        [Field::SlowUp, Field::SlowDown],
                        cx,
                    )),
            )
            .child(row().child(name).child(warning).child(trim))
            .when(mix.has_curve, |form| {
                form.child(hint(
                    "This mix has a curve. It is kept as it is, and can't be edited here yet.",
                    cx,
                ))
            })
            .when(self.has_errors(), |form| form.child(errors))
            .child(actions)
    }
}

fn labelled(title: &'static str, control: impl IntoElement, cx: &gpui::App) -> gpui::Div {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(title),
        )
        .child(control)
}

fn hint(text: &'static str, cx: &gpui::App) -> gpui::Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

fn field_name(field: Field) -> &'static str {
    match field {
        Field::Weight => "Weight",
        Field::Offset => "Offset",
        Field::DelayUp => "Delay up",
        Field::DelayDown => "Delay down",
        Field::SlowUp => "Slow up",
        Field::SlowDown => "Slow down",
        Field::Name => "Name",
    }
}

fn select<T: Clone + PartialEq + 'static>(
    choices: impl IntoIterator<Item = Choice<T>>,
    selected: Option<T>,
    searchable: bool,
    window: &mut Window,
    cx: &mut Context<MixEditor>,
) -> Choices<T> {
    let choices = SearchableVec::new(choices.into_iter().collect::<Vec<_>>());
    cx.new(|cx| {
        let mut state = SelectState::new(choices, None, window, cx).searchable(searchable);
        if let Some(selected) = selected {
            state.set_selected_value(&selected, window, cx);
        }
        state
    })
}

/// Adds the current value if it isn't one that the app would offer, so that
/// the control still shows it.
fn with_current<T: PartialEq>(
    mut choices: Vec<Choice<T>>,
    current: T,
    label: impl Fn() -> String,
) -> Vec<Choice<T>> {
    if !choices.iter().any(|choice| choice.value == current) {
        let label = label().into();
        choices.insert(
            0,
            Choice {
                label,
                value: current,
            },
        );
    }
    choices
}

fn source_choices(
    model: &Model,
    hardware: &Hardware,
    names: &SourceNames,
) -> Vec<Choice<SourceKind>> {
    model
        .source_choices(hardware)
        .into_iter()
        .map(|source| Choice {
            label: names.label(&source).into(),
            value: source.kind,
        })
        .collect()
}

fn amount_select(
    names: &SourceNames,
    sources: &[Choice<SourceKind>],
    amount: &Amount,
    window: &mut Window,
    cx: &mut Context<MixEditor>,
) -> Choices<AmountKind> {
    let mut choices = vec![Choice {
        label: "Percentage".into(),
        value: AmountKind::Percent,
    }];
    let sources = sources.iter().filter(|c| c.value != SourceKind::None);
    choices.extend(sources.map(|choice| Choice {
        label: choice.label.clone(),
        value: AmountKind::Source(choice.value.clone()),
    }));
    let (current, label) = match amount {
        Amount::Percent(_) => (AmountKind::Percent, String::new()),
        Amount::Source(source) => {
            let plain = Source::from(source.kind.clone());
            let label = names.label(&plain);
            (AmountKind::Source(plain.kind), label)
        }
    };
    let choices = with_current(choices, current.clone(), || label.clone());
    select(choices, Some(current), true, window, cx)
}

fn amount(mix: &Mix, field: Field) -> &Amount {
    match field {
        Field::Offset => &mix.offset,
        _ => &mix.weight,
    }
}

fn amount_edit(field: Field, amount: Amount) -> MixEdit {
    match field {
        Field::Offset => MixEdit::Offset(amount),
        _ => MixEdit::Weight(amount),
    }
}

/// The changes that typing `text` into a field asks for.
fn edits(field: Field, text: &str, mix: &Mix) -> Result<Vec<MixEdit>, String> {
    let time = |other,
                unit,
                set: fn(u32) -> MixEdit,
                set_other: fn(u32) -> MixEdit,
                set_unit: fn(_) -> MixEdit| {
        let stored = times::store(times::parse(text)?, other, unit)?;
        let mut edits = vec![set(stored.time)];
        if let Some(other) = stored.other {
            edits.extend([set_other(other), set_unit(stored.unit)]);
        }
        Ok(edits)
    };
    match field {
        Field::Weight | Field::Offset => {
            let percent = text
                .trim()
                .parse::<i32>()
                .ok()
                .filter(|percent| percent.unsigned_abs() <= MAX_PERCENT.unsigned_abs())
                .ok_or("Type a whole number from -500 to 500")?;
            Ok(vec![amount_edit(field, Amount::Percent(percent))])
        }
        Field::Name => {
            if text.len() > MAX_NAME_BYTES || !text.bytes().all(|b| (b' '..=b'~').contains(&b)) {
                return Err("Use up to 6 unaccented letters, digits and symbols".into());
            }
            Ok(vec![MixEdit::Name(text.to_owned())])
        }
        Field::DelayUp => time(
            mix.delay_down,
            mix.delay_unit,
            MixEdit::DelayUp,
            MixEdit::DelayDown,
            MixEdit::DelayUnit,
        ),
        Field::DelayDown => time(
            mix.delay_up,
            mix.delay_unit,
            MixEdit::DelayDown,
            MixEdit::DelayUp,
            MixEdit::DelayUnit,
        ),
        Field::SlowUp => time(
            mix.speed_down,
            mix.speed_unit,
            MixEdit::SpeedUp,
            MixEdit::SpeedDown,
            MixEdit::SpeedUnit,
        ),
        Field::SlowDown => time(
            mix.speed_up,
            mix.speed_unit,
            MixEdit::SpeedDown,
            MixEdit::SpeedUp,
            MixEdit::SpeedUnit,
        ),
    }
}
