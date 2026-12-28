// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads the `.wav` files that a radio plays. What it takes and what it doesn't
//! was found by having simulated radios play files of every form.

use std::error::Error;
use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek};
use std::path::Path;

use tx_workshop_simulator::Sound;

use crate::resample::Resampler;

/// How many samples of the radio to give at once: 50 ms.
const BLOCK: usize = 1600;

/// Why a radio can't play a file. As text, it is one or two sentences for a
/// person.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TrackProblem {
    /// Such as after the card was taken out, and why.
    Unreadable(String),
    /// It isn't a `.wav` file, or its parts are in an order that the radio
    /// doesn't understand.
    NotUnderstood,
    /// Its sound is compressed or stored in some other way than as plain numbers.
    NotPlain,
    WrongForm {
        channels: u16,
        bits: u16,
        /// Samples in a second.
        rate: u32,
    },
    Empty,
}

impl fmt::Display for TrackProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrackProblem::Unreadable(reason) => write!(f, "The file can't be read: {reason}"),
            TrackProblem::NotUnderstood => {
                "The radio doesn't understand this file. Save it as a plain .wav file without \
                 any extra information."
                    .fmt(f)
            }
            TrackProblem::NotPlain => {
                "The radio can't play this kind of .wav file. Save it as mono PCM with 16 bits."
                    .fmt(f)
            }
            TrackProblem::WrongForm {
                channels,
                bits,
                rate,
            } => {
                let channels = match channels {
                    1 => "mono".to_owned(),
                    2 => "stereo".to_owned(),
                    count => format!("sound with {count} channels"),
                };
                let rate = f64::from(*rate) / 1000.;
                write!(
                    f,
                    "The radio plays mono with 16 bits at 8, 16 or 32 kHz. This file is \
                     {channels} with {bits} bits at {rate} kHz."
                )
            }
            TrackProblem::Empty => "This file has no sound in it.".fmt(f),
        }
    }
}

impl Error for TrackProblem {}

impl From<io::Error> for TrackProblem {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::UnexpectedEof => TrackProblem::NotUnderstood,
            _ => TrackProblem::Unreadable(error.to_string()),
        }
    }
}

/// A track that the radio can play.
pub(crate) struct Track {
    /// At the next sample.
    samples: io::Take<BufReader<File>>,
    /// `None` if the file has as many samples in a second as the radio.
    resampler: Option<Resampler>,
    /// How many more samples it has to get after the end, so that the last ones
    /// come out of it.
    rest: usize,
}

impl Track {
    pub fn open(path: &Path) -> Result<Track, TrackProblem> {
        let mut file = BufReader::with_capacity(64 * 1024, File::open(path)?);
        let [riff, _, wave] = read_words(&mut file)?;
        let [format, length] = read_words(&mut file)?;
        // The radio wants the format first.
        if [riff, wave, format] != [*b"RIFF", *b"WAVE", *b"fmt "] {
            return Err(TrackProblem::NotUnderstood);
        }
        let length = u32::from_le_bytes(length);
        let [kinds, rate, _, sizes] = read_words(&mut file)?;
        let rest = length.checked_sub(16).ok_or(TrackProblem::NotUnderstood)?;
        file.seek_relative(rest.into())?;
        let length = loop {
            let [name, length] = read_words(&mut file)?;
            let length = u32::from_le_bytes(length);
            if name == *b"data" {
                break length;
            }
            // A part with an odd length should have one more byte after it. The
            // radio doesn't know that.
            file.seek_relative(length.into())?;
        };
        let rate = u32::from_le_bytes(rate);
        let [kind, channels] = halves(kinds);
        let [_, bits] = halves(sizes);
        if kind != 1 {
            return Err(TrackProblem::NotPlain);
        }
        if channels != 1 || bits != 16 || ![8_000, 16_000, 32_000].contains(&rate) {
            return Err(TrackProblem::WrongForm {
                channels,
                bits,
                rate,
            });
        }
        // Programs that write a file bit by bit can leave a wrong length in it.
        let start = file.stream_position()?;
        let end = file.get_ref().metadata()?.len();
        if length < 2 || end < start + 2 {
            return Err(TrackProblem::Empty);
        }
        let resampler = (rate != Sound::RATE).then(|| Resampler::new(rate, Sound::RATE));
        Ok(Track {
            samples: file.take(length.into()),
            rest: resampler.as_ref().map_or(0, Resampler::reach),
            resampler,
        })
    }

