// SPDX-License-Identifier: GPL-3.0-or-later

use crate::amount::{check_amount_source, source_after_saving};
use crate::curve::check_custom;
use crate::error::Error;
use crate::item::check_name;
use crate::mix::{MAX_NAME_BYTES, shorten};
use crate::names::{Source, Support};
use crate::radios::RadioType;
use crate::section::{Layout, Reader, Section, SectionKind, plain_number};

/// Limits go this far from 0, in tenths of a percent, or up to
/// [`MAX_EXTENDED_LIMIT`] if the model has extended limits.
pub const MAX_LIMIT: i32 = 1000;
pub const MAX_EXTENDED_LIMIT: i32 = 1500;
/// A subtrim goes from minus this to this, in tenths of a percent.
pub const MAX_SUBTRIM: i32 = 1000;
/// The pulse length in the middle, in microseconds, unless a channel has its own.
pub const DEFAULT_CENTER: i32 = 1500;
/// How far a channel's own centre can be from [`DEFAULT_CENTER`].
pub const MAX_CENTER_SHIFT: i32 = 500;

pub(crate) const OUTPUTS: SectionKind = SectionKind {
    key: "limitData",
    layout: Layout::Numbered,
    values: &[
        "min",
        "max",
        "offset",
        "symetrical",
        "revert",
        "curve",
        "ppmCenter",
        "name",
    ],
    nested: &[],
    texts: &["name"],
    amounts: &["min", "max", "offset"],
    written_by_radio: &[],
    normal: plain_number,
};

pub(crate) const EXTENDED_LIMITS: SectionKind = SectionKind {
    key: "extendedLimits",
    layout: Layout::Value,
    values: &[],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: plain_number,
};

/// A channel's limit or subtrim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Limit {
    /// The value itself, in tenths of a percent: -1000 is -100%.
    Tenths(i32),
    /// Usually a global variable. Its value is in whole percents.
    Source(Source),
}

impl Limit {
    /// The file has the difference from `default`.
    fn parse(text: &str, default: i32) -> Limit {
        if text.is_empty() {
            return Limit::Tenths(default);
        }
        match text.parse::<i32>() {
            Ok(difference) => Limit::Tenths(default.saturating_add(difference)),
            Err(_) => Limit::Source(Source::parse_amount(text)),
        }
    }

    fn code(&self, default: i32) -> String {
        match self {
            Limit::Tenths(tenths) => (tenths - default).to_string(),
            Limit::Source(source) => source.to_string(),
        }
    }

    fn is_after_saving(&self, saved: &Limit, radio: &RadioType) -> bool {
        match (self, saved) {
            (Limit::Source(given), Limit::Source(saved)) => {
                source_after_saving(given, saved, radio)
            }
            _ => self == saved,
        }
    }
}

/// The settings of one output channel. The curve comes first, then the subtrim
/// and the limits, and then the reverse. Change them with
/// [`Model::edit_output`](crate::Model::edit_output).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Output {
    /// Counted from 0.
    pub channel: u32,
    pub name: String,
    /// -100% unless the file says otherwise.
    pub min: Limit,
    /// 100% unless the file says otherwise.
    pub max: Limit,
    pub subtrim: Limit,
    /// With a subtrim, both sides keep their slope and the result is cut off at
    /// the limits. Otherwise full stick still reaches both limits, so the two
    /// sides get different slopes.
    pub symmetrical: bool,
    pub reversed: bool,
    /// One of the model's own curves, counted from 1. A negative number reads
    /// the curve from right to left, and 0 is no curve.
    pub curve: i32,
    /// The pulse length in the middle, in microseconds.
    pub center: i32,
}

impl Output {
    pub(crate) fn read(entry: &Reader, channel: u32) -> Output {
        let number = channel.to_string();
        let text = |key| entry.get(&[&number, key]);
        let whole = |key| text(key).parse::<i32>().unwrap_or(0);
        Output {
            channel,
            name: text("name"),
            min: Limit::parse(&text("min"), -MAX_LIMIT),
            max: Limit::parse(&text("max"), MAX_LIMIT),
            subtrim: Limit::parse(&text("offset"), 0),
            symmetrical: whole("symetrical") == 1,
            reversed: whole("revert") == 1,
            curve: whole("curve"),
            center: DEFAULT_CENTER.saturating_add(whole("ppmCenter")),
        }
    }

    /// Whether everything but the name is as in a new model.
    pub fn is_default(&self) -> bool {
        let unnamed = Output {
            name: String::new(),
            ..self.clone()
        };
        unnamed == Output::new(self.channel)
    }

    fn new(channel: u32) -> Output {
        Output {
            channel,
            name: String::new(),
            min: Limit::Tenths(-MAX_LIMIT),
            max: Limit::Tenths(MAX_LIMIT),
            subtrim: Limit::Tenths(0),
            symmetrical: false,
            reversed: false,
            curve: 0,
            center: DEFAULT_CENTER,
        }
    }

