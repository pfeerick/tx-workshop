// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicI16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// More than any player asks to have ready.
const CAPACITY: usize = 16 * 1024;
/// How much sound waits to be played, unless the player asks for more: 50 ms.
/// It has to cover the moments when the radio is late, and delays every sound.
const USUAL_ROOM: usize = 1600;
/// What the radio hands over at once: 10 ms.
const BLOCK: usize = 320;
/// How often the radio looks whether there is room again.
const LOOK_AGAIN: Duration = Duration::from_millis(5);
/// Sound that nobody takes for this long is lost.
const TOO_OLD: Duration = Duration::from_millis(500);
/// The same while a player starts its speakers or has them. Some wireless ones
/// take a while to wake up.
const TOO_OLD_FOR_PLAYER: Duration = Duration::from_secs(3);

/// The sound of a simulated radio, on its way from the radio to the speakers.
///
/// A radio has no clock for its sound. It makes it as fast as it can, and with
/// background music it never stops. So [`push`](Self::push) makes it wait while
/// enough is ready. Whoever plays the sound sets the pace by taking it. When
/// nobody does, the sound is lost at the speed at which it would have played,
/// so the radio never waits for long.
///
/// Every copy is the same queue. Only one thread at a time may take sound from
/// it. Taking never waits, so that a sound driver's own thread can do it.
#[derive(Clone)]
pub struct Sound(Arc<Queue>);

struct Queue {
    samples: Box<[AtomicI16]>,
    /// How many samples were ever added and taken. They wrap around.
    added: AtomicUsize,
    taken: AtomicUsize,
    room: AtomicUsize,
    has_player: AtomicBool,
    /// Sound was lost after what is ready.
    has_lost: AtomicBool,
    /// When sound was last added, in milliseconds since the start.
    added_at: AtomicU64,
    start: Instant,
    over: AtomicBool,
    progress: Mutex<Progress>,
}

/// What the radio has seen of the one who takes the sound.
struct Progress {
    taken: usize,
    /// When sound was last added or taken.
    at: Instant,
    /// Until when the sound that was lost would have played.
    lost_until: Instant,
}

impl Sound {
    /// Mono samples in a second.
    pub const RATE: u32 = 32_000;

    #[expect(clippy::new_without_default, reason = "an empty one isn't a sound")]
    pub fn new() -> Self {
        Self(Arc::new(Queue {
            samples: (0..CAPACITY).map(|_| AtomicI16::new(0)).collect(),
            added: AtomicUsize::new(0),
            taken: AtomicUsize::new(0),
            room: AtomicUsize::new(USUAL_ROOM),
            has_player: AtomicBool::new(false),
            has_lost: AtomicBool::new(false),
            added_at: AtomicU64::new(0),
            start: Instant::now(),
            over: AtomicBool::new(false),
            progress: Mutex::new(Progress {
                taken: 0,
                at: Instant::now(),
                lost_until: Instant::now(),
            }),
        }))
    }

    /// Adds what the radio made. Waits until there is room for it.
    pub fn push(&self, samples: &[i16]) {
        let mut progress = self.0.progress.lock().unwrap();
        for block in samples.chunks(BLOCK) {
            while !self.is_over() {
                let taken = self.0.taken.load(Ordering::Acquire);
                if taken != progress.taken {
                    (progress.taken, progress.at) = (taken, Instant::now());
                }
                if self.try_push(block) {
                    progress.at = Instant::now();
                    break;
                }
                let too_old = match self.0.has_player.load(Ordering::Relaxed) {
                    true => TOO_OLD_FOR_PLAYER,
                    false => TOO_OLD,
                };
                if progress.at.elapsed() > too_old {
                    self.0.has_lost.store(true, Ordering::Release);
                    // By the clock, as some computers sleep longer than asked.
                    let now = Instant::now();
                    if progress.lost_until + TOO_OLD < now {
                        progress.lost_until = now;
                    }
                    progress.lost_until += play_time(block.len());
                    thread::sleep(progress.lost_until.saturating_duration_since(now));
                    break;
                }
                thread::sleep(LOOK_AGAIN);
            }
        }
    }

