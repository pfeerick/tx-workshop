// SPDX-License-Identifier: GPL-3.0-or-later

//! Whole numbers from the model file, written the way that people read them.

use tx_workshop_model::{
    GlobalVariable, MAX_PRECISION, Sensor, Source, SourceKind, TimeUnit, Unit,
};

use crate::describe::Described;
use crate::percent;
use crate::times;

/// What a stored number means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Whole(&'static str),
    /// With this many decimals, so with 1 it is in tenths of the unit.
    Decimals(u8, &'static str),
    /// Seconds, such as `1:30`.
    Seconds,
    /// Minutes since midnight, such as `18:05`.
    Clock,
}

impl Format {
    pub fn of_variable(variable: &GlobalVariable) -> Format {
        let unit = if variable.percent { "%" } else { "" };
        match variable.one_decimal {
            true => Format::Decimals(1, unit),
            false => Format::Whole(unit),
        }
    }

    /// Of a sensor's value. More decimals than the radio offers are kept as they
    /// are stored.
    pub fn of_sensor(sensor: &Sensor) -> Format {
        let unit = sensor.unit.map_or("", Unit::label);
        match sensor.precision {
            places @ 1..=MAX_PRECISION => Format::Decimals(places, unit),
            _ => Format::Whole(unit),
        }
    }

    /// Of the numbers that a source is compared with.
    pub fn of_source(source: &Source, model: &Described) -> Format {
        match &source.kind {
            SourceKind::GlobalVariable(number) => (model.variables.get(usize::from(*number)))
                .map_or(Format::Whole(""), Format::of_variable),
            SourceKind::Telemetry { sensor, .. } => (model.sensors.iter())
                .find(|other| other.number.checked_sub(1) == Some(*sensor))
                .map_or(Format::Whole(""), Format::of_sensor),
            SourceKind::Timer(_) => Format::Seconds,
            SourceKind::Battery => Format::Decimals(1, "V"),
            SourceKind::Clock => Format::Clock,
            // A trim is in its own steps.
            SourceKind::Trim(_) | SourceKind::Unknown(_) => Format::Whole(""),
            _ => Format::Whole("%"),
        }
    }

    /// What to show after the number.
    pub fn unit(self) -> &'static str {
        match self {
            Format::Whole(unit) | Format::Decimals(_, unit) => unit,
            Format::Seconds | Format::Clock => "",
        }
    }

    pub fn text(self, number: i32) -> String {
        let sign = if number < 0 { "-" } else { "" };
        let size = number.unsigned_abs();
        match self {
            Format::Whole(_) => number.to_string(),
            Format::Decimals(1, _) => percent::from_tenths(number),
            Format::Decimals(places, _) => {
                let one = 10_u32.pow(places.into());
                let width = usize::from(places);
                format!("{sign}{}.{:0width$}", size / one, size % one)
            }
            Format::Seconds if size < 3600 => format!("{sign}{}:{:02}", size / 60, size % 60),
            Format::Seconds => {
                let (hours, minutes) = (size / 3600, size / 60 % 60);
                format!("{sign}{hours}:{minutes:02}:{:02}", size % 60)
            }
            Format::Clock => format!("{sign}{:02}:{:02}", size / 60, size % 60),
        }
    }

    pub fn with_unit(self, number: i32) -> String {
        match self.unit() {
            "" => self.text(number),
            "%" => format!("{}%", self.text(number)),
            unit => format!("{} {unit}", self.text(number)),
        }
    }

    pub fn parse(self, text: &str) -> Result<i32, String> {
        let text = text.trim();
        match self {
            Format::Whole(_) => text.parse().map_err(|_| "Type a whole number".to_owned()),
            Format::Decimals(1, _) => percent::to_tenths(text),
            Format::Decimals(places, _) => with_decimals(text, places),
            Format::Seconds => sexagesimal(text, 3)
                .ok_or_else(|| "Type minutes and seconds, such as 1:30".to_owned()),
            Format::Clock => (text.contains(':').then(|| sexagesimal(text, 2)).flatten())
                .ok_or_else(|| "Type hours and minutes, such as 18:05".to_owned()),
        }
    }
}

/// Reads a number as a whole one of its smallest decimal.
fn with_decimals(text: &str, places: u8) -> Result<i32, String> {
    let error = || "Type a number, such as 50 or -12.5".to_owned();
    let text = text.replace(',', ".");
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text.as_str()),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let fraction = fraction.trim_end_matches('0');
    if fraction.len() > places.into() {
        return Err(format!("Use at most {places} decimals"));
    }
    let digits = format!("{whole}{fraction:0<width$}", width = places.into());
    let has_digits =
        digits.bytes().all(|b| b.is_ascii_digit()) && !(whole.is_empty() && fraction.is_empty());
    let number = has_digits.then(|| digits.parse::<i32>().ok()).flatten();
    number.map(|number| sign * number).ok_or_else(error)
}

/// Reads numbers with colons between them, of which each counts 60 of the next.
fn sexagesimal(text: &str, most: usize) -> Option<i32> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text),
    };
    let parts: Vec<_> = digits.split(':').collect();
    if parts.len() > most {
        return None;
    }
    let mut total = 0_i32;
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let number: i32 = part.parse().ok()?;
        if index > 0 && number > 59 {
            return None;
        }
        total = total.checked_mul(60)?.checked_add(number)?;
    }
    Some(sign * total)
}

/// Tenths of a second as seconds.
pub fn seconds(tenths: i32) -> String {
    times::seconds(tenths, TimeUnit::Tenths)
}

/// Reads typed seconds as tenths of a second.
pub fn to_tenths(text: &str) -> Result<u32, String> {
    let error = || "Type a number of seconds, such as 0.5".to_owned();
    let tenths = percent::to_tenths(text).map_err(|_| error())?;
    u32::try_from(tenths).map_err(|_| error())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes() {
        for (format, number, text) in [
            (Format::Whole("%"), -30, "-30"),
            (Format::Decimals(1, "V"), 74, "7.4"),
            (Format::Decimals(2, "V"), 384, "3.84"),
            (Format::Decimals(2, ""), -5, "-0.05"),
            (Format::Decimals(2, ""), 1200, "12.00"),
            (Format::Seconds, 90, "1:30"),
            (Format::Seconds, -5, "-0:05"),
            (Format::Seconds, 32399, "8:59:59"),
            (Format::Clock, 1085, "18:05"),
            (Format::Clock, 5, "00:05"),
        ] {
            assert_eq!(format.text(number), text);
            assert_eq!(format.parse(text), Ok(number), "{text}");
        }
        assert_eq!(Format::Decimals(1, "V").with_unit(74), "7.4 V");
        assert_eq!(Format::Decimals(2, "").parse("7,5"), Ok(750));
        for text in ["", "-", ".", "1.234", "1 2", "+1", "99999999"] {
            assert!(Format::Decimals(2, "").parse(text).is_err(), "{text}");
        }
        assert_eq!(Format::Seconds.parse("90"), Ok(90));
        for text in ["", ":", "1:60", "1:2:3:4", "1.5", "-", "99999999999"] {
            assert!(Format::Seconds.parse(text).is_err(), "{text}");
        }
        assert!(Format::Clock.parse("18").is_err());
        assert_eq!(to_tenths("2,5"), Ok(25));
        assert!(to_tenths("-1").is_err() && to_tenths("0.25").is_err());
    }
}
