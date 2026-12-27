// SPDX-License-Identifier: GPL-3.0-or-later

use crate::amount::{Amount, source_after_saving};
use crate::curve::Curve;
use crate::error::Error;
use crate::item::{Item, ListKind, check_name};
use crate::mix::{
    ALL_FLIGHT_MODES, FLIGHT_MODES, MAX_NAME_BYTES, flight_modes_code, missing_names,
    read_flight_modes, shorten, switch_after_saving,
};
use crate::names::{Source, Switch};
use crate::radios::RadioType;
use crate::section::{Layout, SectionKind, plain_number};
use crate::text::Style;

pub const INPUTS: u32 = 32;
pub const MAX_INPUT_LINES: usize = 64;
pub const MAX_INPUT_NAME_BYTES: usize = 4;
/// An input line's weight and offset go from minus this to this.
pub const MAX_INPUT_PERCENT: i32 = 100;
/// The largest number that the radio can store as a line's scale.
pub const MAX_SCALE: u32 = 16383;

pub(crate) const INPUT_LINES: ListKind = ListKind {
    key: "expoData",
    group: "chn",
    values: &[
        "chn",
        "srcRaw",
        "mode",
        "weight",
        "offset",
        "swtch",
        "flightModes",
        "trimSource",
        "scale",
        "name",
    ],
};

pub(crate) const INPUT_NAMES: SectionKind = SectionKind {
    key: "inputNames",
    layout: Layout::Numbered,
    values: &["val"],
    nested: &[],
    texts: &["val"],
    amounts: &[],
    written_by_radio: &[],
    normal: plain_number,
};

/// A new line that works on both sides at 100%. `source` goes in `srcRaw`.
pub(crate) fn new_input_line(source: &str) -> [(&'static str, &str); 10] {
    [
        ("chn", "0"),
        ("srcRaw", source),
        ("mode", "3"),
        ("weight", "100"),
        ("offset", "0"),
        ("swtch", "NONE"),
        ("flightModes", ALL_FLIGHT_MODES),
        ("trimSource", "0"),
        ("scale", "0"),
        ("name", ""),
    ]
}

/// Identifies an input line while its model is open, wherever it moves in the
/// list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InputLineId(pub(crate) u64);

/// The part of its source's range that a line works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Both,
    /// Zero and above.
    Positive,
    /// Below zero.
    Negative,
    /// The file says 0 or nothing. The radio never uses such a line.
    Never,
    /// A number that this library doesn't know.
    Unknown(i32),
}

impl Side {
    fn parse(number: i32) -> Side {
        match number {
            0 => Side::Never,
            1 => Side::Negative,
            2 => Side::Positive,
            3 => Side::Both,
            _ => Side::Unknown(number),
        }
    }
}

/// The trim that a line adds to its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputTrim {
    /// That of the stick the line takes its value from.
    OwnStick,
    None,
    /// Trim T1 to T4.
    Trim(u8),
    /// A number that this library doesn't know.
    Unknown(i32),
}

impl InputTrim {
    fn parse(number: i32) -> InputTrim {
        match number {
            0 => InputTrim::OwnStick,
            1 => InputTrim::None,
            -4..=-1 => InputTrim::Trim(-number as u8),
            _ => InputTrim::Unknown(number),
        }
    }
}

/// One line of an input. The radio uses only an input's first line whose
/// switch, flight mode and side all match, so one without a switch belongs
/// last. Change it with [`Model::edit_input_line`](crate::Model::edit_input_line).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InputLine {
    pub id: InputLineId,
    /// Counted from 0. `None` if the file has something that isn't a number.
    pub input: Option<u32>,
    pub source: Source,
    pub side: Side,
    pub weight: Amount,
    /// Added after the weight.
    pub offset: Amount,
    /// Comes before the weight.
    pub curve: Curve,
    pub switch: Switch,
    /// Whether the line works in each flight mode, FM0 first.
    pub flight_modes: [bool; FLIGHT_MODES],
    pub trim: InputTrim,
    /// Only for a telemetry source: the value that counts as 100%, with the
    /// sensor's decimals. 200 is 20.0 V for a sensor with one decimal.
    pub scale: i32,
    /// Names only this line. See [`Model::input_name`](crate::Model::input_name)
    /// for the input's name.
    pub name: String,
}

impl InputLine {
    pub(crate) fn read(item: &Item) -> InputLine {
        InputLine {
            id: InputLineId(item.id),
            input: item.group(&INPUT_LINES),
            source: Source::parse(&item.name_or_none("srcRaw")),
            side: Side::parse(item.number("mode")),
            weight: item.amount("weight"),
            offset: item.amount("offset"),
            curve: Curve::read(item),
            switch: Switch::parse(&item.name_or_none("swtch")),
            flight_modes: read_flight_modes(item),
            trim: InputTrim::parse(item.number("trimSource")),
            scale: item.number("scale"),
            name: item.get("name"),
        }
    }

