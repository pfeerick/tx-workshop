// SPDX-License-Identifier: GPL-3.0-or-later

//! Converts the radio's sound to the number of samples in a second that the
//! speakers want. Between two of the radio's samples it takes the smooth curve
//! through those around them (a windowed sinc filter).

use std::f64::consts::PI;

/// The number of the radio's samples to look at on each side.
const REACH: f64 = 24.;
/// The highest sound to keep, as a part of what the slower side can carry.
const HIGHEST: f64 = 0.92;
/// How strongly the filter fades out towards its ends (the beta of a Kaiser
/// window). This keeps wrong sounds about 70 dB below the right ones.
const WINDOW: f64 = 7.;
/// The most places between two samples to have a filter ready for. Every usual
/// speed needs fewer. For another one, the pitch is off by less than 0.1%.
const MOST_PLACES: u32 = 2000;

pub struct Resampler {
    /// One filter for each place between two samples, after each other.
    filters: Vec<f32>,
    length: usize,
    places: usize,
    /// How far to go for each new sample, in places.
    step: usize,
    /// Where the next new sample is.
    place: usize,
    /// The latest samples, twice, so that they are always in one piece.
    latest: Vec<f32>,
    oldest: usize,
}

impl Resampler {
    /// Changes `from` samples in a second to `to`.
    pub fn new(from: u32, to: u32) -> Self {
        let to = to.max(1);
        let shared = greatest_common_divisor(from, to);
        let (mut places, mut step) = (to / shared, from / shared);
        if places > MOST_PLACES {
            let ratio = f64::from(from) / f64::from(to);
            places = MOST_PLACES;
            step = (f64::from(places) * ratio).round().max(1.) as u32;
        }
        // Slower speakers can't play the highest sounds, which would come out as
        // wrong ones.
        let slower = (f64::from(to) / f64::from(from)).min(1.);
        let highest = HIGHEST * slower;
        let reach = (REACH / slower).ceil();
        let length = 2 * reach as usize;
        let mut filters = Vec::with_capacity(places as usize * length);
        for place in 0..places {
            let centre = reach - 1. + f64::from(place) / f64::from(places);
            let filter: Vec<f64> = (0..length)
                .map(|sample| {
                    let distance = sample as f64 - centre;
                    sinc(distance * highest) * window(distance / reach)
                })
                .collect();
            // Every place has to be exactly as loud as the others.
            let sum: f64 = filter.iter().sum();
            filters.extend(filter.iter().map(|weight| (weight / sum) as f32));
        }
        Self {
            filters,
            length,
            places: places as usize,
            step: step as usize,
            place: 0,
            latest: vec![0.; 2 * length],
            oldest: 0,
        }
    }

    /// How many samples it looks at for a new one.
    pub fn reach(&self) -> usize {
        self.length
    }

    /// The next new sample. Gets the radio's samples when it needs them.
    pub fn next(&mut self, mut sample: impl FnMut() -> f32) -> f32 {
        while self.place >= self.places {
            self.place -= self.places;
            let sample = sample();
            self.latest[self.oldest] = sample;
            self.latest[self.oldest + self.length] = sample;
            self.oldest = (self.oldest + 1) % self.length;
        }
        let filter = &self.filters[self.place * self.length..][..self.length];
        let latest = &self.latest[self.oldest..][..self.length];
        self.place += self.step;
        filter.iter().zip(latest).map(|(a, b)| a * b).sum()
    }
}

fn greatest_common_divisor(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        greatest_common_divisor(b, a % b)
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0. {
        1.
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// A Kaiser window from -1 to 1.
fn window(x: f64) -> f64 {
    bessel(WINDOW * (1. - x * x).max(0.).sqrt()) / bessel(WINDOW)
}

/// The modified Bessel function of the first kind, of order zero.
fn bessel(x: f64) -> f64 {
    let mut term = 1.;
    let mut sum = 1.;
    for n in 1..40 {
        term *= (x / 2. / f64::from(n)).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays a tone through the converter for half a second, and returns how
    /// loud the tone is and how loud everything else is.
    fn tone(hertz: f64, from: u32, to: u32) -> (f64, f64) {
        let mut resampler = Resampler::new(from, to);
        let mut time = 0;
        let output: Vec<f64> = (0..to / 2)
            .map(|_| {
                f64::from(resampler.next(|| {
                    time += 1;
                    (2. * PI * hertz * f64::from(time) / f64::from(from)).sin() as f32
                }))
            })
            .skip(to as usize / 10)
            .collect();
        // It asks for the radio's samples at the radio's speed.
        assert!((f64::from(time) / f64::from(from / 2) - 1.).abs() < 0.001);
        // A whole number of waves, for tones of a whole number of tens.
        let output = &output[..to as usize / 10 * 3];
        let wave = |shift: f64| {
            let turn = 2. * PI * hertz / f64::from(to);
            let sum: f64 = (output.iter().enumerate())
                .map(|(n, sample)| sample * (turn * n as f64 + shift).sin())
                .sum();
            2. * sum / output.len() as f64
        };
        let (a, b) = (wave(0.), wave(PI / 2.));
        let all = 2. * output.iter().map(|sample| sample * sample).sum::<f64>();
        let rest = (all / output.len() as f64 - a * a - b * b).max(0.);
        (a.hypot(b), rest.sqrt())
    }

    #[test]
    fn tones_stay_as_they_are() {
        for to in [32_000, 44_100, 48_000, 88_200, 96_000, 192_000, 24_000] {
            for hertz in [100., 1000., 5000., 9000.] {
                let (tone, rest) = tone(hertz, 32_000, to);
                assert!((tone - 1.).abs() < 0.01, "{hertz} at {to}: {tone}");
                assert!(rest < 0.001, "{hertz} at {to}: {rest}");
            }
        }
    }

    #[test]
    fn slow_speakers_play_nothing_instead_of_something_wrong() {
        // A headset for calls.
        let (low, rest) = tone(1000., 32_000, 8000);
        assert!((low - 1.).abs() < 0.01 && rest < 0.001);
        let mut resampler = Resampler::new(32_000, 8000);
        let mut time = 0f32;
        let loudest = (0..4000)
            .map(|_| {
                resampler.next(|| {
                    time += 1.;
                    (time * 6000. / 32_000. * std::f32::consts::TAU).sin()
                })
            })
            .skip(100)
            .fold(0f32, |loudest, sample| loudest.max(sample.abs()));
        assert!(loudest < 0.001, "{loudest}");
    }

    #[test]
    fn odd_speeds_work_too() {
        for to in [1, 47_999, 44_101, 383_999] {
            let mut resampler = Resampler::new(32_000, to);
            assert!(resampler.filters.len() < 40_000_000);
            assert_eq!(resampler.next(|| 0.), 0.);
        }
        let mut taken = 0;
        let mut resampler = Resampler::new(32_000, 47_999);
        for _ in 0..47_999 {
            resampler.next(|| {
                taken += 1;
                0.
            });
        }
        assert!((31_968..=32_032).contains(&taken), "{taken}");
    }
}
