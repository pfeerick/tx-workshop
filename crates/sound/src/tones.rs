// SPDX-License-Identifier: GPL-3.0-or-later

//! Makes the radio's own sounds from their tones, as simulated radios do.

use std::f64::consts::TAU;

use tx_workshop_model::Tone;
use tx_workshop_simulator::Sound;

/// How loud they are, next to a track that goes up to 32767. At its usual
/// volumes, a radio plays both at about this distance.
const LOUDNESS: f64 = 10_000.;
/// The radio makes its sound in pieces of 10 ms, and starts each tone with a new
/// one.
const PIECE: usize = Sound::RATE as usize / 100;
const SAMPLES_IN_MILLISECOND: usize = Sound::RATE as usize / 1000;

pub(crate) fn samples(tones: &[Tone]) -> Vec<i16> {
    let mut samples = Vec::new();
    for tone in tones {
        let start = samples.len();
        // How far it is in its wave, from 0 to 1.
        let mut phase = 0.;
        let mut last_start_of_wave = start;
        for place in 0..tone.milliseconds as usize * SAMPLES_IN_MILLISECOND {
            samples.push((wave(phase) * LOUDNESS) as i16);
            let hertz = tone.hertz + tone.rise * (place / PIECE) as i32;
            phase += f64::from(hertz.max(0)) / f64::from(Sound::RATE);
            if phase >= 1. {
                phase -= 1.;
                last_start_of_wave = samples.len();
            }
        }
        // It ends with a whole wave, so it doesn't click.
        samples.truncate(last_start_of_wave);
        let milliseconds = (tone.milliseconds + tone.pause) as usize;
        let pieces = (milliseconds * SAMPLES_IN_MILLISECOND).div_ceil(PIECE);
        samples.resize(start + pieces * PIECE, 0);
    }
    samples
}

/// A little sharper than a pure tone.
fn wave(phase: f64) -> f64 {
    let sine = |times: f64| (phase * times * TAU).sin();
    sine(1.) + (sine(3.) + sine(5.)) / 8.
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: Tone = Tone {
        hertz: 1000,
        rise: 0,
        milliseconds: 32,
        pause: 20,
    };

    /// Where each wave starts, in samples.
    fn waves(samples: &[i16]) -> Vec<usize> {
        let pairs = samples.windows(2).enumerate();
        let starts = pairs.filter(|(_, pair)| pair[0] <= 0 && pair[1] > 0);
        starts.map(|(place, _)| place).collect()
    }

    #[test]
    fn a_tone_has_its_pitch_length_and_loudness() {
        let sound = samples(&[TONE, TONE]);
        // Both take 52 ms, which the radio rounds up.
        assert_eq!(sound.len(), 2 * 6 * PIECE);
        let (first, second) = sound.split_at(6 * PIECE);
        assert_eq!(first, second);
        let expected: Vec<usize> = (0..32).map(|wave| 32 * wave).collect();
        assert_eq!(waves(first), expected);
        assert!(first[32 * 32..].iter().all(|sample| *sample == 0));
        let loudest = first.iter().max().unwrap();
        assert!((9_900..=10_000).contains(loudest), "{loudest}");
    }

    /// The lengths are those of a simulated radio (2026-12-28).
    #[test]
    fn a_tone_ends_with_a_whole_wave() {
        for (hertz, milliseconds, length) in [
            (1650, 32, 1007),
            (1650, 64, 2035),
            (2250, 32, 1023),
            (3450, 64, 2039),
            (3870, 40, 1272),
        ] {
            let sound = samples(&[Tone {
                hertz,
                milliseconds,
                ..TONE
            }]);
            let last = sound.iter().rposition(|sample| *sample != 0).unwrap();
            assert!(last.abs_diff(length) <= 1, "{hertz} {last}");
        }
    }

    #[test]
    fn a_tone_can_rise_and_fall() {
        for rise in [50, -50] {
            let sound = samples(&[Tone {
                rise,
                milliseconds: 100,
                ..TONE
            }]);
            let waves = waves(&sound);
            // From 1000 Hz to 1450 or 550, so half of the way on average.
            let expected = (1000 + rise * 9 / 2) as usize / 10;
            let count = waves.len();
            assert!((expected - 1..=expected + 1).contains(&count), "{count}");
            let length = |wave: usize| (waves[wave + 1] - waves[wave]) as i32;
            assert_eq!((length(count - 2) - length(0)).signum(), -rise.signum());
        }
    }

    #[test]
    fn a_tone_without_a_pitch_is_silent() {
        let hertz = -100;
        let sound = samples(&[Tone { hertz, ..TONE }]);
        assert!(sound.iter().all(|sample| *sample == 0));
        assert_eq!(samples(&[]), []);
    }
}
