// SPDX-License-Identifier: GPL-3.0-or-later

//! The themes here were made up for these tests. Nothing is downloaded.

use std::fs;
use std::ops::{ControlFlow, Range};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use tempfile::TempDir;
use tx_workshop_archive::{Archive, NewFile};
use tx_workshop_card::CardPath;
use tx_workshop_download::{Error as DownloadError, Part, Progress};
use tx_workshop_model::{Card, Colour, RadioType, ThemeProblem};

use crate::*;

/// Stands in for GitHub.
#[derive(Default)]
struct Site {
    zip: Vec<u8>,
    tag: u32,
    is_offline: bool,
    /// The address that it now leads to. Others don't work any more.
    direct: String,
    /// What was asked for.
    log: Vec<(String, Range<u64>)>,
}

type Shared = Arc<Mutex<Site>>;

fn go_on(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Bytes that can't be packed well, so that zips have a real size.
fn noise(seed: u32, length: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    };
    (0..length).map(next).collect()
}

fn theme(name: &str, colour: &str) -> Vec<u8> {
    let text = format!(
        "---\nsummary:\n  name: {name}\n  author: Us\ncolors:\n  SECONDARY3: 0x{colour} # sky\n"
    );
    text.into_bytes()
}

fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let files = files.iter().map(|(path, contents)| NewFile {
        path: CardPath::parse(path).unwrap(),
        name: None,
        contents: contents.clone(),
        changed: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
    });
    Archive::write(&files.collect::<Vec<_>>()).unwrap()
}

fn usual_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("THEMES/readme.txt", b"about all of them".into()),
        ("THEMES/Sky/logo.png", noise(1, 3000)),
        ("THEMES/Sky/theme.yml", theme("Blue Sky", "0010F0")),
        ("THEMES/Sky/Screenshot1.png", noise(2, 90_000)),
        ("THEMES/Sky/background_480x320.png", noise(3, 200_000)),
        ("THEMES/Sky/readme.txt", b"Do what you like.".into()),
        ("THEMES/Earth/background.png", noise(4, 1000)),
        ("THEMES/Earth/theme.yml", theme("Brown Earth", "804010")),
        ("THEMES/Earth/more/theme.yml", theme("Hidden", "000000")),
        ("THEMES/Twin/theme.yml", theme("Blue Sky", "FFFFFF")),
        ("THEMES/Nameless/theme.yml", b"colors:\n".into()),
        ("THEMES/Pictures/logo.png", noise(5, 10)),
    ]
}

struct Setup {
    folder: TempDir,
    store: ThemeStore,
    site: Shared,
}

/// A store, and a site with these files.
fn setup(files: &[(&str, Vec<u8>)]) -> Setup {
    let site = Shared::default();
    change(&site, files);
    let folder = tempfile::tempdir().unwrap();
    let store = store(&folder.path().join("themes"), &site);
    Setup {
        folder,
        store,
        site,
    }
}

fn store(folder: &Path, site: &Shared) -> ThemeStore {
    let site = Arc::clone(site);
    ThemeStore::with(folder, move |address, range, progress| {
        let mut site = site.lock().unwrap();
        site.log.push((address.to_owned(), range.clone()));
        if site.is_offline {
            return Err(DownloadError::Io(std::io::Error::other("offline")));
        }
        if !address.starts_with("https://github.com/EdgeTX/themes/") && address != site.direct {
            return Err(DownloadError::NotThere(address.to_owned()));
        }
        let length = site.zip.len() as u64;
        let end = range.end.min(length);
        let received = end - range.start;
        for received in [0, received / 2, received] {
            let expected = Some(end - range.start);
            if progress(Progress { received, expected }).is_break() {
                return Err(DownloadError::Cancelled);
            }
        }
        Ok(Part {
            bytes: site.zip[range.start as usize..end as usize].to_vec(),
            length,
            tag: Some(format!("\"{}\"", site.tag)),
            changed: Some("Sun, 30 Aug 2026 09:35:53 GMT".into()),
            address: site.direct.clone(),
        })
    })
}

