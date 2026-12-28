// SPDX-License-Identifier: GPL-3.0-or-later

use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tx_workshop_simulator::Sound;

use crate::render::{Meter, Renderer};
use crate::speakers::Speakers;
use crate::volume::Volume;

/// Whether the radio can be heard, apart from the volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// The speakers are being switched on, which takes a moment.
    Starting,
    Ready,
    /// The computer has nothing to play sound on. The player waits for it.
    NoDevice,
    /// The speakers don't work, and why. The player keeps trying.
    Failed(String),
}

/// How the player sees the computer's speakers.
pub trait Output: Send + 'static {
    /// Opens the speakers that the computer uses at the moment, without playing
    /// anything yet. `make` makes what they ask for sound, for the number of
    /// samples they play in a second. `lost` is for when they stop working and
    /// have to be opened again.
    fn open(
        &mut self,
        make: &dyn Fn(u32) -> Renderer,
        lost: Lost,
    ) -> Result<Box<dyn Stream>, Status>;
}

pub type Lost = Arc<dyn Fn(String) + Send + Sync>;

/// Speakers that are open, until this is dropped.
pub trait Stream {
    /// How many samples they play in a second.
    fn rate(&self) -> u32;
    fn play(&self) -> Result<(), Status>;
    /// Gives the speakers a rest, and returns whether they can have one.
    fn pause(&self) -> bool;
}

/// Plays the sound of one radio, until it is dropped or the radio is switched
/// off.
///
/// A computer without speakers is fine, and so are speakers that come and go.
/// The sound goes on when it can, on whichever ones the computer uses then.
pub struct Player {
    status: Arc<Mutex<Status>>,
    is_closing: Arc<AtomicBool>,
    messages: Sender<Message>,
}

enum Message {
    /// The speakers with this number stopped working, and why.
    Lost(usize, String),
    End,
}

/// How long things take. Tests don't want to wait for them.
#[derive(Clone, Copy)]
struct Times {
    /// Between looks at how the speakers are doing.
    look: Duration,
    /// Between looks for new sound while the speakers rest. It can delay the
    /// first sound after a rest.
    look_while_resting: Duration,
    /// Before opening speakers again that didn't work, the first time and at
    /// most. Often it helps to wait a moment, such as for the player of a radio
    /// that was just switched off.
    first_retry: Duration,
    retry: Duration,
    /// Before looking again whether the computer has real speakers by now.
    retry_not_real: Duration,
    /// Without a sound until the speakers rest. Computers don't go to sleep while
    /// their speakers play, even if they play silence.
    rest_after: Duration,
    /// How many looks in a row may find that the speakers asked for nothing.
    looks_without_calls: u32,
    /// The most sound that speakers may take ahead of its time. Real ones only
    /// fill their buffer.
    far_ahead: Duration,
    /// The speakers may take this long to play the last thing they were given.
    last_sound: Duration,
}

const TIMES: Times = Times {
    look: Duration::from_millis(50),
    look_while_resting: Duration::from_millis(10),
    first_retry: Duration::from_millis(100),
    retry: Duration::from_secs(2),
    retry_not_real: Duration::from_secs(30),
    rest_after: Duration::from_secs(10),
    looks_without_calls: 60,
    far_ahead: Duration::from_secs(5),
    last_sound: Duration::from_millis(100),
};

impl Player {
    /// Plays a radio's sound on the speakers that the computer uses.
    pub fn start(sound: Sound, volume: &Volume) -> Self {
        Self::with(sound, volume, Speakers, TIMES)
    }

    fn with(sound: Sound, volume: &Volume, output: impl Output, times: Times) -> Self {
        let status = Arc::new(Mutex::new(Status::Starting));
        let is_closing = Arc::<AtomicBool>::default();
        let (messages, received) = mpsc::channel();
        let mut work = Work {
            sound,
            volume: volume.clone(),
            output,
            times,
            status: status.clone(),
            is_closing: is_closing.clone(),
            messages: messages.clone(),
            opened: 0,
        };
        // The app doesn't wait for this thread, because opening speakers can
        // take a while.
        let thread = thread::Builder::new()
            .name("radio-sound".into())
            .spawn(move || work.run(&received));
        if let Err(error) = thread {
            *status.lock().unwrap() = Status::Failed(error.to_string());
        }
        Self {
            status,
            is_closing,
            messages,
        }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // The speakers read this by themselves, so the sound ends at once even
        // if the player's thread is busy opening them.
        self.is_closing.store(true, Ordering::Relaxed);
        let _ = self.messages.send(Message::End);
    }
}

