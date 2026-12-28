// SPDX-License-Identifier: GPL-3.0-or-later

//! Global variables in words.

use tx_workshop_model::{GlobalValue, GlobalVariable};

use crate::number::Format;

pub fn value(variable: &GlobalVariable, value: GlobalValue) -> String {
    match value {
        GlobalValue::Own(number) => Format::of_variable(variable).with_unit(number),
        GlobalValue::Of(mode) => format!("as in FM{mode}"),
        GlobalValue::Unknown(number) => format!("unknown ({number})"),
    }
}

/// The value in FM0, and in the modes that have something else.
pub fn values(variable: &GlobalVariable) -> String {
    let modes = variable.values.iter().enumerate();
    let texts: Vec<_> = modes
        .filter(|(mode, own)| *mode == 0 || **own != GlobalValue::Of(0))
        .map(|(mode, own)| format!("FM{mode} {}", value(variable, *own)))
        .collect();
    texts.join(", ")
}

/// The variable without its values, which are stored with the flight modes.
pub fn summary(variable: &GlobalVariable) -> String {
    let format = Format::of_variable(variable);
    let (low, high) = (variable.min, variable.max);
    let mut parts = vec![format!(
        "{} to {}",
        format.with_unit(low),
        format.with_unit(high)
    )];
    if variable.one_decimal {
        parts.push("one decimal".into());
    }
    if variable.popup {
        parts.push("shows changes".into());
    }
    if !variable.name.is_empty() {
        parts.push(format!("“{}”", variable.name));
    }
    parts.join(", ")
}

pub fn is_used(variable: &GlobalVariable) -> bool {
    let fm0 = variable.values[0] == GlobalValue::Own(0);
    let others = variable.values[1..].iter();
    !fm0 || !variable.name.is_empty() || others.into_iter().any(|own| *own != GlobalValue::Of(0))
}