fn change(site: &Shared, files: &[(&str, Vec<u8>)]) {
    let mut site = site.lock().unwrap();
    site.zip = zip(files);
    site.tag += 1;
    site.direct = format!("https://elsewhere/{}", site.tag);
}

/// Empties the log. Returns how many questions it had and how many bytes they
/// asked for.
fn asked(site: &Shared) -> (usize, u64) {
    let log = std::mem::take(&mut site.lock().unwrap().log);
    let bytes = log.iter().map(|(_, range)| range.end - range.start).sum();
    (log.len(), bytes)
}

fn names(gallery: &Gallery) -> Vec<&str> {
    let names = gallery.themes.iter().map(|own| own.theme.name.as_str());
    names.collect()
}

fn find<'a>(gallery: &'a Gallery, name: &str) -> &'a GalleryTheme {
    let mut themes = gallery.themes.iter();
    themes.find(|own| own.theme.name == name).unwrap()
}

/// A card with a theme of the person's own.
fn card(setup: &Setup, folder: &str, theme_file: &[u8]) -> Card {
    let root = setup.folder.path().join("card");
    fs::create_dir_all(root.join("THEMES").join(folder)).unwrap();
    fs::create_dir_all(root.join("MODELS")).unwrap();
    fs::create_dir_all(root.join("RADIO")).unwrap();
    fs::write(root.join("RADIO/radio.yml"), "board: t15\n").unwrap();
    fs::write(
        root.join("THEMES").join(folder).join("theme.yml"),
        theme_file,
    )
    .unwrap();
    Card::open(&root).unwrap()
}

fn plan(gallery: &Gallery, name: &str, card: &Card) -> Plan {
    Plan::new(find(gallery, name), card, &card.themes().unwrap()).unwrap()
}

fn paths(paths: &[CardPath]) -> Vec<&str> {
    paths.iter().map(CardPath::as_str).collect()
}

#[test]
fn lists_the_themes_without_their_pictures() {
    let Setup { store, site, .. } = &setup(&usual_files());
    assert!(store.kept().is_none());
    let gallery = store.gallery(&mut go_on).unwrap();
    assert_eq!(names(&gallery), ["Blue Sky", "Brown Earth"]);
    assert_eq!(
        gallery.left_out,
        [
            ("Twin".into(), ThemeProblem::SameName("Sky".into())),
            ("Nameless".into(), ThemeProblem::NoName)
        ]
    );
    assert_eq!(
        gallery.published.unwrap().to_string(),
        "2026-08-30T09:35:53Z"
    );
    let sky = find(&gallery, "Blue Sky");
    assert_eq!(Colour::BACKGROUND.in_theme(&sky.theme.colours), 0x0010F0);
    assert_eq!((sky.theme.author.as_str(), sky.files.len()), ("Us", 5));
    let notes: Vec<_> = sky.notes().map(|file| file.name.as_str()).collect();
    assert_eq!(notes, ["readme.txt"]);
    assert!(sky.pictures.logo.is_some());
    assert_eq!(sky.pictures.screenshots.len(), 1);
    let t15 = RadioType::for_board("t15").unwrap();
    let background = sky.pictures.background(t15).unwrap();
    assert_eq!(background.name, "background_480x320.png");
    // Other pictures weren't sent.
    let (_, bytes) = asked(site);
    assert!(bytes < 170_000, "{bytes}");
    assert!(!store.has(sky));

    // They come when someone wants to see them, once.
    let shot = &sky.pictures.screenshots[0];
    for expected in [1, 0] {
        let bytes = store.get(sky, shot, &mut go_on).unwrap();
        assert_eq!(bytes, noise(2, 90_000));
        assert_eq!(asked(site).0, expected);
    }
}

