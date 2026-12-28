// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tx_workshop_model::Tone;
use tx_workshop_simulator::Sound;

use crate::player::{Player, Status};
use crate::tones;
use crate::track::{Track, TrackProblem};
use crate::volume::Volume;

/// What goes to the player at once: 50 ms.
const BLOCK: usize = 1600;
/// Played after the end, so that everything before it reaches the speakers.
const SILENCE: [i16; 640] = [0; 640];
/// How often to look whether something has changed.
const LOOK: Duration = Duration::from_millis(5);
/// How long speakers that don't work get to start working.
const PATIENCE: Duration = Duration::from_secs(2);
/// The same for speakers that take long to open. Wireless ones need a few
/// seconds.
const LONG_PATIENCE: Duration = Duration::from_secs(10);
/// The speakers may take this long to play the last thing they were given.
const LAST_SOUND: Duration = Duration::from_millis(100);

/// How a [`Preview`] is doing. The last three stay as they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewStatus {
    /// The file and the speakers are being opened, which takes a moment.
    Starting,
    Playing,
    Finished,
    /// The radio can't play the file, so it isn't played here either.
    BadTrack(TrackProblem),
    /// The computer can't play anything. It is [`Status::NoDevice`] or
    /// [`Status::Failed`].
    NoSpeakers(Status),
}

impl PreviewStatus {
    pub fn is_over(&self) -> bool {
        !matches!(self, PreviewStatus::Starting | PreviewStatus::Playing)
    }
}

/// Plays a track or one of the radio's own sounds once, without a radio. It ends
/// when it is dropped.
///
/// It is as loud as the [`Volume`] says, but also plays while that is muted,
/// because a person asked for it. The volume settings of the radio don't matter.
pub struct Preview {
    sound: Sound,
    status: Arc<Mutex<PreviewStatus>>,
}

impl Preview {
    /// Plays the file that [`Card::find_file`](tx_workshop_model::Card::find_file)
    /// found. It stays open until the end.
    pub fn track(file: PathBuf, volume: &Volume) -> Preview {
        Preview::start(Source::Track(file), volume, Player::start)
    }

    /// Plays what [`RadioSettings::tones`](tx_workshop_model::RadioSettings::tones)
    /// gives.
    pub fn tones(tones: Vec<Tone>, volume: &Volume) -> Preview {
        Preview::start(Source::Tones(tones), volume, Player::start)
    }

    fn start(
        source: Source,
        volume: &Volume,
        play: impl FnOnce(Sound, &Volume) -> Player + Send + 'static,
    ) -> Preview {
        let sound = Sound::new();
        let status = Arc::new(Mutex::new(PreviewStatus::Starting));
        let volume = volume.without_mute();
        // Files on a card and speakers can both take a while.
        let thread = thread::Builder::new().name("preview".into()).spawn({
            let (sound, status) = (sound.clone(), status.clone());
            move || {
                let start = || play(sound.clone(), &volume);
                let end = source
                    .play(&sound, start, &|| {
                        *status.lock().unwrap() = PreviewStatus::Playing;
                    })
                    .err();
                *status.lock().unwrap() = end.unwrap_or(PreviewStatus::Finished);
                sound.end();
            }
        });
        if let Err(error) = thread {
            let reason = Status::Failed(error.to_string());
            *status.lock().unwrap() = PreviewStatus::NoSpeakers(reason);
        }
        Preview { sound, status }
    }

    pub fn status(&self) -> PreviewStatus {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.sound.end();
    }
}

enum Source {
    Track(PathBuf),
    Tones(Vec<Tone>),
}

impl Source {
    /// Returns after the end. `on_start` is called when the speakers are ready.
    fn play(
        self,
        sound: &Sound,
        start: impl FnOnce() -> Player,
        on_start: &dyn Fn(),
    ) -> Result<(), PreviewStatus> {
        let mut blocks = self.open().map_err(PreviewStatus::BadTrack)?;
        let player = start();
        wait_for_speakers(&player, sound)?;
        on_start();
        while let Some(block) = blocks.next().map_err(PreviewStatus::BadTrack)? {
            wait_for_speakers(&player, sound)?;
            sound.push(&block);
            if sound.is_over() {
                return Ok(());
            }
        }
        sound.push(&SILENCE);
        while sound.waiting() > 0 && !sound.is_over() {
            wait_for_speakers(&player, sound)?;
            thread::sleep(LOOK);
        }
        thread::sleep(LAST_SOUND);
        Ok(())
    }

    fn open(self) -> Result<Blocks, TrackProblem> {
        Ok(match self {
            Source::Track(file) => Blocks::Track(Box::new(Track::open(&file)?)),
            Source::Tones(tones) => Blocks::Ready(tones::samples(&tones).into_iter()),
        })
    }
}

enum Blocks {
    Track(Box<Track>),
    Ready(std::vec::IntoIter<i16>),
}

impl Blocks {
    fn next(&mut self) -> Result<Option<Vec<i16>>, TrackProblem> {
        let block = match self {
            Blocks::Track(track) => track.next()?,
            Blocks::Ready(samples) => samples.take(BLOCK).collect(),
        };
        Ok((!block.is_empty()).then_some(block))
    }
}

