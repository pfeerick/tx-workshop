// SPDX-License-Identifier: GPL-3.0-or-later

//! The controls for the curve of a mix or an input line.

use gpui::{
    App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};
use gpui_component::{Sizable, h_flex, select::Select};
use tx_workshop_model::{Amount, Curve, CurveFunction};

use crate::describe;
use crate::document::{Document, Field};
use crate::form::{
    self, Choice, Choices, ValueEvent, ValueField, hint, labelled, on_choice, select, with_current,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Differential,
    Expo,
    Function,
    Custom,
    Unknown,
}

fn kind(curve: &Curve) -> Kind {
    match curve {
        Curve::Differential(_) => Kind::Differential,
        Curve::Expo(_) => Kind::Expo,
        Curve::Function(_) => Kind::Function,
        Curve::Custom(_) => Kind::Custom,
        Curve::Unknown { .. } => Kind::Unknown,
    }
}

/// The same curve with another amount, if it has one.
pub fn with_amount(curve: &Curve, amount: Amount) -> Option<Curve> {
    match curve {
        Curve::Differential(_) => Some(Curve::Differential(amount)),
        Curve::Expo(_) => Some(Curve::Expo(amount)),
        _ => None,
    }
}

pub enum CurveEvent {
    Chosen(Curve),
    /// The text of the amount.
    Typed(SharedString),
}

type Read = Box<dyn Fn(&Document) -> Option<Curve>>;

