// SPDX-License-Identifier: GPL-3.0-or-later

//! Delays and slow times in seconds.
//!
//! A mix stores each pair of times in tenths or hundredths of a second, with
//! one unit for both. People type seconds, and the unit follows from that.

use tx_workshop_model::{MAX_TIME, TimeUnit};

const LONGEST: u32 = MAX_TIME * 10;

fn hundredths_in(unit: TimeUnit) -> u32 {
    match unit {
        TimeUnit::Tenths => 10,
        TimeUnit::Hundredths => 1,
    }
}

/// Seconds without needless zeros, such as `0.5`.
pub fn seconds(time: i32, unit: TimeUnit) -> String {
    let (per_second, digits) = match unit {
        TimeUnit::Tenths => (10, 1),
        TimeUnit::Hundredths => (100, 2),
    };
    let text = format!("{:.digits$}", f64::from(time) / f64::from(per_second));
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Reads typed seconds as hundredths of a second.
pub fn parse(text: &str) -> Result<u32, String> {
    let text = text.trim().replace(',', ".");
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !digits(whole) || !digits(fraction) {
        return Err("Type a number of seconds, such as 0.5".into());
    }
    if fraction.trim_end_matches('0').len() > 2 {
        return Err("Use at most two decimals".into());
    }
    let too_long = || "The longest time is 25 seconds".to_owned();
    let number = |part: &str| match part {
        "" => Ok(0),
        part => part.parse::<u32>().map_err(|_| too_long()),
    };
    let fraction: String = fraction.chars().chain("00".chars()).take(2).collect();
    let time = number(whole)?
        .checked_mul(100)
        .and_then(|t| t.checked_add(number(&fraction).ok()?))
        .ok_or_else(too_long)?;
    if time > LONGEST {
        return Err(too_long());
    }
    Ok(time)
}

/// How to store a new time next to the other time of its pair.
#[derive(Debug, PartialEq, Eq)]
pub struct Stored {
    pub unit: TimeUnit,
    pub time: u32,
    /// The other time, if the unit changed and it has to be written again.
    pub other: Option<u32>,
}

/// Picks the unit for a new time in hundredths. Keeps the current one if it can.
pub fn store(time: u32, other: i32, unit: TimeUnit) -> Result<Stored, String> {
    let fits = |time: u32, unit| {
        let size = hundredths_in(unit);
        (time.is_multiple_of(size) && time / size <= MAX_TIME).then_some(time / size)
    };
    if let Some(time) = fits(time, unit) {
        return Ok(Stored {
            unit,
            time,
            other: None,
        });
    }
    let new_unit = match unit {
        TimeUnit::Tenths => TimeUnit::Hundredths,
        TimeUnit::Hundredths => TimeUnit::Tenths,
    };
    let other = u32::try_from(other)
        .ok()
        .and_then(|other| fits(other.checked_mul(hundredths_in(unit))?, new_unit));
    match (fits(time, new_unit), other) {
        (Some(time), Some(other)) => Ok(Stored {
            unit: new_unit,
            time,
            other: Some(other),
        }),
        _ => Err("With hundredths of a second, both times can be at most 2.5 seconds".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TimeUnit::{Hundredths, Tenths};

    #[test]
    fn shows_seconds() {
        assert_eq!(seconds(5, Tenths), "0.5");
        assert_eq!(seconds(100, Tenths), "10");
        assert_eq!(seconds(125, Hundredths), "1.25");
        assert_eq!(seconds(0, Hundredths), "0");
    }

    #[test]
    fn reads_seconds() {
        for (text, time) in [
            ("0.5", 50),
            ("2", 200),
            (" 1,25 ", 125),
            (".1", 10),
            ("2.", 200),
        ] {
            assert_eq!(parse(text), Ok(time), "{text}");
        }
        for text in [
            "",
            ".",
            "-1",
            "1.255",
            "25.01",
            "abc",
            "99999999999",
            "1.2.3",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn picks_the_unit_for_both_times() {
        let stored = |unit, time, other| Ok(Stored { unit, time, other });
        assert_eq!(store(50, 10, Tenths), stored(Tenths, 5, None));
        assert_eq!(store(25, 10, Tenths), stored(Hundredths, 25, Some(100)));
        assert_eq!(store(1000, 50, Hundredths), stored(Tenths, 100, Some(5)));
        // The other time would be too long, or lose its hundredths.
        assert!(store(25, 30, Tenths).is_err());
        assert!(store(1000, 25, Hundredths).is_err());
        assert!(store(255, 0, Tenths).is_err());
    }
}
