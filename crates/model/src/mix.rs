// SPDX-License-Identifier: GPL-3.0-or-later

use crate::amount::{Amount, source_after_saving};
use crate::curve::Curve;
use crate::error::Error;
use crate::item::{Item, ListKind, check_name};
use crate::names::{Source, Support, Switch, SwitchKind};
use crate::radios::RadioType;
use crate::text::Style;

pub const FLIGHT_MODES: usize = 9;
/// Weights and offsets go from minus this to this.
pub const MAX_PERCENT: i32 = 500;
/// Longest delay or speed, in the units that [`TimeUnit`] says.
pub const MAX_TIME: u32 = 250;
/// Longest name of a mix, an input line or a channel.
pub const MAX_NAME_BYTES: usize = 6;
/// How the file says that a line works in every flight mode.
pub(crate) const ALL_FLIGHT_MODES: &str = "000000000";

pub(crate) const MIXES: ListKind = ListKind {
    key: "mixData",
    group: "destCh",
    values: &[
        "destCh",
        "srcRaw",
        "weight",
        "offset",
        "mltpx",
        "swtch",
        "flightModes",
        "name",
        "carryTrim",
        "mixWarn",
        "delayPrec",
        "speedPrec",
        "delayUp",
        "delayDown",
        "speedUp",
        "speedDown",
    ],
};

/// A new mix, with every setting the radio needs and no curve. `source` goes in
/// `srcRaw`.
pub(crate) fn new_mix(source: &str) -> [(&'static str, &str); 16] {
    [
        ("destCh", "0"),
        ("srcRaw", source),
        ("weight", "100"),
        ("offset", "0"),
        ("mltpx", "ADD"),
        ("swtch", "NONE"),
        ("flightModes", ALL_FLIGHT_MODES),
        ("name", ""),
        ("carryTrim", "0"),
        ("mixWarn", "0"),
        ("delayPrec", "0"),
        ("speedPrec", "0"),
        ("delayUp", "0"),
        ("delayDown", "0"),
        ("speedUp", "0"),
        ("speedDown", "0"),
    ]
}

/// Identifies a mix while its model is open, wherever it moves in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MixId(pub(crate) u64);

/// How a line combines with the lines above it on the same channel. A channel's
/// first line sets the value, whatever this says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Multiplex {
    Add,
    Multiply,
    Replace,
    /// Not a word this library knows, or the setting is missing (empty text).
    Unknown(String),
}

impl Multiplex {
    fn parse(text: &str) -> Self {
        match text {
            "ADD" => Multiplex::Add,
            "MUL" => Multiplex::Multiply,
            "REPL" => Multiplex::Replace,
            _ => Multiplex::Unknown(text.to_owned()),
        }
    }

