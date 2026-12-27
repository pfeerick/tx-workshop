// SPDX-License-Identifier: GPL-3.0-or-later

//! Percentages with one decimal, which the model file has in tenths.

/// Without a needless zero, such as `-12.5` or `100`.
pub fn from_tenths(tenths: i32) -> String {
    let text = format!("{:.1}", f64::from(tenths) / 10.);
    text.strip_suffix(".0").unwrap_or(&text).to_owned()
}

/// Reads a typed percentage as tenths.
pub fn to_tenths(text: &str) -> Result<i32, String> {
    let error = || "Type a number, such as 50 or -12.5".to_owned();
    let text = text.trim().replace(',', ".");
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.as_str()),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !all_digits(whole) || !all_digits(fraction) {
        return Err(error());
    }
    let fraction = fraction.trim_end_matches('0');
    if fraction.len() > 1 {
        return Err("Use at most one decimal".into());
    }
    // Longer numbers are out of range anywhere, and could overflow.
    let number = |part: &str| match part {
        "" => Ok(0),
        part => part.parse::<i32>().map_err(|_| error()),
    };
    let tenths = number(whole)?
        .checked_mul(10)
        .and_then(|tenths| tenths.checked_add(number(fraction).ok()?))
        .ok_or_else(error)?;
    Ok(if negative { -tenths } else { tenths })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes() {
        for tenths in [-1500, -1000, -125, -5, 0, 1, 10, 999, 1000] {
            assert_eq!(to_tenths(&from_tenths(tenths)), Ok(tenths));
        }
        assert_eq!(from_tenths(-5), "-0.5");
        assert_eq!(from_tenths(1000), "100");
    }

    #[test]
    fn reads_what_people_type() {
        assert_eq!(to_tenths(" 12,5 "), Ok(125));
        assert_eq!(to_tenths("-.5"), Ok(-5));
        assert_eq!(to_tenths("7.50"), Ok(75));
        for text in [
            "",
            "-",
            ".",
            "1.25",
            "5%",
            "--1",
            "99999999999",
            "999999999",
        ] {
            assert!(to_tenths(text).is_err(), "{text}");
        }
    }
}