    /// Adds samples if there is room for all of them, and returns whether there
    /// was. Doesn't wait, and only one thread at a time may add sound.
    pub fn try_push(&self, block: &[i16]) -> bool {
        if self.waiting() + block.len() > self.0.room.load(Ordering::Relaxed) {
            return false;
        }
        let added = self.0.added.load(Ordering::Relaxed);
        for (offset, sample) in block.iter().enumerate() {
            let place = added.wrapping_add(offset) % CAPACITY;
            self.0.samples[place].store(*sample, Ordering::Relaxed);
        }
        let added = added.wrapping_add(block.len());
        self.0.added.store(added, Ordering::Release);
        self.0.added_at.store(self.age(), Ordering::Relaxed);
        true
    }

    fn age(&self) -> u64 {
        self.0.start.elapsed().as_millis() as u64
    }

    /// How many samples are ready to take.
    pub fn waiting(&self) -> usize {
        let taken = self.0.taken.load(Ordering::Acquire);
        self.0.added.load(Ordering::Acquire).wrapping_sub(taken)
    }

    /// Takes the next samples, and returns how many there were.
    pub fn take(&self, samples: &mut [i16]) -> usize {
        let taken = self.0.taken.load(Ordering::Relaxed);
        let count = self.waiting().min(samples.len());
        for (offset, sample) in samples[..count].iter_mut().enumerate() {
            let place = taken.wrapping_add(offset) % CAPACITY;
            *sample = self.0.samples[place].load(Ordering::Relaxed);
        }
        let taken = taken.wrapping_add(count);
        self.0.taken.store(taken, Ordering::Release);
        count
    }

    /// Tells the radio that someone starts to take its sound, so that it waits
    /// longer. What is ready but too old by now is thrown away.
    pub fn listen(&self) {
        self.0.has_player.store(true, Ordering::Relaxed);
        let waited = (self.age()).saturating_sub(self.0.added_at.load(Ordering::Relaxed));
        if u128::from(waited) > TOO_OLD.as_millis() {
            self.0.has_lost.store(true, Ordering::Release);
        }
        self.skip_old();
    }

    /// Tells the radio that nobody takes its sound any more.
    pub fn leave(&self) {
        self.0.has_player.store(false, Ordering::Relaxed);
    }

    /// Throws away what is ready if the radio's sound after it was lost, as the
    /// two don't fit together. For the one who takes the sound, each time.
    pub fn skip_old(&self) {
        if self.0.has_lost.swap(false, Ordering::Acquire) {
            let added = self.0.added.load(Ordering::Acquire);
            self.0.taken.store(added, Ordering::Release);
        }
    }

    /// Has the radio keep at least this many samples ready, for a player that
    /// takes a lot at once.
    pub fn keep_ready(&self, samples: usize) {
        let room = samples.clamp(USUAL_ROOM, CAPACITY);
        self.0.room.store(room, Ordering::Relaxed);
    }

    /// The radio was switched off or failed. What is ready is no longer wanted.
    pub fn is_over(&self) -> bool {
        self.0.over.load(Ordering::SeqCst)
    }

    /// Ends the sound, also for a radio that is waiting for room.
    pub fn end(&self) {
        self.0.over.store(true, Ordering::SeqCst);
    }
}

