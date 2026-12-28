// SPDX-License-Identifier: GPL-3.0-or-later

//! Logical switches in words.

use tx_workshop_model::{
    Combination, Comparison, Condition, EdgeEnd, LogicalSwitch, RadioType, Source,
    SourceComparison, SourceKind, Switch,
};

use crate::Described;
use crate::number::{self, Format};

pub fn source(source: &Source, model: &Described) -> String {
    match source.is_none() {
        true => "---".into(),
        false => model.names.label(source),
    }
}

pub fn switch(switch: &Switch, model: &Described) -> String {
    match switch.is_none() {
        true => "---".into(),
        false => model.names.switch_label(switch),
    }
}

/// The function by the name that the radio shows.
pub fn sign(condition: &Condition, radio: &RadioType) -> &'static str {
    let is_narrow = radio.screen.0 < 200;
    match condition {
        Condition::None => "---",
        Condition::Number { comparison, .. } => match comparison {
            Comparison::Equal => "a=x",
            Comparison::AlmostEqual => "a~x",
            Comparison::Above => "a>x",
            Comparison::Below => "a<x",
            Comparison::AbsoluteAbove => "|a|>x",
            Comparison::AbsoluteBelow => "|a|<x",
            Comparison::Change => "Δ≥x",
            Comparison::AbsoluteChange => "|Δ|≥x",
        },
        Condition::Sources { comparison, .. } => match comparison {
            SourceComparison::Equal => "a=b",
            SourceComparison::Greater => "a>b",
            SourceComparison::Less => "a<b",
        },
        Condition::Switches { combination, .. } => match combination {
            Combination::And => "AND",
            Combination::Or => "OR",
            Combination::Xor => "XOR",
        },
        Condition::Sticky { .. } if is_narrow => "Stky",
        Condition::Sticky { .. } => "Sticky",
        Condition::Edge { .. } => "Edge",
        Condition::Timer { .. } if is_narrow => "Tim",
        Condition::Timer { .. } => "Timer",
        _ => "?",
    }
}

/// The function by the radio's name and in words, for the list to choose it
/// from.
pub fn function(condition: &Condition, radio: &RadioType) -> String {
    let words = match condition {
        Condition::None => "Not used",
        Condition::Number { comparison, .. } => match comparison {
            Comparison::Equal => "A source equals a number",
            Comparison::AlmostEqual => "A source is about a number",
            Comparison::Above => "A source is above a number",
            Comparison::Below => "A source is below a number",
            Comparison::AbsoluteAbove => "Without its sign, a source is above a number",
            Comparison::AbsoluteBelow => "Without its sign, a source is below a number",
            Comparison::Change => "A source changes one way",
            Comparison::AbsoluteChange => "A source changes either way",
        },
        Condition::Sources { comparison, .. } => match comparison {
            SourceComparison::Equal => "A source equals another",
            SourceComparison::Greater => "A source is above another",
            SourceComparison::Less => "A source is below another",
        },
        Condition::Switches { combination, .. } => match combination {
            Combination::And => "Both switches are on",
            Combination::Or => "At least one switch is on",
            Combination::Xor => "Exactly one switch is on",
        },
        Condition::Sticky { .. } => "From one switch until another",
        Condition::Edge { .. } => "A pulse from a switch",
        Condition::Timer { .. } => "On and off in turn",
        Condition::Unknown(name) => return format!("Unknown: {name}"),
        _ => "Unknown",
    };
    format!("{}: {words}", sign(condition, radio))
}

pub fn condition(condition: &Condition, model: &Described) -> String {
    let source = |value: &Source| source(value, model);
    let switch = |value: &Switch| switch(value, model);
    let time = |tenths: u32| number::seconds(i32::try_from(tenths).unwrap_or(i32::MAX));
    match condition {
        Condition::None => "---".into(),
        Condition::Number {
            comparison,
            source: from,
            number,
        } => {
            let format = Format::of_source(from, model);
            let from = source(from);
            let to = format.with_unit(*number);
            match comparison {
                Comparison::Equal => format!("{from} is {to}"),
                Comparison::AlmostEqual => format!("{from} is about {to}"),
                Comparison::Above => format!("{from} is above {to}"),
                Comparison::Below => format!("{from} is below {to}"),
                Comparison::AbsoluteAbove => format!("{from} without its sign is above {to}"),
                Comparison::AbsoluteBelow => format!("{from} without its sign is below {to}"),
                Comparison::Change => {
                    let size = format.with_unit(number.saturating_abs());
                    let way = if *number < 0 { "down" } else { "up" };
                    format!("{from} goes {way} by {size} or more")
                }
                Comparison::AbsoluteChange => format!("{from} changes by {to} or more"),
            }
        }
        Condition::Sources {
            comparison,
            first,
            second,
        } => {
            let how = match comparison {
                SourceComparison::Equal => "equals",
                SourceComparison::Greater => "is above",
                SourceComparison::Less => "is below",
            };
            format!("{} {how} {}", source(first), source(second))
        }
        Condition::Switches {
            combination,
            first,
            second,
        } => {
            let (first, second) = (switch(first), switch(second));
            match combination {
                Combination::And => format!("{first} and {second}"),
                Combination::Or => format!("{first} or {second}"),
                Combination::Xor => format!("Either {first} or {second}, not both"),
            }
        }
        Condition::Sticky { on, off } => format!("From {} until {}", switch(on), switch(off)),
        Condition::Edge {
            switch: from,
            start,
            end,
        } => {
            let (from, start) = (switch(from), time(*start));
            match end {
                EdgeEnd::Before(end) => {
                    format!("{from} released after {start} to {} s", time(*end))
                }
                EdgeEnd::Never => format!("{from} released after {start} s or more"),
                EdgeEnd::AtOnce => format!("{from} has been on for {start} s"),
            }
        }
        Condition::Timer { on, off } => format!("On for {} s, off for {} s", time(*on), time(*off)),
        other => function(other, model.words()),
    }
}

pub fn summary(logical: &LogicalSwitch, model: &Described) -> String {
    let mut parts = vec![match &logical.condition {
        Condition::None | Condition::Unknown(_) => condition(&logical.condition, model),
        known => format!(
            "{}: {}",
            sign(known, model.words()),
            condition(known, model)
        ),
    }];
    if !logical.and_switch.is_none() {
        parts.push(format!("and {}", switch(&logical.and_switch, model)));
    }
    for (name, time) in [("delay", logical.delay), ("duration", logical.duration)] {
        if time != 0 {
            parts.push(format!("{name} {} s", number::seconds(time)));
        }
    }
    if logical.keeps_state {
        parts.push("keeps its state".into());
    }
    parts.join(", ")
}

/// The name that the radio shows, such as `L01`.
pub fn title(number: u8, model: &Described) -> String {
    (model.names).own_label(&SourceKind::LogicalSwitch(number).into())
}
