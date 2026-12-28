// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests are made up, and so are their names.

use std::fs;
use std::path::PathBuf;

use tx_workshop_model::*;

struct TestCard {
    folder: PathBuf,
    card: Card,
}

impl TestCard {
    fn new(name: &str, radio: &str) -> TestCard {
        let folder = std::env::temp_dir().join(format!("txw-files-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("RADIO")).unwrap();
        fs::write(folder.join("RADIO/radio.yml"), radio).unwrap();
        let card = Card::open(&folder).unwrap();
        TestCard { folder, card }
    }

    fn add(&self, folder: &str, names: &[&str]) {
        let folder = self.folder.join(folder);
        fs::create_dir_all(&folder).unwrap();
        for name in names {
            fs::write(folder.join(name), "").unwrap();
        }
    }

    fn settings(&self) -> RadioSettings {
        self.card.radio_settings().unwrap()
    }

    fn list(&self, kind: FileKind) -> FileList {
        self.card.file_list(kind, &self.settings()).unwrap()
    }

    fn find(&self, kind: FileKind, name: &str) -> Option<String> {
        let file = self.card.find_file(kind, name, &self.settings())?;
        let inside = file.strip_prefix(&self.folder).unwrap();
        Some(inside.to_str().unwrap().replace('\\', "/"))
    }
}

impl Drop for TestCard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn lists_the_tracks_that_the_radio_plays() {
    let card = TestCard::new("tracks", "board: t15\nttsLanguage: \"de\"\n");
    card.add("SOUNDS/en", &["other.wav"]);
    card.add(
        "SOUNDS/de",
        &[
            "Up.WAV",
            "a b.wav",
            "v1.2.wav",
            "eight888.wav",
            "nine99999.wav",
            "one,two.wav",
            "h\u{f6}he.wav",
            "._up.wav",
            "song.mp3",
            "wav",
        ],
    );
    card.add("SOUNDS/de/SYSTEM", &["hello.wav"]);
    let list = card.list(FileKind::Track);
    assert_eq!(list.folder, "SOUNDS/de");
    assert_eq!(list.names, ["a b", "eight888", "Up", "v1.2"]);
    assert_eq!(
        list.left_out,
        ["h\u{f6}he.wav", "nine99999.wav", "one,two.wav"]
    );
    assert_eq!(list.find("UP"), Some("Up"));
    assert_eq!(list.find("hello"), None);
    let track = |name| card.find(FileKind::Track, name);
    assert_eq!(track("uP").unwrap(), "SOUNDS/de/Up.WAV");
    // A model can have a name that the list leaves out.
    assert!(track("h\u{f6}he").is_some());
    for name in ["other", "SYSTEM/hello", "../en/other", "song", ""] {
        assert_eq!(track(name), None, "{name}");
    }
}

#[test]
fn unknown_languages_mean_english() {
    for (language, folder) in [
        ("", "en"),
        ("ttsLanguage: pl\n", "pl"),
        ("ttsLanguage: \"xx\"\n", "en"),
        ("ttsLanguage: \"../x\"\n", "en"),
    ] {
        let settings = RadioSettings::from_bytes(format!("board: t15\n{language}").as_bytes());
        assert_eq!(settings.voice_folder(), folder, "{language}");
    }
}

#[test]
fn lists_scripts_in_either_form_once() {
    let names = &[
        "map.luac",
        "Cell.LUAC",
        "map.lua",
        "seven77.lua",
        "nine99999.lua",
        "._map.lua",
        "notes.txt",
    ];
    let card = TestCard::new("scripts", "board: tx16smk3\n");
    for (kind, folder, scripts) in [
        (
            FileKind::FunctionScript,
            "SCRIPTS/FUNCTIONS",
            &["Cell", "map", "seven77"][..],
        ),
        (
            FileKind::LightScript,
            "SCRIPTS/RGBLED",
            &["Cell", "map", "seven77"],
        ),
        (
            FileKind::TelemetryScript,
            "SCRIPTS/TELEMETRY",
            &["Cell", "map"],
        ),
    ] {
        card.add(folder, names);
        let list = card.list(kind);
        assert_eq!(list.folder, folder);
        assert_eq!(list.names, scripts, "{kind:?}");
        assert_eq!(list.left_out.len(), 4 - scripts.len(), "{kind:?}");
        assert_eq!(card.find(kind, "MAP").unwrap(), format!("{folder}/map.lua"));
    }
}

#[test]
fn each_radio_shows_its_own_pictures() {
    let names = &[
        "wing.png",
        "wing.bmp",
        "a.JPG",
        "b.jpeg",
        "tenletters.bmp",
        "elevenlette.bmp",
        "c.gif",
        "._wing.png",
    ];
    for (board, expected, left_out) in [
        (
            "t15",
            &["a.JPG", "b.jpeg", "tenletters.bmp", "wing.bmp", "wing.png"][..],
            &["elevenlette.bmp"][..],
        ),
        ("x9e", &["tenletters", "wing"], &["elevenlette.bmp"]),
        ("gx12", &[], &[]),
    ] {
        let card = TestCard::new(&format!("pictures-{board}"), &format!("board: {board}\n"));
        card.add("IMAGES", names);
        let list = card.list(FileKind::Picture);
        assert_eq!(list.folder, "IMAGES");
        assert_eq!(list.names, expected, "{board}");
        assert_eq!(list.left_out, left_out, "{board}");
        let radio = card.settings().hardware().radio;
        assert_eq!(radio.has_model_pictures(), !expected.is_empty());
        if let Some(last) = expected.last() {
            let file = card.find(FileKind::Picture, last).unwrap();
            assert!(["IMAGES/wing.png", "IMAGES/wing.bmp"].contains(&file.as_str()));
        }
    }
}

#[test]
fn tells_an_empty_folder_from_a_missing_card() {
    let card = TestCard::new("missing", "board: t15\n");
    let settings = card.settings();
    let list = || card.card.file_list(FileKind::Track, &settings);
    assert_eq!(list().unwrap().names.len(), 0);
    fs::remove_dir_all(&card.folder).unwrap();
    assert!(list().is_err());
    assert_eq!(card.card.find_file(FileKind::Track, "up", &settings), None);
}