/// Without this, a short sound would be over before the speakers are on.
fn wait_for_speakers(player: &Player, sound: &Sound) -> Result<(), PreviewStatus> {
    let started = Instant::now();
    while !sound.is_over() {
        match player.status() {
            Status::Ready => break,
            Status::Starting if started.elapsed() < LONG_PATIENCE => {}
            Status::Starting => {
                let reason = "They take too long to start.".into();
                return Err(PreviewStatus::NoSpeakers(Status::Failed(reason)));
            }
            Status::Failed(_) if started.elapsed() < PATIENCE => {}
            status => return Err(PreviewStatus::NoSpeakers(status)),
        }
        thread::sleep(LOOK);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::player::tests::{StandIn, wait_until};
    use crate::track::tests::good_file;

    fn play(computer: &StandIn, source: Source, volume: &Volume) -> Preview {
        let computer = computer.clone();
        Preview::start(source, volume, move |sound, volume| {
            computer.play_at(&sound, volume)
        })
    }

    fn beep(milliseconds: u32) -> Source {
        Source::Tones(vec![Tone {
            hertz: 1000,
            rise: 0,
            milliseconds,
            pause: 20,
        }])
    }

    #[test]
    fn a_short_beep_is_heard_in_full_and_ends() {
        let (computer, volume) = (StandIn::default(), Volume::default());
        // The person asked for this one.
        volume.set_muted(true);
        let preview = play(&computer, beep(60), &volume);
        assert!(!preview.status().is_over());
        wait_until("the end", || preview.status() == PreviewStatus::Finished);
        let speaker = computer.speaker(0);
        wait_until("the speakers", || !speaker.is_open());
        // 60 ms, and what the speakers' own filter adds at both ends.
        let heard = speaker.heard();
        assert!((2_800..=3_000).contains(&heard), "{heard}");
        let heard = speaker.heard.lock().unwrap();
        let loudest = heard.iter().copied().fold(0., f32::max);
        assert!((0.29..0.32).contains(&loudest), "{loudest}");
    }

    #[test]
    fn a_track_plays_to_its_end() {
        let folder = tempfile::tempdir().unwrap();
        let file = good_file(&folder, &[8000; 16_000]);
        let computer = StandIn::default();
        let preview = play(&computer, Source::Track(file), &Volume::default());
        wait_until("music", || preview.status() == PreviewStatus::Playing);
        wait_until("the end", || preview.status().is_over());
        assert_eq!(preview.status(), PreviewStatus::Finished);
        // Half a second.
        let heard = computer.speaker(0).heard();
        assert!((23_900..=24_400).contains(&heard), "{heard}");
    }

    #[test]
    fn it_ends_at_once_when_it_is_dropped() {
        let folder = tempfile::tempdir().unwrap();
        let file = good_file(&folder, &[8000; 320_000]);
        let computer = StandIn::default();
        let preview = play(&computer, Source::Track(file.clone()), &Volume::default());
        let speaker = computer.speaker(0);
        wait_until("music", || speaker.heard() > 1000);
        let started = Instant::now();
        drop(preview);
        wait_until("the end", || !speaker.is_open());
        assert!(started.elapsed() < Duration::from_secs(2));
        // Nothing keeps the card busy. Windows refuses this while a file is open.
        wait_until("the file", || fs::remove_file(&file).is_ok());
    }

    #[test]
    fn it_says_why_there_is_nothing_to_hear() {
        let volume = Volume::default();
        let computer = StandIn::without_speakers();
        let preview = play(&computer, beep(60), &volume);
        wait_until("the end", || preview.status().is_over());
        let expected = PreviewStatus::NoSpeakers(Status::NoDevice);
        assert_eq!(preview.status(), expected);

        let folder = tempfile::tempdir().unwrap();
        for (content, expected) in [
            (None, "The file can't be read: "),
            (Some("not a track"), "The radio doesn't understand"),
        ] {
            let file = folder.path().join("a.wav");
            if let Some(content) = content {
                fs::write(&file, content).unwrap();
            }
            let preview = Preview::track(file, &volume);
            wait_until("the end", || preview.status().is_over());
            let PreviewStatus::BadTrack(problem) = preview.status() else {
                panic!("{:?}", preview.status());
            };
            assert!(problem.to_string().starts_with(expected), "{problem}");
        }
    }

    #[test]
    fn it_goes_on_with_other_speakers() {
        let folder = tempfile::tempdir().unwrap();
        let file = good_file(&folder, &[8000; 32_000]);
        let computer = StandIn::default();
        let preview = play(&computer, Source::Track(file), &Volume::default());
        let speaker = computer.speaker(0);
        wait_until("music", || speaker.heard() > 5000);
        speaker.unplug();
        let speaker = computer.speaker(1);
        wait_until("the end", || preview.status().is_over());
        assert_eq!(preview.status(), PreviewStatus::Finished);
        assert!(speaker.heard() > 5000);
    }
}
