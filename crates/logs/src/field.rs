// SPDX-License-Identifier: GPL-3.0-or-later

//! The values between the commas of a line.

use jiff::civil::{Date, DateTime, Time};

/// What a value looks like. The radio writes each column in one form, so another
/// form means that the columns have changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Nothing at all, such as a GPS position before the first fix.
    Empty,
    Whole,
    /// A number with this many decimals.
    Decimals(u8),
    /// The logical switches, `0x` and 16 digits.
    Bits,
    /// Two numbers with a space.
    Place,
    /// A date and a time with a space.
    Moment,
    /// Text in quotes, and anything else.
    Text,
}

impl Form {
    pub fn of(field: &str) -> Form {
        if field.is_empty() {
            Form::Empty
        } else if let Some(form) = number_form(field) {
            form
        } else if bits(field).is_some() {
            Form::Bits
        } else if place(field).is_some() {
            Form::Place
        } else if is_moment(field) {
            Form::Moment
        } else {
            Form::Text
        }
    }

    pub fn is_number(self) -> bool {
        matches!(self, Form::Whole | Form::Decimals(_))
    }

    /// Whether both can be in one column. An empty value fits everywhere.
    pub fn fits(self, other: Form) -> bool {
        self == other || self == Form::Empty || other == Form::Empty
    }
}

fn number_form(field: &str) -> Option<Form> {
    let digits = field.strip_prefix('-').unwrap_or(field);
    let all_digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    match digits.split_once('.') {
        None => all_digits(digits).then_some(Form::Whole),
        Some((whole, decimals)) => (all_digits(whole) && all_digits(decimals))
            .then_some(Form::Decimals(decimals.len().min(9) as u8)),
    }
}

pub fn number(field: &str) -> Option<f64> {
    number_form(field)?;
    field.parse().ok().filter(|number: &f64| number.is_finite())
}

pub fn bits(field: &str) -> Option<u64> {
    let digits = field.strip_prefix("0x")?;
    let is_hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
    is_hex.then(|| u64::from_str_radix(digits, 16).ok())?
}

/// Latitude and longitude in degrees.
pub fn place(field: &str) -> Option<(f64, f64)> {
    let (latitude, longitude) = field.split_once(' ')?;
    let place = (number(latitude)?, number(longitude)?);
    (place.0.abs() <= 90. && place.1.abs() <= 180.).then_some(place)
}

fn is_moment(field: &str) -> bool {
    let shape = |part: &str, sign: u8| {
        let digits = |b: u8| b == sign || b == b' ' || b.is_ascii_digit();
        part.bytes().all(digits) && part.bytes().filter(|b| *b == sign).count() == 2
    };
    let parts = field.trim_start().split_once(' ');
    parts.is_some_and(|(date, time)| shape(date, b'-') && shape(time, b':'))
}

/// `None` also for `   0-00-00 00:00:00`, which the radio writes until it knows.
pub fn moment(field: &str) -> Option<DateTime> {
    let (day, time) = field.trim_start().split_once(' ')?;
    Some(date(day)?.to_datetime(time_of_day(time)?))
}

/// Text without the quotes around it. The radio doesn't mark quotes inside it.
pub fn text(field: &str) -> &str {
    let inside = |field: &'_ str| field.len() >= 2 && field.ends_with('"');
    match field.strip_prefix('"') {
        Some(_) if inside(field) => &field[1..field.len() - 1],
        _ => field,
    }
}

/// `2026-12-28`, always with ten characters.
pub fn date(field: &str) -> Option<Date> {
    let mut parts = field.split('-');
    let mut next = |length| whole(parts.next().filter(|part| part.len() == length)?);
    let (year, month, day) = (next(4)?, next(2)?, next(2)?);
    let is_date = parts.next().is_none();
    is_date.then(|| Date::new(year as i16, month as i8, day as i8).ok())?
}