    /// Names in this line of things that the radio doesn't have. It
    /// replaces them when it saves the model.
    pub fn missing_on(&self, radio: &RadioType) -> Vec<String> {
        let mut amounts = vec![&self.weight, &self.offset];
        amounts.extend(self.curve.amount());
        missing_names(&self.source, &amounts, &self.switch, radio)
    }
}

/// One change to one setting of an input line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEdit {
    Source(Source),
    Side(Side),
    /// From -100 to 100, or a source.
    Weight(Amount),
    /// From -100 to 100, or a source.
    Offset(Amount),
    Curve(Curve),
    Switch(Switch),
    /// Whether the line works in each flight mode, FM0 first.
    FlightModes([bool; FLIGHT_MODES]),
    Trim(InputTrim),
    /// Up to [`MAX_SCALE`].
    Scale(u32),
    /// Up to [`MAX_NAME_BYTES`] letters.
    Name(String),
}

const BAD_PERCENT: &str = "an input's weight or offset must be from -100 to 100";
const BAD_NAME: &str = "a line's name can have up to 6 unaccented letters, digits and symbols";

impl InputEdit {
    /// Changes one setting. A value that already means the same is left as it
    /// is written.
    pub(crate) fn apply(&self, item: &mut Item, style: &Style) -> Result<(), Error> {
        let now = InputLine::read(item);
        let (key, value, same) = match self {
            InputEdit::Curve(curve) => return curve.write(item, style),
            InputEdit::Source(source) => {
                if !source.is_writable() {
                    return Err(Error::BadValue("not a source"));
                }
                ("srcRaw", source.to_string(), *source == now.source)
            }
            InputEdit::Side(side) => {
                let number = match side {
                    Side::Negative => 1,
                    Side::Positive => 2,
                    Side::Both => 3,
                    Side::Never | Side::Unknown(_) => {
                        return Err(Error::BadValue("not a side of a source"));
                    }
                };
                ("mode", number.to_string(), *side == now.side)
            }
            InputEdit::Weight(amount) => {
                amount.check(MAX_INPUT_PERCENT, BAD_PERCENT)?;
                ("weight", amount.code(), *amount == now.weight)
            }
            InputEdit::Offset(amount) => {
                amount.check(MAX_INPUT_PERCENT, BAD_PERCENT)?;
                ("offset", amount.code(), *amount == now.offset)
            }
            InputEdit::Switch(switch) => {
                if !switch.is_writable() {
                    return Err(Error::BadValue("not a switch"));
                }
                ("swtch", switch.to_string(), *switch == now.switch)
            }
            InputEdit::FlightModes(modes) => {
                let same = *modes == now.flight_modes;
                ("flightModes", flight_modes_code(modes), same)
            }
            InputEdit::Trim(trim) => {
                let number = match trim {
                    InputTrim::OwnStick => 0,
                    InputTrim::None => 1,
                    InputTrim::Trim(number @ 1..=4) => -i32::from(*number),
                    _ => return Err(Error::BadValue("not a trim")),
                };
                ("trimSource", number.to_string(), *trim == now.trim)
            }
            InputEdit::Scale(scale) => {
                if *scale > MAX_SCALE {
                    return Err(Error::BadValue("a scale must be from 0 to 16383"));
                }
                let same = i64::from(*scale) == i64::from(now.scale);
                ("scale", scale.to_string(), same)
            }
            InputEdit::Name(name) => {
                check_name(name, MAX_NAME_BYTES, BAD_NAME)?;
                ("name", name.clone(), *name == now.name)
            }
        };
        if !same {
            item.set(&[key], &value, style);
        }
        Ok(())
    }
}

/// Whether `saved` is what the radio makes of the line `sent` when it saves it
/// without anyone having changed it.
pub(crate) fn is_after_saving(sent: &Item, saved: &Item, radio: &RadioType) -> bool {
    let (mut given, view) = (InputLine::read(sent), InputLine::read(saved));
    if !source_after_saving(&given.source, &view.source, radio)
        || !given.weight.is_after_saving(&view.weight, radio)
        || !given.offset.is_after_saving(&view.offset, radio)
        || !given.curve.is_after_saving(&view.curve, radio)
        || !switch_after_saving(&given.switch, &view.switch, radio)
    {
        return false;
    }
    shorten(&mut given.name, MAX_NAME_BYTES);
    // Compared above.
    given.id = view.id;
    given.source = view.source.clone();
    given.weight = view.weight.clone();
    given.offset = view.offset.clone();
    given.curve = view.curve.clone();
    given.switch = view.switch.clone();
    given == view
}