/// What the player's thread works with.
struct Work<O> {
    sound: Sound,
    volume: Volume,
    output: O,
    times: Times,
    status: Arc<Mutex<Status>>,
    is_closing: Arc<AtomicBool>,
    messages: Sender<Message>,
    /// How often speakers were opened.
    opened: usize,
}

impl<O: Output> Work<O> {
    fn run(&mut self, messages: &Receiver<Message>) {
        let mut speakers: Option<Open> = None;
        let mut open_at = Instant::now();
        let mut wait = self.times.first_retry;
        while !self.sound.is_over() {
            if speakers.is_none() && Instant::now() >= open_at {
                match self.open() {
                    Ok(open) => speakers = Some(open),
                    Err(status) => {
                        self.sound.leave();
                        self.set_status(status);
                        open_at = Instant::now() + wait;
                        wait = self.times.retry.min(2 * wait);
                    }
                }
            }
            let problem = match messages.recv_timeout(match &speakers {
                Some(open) if open.is_resting => self.times.look_while_resting,
                _ => self.times.look,
            }) {
                Ok(Message::End) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Message::Lost(number, reason)) if number == self.opened => {
                    Some(Problem::Lost(Status::Failed(reason)))
                }
                Ok(Message::Lost(..)) => None,
                Err(RecvTimeoutError::Timeout) => speakers
                    .as_mut()
                    .and_then(|open| open.look(&self.sound, &self.times).err()),
            };
            let Some(open) = &speakers else { continue };
            // Until then, speakers that open but don't work would seem ready.
            let have_asked = open.calls > 0;
            let Some(problem) = problem else {
                if have_asked {
                    self.set_status(Status::Ready);
                }
                continue;
            };
            let have_worked = have_asked && open.opened_at.elapsed() >= self.times.retry;
            speakers = None;
            open_at = Instant::now();
            match problem {
                // Other speakers, or the same ones again, may do at once.
                Problem::Lost(_) if have_worked => {
                    wait = self.times.first_retry;
                    self.set_status(Status::Starting);
                }
                Problem::Lost(status) => {
                    self.sound.leave();
                    self.set_status(status);
                    open_at += wait;
                    wait = self.times.retry.min(2 * wait);
                }
                Problem::NotReal => {
                    self.sound.leave();
                    self.set_status(Status::NoDevice);
                    open_at += self.times.retry_not_real;
                }
            }
        }
        self.is_closing.store(true, Ordering::Relaxed);
        self.sound.leave();
        if let Some(open) = speakers {
            open.close(&self.times);
        }
    }

    fn open(&mut self) -> Result<Open, Status> {
        self.opened += 1;
        let number = self.opened;
        let meter = Arc::new(Meter::default());
        let make = |rate| {
            Renderer::new(
                self.sound.clone(),
                self.volume.clone(),
                self.is_closing.clone(),
                meter.clone(),
                rate,
            )
        };
        let messages = self.messages.clone();
        let lost = Arc::new(move |reason| {
            let _ = messages.send(Message::Lost(number, reason));
        });
        // From now on the radio waits for the speakers.
        self.sound.listen();
        // A computer with a damaged setup shouldn't end the player for good.
        let stream = panic::catch_unwind(AssertUnwindSafe(|| {
            let stream = self.output.open(&make, lost)?;
            stream.play()?;
            Ok(stream)
        }))
        .unwrap_or_else(|_| {
            let reason = "The computer's sound system doesn't work.";
            Err(Status::Failed(reason.into()))
        })?;
        Ok(Open {
            stream,
            meter,
            opened_at: Instant::now(),
            calls: 0,
            looks_without_calls: 0,
            is_resting: false,
            can_rest: true,
        })
    }

    fn set_status(&self, status: Status) {
        *self.status.lock().unwrap() = status;
    }
}

/// Why speakers that were open can't go on.
enum Problem {
    Lost(Status),
    /// They take sound much faster than it plays, so nobody can hear it.
    NotReal,
}

impl From<Status> for Problem {
    fn from(status: Status) -> Self {
        Self::Lost(status)
    }
}

struct Open {
    stream: Box<dyn Stream>,
    meter: Arc<Meter>,
    opened_at: Instant,
    calls: usize,
    looks_without_calls: u32,
    is_resting: bool,
    can_rest: bool,
}

