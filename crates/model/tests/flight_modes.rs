// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const RADIO: &str = r#"semver: 3.1.0
extendedTrims: 0
flightModeData:
   0:
      trim:
         0:
            value: 40
            mode: 0
      name: "Normal"
      swtch: "NONE"
      gvars:
         0:
            val: 30
   1:
      name: "Launch"
      swtch: "SA2"
      fadeIn: 10
      fadeOut: 300
      trim:
         0:
            value: 0
            mode: 2
         1:
            value: -7
            mode: 1
         2:
            value: 0
            mode: 31
         3:
            value: 0
            mode: 18
      futureSetting: 5
      gvars:
         0:
            val: 0
         1:
            val: 1025
   3:
      swtch: SG0
      trim:
         0:
            mode: 7
other: 1
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

#[test]
fn reads_flight_modes() {
    let modes = model(RADIO).flight_modes();
    assert_eq!(modes.len(), 9);
    assert_eq!(modes[0].name, "Normal");
    assert_eq!(
        modes[0].trims[0],
        FlightModeTrim {
            uses: TrimUse::Own,
            value: 40
        }
    );
    assert_eq!(modes[1].switch, Switch::parse("SA2"));
    assert_eq!((modes[1].fade_in, modes[1].fade_out), (10, 300));
    let uses = modes[1].trims.map(|trim| trim.uses);
    let expected = [
        TrimUse::Own,
        TrimUse::AddedTo(0),
        TrimUse::None,
        TrimUse::ThreePosition,
    ];
    assert_eq!(uses[..4], expected);
    assert_eq!(modes[1].trims[1].value, -7);
    // Nothing in the file means the trim of FM0.
    assert_eq!(modes[2].trims[0].uses, TrimUse::Of(0));
    assert!(modes[2].switch.is_none());
    assert_eq!(modes[3].trims[0].uses, TrimUse::Unknown(7));
}

#[test]
fn offers_the_trims_that_the_radio_does() {
    assert_eq!(
        TrimUse::choices(0),
        [TrimUse::Own, TrimUse::ThreePosition, TrimUse::None]
    );
    let choices = TrimUse::choices(2);
    assert_eq!(choices.len(), 1 + 8 * 2 + 2);
    assert!(!choices.contains(&TrimUse::Of(2)));
    let mut model = model(RADIO);
    for mode in 0..9 {
        for uses in TrimUse::choices(mode) {
            model
                .edit_flight_mode(mode, FlightModeEdit::TrimUse(3, uses), &T15)
                .unwrap();
            let read = Model::from_bytes("model1.yml", model.to_bytes());
            assert_eq!(read.flight_modes()[usize::from(mode)].trims[3].uses, uses);
        }
    }
}

#[test]
fn one_edit_changes_one_line() {
    for (mode, edit, from, to) in [
        (
            1,
            FlightModeEdit::Name("Land".into()),
            "\"Launch\"",
            "\"Land\"",
        ),
        (
            1,
            FlightModeEdit::Switch(Switch::parse("!L3")),
            "\"SA2\"",
            "\"!L3\"",
        ),
        (1, FlightModeEdit::FadeIn(250), "fadeIn: 10", "fadeIn: 250"),
        (1, FlightModeEdit::FadeOut(0), "fadeOut: 300", "fadeOut: 0"),
        (
            1,
            FlightModeEdit::TrimUse(0, TrimUse::AddedTo(2)),
            "mode: 2",
            "mode: 5",
        ),
        (
            0,
            FlightModeEdit::TrimValue(0, -128),
            "value: 40",
            "value: -128",
        ),
    ] {
        let mut model = model(RADIO);
        model.edit_flight_mode(mode, edit, &T15).unwrap();
        assert_eq!(model.changed_parts(), [Part::FlightModes]);
        assert_eq!(text(&model), RADIO.replacen(from, to, 1));
    }
}

#[test]
fn values_that_are_already_there_are_kept() {
    let mut model = model(RADIO);
    for mode in model.flight_modes() {
        let mut edits = vec![
            FlightModeEdit::Name(mode.name),
            FlightModeEdit::FadeIn(mode.fade_in as u32),
            FlightModeEdit::FadeOut(mode.fade_out as u32),
        ];
        for (index, trim) in mode.trims.into_iter().take(4).enumerate() {
            edits.push(FlightModeEdit::TrimUse(index, trim.uses));
            edits.push(FlightModeEdit::TrimValue(index, trim.value));
        }
        for edit in edits {
            model.edit_flight_mode(mode.number, edit, &T15).unwrap();
        }
    }
    assert!(!model.has_changes());
}

#[test]
fn refuses_values_the_radio_would_not_take() {
    let mut edited = model(RADIO);
    for (mode, edit) in [
        (9, FlightModeEdit::FadeIn(1)),
        (0, FlightModeEdit::Switch(Switch::parse("SA0"))),
        (0, FlightModeEdit::TrimUse(1, TrimUse::Of(1))),
        (1, FlightModeEdit::TrimUse(1, TrimUse::AddedTo(1))),
        (1, FlightModeEdit::TrimUse(1, TrimUse::Of(9))),
        (1, FlightModeEdit::TrimUse(4, TrimUse::Own)),
        (1, FlightModeEdit::TrimValue(0, 129)),
        (1, FlightModeEdit::FadeIn(251)),
        (1, FlightModeEdit::Name("elevenbytes".into())),
    ] {
        let result = edited.edit_flight_mode(mode, edit.clone(), &T15);
        assert!(matches!(result, Err(Error::BadValue(_))), "{edit:?}");
    }
    assert!(!edited.has_changes());

    let mut extended = model(&RADIO.replace("extendedTrims: 0", "extendedTrims: 1"));
    let edit = |value| FlightModeEdit::TrimValue(0, value);
    extended.edit_flight_mode(1, edit(-512), &T15).unwrap();
    assert!(extended.edit_flight_mode(1, edit(513), &T15).is_err());
}

