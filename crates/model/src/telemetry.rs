// SPDX-License-Identifier: GPL-3.0-or-later

//! What the radio does with the values that a receiver sends back: the sensors,
//! the alarms and the climb tones.

use std::ops::RangeInclusive;

use crate::codes::codes;
use crate::error::Error;
use crate::item::{check_name, normal_number};
use crate::mix::shorten;
use crate::names::{Source, SourceKind};
use crate::radios::RadioType;
use crate::section::{Change, Layout, Reader, Section, SectionKind, plain_number};
use crate::setup::ReadSetting;

pub const MAX_SENSOR_NAME_BYTES: usize = 4;
/// The most decimals that a sensor can have.
pub const MAX_PRECISION: u8 = 2;
/// The highest ratio and offset of a sensor, in the numbers of the file.
pub const MAX_SENSOR_NUMBER: i32 = 30000;
/// How many sources can be added up.
pub const COMBINED_SOURCES: usize = 4;
/// The highest signal that an alarm can wait for.
pub const MAX_SIGNAL_ALARM: i32 = 100;
/// The climb tones' lowest and highest speeds, in m/s.
pub const CLIMB_SPEEDS: RangeInclusive<i32> = -17..=17;
/// The edges of the climb tones' middle, in tenths of m/s.
pub const CLIMB_CENTERS: RangeInclusive<i32> = -15..=15;

pub(crate) const SENSOR_DATA: SectionKind = SectionKind {
    key: "telemetrySensors",
    layout: Layout::Numbered,
    values: &[
        "type",
        "label",
        "subId",
        "unit",
        "prec",
        "autoOffset",
        "filter",
        "logs",
        "persistent",
        "onlyPositive",
    ],
    nested: &[],
    texts: &["label"],
    amounts: &[],
    written_by_radio: &["id1.persistentValue"],
    normal: |path, text| match (path.rsplit('.').next(), text) {
        (Some("type"), "TYPE_CUSTOM") => None,
        _ => normal_number(text),
    },
};
pub(crate) const SIGNAL_ALARMS: SectionKind = SectionKind {
    key: "rfAlarms",
    layout: Layout::Settings,
    values: &["warning", "critical"],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |path, text| {
        let usual = if path == "warning" { "45" } else { "42" };
        (text != usual).then(|| text.as_bytes().to_vec())
    },
};
pub(crate) const CLIMB_TONES: SectionKind = SectionKind {
    key: "varioData",
    layout: Layout::Settings,
    values: &[
        "source",
        "min",
        "max",
        "centerMin",
        "centerMax",
        "centerSilent",
    ],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |path, text| match (path, text) {
        ("source", "none") => None,
        // Here 0 is the first sensor.
        ("source", _) => Some(text.as_bytes().to_vec()),
        _ => normal_number(text),
    },
};
pub(crate) const NO_ALARMS: SectionKind =
    SectionKind::value("disableTelemetryWarning", plain_number);
pub(crate) const IGNORE_INSTANCES: SectionKind =
    SectionKind::value("ignoreSensorIds", plain_number);
pub(crate) const SHOW_INSTANCES: SectionKind = SectionKind::value("showInstanceIds", plain_number);

codes! {
    Unit {
        None = "0",
        Volts = "1",
        Amps = "2",
        Milliamps = "3",
        Knots = "4",
        MetersPerSecond = "5",
        FeetPerSecond = "6",
        KilometersPerHour = "7",
        MilesPerHour = "8",
        Meters = "9",
        Feet = "10",
        Celsius = "11",
        Fahrenheit = "12",
        Percent = "13",
        MilliampHours = "14",
        Watts = "15",
        Milliwatts = "16",
        Decibels = "17",
        /// The sensor's ratio is then its number of blades or poles, and its
        /// offset a multiplier.
        Rpm = "18",
        G = "19",
        Degrees = "20",
        Radians = "21",
        Milliliters = "22",
        FluidOunces = "23",
        MillilitersPerMinute = "24",
        Hertz = "25",
        Milliseconds = "26",
        Microseconds = "27",
        Kilometers = "28",
        DecibelMilliwatts = "29",
        Hours = "35",
        Minutes = "36",
        Seconds = "37",
        /// The voltage of each cell of a battery.
        Cells = "38",
        DateTime = "39",
        Position = "40",
        BitField = "41",
        Text = "42",
    }
}

