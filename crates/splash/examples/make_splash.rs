// SPDX-License-Identifier: GPL-3.0-or-later

//! Makes a start-up picture from a PNG, BMP or JPEG file, to see how it looks:
//!
//!     cargo run -p tx-workshop-splash --example make_splash -- PICTURE BOARD NEW.png
//!
//! For BOARD, use a radio without colour, such as `gx12`. It makes the picture
//! that the app suggests, and says how.

use std::error::Error;
use std::path::Path;
use std::time::Instant;

use tx_workshop_model::RadioType;
use tx_workshop_splash::{Format, Original, Picture};

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [file, board, new] = &arguments[..] else {
        return Err("see the start of this file for what to write".into());
    };
    let radio = RadioType::for_board(board).ok_or("there is no such radio")?;
    let format = Format::of(radio).ok_or("this radio has a colour screen")?;
    let file = tx_workshop_report::Picture::open(Path::new(file))?;
    let (width, height, rgba) = (file.width(), file.height(), file.rgba());
    let picture = match Picture::from_rgba(format, width, height, rgba) {
        Some(picture) => {
            println!("It already is one, so it stays the same.");
            picture
        }
        None => {
            let original = Original::new(width, height, rgba).ok_or("the picture is empty")?;
            let conversion = original.suggestion(format);
            println!("{conversion:?}");
            let started = Instant::now();
            let picture = original.convert(format, conversion);
            println!("converted in {:.1?}", started.elapsed());
            picture
        }
    };
    std::fs::write(new, picture.to_png())?;
    Ok(())
}