#[test]
fn a_flight_mode_that_is_not_in_the_file_is_added() {
    let mut edited = model(RADIO);
    let edit = FlightModeEdit::TrimUse(1, TrimUse::Own);
    edited.edit_flight_mode(2, edit, &T15).unwrap();
    let added = "   2:\n      trim:\n         1:\n            mode: 4\n   3:\n";
    assert_eq!(
        text(&edited),
        RADIO.replacen("   3:\n      sw", &format!("{added}      sw"), 1)
    );
}

/// For FM1 to FM8, a variable that is 0 isn't the same as one that isn't there.
#[test]
fn tells_no_value_from_zero() {
    let original = model(RADIO);
    let same =
        |from, to| original.has_same_part(Part::FlightModes, &model(&RADIO.replace(from, to)));
    let zero = "         0:\n            val: 0\n";
    assert!(!same(zero, ""));
    assert!(same("         1:\n            val: 1025\n", ""));
    assert!(same("            mode: 0\n", ""));
    assert!(!same("            mode: 2\n", ""));
}

#[test]
fn tells_pressed_trims_from_other_changes() {
    let original = model(RADIO);
    let only_trims = |text: &str| {
        let other = model(text);
        let result = original.only_trims_differ(&other);
        assert_eq!(other.only_trims_differ(&original), result);
        result
    };
    let trimmed = RADIO.replace("value: 40", "value: 42");
    assert!(only_trims(&trimmed));
    assert!(only_trims(&trimmed.replace("value: -7", "value: 9")));
    // A trim that wasn't in the file yet.
    assert!(only_trims(&RADIO.replace(
        "            mode: 7\n",
        "            mode: 7\n            value: 3\n"
    )));
    assert!(!only_trims(RADIO));
    for (from, to) in [
        ("extendedTrims: 0", "extendedTrims: 1"),
        ("mode: 31", "mode: 18"),
        ("val: 30", "val: 31"),
        ("\"Launch\"", "\"Land\""),
        ("flightModeData:", "flightModeData:\n   x: 1"),
        ("other: 1", "timers:\n   0:\n      start: 5"),
    ] {
        assert!(RADIO.contains(from));
        assert!(!only_trims(&trimmed.replace(from, to)), "{to}");
    }
}

#[test]
fn undoes_what_the_radio_drops() {
    let sent = model(RADIO);
    let from_radio = RADIO
        .replace("SG0", "\"NONE\"")
        .replace("      futureSetting: 5\n", "")
        .replace("         1:\n            val: 1025\n", "");
    let mut radio = model(&from_radio.replace("val: 30", "val: 31"));
    radio.restore_lost_settings(&sent, &T15);
    assert!(text(&radio).contains("futureSetting: 5"));
    assert_eq!(radio.flight_modes(), sent.flight_modes());
    // Someone changed this on the radio.
    assert!(text(&radio).contains("val: 31"));
}

#[test]
fn unclear_flight_modes_are_left_alone() {
    for bad in [
        "   0:\n      trim: 5\n",
        "   0:\n      trim:\n         0:\n            mode: 1\n         0:\n            mode: 2\n",
        "   0:\n      trim:\n         x:\n            mode: 1\n",
        "   0:\n      gvars:\n         0:\n            val:\n               a: 1\n",
        "   0:\n      trim:\n      name: a\n      trim:\n         0:\n            mode: 1\n",
    ] {
        let mut model = model(&format!("flightModeData:\n{bad}"));
        assert!(model.problem(Part::FlightModes).is_some(), "{bad}");
        assert!(
            model
                .edit_flight_mode(0, FlightModeEdit::FadeIn(1), &T15)
                .is_err()
        );
    }
}

#[test]
fn a_radio_can_have_more_trims() {
    let mut sent = model(RADIO);
    let edit = FlightModeEdit::TrimValue(5, -9);
    sent.edit_flight_mode(0, edit, &TX16S_MK3).unwrap();
    assert_eq!(sent.flight_modes()[0].trims[5].value, -9);
    // A T15 has only four, so it drops the last two.
    let restored = |radio| {
        let mut from_radio = model(RADIO);
        from_radio.restore_lost_settings(&sent, radio);
        from_radio.flight_modes()[0].trims[5].value
    };
    assert_eq!(restored(&T15), -9);
    assert_eq!(restored(&TX16S_MK3), 0);

    // It comes back too if another trim was moved on the radio.
    let mut from_radio = model(RADIO);
    let edit = FlightModeEdit::TrimValue(1, 44);
    from_radio.edit_flight_mode(0, edit, &T15).unwrap();
    from_radio.restore_lost_settings(&sent, &T15);
    let trims = from_radio.flight_modes()[0].trims;
    assert_eq!((trims[1].value, trims[5].value), (44, -9));
    assert!(sent.only_trims_differ(&from_radio));
}
