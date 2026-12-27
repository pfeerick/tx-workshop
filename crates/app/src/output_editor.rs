// SPDX-License-Identifier: GPL-3.0-or-later

//! The form that opens under an output channel to edit it.

use gpui::{
    App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled, Subscription,
    Window, div, prelude::*,
};
use gpui_component::{Disableable, Sizable, button::Button, checkbox::Checkbox, h_flex};
use tx_workshop_model::{Limit, MAX_LIMIT, Model, Output, OutputEdit, RadioType, SourceKind};

use crate::document::{Document, Field, Typing};
use crate::form::{
    self, Choices, Closed, Errors, Inputs, ValueEvent, ValueField, hint, labelled, on_choice, row,
    select,
};
use crate::percent;

/// The output was reset, so the form has to be filled again.
pub struct Reset;

pub struct OutputEditor {
    document: Entity<Document>,
    channel: u32,
    min: Entity<ValueField>,
    max: Entity<ValueField>,
    subtrim: Entity<ValueField>,
    curve: Choices<i32>,
    inputs: Inputs,
    errors: Errors,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Closed> for OutputEditor {}
impl EventEmitter<Reset> for OutputEditor {}

impl OutputEditor {
    /// `None` if there is no such channel.
    pub fn open(
        document: &Entity<Document>,
        channel: u32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<OutputEditor>> {
        let output = output(document.read(cx), channel)?.clone();
        Some(cx.new(|cx| OutputEditor::new(document.clone(), output, window, cx)))
    }

    fn new(
        document: Entity<Document>,
        output: Output,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> OutputEditor {
        let mut subscriptions = vec![cx.observe(&document, |_, _, cx| cx.notify())];
        let open = document.read(cx);
        let (curves, current_curve) = form::curve_select(output.curve, &open.described().curves);
        let names = open.source_names().clone();
        let mut sources = form::source_choices(open);
        sources.retain(|choice| matches!(choice.value, SourceKind::GlobalVariable(_)));

        let mut value = |field, limit: &Limit, otherwise, cx: &mut Context<Self>| {
            let (tenths, source) = match limit {
                Limit::Tenths(tenths) => (*tenths, None),
                Limit::Source(source) => (otherwise, Some(source)),
            };
            let text = percent::from_tenths(tenths);
            let value = ValueField::new(field, text, source, &sources, &names, window, cx);
            subscriptions.push(cx.subscribe(&value, move |this, value, event, cx| {
                match event {
                    ValueEvent::Typed(text) => this.type_in(field, text, cx),
                    ValueEvent::Source(source) => {
                        this.errors.clear(field);
                        if let Some(edit) = limit_edit(field, Limit::Source(source.clone())) {
                            this.set(cx, edit);
                        }
                    }
                }
                let error = this.errors.has(field);
                value.update(cx, |value, cx| value.set_error(error, cx));
            }));
            value
        };
        let min = value(Field::Min, &output.min, -MAX_LIMIT, cx);
        let max = value(Field::Max, &output.max, MAX_LIMIT, cx);
        let subtrim = value(Field::Subtrim, &output.subtrim, 0, cx);

        let curve = select(curves, current_curve, true, window, cx);
        subscriptions.push(on_choice(&curve, cx, |this: &mut Self, number, cx| {
            let backwards = this.output(cx).is_some_and(|output| output.curve < 0);
            let number = if backwards { -number } else { number };
            this.set(cx, OutputEdit::Curve(number));
        }));

        let texts = [
            (Field::Name, output.name.clone()),
            (Field::Center, output.center.to_string()),
        ];
        let radio = document.read(cx).hardware().radio;
        let mut inputs = Inputs::new(radio.channel_name_bytes, radio);
        for (field, text) in texts {
            subscriptions.push(inputs.add(field, text, window, cx, Self::type_in));
        }

        OutputEditor {
            document,
            channel: output.channel,
            min,
            max,
            subtrim,
            curve,
            inputs,
            errors: Errors::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn channel(&self) -> u32 {
        self.channel
    }

    pub fn has_errors(&self) -> bool {
        self.errors.any()
    }

    fn output(&self, cx: &App) -> Option<Output> {
        output(self.document.read(cx), self.channel).cloned()
    }

    fn set(&mut self, cx: &mut Context<Self>, edit: OutputEdit) {
        let channel = self.channel;
        form::edit(&self.document, cx, |model| model.edit_output(channel, edit));
    }

    fn type_in(&mut self, field: Field, text: &str, cx: &mut Context<Self>) {
        let channel = self.channel;
        let radio = self.document.read(cx).hardware().radio;
        let change = typed_edit(field, text, radio)
            .map(|edit| move |model: &mut Model| model.edit_output(channel, edit));
        let result = self.document.update(cx, |document, cx| {
            cx.notify();
            document.type_text(Typing::Output(channel, field), change)
        });
        self.errors.note(field, result);
        cx.notify();
    }
}

impl Render for OutputEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(output) = self.output(cx) else {
            return div();
        };
        let text = |field, unit, cx: &App| self.inputs.show(field, unit, &self.errors, cx);
        let name = labelled("Name", text(Field::Name, "", cx), cx);
        let center = labelled("Centre", text(Field::Center, "µs", cx), cx);
        let reversed = labelled(
            "Direction",
            h_flex().h_6().child(
                Checkbox::new("reversed")
                    .small()
                    .label("Reversed")
                    .checked(output.reversed)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.set(cx, OutputEdit::Reversed(*on));
                    })),
            ),
            cx,
        );
        let curve = labelled(
            "Curve",
            form::curve_controls(
                &self.curve,
                output.curve < 0,
                output.curve == 0,
                cx.listener(|this, backwards: &bool, _, cx| {
                    if let Some(output) = this.output(cx) {
                        let number = output.curve.saturating_abs();
                        let number = if *backwards { -number } else { number };
                        this.set(cx, OutputEdit::Curve(number));
                    }
                }),
            ),
            cx,
        );
        let ways = vec![
            ("Reach both limits".into(), false),
            ("Keep the slope".into(), true),
        ];
        let subtrim_way = form::one_of(
            "subtrim-way",
            ways,
            &output.symmetrical,
            cx,
            |this: &mut Self, symmetrical, cx| {
                this.set(cx, OutputEdit::Symmetrical(symmetrical));
            },
        );
        let help = if output.symmetrical {
            "Both sides keep their slope, and the result is cut off at the limits."
        } else {
            "Full stick still reaches both limits, so the two sides get different slopes."
        };