/// `05:41:07`, with or without a part of a second.
pub fn time_of_day(field: &str) -> Option<Time> {
    let (time, fraction) = field.split_once('.').unwrap_or((field, "0"));
    let mut parts = time.split(':');
    let mut next = || i8::try_from(whole(parts.next()?)?).ok();
    let (hour, minute, second) = (next()?, next()?, next()?);
    if parts.next().is_some() || fraction.len() > 9 {
        return None;
    }
    let nanoseconds = whole(fraction)? * 10_i32.pow(9 - fraction.len() as u32);
    Time::new(hour, minute, second, nanoseconds).ok()
}

/// Up to nine digits, and nothing else.
pub fn whole(field: &str) -> Option<i32> {
    let is_whole = (1..=9).contains(&field.len()) && field.bytes().all(|b| b.is_ascii_digit());
    is_whole.then(|| field.parse().ok())?
}

/// Splits a line at its commas. Text in quotes can have commas and quotes of its
/// own, so it ends at the first quote that a comma or the line's end follows.
pub fn split<'a>(line: &'a str, fields: &mut Vec<&'a str>) {
    fields.clear();
    let mut rest = line;
    loop {
        let in_quotes = rest.strip_prefix('"').and_then(|text| {
            let end = text.find("\",").map(|at| at + 2);
            end.or_else(|| text.ends_with('"').then_some(rest.len()))
        });
        match in_quotes.or_else(|| rest.find(',')) {
            Some(end) if end < rest.len() => {
                fields.push(&rest[..end]);
                rest = &rest[end + 1..];
            }
            _ => return fields.push(rest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(line: &str) -> Vec<&str> {
        let mut fields = Vec::new();
        split(line, &mut fields);
        fields
    }

    #[test]
    fn splits_text_with_commas_and_quotes() {
        assert_eq!(fields("a,,b"), ["a", "", "b"]);
        assert_eq!(fields("a,"), ["a", ""]);
        assert_eq!(fields(""), [""]);
        assert_eq!(fields(r#"1,"A,B"C",2"#), ["1", r#""A,B"C""#, "2"]);
        assert_eq!(fields(r#""","AC"RO""#), [r#""""#, r#""AC"RO""#]);
        // Cut off inside the text.
        assert_eq!(fields(r#"1,"AC"#), ["1", r#""AC"#]);
        assert_eq!(fields(r#"1,""#), ["1", "\""]);
        assert_eq!(text(r#""A,B"C""#), r#"A,B"C"#);
        assert_eq!((text("\"\""), text("\""), text("x")), ("", "\"", "x"));
    }

    #[test]
    fn knows_each_form() {
        for (field, form) in [
            ("", Form::Empty),
            ("-12", Form::Whole),
            ("-0.05", Form::Decimals(2)),
            ("7.", Form::Text),
            ("-", Form::Text),
            ("1e5", Form::Text),
            ("NaN", Form::Text),
            ("0x8000000000000005", Form::Bits),
            ("0x", Form::Text),
            ("-12.345678 123.456789", Form::Place),
            ("2026-12-28 05:41:07", Form::Moment),
            ("   0-00-00 00:00:00", Form::Moment),
            ("\"ANGL\"", Form::Text),
            ("\"\"", Form::Text),
        ] {
            assert_eq!(Form::of(field), form, "{field}");
        }
        assert_eq!(bits("0x8000000000000005"), Some(1 << 63 | 5));
        assert_eq!(place("91.0 0.0"), None);
    }

    #[test]
    fn reads_dates_and_times() {
        let moment = moment("2026-12-28 05:41:07").unwrap();
        assert_eq!(moment.to_string(), "2026-12-28T05:41:07");
        assert_eq!(super::moment("   0-00-00 00:00:00"), None);
        let time = |field| time_of_day(field).map(|time| time.to_string());
        assert_eq!(time("23:59:59.610").as_deref(), Some("23:59:59.61"));
        assert_eq!(time("05:41:07").as_deref(), Some("05:41:07"));
        for wrong in [
            "24:00:00",
            "05:41",
            "05:41:07:1",
            "05:41:07.",
            "a:b:c",
            "-1:0:0",
        ] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
        for wrong in [
            "2026-13-01",
            "2026-02-30",
            "2026-12",
            "2026-12-28-1",
            "26-12-28",
        ] {
            assert_eq!(date(wrong), None, "{wrong}");
        }
    }
}
