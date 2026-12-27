// SPDX-License-Identifier: GPL-3.0-or-later

//! The form that opens under an input line to edit it.

use gpui::{
    App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled, Subscription,
    Window, div, prelude::*, px,
};
use gpui_component::{Sizable, h_flex, select::Select};
use tx_workshop_model::{
    Amount, Curve, CurveFunction, INPUTS, InputEdit, InputLine, InputLineId, InputTrim,
    MAX_INPUT_NAME_BYTES, MAX_INPUT_PERCENT, MAX_SCALE, Model, Side, Source, SourceKind, Switch,
    SwitchKind,
};

use crate::describe;
use crate::document::{Document, Field, Typing};
use crate::form::{
    self, Action, Choice, Choices, Closed, Errors, Inputs, ValueEvent, ValueField, hint, labelled,
    on_choice, row, select, with_current,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CurveKind {
    Differential,
    Expo,
    Function,
    Custom,
    Unknown,
}

fn curve_kind(curve: &Curve) -> CurveKind {
    match curve {
        Curve::Differential(_) => CurveKind::Differential,
        Curve::Expo(_) => CurveKind::Expo,
        Curve::Function(_) => CurveKind::Function,
        Curve::Custom(_) => CurveKind::Custom,
        Curve::Unknown { .. } => CurveKind::Unknown,
    }
}

pub struct InputEditor {
    document: Entity<Document>,
    id: InputLineId,
    input: Choices<u32>,
    source: Choices<SourceKind>,
    weight: Entity<ValueField>,
    offset: Entity<ValueField>,
    curve_kind: Choices<CurveKind>,
    /// How strong a differential or an expo is.
    curve_value: Entity<ValueField>,
    curve_function: Choices<CurveFunction>,
    custom_curve: Choices<i32>,
    switch: Choices<SwitchKind>,
    trim: Choices<InputTrim>,
    inputs: Inputs,
    errors: Errors,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Closed> for InputEditor {}

impl InputEditor {
    /// `None` if the document no longer has this line.
    pub fn open(
        document: &Entity<Document>,
        id: InputLineId,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<InputEditor>> {
        let line = document.read(cx).input(id)?.line.clone();
        Some(cx.new(|cx| InputEditor::new(document.clone(), line, window, cx)))
    }

    fn new(
        document: Entity<Document>,
        line: InputLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> InputEditor {
        let mut subscriptions = vec![cx.observe(&document, |_, _, cx| cx.notify())];
        let open = document.read(cx);
        let names = open.source_names().clone();
        let sources = form::source_choices(open);
        let (source_choices, current_source) = form::source_select(open, &line.source);
        let (switch_choices, current_switch) = form::switch_select(open, &line.switch);
        let input_name = (line.input)
            .map(|input| open.model().input_name(input))
            .unwrap_or_default();

        let choices = (0..INPUTS).filter_map(|input| {
            let kind = SourceKind::Input(u8::try_from(input).ok()?);
            Some(Choice::new(names.label(&kind.into()), input))
        });
        let input = select(choices, line.input, true, window, cx);
        subscriptions.push(
            cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if let gpui_component::select::SelectEvent::Confirm(Some(input)) = event {
                    this.move_to(*input, window, cx);
                }
            }),
        );

        let source = select(source_choices, current_source, true, window, cx);
        subscriptions.push(on_choice(&source, cx, |this: &mut Self, kind, cx| {
            if let Some(line) = this.line(cx) {
                let inverted = line.source.inverted && kind != SourceKind::None;
                this.set(cx, InputEdit::Source(Source { inverted, kind }));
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
                        if let Some(line) = this.line(cx)
                            && let Some(edit) =
                                amount_edit(field, Amount::Source(source.clone()), &line)
                        {
                            this.set(cx, edit);
                        }
                    }
                }
                let error = this.errors.has(field);
                value.update(cx, |value, cx| value.set_error(error, cx));
            }));
            value
        };
        let weight = value(Field::Weight, &line.weight, 100, cx);
        let offset = value(Field::Offset, &line.offset, 0, cx);
        let amount = match &line.curve {
            Curve::Differential(amount) | Curve::Expo(amount) => amount.clone(),
            _ => Amount::Percent(0),
        };
        let curve_value = value(Field::Curve, &amount, 0, cx);

        let kinds = vec![
            Choice::new("Differential", CurveKind::Differential),
            Choice::new("Expo", CurveKind::Expo),
            Choice::new("Function", CurveKind::Function),
            Choice::new("Custom", CurveKind::Custom),
        ];
        let kind = curve_kind(&line.curve);
        let kinds = with_current(kinds, kind, || "Unknown".into());
        let curve_kind = select(kinds, Some(kind), false, window, cx);
        subscriptions.push(on_choice(&curve_kind, cx, Self::choose_curve_kind));

        let functions =
            CurveFunction::ALL.map(|which| Choice::new(describe::function(which), which));
        let function = match line.curve {
            Curve::Function(which) => which,
            _ => CurveFunction::PositiveOnly,
        };
        let curve_function = select(functions, Some(function), false, window, cx);
        subscriptions.push(on_choice(
            &curve_function,
            cx,
            |this: &mut Self, which, cx| {
                this.set(cx, InputEdit::Curve(Curve::Function(which)));
            },
        ));

        let (choices, current) = form::curve_select(match line.curve {
            Curve::Custom(number) => number,
            _ => 0,
        });
        let custom_curve = select(choices, current, true, window, cx);
        subscriptions.push(on_choice(
            &custom_curve,
            cx,
            |this: &mut Self, number, cx| {
                let backwards = this.line(cx).is_some_and(|line| is_backwards(&line.curve));
                let number = if backwards { -number } else { number };
                this.set(cx, InputEdit::Curve(Curve::Custom(number)));
            },
        ));

        let switch = select(switch_choices, current_switch, true, window, cx);
        subscriptions.push(on_choice(&switch, cx, |this: &mut Self, kind, cx| {
            if let Some(line) = this.line(cx) {
                let inverted = line.switch.inverted && kind != SwitchKind::None;
                this.set(cx, InputEdit::Switch(Switch { inverted, kind }));
            }
        }));

        let mut trims = vec![
            Choice::new("The stick's own", InputTrim::OwnStick),
            Choice::new("None", InputTrim::None),
        ];
        trims.extend(
            (1..=4).map(|trim| Choice::new(describe::trim(trim, &names), InputTrim::Trim(trim))),
        );
        let trims = with_current(trims, line.trim, || "Unknown".into());
        let trim = select(trims, Some(line.trim), false, window, cx);
        subscriptions.push(on_choice(&trim, cx, |this: &mut Self, trim, cx| {
            this.set(cx, InputEdit::Trim(trim));
        }));

        let texts = [
            (Field::InputName, input_name),
            (Field::Name, line.name.clone()),
            (Field::Scale, line.scale.to_string()),
        ];
        let mut inputs = Inputs::default();
        for (field, text) in texts {
            subscriptions.push(inputs.add(field, text, window, cx, Self::type_in));
        }

        InputEditor {
            document,
            id: line.id,
            input,
            source,
            weight,
            offset,
            curve_kind,
            curve_value,
            curve_function,
            custom_curve,
            switch,
            trim,
            inputs,
            errors: Errors::default(),
            _subscriptions: subscriptions,
        }
    }

    pub fn id(&self) -> InputLineId {
        self.id
    }

    pub fn has_errors(&self) -> bool {
        self.errors.any()
    }

    fn line(&self, cx: &App) -> Option<InputLine> {
        let document = self.document.read(cx);
        document.input(self.id).map(|row| row.line.clone())
    }

    fn set(&mut self, cx: &mut Context<Self>, edit: InputEdit) {
        let id = self.id;
        form::edit(&self.document, cx, |model| model.edit_input_line(id, edit));
    }

    /// Moves the line to another input, and shows that one's name.
    fn move_to(&mut self, input: u32, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id;
        if self.line(cx).is_none_or(|line| line.input == Some(input)) {
            return;
        }
        form::edit(&self.document, cx, |model| {
            model.move_input_line(id, input, usize::MAX)
        });
        let name = self.document.read(cx).model().input_name(input);
        self.errors.clear(Field::InputName);
        self.inputs.set(Field::InputName, name, window, cx);
        cx.notify();
    }

    fn choose_curve_kind(&mut self, kind: CurveKind, cx: &mut Context<Self>) {
        let Some(line) = self.line(cx) else { return };
        if curve_kind(&line.curve) == kind {
            return;
        }
        let amount = match line.curve {
            Curve::Differential(amount) | Curve::Expo(amount) => amount,
            _ => self.curve_value.read(cx).value(cx),
        };
        let curve = match kind {
            CurveKind::Differential => Curve::Differential(amount),
            CurveKind::Expo => Curve::Expo(amount),
            CurveKind::Function => {
                let chosen = self.curve_function.read(cx).selected_value().copied();
                Curve::Function(chosen.unwrap_or(CurveFunction::PositiveOnly))
            }
            CurveKind::Custom => {
                let chosen = self.custom_curve.read(cx).selected_value().copied();
                Curve::Custom(chosen.unwrap_or(0))
            }
            CurveKind::Unknown => return,
        };
        // The field that it belongs to is gone or has a valid value now.
        self.errors.clear(Field::Curve);
        self.set(cx, InputEdit::Curve(curve));
    }

    fn type_in(&mut self, field: Field, text: &str, cx: &mut Context<Self>) {
        let Some(line) = self.line(cx) else { return };
        let id = self.id;
        let result = match (field, line.input) {
            (Field::InputName, Some(input)) => {
                let name = form::name(text, MAX_INPUT_NAME_BYTES);
                let change =
                    name.map(|name| move |model: &mut Model| model.set_input_name(input, &name));
                self.document.update(cx, |document, cx| {
                    cx.notify();
                    document.type_text(Typing::InputName(input), change)
                })
            }
            _ => {
                let change = typed_edit(field, text, &line)
                    .map(|edit| move |model: &mut Model| model.edit_input_line(id, edit));
                self.document.update(cx, |document, cx| {
                    cx.notify();
                    document.type_text(Typing::InputLine(id, field), change)
                })
            }
        };
        self.errors.note(field, result);
        cx.notify();
    }

    fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        let id = self.id;
        match action {
            Action::MoveUp => self.step(false, cx),
            Action::MoveDown => self.step(true, cx),
            Action::Delete => {
                form::edit(&self.document, cx, |model| model.delete_input_line(id));
                cx.emit(Closed);
            }
            Action::Done => cx.emit(Closed),
        }
    }

    /// Moves the line within its input.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let id = self.id;
        let document = self.document.read(cx);
        let input = document.input(id).and_then(|row| row.line.input);
        let place = document.input_place(id);
        let position = place.and_then(|place| form::step(place, down));
        if let (Some(input), Some(position)) = (input, position) {
            form::edit(&self.document, cx, |model| {
                model.move_input_line(id, input, position)
            });
        }
    }

    fn curve_field(&self, line: &InputLine, cx: &mut Context<Self>) -> gpui::Div {
        let kind = Select::new(&self.curve_kind)
            .small()
            .w(px(120.))
            .accessibility_label("Curve");
        let backwards = is_backwards(&line.curve);
        let controls = match &line.curve {
            Curve::Differential(_) | Curve::Expo(_) => {
                h_flex().gap_2().child(kind).child(self.curve_value.clone())
            }
            Curve::Function(_) => h_flex().gap_2().child(kind).child(
                Select::new(&self.curve_function)
                    .small()
                    .w(px(220.))
                    .accessibility_label("Function"),
            ),
            Curve::Custom(number) => {
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(kind)
                    .child(form::curve_controls(
                        &self.custom_curve,
                        backwards,
                        *number == 0,
                        cx.listener(|this, backwards: &bool, _, cx| {
                            if let Some(Curve::Custom(number)) =
                                this.line(cx).map(|line| line.curve)
                            {
                                let number = number.saturating_abs();
                                let number = if *backwards { -number } else { number };
                                this.set(cx, InputEdit::Curve(Curve::Custom(number)));
                            }
                        }),
                    ))
            }
            Curve::Unknown { .. } => h_flex().gap_2().child(kind),
        };
        let help = match &line.curve {
            Curve::Differential(Amount::Percent(0)) | Curve::Expo(Amount::Percent(0)) => {
                "A straight line."
            }
            Curve::Differential(_) => {
                "Above 0, less travel on the negative side. Below 0, less on the positive."
            }
            Curve::Expo(_) => "Above 0, the middle is less sensitive. Below 0, more.",
            Curve::Function(_) => "x is the source's value.",
            Curve::Custom(_) => "The curve's own shape can't be edited here yet.",
            Curve::Unknown { .. } => "The app doesn't know this curve. It is kept as it is.",
        };
        labelled("Curve, before the weight", controls, cx).child(hint(help, cx))
    }
}