impl Unit {
    /// Whether a person can choose it. The others only come from a receiver, and
    /// a sensor that has one keeps it.
    pub fn is_offered(self) -> bool {
        !matches!(
            self,
            Unit::Cells | Unit::DateTime | Unit::Position | Unit::BitField | Unit::Text
        )
    }

    /// How it is written after a number. Empty for those that aren't numbers.
    pub fn label(self) -> &'static str {
        match self {
            Unit::Volts => "V",
            Unit::Amps => "A",
            Unit::Milliamps => "mA",
            Unit::Knots => "kts",
            Unit::MetersPerSecond => "m/s",
            Unit::FeetPerSecond => "ft/s",
            Unit::KilometersPerHour => "km/h",
            Unit::MilesPerHour => "mph",
            Unit::Meters => "m",
            Unit::Feet => "ft",
            Unit::Celsius => "°C",
            Unit::Fahrenheit => "°F",
            Unit::Percent => "%",
            Unit::MilliampHours => "mAh",
            Unit::Watts => "W",
            Unit::Milliwatts => "mW",
            Unit::Decibels => "dB",
            Unit::Rpm => "rpm",
            Unit::G => "g",
            Unit::Degrees => "°",
            Unit::Radians => "rad",
            Unit::Milliliters => "ml",
            Unit::FluidOunces => "fl oz",
            Unit::MillilitersPerMinute => "ml/min",
            Unit::Hertz => "Hz",
            Unit::Milliseconds => "ms",
            Unit::Microseconds => "µs",
            Unit::Kilometers => "km",
            Unit::DecibelMilliwatts => "dBm",
            Unit::Hours => "h",
            Unit::Minutes => "min",
            Unit::Seconds => "s",
            Unit::None
            | Unit::Cells
            | Unit::DateTime
            | Unit::Position
            | Unit::BitField
            | Unit::Text => "",
        }
    }
}

codes! {
    /// What to make of several sources.
    SensorCombination {
        Sum = "FORMULA_ADD",
        Average = "FORMULA_AVERAGE",
        Lowest = "FORMULA_MIN",
        Highest = "FORMULA_MAX",
        /// Of the first two sources only.
        Product = "FORMULA_MULTIPLY",
    }
}

codes! {
    /// Which cell of a battery.
    BatteryCell {
        Lowest = "0",
        Cell1 = "1",
        Cell2 = "2",
        Cell3 = "3",
        Cell4 = "4",
        Cell5 = "5",
        Cell6 = "6",
        Cell7 = "7",
        Cell8 = "8",
        Highest = "9",
        /// Between the highest and the lowest.
        Difference = "10",
    }
}

/// One of the numbers that a sensor is worked out from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorSource {
    None,
    Sensor {
        /// Counted from 1.
        number: u8,
        /// Whether to subtract it.
        negative: bool,
    },
    /// A global variable, in the sensor's decimals: 20 is 2.0 with one.
    Variable {
        /// Counted from 1.
        number: u8,
        negative: bool,
    },
}

impl SensorSource {
    fn parse(text: &str) -> SensorSource {
        let (negative, name) = match text.strip_prefix('-') {
            Some(name) => (true, name),
            None => (false, text),
        };
        if let Source {
            inverted: false,
            kind: SourceKind::GlobalVariable(variable),
        } = Source::parse_amount(name)
            && name.starts_with("GV")
        {
            let number = variable + 1;
            return SensorSource::Variable { number, negative };
        }
        match name.parse() {
            Ok(number) if number > 0 => SensorSource::Sensor { number, negative },
            _ => SensorSource::None,
        }
    }

    fn code(self) -> String {
        let (name, negative) = match self {
            SensorSource::None => return "0".to_owned(),
            SensorSource::Sensor { number, negative } => (number.to_string(), negative),
            SensorSource::Variable { number, negative } => (format!("GV{number}"), negative),
        };
        format!("{}{name}", if negative { "-" } else { "" })
    }

    fn is_on(self, radio: &RadioType) -> bool {
        match self {
            SensorSource::None => true,
            SensorSource::Sensor { number, .. } => (1..=radio.sensors).contains(&number),
            SensorSource::Variable { number, .. } => (1..=radio.global_variables).contains(&number),
        }
    }
}