    fn code(&self) -> &str {
        match self {
            Multiplex::Add => "ADD",
            Multiplex::Multiply => "MUL",
            Multiplex::Replace => "REPL",
            Multiplex::Unknown(text) => text,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeUnit {
    /// Tenths of a second.
    Tenths,
    /// Hundredths of a second.
    Hundredths,
}

/// What one line of the mix table shows. Change it with
/// [`Model::edit_mix`](crate::Model::edit_mix).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mix {
    pub id: MixId,
    /// Counted from 0. `None` if the file has something that isn't a number.
    pub channel: Option<u32>,
    pub source: Source,
    pub weight: Amount,
    pub offset: Amount,
    pub multiplex: Multiplex,
    pub switch: Switch,
    /// Whether the line works in each flight mode, FM0 first.
    pub flight_modes: [bool; FLIGHT_MODES],
    pub name: String,
    pub delay_up: i32,
    pub delay_down: i32,
    pub delay_unit: TimeUnit,
    /// Time for a full move from -100% to 100%. 0 is no limit on speed.
    pub speed_up: i32,
    pub speed_down: i32,
    pub speed_unit: TimeUnit,
    pub includes_trim: bool,
    /// Warning sound, or 0 for none.
    pub warning: i32,
    /// What the line does to its value before the weight.
    pub curve: Curve,
    /// The file says something about a curve, even if it is a straight line.
    pub has_curve: bool,
}

impl Mix {
    pub(crate) fn read(item: &Item) -> Mix {
        let number = |key| item.number(key);
        let unit = |key| match number(key) {
            1 => TimeUnit::Hundredths,
            _ => TimeUnit::Tenths,
        };
        Mix {
            id: MixId(item.id),
            channel: item.group(&MIXES),
            source: Source::parse(&item.name_or_none("srcRaw")),
            weight: item.amount("weight"),
            offset: item.amount("offset"),
            multiplex: Multiplex::parse(&item.get("mltpx")),
            switch: Switch::parse(&item.name_or_none("swtch")),
            flight_modes: read_flight_modes(item),
            name: item.get("name"),
            delay_up: number("delayUp"),
            delay_down: number("delayDown"),
            delay_unit: unit("delayPrec"),
            speed_up: number("speedUp"),
            speed_down: number("speedDown"),
            speed_unit: unit("speedPrec"),
            includes_trim: number("carryTrim") == 0,
            warning: number("mixWarn"),
            curve: Curve::read(item),
            has_curve: (item.meaning().keys())
                .any(|key| key == "curve" || key.starts_with("curve.")),
        }
    }

    /// Names in this mix of things that the radio doesn't have. It
    /// replaces them when it saves the model.
    pub fn missing_on(&self, radio: &RadioType) -> Vec<String> {
        let mut amounts = vec![&self.weight, &self.offset];
        amounts.extend(self.curve.amount());
        missing_names(&self.source, &amounts, &self.switch, radio)
    }
}

/// One change to one setting of a mix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixEdit {
    Source(Source),
    Weight(Amount),
    Offset(Amount),
    Curve(Curve),
    Multiplex(Multiplex),
    Switch(Switch),
    /// Whether the line works in each flight mode, FM0 first.
    FlightModes([bool; FLIGHT_MODES]),
    Name(String),
    DelayUp(u32),
    DelayDown(u32),
    DelayUnit(TimeUnit),
    SpeedUp(u32),
    SpeedDown(u32),
    SpeedUnit(TimeUnit),
    IncludesTrim(bool),
    /// 0 to 3.
    Warning(u8),
}

const BAD_PERCENT: &str = "a weight or offset must be from -500 to 500";
const BAD_NAME: &str = "a mix name can have up to 6 unaccented letters, digits and symbols";

impl MixEdit {
    /// Changes one setting. A value that already means the same is left as it
    /// is written.
    pub(crate) fn apply(&self, item: &mut Item, style: &Style) -> Result<(), Error> {
        let now = Mix::read(item);
        let time = |value: u32, now: i32| {
            if value > MAX_TIME {
                return Err(Error::BadValue("a delay or speed must be from 0 to 250"));
            }
            Ok((value.to_string(), i64::from(value) == i64::from(now)))
        };
        let unit = |value: TimeUnit, now: TimeUnit| {
            let code = match value {
                TimeUnit::Tenths => "0",
                TimeUnit::Hundredths => "1",
            };
            (code.to_owned(), value == now)
        };
        let (key, (value, same)) = match self {
            MixEdit::Source(source) => {
                if !source.is_writable() {
                    return Err(Error::BadValue("not a source"));
                }
                ("srcRaw", (source.to_string(), *source == now.source))
            }
            MixEdit::Weight(amount) => {
                amount.check(MAX_PERCENT, BAD_PERCENT)?;
                ("weight", (amount.code(), *amount == now.weight))
            }
            MixEdit::Offset(amount) => {
                amount.check(MAX_PERCENT, BAD_PERCENT)?;
                ("offset", (amount.code(), *amount == now.offset))
            }
            MixEdit::Curve(curve) => return curve.write(item, style),
            MixEdit::Multiplex(multiplex) => {
                if matches!(multiplex, Multiplex::Unknown(_)) {
                    return Err(Error::BadValue("not a way to combine lines"));
                }
                let same = *multiplex == now.multiplex;
                ("mltpx", (multiplex.code().to_owned(), same))
            }
            MixEdit::Switch(switch) => {
                if !switch.is_writable() {
                    return Err(Error::BadValue("not a switch"));
                }
                ("swtch", (switch.to_string(), *switch == now.switch))
            }
            MixEdit::FlightModes(modes) => {
                let same = *modes == now.flight_modes;
                ("flightModes", (flight_modes_code(modes), same))
            }
            MixEdit::Name(name) => {
                check_name(name, MAX_NAME_BYTES, BAD_NAME)?;
                ("name", (name.clone(), *name == now.name))
            }
            MixEdit::DelayUp(value) => ("delayUp", time(*value, now.delay_up)?),
            MixEdit::DelayDown(value) => ("delayDown", time(*value, now.delay_down)?),
            MixEdit::DelayUnit(value) => ("delayPrec", unit(*value, now.delay_unit)),
            MixEdit::SpeedUp(value) => ("speedUp", time(*value, now.speed_up)?),
            MixEdit::SpeedDown(value) => ("speedDown", time(*value, now.speed_down)?),
            MixEdit::SpeedUnit(value) => ("speedPrec", unit(*value, now.speed_unit)),
            MixEdit::IncludesTrim(on) => {
                let code = if *on { "0" } else { "1" };
                ("carryTrim", (code.to_owned(), *on == now.includes_trim))
            }
            MixEdit::Warning(sound) => {
                if *sound > 3 {
                    return Err(Error::BadValue("a warning sound must be from 0 to 3"));
                }
                let same = i32::from(*sound) == now.warning;
                ("mixWarn", (sound.to_string(), same))
            }
        };
        if !same {
            item.set(&[key], &value, style);
        }
        Ok(())
    }
}

/// Whether `saved` is what the radio makes of the mix `sent` when it saves it
/// without anyone having changed it.
pub(crate) fn is_after_saving(sent: &Item, saved: &Item, radio: &RadioType) -> bool {
    let (mut given, view) = (Mix::read(sent), Mix::read(saved));
    if !source_after_saving(&given.source, &view.source, radio)
        || !given.weight.is_after_saving(&view.weight, radio)
        || !given.offset.is_after_saving(&view.offset, radio)
        || !given.curve.is_after_saving(&view.curve, radio)
        || !switch_after_saving(&given.switch, &view.switch, radio)
    {
        return false;
    }
    if matches!(given.multiplex, Multiplex::Unknown(_)) {
        given.multiplex = Multiplex::Add;
    }
    shorten(&mut given.name, MAX_NAME_BYTES);
    // Compared above.
    given.id = view.id;
    given.source = view.source.clone();
    given.weight = view.weight.clone();
    given.offset = view.offset.clone();
    given.curve = view.curve.clone();
    given.has_curve = view.has_curve;
    given.switch = view.switch.clone();
    given == view
}

pub(crate) fn switch_after_saving(given: &Switch, saved: &Switch, radio: &RadioType) -> bool {
    // It writes nothing for a sensor that it doesn't have.
    let is_gone = saved.is_none() || matches!(&saved.kind, SwitchKind::Unknown(n) if n.is_empty());
    given == saved || (is_gone && given.support(radio) != Support::Available)
}

/// Cuts a name like the radio does.
pub(crate) fn shorten(name: &mut String, longest: usize) {
    name.truncate(name.floor_char_boundary(longest));
}

pub(crate) fn read_flight_modes(item: &Item) -> [bool; FLIGHT_MODES] {
    let mut modes = [true; FLIGHT_MODES];
    for (mode, digit) in modes.iter_mut().zip(item.get("flightModes").bytes()) {
        *mode = digit != b'1';
    }
    modes
}

pub(crate) fn flight_modes_code(modes: &[bool; FLIGHT_MODES]) -> String {
    modes.iter().map(|on| if *on { '0' } else { '1' }).collect()
}

/// The names of things that the radio doesn't have, each once.
pub(crate) fn missing_names(
    source: &Source,
    amounts: &[&Amount],
    switch: &Switch,
    radio: &RadioType,
) -> Vec<String> {
    let missing = |support, name| (support == Support::Missing).then_some(name);
    let all = (missing(source.support(radio), source.to_string()).into_iter())
        .chain(
            amounts
                .iter()
                .filter_map(|amount| amount.missing_source(radio)),
        )
        .chain(missing(switch.support(radio), switch.to_string()));
    let mut names = Vec::new();
    for name in all {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}