#[test]
fn asks_again_only_for_what_is_new() {
    let mut files = usual_files();
    let setup = setup(&files);
    let Setup { store, site, .. } = &setup;
    let old = store.gallery(&mut go_on).unwrap();
    asked(site);
    // Nothing is new.
    let same = store.gallery(&mut go_on).unwrap();
    assert_eq!(names(&same), names(&old));
    assert_eq!(asked(site), (1, 1));

    files[2].1 = theme("Blue Sky", "0000FF");
    files.retain(|(name, _)| !name.contains("Earth"));
    change(site, &files);
    // What someone sees now is out of date.
    let sky = find(&old, "Blue Sky");
    let logo = sky.pictures.logo.as_ref().unwrap();
    let result = store.get(sky, logo, &mut go_on);
    assert!(matches!(result, Err(Error::OutOfDate)), "{result:?}");

    let folder = setup.folder.path().join("themes/files");
    let kept = || fs::read_dir(&folder).unwrap().map(|file| file.unwrap());
    for file in kept() {
        let file = fs::File::options().write(true).open(file.path()).unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(25 * 60 * 60);
        file.set_modified(long_ago).unwrap();
    }
    // Another window has just got this one.
    fs::write(folder.join("new"), "new").unwrap();
    let new = store.gallery(&mut go_on).unwrap();
    assert_eq!(names(&new), ["Blue Sky"]);
    let colours = &find(&new, "Blue Sky").theme.colours;
    assert_eq!(Colour::BACKGROUND.in_theme(colours), 0x0000FF);
    // The files of Blue Sky, its twin and the one without a name.
    assert_eq!(kept().count(), 3 + 1);
}

#[test]
fn works_without_a_connection() {
    let setup = setup(&usual_files());
    let gallery = setup.store.gallery(&mut go_on).unwrap();
    setup
        .store
        .download(find(&gallery, "Brown Earth"), &mut go_on)
        .unwrap();
    setup.site.lock().unwrap().is_offline = true;
    // After the app was closed.
    let store = store(&setup.folder.path().join("themes"), &setup.site);
    assert!(matches!(store.gallery(&mut go_on), Err(Error::Download(_))));
    asked(&setup.site);
    let kept = store.kept().unwrap();
    assert_eq!(names(&kept), names(&gallery));
    assert_eq!(kept.published, gallery.published);
    let (sky, earth) = (find(&kept, "Blue Sky"), find(&kept, "Brown Earth"));
    assert!(store.has(earth) && !store.has(sky));
    store.download(earth, &mut go_on).unwrap();
    assert_eq!(asked(&setup.site).0, 0);
    let logo = sky.pictures.logo.as_ref().unwrap();
    assert!(matches!(
        store.get(sky, logo, &mut go_on),
        Err(Error::Download(_))
    ));

    // A damaged list is got again.
    let list = setup.folder.path().join("themes/collection");
    let mut bytes = fs::read(&list).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&list, bytes).unwrap();
    assert!(store.kept().is_none());
    setup.site.lock().unwrap().is_offline = false;
    store.gallery(&mut go_on).unwrap();
    assert!(store.kept().is_some());

    // Without one of its files, there is nothing to show.
    let files = setup.folder.path().join("themes/files");
    for file in fs::read_dir(files).unwrap() {
        fs::write(file.unwrap().path(), "damaged").unwrap();
    }
    assert!(store.kept().is_none());
}

#[test]
fn finds_its_way_when_an_address_stops_working() {
    let Setup { store, site, .. } = &setup(&usual_files());
    let gallery = store.gallery(&mut go_on).unwrap();
    let log = std::mem::take(&mut site.lock().unwrap().log);
    // Only the first question goes the long way.
    assert!(log[0].0.starts_with(PAGE));
    assert!(
        log[1..]
            .iter()
            .all(|(address, _)| address == "https://elsewhere/1")
    );
    site.lock().unwrap().direct = "https://elsewhere/new".into();
    let sky = find(&gallery, "Blue Sky");
    store.download(sky, &mut go_on).unwrap();
    assert!(store.has(sky));
}

