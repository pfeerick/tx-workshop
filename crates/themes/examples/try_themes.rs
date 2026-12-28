// SPDX-License-Identifier: GPL-3.0-or-later

//! Lists the themes in EdgeTX's collection. With the name of one, it also shows
//! what that would change on a card, and with `write` at the end puts it there.
//! Downloads from EdgeTX's page on GitHub.
//!
//!     cargo run -p tx-workshop-themes --example try_themes -- [CARD NAME [write]]
//!
//! For example, `/Volumes/T15 "Dark Theme"`. The downloads and the copies of
//! replaced files are kept in `target/themes`.

use std::io::Write;
use std::ops::ControlFlow;
use std::path::Path;
use std::time::Instant;

use tx_workshop_model::{Card, Colour};
use tx_workshop_themes::{
    PAGE, Plan, Progress, Result, Steps, ThemeStore, needs_recovery, recover,
};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (wanted, write) = match arguments[..] {
        [] => (None, false),
        [card, name] => (Some((card, name)), false),
        [card, name, "write"] => (Some((card, name)), true),
        _ => return eprintln!("see the start of this file for what to write"),
    };
    if let Err(error) = run(wanted, write) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run(wanted: Option<(&str, &str)>, write: bool) -> Result<()> {
    let store = ThemeStore::new("target/themes");
    let start = Instant::now();
    let gallery = store.gallery(&mut downloading)?;
    println!(
        "{PAGE} has {} themes, published {:?}. This took {:.1?}.",
        gallery.themes.len(),
        gallery.published.map(|time| time.to_string()),
        start.elapsed()
    );
    for (folder, problem) in &gallery.left_out {
        println!("  {folder}: {problem}");
    }
    let Some((card, name)) = wanted else {
        for theme in &gallery.themes {
            println!(
                "  {:26}  #{:06X}  {} screenshots, {} KB",
                theme.theme.name,
                Colour::BACKGROUND.in_theme(&theme.theme.colours),
                theme.pictures.screenshots.len(),
                theme.bytes() / 1024
            );
        }
        return Ok(());
    };
    let Some(theme) = gallery.themes.iter().find(|own| own.theme.name == name) else {
        println!("There is no theme with this name.");
        return Ok(());
    };
    for notes in theme.notes() {
        let notes = store.get(theme, notes, &mut downloading)?;
        println!("{}", String::from_utf8_lossy(&notes));
    }

    let backups = Path::new("target/themes/backups");
    let card = Card::open(Path::new(card))?;
    if write && needs_recovery(card.folder()) {
        println!("Put right: {:?}", recover(card.folder(), backups)?);
    }
    let plan = Plan::new(theme, &card, &card.themes()?)?;
    println!("It goes to {}.", plan.folder);
    println!("New: {}, replaced: {:?}", plan.added.len(), plan.replaced);
    println!("Needs {:?} bytes of space.", plan.space()?);
    if write {
        store.download(theme, &mut downloading)?;
        let mut writing = |_: Steps| ControlFlow::Continue(());
        println!("{:?}", plan.write(&store, backups, &mut writing)?);
        println!(
            "It is on the card: {}",
            Plan::new(theme, &card, &card.themes()?)?.is_done()
        );
    }
    Ok(())
}

fn downloading(progress: Progress) -> ControlFlow<()> {
    eprint!(
        "\r{} of {:?} bytes   ",
        progress.received, progress.expected
    );
    let _ = std::io::stderr().flush();
    ControlFlow::Continue(())
}
