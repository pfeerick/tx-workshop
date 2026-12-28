// SPDX-License-Identifier: GPL-3.0-or-later

//! How a setting of the radio can be edited, whatever it is.

use std::ops::RangeInclusive;

use crate::error::Error;
use crate::item::check_name;

/// What to show for a setting so that a person can change it. There are only
/// these few kinds, so one form fits all of the radio's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioControl {
    /// `None` if the file has something else.
    OnOff(Option<bool>),
    Choices {
        choices: Vec<RadioChoice>,
        /// A place in `choices`. `None` if the file has something else, which
        /// stays as it is until the person chooses.
        chosen: Option<usize>,
    },
    Number(RadioNumber),
    /// A name of unaccented letters, digits and symbols.
    Text {
        value: String,
        max_bytes: usize,
    },
    /// Any colour, as `0xRRGGBB`. `None` if the file has something else.
    Colour(Option<u32>),
}

impl RadioControl {
    /// What the setting is. `None` if the file has something else than the radio
    /// offers.
    pub fn value(&self) -> Option<RadioValue> {
        match self {
            RadioControl::OnOff(on) => on.map(RadioValue::OnOff),
            RadioControl::Choices { choices, chosen } => {
                let choice = choices.get((*chosen)?)?;
                Some(RadioValue::Choice(choice.code.clone()))
            }
            RadioControl::Number(number) => number.value.map(RadioValue::Number),
            RadioControl::Text { value, .. } => Some(RadioValue::Text(value.clone())),
            RadioControl::Colour(colour) => colour.map(RadioValue::Colour),
        }
    }

    /// What the setting is to the radio, which cuts off long names.
    pub(crate) fn meaning(&self) -> Option<RadioValue> {
        let mut value = self.value();
        if let (Some(RadioValue::Text(text)), RadioControl::Text { max_bytes, .. }) =
            (&mut value, self)
        {
            text.truncate(text.floor_char_boundary(*max_bytes));
        }
        value
    }

