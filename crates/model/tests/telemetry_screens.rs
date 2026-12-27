// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use std::fs;

use tx_workshop_model::*;

const MODEL: &str = r#"semver: 3.1.0
screens:
   0:
      type: VALUES
      u:
         lines:
            0:
               sources:
                  0:
                     val: Tmr1
                  1:
                     val: tele(1)
            3:
               sources:
                  1:
                     val: ch(0)
   1:
      type: BARS
      u:
         bars:
            1:
               source: ch(2)
               barMin: -100
               barMax: 100
   3:
      type: SCRIPT
      u:
         script:
            file: "map"
view: 0
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn bar(source: &str, left: i32, right: i32) -> TelemetryBar {
    TelemetryBar {
        source: Source::parse(source),
        left,
        right,
    }
}

fn wide() -> &'static RadioType {
    let is_wide = |radio: &&RadioType| radio.telemetry_columns() == 3;
    RadioType::ALL.iter().copied().find(is_wide).unwrap()
}

#[test]
fn reads_the_screens() {
    let own = model(MODEL);
    let screens = own.telemetry_screens(&GX12);
    assert_eq!(screens.len(), TELEMETRY_SCREENS);
    let mut lines = vec![vec![Source::NONE; 2]; TELEMETRY_LINES];
    lines[0] = vec![Source::parse("Tmr1"), Source::parse("tele(1)")];
    lines[3][1] = Source::parse("ch(0)");
    assert_eq!(screens[0], TelemetryScreen::Values(lines));
    let mut bars = vec![bar("NONE", 0, 0); TELEMETRY_LINES];
    bars[1] = bar("ch(2)", -100, 100);
    assert_eq!(screens[1], TelemetryScreen::Bars(bars));
    assert_eq!(screens[2], TelemetryScreen::None);
    assert_eq!(screens[3], TelemetryScreen::Script("map".to_owned()));
    // A wide screen has a third source on each line.
    let TelemetryScreen::Values(lines) = &own.telemetry_screens(wide())[0] else {
        panic!();
    };
    assert_eq!(lines[0].len(), 3);
    // A colour radio has main screens instead.
    assert!(own.telemetry_screens(&T15).is_empty());
    let unknown = model(&MODEL.replace("BARS", "GRAPH"));
    let unknown = &unknown.telemetry_screens(&GX12)[1];
    assert_eq!((unknown, unknown.kind()), (&TelemetryScreen::Unknown, None));
    assert_eq!(own.sensor_uses(1), []);
    assert_eq!(own.sensor_uses(2), [Part::TelemetryScreens]);
}

#[test]
fn edits_only_what_was_asked() {
    let mut own = model(MODEL);
    let mut edit = |screen, edit| own.edit_telemetry_screen(screen, &edit, &GX12);
    let source = |name| Source::parse(name);
    edit(0, TelemetryScreenEdit::Value(0, 1, source("tele(2)"))).unwrap();
    edit(1, TelemetryScreenEdit::Bar(1, bar("ch(2)", 50, -50))).unwrap();
    edit(3, TelemetryScreenEdit::Script("other1".to_owned())).unwrap();
    let expected = MODEL
        .replace("tele(1)", "tele(2)")
        .replace("barMin: -100", "barMin: 50")
        .replace("barMax: 100", "barMax: -50")
        .replace("\"map\"", "\"other1\"");
    assert_eq!(text(&own), expected);
    assert_eq!(own.changed_parts(), [Part::TelemetryScreens]);

    // Another type starts out empty.
    let mut edit = |screen, edit| own.edit_telemetry_screen(screen, &edit, &GX12);
    edit(0, TelemetryScreenEdit::Kind(TelemetryScreenKind::Script)).unwrap();
    edit(1, TelemetryScreenEdit::Kind(TelemetryScreenKind::None)).unwrap();
    edit(2, TelemetryScreenEdit::Kind(TelemetryScreenKind::Bars)).unwrap();
    edit(2, TelemetryScreenEdit::Bar(3, bar("ch(0)", 0, 100))).unwrap();
    let screens = own.telemetry_screens(&GX12);
    assert_eq!(screens[0], TelemetryScreen::Script(String::new()));
    assert_eq!(screens[1], TelemetryScreen::None);
    let mut bars = vec![bar("NONE", 0, 0); TELEMETRY_LINES];
    bars[3] = bar("ch(0)", 0, 100);
    assert_eq!(screens[2], TelemetryScreen::Bars(bars));

    // Taking the only bar away leaves the type.
    let empty = TelemetryScreenEdit::Bar(3, bar("NONE", 0, 0));
    own.edit_telemetry_screen(2, &empty, &GX12).unwrap();
    let kind = own.telemetry_screens(&GX12)[2].kind();
    assert_eq!(kind, Some(TelemetryScreenKind::Bars));

    // A model that had none.
    let mut bare = model("semver: 3.1.0\n");
    let kind = TelemetryScreenEdit::Kind(TelemetryScreenKind::Values);
    bare.edit_telemetry_screen(0, &kind, &GX12).unwrap();
    let value = TelemetryScreenEdit::Value(1, 0, source("tele(3)"));
    bare.edit_telemetry_screen(0, &value, &GX12).unwrap();
    let TelemetryScreen::Values(lines) = &bare.telemetry_screens(&GX12)[0] else {
        panic!();
    };
    assert_eq!(lines[1], [source("tele(3)"), Source::NONE]);
}