/// How a sensor's value is worked out from others. The sensors count from 1, and
/// 0 is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calculation {
    Combine {
        how: SensorCombination,
        sources: [SensorSource; COMBINED_SOURCES],
    },
    /// Adds up every value that comes in.
    Total { sensor: u8 },
    /// The charge that a current has used, in mAh.
    Consumption { sensor: u8 },
    /// The voltage of one cell, from a sensor in [`Unit::Cells`].
    Cell {
        sensor: u8,
        /// `None` if the file has a cell that this library doesn't know.
        cell: Option<BatteryCell>,
    },
    /// How far the model is from where it started.
    Distance {
        /// In [`Unit::Position`].
        position: u8,
        altitude: u8,
    },
}

impl Calculation {
    fn read(sensors: &Reader, entry: &str) -> Option<Calculation> {
        let formula = match sensors.get(&[entry, "id2", "formula"]) {
            text if text.is_empty() => SensorCombination::Sum.code().to_owned(),
            text => text,
        };
        let text = |kind, key| match sensors.get(&[entry, "cfg", kind, key]) {
            text if text.is_empty() => "0".to_owned(),
            text => text,
        };
        let sensor = |kind, key| text(kind, key).parse().unwrap_or(0);
        Some(match formula.as_str() {
            "FORMULA_TOTALIZE" => Calculation::Total {
                sensor: sensor("consumption", "source"),
            },
            "FORMULA_CONSUMPTION" => Calculation::Consumption {
                sensor: sensor("consumption", "source"),
            },
            "FORMULA_CELL" => Calculation::Cell {
                sensor: sensor("cell", "source"),
                cell: BatteryCell::parse(&text("cell", "index")),
            },
            "FORMULA_DIST" => Calculation::Distance {
                position: sensor("dist", "gps"),
                altitude: sensor("dist", "alt"),
            },
            formula => Calculation::Combine {
                how: SensorCombination::parse(formula)?,
                sources: std::array::from_fn(|index| {
                    let index = index.to_string();
                    let path = [entry, "cfg", "calc", "sources", &index, "val"];
                    SensorSource::parse(&sensors.get(&path))
                }),
            },
        })
    }

    fn formula(&self) -> &'static str {
        match self {
            Calculation::Combine { how, .. } => how.code(),
            Calculation::Total { .. } => "FORMULA_TOTALIZE",
            Calculation::Consumption { .. } => "FORMULA_CONSUMPTION",
            Calculation::Cell { .. } => "FORMULA_CELL",
            Calculation::Distance { .. } => "FORMULA_DIST",
        }
    }

    /// Where its settings are in `cfg`.
    fn settings_key(&self) -> &'static str {
        match self {
            Calculation::Combine { .. } => "calc",
            Calculation::Total { .. } | Calculation::Consumption { .. } => "consumption",
            Calculation::Cell { .. } => "cell",
            Calculation::Distance { .. } => "dist",
        }
    }

    /// Its settings, each with its path below that.
    fn settings(&self) -> Vec<(Vec<String>, String)> {
        let one = |key: &str, value: String| (vec![key.to_owned()], value);
        match self {
            Calculation::Combine { how, sources } => {
                let used = match how {
                    SensorCombination::Product => 2,
                    _ => COMBINED_SOURCES,
                };
                (sources.iter().take(used).enumerate())
                    .map(|(index, source)| {
                        let path = ["sources".to_owned(), index.to_string(), "val".to_owned()];
                        (path.to_vec(), source.code())
                    })
                    .collect()
            }
            Calculation::Total { sensor } | Calculation::Consumption { sensor } => {
                vec![one("source", sensor.to_string())]
            }
            Calculation::Cell { sensor, cell } => {
                let mut settings = vec![one("source", sensor.to_string())];
                settings.extend(cell.map(|cell| one("index", cell.code().to_owned())));
                settings
            }
            Calculation::Distance { position, altitude } => vec![
                one("gps", position.to_string()),
                one("alt", altitude.to_string()),
            ],
        }
    }

    /// The sensors that it uses, counted from 1.
    pub fn sensors(&self) -> Vec<u8> {
        let all = match self {
            Calculation::Combine { sources, .. } => (sources.iter())
                .map(|source| match source {
                    SensorSource::Sensor { number, .. } => *number,
                    _ => 0,
                })
                .collect(),
            Calculation::Total { sensor }
            | Calculation::Consumption { sensor }
            | Calculation::Cell { sensor, .. } => vec![*sensor],
            Calculation::Distance { position, altitude } => vec![*position, *altitude],
        };
        all.into_iter().filter(|number| *number != 0).collect()
    }

    /// The same calculation from sensors with other numbers.
    fn renumbered(mut self, number: impl Fn(u8) -> u8) -> Calculation {
        match &mut self {
            Calculation::Combine { sources, .. } => {
                for source in sources {
                    if let SensorSource::Sensor { number: own, .. } = source {
                        *own = number(*own);
                    }
                }
            }
            Calculation::Total { sensor }
            | Calculation::Consumption { sensor }
            | Calculation::Cell { sensor, .. } => *sensor = number(*sensor),
            Calculation::Distance { position, altitude } => {
                *position = number(*position);
                *altitude = number(*altitude);
            }
        }
        self
    }

    fn check(&self, now: Option<&Calculation>, radio: &RadioType) -> Result<(), Error> {
        let kept = now.map(Calculation::sensors).unwrap_or_default();
        let is_good = |number: &u8| *number <= radio.sensors || kept.contains(number);
        let has_sources = match self {
            Calculation::Combine { sources, .. } => {
                let kept = match now {
                    Some(Calculation::Combine { sources, .. }) => sources.as_slice(),
                    _ => &[],
                };
                sources.iter().all(|s| s.is_on(radio) || kept.contains(s))
            }
            _ => self.sensors().iter().all(is_good),
        };
        if !has_sources {
            return Err(Error::BadValue(
                "the radio doesn't have this sensor or global variable",
            ));
        }
        match self {
            Calculation::Cell { cell: None, .. } if now != Some(self) => {
                Err(Error::BadValue("choose a cell"))
            }
            _ => Ok(()),
        }
    }
}

