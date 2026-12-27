// SPDX-License-Identifier: GPL-3.0-or-later

//! Starts a simulator module without a window, to check that it works here:
//!
//!     cargo run --release --example try_module -- MODULE.wasm [CARD FOLDER]
//!
//! It works on a temporary copy of the card, moves the sticks, and saves the
//! screen as screen.ppm in the current folder.

use std::error::Error;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use tx_workshop_simulator::{
    Analog, Controls, Event, Firmware, Simulator, StartOptions, WorkingCard,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1);
    let module = arguments.next().ok_or("give the module's file")?;
    let card = match arguments.next() {
        Some(folder) => WorkingCard::copy_of(Path::new(&folder))?,
        None => WorkingCard::empty()?,
    };

    let started = Instant::now();
    let firmware = Firmware::load_file(Path::new(&module), None)?;
    println!("compiled in {:.1?}", started.elapsed());

    let started = Instant::now();
    let options = StartOptions {
        card: card.path().to_owned(),
        startup_warnings: false,
        utc_offset_seconds: 0,
        controls: Controls::default(),
    };
    let (radio, events) = Simulator::start(&firmware, options)?;
    println!("started in {:.1?}", started.elapsed());

    for (input, position) in [
        (Analog::LeftStickAcross, 1024),
        (Analog::LeftStickUp, 512),
        (Analog::RightStickUp, -512),
        (Analog::RightStickAcross, -1024),
    ] {
        radio.set_analog(input, position);
    }
    std::thread::sleep(Duration::from_secs(5));
    println!("channels: {:?}", radio.channels());
    if let Some(screen) = radio.screen() {
        println!("screen: {} by {}", screen.width, screen.height);
        if let Some(rgba) = screen.to_rgba() {
            let mut picture = format!("P6 {} {} 255\n", screen.width, screen.height).into_bytes();
            picture.extend(rgba.chunks(4).flat_map(|dot| &dot[..3]));
            std::fs::File::create("screen.ppm")?.write_all(&picture)?;
        }
    }
    let started = Instant::now();
    let result = radio.stop();
    println!("stopped in {:.1?}", started.elapsed());
    for event in events {
        match event {
            Event::Trace(text) => println!("radio: {}", text.trim_end()),
            Event::Crashed(reason) => println!("crashed: {reason}"),
            Event::Screen | Event::Audio(_) => {}
        }
    }
    Ok(result?)
}