impl Open {
    /// Has the speakers rest or play as needed, and checks that they work.
    fn look(&mut self, sound: &Sound, times: &Times) -> Result<(), Problem> {
        if self.is_resting {
            if sound.waiting() > 0 {
                self.meter.silent.store(0, Ordering::Relaxed);
                self.stream.play()?;
                self.is_resting = false;
                self.looks_without_calls = 0;
            }
            return Ok(());
        }
        let calls = self.meter.calls.load(Ordering::Acquire);
        if calls == self.calls {
            // Counted in looks, as a computer that was asleep didn't look.
            self.looks_without_calls += 1;
            if self.looks_without_calls >= times.looks_without_calls {
                let reason = "They have stopped asking for sound.";
                return Err(Status::Failed(reason.into()).into());
            }
        } else {
            (self.calls, self.looks_without_calls) = (calls, 0);
        }
        let play_time = |samples: &AtomicUsize| {
            samples.load(Ordering::Relaxed) as f64 / f64::from(self.stream.rate())
        };
        // Twice the time, as no clock is exact.
        let most = 2. * self.opened_at.elapsed().as_secs_f64() + times.far_ahead.as_secs_f64();
        if play_time(&self.meter.asked) > most {
            return Err(Problem::NotReal);
        }
        let silent = play_time(&self.meter.silent);
        if self.can_rest && silent >= times.rest_after.as_secs_f64() && sound.waiting() == 0 {
            self.is_resting = self.stream.pause();
            self.can_rest = self.is_resting;
        }
        Ok(())
    }