/// Where a sensor's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SensorKind {
    /// The receiver sends it. The radio finds these itself.
    Received {
        /// These three say which sensor it is, and can't be changed.
        id: u16,
        instance: u8,
        sub_id: u8,
        /// The value is multiplied by this and divided by 255. 0 leaves it as it
        /// is. With [`Unit::Rpm`], it is the number of blades or poles.
        ratio: i32,
        /// Added after that, in the sensor's decimals. With [`Unit::Rpm`], it is
        /// a multiplier.
        offset: i32,
    },
    Calculated(Calculation),
    /// The file has a formula that this library doesn't know. The radio takes it
    /// for a sum.
    Unknown,
}

/// Change one with [`Model::edit_sensor`](crate::Model::edit_sensor).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Sensor {
    /// Counted from 1. There can be gaps.
    pub number: u8,
    pub name: String,
    pub kind: SensorKind,
    /// `None` if the file has one that this library doesn't know.
    pub unit: Option<Unit>,
    /// How many decimals it has.
    pub precision: u8,
    /// Whether the first value that comes in counts as zero.
    pub starts_at_zero: bool,
    /// Whether it is an average of the last values.
    pub is_smoothed: bool,
    /// Whether negative values become 0.
    pub only_positive: bool,
    /// Whether a calculated value stays when the radio is turned off.
    pub keeps_value: bool,
    pub is_logged: bool,
}

impl Sensor {
    fn read(sensors: &Reader, entry: &str, number: u8) -> Sensor {
        let text = |key| sensors.get(&[entry, key]);
        let is_on = |key| text(key).parse() == Ok(1);
        let whole = |path: &[&str]| sensors.get(&[&[entry], path].concat()).parse().unwrap_or(0);
        let kind = if text("type") == "TYPE_CALCULATED" {
            match Calculation::read(sensors, entry) {
                Some(calculation) => SensorKind::Calculated(calculation),
                None => SensorKind::Unknown,
            }
        } else {
            SensorKind::Received {
                id: whole(&["id1", "id"]) as u16,
                instance: whole(&["id2", "instance"]) as u8,
                sub_id: whole(&["subId"]) as u8,
                ratio: whole(&["cfg", "custom", "ratio"]),
                offset: whole(&["cfg", "custom", "offset"]),
            }
        };
        Sensor {
            number,
            name: text("label"),
            kind,
            unit: match text("unit").as_str() {
                "" => Some(Unit::None),
                text => Unit::parse(text),
            },
            precision: text("prec").parse().unwrap_or(0),
            starts_at_zero: is_on("autoOffset"),
            is_smoothed: is_on("filter"),
            only_positive: is_on("onlyPositive"),
            keeps_value: is_on("persistent"),
            is_logged: is_on("logs"),
        }
    }
}