    /// Names in these settings of things that the radio doesn't have. It
    /// replaces them when it saves the model.
    pub fn missing_on(&self, radio: &RadioType) -> Vec<String> {
        let mut names = Vec::new();
        for limit in [&self.min, &self.max, &self.subtrim] {
            if let Limit::Source(source) = limit
                && source.support(radio) == Support::Missing
                && !names.contains(&source.to_string())
            {
                names.push(source.to_string());
            }
        }
        names
    }
}

/// One change to one setting of an output channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputEdit {
    /// Up to [`RadioType::channel_name_bytes`] letters. The radio cuts off the
    /// rest.
    Name(String),
    /// From -100% to 0%, or from -150% with extended limits.
    Min(Limit),
    /// From 0% to 100%, or to 150% with extended limits.
    Max(Limit),
    /// From -100% to 100%.
    Subtrim(Limit),
    Symmetrical(bool),
    Reversed(bool),
    /// From -32 to 32.
    Curve(i32),
    /// From 1000 to 2000.
    Center(i32),
}

impl OutputEdit {
    /// Every edit that brings a channel back to what a new model has, except
    /// for its name.
    pub(crate) fn defaults() -> [OutputEdit; 7] {
        let new = Output::new(0);
        [
            OutputEdit::Min(new.min),
            OutputEdit::Max(new.max),
            OutputEdit::Subtrim(new.subtrim),
            OutputEdit::Symmetrical(new.symmetrical),
            OutputEdit::Reversed(new.reversed),
            OutputEdit::Curve(new.curve),
            OutputEdit::Center(new.center),
        ]
    }

    /// Changes one setting. A value that already means the same is left as it
    /// is written, even if it is out of range.
    pub(crate) fn apply(
        &self,
        outputs: &mut Section,
        channel: u32,
        extended: bool,
    ) -> Result<(), Error> {
        let now = Output::read(&outputs.reader(), channel);
        let furthest = if extended {
            MAX_EXTENDED_LIMIT
        } else {
            MAX_LIMIT
        };
        let limit =
            |limit: &Limit, now: &Limit, default, range: std::ops::RangeInclusive<i32>, error| {
                if limit != now {
                    match limit {
                        Limit::Tenths(tenths) if !range.contains(tenths) => {
                            return Err(Error::BadValue(error));
                        }
                        Limit::Source(source) => check_amount_source(source)?,
                        Limit::Tenths(_) => {}
                    }
                }
                Ok((limit.code(default), limit == now))
            };
        let flag = |on: bool, now: bool| (if on { "1" } else { "0" }.to_owned(), on == now);
        let (key, (value, same)) = match self {
            OutputEdit::Name(name) => {
                check_name(
                    name,
                    MAX_NAME_BYTES,
                    "a channel's name can have up to 6 unaccented letters, digits and symbols",
                )?;
                ("name", (name.clone(), *name == now.name))
            }
            OutputEdit::Min(min) => {
                let error = if extended {
                    "a lower limit must be from -150 to 0"
                } else {
                    "a lower limit must be from -100 to 0"
                };
                (
                    "min",
                    limit(min, &now.min, -MAX_LIMIT, -furthest..=0, error)?,
                )
            }
            OutputEdit::Max(max) => {
                let error = if extended {
                    "an upper limit must be from 0 to 150"
                } else {
                    "an upper limit must be from 0 to 100"
                };
                ("max", limit(max, &now.max, MAX_LIMIT, 0..=furthest, error)?)
            }
            OutputEdit::Subtrim(subtrim) => {
                let (range, error) = (
                    -MAX_SUBTRIM..=MAX_SUBTRIM,
                    "a subtrim must be from -100 to 100",
                );
                ("offset", limit(subtrim, &now.subtrim, 0, range, error)?)
            }
            OutputEdit::Symmetrical(on) => ("symetrical", flag(*on, now.symmetrical)),
            OutputEdit::Reversed(on) => ("revert", flag(*on, now.reversed)),
            OutputEdit::Curve(number) => {
                if *number != now.curve {
                    check_custom(*number)?;
                }
                ("curve", (number.to_string(), *number == now.curve))
            }
            OutputEdit::Center(center) => {
                let shift = center.saturating_sub(DEFAULT_CENTER);
                let same = *center == now.center;
                if !same && !(-MAX_CENTER_SHIFT..=MAX_CENTER_SHIFT).contains(&shift) {
                    return Err(Error::BadValue("a centre must be from 1000 to 2000"));
                }
                ("ppmCenter", (shift.to_string(), same))
            }
        };
        if !same {
            outputs.set(&[&channel.to_string(), key], &value);
        }
        Ok(())
    }
}

/// Whether `saved` is what the radio makes of the settings `sent` when it saves
/// them without anyone having changed them.
pub(crate) fn is_after_saving(sent: &Output, saved: &Output, radio: &RadioType) -> bool {
    let mut given = sent.clone();
    shorten(&mut given.name, radio.channel_name_bytes);
    if !given.min.is_after_saving(&saved.min, radio)
        || !given.max.is_after_saving(&saved.max, radio)
        || !given.subtrim.is_after_saving(&saved.subtrim, radio)
    {
        return false;
    }
    given.min = saved.min.clone();
    given.max = saved.max.clone();
    given.subtrim = saved.subtrim.clone();
    given == *saved
}
