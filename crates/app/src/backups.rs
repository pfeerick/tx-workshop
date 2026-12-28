// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the app keeps copies of a card's files from before it changed them, and
//! for how long. There is a choice for the whole app, and a transmitter can have
//! its own.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, PathPromptOptions, SharedString, Styled,
    Window, div, prelude::*,
};
use gpui_component::{
    Sizable,
    button::Button,
    h_flex,
    radio::{Radio, RadioGroup},
    v_flex,
};
use jiff::civil::DateTime;
use tx_workshop_model::{Keep, RadioBackups};

use crate::form::{hint, labelled};
use crate::preferences::Preferences;
use crate::session::Places;
use crate::transmitters;
use crate::workspace::sentence;

/// The name of a folder with a card's files.
const TIME: &str = "%Y-%m-%d %H.%M.%S";

/// What can be chosen, with its name in the app's files.
const KEEPS: [(Keep, &str, &str); 6] = [
    (
        Keep::Usual,
        "usual",
        "The latest 20 of the radio's settings, and all others",
    ),
    (Keep::Days(30), "30", "For 30 days"),
    (Keep::Days(90), "90", "For 90 days"),
    (Keep::Days(365), "365", "For a year"),
    (Keep::Always, "always", "Always"),
    (Keep::Nothing, "off", "Don't keep backups"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupChoice {
    /// `None` for the app's own folder.
    pub folder: Option<PathBuf>,
    pub keep: Keep,
}

impl BackupChoice {
    /// The names of its two parts in the app's files.
    pub fn words(&self) -> (&'static str, Option<&str>) {
        let known = KEEPS.iter().find(|(keep, ..)| *keep == self.keep);
        let folder = self.folder.as_ref().and_then(|folder| folder.to_str());
        (known.map_or("always", |(_, name, _)| name), folder)
    }

    pub fn read(keep: &str, folder: Option<&str>) -> BackupChoice {
        let known = KEEPS.iter().find(|(_, name, _)| *name == keep);
        BackupChoice {
            folder: folder.map(PathBuf::from),
            // Keeping too much does no harm.
            keep: known.map_or(Keep::Always, |(keep, ..)| *keep),
        }
    }
}

/// The copies of one card's files.
#[derive(Clone, Debug)]
pub struct CardBackups {
    /// Those of the radio's settings, and of models that the app changed together.
    pub radio: RadioBackups,
    /// Has a folder for each time that files on the card were replaced.
    files: PathBuf,
}

/// The two folders inside a chosen one.
fn inside(folder: &Path) -> [PathBuf; 2] {
    ["Settings and models", "Card files"].map(|name| folder.join(name))
}

impl CardBackups {
    /// As chosen for the card's transmitter, or for the app. This looks at the card
    /// if it matters which radio it is from.
    pub fn of(card: &Path, preferences: &Preferences, places: &Places) -> CardBackups {
        let own = transmitters::backup_choice(&places.transmitters, card);
        let choice = own.unwrap_or_else(|| preferences.backups.clone());
        let name = folder_name(card);
        let usual = [&places.radio_backups, &places.backups];
        // Copies that are only there during a change don't need another drive.
        let root = choice.folder.filter(|_| choice.keep != Keep::Nothing);
        let [radio, files] = match &root {
            Some(root) => inside(root).map(|folder| folder.join(&name)),
            None => usual.map(|folder| folder.join(&name)),
        };
        let others =
            (preferences.backup_folders.iter()).map(|folder| inside(folder)[0].join(&name));
        let others = others.chain([places.radio_backups.join(&name)]);
        let mut radio = RadioBackups::new(radio)
            .also_in(others)
            .keeping(choice.keep);
        if let Some(root) = root {
            radio = radio.only_if_there(root, card);
        }
        CardBackups { radio, files }
    }

    pub fn of_card(card: &Path, cx: &App) -> CardBackups {
        CardBackups::of(card, cx.global::<Preferences>(), cx.global::<Places>())
    }

    pub fn are_kept(&self) -> bool {
        self.radio.keeps() != Keep::Nothing
    }

    /// Call this before changing files on the card. It says why that can't be done.
    pub fn check(&self) -> Result<(), SharedString> {
        self.radio.check().map_err(|error| sentence(&error))
    }

    /// Where the files go that are replaced.
    pub fn files(&self) -> &Path {
        &self.files
    }

    /// Removes the copies of files that needn't stay, once the card has its new
    /// ones. `made` has those of now. Returns it if it stays.
    pub fn files_written(&self, made: Option<PathBuf>) -> Option<PathBuf> {
        match self.radio.keeps() {
            Keep::Usual | Keep::Always => {}
            Keep::Nothing => {
                if let Some(made) = &made {
                    let _ = fs::remove_dir_all(made);
                }
                return None;
            }
            Keep::Days(days) => {
                let now = jiff::ZonedDateTime::now().datetime();
                self.remove_old(days, now, made.as_deref());
            }
        }
        made
    }

    fn remove_old(&self, days: u32, now: DateTime, made: Option<&Path>) {
        let entries = fs::read_dir(&self.files).into_iter().flatten().flatten();
        let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        let mut found: Vec<_> = folders
            .filter_map(|entry| Some((made_at(entry.file_name().to_str()?)?, entry.path())))
            .collect();
        found.sort();
        // The latest one stays, however old it is.
        let latest = found.pop();
        debug_assert!(made.is_none() || latest.is_some());
        let longest = Duration::from_secs(u64::from(days) * 24 * 60 * 60);
        for (time, path) in found {
            let age = now.duration_since(time).unsigned_abs();
            if time < now && age > longest && made != Some(&path) {
                // Too many is no reason to stop.
                let _ = fs::remove_dir_all(path);
            }
        }
    }
}

/// When such a folder was made. `None` if the app didn't name it.
fn made_at(name: &str) -> Option<DateTime> {
    let (time, number) = match name.split_once(" (") {
        Some((time, number)) => (time, Some(number.strip_suffix(')')?)),
        None => (name, None),
    };
    if number.is_some_and(|number| number.parse::<u32>().is_err()) {
        return None;
    }
    DateTime::strptime(TIME, time).ok()
}

/// A name for the card's own folder. The end tells cards with the same name in
/// different places apart, and must stay the same in later versions of the app.
fn folder_name(card: &Path) -> String {
    let name = card.file_name().unwrap_or_default().to_string_lossy();
    let is_plain = |letter: &char| letter.is_ascii_alphanumeric() || "-_".contains(*letter);
    let mut name: String = name.chars().filter(is_plain).take(40).collect();
    // FNV-1a
    let hash = (card.to_string_lossy().bytes()).fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let _ = write!(name, "-{hash:016x}");
    name
}

/// Why backups can't go in a folder.
pub fn check_folder(folder: &Path, cards: &[PathBuf]) -> Result<(), String> {
    let as_text = folder.to_str();
    if as_text.is_none_or(|text| text.contains(char::is_control)) {
        return Err("The app can't remember a folder with such a name.".into());
    }
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let folder = real(folder);
    if !folder.is_dir() {
        return Err("This folder isn't there.".into());
    }
    let is_card = |card: &&PathBuf| !card.as_os_str().is_empty() && folder.starts_with(real(card));
    match cards.iter().find(is_card) {
        Some(card) => Err(format!(
            "This folder is on a radio's card, {}. Backups are of no use there if the card is \
             lost or damaged.",
            card.display()
        )),
        None => Ok(()),
    }
}

/// The controls to choose. `changed` gets the new choice, or why it can't be.
pub fn controls<E: 'static>(
    choice: &BackupChoice,
    changed: fn(&mut E, Result<BackupChoice, String>, &mut Window, &mut Context<E>),
    cx: &mut Context<E>,
) -> AnyElement {
    let keeps = KEEPS.map(|(_, name, label)| {
        Radio::new(name)
            .label(label)
            .debug_selector(move || format!("keep-{name}"))
    });
    let place = KEEPS.iter().position(|(keep, ..)| *keep == choice.keep);
    let now = choice.clone();
    let keeps = RadioGroup::vertical("keep")
        .flex_none()
        .gap_1p5()
        .children(keeps)
        .selected_index(place)
        .on_change(cx.listener(move |this, index: &usize, window, cx| {
            let choice = BackupChoice {
                keep: KEEPS[*index].0,
                ..now.clone()
            };
            changed(this, Ok(choice), window, cx);
        }));
    let about = match choice.keep {
        Keep::Usual | Keep::Always => {
            "Before the app changes files on a card, it copies them. Models that you edit and save \
             aren't copied."
        }
        Keep::Days(_) => {
            "When the app changes files on a card, it removes older backups of that card from this \
             folder. The latest one always stays."
        }
        Keep::Nothing => {
            "You can't go back after the app changes a card. It makes copies only while it writes, \
             in case that is interrupted. Backups that you have already stay."
        }
    };
    let keeps = labelled("Keep backups", keeps, cx).child(hint(about, cx));
    if choice.keep == Keep::Nothing {
        return keeps.into_any_element();
    }

    let own_folder = cx.global::<Places>().radio_backups.clone();
    let is_missing = (choice.folder.as_ref()).is_some_and(|folder| !folder.is_dir());
    let shown = match &choice.folder {
        Some(folder) => folder.display().to_string(),
        None => "The app's own folder on this computer".to_owned(),
    };
    let opens = choice.folder.clone().unwrap_or(own_folder);
    let (now, usual) = (choice.clone(), choice.clone());
    let button = |id: &'static str, label: &'static str| {
        Button::new(id)
            .small()
            .outline()
            .label(label)
            .debug_selector(move || id.into())
    };
    let buttons = h_flex()
        .gap_2()
        .flex_wrap()
        .child(button("choose-backups", "Change…").on_click(cx.listener(
            move |_, _, window, cx| {
                choose_folder(now.clone(), changed, window, cx);
            },
        )))
        .when(choice.folder.is_some(), |line| {
            line.child(
                button("usual-backups", "Use the app's own").on_click(cx.listener(
                    move |this, _, window, cx| {
                        let choice = BackupChoice {
                            folder: None,
                            ..usual.clone()
                        };
                        changed(this, Ok(choice), window, cx);
                    },
                )),
            )
        })
        .when(opens.is_dir(), |line| {
            line.child(
                button("show-backups", "Show")
                    .on_click(move |_, _, cx| cx.open_with_system(&opens)),
            )
        });
    let folder = labelled(
        "Backup folder",
        v_flex().gap_2().child(div().child(shown)).child(buttons),
        cx,
    )
    .when(is_missing, |field| {
        field.child(crate::form::notice(
            "This folder isn't there now. The app changes nothing on a card until it is back, or \
             until you choose another one.",
            cx,
        ))
    })
    .child(hint(
        "If you change this, earlier backups stay where they are, and the app still finds them.",
        cx,
    ));
    v_flex()
        .gap_4()
        .child(keeps)
        .child(folder)
        .into_any_element()
}

fn choose_folder<E: 'static>(
    choice: BackupChoice,
    changed: fn(&mut E, Result<BackupChoice, String>, &mut Window, &mut Context<E>),
    window: &mut Window,
    cx: &mut Context<E>,
) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Use".into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let folder = match chosen.await {
            Ok(Ok(Some(mut folders))) => folders.pop().ok_or_else(String::new),
            Ok(Err(error)) => Err(format!("Couldn't show the folder picker: {error}")),
            Ok(Ok(None)) | Err(_) => return,
        };
        let _ = this.update_in(cx, |this, window, cx| {
            let choice = folder.and_then(|folder| {
                let cards = transmitters::folders(&cx.global::<Places>().transmitters);
                check_folder(&folder, &cards)?;
                Ok(BackupChoice {
                    folder: Some(folder),
                    ..choice
                })
            });
            changed(this, choice, window, cx);
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::own_folder;
    use crate::test_card::TestCard;
    use crate::transmitters::Transmitter;

    #[test]
    fn a_transmitter_can_have_its_own_choice() {
        let place = own_folder();
        let places = Places::in_folder(&place);
        let (card, drive) = (TestCard::new(), place.join("drive"));
        let mut preferences = Preferences::default();
        let of = |preferences: &Preferences| CardBackups::of(&card.folder, preferences, &places);
        let usual = of(&preferences);
        assert!(usual.files().starts_with(&places.backups));
        assert!(usual.radio.folder().starts_with(&places.radio_backups));

        preferences.backups = BackupChoice {
            folder: Some(drive.clone()),
            keep: Keep::Days(30),
        };
        let chosen = of(&preferences);
        assert!(chosen.files().starts_with(&drive));
        assert!(chosen.check().unwrap_err().contains("isn't there"));
        fs::create_dir_all(&drive).unwrap();
        assert_eq!(chosen.check(), Ok(()));

        // Another radio's choice in the same place doesn't count.
        let list = &places.transmitters;
        let off = BackupChoice {
            folder: Some(drive.clone()),
            keep: Keep::Nothing,
        };
        for (board, is_kept) in [("tx16smk3", true), ("t15", false)] {
            let own = Transmitter {
                backups: Some(off.clone()),
                ..Transmitter::new(Some(board.into()), card.folder.clone())
            };
            transmitters::add(list, &own).unwrap();
            assert_eq!(of(&preferences).are_kept(), is_kept, "{board}");
        }
        // These are only there for a moment, so they don't need the drive.
        assert!(of(&preferences).files().starts_with(&places.backups));

        assert!(
            check_folder(
                &card.folder.join("MODELS"),
                std::slice::from_ref(&card.folder)
            )
            .is_err()
        );
        assert!(check_folder(&place.join("gone"), &[]).is_err());
        assert_eq!(
            check_folder(&drive, &[card.folder.clone(), "".into()]),
            Ok(())
        );
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn each_card_has_its_own_folder() {
        let name = |path: &str| folder_name(Path::new(path));
        assert_eq!(name("a"), "a-af63dc4c8601ec8c");
        assert!(name("/Volumes/NO NAME").starts_with("NONAME-"));
        assert_ne!(name("/Volumes/NO NAME"), name("/Volumes/NONAME"));
        assert_ne!(name("/a/card"), name("/b/card"));
    }

    #[test]
    fn removes_old_files_of_the_same_card() {
        let place = own_folder();
        let mut backups = CardBackups {
            radio: RadioBackups::new(&place).keeping(Keep::Days(30)),
            files: place.clone(),
        };
        let names = [
            "2026-01-01 10.00.00",
            "2026-01-01 10.00.00 (2)",
            "2026-03-01 10.00.00",
            "2026-03-02 10.00.00",
            "2026-01-01 10.00.00 mine",
            "Mine",
        ];
        for name in names {
            fs::create_dir_all(place.join(name).join("SOUNDS")).unwrap();
        }
        let left = |backups: &CardBackups| {
            let is_there = |name: &&str| backups.files.join(name).exists();
            names.into_iter().filter(is_there).collect::<Vec<_>>()
        };
        let now = |text: &str| DateTime::strptime(TIME, text).unwrap();
        backups.remove_old(30, now("2026-03-03 10.00.00"), None);
        assert_eq!(left(&backups), names[2..]);
        backups.remove_old(30, now("2027-03-03 10.00.00"), None);
        assert_eq!(left(&backups), names[3..]);

        backups.radio = backups.radio.keeping(Keep::Nothing);
        let made = place.join(names[3]);
        assert_eq!(backups.files_written(Some(made)), None);
        assert_eq!(left(&backups), names[4..]);
        fs::remove_dir_all(place).unwrap();
    }
}