/// One change to one setting of a sensor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SensorEdit {
    /// Up to [`MAX_SENSOR_NAME_BYTES`] letters.
    Name(String),
    /// One that [`Unit::is_offered`].
    Unit(Unit),
    /// Up to [`MAX_PRECISION`]. The stored numbers stay the same, so an offset
    /// of 50 goes from 5.0 to 0.50 with one more.
    Precision(u8),
    StartsAtZero(bool),
    IsSmoothed(bool),
    OnlyPositive(bool),
    /// Only for a calculated sensor.
    KeepsValue(bool),
    IsLogged(bool),
    /// From 0 to [`MAX_SENSOR_NUMBER`], for a received sensor.
    Ratio(i32),
    /// Up to [`MAX_SENSOR_NUMBER`] either way, for a received sensor.
    Offset(i32),
    /// Only for a calculated sensor. A formula of another kind can also change
    /// the unit and decimals.
    Calculation(Calculation),
}

impl SensorEdit {
    pub(crate) fn apply(
        &self,
        sensors: &mut Section,
        number: u8,
        radio: &RadioType,
    ) -> Result<(), Error> {
        let (entry, now) = find(sensors, number)?;
        let flag = |on: bool, now: bool| (if on { "1" } else { "0" }.to_owned(), on == now);
        let received = |wanted: i32, get: fn(i32, i32) -> i32| match (now.kind, now.unit) {
            (SensorKind::Received { ratio, offset, .. }, Some(unit)) if unit.is_offered() => {
                Ok((wanted.to_string(), wanted == get(ratio, offset)))
            }
            _ => Err(Error::BadValue(
                "only a number from a receiver has a ratio and an offset",
            )),
        };
        let (path, (value, same)): (&[&str], _) = match self {
            SensorEdit::Name(name) => {
                let same = *name == now.name;
                if !same {
                    check_sensor_name(name)?;
                }
                (&["label"], (name.clone(), same))
            }
            SensorEdit::Unit(unit) => {
                let same = Some(*unit) == now.unit;
                let is_fixed = now.unit.is_some_and(|unit| !unit.is_offered());
                if !same && (is_fixed || !unit.is_offered()) {
                    return Err(Error::BadValue(
                        "a sensor can't change to or from this unit",
                    ));
                }
                (&["unit"], (unit.code().to_owned(), same))
            }
            SensorEdit::Precision(precision) => {
                let same = *precision == now.precision;
                if !same && *precision > MAX_PRECISION {
                    return Err(Error::BadValue("a sensor can have up to 2 decimals"));
                }
                (&["prec"], (precision.to_string(), same))
            }
            SensorEdit::StartsAtZero(on) => (&["autoOffset"], flag(*on, now.starts_at_zero)),
            SensorEdit::IsSmoothed(on) => (&["filter"], flag(*on, now.is_smoothed)),
            SensorEdit::OnlyPositive(on) => (&["onlyPositive"], flag(*on, now.only_positive)),
            SensorEdit::KeepsValue(on) => {
                if *on && matches!(now.kind, SensorKind::Received { .. }) {
                    return Err(Error::BadValue(
                        "only a calculated sensor can keep its value",
                    ));
                }
                (&["persistent"], flag(*on, now.keeps_value))
            }
            SensorEdit::IsLogged(on) => (&["logs"], flag(*on, now.is_logged)),
            SensorEdit::Ratio(ratio) => {
                let (value, same) = received(*ratio, |ratio, _| ratio)?;
                if !same && !(0..=MAX_SENSOR_NUMBER).contains(ratio) {
                    return Err(Error::BadValue("a ratio must be from 0 to 30000"));
                }
                (&["cfg", "custom", "ratio"], (value, same))
            }
            SensorEdit::Offset(offset) => {
                let (value, same) = received(*offset, |_, offset| offset)?;
                if !same && !(-MAX_SENSOR_NUMBER..=MAX_SENSOR_NUMBER).contains(offset) {
                    return Err(Error::BadValue("an offset must be from -30000 to 30000"));
                }
                (&["cfg", "custom", "offset"], (value, same))
            }
            SensorEdit::Calculation(calculation) => {
                let before = match &now.kind {
                    SensorKind::Received { .. } => {
                        return Err(Error::BadValue("the receiver sends this sensor's value"));
                    }
                    SensorKind::Calculated(before) => Some(before),
                    SensorKind::Unknown => None,
                };
                if Some(calculation) != before {
                    calculation.check(before, radio)?;
                    write_calculation(sensors, &entry, before, calculation);
                }
                return Ok(());
            }
        };
        if !same {
            sensors.set(&[&[entry.as_str()], path].concat(), &value);
        }
        Ok(())
    }
}

