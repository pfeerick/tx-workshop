// SPDX-License-Identifier: GPL-3.0-or-later

//! Plays a `.wav` file, or all of the radio's own sounds after each other, as
//! the preview in the app does:
//!
//!     cargo run -p tx-workshop-sound --example try_preview -- track.wav
//!     cargo run -p tx-workshop-sound --example try_preview

use std::thread::sleep;
use std::time::Duration;

use tx_workshop_model::{RadioSettings, Sound};
use tx_workshop_sound::{Preview, Volume};

fn main() {
    let volume = Volume::default();
    if let Some(file) = std::env::args_os().nth(1) {
        return wait(&Preview::track(file.into(), &volume));
    }
    // Those of a radio that nobody has changed.
    let settings = RadioSettings::from_bytes(b"");
    for sound in Sound::ALL {
        println!("{sound:?}");
        wait(&Preview::tones(settings.tones(*sound), &volume));
        sleep(Duration::from_millis(500));
    }
}

fn wait(preview: &Preview) {
    while !preview.status().is_over() {
        sleep(Duration::from_millis(10));
    }
    println!("{:?}", preview.status());
}