#[test]
fn gets_long_lists_and_refuses_rubbish() {
    let names: Vec<_> = (0..3000)
        .map(|n| format!("THEMES/Many/{n:04}-{}.txt", "long".repeat(20)))
        .collect();
    let mut files: Vec<_> = names.iter().map(|name| (&**name, Vec::new())).collect();
    files.push(("THEMES/Many/theme.yml", theme("Many", "000000")));
    let Setup { store, site, .. } = &setup(&files);
    let gallery = store.gallery(&mut go_on).unwrap();
    assert_eq!(gallery.themes[0].files.len(), 3001);

    change(site, &[("MODELS/model1.yml", b"no themes".into())]);
    let result = store.gallery(&mut go_on);
    assert!(matches!(result, Err(Error::BadCollection(_))), "{result:?}");
    site.lock().unwrap().zip = noise(6, 1000);
    let result = store.gallery(&mut go_on);
    assert!(matches!(result, Err(Error::BadCollection(_))), "{result:?}");
    // The last good answer is still there.
    assert!(store.kept().is_some());
}

#[test]
fn can_be_cancelled_and_notices_damage() {
    let Setup { store, .. } = &setup(&usual_files());
    let gallery = store.gallery(&mut go_on).unwrap();
    let sky = find(&gallery, "Blue Sky");
    let mut last = 0;
    let mut stop = |now: Progress| {
        assert!(now.received >= last && now.received <= now.expected.unwrap());
        last = now.received;
        match now.received > 0 {
            true => ControlFlow::Break(()),
            false => ControlFlow::Continue(()),
        }
    };
    let result = store.download(sky, &mut stop);
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");

    let Setup { store, site, .. } = &setup(&usual_files());
    let gallery = store.gallery(&mut go_on).unwrap();
    let sky = find(&gallery, "Blue Sky");
    let middle = site.lock().unwrap().zip.len() / 2;
    site.lock().unwrap().zip[middle] ^= 1;
    let result = store.download(sky, &mut go_on);
    assert!(matches!(result, Err(Error::BadCollection(_))), "{result:?}");
    assert!(!store.has(sky));
}

#[test]
fn puts_a_theme_on_a_card() {
    let setup = setup(&usual_files());
    let store = &setup.store;
    let gallery = store.gallery(&mut go_on).unwrap();
    let card = card(&setup, "Mine", &theme("Mine", "111111"));
    let backups = setup.folder.path().join("backups");
    let new = plan(&gallery, "Blue Sky", &card);
    assert!(!new.is_on_card && !new.is_done() && new.replaced.is_empty());
    assert_eq!(new.folder.as_str(), "THEMES/Sky");
    assert_eq!(new.added.len(), 5);
    assert!(new.space().unwrap().0 > 290_000);

    // Not before it is downloaded.
    let result = new.write(store, &backups, &mut |_| ControlFlow::Continue(()));
    assert!(matches!(result, Err(Error::NotDownloaded(_))), "{result:?}");
    assert!(!card.folder().join("THEMES/Sky").exists());

    store
        .download(find(&gallery, "Blue Sky"), &mut go_on)
        .unwrap();
    let written = new.write(store, &backups, &mut |_| ControlFlow::Continue(()));
    assert_eq!(written.unwrap().backup, None);
    assert!(!needs_recovery(card.folder()));
    let themes = card.themes().unwrap();
    assert_eq!(themes.themes.len(), 3);
    let shot = fs::read(card.folder().join("THEMES/Sky/Screenshot1.png")).unwrap();
    assert_eq!(shot, noise(2, 90_000));
    let again = plan(&gallery, "Blue Sky", &card);
    assert!(again.is_on_card && again.is_done());
}