fn check_sensor_name(name: &str) -> Result<(), Error> {
    check_name(
        name,
        MAX_SENSOR_NAME_BYTES,
        "a sensor's name can have up to 4 unaccented letters, digits and symbols",
    )
}

fn write_calculation(
    sensors: &mut Section,
    entry: &str,
    before: Option<&Calculation>,
    after: &Calculation,
) {
    let kind = after.settings_key();
    if before.is_none_or(|before| before.formula() != after.formula()) {
        sensors.set(&[entry, "id2", "formula"], after.formula());
        // The radio does the same, as these have only one that makes sense.
        let fixed = match after {
            Calculation::Consumption { .. } => Some((Unit::MilliampHours, "0")),
            Calculation::Cell { .. } => Some((Unit::Volts, "2")),
            Calculation::Distance { .. } => Some((Unit::Meters, "0")),
            _ => None,
        };
        if let Some((unit, precision)) = fixed {
            sensors.set(&[entry, "unit"], unit.code());
            sensors.set(&[entry, "prec"], precision);
        }
    }
    if before.is_none_or(|before| before.settings_key() != kind) {
        sensors.remove(&[entry, "cfg"]);
    }
    for (path, value) in after.settings() {
        let path: Vec<_> = path.iter().map(String::as_str).collect();
        let path = [&[entry, "cfg", kind], path.as_slice()].concat();
        let now = sensors.get(&path);
        // The radio leaves an unused source out.
        let is_unused = kind == "calc" && value == "0" && now.is_empty();
        if !is_unused && now != value {
            sensors.set(&path, &value);
        }
    }
}

/// The key and the settings of a sensor that is there.
fn find(sensors: &Section, number: u8) -> Result<(String, Sensor), Error> {
    let entry = i32::from(number) - 1;
    let entry = entry.to_string();
    if !sensors.entries().contains(&entry) {
        return Err(Error::BadValue("there is no sensor with this number"));
    }
    let sensor = Sensor::read(&sensors.reader(), &entry, number);
    Ok((entry, sensor))
}

/// The sensors that are there, in the order of their numbers.
pub(crate) fn read(sensors: &Section) -> Vec<Sensor> {
    let reader = sensors.reader();
    let mut numbers: Vec<u8> = (sensors.entries().iter())
        .filter_map(|entry| entry.parse::<u8>().ok()?.checked_add(1))
        .collect();
    numbers.sort_unstable();
    let read = |number: u8| Sensor::read(&reader, &(number - 1).to_string(), number);
    numbers.into_iter().map(read).collect()
}

fn free_number(sensors: &Section, radio: &RadioType) -> Result<u8, Error> {
    let used = sensors.entries();
    (1..=radio.sensors)
        .find(|number| !used.contains(&(number - 1).to_string()))
        .ok_or(Error::BadValue("the radio has no room for another sensor"))
}

/// Adds a calculated sensor, and returns its number.
pub(crate) fn add(
    sensors: &mut Section,
    name: &str,
    calculation: &Calculation,
    radio: &RadioType,
) -> Result<u8, Error> {
    check_sensor_name(name)?;
    if name.is_empty() {
        return Err(Error::BadValue("a new sensor needs a name"));
    }
    calculation.check(None, radio)?;
    let number = free_number(sensors, radio)?;
    let entry = (number - 1).to_string();
    sensors.set(&[&entry, "id2", "formula"], calculation.formula());
    sensors.set(&[&entry, "label"], name);
    sensors.set(&[&entry, "type"], "TYPE_CALCULATED");
    sensors.set(&[&entry, "unit"], Unit::None.code());
    sensors.set(&[&entry, "prec"], "0");
    write_calculation(sensors, &entry, None, calculation);
    Ok(number)
}

/// Copies a sensor to the first number that is free, and returns that.
pub(crate) fn copy(sensors: &mut Section, number: u8, radio: &RadioType) -> Result<u8, Error> {
    let (entry, _) = find(sensors, number)?;
    let new = free_number(sensors, radio)?;
    sensors.copy_entry(&entry, &(new - 1).to_string());
    Ok(new)
}