impl Render for InputEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        let Some(line) = document.input(self.id).map(|row| row.line.clone()) else {
            return div();
        };
        let place = document
            .input_place(self.id)
            .filter(|_| line.input.is_some());

        let input = labelled(
            "Input",
            Select::new(&self.input)
                .small()
                .w(px(130.))
                .accessibility_label("Input"),
            cx,
        );
        let source = form::select_with_check(
            "Source",
            &self.source,
            "Invert",
            line.source.inverted,
            line.source.is_none(),
            cx.listener(|this, inverted: &bool, _, cx| {
                if let Some(mut line) = this.line(cx) {
                    line.source.inverted = *inverted;
                    this.set(cx, InputEdit::Source(line.source));
                }
            }),
            cx,
        );
        let sides = [Side::Both, Side::Positive, Side::Negative]
            .map(|side| (describe::side(side).into(), side));
        let side = form::one_of(
            "side",
            sides.into(),
            &line.side,
            cx,
            |this: &mut Self, side, cx| {
                this.set(cx, InputEdit::Side(side));
            },
        );
        let switch = form::select_with_check(
            "Used when",
            &self.switch,
            "Not",
            line.switch.inverted,
            line.switch.is_none(),
            cx.listener(|this, inverted: &bool, _, cx| {
                if let Some(mut line) = this.line(cx) {
                    line.switch.inverted = *inverted;
                    this.set(cx, InputEdit::Switch(line.switch));
                }
            }),
            cx,
        );
        let modes = form::flight_modes(line.flight_modes, cx, |this: &mut Self, modes, cx| {
            this.set(cx, InputEdit::FlightModes(modes));
        });
        let trim = labelled(
            "Trim",
            Select::new(&self.trim)
                .small()
                .w(px(140.))
                .accessibility_label("Trim"),
            cx,
        );
        let text = |field, cx: &App| self.inputs.show(field, "", &self.errors, cx);
        let input_name = labelled("Input's name", text(Field::InputName, cx), cx);
        let name = labelled("Line's name", text(Field::Name, cx), cx);
        // The radio only uses the scale for a sensor's value.
        let has_scale = is_sensor(&line.source) || line.scale != 0;
        let scale = has_scale.then(|| {
            labelled("Scale", text(Field::Scale, cx), cx).child(hint(
                "The sensor's value that counts as 100%, without its decimal point: 200 for \
                 20.0 V.",
                cx,
            ))
        });

        form::body(cx)
            .child(
                row()
                    .child(input)
                    .when(line.input.is_some(), |row| row.child(input_name))
                    .child(source)
                    .child(labelled("Works on", side, cx)),
            )
            .child(
                row()
                    .child(labelled("Weight", self.weight.clone(), cx))
                    .child(labelled("Offset", self.offset.clone(), cx)),
            )
            .child(row().child(self.curve_field(&line, cx)))
            .child(row().child(switch).child(modes))
            .child(row().child(trim).child(name).children(scale))
            .children(self.errors.list(cx))
            .child(form::line_actions("Delete line", place, cx, Self::act))
    }
}

