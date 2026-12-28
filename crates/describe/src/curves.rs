// SPDX-License-Identifier: GPL-3.0-or-later

//! Curves in words.

use tx_workshop_model::{Curve, CustomCurve};

use crate::Described;

/// The type and number of points in the radio's words.
pub fn shape(curve: &CustomCurve) -> String {
    let kind = match curve.positions {
        Some(_) => "Custom",
        None => "Standard",
    };
    let smooth = if curve.smooth { ", smooth" } else { "" };
    format!("{kind}, {} points{smooth}", curve.heights.len())
}

pub fn summary(curve: &CustomCurve) -> String {
    if !curve.is_used() {
        return "Not used".into();
    }
    let points = curve.heights.iter().enumerate();
    let points = points.map(|(index, height)| match &curve.positions {
        Some(positions) => format!("({}, {height})", positions.get(index).unwrap_or(&100)),
        None => height.to_string(),
    });
    let points: Vec<_> = points.collect();
    let mut summary = format!("{}: {}", shape(curve), points.join(", "));
    if !curve.name.is_empty() {
        summary += &format!(", “{}”", curve.name);
    }
    summary
}

/// What uses a curve, such as `I01` and `CH2`.
pub fn users(number: u8, model: &Described) -> Vec<String> {
    let is_it = |other: i32| other.unsigned_abs() == u32::from(number);
    let has_it = |curve: &Curve| matches!(curve, Curve::Custom(other) if is_it(*other));
    let inputs = (model.inputs.iter())
        .filter(|row| has_it(&row.line.curve))
        .map(|row| crate::input(row.line.input, &model.names));
    let mixes = (model.mixes.iter())
        .filter(|line| has_it(&line.mix.curve))
        .map(|line| format!("{} mix", crate::channel(line.mix.channel)));
    let outputs = (model.outputs.iter())
        .filter(|row| is_it(row.output.curve))
        .map(|row| format!("{} output", crate::channel(Some(row.output.channel))));
    let mut users: Vec<_> = inputs.chain(mixes).chain(outputs).collect();
    users.dedup();
    users
}