#[test]
fn refuses_what_the_radio_cannot_have() {
    let mut own = model(MODEL);
    let ch = |name| Source::parse(name);
    let script = |name: &str| TelemetryScreenEdit::Script(name.to_owned());
    for (screen, edit) in [
        (4, TelemetryScreenEdit::Kind(TelemetryScreenKind::Bars)),
        (0, TelemetryScreenEdit::Value(4, 0, ch("ch(0)"))),
        (0, TelemetryScreenEdit::Value(0, 2, ch("ch(0)"))),
        (0, TelemetryScreenEdit::Value(0, 0, ch("!ch(0)"))),
        (0, TelemetryScreenEdit::Bar(0, bar("ch(0)", -5, 5))),
        (1, TelemetryScreenEdit::Bar(4, bar("ch(0)", -5, 5))),
        (1, TelemetryScreenEdit::Bar(0, bar("ch(0)", 5, 5))),
        (1, TelemetryScreenEdit::Bar(0, bar("ch(0)", -5, 100_000))),
        (1, TelemetryScreenEdit::Bar(0, bar("!ch(0)", -5, 5))),
        (1, TelemetryScreenEdit::Value(0, 0, ch("ch(0)"))),
        (3, script("toolong")),
        (3, script("é")),
        (2, script("map")),
    ] {
        let result = own.edit_telemetry_screen(screen, &edit, &GX12);
        assert!(result.is_err(), "{screen} {edit:?}");
    }
    let third = TelemetryScreenEdit::Value(0, 2, ch("ch(0)"));
    assert!(own.edit_telemetry_screen(0, &third, &T15).is_err());
    assert_eq!(text(&own), MODEL);
    own.edit_telemetry_screen(0, &third, wide()).unwrap();
    let range = own.telemetry_bar_range(&ch("ch(0)"));
    assert!(range.contains(&-100) && range.contains(&100));
}

#[test]
fn restores_what_the_radio_loses() {
    // It drops empty screens, types that it doesn't know, inverted sources and
    // the end of a long name.
    let given = MODEL
        .replace("ch(0)", "\"!ch(0)\"")
        .replace("\"map\"", "\"mapping\"")
        .replace(
            "   3:\n      type: S",
            "   2:\n      type: GRAPH\n   3:\n      type: S",
        );
    let sent = model(&given);
    let mut saved = model(
        &given
            .replace("            3:\n               sources:\n                  1:\n                     val: \"!ch(0)\"\n", "")
            .replace("   2:\n      type: GRAPH\n", "")
            .replace("mapping", "mappin"),
    );
    assert_eq!(saved.differences(&sent), [Part::TelemetryScreens]);
    saved.restore_lost_settings(&sent, &GX12);
    assert!(saved.differences(&sent).is_empty());

    let empty = model("screens:\n   0:\n      type: VALUES\n   1:\n      type: SCRIPT\n");
    let mut saved = model("semver: 3.1.0\n");
    saved.restore_lost_settings(&empty, &GX12);
    assert!(saved.differences(&empty).is_empty());

    // Someone changed these on the radio.
    let sent = model(MODEL);
    for (from, to) in [
        ("Tmr1", "Tmr2"),
        ("tele(1)", "NONE"),
        ("barMax: 100", "barMax: 90"),
        ("map", "ma"),
    ] {
        let mut saved = model(&MODEL.replace(from, to));
        saved.restore_lost_settings(&sent, &GX12);
        assert_eq!(saved.differences(&sent), [Part::TelemetryScreens], "{from}");
    }
}

#[test]
fn finds_the_scripts_on_a_card() {
    let folder = std::env::temp_dir().join(format!("txw-{}-telemetry", std::process::id()));
    let scripts = folder.join("SCRIPTS/TELEMETRY");
    fs::create_dir_all(&scripts).unwrap();
    fs::create_dir_all(folder.join("RADIO")).unwrap();
    fs::write(folder.join("RADIO/radio.yml"), "board: gx12\n").unwrap();
    for name in [
        "map.lua",
        "map.luac",
        "toolong.lua",
        "._a.lua",
        "notes.txt",
        "Cell.LUAC",
    ] {
        fs::write(scripts.join(name), "return {}").unwrap();
    }
    let found = Card::open(&folder).unwrap().telemetry_scripts();
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(found, ["Cell", "map"]);
}
