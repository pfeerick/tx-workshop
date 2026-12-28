// SPDX-License-Identifier: GPL-3.0-or-later

//! Round numbers for the axes of a graph.

/// An axis with numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    /// Where the axis starts and ends. The first and last tick are here.
    pub low: f64,
    pub high: f64,
    pub ticks: Vec<f64>,
    /// How many decimals the numbers at the ticks need.
    pub decimals: usize,
}

impl Scale {
    /// The smallest round scale for these values, with about `ticks` numbers, and
    /// never more than one above that.
    pub fn fit(lowest: f64, highest: f64, ticks: usize) -> Scale {
        let (mut lowest, mut highest) = (lowest.min(highest), highest.max(lowest));
        if highest - lowest < 1e-9 * highest.abs().max(1.) {
            (lowest, highest) = (lowest - 1., highest + 1.);
        }
        let step = round_step((highest - lowest) / ticks.max(2) as f64);
        let mut first = (lowest / step).floor() as i64;
        let mut last = (highest / step).ceil() as i64;
        // A hair above or below a tick because of rounding isn't another step.
        if ((first + 1) as f64 * step - lowest).abs() < step * 1e-6 {
            first += 1;
        }
        if ((last - 1) as f64 * step - highest).abs() < step * 1e-6 {
            last -= 1;
        }
        // Dividing keeps numbers such as 0.3 exact.
        let decimals = (-step.log10().floor()).max(0.) as usize;
        let at = |number: i64| {
            let power = 10_f64.powi(decimals as i32);
            (number as f64 * step * power).round() / power
        };
        Scale {
            low: at(first),
            high: at(last),
            ticks: (first..=last).map(at).collect(),
            decimals,
        }
    }
}

/// The next of 1, 2, 5, 10, 20 and so on.
fn round_step(least: f64) -> f64 {
    let power = 10_f64.powf(least.log10().floor());
    let steps = [1., 2., 5., 10.].map(|step| step * power);
    let is_enough = |step: &&f64| **step >= least * (1. - 1e-9);
    *steps.iter().find(is_enough).unwrap_or(&steps[3])
}

/// The times to write below a graph that shows the seconds `from` to `to`, at
/// most `most` of them, each with its text: `0:30`, `1:05:00`, or `0:00.5` for a
/// very short time.
pub fn time_ticks(from: f64, to: f64, most: usize) -> Vec<(f64, String)> {
    const STEPS: [u64; 21] = [
        100, 200, 500, 1000, 2000, 5000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000,
        900_000, 1_800_000, 3_600_000, 7_200_000, 10_800_000, 21_600_000, 43_200_000, 86_400_000,
    ];
    let (from, to) = (from.clamp(0., 1e9), to.clamp(0., 1e9));
    // A tick at the very end stays, also if rounding puts it a hair outside.
    let count = |step: u64| {
        let step = step as f64 / 1000.;
        let (first, last) = (from / step - 1e-6, to / step + 1e-6);
        (first.ceil() as u64, last.floor() as u64)
    };
    let fits = |step: &u64| {
        let (first, last) = count(*step);
        last.saturating_sub(first) < most.max(1) as u64
    };
    let Some(step) = STEPS.into_iter().find(fits) else {
        return Vec::new();
    };
    let (first, last) = count(step);
    let ticks = (first..=last).map(|number| number * step);
    ticks
        .map(|time| {
            let text = duration_text(time as f64 / 1000., step < 1000);
            (time as f64 / 1000., text)
        })
        .collect()
}

/// `4:05`, `1:04:05`, or `4:05.5` with tenths.
pub fn duration_text(seconds: f64, with_tenths: bool) -> String {
    let tenths = match with_tenths {
        true => (seconds.max(0.) * 10.).round() as u64,
        false => seconds.max(0.).round() as u64 * 10,
    };
    let (hours, minutes, seconds) = (tenths / 36_000, tenths / 600 % 60, tenths / 10 % 60);
    let mut text = match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    };
    if with_tenths {
        text += &format!(".{}", tenths % 10);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_are_round_and_hold_the_values() {
        let scale = Scale::fit(6.93, 8.41, 5);
        assert_eq!((scale.low, scale.high, scale.decimals), (6.5, 8.5, 1));
        assert_eq!(scale.ticks, [6.5, 7., 7.5, 8., 8.5]);
        assert_eq!(
            Scale::fit(0., 100., 5).ticks,
            [0., 20., 40., 60., 80., 100.]
        );
        assert_eq!(
            Scale::fit(-0.3, 0.3, 6).ticks,
            [-0.3, -0.2, -0.1, 0., 0.1, 0.2, 0.3]
        );
        assert_eq!(Scale::fit(1500., 1500., 4).ticks[0], 1499.);
        assert_eq!(
            Scale::fit(988., 2012., 4).ticks,
            [500., 1000., 1500., 2000., 2500.]
        );
    }

    #[test]
    fn scales_never_lose_a_value_or_get_too_many_ticks() {
        let mut number = 1_u64;
        let mut next = || {
            number = number
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040);
            (number >> 33) as f64 / (1_u64 << 31) as f64 - 0.5
        };
        for round in 0..2000 {
            let size = 10_f64.powi(round % 12 - 3);
            let (a, b) = (next() * size, next() * size);
            for ticks in [2, 5, 9] {
                let scale = Scale::fit(a, b, ticks);
                let slack = (scale.high - scale.low) * 1e-6;
                assert!(scale.low <= a.min(b) + slack && scale.high >= a.max(b) - slack);
                assert!((2..=ticks + 2).contains(&scale.ticks.len()), "{scale:?}");
            }
        }
    }

    #[test]
    fn times_are_round_and_never_too_many() {
        let texts = |from, to, most| -> Vec<String> {
            time_ticks(from, to, most)
                .into_iter()
                .map(|tick| tick.1)
                .collect()
        };
        assert_eq!(texts(0., 60., 5), ["0:00", "0:15", "0:30", "0:45", "1:00"]);
        assert_eq!(
            texts(0., 0.4, 5),
            ["0:00.0", "0:00.1", "0:00.2", "0:00.3", "0:00.4"]
        );
        assert_eq!(texts(3590., 3720., 3), ["1:00:00", "1:01:00", "1:02:00"]);
        assert_eq!(texts(5., 5., 4), ["0:05.0"]);
        assert_eq!(texts(0., 0.7, 8).last().unwrap(), "0:00.7");
        assert!(texts(1e30, f64::INFINITY, 4).len() <= 4);
        for most in 1..12 {
            for to in [0.3, 7., 59., 1234., 36_000., 86_000.] {
                assert!(time_ticks(0.05, to, most).len() <= most, "{to} {most}");
            }
        }
    }
}