/// Gives other numbers to the sensors that one is worked out from. All count
/// from 1.
pub(crate) fn renumber(sensors: &mut Section, entry: &str, number: impl Fn(u8) -> u8) {
    let now = Sensor::read(&sensors.reader(), entry, 0);
    if let SensorKind::Calculated(now) = now.kind {
        let new = now.renumbered(number);
        if new != now {
            write_calculation(sensors, entry, Some(&now), &new);
        }
    }
}

/// Removes a sensor. The others keep their numbers.
pub(crate) fn delete(sensors: &mut Section, number: u8) -> Result<(), Error> {
    let (entry, _) = find(sensors, number)?;
    sensors.remove_entry(&entry);
    Ok(())
}

/// Whether `saved` has what the radio makes of a sensor of `sent` when it saves
/// it without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    if entry.parse::<u8>().is_ok_and(|n| n >= radio.sensors) {
        return !saved.entries().iter().any(|other| other == entry);
    }
    if !saved.entries().iter().any(|other| other == entry) {
        return false;
    }
    let mut given = Sensor::read(&sent.reader(), entry, 0);
    let view = Sensor::read(&saved.reader(), entry, 0);
    shorten(&mut given.name, MAX_SENSOR_NAME_BYTES);
    // It has two bits for the decimals.
    given.precision &= 3;
    match &mut given.kind {
        SensorKind::Calculated(Calculation::Combine { sources, .. }) => {
            for source in sources {
                if !source.is_on(radio) {
                    *source = SensorSource::None;
                }
            }
        }
        kind @ SensorKind::Unknown => {
            *kind = SensorKind::Calculated(Calculation::Combine {
                how: SensorCombination::Sum,
                sources: [SensorSource::None; COMBINED_SOURCES],
            });
        }
        _ => {}
    }
    given == view
}

/// What applies to all of telemetry. Change it with
/// [`Model::edit_telemetry`](crate::Model::edit_telemetry).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TelemetrySetup {
    /// Whether the radio warns when the signal gets weak.
    pub has_alarms: bool,
    /// The signal below which the first alarm sounds.
    pub low_alarm: i32,
    pub critical_alarm: i32,
    /// Whether a sensor also takes values from another receiver than the one
    /// that it was found on.
    pub ignores_instances: bool,
    /// Whether the radio's list of sensors shows which receiver each is from.
    pub shows_instances: bool,
    pub climb_tones: ClimbTones,
}

/// The tones that say how fast the model climbs or sinks. They also need a
/// special function that turns them on.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClimbTones {
    /// The sensor, counted from 1. `None` if there is none.
    pub sensor: Option<u8>,
    /// The speeds of the lowest and the highest tone, in m/s.
    pub lowest: i32,
    pub highest: i32,
    /// The edges of the middle, in tenths of m/s.
    pub center_lowest: i32,
    pub center_highest: i32,
    /// Whether there is no tone in the middle.
    pub is_center_silent: bool,
}

impl TelemetrySetup {
    pub(crate) fn read(get: ReadSetting) -> TelemetrySetup {
        let number = |kind, key: &str, usual| get(kind, &[key]).parse::<i32>().unwrap_or(usual);
        let is_on = |kind| get(kind, &[]).parse() == Ok(1);
        let climb = |key| number(&CLIMB_TONES, key, 0);
        TelemetrySetup {
            has_alarms: !is_on(&NO_ALARMS),
            low_alarm: number(&SIGNAL_ALARMS, "warning", 45),
            critical_alarm: number(&SIGNAL_ALARMS, "critical", 42),
            ignores_instances: is_on(&IGNORE_INSTANCES),
            shows_instances: is_on(&SHOW_INSTANCES),
            climb_tones: ClimbTones {
                sensor: (get(&CLIMB_TONES, &["source"]).parse::<u8>().ok())
                    .and_then(|sensor| sensor.checked_add(1)),
                lowest: climb("min").saturating_sub(10),
                highest: climb("max").saturating_add(10),
                center_lowest: climb("centerMin").saturating_sub(5),
                center_highest: climb("centerMax").saturating_add(5),
                is_center_silent: climb("centerSilent") == 1,
            },
        }
    }
}

