// SPDX-License-Identifier: GPL-3.0-or-later

//! Makes what the speakers ask for from what the radio has ready. This runs on
//! the sound driver's own thread, so nothing in it waits or takes memory.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use tx_workshop_simulator::Sound;

use crate::resample::Resampler;
use crate::volume::Volume;

/// What the radio hands over at once: 10 ms.
const BLOCK: usize = 320;
/// What has to be ready before a sound starts, on top of what the speakers take
/// at once: 20 ms. Then a radio that is a little late leaves no gap.
const START: usize = 640;
/// Shorter sounds start after waiting this long for more: 15 ms.
const PATIENCE: usize = 480;
/// How fast a sound comes up from silence: 2 ms.
const RISE: usize = 64;
/// How fast a sound that stops in the middle of a wave fades: 5 ms.
const FALL: usize = 160;
/// How long the volume takes from silent to full: 5 ms.
const VOLUME_CHANGE: f32 = 0.005;
/// The highest sample. Speakers that take 24 bits would play 1 itself as -1.
const HIGHEST: f32 = 1. - f32::EPSILON;

/// What the player's own thread sees of the driver's thread.
#[derive(Default)]
pub struct Meter {
    /// How often the speakers asked for sound, and for how many samples.
    pub calls: AtomicUsize,
    pub asked: AtomicUsize,
    /// For how many samples of the speakers it has been silent.
    pub silent: AtomicUsize,
    /// It has faded out for good.
    pub has_closed: AtomicBool,
}

pub struct Renderer {
    source: Source,
    resampler: Resampler,
    /// The radio's samples for each of the speakers'.
    ratio: f64,
    volume: Volume,
    gain: f32,
    gain_step: f32,
    is_closing: Arc<AtomicBool>,
    meter: Arc<Meter>,
}

impl Renderer {
    /// For speakers that play `rate` samples in a second. It fades out for good
    /// once `is_closing` is set or the sound is over.
    pub fn new(
        sound: Sound,
        volume: Volume,
        is_closing: Arc<AtomicBool>,
        meter: Arc<Meter>,
        rate: u32,
    ) -> Self {
        let rate = rate.max(1);
        Self {
            source: Source::new(sound),
            resampler: Resampler::new(Sound::RATE, rate),
            ratio: f64::from(Sound::RATE) / f64::from(rate),
            gain: volume.gain(),
            volume,
            gain_step: 1. / (VOLUME_CHANGE * rate as f32),
            is_closing,
            meter,
        }
    }

    /// Gives the next `count` samples to `put`, each from -1 to almost 1.
    pub fn render(&mut self, count: usize, mut put: impl FnMut(usize, f32)) {
        let is_closing = self.source.sound.is_over() || self.is_closing.load(Ordering::Relaxed);
        let needed = (count as f64 * self.ratio).ceil() as usize;
        self.source.prepare(needed, !is_closing);
        let wanted = if is_closing { 0. } else { self.volume.gain() };
        let mut silent = self.meter.silent.load(Ordering::Relaxed);
        for place in 0..count {
            let change = wanted - self.gain;
            self.gain += change.clamp(-self.gain_step, self.gain_step);
            let sample = self.resampler.next(|| self.source.next());
            // The curve through loud samples can go a little higher than them.
            put(place, (sample * self.gain).clamp(-1., HIGHEST));
            silent = match self.source.is_silent() {
                true => silent.saturating_add(1),
                false => 0,
            };
        }
        self.meter.silent.store(silent, Ordering::Relaxed);
        self.meter
            .has_closed
            .store(is_closing && self.gain == 0., Ordering::Relaxed);
        self.meter.asked.fetch_add(count, Ordering::Relaxed);
        self.meter.calls.fetch_add(1, Ordering::Release);
    }
}

/// The radio's sound with the pauses filled in.
struct Source {
    sound: Sound,
    block: [i16; BLOCK],
    /// Which part of the block is still to be played.
    next: usize,
    end: usize,
    is_playing: bool,
    /// How long sound has been waiting to start.
    waited: usize,
    /// How far the sound has come up, up to [`RISE`].
    risen: usize,
    last: f32,
    /// The last sample before a gap, and how far it still has to fall, from
    /// [`FALL`]. A new sound may start on top of it.
    fall_from: f32,
    falling: usize,
}

impl Source {
    fn new(sound: Sound) -> Self {
        Self {
            sound,
            block: [0; BLOCK],
            next: 0,
            end: 0,
            is_playing: false,
            waited: 0,
            risen: 0,
            last: 0.,
            fall_from: 0.,
            falling: 0,
        }
    }

    /// Gets ready to give this many samples, and decides whether to start.
    fn prepare(&mut self, count: usize, may_start: bool) {
        self.sound.keep_ready(2 * count + START);
        self.sound.skip_old();
        if self.is_playing || !may_start {
            return;
        }
        match self.sound.waiting() {
            0 => self.waited = 0,
            ready if ready >= count + START || self.waited >= PATIENCE => {
                self.is_playing = true;
                self.waited = 0;
                self.risen = 0;
            }
            _ => self.waited += count,
        }
    }