fn play_time(samples: usize) -> Duration {
    Duration::from_secs(samples as u64) / Sound::RATE
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pushes numbered samples until the sound is over.
    fn endless(sound: &Sound) -> thread::JoinHandle<()> {
        let sound = sound.clone();
        thread::spawn(move || {
            for number in (0u32..).step_by(BLOCK) {
                let block: Vec<i16> = (0..BLOCK as u32).map(|n| (number + n) as i16).collect();
                sound.push(&block);
                if sound.is_over() {
                    return;
                }
            }
        })
    }

    fn wait_until(what: &str, check: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !check() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn everything_arrives_in_order_and_the_radio_waits() {
        let sound = Sound::new();
        let radio = endless(&sound);
        let mut expected = 0i16;
        let mut buffer = [0; 441];
        for _ in 0..200 {
            wait_until("sound", || sound.waiting() >= buffer.len());
            assert!(sound.waiting() <= USUAL_ROOM);
            assert_eq!(sound.take(&mut buffer), buffer.len());
            for sample in buffer {
                assert_eq!(sample, expected);
                expected = expected.wrapping_add(1);
            }
        }
        sound.end();
        radio.join().unwrap();
    }

    #[test]
    fn a_player_can_ask_for_more() {
        let sound = Sound::new();
        sound.keep_ready(5000);
        let radio = endless(&sound);
        wait_until("more sound", || sound.waiting() == 4800);
        sound.keep_ready(0);
        // Nothing was lost, so nothing is too old.
        sound.skip_old();
        assert_eq!(sound.take(&mut [0; 4800]), 4800);
        wait_until("new sound", || sound.waiting() == USUAL_ROOM);
        sound.end();
        radio.join().unwrap();
    }

    #[test]
    fn without_a_player_the_radio_goes_on_at_its_normal_speed() {
        let sound = Sound::new();
        sound.push(&[1; USUAL_ROOM]);
        let started = Instant::now();
        // The first waits to see whether someone listens.
        sound.push(&[2; BLOCK]);
        assert!(started.elapsed() >= TOO_OLD);
        sound.push(&[3; 20 * BLOCK]);
        // All of it counts from the start, because the radio catches up if the
        // computer slept too long after the first.
        assert!(started.elapsed() >= TOO_OLD + play_time(21 * BLOCK));
        // It doesn't wait for a listener again each time. A busy computer can
        // be late.
        assert!(started.elapsed() < 6 * TOO_OLD);
        // Someone who comes late can go on with what the radio plays by then.
        assert_eq!(sound.waiting(), USUAL_ROOM);
        sound.skip_old();
        assert_eq!(sound.waiting(), 0);
        sound.push(&[4; BLOCK]);
        sound.skip_old();
        let mut buffer = [0; USUAL_ROOM];
        assert_eq!(sound.take(&mut buffer), BLOCK);
        assert_eq!(buffer[..BLOCK], [4; BLOCK]);
    }

    #[test]
    fn the_radio_waits_for_slow_speakers() {
        let sound = Sound::new();
        sound.listen();
        let radio = endless(&sound);
        wait_until("sound", || sound.waiting() == USUAL_ROOM);
        thread::sleep(TOO_OLD + Duration::from_millis(200));
        let mut buffer = [0; USUAL_ROOM];
        for start in [0, USUAL_ROOM] {
            wait_until("sound", || sound.waiting() == USUAL_ROOM);
            sound.skip_old();
            assert_eq!(sound.take(&mut buffer), USUAL_ROOM);
            assert_eq!(usize::from(buffer[0] as u16), start);
        }
        // Not for ever, as switching the radio off can wait for its sound.
        sound.end();
        radio.join().unwrap();
        let sound = Sound::new();
        sound.listen();
        let started = Instant::now();
        sound.push(&[0; USUAL_ROOM + BLOCK]);
        assert!(started.elapsed() < TOO_OLD_FOR_PLAYER + Duration::from_secs(1));
    }

    #[test]
    fn an_old_beep_is_not_played_later() {
        let sound = Sound::new();
        assert!(sound.try_push(&[1; BLOCK]));
        sound.listen();
        assert_eq!(sound.waiting(), BLOCK);
        sound.leave();
        thread::sleep(TOO_OLD + Duration::from_millis(50));
        sound.listen();
        assert_eq!(sound.waiting(), 0);
    }

    #[test]
    fn the_end_comes_at_once() {
        let sound = Sound::new();
        let radio = endless(&sound);
        wait_until("sound", || sound.waiting() == USUAL_ROOM);
        let started = Instant::now();
        sound.end();
        radio.join().unwrap();
        assert!(started.elapsed() < Duration::from_millis(100));
    }
}