    /// Fades out before the speakers are switched off, which would click.
    fn close(self, times: &Times) {
        if self.is_resting {
            return;
        }
        let deadline = Instant::now() + 2 * times.last_sound;
        while !self.meter.has_closed.load(Ordering::Relaxed) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(times.last_sound);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const QUICK: Times = Times {
        look: Duration::from_millis(5),
        look_while_resting: Duration::from_millis(5),
        first_retry: Duration::from_millis(10),
        retry: Duration::from_millis(100),
        retry_not_real: Duration::from_millis(400),
        rest_after: Duration::from_millis(200),
        looks_without_calls: 40,
        far_ahead: Duration::from_secs(1),
        last_sound: Duration::from_millis(20),
    };

    /// Speakers that keep what they are asked to play, and do as they are told.
    #[derive(Clone, Default)]
    pub(crate) struct StandIn(Arc<Computer>);

    #[derive(Default)]
    struct Computer {
        has_no_speakers: AtomicBool,
        /// They open, but never ask for sound.
        are_stuck: AtomicBool,
        /// They take sound without playing it, as fast as they can.
        are_not_real: AtomicBool,
        has_damaged_setup: AtomicBool,
        takes_long_to_open: AtomicBool,
        speakers: Mutex<Vec<Arc<Speaker>>>,
    }

    pub(crate) struct Speaker {
        is_real: bool,
        pub(crate) heard: Mutex<Vec<f32>>,
        is_playing: AtomicBool,
        is_open: AtomicBool,
        lost: Lost,
    }

    impl Output for StandIn {
        fn open(
            &mut self,
            make: &dyn Fn(u32) -> Renderer,
            lost: Lost,
        ) -> Result<Box<dyn Stream>, Status> {
            if self.0.has_no_speakers.load(Ordering::SeqCst) {
                return Err(Status::NoDevice);
            }
            if self.0.has_damaged_setup.load(Ordering::SeqCst) {
                panic!("this test wants it");
            }
            let speaker = Arc::new(Speaker {
                is_real: !self.0.are_not_real.load(Ordering::SeqCst),
                heard: Mutex::default(),
                is_playing: AtomicBool::new(false),
                is_open: AtomicBool::new(true),
                lost,
            });
            self.0.speakers.lock().unwrap().push(speaker.clone());
            if !self.0.are_stuck.load(Ordering::SeqCst) {
                let (speaker, mut renderer) = (speaker.clone(), make(RATE));
                thread::spawn(move || {
                    while speaker.is_open.load(Ordering::SeqCst) {
                        if speaker.is_real {
                            thread::sleep(Duration::from_millis(5));
                        }
                        if speaker.is_playing.load(Ordering::SeqCst) {
                            let mut heard = speaker.heard.lock().unwrap();
                            renderer.render(240, |_, sample| heard.push(sample));
                        }
                    }
                });
            }
            while self.0.takes_long_to_open.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(1));
            }
            Ok(Box::new(OpenStandIn(speaker)))
        }
    }

    struct OpenStandIn(Arc<Speaker>);

    impl Stream for OpenStandIn {
        fn rate(&self) -> u32 {
            // The same samples then seem to last longer, for slow computers.
            if self.0.is_real { RATE } else { RATE / 48 }
        }

        fn play(&self) -> Result<(), Status> {
            self.0.is_playing.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn pause(&self) -> bool {
            // These are on Linux, where none can.
            if self.0.is_real {
                self.0.is_playing.store(false, Ordering::SeqCst);
            }
            self.0.is_real
        }
    }

    impl Drop for OpenStandIn {
        fn drop(&mut self) {
            self.0.is_open.store(false, Ordering::SeqCst);
        }
    }

    impl Speaker {
        pub(crate) fn heard(&self) -> usize {
            let heard = self.heard.lock().unwrap();
            heard.iter().filter(|sample| **sample != 0.).count()
        }

        pub(crate) fn unplug(&self) {
            (self.lost)("unplugged".into());
        }

        pub(crate) fn is_open(&self) -> bool {
            self.is_open.load(Ordering::SeqCst)
        }
    }

    impl StandIn {
        pub(crate) fn without_speakers() -> Self {
            let computer = Self::default();
            (computer.0.has_no_speakers).store(true, Ordering::SeqCst);
            computer
        }

        fn play(&self, sound: &Sound) -> Player {
            self.play_at(sound, &Volume::default())
        }

        pub(crate) fn play_at(&self, sound: &Sound, volume: &Volume) -> Player {
            Player::with(sound.clone(), volume, self.clone(), QUICK)
        }

        /// Waits for the speakers with this number, counted from 0.
        pub(crate) fn speaker(&self, number: usize) -> Arc<Speaker> {
            wait_until("speakers", || {
                self.0.speakers.lock().unwrap().len() > number
            });
            self.0.speakers.lock().unwrap()[number].clone()
        }

        fn last_speaker(&self) -> Arc<Speaker> {
            self.0.speakers.lock().unwrap().last().unwrap().clone()
        }
    }

    pub(crate) fn wait_until(what: &str, check: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !check() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// A radio that plays something until it is switched off.
    fn music(sound: &Sound) {
        let sound = sound.clone();
        thread::spawn(move || {
            while !sound.is_over() {
                sound.push(&[8000; 320]);
            }
        });
    }

    #[test]
    fn it_plays_until_the_radio_is_switched_off() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        let player = computer.play(&sound);
        let speaker = computer.speaker(0);
        wait_until("the player", || player.status() == Status::Ready);
        music(&sound);
        wait_until("music", || speaker.heard() > 10_000);
        sound.end();
        wait_until("the end", || !speaker.is_open());
        // It faded out before the speakers were switched off.
        assert_eq!(speaker.heard.lock().unwrap().last(), Some(&0.));
    }

    #[test]
    fn it_plays_until_it_is_dropped() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        let player = computer.play(&sound);
        let speaker = computer.speaker(0);
        music(&sound);
        wait_until("music", || speaker.heard() > 1000);
        drop(player);
        wait_until("the end", || !speaker.is_open());
        assert_eq!(speaker.heard.lock().unwrap().last(), Some(&0.));
        assert!(!sound.is_over());
        sound.end();
    }

    #[test]
    fn it_waits_for_a_computer_to_get_speakers() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        computer.0.has_no_speakers.store(true, Ordering::SeqCst);
        let player = computer.play(&sound);
        wait_until("the player", || player.status() == Status::NoDevice);
        music(&sound);
        thread::sleep(Duration::from_millis(100));
        computer.0.has_no_speakers.store(false, Ordering::SeqCst);
        let speaker = computer.speaker(0);
        wait_until("the player", || player.status() == Status::Ready);
        wait_until("music", || speaker.heard() > 1000);
        sound.end();
    }

    #[test]
    fn it_starts_with_what_the_radio_plays_then() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        // Nobody listens yet, so most of this is lost.
        sound.push(&[16_000; 3200]);
        let _player = computer.play(&sound);
        let speaker = computer.speaker(0);
        music(&sound);
        wait_until("music", || speaker.heard() > 1000);
        let heard = speaker.heard.lock().unwrap();
        assert!(heard.iter().all(|sample| *sample < 0.3));
        sound.end();
    }

    #[test]
    fn it_goes_on_with_other_speakers() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        let player = computer.play(&sound);
        music(&sound);
        for number in 0..3 {
            let speaker = computer.speaker(number);
            wait_until("music", || speaker.heard() > 1000);
            // A computer can say it more than once.
            (speaker.lost)("unplugged".into());
            (speaker.lost)("unplugged".into());
            wait_until("the change", || !speaker.is_open());
        }
        let speaker = computer.speaker(3);
        wait_until("music", || speaker.heard() > 1000);
        assert_eq!(player.status(), Status::Ready);
        assert_eq!(computer.0.speakers.lock().unwrap().len(), 4);
        sound.end();
    }

    #[test]
    fn speakers_that_do_nothing_are_opened_again() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        computer.0.are_stuck.store(true, Ordering::SeqCst);
        let player = computer.play(&sound);
        music(&sound);
        wait_until("the problem", || player.status() != Status::Starting);
        // It says so all the time, not only between the tries.
        while computer.0.speakers.lock().unwrap().len() < 4 {
            assert!(matches!(player.status(), Status::Failed(_)));
            thread::sleep(Duration::from_millis(1));
        }
        computer.0.are_stuck.store(false, Ordering::SeqCst);
        wait_until("music", || computer.last_speaker().heard() > 1000);
        wait_until("the player", || player.status() == Status::Ready);
        sound.end();
    }

    #[test]
    fn a_damaged_sound_system_does_not_end_the_player() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        computer.0.has_damaged_setup.store(true, Ordering::SeqCst);
        let player = computer.play(&sound);
        wait_until("the problem", || {
            matches!(player.status(), Status::Failed(_))
        });
        computer.0.has_damaged_setup.store(false, Ordering::SeqCst);
        music(&sound);
        let speaker = computer.speaker(0);
        wait_until("music", || speaker.heard() > 1000);
        sound.end();
    }

    #[test]
    fn speakers_that_are_not_real_are_left_alone() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        computer.0.are_not_real.store(true, Ordering::SeqCst);
        let player = computer.play(&sound);
        let speaker = computer.speaker(0);
        wait_until("the player", || player.status() == Status::NoDevice);
        assert!(!speaker.is_open());
        computer.0.are_not_real.store(false, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(100));
        assert_eq!(computer.0.speakers.lock().unwrap().len(), 1);
        wait_until("the player", || player.status() == Status::Ready);
        sound.end();
    }

    #[test]
    fn nothing_is_heard_if_the_end_comes_while_speakers_open() {
        for by_player in [false, true] {
            let (sound, computer) = (Sound::new(), StandIn::default());
            computer.0.takes_long_to_open.store(true, Ordering::SeqCst);
            let player = computer.play(&sound);
            let speaker = computer.speaker(0);
            sound.push(&[8000; 1600]);
            match by_player {
                true => drop(player),
                false => sound.end(),
            }
            computer.0.takes_long_to_open.store(false, Ordering::SeqCst);
            wait_until("the end", || !speaker.is_open());
            assert_eq!(speaker.heard(), 0);
        }
    }

    #[test]
    fn a_short_sound_waits_for_speakers_that_open_slowly() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        computer.0.takes_long_to_open.store(true, Ordering::SeqCst);
        let _player = computer.play(&sound);
        let speaker = computer.speaker(0);
        let radio = thread::spawn({
            let sound = sound.clone();
            move || sound.push(&[8000; 3200])
        });
        thread::sleep(Duration::from_millis(700));
        computer.0.takes_long_to_open.store(false, Ordering::SeqCst);
        radio.join().unwrap();
        // Nothing of its 100 ms is missing.
        wait_until("the sound", || speaker.heard() >= 4790);
        sound.end();
    }

    #[test]
    fn speakers_rest_while_there_is_nothing_to_play() {
        let (sound, computer) = (Sound::new(), StandIn::default());
        let player = computer.play(&sound);
        let speaker = computer.speaker(0);
        for _ in 0..3 {
            wait_until("a rest", || !speaker.is_playing.load(Ordering::SeqCst));
            let heard = speaker.heard();
            let started = Instant::now();
            sound.push(&[8000; 1600]);
            wait_until("the sound", || speaker.heard() > heard + 2000);
            assert!(started.elapsed() < Duration::from_secs(1));
        }
        assert_eq!(player.status(), Status::Ready);
        drop(player);
        wait_until("the end", || !speaker.is_open());
    }
}
