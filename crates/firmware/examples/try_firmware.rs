// SPDX-License-Identifier: GPL-3.0-or-later

//! Tries the library on firmware files, or on a radio that is plugged in. It never
//! writes to a radio.
//!
//! - `check FILE...` says which radio each file is for.
//! - `find` says which radio is in DFU mode, or which one shows its UF2 drive.
//! - `read FOLDER` reads the radio's firmware and keeps it in the folder. Then it
//!   opens the copy again.
//! - `download BOARD FOLDER [RELEASE]` gets EdgeTX's firmware for a radio, such as
//!   `gx12`, from the newest release or from another one, such as `v2.12.6`. With
//!   `all` for `BOARD`, it gets that for all radios.

use std::ops::ControlFlow;

use tx_workshop_firmware::{
    Backups, ConnectedRadio, DownloadProgress, Error, Firmware, FirmwareFile, FirmwareStore,
    LINUX_RULE, Progress, Radio, Uf2Drive,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match words[..] {
        ["check", ref files @ ..] => {
            for file in files {
                println!("{file}: {}", check(file));
            }
        }
        ["find"] => {
            for drive in Uf2Drive::find() {
                let (board, version) = (drive.radio.board, drive.bootloader);
                println!(
                    "{}: UF2 drive of {board}, {version}",
                    drive.folder.display()
                );
            }
            match find()? {
                Some(_) => println!("Unplug it when you are done. Nothing was changed."),
                None => println!("Nothing is in DFU mode."),
            }
        }
        ["read", folder] => {
            let file;
            let radio = if let Some(drive) = Uf2Drive::find().first() {
                file = drive.read(&mut show)?;
                println!();
                drive.radio
            } else {
                let mut connected = find()?.ok_or("Nothing is in DFU mode.")?;
                file = connected.read(&mut show)?;
                println!();
                for timing in connected.timings() {
                    println!("{timing}");
                }
                connected.radio().ok_or(Error::UnknownRadio)?
            };
            let backup = Backups::new(folder).keep(radio, &file, jiff::Timestamp::now())?;
            println!("Saved as {}", backup.path.display());
            match backup.open() {
                Ok(firmware) => println!("{} {}", radio.board, firmware.version()),
                Err(error) => println!("TX Workshop couldn't write it back: {error}"),
            }
        }
        ["download", board, folder, ref tag @ ..] => {
            let store = FirmwareStore::new(folder);
            let releases = store.releases(&mut show_download)?;
            let release = match tag {
                [] => releases.recommended(),
                [tag, ..] => releases.all().iter().find(|release| release.tag == *tag),
            };
            let release = release.ok_or("There is no such release.")?;
            if board == "all" {
                let all = store.download_all(release, &mut show_download)?;
                println!();
                for stored in &all.stored {
                    let version = store.open(stored)?.version().to_owned();
                    println!("{} {version}, {} bytes", stored.board, stored.bytes);
                }
                let missing: Vec<_> = all.missing.iter().map(|radio| radio.board).collect();
                println!("Nothing for: {}", missing.join(", "));
                for (radio, why) in &all.wrong {
                    println!("{}: {why}", radio.board);
                }
                return Ok(());
            }
            let radio = Radio::for_board(board).ok_or("This radio isn't known.")?;
            let stored = store.download(release, radio, false, &mut show_download)?;
            println!();
            let version = store.open(&stored)?.version().to_owned();
            println!("{} {version}, {} bytes", stored.board, stored.bytes);
        }
        _ => println!("Use: check FILE..., find, read FOLDER, or download BOARD FOLDER"),
    }
    Ok(())
}

fn check(file: &str) -> String {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) => return error.to_string(),
    };
    let file = match FirmwareFile::open(bytes) {
        Ok(file) => file,
        Err(error) => return error.to_string(),
    };
    match Firmware::check(file) {
        Ok(firmware) => format!("{} {}", firmware.radio().board, firmware.version()),
        Err(error) => error.to_string(),
    }
}

fn find() -> Result<Option<ConnectedRadio>, Error> {
    let found = ConnectedRadio::find();
    if let Err(Error::NoPermission) = found {
        println!("Linux needs this in /etc/udev/rules.d/70-tx-workshop.rules:\n{LINUX_RULE}");
    }
    let found = found?;
    if let Some(radio) = &found {
        match (radio.name(), radio.radio()) {
            (Some(name), Some(_)) => println!("In DFU mode: {} {}", name.board, name.version),
            (Some(name), None) => println!("In DFU mode, with another processor: {name:?}"),
            _ => println!("In DFU mode, without the name of an EdgeTX radio"),
        }
    }
    Ok(found)
}

fn show_download(progress: DownloadProgress) -> ControlFlow<()> {
    print!("\rDownloading: {} bytes     ", progress.received);
    ControlFlow::Continue(())
}

fn show(progress: Progress) -> ControlFlow<()> {
    let Progress {
        stage, done, total, ..
    } = progress;
    print!("\r{stage:?}: {done} of {total}     ");
    ControlFlow::Continue(())
}
