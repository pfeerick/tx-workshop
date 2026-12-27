// SPDX-License-Identifier: GPL-3.0-or-later

//! Shows what the pack for a radio would change on a card, and with `write` at
//! the end puts it there. Downloads from EdgeTX's pages on GitHub.
//!
//!     cargo run -p tx-workshop-packs --example try_packs -- CARD BOARD FIRMWARE VOICE [write]
//!
//! For example, `/Volumes/T15 t15 2.12.3 en_gb-libby`. For VOICE, `list` shows
//! which there are, and `none` leaves the sounds as they are. The downloads and
//! the copies of replaced files are kept in `target/packs`.

use std::ops::ControlFlow;
use std::path::Path;
use std::time::Instant;

use tx_workshop_packs::{
    CardPath, Kind, PackStore, Plan, Progress, Result, Steps, card_version, folder_kind, has_voice,
    needs_recovery, recover,
};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (card, board, firmware, voice, write) = match arguments[..] {
        [card, board, firmware, voice] => (card, board, firmware, voice, false),
        [card, board, firmware, voice, "write"] => (card, board, firmware, voice, true),
        _ => return eprintln!("see the start of this file for what to write"),
    };
    if let Err(error) = run(Path::new(card), board, firmware, voice, write) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run(card: &Path, board: &str, firmware: &str, voice: &str, write: bool) -> Result<()> {
    let store = PackStore::new("target/packs");
    let backups = Path::new("target/packs/backups");
    println!("{} looks like: {:?}", card.display(), folder_kind(card)?);
    println!("It says it has version {:?}", card_version(card));
    if needs_recovery(card) && !write {
        println!("An earlier change was interrupted. Add `write` to finish it.");
        return Ok(());
    }
    if needs_recovery(card) {
        println!(
            "An earlier change was interrupted: {:?}",
            recover(card, backups)?
        );
    }

    let mut packs = Vec::new();
    for kind in [Kind::Card, Kind::Voice] {
        if kind == Kind::Voice && voice == "none" {
            continue;
        }
        let releases = store.releases(kind, &mut downloading)?;
        let tags: Vec<_> = releases.all().iter().map(|release| &release.tag).collect();
        println!("{} has {tags:?}", kind.page());
        let Some(release) = releases.fitting(Some(firmware)) else {
            continue;
        };
        let offer = match kind {
            Kind::Card => store.card(release, board, &mut downloading)?,
            Kind::Voice => {
                let voices = store.voices(release, &mut downloading)?;
                match voices.iter().find(|other| other.offer.name == voice) {
                    Some(voice) => voice.offer.clone(),
                    None => {
                        for voice in voices {
                            let about = voice.description.unwrap_or_default();
                            println!("  {:24} {}, {about}", voice.offer.name, voice.language_name);
                        }
                        return Ok(());
                    }
                }
            }
        };
        let pack = store.download(&offer, &mut downloading)?;
        let published = pack.published().map(|time| time.to_string());
        println!("{} {}, published {published:?}", pack.name, pack.release);
        packs.push(store.open(&pack)?);
    }

    let started = Instant::now();
    let plan = Plan::new(card, packs, &store.known(), &mut |_| {
        ControlFlow::Continue(())
    })?;
    println!("Compared in {:?}", started.elapsed());
    let show = |title: &str, paths: Vec<&CardPath>| {
        println!("{title}: {}", paths.len());
        for path in paths.iter().take(10) {
            println!("  {path}");
        }
    };
    println!("Already there: {}", plan.unchanged);
    show("New", plan.added.iter().map(|file| &file.path).collect());
    show(
        "Newer",
        plan.replaced.iter().map(|file| &file.path).collect(),
    );
    let decisions = plan.decisions.iter().map(|decision| &decision.file.path);
    show("Changed by you, kept", decisions.collect());
    show(
        "Left over from another pack, kept",
        plan.leftovers.iter().map(|file| &file.path).collect(),
    );
    let (needed, free) = plan.space()?;
    println!("Needs {needed} of {free} free bytes");
    if write {
        let started = Instant::now();
        println!("{:?}", plan.write(backups, &mut writing)?);
        println!("Written in {:?}", started.elapsed());
    }
    let languages = tx_workshop_packs::LANGUAGES
        .iter()
        .map(|(language, _)| *language);
    let spoken: Vec<_> = languages
        .filter(|language| has_voice(card, language))
        .collect();
    println!("The card has voices for {spoken:?}");
    Ok(())
}

fn downloading(progress: Progress) -> ControlFlow<()> {
    eprint!(
        "\r{} bytes of {:?}      ",
        progress.received, progress.expected
    );
    ControlFlow::Continue(())
}

fn writing(steps: Steps) -> ControlFlow<()> {
    eprint!("\r{} of {} bytes      ", steps.done, steps.total);
    ControlFlow::Continue(())
}
