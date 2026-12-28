// SPDX-License-Identifier: GPL-3.0-or-later

//! The tones that the radio's own sounds consist of, from the specification.
//! Simulated radios of all 49 types play the same ones (2026-12-28).

use crate::special_function::{Action, Sound};

/// One of the tones of a [`Sound`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone {
    /// At its start.
    pub hertz: i32,
    /// How much higher it gets every 10 milliseconds.
    pub rise: i32,
    pub milliseconds: u32,
    /// The silence after it, in milliseconds.
    pub pause: u32,
}

/// What a radio's settings make of its sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SoundSettings {
    /// Added to every tone.
    hertz: i32,
    /// What the length of every tone is multiplied by and divided by.
    length: (u32, u32),
    mode: Mode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Quiet,
    Warnings,
    Sounds,
}

impl SoundSettings {
    /// `get` gives a setting as it is in the file, if it is there.
    pub fn read(get: impl Fn(&str) -> Option<String>) -> SoundSettings {
        let pitch = get("speakerPitch").and_then(|pitch| pitch.parse().ok());
        SoundSettings {
            // The radio keeps it in steps of 15.
            hertz: pitch.map_or(0, |pitch: i32| pitch.clamp(0, 300) / 15 * 15),
            length: match get("beepLength").as_deref() {
                Some("0") => (1, 3),
                Some("1") => (1, 2),
                Some("3") => (2, 1),
                Some("4") => (3, 1),
                _ => (1, 1),
            },
            mode: match get("beepMode").as_deref() {
                Some("mode_quiet") => Mode::Quiet,
                Some("mode_alarms") => Mode::Warnings,
                _ => Mode::Sounds,
            },
        }
    }

    pub fn apply(&self, tone: Tone) -> Tone {
        Tone {
            hertz: tone.hertz + self.hertz,
            milliseconds: tone.milliseconds * self.length.0 / self.length.1,
            ..tone
        }
    }

    pub fn silences(&self, action: &Action) -> bool {
        match action {
            Action::PlaySound { .. } => self.mode != Mode::Sounds,
            Action::PlayTrack { .. } | Action::PlayMusic { .. } => self.mode == Mode::Quiet,
            _ => false,
        }
    }
}

fn tone(hertz: i32, milliseconds: u32, pause: u32) -> Tone {
    Tone {
        hertz,
        rise: 0,
        milliseconds,
        pause,
    }
}

fn rising(rise: i32, tone: Tone) -> Tone {
    Tone { rise, ..tone }
}

impl Sound {
    /// Its tones, as they are with a radio's usual settings.
    pub(crate) fn tones(self) -> impl Iterator<Item = Tone> {
        // Each with how often it comes.
        let parts = match self {
            Sound::Beep1 => vec![(1, tone(2250, 60, 20))],
            Sound::Beep2 => vec![(1, tone(2250, 120, 20))],
            Sound::Beep3 => vec![(1, tone(2250, 200, 20))],
            Sound::Warning1 => vec![(3, tone(2850, 120, 40))],
            Sound::Warning2 => vec![(3, tone(3150, 120, 40))],
            Sound::Cheep => vec![(3, rising(20, tone(3150, 80, 20)))],
            Sound::Ratata => vec![(11, tone(3750, 40, 80))],
            Sound::Tick => vec![(3, tone(3750, 40, 400))],
            Sound::Siren => vec![(3, rising(20, tone(450, 160, 40)))],
            Sound::Ring => vec![
                (11, tone(3000, 40, 20)),
                (2, tone(3000, 40, 80)),
                (11, tone(3000, 40, 20)),
            ],
            Sound::SciFi => vec![
                (3, rising(-10, tone(2550, 80, 20))),
                (3, rising(10, tone(1950, 80, 20))),
                (1, tone(2250, 80, 20)),
            ],
            Sound::Robot => vec![
                (2, tone(2250, 40, 20)),
                (2, tone(1650, 120, 20)),
                (2, tone(2550, 120, 20)),
            ],
            Sound::Chirp => vec![(3, tone(3450, 40, 20)), (4, tone(3870, 40, 20))],
            Sound::Tada => vec![
                (1, tone(1650, 80, 40)),
                (1, tone(2850, 80, 40)),
                (3, tone(3450, 64, 36)),
            ],
            Sound::Crickets => vec![
                (4, tone(2550, 40, 80)),
                (2, tone(2550, 40, 160)),
                (4, tone(2550, 40, 80)),
            ],
            Sound::Alarm => vec![
                (3, tone(1650, 32, 68)),
                (2, tone(2250, 64, 156)),
                (3, tone(1650, 64, 76)),
                (2, tone(2250, 32, 168)),
            ],
        };
        let parts = parts.into_iter();
        parts.flat_map(|(count, tone)| std::iter::repeat_n(tone, count))
    }
}