#[test]
fn updates_a_theme_in_its_own_folder() {
    let setup = setup(&usual_files());
    let store = &setup.store;
    let gallery = store.gallery(&mut go_on).unwrap();
    // With other colours, and with a picture that EdgeTX doesn't have.
    let old = theme("Brown Earth", "123456");
    let card = card(&setup, "my earth", &old);
    let own = card.folder().join("THEMES/my earth/screenshot9.png");
    fs::write(&own, "mine").unwrap();
    let update = plan(&gallery, "Brown Earth", &card);
    assert!(update.is_on_card && !update.is_done());
    assert_eq!(update.folder.as_str(), "THEMES/my earth");
    assert_eq!(paths(&update.added), ["THEMES/my earth/background.png"]);
    assert_eq!(paths(&update.replaced), ["THEMES/my earth/theme.yml"]);

    store
        .download(find(&gallery, "Brown Earth"), &mut go_on)
        .unwrap();
    let backups = setup.folder.path().join("backups");
    let written = update.write(store, &backups, &mut |_| ControlFlow::Continue(()));
    let backup = written.unwrap().backup.unwrap();
    assert_eq!(
        fs::read(backup.join("THEMES/my earth/theme.yml")).unwrap(),
        old
    );
    assert_eq!(fs::read(own).unwrap(), b"mine");
    assert!(plan(&gallery, "Brown Earth", &card).is_done());

    // If the card changes after the plan was shown, nothing happens.
    fs::write(card.folder().join("THEMES/my earth/theme.yml"), &old).unwrap();
    let update = plan(&gallery, "Brown Earth", &card);
    let newer = theme("Brown Earth", "654321");
    fs::write(card.folder().join("THEMES/my earth/theme.yml"), &newer).unwrap();
    let result = update.write(store, &backups, &mut |_| ControlFlow::Continue(()));
    assert!(matches!(result, Err(Error::Card(CardError::Changed(_)))));
    let kept = fs::read(card.folder().join("THEMES/my earth/theme.yml")).unwrap();
    assert_eq!(kept, newer);
}

#[test]
fn doesnt_mix_a_theme_with_another_one() {
    let long = "Long".repeat(16);
    let long_file = format!("THEMES/{long}/theme.yml");
    let mut files = usual_files();
    files.push((&long_file, theme("Long", "000000")));
    files.push(("THEMES/edgetx/theme.yml", theme("Trap", "000000")));
    let setup = setup(&files);
    let gallery = setup.store.gallery(&mut go_on).unwrap();
    let card = card(&setup, "SKY", &theme("Someone else's", "123456"));
    fs::write(card.folder().join("THEMES/sky 2"), "a file").unwrap();
    fs::create_dir(card.folder().join("THEMES").join(&long)).unwrap();
    let folder = |name| plan(&gallery, name, &card).folder.to_string();
    assert_eq!(folder("Blue Sky"), "THEMES/Sky 3");
    assert_eq!(folder("Trap"), "THEMES/edgetx 2");
    assert_eq!(folder("Long"), format!("THEMES/{} 2", &long[..62]));
    assert_eq!(folder("Brown Earth"), "THEMES/Earth");

    // Names that a card can't have, but a copy of one.
    #[cfg(unix)]
    {
        let own = card.folder().join("THEMES/Day:Night");
        fs::create_dir(&own).unwrap();
        fs::write(own.join("theme.yml"), theme("Brown Earth", "123456")).unwrap();
        let earth = find(&gallery, "Brown Earth");
        let result = Plan::new(earth, &card, &card.themes().unwrap());
        assert!(matches!(result, Err(Error::Card(CardError::InTheWay(_)))));
    }

    // On a card without any themes.
    fs::remove_dir_all(card.folder().join("THEMES")).unwrap();
    assert_eq!(
        plan(&gallery, "Blue Sky", &card).folder.as_str(),
        "THEMES/Sky"
    );
    #[cfg(unix)]
    {
        let elsewhere = setup.folder.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(elsewhere, card.folder().join("THEMES")).unwrap();
        let sky = find(&gallery, "Blue Sky");
        let result = Plan::new(sky, &card, &card.themes().unwrap());
        assert!(matches!(result, Err(Error::Card(CardError::InTheWay(_)))));
    }
}

#[test]
fn takes_folders_that_differ_in_capitals_for_one() {
    let mut files = usual_files();
    files.push(("THEMES/SKY/screenshot2.png", noise(7, 100)));
    files.push(("THEMES/Sky/LICENSE", b"Anything.".into()));
    files.push(("THEMES/Sky/readme.png", noise(8, 100)));
    let Setup { store, .. } = &setup(&files);
    let gallery = store.gallery(&mut go_on).unwrap();
    let sky = find(&gallery, "Blue Sky");
    assert_eq!((sky.folder.as_str(), sky.files.len()), ("Sky", 8));
    assert_eq!(sky.pictures.screenshots.len(), 2);
    let notes: Vec<_> = sky.notes().map(|file| file.name.as_str()).collect();
    assert_eq!(notes, ["readme.txt", "LICENSE"]);
}
