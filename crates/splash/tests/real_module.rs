// SPDX-License-Identifier: GPL-3.0-or-later

//! Puts a picture in a copy of a real simulator module and looks at what the
//! radio shows. The module has the picture in the same form as the firmware.
//!
//! Modules aren't part of this repository. To run this, set
//! `TX_WORKSHOP_MODULE` to the full path of the module of a radio without
//! colour:
//!
//!     cargo test --release -p tx-workshop-splash --test real_module -- --ignored

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use tx_workshop_firmware::FirmwareFile;
use tx_workshop_model::RadioType;
use tx_workshop_simulator::{Controls, Firmware, Simulator, StartOptions, WorkingCard};
use tx_workshop_splash::{Editor, Format, Picture, Shape, Tool, read_picture, write_picture};

/// What the radio shows until it warns about its sticks.
fn first_picture(module: &Path, format: Format) -> Picture {
    let card = WorkingCard::empty().unwrap();
    let options = StartOptions {
        card: card.path().to_owned(),
        startup_warnings: true,
        utc_offset_seconds: 0,
        controls: Controls::new(6, 10),
    };
    let firmware = Firmware::load_file(module, None).unwrap();
    let (radio, _events) = Simulator::start(&firmware, options).unwrap();
    let blank = Picture::new(format);
    let started = Instant::now();
    loop {
        if let Some(screen) = radio.screen() {
            let rgba = screen.to_rgba().unwrap();
            let picture = Picture::from_rgba(format, screen.width, screen.height, &rgba);
            if let Some(picture) = picture.filter(|picture| *picture != blank) {
                radio.stop().unwrap();
                return picture;
            }
        }
        assert!(started.elapsed() < Duration::from_secs(3), "no picture");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "needs a real module, see the top of this file"]
fn the_radio_shows_the_new_picture() {
    let module = std::env::var_os("TX_WORKSHOP_MODULE").expect("set TX_WORKSHOP_MODULE");
    let mut file = FirmwareFile::open(fs::read(&module).unwrap()).unwrap();
    let formats = ["gx12", "x9e"].map(|board| RadioType::for_board(board).and_then(Format::of));
    let (format, own) = (formats.into_iter().flatten())
        .find_map(|format| Some((format, read_picture(&file, format).ok()?)))
        .expect("this module has no start-up picture that can be changed");
    assert_eq!(first_picture(Path::new(&module), format), own);

    let mut editor = Editor::new(own);
    editor.change(Picture::invert);
    for shade in 0..=format.black {
        let tool = Tool {
            shape: Shape::Box,
            shade,
            width: 1,
        };
        let left = 7 * i32::from(shade);
        editor.press(tool, left, 50);
        editor.drag(left + 6, 63);
        editor.release();
    }
    write_picture(&mut file, editor.picture()).unwrap();
    let folder = WorkingCard::empty().unwrap();
    let changed = folder.path().join("changed.wasm");
    fs::write(&changed, file.to_bytes()).unwrap();
    assert_eq!(first_picture(&changed, format), *editor.picture());
}