        form::body(cx)
            .child(row().child(name).child(reversed).child(center).child(curve))
            .child(
                row()
                    .child(labelled("Min", self.min.clone(), cx))
                    .child(labelled("Max", self.max.clone(), cx)),
            )
            .child(
                row()
                    .child(labelled("Subtrim", self.subtrim.clone(), cx))
                    .child(labelled("With a subtrim", subtrim_way, cx).child(hint(help, cx))),
            )
            .children(self.errors.list(cx))
            .child(
                h_flex()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("reset")
                            .small()
                            .outline()
                            .label("Reset")
                            .tooltip("Back to the settings of a new model. The name stays.")
                            .disabled(output.is_default() && !self.has_errors())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let channel = this.channel;
                                form::edit(&this.document, cx, |model| model.reset_output(channel));
                                cx.emit(Reset);
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("done")
                            .small()
                            .label("Done")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
                    ),
            )
    }
}

fn output(document: &Document, channel: u32) -> Option<&Output> {
    let rows = document.outputs();
    rows.get(usize::try_from(channel).ok()?)
        .map(|row| &row.output)
}

fn limit_edit(field: Field, limit: Limit) -> Option<OutputEdit> {
    match field {
        Field::Min => Some(OutputEdit::Min(limit)),
        Field::Max => Some(OutputEdit::Max(limit)),
        Field::Subtrim => Some(OutputEdit::Subtrim(limit)),
        _ => None,
    }
}

/// The change that typing `text` into a field asks for. The model checks how
/// far a limit can go, since that depends on another setting.
fn typed_edit(field: Field, text: &str, radio: &RadioType) -> Result<OutputEdit, String> {
    match field {
        Field::Name => Ok(OutputEdit::Name(form::name(
            text,
            radio.channel_name_bytes,
        )?)),
        Field::Center => (text.trim().parse().ok())
            .filter(|center| (1000..=2000).contains(center))
            .map(OutputEdit::Center)
            .ok_or_else(|| "Type a whole number from 1000 to 2000".into()),
        _ => limit_edit(field, Limit::Tenths(percent::to_tenths(text)?))
            .ok_or_else(|| "This isn't a setting of an output".into()),
    }
}