    /// The next samples, as many in a second as the radio plays. There are none
    /// after the end.
    pub fn next(&mut self) -> io::Result<Vec<i16>> {
        let mut block = Vec::with_capacity(BLOCK);
        let Some(resampler) = &mut self.resampler else {
            while block.len() < BLOCK
                && let Some(sample) = read_sample(&mut self.samples)?
            {
                block.push(sample);
            }
            return Ok(block);
        };
        let mut failure = None;
        while block.len() < BLOCK && self.rest > 0 {
            let mut has_ended = false;
            let sample = resampler.next(|| match read_sample(&mut self.samples) {
                Ok(Some(sample)) => sample.into(),
                Ok(None) => {
                    has_ended = true;
                    0.
                }
                Err(error) => {
                    failure = Some(error);
                    0.
                }
            });
            if let Some(error) = failure {
                return Err(error);
            }
            self.rest -= usize::from(has_ended);
            block.push(sample.round() as i16);
        }
        Ok(block)
    }
}

fn read_words<const COUNT: usize>(file: &mut impl Read) -> io::Result<[[u8; 4]; COUNT]> {
    let mut words = [[0; 4]; COUNT];
    for word in &mut words {
        file.read_exact(word)?;
    }
    Ok(words)
}

fn halves([a, b, c, d]: [u8; 4]) -> [u16; 2] {
    [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])]
}