pub struct CurveField {
    document: Entity<Document>,
    /// Finds the line's curve as it is now.
    read: Read,
    kind: Choices<Kind>,
    /// How strong a differential or an expo is.
    amount: Entity<ValueField>,
    function: Choices<CurveFunction>,
    custom: Choices<i32>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CurveEvent> for CurveField {}

impl CurveField {
    pub fn new(
        document: &Entity<Document>,
        curve: &Curve,
        read: impl Fn(&Document) -> Option<Curve> + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<CurveField> {
        let document = document.clone();
        cx.new(|cx| CurveField::build(document, curve, Box::new(read), window, cx))
    }

    fn build(
        document: Entity<Document>,
        curve: &Curve,
        read: Read,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CurveField {
        let mut subscriptions = vec![cx.observe(&document, |_, _, cx| cx.notify())];
        let open = document.read(cx);
        let names = open.source_names().clone();
        let sources = form::source_choices(open);
        let number = match curve {
            Curve::Custom(number) => *number,
            _ => 0,
        };
        let (customs, current_custom) = form::curve_select(number, &open.described().curves);

        // By the names that the radio shows.
        let kinds = vec![
            Choice::new("Diff (differential)", Kind::Differential),
            Choice::new("Expo", Kind::Expo),
            Choice::new("Func (function)", Kind::Function),
            Choice::new("Cstm (custom)", Kind::Custom),
        ];
        let current = kind(curve);
        let kinds = with_current(kinds, current, || "Unknown".into());
        let kind = select(kinds, Some(current), false, window, cx);
        subscriptions.push(on_choice(&kind, cx, Self::choose_kind));

        let none = Amount::Percent(0);
        let amount = match curve {
            Curve::Differential(amount) | Curve::Expo(amount) => amount,
            _ => &none,
        };
        let (text, source) = form::amount_parts(amount, 0);
        let amount = ValueField::new(Field::Curve, text, source, &sources, &names, window, cx);
        subscriptions.push(cx.subscribe(&amount, |this, _, event, cx| match event {
            ValueEvent::Typed(text) => cx.emit(CurveEvent::Typed(text.clone())),
            ValueEvent::Source(source) => {
                let amount = Amount::Source(source.clone());
                let curve = (this.read)(this.document.read(cx));
                if let Some(curve) = curve.and_then(|curve| with_amount(&curve, amount)) {
                    cx.emit(CurveEvent::Chosen(curve));
                }
            }
        }));

        let functions = CurveFunction::ALL.map(|which| {
            let label = format!(
                "{}: {}",
                describe::function(which),
                describe::function_help(which)
            );
            Choice::new(label, which)
        });
        let which = match curve {
            Curve::Function(which) => *which,
            _ => CurveFunction::PositiveOnly,
        };
        let function = select(functions, Some(which), false, window, cx);
        subscriptions.push(on_choice(&function, cx, |_: &mut Self, which, cx| {
            cx.emit(CurveEvent::Chosen(Curve::Function(which)));
        }));

        let custom = select(customs, current_custom, true, window, cx);
        subscriptions.push(on_choice(&custom, cx, |this: &mut Self, number, cx| {
            let curve = (this.read)(this.document.read(cx));
            let backwards = matches!(curve, Some(Curve::Custom(old)) if old < 0);
            let number = if backwards { -number } else { number };
            cx.emit(CurveEvent::Chosen(Curve::Custom(number)));
        }));

        CurveField {
            document,
            read,
            kind,
            amount,
            function,
            custom,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_error(&mut self, error: bool, cx: &mut Context<Self>) {
        (self.amount).update(cx, |amount, cx| amount.set_error(error, cx));
    }

    fn choose_kind(&mut self, chosen: Kind, cx: &mut Context<Self>) {
        let Some(curve) = (self.read)(self.document.read(cx)) else {
            return;
        };
        if kind(&curve) == chosen {
            return;
        }
        let amount = match curve {
            Curve::Differential(amount) | Curve::Expo(amount) => amount,
            _ => self.amount.read(cx).value(cx),
        };
        let curve = match chosen {
            Kind::Differential => Curve::Differential(amount),
            Kind::Expo => Curve::Expo(amount),
            Kind::Function => {
                let which = self.function.read(cx).selected_value().copied();
                Curve::Function(which.unwrap_or(CurveFunction::PositiveOnly))
            }
            Kind::Custom => {
                let number = self.custom.read(cx).selected_value().copied();
                Curve::Custom(number.unwrap_or(0))
            }
            Kind::Unknown => return,
        };
        cx.emit(CurveEvent::Chosen(curve));
    }
}

impl Render for CurveField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(curve) = (self.read)(self.document.read(cx)) else {
            return div();
        };
        let kind = Select::new(&self.kind)
            .small()
            .w(px(150.))
            .accessibility_label("Curve");
        let controls = h_flex().gap_2().items_start().child(kind);
        let controls = match &curve {
            Curve::Differential(_) | Curve::Expo(_) => controls.child(self.amount.clone()),
            Curve::Function(_) => controls.child(
                Select::new(&self.function)
                    .small()
                    .w(px(260.))
                    .accessibility_label("Function"),
            ),
            Curve::Custom(number) => controls.child(form::curve_controls(
                &self.custom,
                *number < 0,
                *number == 0,
                cx.listener(|this, backwards: &bool, _, cx| {
                    let curve = (this.read)(this.document.read(cx));
                    if let Some(Curve::Custom(number)) = curve {
                        let number = number.saturating_abs();
                        let number = if *backwards { -number } else { number };
                        cx.emit(CurveEvent::Chosen(Curve::Custom(number)));
                    }
                }),
            )),
            Curve::Unknown { .. } => controls,
        };
        let help = match &curve {
            Curve::Differential(Amount::Percent(0)) | Curve::Expo(Amount::Percent(0)) => {
                "A straight line."
            }
            Curve::Differential(_) => {
                "Above 0, less travel on the negative side. Below 0, less on the positive."
            }
            Curve::Expo(_) => "Above 0, the middle is less sensitive. Below 0, more.",
            Curve::Function(_) => "x is the source's value.",
            Curve::Custom(_) => "The Curves screen has the curve's shape.",
            Curve::Unknown { .. } => "The app doesn't know this curve. It is kept as it is.",
        };
        labelled("Curve, before the weight", controls, cx).child(hint(help, cx))
    }
}