    fn next(&mut self) -> f32 {
        if self.is_playing && self.next == self.end {
            self.next = 0;
            self.end = self.sound.take(&mut self.block);
            if self.end == 0 {
                self.is_playing = false;
                self.fall_from = self.last;
                self.falling = FALL;
            }
        }
        let mut sample = 0.;
        if self.falling > 0 {
            self.falling -= 1;
            sample = self.fall_from * ease(self.falling, FALL);
        }
        if self.is_playing {
            let new = f32::from(self.block[self.next]) / 32768.;
            self.next += 1;
            self.risen = (self.risen + 1).min(RISE);
            sample += new * ease(self.risen, RISE);
        }
        self.last = sample;
        sample
    }

    fn is_silent(&self) -> bool {
        !self.is_playing && self.falling == 0
    }
}

/// Goes smoothly from 0 to 1 while `step` goes from 0 to `steps`.
fn ease(step: usize, steps: usize) -> f32 {
    let x = step as f32 / steps as f32;
    x * x * (3. - 2. * x)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    const RATE: u32 = 48_000;
    const TONE: f32 = 440.;

    /// A radio that plays a tone, and speakers that ask for some at a time.
    struct Test {
        sound: Sound,
        volume: Volume,
        is_closing: Arc<AtomicBool>,
        meter: Arc<Meter>,
        renderer: Renderer,
        made: usize,
        heard: Vec<f32>,
    }

    impl Test {
        fn new(rate: u32) -> Self {
            let (sound, volume) = (Sound::new(), Volume::default());
            let (is_closing, meter) = (Arc::<AtomicBool>::default(), Arc::<Meter>::default());
            Self {
                renderer: Renderer::new(
                    sound.clone(),
                    volume.clone(),
                    is_closing.clone(),
                    meter.clone(),
                    rate,
                ),
                sound,
                volume,
                is_closing,
                meter,
                made: 0,
                heard: Vec::new(),
            }
        }

        /// The radio makes up to this many blocks, if there is room.
        fn make(&mut self, blocks: usize) -> usize {
            for block in 0..blocks {
                let samples: Vec<i16> = (self.made..self.made + BLOCK)
                    .map(|n| (n as f32 / Sound::RATE as f32 * TONE * TAU).sin() * 16_384.)
                    .map(|sample| sample as i16)
                    .collect();
                if !self.sound.try_push(&samples) {
                    return block;
                }
                self.made += BLOCK;
            }
            blocks
        }

        fn ask(&mut self, count: usize) {
            let heard = &mut self.heard;
            let mut places = 0..count;
            self.renderer.render(count, |place, sample| {
                assert_eq!(Some(place), places.next());
                heard.push(sample);
            });
            assert_eq!(places.next(), None);
        }

        /// Asks until nothing is left, and returns everything that was heard.
        fn finish(&mut self) -> &[f32] {
            while !self.renderer.source.is_silent() || self.sound.waiting() > 0 {
                self.ask(480);
            }
            self.ask(480);
            &self.heard
        }
    }

    /// The largest step from one sample to the next. A click has a large one.
    fn largest_step(heard: &[f32]) -> f32 {
        let steps = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        steps.fold(0., f32::max)
    }

    fn loudest(heard: &[f32]) -> f32 {
        heard
            .iter()
            .fold(0., |loudest, sample| sample.abs().max(loudest))
    }

    /// How long it was not silent, in thousandths of a second.
    fn length(heard: &[f32], rate: u32) -> f32 {
        let is_heard = |sample: &f32| sample.abs() > 0.0001;
        let first = heard.iter().position(is_heard).unwrap();
        let last = heard.iter().rposition(is_heard).unwrap();
        (last - first) as f32 / rate as f32 * 1000.
    }

    /// The largest step of the tone itself.
    fn tone_step(rate: u32) -> f32 {
        0.5 * TONE * TAU / rate as f32
    }

    #[test]
    fn a_long_sound_has_no_gaps_whatever_the_speakers_ask_for() {
        for (rate, count) in [
            (48_000, 480),
            (48_000, 64),
            (48_000, 1056),
            (44_100, 512),
            (44_100, 4096),
            (96_000, 9600),
            (32_000, 320),
            (16_000, 160),
        ] {
            let mut test = Test::new(rate);
            while test.heard.len() < rate as usize {
                test.make(100);
                test.ask(count);
            }
            let steady = &test.heard[rate as usize / 2..];
            assert!((loudest(steady) - 0.5).abs() < 0.005, "{rate} {count}");
            assert!(
                largest_step(&test.heard) < tone_step(rate) * 1.1,
                "{rate} {count}"
            );
            // No more waits than there has to be.
            let most = (2 * count + 640) * Sound::RATE as usize / rate as usize;
            assert!(test.sound.waiting() <= most.max(1600), "{rate} {count}");
        }
    }

    #[test]
    fn the_radio_may_be_a_little_late() {
        let mut test = Test::new(RATE);
        let mut late = [1, 0, 2, 1, 0, 1, 2, 1].into_iter().cycle();
        test.make(5);
        for _ in 0..100 {
            test.ask(480);
            test.make(late.next().unwrap());
        }
        assert!(largest_step(&test.heard) < tone_step(RATE) * 1.1);
    }

    #[test]
    fn sounds_that_end_in_the_middle_of_a_wave_do_not_click() {
        for blocks in 1..20 {
            let mut test = Test::new(RATE);
            let mut left = blocks;
            while left > 0 {
                left -= test.make(left);
                test.ask(480);
            }
            let heard = test.finish();
            let expected = blocks as f32 * 10.;
            let length = length(heard, RATE);
            assert!(
                length > expected - 3. && length < expected + 10.,
                "{length}"
            );
            assert!(largest_step(heard) < 0.04, "{}", largest_step(heard));
            assert_eq!(heard.last(), Some(&0.));
        }
    }

    #[test]
    fn a_gap_and_a_new_start_do_not_click() {
        let mut test = Test::new(RATE);
        for _ in 0..20 {
            // Goes on while the last sound still fades.
            test.make(3);
            test.ask(1000);
            test.make(3);
            test.ask(461);
            test.ask(480);
            test.ask(480);
        }
        assert!(largest_step(test.finish()) < 0.04);
    }

    #[test]
    fn a_short_sound_starts_soon() {
        let mut test = Test::new(RATE);
        test.ask(480);
        test.make(1);
        let start = test.heard.len();
        let heard = &test.finish()[start..];
        let first = heard.iter().position(|sample| *sample != 0.).unwrap();
        assert!(first < RATE as usize / 25, "{first}");
    }

    #[test]
    fn muting_is_quick_and_smooth_and_the_sound_goes_on() {
        let mut test = Test::new(RATE);
        let play = |test: &mut Test| {
            let start = test.heard.len();
            for _ in 0..10 {
                test.make(100);
                test.ask(480);
            }
            test.heard[start..].to_vec()
        };
        play(&mut test);
        test.volume.set_muted(true);
        let made = test.made;
        let heard = play(&mut test);
        assert_eq!(loudest(&heard[RATE as usize / 100..]), 0.);
        assert!(test.made > made);
        test.volume.set_muted(false);
        test.volume.set_percent(50);
        let heard = play(&mut test);
        assert!((loudest(&heard[1000..]) - 0.125).abs() < 0.002);
        assert!(largest_step(&test.heard) < tone_step(RATE) * 1.1);
    }

    #[test]
    fn it_is_silent_soon_after_the_radio_goes() {
        for by_player in [false, true] {
            let mut test = Test::new(RATE);
            for _ in 0..10 {
                test.make(100);
                test.ask(480);
            }
            assert!(!test.meter.has_closed.load(Ordering::Relaxed));
            match by_player {
                true => test.is_closing.store(true, Ordering::Relaxed),
                false => test.sound.end(),
            }
            test.ask(480);
            assert!(test.meter.has_closed.load(Ordering::Relaxed));
            assert_eq!(loudest(&test.heard[test.heard.len() - 200..]), 0.);
            assert!(largest_step(&test.heard) < tone_step(RATE) * 1.1);
        }
    }

    #[test]
    fn nothing_starts_after_the_end() {
        for by_player in [false, true] {
            let mut test = Test::new(RATE);
            test.make(5);
            match by_player {
                true => test.is_closing.store(true, Ordering::Relaxed),
                false => test.sound.end(),
            }
            test.ask(4800);
            assert_eq!(loudest(&test.heard), 0.);
        }
    }

    #[test]
    fn the_loudest_sound_fits_24_bits() {
        let mut test = Test::new(RATE);
        for block in 0..50 {
            // A square wave, which goes higher when it is made smooth.
            let samples: Vec<i16> = (0..BLOCK)
                .map(|n| {
                    if (block * BLOCK + n) % 32 < 16 {
                        i16::MAX
                    } else {
                        i16::MIN
                    }
                })
                .collect();
            assert!(test.sound.try_push(&samples));
            test.ask(480);
        }
        let highest = test.heard.iter().copied().fold(0., f32::max);
        assert_eq!((highest * 8_388_608.) as i32, 8_388_607);
    }

    #[test]
    fn it_knows_how_long_it_has_been_silent() {
        let mut test = Test::new(RATE);
        test.ask(4800);
        assert_eq!(test.meter.silent.load(Ordering::Relaxed), 4800);
        test.make(5);
        test.ask(480);
        assert_eq!(test.meter.silent.load(Ordering::Relaxed), 0);
        test.finish();
        test.ask(480);
        let silent = test.meter.silent.load(Ordering::Relaxed);
        assert!((480..1440).contains(&silent), "{silent}");
    }
}
