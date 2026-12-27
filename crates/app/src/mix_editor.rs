// SPDX-License-Identifier: GPL-3.0-or-later

//! The form that opens under a mix to edit it.
//!
//! Every valid change goes into the open model at once. Nothing reaches the
//! card before the person saves.

use gpui::{
    App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled, Subscription,
    Window, div, prelude::*, px,
};
use gpui_component::{ActiveTheme, Sizable, checkbox::Checkbox, h_flex, select::Select};
use tx_workshop_model::{
    Amount, CHANNELS, MAX_INPUT_PERCENT, MAX_NAME_BYTES, MAX_PERCENT, Mix, MixEdit, MixId,
    Multiplex, Source, SourceKind, Switch, SwitchKind,
};

use crate::curve_field::{CurveEvent, CurveField, with_amount};
use crate::document::{Document, Field, Typing};
use crate::form::{
    self, Action, Choice, Choices, Closed, Errors, Inputs, ValueEvent, ValueField, hint, labelled,
    on_choice, row, select, with_current,
};
use crate::times;

pub struct MixEditor {
    document: Entity<Document>,
    id: MixId,
    channel: Choices<u32>,
    source: Choices<SourceKind>,
    weight: Entity<ValueField>,
    offset: Entity<ValueField>,
    curve: Entity<CurveField>,
    switch: Choices<SwitchKind>,
    warning: Choices<i32>,
    inputs: Inputs,
    errors: Errors,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Closed> for MixEditor {}

impl MixEditor {
    /// `None` if the document no longer has this mix.
    pub fn open(
        document: &Entity<Document>,
        id: MixId,
        window: &mut Window,
        cx: &mut App,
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
        let mut subscriptions = vec![cx.observe(&document, |_, _, cx| cx.notify())];
        let open = document.read(cx);
        let names = open.source_names().clone();
        let sources = form::source_choices(open);
        let (source_choices, current_source) = form::source_select(open, &mix.source);
        let (switch_choices, current_switch) = form::switch_select(open, &mix.switch);

        let channels: Vec<_> = (0..CHANNELS)
            .map(|channel| Choice::new(open.channel_label(channel), channel))
            .collect();
        let channel = select(channels, mix.channel, true, window, cx);
        subscriptions.push(on_choice(&channel, cx, |this: &mut Self, channel, cx| {
            let id = this.id;
            if this.mix(cx).is_some_and(|m| m.channel != Some(channel)) {
                form::edit(&this.document, cx, |model| {
                    model.move_mix(id, channel, usize::MAX)
                });
            }
        }));

        let source = select(source_choices, current_source, true, window, cx);
        subscriptions.push(on_choice(&source, cx, |this: &mut Self, kind, cx| {
            if let Some(mix) = this.mix(cx) {
                let inverted = mix.source.inverted && kind != SourceKind::None;
                this.set(cx, MixEdit::Source(Source { inverted, kind }));
            }
        }));

        let mut value = |field, amount: &Amount, otherwise, cx: &mut Context<Self>| {
            let (text, source) = form::amount_parts(amount, otherwise);
            let value = ValueField::new(field, text, source, &sources, &names, window, cx);
            subscriptions.push(cx.subscribe(&value, move |this, value, event, cx| {
                match event {
                    ValueEvent::Typed(text) => this.type_in(field, text, cx),
                    ValueEvent::Source(source) => {
                        this.errors.clear(field);
                        this.set(cx, amount_edit(field, Amount::Source(source.clone())));
                    }
                }
                let error = this.errors.has(field);
                value.update(cx, |value, cx| value.set_error(error, cx));
            }));
            value
        };
        let weight = value(Field::Weight, &mix.weight, 100, cx);
        let offset = value(Field::Offset, &mix.offset, 0, cx);

        let id = mix.id;
        let read = move |document: &Document| Some(document.line(id)?.mix.curve.clone());
        let curve = CurveField::new(&document, &mix.curve, read, window, cx);
        subscriptions.push(cx.subscribe(&curve, |this, curve, event, cx| {
            match event {
                CurveEvent::Typed(text) => this.type_in(Field::Curve, text, cx),
                CurveEvent::Chosen(chosen) => {
                    // The amount is gone or valid now.
                    this.errors.clear(Field::Curve);
                    this.set(cx, MixEdit::Curve(chosen.clone()));
                }
            }
            let error = this.errors.has(Field::Curve);
            curve.update(cx, |curve, cx| curve.set_error(error, cx));
        }));

        let switch = select(switch_choices, current_switch, true, window, cx);
        subscriptions.push(on_choice(&switch, cx, |this: &mut Self, kind, cx| {
            if let Some(mix) = this.mix(cx) {
                let inverted = mix.switch.inverted && kind != SwitchKind::None;
                this.set(cx, MixEdit::Switch(Switch { inverted, kind }));
            }
        }));

        let sounds = (0..=3).map(|sound| {
            let label = match sound {
                0 => "None".to_owned(),
                sound => format!("Sound {sound}"),
            };
            Choice::new(label, sound)
        });
        let choices = with_current(sounds.collect(), mix.warning, || mix.warning.to_string());
        let warning = select(choices, Some(mix.warning), false, window, cx);
        subscriptions.push(on_choice(&warning, cx, |this: &mut Self, sound, cx| {
            if let Ok(sound) = u8::try_from(sound) {
                this.set(cx, MixEdit::Warning(sound));
            }
        }));

        let texts = [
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
        let radio = document.read(cx).hardware().radio;
        let mut inputs = Inputs::new(MAX_NAME_BYTES, radio);
        for (field, text) in texts {
            subscriptions.push(inputs.add(field, text, window, cx, Self::type_in));
        }

        MixEditor {
            document,
            id: mix.id,
            channel,
            source,
            weight,
            offset,
            curve,
            switch,
            warning,
            inputs,
            errors: Errors::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn id(&self) -> MixId {
        self.id
    }

    /// Whether a field holds something that isn't in the model, because it
    /// isn't valid.
    pub fn has_errors(&self) -> bool {
        self.errors.any()
    }

    fn mix(&self, cx: &App) -> Option<Mix> {
        self.document
            .read(cx)
            .line(self.id)
            .map(|line| line.mix.clone())
    }

    fn set(&mut self, cx: &mut Context<Self>, edit: MixEdit) {
        let id = self.id;
        form::edit(&self.document, cx, |model| model.edit_mix(id, edit));
    }

    fn type_in(&mut self, field: Field, text: &str, cx: &mut Context<Self>) {
        let Some(mix) = self.mix(cx) else { return };
        let id = self.id;
        let change = edits(field, text, &mix).map(|edits| {
            move |model: &mut tx_workshop_model::Model| {
                edits.into_iter().try_for_each(|e| model.edit_mix(id, e))
            }
        });
        let result = self.document.update(cx, |document, cx| {
            cx.notify();
            document.type_text(Typing::Mix(id, field), change)
        });
        self.errors.note(field, result);
        cx.notify();
    }

    fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        let id = self.id;
        match action {
            Action::MoveUp => self.step(false, cx),
            Action::MoveDown => self.step(true, cx),
            Action::Delete => {
                form::edit(&self.document, cx, |model| model.delete_mix(id));
                cx.emit(Closed);
            }
            Action::Done => cx.emit(Closed),
        }
    }

    /// Moves the mix within its channel.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let id = self.id;
        let document = self.document.read(cx);
        let channel = document.line(id).and_then(|line| line.mix.channel);
        let position = document.place(id).and_then(|place| form::step(place, down));
        if let (Some(channel), Some(position)) = (channel, position) {
            form::edit(&self.document, cx, |model| {
                model.move_mix(id, channel, position)
            });
        }
    }

    fn input(&self, field: Field, unit: &'static str, cx: &App) -> gpui::Div {
        self.inputs.show(field, unit, &self.errors, cx)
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
        // Whatever its setting says. That stays, because it counts again once
        // another line goes above.
        if first {
            let text = div().h_6().child("Sets the value");
            return labelled("Combine", text, cx)
                .debug_selector(|| "sets-the-value".into())
                .child(hint("This is the channel's first line.", cx));
        }
        let ways = vec![
            ("Add".into(), Multiplex::Add),
            ("Multiply".into(), Multiplex::Multiply),
            ("Replace".into(), Multiplex::Replace),
        ];
        let group = form::one_of(
            "combine",
            ways,
            &mix.multiplex,
            cx,
            |this: &mut Self, way, cx| {
                this.set(cx, MixEdit::Multiplex(way));
            },
        );
        labelled("Combine with the lines above", group, cx)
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
        let source = form::select_with_check(
            "Source",
            &self.source,
            "Invert",
            mix.source.inverted,
            mix.source.is_none(),
            cx.listener(|this, inverted: &bool, _, cx| {
                if let Some(mut mix) = this.mix(cx) {
                    mix.source.inverted = *inverted;
                    this.set(cx, MixEdit::Source(mix.source));
                }
            }),
            cx,
        );
        let channel = labelled(
            "Channel",
            Select::new(&self.channel)
                .small()
                .w(px(130.))
                .accessibility_label("Channel"),
            cx,
        );
        let switch = form::select_with_check(
            "On when",
            &self.switch,
            "Not",
            mix.switch.inverted,
            mix.switch.is_none(),
            cx.listener(|this, inverted: &bool, _, cx| {
                if let Some(mut mix) = this.mix(cx) {
                    mix.switch.inverted = *inverted;
                    this.set(cx, MixEdit::Switch(mix.switch));
                }
            }),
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
        let modes = form::flight_modes(mix.flight_modes, cx, |this: &mut Self, modes, cx| {
            this.set(cx, MixEdit::FlightModes(modes));
        });
        let place = movable.then_some((position, count));
        let actions = form::line_actions("Delete mix", place, cx, Self::act);

        form::body(cx)
            .child(
                row()
                    .child(source)
                    .child(channel)
                    .child(self.combine_field(line.first, &mix, cx)),
            )
            .child(
                row()
                    .child(labelled("Weight", self.weight.clone(), cx))
                    .child(labelled("Offset", self.offset.clone(), cx)),
            )
            .child(row().child(self.curve.clone()))
            .child(row().child(switch).child(modes))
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
            .children(self.errors.list(cx))
            .child(actions)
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
        Field::Weight | Field::Offset => Ok(vec![amount_edit(
            field,
            form::whole_percent(text, MAX_PERCENT)?,
        )]),
        Field::Curve => {
            let amount = form::whole_percent(text, MAX_INPUT_PERCENT)?;
            let curve = with_amount(&mix.curve, amount);
            let curve = curve.ok_or("This curve has no amount")?;
            Ok(vec![MixEdit::Curve(curve)])
        }
        Field::Name => Ok(vec![MixEdit::Name(form::line_name(text)?)]),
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
        _ => Err("This isn't a setting of a mix".into()),
    }
}
