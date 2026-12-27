// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::RangeInclusive;

use crate::error::Error;
use crate::item::check_name;
use crate::mix::{FLIGHT_MODES, shorten};
use crate::section::{Reader, Section, SectionKind, plain_number};

/// Global variables on the T15. See
/// [`Model::set_global_variable_count`](crate::Model::set_global_variable_count).
pub const GLOBAL_VARIABLES: u8 = 9;
/// The most that any radio has.
pub const MAX_GLOBAL_VARIABLES: u8 = 15;
pub const MAX_GLOBAL_VARIABLE_NAME_BYTES: usize = 3;
/// A global variable goes from minus this to this.
pub const MAX_GLOBAL_VALUE: i32 = 1024;

pub(crate) const GLOBAL_VARIABLE_DATA: SectionKind = SectionKind {
    key: "gvars",
    values: &["name", "min", "max", "popup", "prec", "unit"],
    nested: &[],
    texts: &["name"],
    amounts: &[],
    normal: plain_number,
};

/// What a global variable is in one flight mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalValue {
    Own(i32),
    /// Whatever it is in another flight mode. Not for FM0.
    Of(u8),
    /// A number that makes no sense here.
    Unknown(i32),
}

impl GlobalValue {
    fn read(modes: &Reader, mode: u8, variable: &str) -> GlobalValue {
        let text = modes.get(&[&mode.to_string(), "gvars", variable, "val"]);
        if text.is_empty() && mode != 0 {
            return GlobalValue::Of(0);
        }
        let number = text.parse().unwrap_or(0);
        if (-MAX_GLOBAL_VALUE..=MAX_GLOBAL_VALUE).contains(&number) {
            return GlobalValue::Own(number);
        }
        let others = (0..FLIGHT_MODES as u8).map(GlobalValue::Of);
        let mut others = others.filter(|other| other.code(mode) == Some(number));
        others.next().unwrap_or(GlobalValue::Unknown(number))
    }

    /// The number in the file. `None` if the radio doesn't offer this in `mode`.
    fn code(self, mode: u8) -> Option<i32> {
        match self {
            GlobalValue::Own(value) => (-MAX_GLOBAL_VALUE..=MAX_GLOBAL_VALUE)
                .contains(&value)
                .then_some(value),
            // The other modes are counted without this one.
            GlobalValue::Of(other)
                if mode != 0 && other != mode && usize::from(other) < FLIGHT_MODES =>
            {
                let place = if other < mode { other } else { other - 1 };
                Some(MAX_GLOBAL_VALUE + 1 + i32::from(place))
            }
            _ => None,
        }
    }
}

/// Change one with
/// [`Model::edit_global_variable`](crate::Model::edit_global_variable).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GlobalVariable {
    /// Counted from 0.
    pub number: u8,
    pub name: String,
    /// The limits that the radio keeps to when someone changes the variable.
    pub min: i32,
    pub max: i32,
    /// Whether the limits and values are in tenths, so that 30 means 3.0.
    pub one_decimal: bool,
    /// Whether the radio shows a percent sign after it.
    pub percent: bool,
    /// Whether the radio shows a message when it changes.
    pub popup: bool,
    /// One for each flight mode, FM0 first.
    pub values: [GlobalValue; FLIGHT_MODES],
}

impl GlobalVariable {
    /// From `min` to `max`, or everything a variable can be if they make no
    /// sense.
    pub fn limits(&self) -> RangeInclusive<i32> {
        let limit = |limit: i32| limit.clamp(-MAX_GLOBAL_VALUE, MAX_GLOBAL_VALUE);
        if self.min <= self.max {
            limit(self.min)..=limit(self.max)
        } else {
            -MAX_GLOBAL_VALUE..=MAX_GLOBAL_VALUE
        }
    }

    pub(crate) fn read(variables: &Reader, modes: &Reader, number: u8) -> GlobalVariable {
        let entry = number.to_string();
        let whole = |key| variables.get(&[&entry, key]).parse().unwrap_or(0_i32);
        GlobalVariable {
            number,
            name: variables.get(&[&entry, "name"]),
            min: whole("min").saturating_sub(MAX_GLOBAL_VALUE),
            max: MAX_GLOBAL_VALUE.saturating_sub(whole("max")),
            one_decimal: whole("prec") == 1,
            percent: whole("unit") == 1,
            popup: whole("popup") == 1,
            values: std::array::from_fn(|mode| GlobalValue::read(modes, mode as u8, &entry)),
        }
    }
}