/// `None` at the end, also if that is in the middle of a sample.
fn read_sample(file: &mut impl Read) -> io::Result<Option<i16>> {
    let mut sample = [0; 2];
    match file.read_exact(&mut sample) {
        Ok(()) => Ok(Some(i16::from_le_bytes(sample))),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::f32::consts::TAU;
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    /// A part of a `.wav` file, without the byte that belongs after an odd length.
    fn part(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let length = content.len() as u32;
        [&name[..], &length.to_le_bytes(), content].concat()
    }

    fn format(kind: u16, channels: u16, bits: u16, rate: u32) -> Vec<u8> {
        let frame = channels * bits / 8;
        let numbers = [
            &kind.to_le_bytes()[..],
            &channels.to_le_bytes(),
            &rate.to_le_bytes(),
            &(rate * u32::from(frame)).to_le_bytes(),
            &frame.to_le_bytes(),
            &bits.to_le_bytes(),
        ];
        part(b"fmt ", &numbers.concat())
    }

    fn sound(samples: &[i16]) -> Vec<u8> {
        let bytes = samples.iter().flat_map(|sample| sample.to_le_bytes());
        part(b"data", &bytes.collect::<Vec<_>>())
    }

    /// Writes a `.wav` file with these parts into a folder.
    fn file(folder: &TempDir, parts: &[Vec<u8>]) -> std::path::PathBuf {
        let content = [&b"WAVE"[..], &parts.concat()].concat();
        let path = folder.path().join("a.wav");
        fs::write(&path, part(b"RIFF", &content)).unwrap();
        path
    }

    /// Writes one that a radio can play.
    pub(crate) fn good_file(folder: &TempDir, samples: &[i16]) -> std::path::PathBuf {
        file(folder, &[format(1, 1, 16, 32_000), sound(samples)])
    }

    fn read(parts: &[Vec<u8>]) -> Result<Vec<i16>, TrackProblem> {
        let folder = tempfile::tempdir().unwrap();
        let mut track = Track::open(&file(&folder, parts))?;
        let mut samples = Vec::new();
        loop {
            let block = track.next().unwrap();
            if block.is_empty() {
                // It stays at the end.
                assert_eq!(track.next().unwrap(), []);
                return Ok(samples);
            }
            samples.extend(block);
        }
    }

    #[test]
    fn it_reads_every_sample() {
        let samples: Vec<i16> = (0..5000).map(|n| (n * 13) as i16).collect();
        let plain = || format(1, 1, 16, 32_000);
        assert_eq!(read(&[plain(), sound(&samples)]), Ok(samples.clone()));
        // With other information around it.
        let extra = |length| part(b"LIST", &vec![b'd'; length]);
        let all = [plain(), extra(10), extra(4044), sound(&samples), extra(8)];
        assert_eq!(read(&all), Ok(samples.clone()));
        let long_format = part(b"fmt ", &[&plain()[8..], &[0, 0]].concat());
        assert_eq!(read(&[long_format, sound(&samples)]), Ok(samples.clone()));
        // With a wrong length, and half of a sample at the end.
        let mut cut = sound(&samples);
        cut[4..8].fill(0xFF);
        cut.push(7);
        assert_eq!(read(&[plain(), cut]), Ok(samples.clone()));
        let mut short = sound(&samples);
        short[4..8].copy_from_slice(&200u32.to_le_bytes());
        assert_eq!(read(&[plain(), short]), Ok(samples[..100].to_vec()));
    }

    #[test]
    fn slower_tracks_keep_their_pitch_and_length() {
        for rate in [8_000, 16_000] {
            let wave = |rate: u32| {
                let samples = (0..rate).map(move |n| (n as f32 / rate as f32 * 440. * TAU).sin());
                samples.map(|sample| (sample * 20_000.) as i16)
            };
            let samples: Vec<i16> = wave(rate).collect();
            let made = read(&[format(1, 1, 16, rate), sound(&samples)]).unwrap();
            // It comes a little later, so there is more after the end.
            assert!((32_000..32_200).contains(&made.len()), "{}", made.len());
            let expected: Vec<i16> = wave(32_000).collect();
            let differs = |late: usize| {
                let pairs = made[late..].iter().zip(&expected).skip(2000).take(20_000);
                pairs.map(|(made, expected)| made.abs_diff(*expected)).max()
            };
            let least = (0..400).filter_map(differs).min().unwrap();
            assert!(least < 400, "{rate}: {least}");
        }
    }

    /// Simulated radios play none of these, or something else (2026-12-28).
    #[test]
    fn it_refuses_what_the_radio_does_not_play() {
        let samples = || sound(&[1000; 100]);
        let good = || format(1, 1, 16, 32_000);
        for (channels, bits, rate, text) in [
            (2, 16, 32_000, "stereo with 16 bits at 32 kHz"),
            (1, 8, 16_000, "mono with 8 bits at 16 kHz"),
            (1, 24, 32_000, "mono with 24 bits at 32 kHz"),
            (1, 16, 44_100, "mono with 16 bits at 44.1 kHz"),
            (
                6,
                16,
                48_000,
                "sound with 6 channels with 16 bits at 48 kHz",
            ),
        ] {
            let problem = read(&[format(1, channels, bits, rate), samples()]).unwrap_err();
            assert!(problem.to_string().contains(text), "{problem}");
        }
        for kind in [3, 6, 7, 0xFFFE] {
            let problem = read(&[format(kind, 1, 16, 32_000), samples()]);
            assert_eq!(problem, Err(TrackProblem::NotPlain));
        }
        let odd = [part(b"LIST", b"abcde"), vec![0]].concat();
        for parts in [
            vec![],
            vec![good()],
            vec![samples()],
            vec![samples(), good()],
            vec![part(b"LIST", b"abcd"), good(), samples()],
            vec![good(), odd, samples()],
            vec![part(b"fmt ", &good()[8..20]), samples()],
        ] {
            assert_eq!(read(&parts), Err(TrackProblem::NotUnderstood));
        }
        for sound in [sound(&[]), part(b"data", &[1])] {
            assert_eq!(read(&[good(), sound]), Err(TrackProblem::Empty));
        }
        let folder = tempfile::tempdir().unwrap();
        for (name, content) in [
            ("empty", &b""[..]),
            ("other", b"RIFX, and more than a header"),
        ] {
            let path = folder.path().join(name);
            fs::write(&path, content).unwrap();
            let problem = Track::open(&path).err();
            assert_eq!(problem, Some(TrackProblem::NotUnderstood), "{name}");
        }
        for path in [folder.path().join("missing"), folder.path().to_owned()] {
            let problem = Track::open(&path).err();
            assert!(matches!(problem, Some(TrackProblem::Unreadable(_))));
        }
    }
}