/// One change to what applies to all of telemetry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TelemetryEdit {
    HasAlarms(bool),
    /// From 0 to [`MAX_SIGNAL_ALARM`].
    LowAlarm(i32),
    CriticalAlarm(i32),
    IgnoresInstances(bool),
    ShowsInstances(bool),
    /// A sensor in m/s or ft/s, counted from 1.
    ClimbSensor(Option<u8>),
    /// In [`CLIMB_SPEEDS`], with the lowest below the highest.
    ClimbLowest(i32),
    ClimbHighest(i32),
    /// In [`CLIMB_CENTERS`], with the lowest below the highest.
    ClimbCenterLowest(i32),
    ClimbCenterHighest(i32),
    IsClimbCenterSilent(bool),
}

impl TelemetryEdit {
    /// Which setting to change and to what. `None` if it already means that.
    /// `sensors` are those of the model.
    pub(crate) fn change(
        self,
        get: ReadSetting,
        sensors: &[Sensor],
    ) -> Result<Option<Change>, Error> {
        let now = TelemetrySetup::read(get);
        let climb = &now.climb_tones;
        let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
        let alarm = |key, wanted: i32, now| {
            if wanted != now && !(0..=MAX_SIGNAL_ALARM).contains(&wanted) {
                return Err(Error::BadValue("an alarm must be from 0 to 100"));
            }
            Ok((&SIGNAL_ALARMS, key, wanted.to_string(), wanted == now))
        };
        let speed =
            |key, wanted: i32, now, range: RangeInclusive<i32>, base: i32, in_order: bool| {
                if wanted != now && !range.contains(&wanted) {
                    return Err(Error::BadValue("this speed is out of range"));
                }
                if wanted != now && !in_order {
                    return Err(Error::BadValue(
                        "the lowest speed must be below the highest",
                    ));
                }
                Ok((
                    &CLIMB_TONES,
                    key,
                    (wanted - base).to_string(),
                    wanted == now,
                ))
            };
        let (kind, key, value, same): (&'static SectionKind, _, _, _) = match self {
            TelemetryEdit::HasAlarms(on) => (&NO_ALARMS, "", flag(!on), on == now.has_alarms),
            TelemetryEdit::LowAlarm(signal) => alarm("warning", signal, now.low_alarm)?,
            TelemetryEdit::CriticalAlarm(signal) => alarm("critical", signal, now.critical_alarm)?,
            TelemetryEdit::IgnoresInstances(on) => {
                (&IGNORE_INSTANCES, "", flag(on), on == now.ignores_instances)
            }
            TelemetryEdit::ShowsInstances(on) => {
                (&SHOW_INSTANCES, "", flag(on), on == now.shows_instances)
            }
            TelemetryEdit::ClimbSensor(sensor) => {
                let same = sensor == climb.sensor;
                let is_speed = |number| {
                    let sensor = sensors.iter().find(|sensor| sensor.number == number);
                    let units = [Unit::MetersPerSecond, Unit::FeetPerSecond];
                    sensor
                        .and_then(|sensor| sensor.unit)
                        .is_some_and(|unit| units.contains(&unit))
                };
                if !same && !sensor.is_none_or(is_speed) {
                    return Err(Error::BadValue("this needs a sensor in m/s or ft/s"));
                }
                let value = sensor.map_or("none".to_owned(), |number| (number - 1).to_string());
                (&CLIMB_TONES, "source", value, same)
            }
            TelemetryEdit::ClimbLowest(lowest) => {
                let in_order = lowest < climb.highest;
                speed("min", lowest, climb.lowest, CLIMB_SPEEDS, -10, in_order)?
            }
            TelemetryEdit::ClimbHighest(highest) => {
                let in_order = climb.lowest < highest;
                speed("max", highest, climb.highest, CLIMB_SPEEDS, 10, in_order)?
            }
            TelemetryEdit::ClimbCenterLowest(low) => {
                let in_order = low < climb.center_highest;
                speed(
                    "centerMin",
                    low,
                    climb.center_lowest,
                    CLIMB_CENTERS,
                    -5,
                    in_order,
                )?
            }
            TelemetryEdit::ClimbCenterHighest(high) => {
                let in_order = climb.center_lowest < high;
                speed(
                    "centerMax",
                    high,
                    climb.center_highest,
                    CLIMB_CENTERS,
                    5,
                    in_order,
                )?
            }
            TelemetryEdit::IsClimbCenterSilent(on) => (
                &CLIMB_TONES,
                "centerSilent",
                flag(on),
                on == climb.is_center_silent,
            ),
        };
        let path = if key.is_empty() {
            Vec::new()
        } else {
            vec![key.to_owned()]
        };
        Ok((!same).then_some((kind, path, value)))
    }
}