/// One change to one setting of a global variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GlobalVariableEdit {
    /// Up to [`MAX_GLOBAL_VARIABLE_NAME_BYTES`] letters.
    Name(String),
    /// From -1024 to the highest value. Values that are already lower stay as
    /// they are.
    Min(i32),
    /// From the lowest value to 1024. Values that are already higher stay as
    /// they are.
    Max(i32),
    /// Only moves the decimal point. The numbers in the file stay the same.
    OneDecimal(bool),
    Percent(bool),
    Popup(bool),
}

impl GlobalVariableEdit {
    /// Changes one setting. A value that already means the same is left as it
    /// is written, even if it is out of range.
    pub(crate) fn apply(&self, variables: &mut Section, now: &GlobalVariable) -> Result<(), Error> {
        let flag = |on: bool, now: bool| (if on { "1" } else { "0" }.to_owned(), on == now);
        // The other limit may itself be out of range in the file. That must not
        // leave this one without any value to take.
        let limit = |value: i32| value.clamp(-MAX_GLOBAL_VALUE, MAX_GLOBAL_VALUE);
        let (key, (value, same)) = match self {
            GlobalVariableEdit::Name(name) => {
                check_name(
                    name,
                    MAX_GLOBAL_VARIABLE_NAME_BYTES,
                    "a global variable's name can have up to 3 unaccented letters, digits and \
                     symbols",
                )?;
                ("name", (name.clone(), *name == now.name))
            }
            GlobalVariableEdit::Min(min) => {
                let same = *min == now.min;
                if !same && !(-MAX_GLOBAL_VALUE..=limit(now.max)).contains(min) {
                    return Err(Error::BadValue(
                        "the lowest value must be from -1024 to the highest value",
                    ));
                }
                let stored = min.saturating_add(MAX_GLOBAL_VALUE);
                ("min", (stored.to_string(), same))
            }
            GlobalVariableEdit::Max(max) => {
                let same = *max == now.max;
                if !same && !(limit(now.min)..=MAX_GLOBAL_VALUE).contains(max) {
                    return Err(Error::BadValue(
                        "the highest value must be from the lowest value to 1024",
                    ));
                }
                let stored = MAX_GLOBAL_VALUE.saturating_sub(*max);
                ("max", (stored.to_string(), same))
            }
            GlobalVariableEdit::OneDecimal(on) => ("prec", flag(*on, now.one_decimal)),
            GlobalVariableEdit::Percent(on) => ("unit", flag(*on, now.percent)),
            GlobalVariableEdit::Popup(on) => ("popup", flag(*on, now.popup)),
        };
        if !same {
            variables.set(&[&now.number.to_string(), key], &value);
        }
        Ok(())
    }
}

/// Sets the variable's value in one flight mode, whatever its limits are.
pub(crate) fn set_value(
    modes: &mut Section,
    now: &GlobalVariable,
    mode: u8,
    value: GlobalValue,
) -> Result<(), Error> {
    let before = now.values.get(usize::from(mode));
    let before = before.ok_or(Error::BadValue("a flight mode must be from FM0 to FM8"))?;
    if *before == value {
        return Ok(());
    }
    let code = value.code(mode).ok_or(Error::BadValue(
        "a global variable can't use the value of this flight mode here",
    ))?;
    let variable = now.number.to_string();
    let path = [&mode.to_string(), "gvars", &variable, "val"];
    modes.set(&path, &code.to_string());
    Ok(())
}

/// Whether `saved` has what the radio makes of a variable of `sent` when it
/// saves it without anyone having changed it.
pub(crate) fn is_after_saving(sent: &Section, saved: &Section, entry: &str) -> bool {
    let settings = |section: &Section| {
        GLOBAL_VARIABLE_DATA.values[1..]
            .iter()
            .map(|key| section.get(&[entry, key]).parse().unwrap_or(0_i64))
            .collect::<Vec<_>>()
    };
    let mut name = sent.get(&[entry, "name"]);
    shorten(&mut name, MAX_GLOBAL_VARIABLE_NAME_BYTES);
    name == saved.get(&[entry, "name"]) && settings(sent) == settings(saved)
}