/// Whether the model's own curve is read from right to left.
fn is_backwards(curve: &Curve) -> bool {
    matches!(curve, Curve::Custom(number) if *number < 0)
}

/// Whether the source is a telemetry sensor. The library doesn't have those by
/// name yet.
fn is_sensor(source: &Source) -> bool {
    matches!(&source.kind, SourceKind::Unknown(name) if name.starts_with("tele("))
}

fn amount_edit(field: Field, amount: Amount, line: &InputLine) -> Option<InputEdit> {
    match (field, &line.curve) {
        (Field::Weight, _) => Some(InputEdit::Weight(amount)),
        (Field::Offset, _) => Some(InputEdit::Offset(amount)),
        (Field::Curve, Curve::Differential(_)) => {
            Some(InputEdit::Curve(Curve::Differential(amount)))
        }
        (Field::Curve, Curve::Expo(_)) => Some(InputEdit::Curve(Curve::Expo(amount))),
        _ => None,
    }
}

/// The change that typing `text` into a field asks for.
fn typed_edit(field: Field, text: &str, line: &InputLine) -> Result<InputEdit, String> {
    match field {
        Field::Name => Ok(InputEdit::Name(form::line_name(text)?)),
        Field::Scale => (text.trim().parse().ok())
            .filter(|scale| *scale <= MAX_SCALE)
            .map(InputEdit::Scale)
            .ok_or_else(|| format!("Type a whole number from 0 to {MAX_SCALE}")),
        _ => amount_edit(field, form::whole_percent(text, MAX_INPUT_PERCENT)?, line)
            .ok_or_else(|| "This isn't a setting of an input line".into()),
    }
}
