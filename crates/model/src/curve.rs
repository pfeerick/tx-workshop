// SPDX-License-Identifier: GPL-3.0-or-later

use crate::amount::Amount;
use crate::error::Error;
use crate::item::Item;
use crate::radios::RadioType;
use crate::text::Style;

/// Custom curves are numbered from 1 to this.
pub const CURVES: i32 = 32;

/// What a line does to its value before the weight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Curve {
    /// From -100 to 100. A positive number makes the negative side smaller, a
    /// negative number the positive side. 0 is a straight line.
    Differential(Amount),
    /// From -100 to 100. A positive number makes the middle less sensitive. 0
    /// is a straight line.
    Expo(Amount),
    Function(CurveFunction),
    /// One of the model's own curves, counted from 1. A negative number reads
    /// the curve from right to left, and 0 is no curve.
    Custom(i32),
    /// Something that this library doesn't know. It is kept as it is.
    Unknown {
        kind: String,
        value: String,
    },
}

/// The fixed curves, where x is the value that goes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveFunction {
    /// x above 0, otherwise 0.
    PositiveOnly = 1,
    /// x below 0, otherwise 0.
    NegativeOnly = 2,
    /// x without its sign.
    Absolute = 3,
    /// 100% above 0, otherwise 0.
    FullAbove = 4,
    /// -100% below 0, otherwise 0.
    FullBelow = 5,
    /// 100% above 0, otherwise -100%.
    FullEitherSide = 6,
}

impl CurveFunction {
    pub const ALL: [CurveFunction; 6] = [
        CurveFunction::PositiveOnly,
        CurveFunction::NegativeOnly,
        CurveFunction::Absolute,
        CurveFunction::FullAbove,
        CurveFunction::FullBelow,
        CurveFunction::FullEitherSide,
    ];
}

impl Curve {
    /// A straight line. The file says nothing about the curve then.
    pub const NONE: Curve = Curve::Differential(Amount::Percent(0));

    /// Whether the line is straight, whatever kind of curve is chosen.
    pub fn is_none(&self) -> bool {
        matches!(
            self,
            Curve::Differential(Amount::Percent(0))
                | Curve::Expo(Amount::Percent(0))
                | Curve::Custom(0)
        )
    }

    pub(crate) fn amount(&self) -> Option<&Amount> {
        match self {
            Curve::Differential(amount) | Curve::Expo(amount) => Some(amount),
            _ => None,
        }
    }

    pub(crate) fn is_after_saving(&self, saved: &Curve, radio: &RadioType) -> bool {
        match (self, saved) {
            (Curve::Differential(given), Curve::Differential(saved))
            | (Curve::Expo(given), Curve::Expo(saved)) => given.is_after_saving(saved, radio),
            _ => self == saved,
        }
    }

    pub(crate) fn read(item: &Item) -> Curve {
        let kind = item.get_at(&["curve", "type"]);
        let value = item.get_at(&["curve", "value"]);
        let amount = Amount::parse(&value);
        match (kind.as_str(), &amount) {
            ("" | "0", _) => Some(Curve::Differential(amount)),
            ("1", _) => Some(Curve::Expo(amount)),
            ("2", Amount::Percent(number)) => CurveFunction::ALL
                .into_iter()
                .find(|function| *function as i32 == *number)
                .map(Curve::Function),
            ("3", Amount::Percent(number)) => Some(Curve::Custom(*number)),
            _ => None,
        }
        .unwrap_or(Curve::Unknown { kind, value })
    }

    pub(crate) fn write(&self, item: &mut Item, style: &Style) -> Result<(), Error> {
        let now = Curve::read(item);
        if *self == now {
            return Ok(());
        }
        let amount = |amount: &Amount| {
            amount.check(100, "a curve's value must be from -100 to 100")?;
            Ok(amount.code())
        };
        let (kind, value) = match self {
            Curve::Differential(value) => ("0", amount(value)?),
            Curve::Expo(value) => ("1", amount(value)?),
            Curve::Function(function) => ("2", (*function as i32).to_string()),
            Curve::Custom(number) => {
                check_custom(*number)?;
                ("3", number.to_string())
            }
            Curve::Unknown { .. } => return Err(Error::BadValue("not a kind of curve")),
        };
        for (key, value, now) in [
            ("type", kind, item.get_at(&["curve", "type"])),
            ("value", &value, item.get_at(&["curve", "value"])),
        ] {
            if *value != now && !(value == "0" && now.is_empty()) {
                item.set(&["curve", key], value, style);
            }
        }
        Ok(())
    }
}

pub(crate) fn check_custom(number: i32) -> Result<(), Error> {
    if (-CURVES..=CURVES).contains(&number) {
        Ok(())
    } else {
        Err(Error::BadValue("a curve must be from 1 to 32"))
    }
}
