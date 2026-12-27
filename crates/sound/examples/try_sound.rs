// SPDX-License-Identifier: GPL-3.0-or-later

//! Plays three seconds of a tone and then ten short beeps, the way a radio
//! would, to check the sound on this computer:
//!
//!     cargo run -p tx-workshop-sound --example try_sound
//!
//! Listen for gaps and clicks. Unplug something while it plays, to see whether
//! the sound moves to other speakers. While it isn't heard, it says why.

use std::f32::consts::TAU;
use std::thread::sleep;
use std::time::Duration;

use tx_workshop_simulator::Sound;
use tx_workshop_sound::{Player, Status, Volume};

fn main() {
    let sound = Sound::new();
    let player = Player::start(sound.clone(), &Volume::default());
    while player.status() == Status::Starting {
        sleep(Duration::from_millis(10));
    }
    play(&sound, 440., 3.);
    for _ in 0..10 {
        println!("{:?}", player.status());
        sleep(Duration::from_millis(400));
        play(&sound, 1000., 0.06);
    }
    // What is ready still has to be played.
    sleep(Duration::from_millis(300));
    println!("{:?}", player.status());
}

fn play(sound: &Sound, hertz: f32, seconds: f32) {
    let rate = Sound::RATE as f32;
    let samples: Vec<i16> = (0..(seconds * rate) as u32)
        .map(|n| ((n as f32 / rate * hertz * TAU).sin() * 4000.) as i16)
        .collect();
    sound.push(&samples);
}