    pub(crate) fn check(&self, value: &RadioValue) -> Result<(), Error> {
        let (is_good, error) = match (self, value) {
            (RadioControl::OnOff(_), RadioValue::OnOff(_)) => (true, ""),
            (RadioControl::Choices { choices, .. }, RadioValue::Choice(code)) => (
                choices.iter().any(|choice| choice.code == *code),
                "the radio doesn't offer this",
            ),
            (RadioControl::Number(number), RadioValue::Number(value)) => (
                number.limits.contains(value) && (value - number.limits.start()) % number.step == 0,
                "the radio doesn't offer this number",
            ),
            (RadioControl::Text { max_bytes, .. }, RadioValue::Text(text)) => {
                let error = "this can only have unaccented letters, digits and symbols, and no more \
                             than the radio has room for";
                return check_name(text, *max_bytes, error);
            }
            (RadioControl::Colour(_), RadioValue::Colour(colour)) => {
                (*colour <= 0xFF_FFFF, "there is no such colour")
            }
            _ => (false, "not a value for this setting"),
        };
        match is_good {
            true => Ok(()),
            false => Err(Error::BadValue(error)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioChoice {
    /// For [`RadioValue::Choice`].
    pub code: String,
    pub label: String,
}

/// A number as the radio's screens show it, which can differ from the one in
/// the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioNumber {
    /// Can be outside the limits. `None` if the file has something else.
    pub value: Option<i32>,
    pub limits: RangeInclusive<i32>,
    /// The next number up, counted from the lowest.
    pub step: i32,
    pub unit: RadioUnit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioUnit {
    None,
    /// The highest one belongs to the text, such as `3 of 20`.
    Level(i32),
    /// From 0 to 4, where 2 is normal. The radio shows it from -2 to 2.
    Strength,
    Percent,
    /// The number is in tenths of a volt.
    Volts,
    Hertz,
    /// Added to what it usually is.
    AddedHertz,
    Milliseconds,
    Seconds,
    /// 0 turns it off.
    Minutes,
    /// The number is in tenths, and 10 changes nothing.
    Tenths,
    /// Steps up or down, of which this many are 100%. 0 changes nothing.
    Correction(i32),
    /// How much of the second of two colours there is: 0 is only the first, and
    /// this many is only the second.
    Mix(i32),
}

impl RadioUnit {
    pub fn text(self, value: i32) -> String {
        match self {
            RadioUnit::None => value.to_string(),
            RadioUnit::Level(highest) => format!("{value} of {highest}"),
            RadioUnit::Strength if value == 2 => "2 of 4 (normal)".to_owned(),
            RadioUnit::Strength => format!("{value} of 4"),
            RadioUnit::Percent => format!("{value}%"),
            RadioUnit::Volts => format!("{}.{} V", value / 10, value % 10),
            RadioUnit::Hertz => format!("{value} Hz"),
            RadioUnit::AddedHertz => format!("+{value} Hz"),
            RadioUnit::Milliseconds => format!("{value} ms"),
            RadioUnit::Seconds => format!("{value} s"),
            RadioUnit::Minutes => match value {
                0 => "Off".to_owned(),
                1 => "1 minute".to_owned(),
                _ => format!("{value} minutes"),
            },
            RadioUnit::Tenths => format!("{}.{} times", value / 10, value % 10),
            RadioUnit::Correction(_) if value == 0 => "No correction".to_owned(),
            RadioUnit::Correction(whole) => {
                format!("{:+.1}%", f64::from(value) * 100.0 / f64::from(whole))
            }
            RadioUnit::Mix(_) if value == 0 => "Only colour 1".to_owned(),
            RadioUnit::Mix(highest) if value == highest => "Only colour 2".to_owned(),
            RadioUnit::Mix(highest) if value * 2 == highest => "Half of each colour".to_owned(),
            RadioUnit::Mix(highest) => format!("{value} of {highest} towards colour 2"),
        }
    }
}

/// What a person changed a setting to. It has to fit the setting's
/// [`RadioControl`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioValue {
    OnOff(bool),
    /// The code of a [`RadioChoice`].
    Choice(String),
    Number(i32),
    Text(String),
    /// As `0xRRGGBB`.
    Colour(u32),
}

/// How a number in the file becomes the one on the radio's screens.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scale {
    /// In the file, from the lowest to the highest.
    pub lowest: i32,
    pub highest: i32,
    /// In the file too.
    pub step: i32,
    /// The number on the screen is this, plus `times` that in the file.
    pub add: i32,
    pub times: i32,
    pub unit: RadioUnit,
}

impl Scale {
    /// The file has the number that the radio shows.
    pub const fn plain(lowest: i32, highest: i32, unit: RadioUnit) -> Scale {
        Scale {
            lowest,
            highest,
            step: 1,
            add: 0,
            times: 1,
            unit,
        }
    }

    pub fn shown(&self, stored: i32) -> Option<i32> {
        self.times.checked_mul(stored)?.checked_add(self.add)
    }

    pub fn stored(&self, shown: i32) -> Option<i32> {
        let from_zero = shown.checked_sub(self.add)?;
        let stored = from_zero / self.times;
        let is_step = from_zero % self.times == 0
            && (self.lowest..=self.highest).contains(&stored)
            && (stored - self.lowest) % self.step == 0;
        is_step.then_some(stored)
    }

    pub fn number(&self, stored: Option<i32>) -> RadioNumber {
        let ends = [self.lowest, self.highest].map(|end| self.add + self.times * end);
        RadioNumber {
            value: stored.and_then(|stored| self.shown(stored)),
            limits: ends[0].min(ends[1])..=ends[0].max(ends[1]),
            step: (self.step * self.times).abs(),
            unit: self.unit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_can_count_down() {
        let brightness = Scale {
            add: 100,
            times: -1,
            ..Scale::plain(0, 99, RadioUnit::Percent)
        };
        let number = brightness.number(Some(20));
        assert_eq!((number.value, number.limits), (Some(80), 1..=100));
        assert_eq!(brightness.stored(1), Some(99));
        assert_eq!(brightness.stored(0), None);
        assert_eq!(brightness.stored(101), None);
        let delay = Scale {
            add: 150,
            times: 10,
            ..Scale::plain(-15, 85, RadioUnit::Milliseconds)
        };
        assert_eq!(delay.stored(100), Some(-5));
        assert_eq!(delay.stored(105), None);
        assert_eq!(delay.number(None).limits, 0..=1000);
        assert_eq!(delay.number(Some(i32::MAX)).value, None);
    }
}
