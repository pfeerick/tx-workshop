// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const RADIO: &str = r#"semver: 3.1.0
customFn:
   0:
      swtch: "SA2"
      func: PLAY_TRACK
      def: "gear\x00\x00\x00\x00,1,1x"
      futureSetting: 5
   1:
      swtch: "L3"
      func: ADJUST_GVAR
      def: "0,Src,Thr,0"
   2:
      swtch: "ON"
      func: HAPTIC
      def: "2,0"
   5:
      swtch: "SB0"
      func: FUTURE
      def: "5,1"
gvars:
   0:
      min: 1014
      max: 974
screenData:
   0:
      LayoutId: Layout2P1
   1:
      LayoutId: Layout2P1
other: 1
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn read(function: &str, values: &str) -> (Action, bool) {
    let text =
        format!("customFn:\n  0:\n    swtch: ON\n    func: {function}\n    def: \"{values}\"\n");
    let first = model(&text).special_functions().remove(0);
    (first.action, first.enabled)
}

fn track(file: &str, repeat: Repeat) -> Action {
    let file = file.to_owned();
    Action::PlayTrack { file, repeat }
}

fn adjust(adjustment: Adjustment) -> Action {
    Action::AdjustVariable {
        variable: 0,
        adjustment,
    }
}

#[test]
fn reads_special_functions() {
    let functions = model(RADIO).special_functions();
    assert_eq!(functions.len(), SPECIAL_FUNCTIONS);
    let first = &functions[0];
    assert_eq!((first.number, first.enabled), (1, true));
    assert_eq!(first.switch, Switch::parse("SA2"));
    assert_eq!(first.action, track("gear", Repeat::Once));
    let thr = Source::parse("Thr");
    assert_eq!(functions[1].action, adjust(Adjustment::Percent(thr)));
    assert!(!functions[1].enabled);
    assert!(!functions[3].is_used());
    let (function, values) = ("FUTURE".into(), "5,1".into());
    assert_eq!(functions[5].action, Action::Unknown { function, values });
}

#[test]
fn reads_older_forms_as_the_radio_does() {
    let haptic = |repeat| Action::Haptic { pattern: 2, repeat };
    let script = |keep_running| Action::RunScript {
        file: "scr".into(),
        keep_running,
    };
    let vario = Action::Plain(PlainAction::Vario);
    for (function, values, action, enabled) in [
        ("HAPTIC", "2", haptic(Repeat::Once), true),
        ("HAPTIC", "2,0", haptic(Repeat::Once), true),
        ("HAPTIC", "2,5", haptic(Repeat::Every(5)), true),
        ("HAPTIC", "2,!1x", haptic(Repeat::OnceNotAtStart), true),
        ("HAPTIC", "2,0,0", haptic(Repeat::Once), false),
        ("HAPTIC", "2,1,", haptic(Repeat::Once), true),
        ("PLAY_SCRIPT", "scr", script(true), true),
        ("PLAY_SCRIPT", "scr,1x", script(false), true),
        ("PLAY_SCRIPT", "scr,0,On", script(true), false),
        ("LOGS", "10", Action::Log { interval: 10 }, true),
        // The first variable, whichever number it is.
        (
            "ADJUST_GVAR",
            "0,GVar,2,1",
            adjust(Adjustment::Variable {
                number: 0,
                inverted: false,
            }),
            true,
        ),
        ("VARIO", "", vario.clone(), false),
        ("VARIO", "1", vario, true),
        // A bracket in a file's name.
        (
            "PLAY_TRACK",
            "a(b,0,3",
            track("a(b", Repeat::Every(3)),
            false,
        ),
    ] {
        assert_eq!(
            read(function, values),
            (action, enabled),
            "{function} {values}"
        );
    }
    for (function, values) in [
        ("HAPTIC", "x,1,1x"),
        ("HAPTIC", "2,1,x"),
        ("PLAY_SOUND", "Xyz,1,1x"),
        ("OVERRIDE_CHANNEL", "5"),
        ("ADJUST_GVAR", "0,GVar,x,1"),
        ("ADJUST_GVAR", "0,Foo,2,1"),
        ("SET_TIMER", "Tmr4,1,1"),
        ("PUSH_CUST_SWITCH", "255,1,1"),
        ("RESET", ""),
    ] {
        let (action, _) = read(function, values);
        assert!(
            matches!(action, Action::Unknown { .. }),
            "{function} {values}"
        );
    }
}

fn every_kind_of_action() -> Vec<Action> {
    let source = || Source::parse("!Thr");
    let file = || "a b".to_owned();
    let mut actions = vec![
        Action::OverrideChannel {
            channel: 31,
            percent: -100,
        },
        Action::Trainer(TrainerControl::AllSticks),
        Action::Trainer(TrainerControl::Channels),
        Action::Reset(ResetTarget::Timer(3)),
        Action::Reset(ResetTarget::Flight),
        Action::Reset(ResetTarget::Telemetry),
        Action::Reset(ResetTarget::Trims),
        Action::Reset(ResetTarget::Sensor(59)),
        Action::SetTimer {
            timer: 2,
            seconds: MAX_TIMER,
        },
        adjust(Adjustment::Value(50)),
        adjust(Adjustment::Percent(source())),
        adjust(Adjustment::Raw(source())),
        adjust(Adjustment::Variable {
            number: 8,
            inverted: true,
        }),
        adjust(Adjustment::Step(-60)),
        Action::Volume(source()),
        Action::Backlight(source()),
        Action::PlayValue {
            source: source(),
            repeat: Repeat::Every(60),
        },
        Action::PlayMusic { file: file() },
        Action::RunScript {
            file: file(),
            keep_running: false,
        },
        Action::RunLights {
            file: file(),
            keep_running: true,
        },
        Action::Haptic {
            pattern: 3,
            repeat: Repeat::OnceNotAtStart,
        },
        Action::Log { interval: 255 },
        Action::ShowScreen {
            screen: 2,
            repeat: Repeat::Once,
        },
        Action::PressButton {
            button: 6,
            tenths: 255,
        },
        track("12345678", Repeat::Once),
    ];
    actions.extend(Stick::ALL.map(|stick| Action::Trainer(TrainerControl::Stick(stick))));
    actions.extend(
        Module::ALL
            .iter()
            .map(|module| Action::SetFailsafe(*module)),
    );
    actions.extend(PlainAction::ALL.iter().map(|action| Action::Plain(*action)));
    let sounds = Sound::ALL.iter().copied();
    let repeat = Repeat::Once;
    actions.extend(sounds.map(|sound| Action::PlaySound { sound, repeat }));
    actions
}

#[test]
fn every_action_reads_back() {
    let mut edited = model(RADIO);
    let switch = SpecialFunctionEdit::Switch(Switch::parse("SA0"));
    edited.edit_special_function(64, switch, &T15).unwrap();
    for action in every_kind_of_action() {
        for enabled in [true, false] {
            let edit = SpecialFunctionEdit::Action(action.clone());
            edited.edit_special_function(64, edit, &T15).unwrap();
            let edit = SpecialFunctionEdit::Enabled(enabled);
            edited.edit_special_function(64, edit, &T15).unwrap();
            let read = Model::from_bytes("model1.yml", edited.to_bytes());
            let last = read.special_functions().remove(63);
            assert_eq!((last.action, last.enabled), (action.clone(), enabled));
        }
    }
    assert_eq!(edited.changed_parts(), [Part::SpecialFunctions]);
}

#[test]
fn edits_change_only_their_own_lines() {
    use SpecialFunctionEdit::{Enabled, Switch as On};
    for (number, edit, from, to) in [
        (1, On(Switch::parse("!L3")), "\"SA2\"", "\"!L3\""),
        (2, Enabled(true), "Src,Thr,0", "Src,Thr,1"),
        (3, Enabled(false), "\"2,0\"", "\"2,0,1x\""),
        // Whether it is on stays as it was.
        (
            2,
            SpecialFunctionEdit::Action(adjust(Adjustment::Step(-1))),
            "Src,Thr,0",
            "IncDec,-1,0",
        ),
    ] {
        let mut model = model(RADIO);
        model.edit_special_function(number, edit, &T15).unwrap();
        assert_eq!(text(&model), RADIO.replacen(from, to, 1));
    }
    let mut added = model(RADIO);
    let vario = SpecialFunctionEdit::Action(Action::Plain(PlainAction::Vario));
    added
        .edit_special_function(4, On(Switch::parse("SC2")), &T15)
        .unwrap();
    added.edit_special_function(4, vario, &T15).unwrap();
    let functions = added.special_functions();
    assert!(functions[3].enabled && functions[3].is_used());
    added.clear_special_function(4).unwrap();
    assert_eq!(text(&added), RADIO);
}

#[test]
fn values_that_are_already_there_are_kept() {
    let mut model = model(RADIO);
    for function in model
        .special_functions()
        .into_iter()
        .filter(|f| f.is_used())
    {
        let known = !matches!(function.action, Action::Unknown { .. });
        for edit in [
            SpecialFunctionEdit::Switch(function.switch),
            SpecialFunctionEdit::Action(function.action),
        ] {
            model
                .edit_special_function(function.number, edit, &T15)
                .unwrap();
        }
        let edit = SpecialFunctionEdit::Enabled(function.enabled);
        assert_eq!(
            model
                .edit_special_function(function.number, edit, &T15)
                .is_ok(),
            known
        );
    }
    assert!(!model.has_changes());
}

#[test]
fn a_file_with_an_unusual_name_stays_until_it_is_changed() {
    let name = "h\u{f6}he and more";
    let old =
        format!("customFn:\n  0:\n    swtch: ON\n    func: PLAY_TRACK\n    def: \"{name},1,1x\"\n");
    let mut model = model(&old);
    let mut edit =
        |action| model.edit_special_function(1, SpecialFunctionEdit::Action(action), &T15);
    edit(track(name, Repeat::Every(5))).unwrap();
    edit(Action::PlayMusic { file: name.into() }).unwrap();
    assert!(edit(track("h\u{f6}he", Repeat::Once)).is_err());
    let script = Action::RunScript {
        file: name.into(),
        keep_running: true,
    };
    assert!(edit(script).is_err());
    let now = &model.special_functions()[0].action;
    assert_eq!(now.file(), Some((FileKind::Track, name)));
    assert_eq!(Action::None.file(), None);
}

#[test]
fn refuses_values_the_radio_would_not_take() {
    let every = Repeat::Every;
    let bad = || Source::parse("a b");
    let actions = [
        Action::None,
        Action::Unknown {
            function: "BIND".into(),
            values: "1".into(),
        },
        Action::OverrideChannel {
            channel: 32,
            percent: 0,
        },
        Action::OverrideChannel {
            channel: 0,
            percent: 101,
        },
        Action::Reset(ResetTarget::Timer(0)),
        Action::Reset(ResetTarget::Sensor(60)),
        Action::SetTimer {
            timer: 4,
            seconds: 0,
        },
        Action::SetTimer {
            timer: 1,
            seconds: MAX_TIMER + 1,
        },
        Action::AdjustVariable {
            variable: 9,
            adjustment: Adjustment::Value(0),
        },
        adjust(Adjustment::Value(51)),
        adjust(Adjustment::Step(61)),
        adjust(Adjustment::Raw(bad())),
        adjust(Adjustment::Variable {
            number: 9,
            inverted: false,
        }),
        Action::Volume(bad()),
        track("123456789", Repeat::Once),
        track("a,b", Repeat::Once),
        track("a", every(0)),
        track("a", every(61)),
        Action::Haptic {
            pattern: 4,
            repeat: Repeat::Once,
        },
        Action::Log { interval: 0 },
        Action::ShowScreen {
            screen: 0,
            repeat: Repeat::Once,
        },
        Action::ShowScreen {
            screen: 3,
            repeat: Repeat::Once,
        },
        Action::PressButton {
            button: 0,
            tenths: 1,
        },
        Action::PressButton {
            button: 7,
            tenths: 1,
        },
    ];
    let mut edited = model(RADIO);
    let mut edits: Vec<_> = actions.map(SpecialFunctionEdit::Action).into();
    edits.push(SpecialFunctionEdit::Switch(Switch::NONE));
    for edit in edits {
        let result = edited.edit_special_function(1, edit.clone(), &T15);
        assert!(matches!(result, Err(Error::BadValue(_))), "{edit:?}");
    }
    for number in [0, 4, 65] {
        let edit = SpecialFunctionEdit::Enabled(true);
        assert!(edited.edit_special_function(number, edit, &T15).is_err());
    }
    assert!(!edited.has_changes());

    let mut extended = model(&RADIO.replace("other: 1", "extendedLimits: 1"));
    let action = Action::OverrideChannel {
        channel: 0,
        percent: -150,
    };
    let edit = SpecialFunctionEdit::Action(action);
    extended.edit_special_function(1, edit, &T15).unwrap();
}

/// The simulated GX12 offers 0 to 4, whichever telemetry screens are set up. There
/// and on the X9D+ 2019, 0 goes back to the main screen (2026-12-28).
#[test]
fn shows_telemetry_screens_on_radios_without_colour() {
    let show = |model: &str, screen, radio| {
        let action = Action::ShowScreen {
            screen,
            repeat: Repeat::Once,
        };
        let mut model = self::model(model);
        let edit = SpecialFunctionEdit::Action(action);
        model.edit_special_function(1, edit, radio).is_ok()
    };
    let main = RADIO.replace("other: 1", "screenData:\n   0:\n      LayoutId: Layout1x1");
    let wide = RadioType::for_board("x9d+2019").unwrap();
    for radio in [&GX12, wide] {
        assert_eq!(radio.screens_to_show(None), 0..=4);
        for text in [RADIO, &main] {
            assert!((0..=4).all(|screen| show(text, screen, radio)));
            assert!(!show(text, 5, radio));
        }
    }
    assert_eq!(T15.screens_to_show(None), 1..=10);
    assert!(show(&main, 1, &T15) && !show(&main, 0, &T15) && !show(&main, 2, &T15));
}

#[test]
fn undoes_what_the_radio_drops() {
    let sent = RADIO
        .replace("\"SA2\"", "\"SI2\"")
        .replace("0,Src,Thr,0", "0,Src,SL1,0");
    let sent = model(&sent);
    let first = &RADIO[RADIO.find("   0:").unwrap()..RADIO.find("   1:").unwrap()];
    let from_radio = RADIO
        .replacen(first, "", 1)
        .replace("0,Src,Thr,0", "0,Src,NONE,0")
        .replace("2,0", "2,1,1x")
        .replace("FUTURE", "OVERRIDE_CHANNEL")
        .replace("5,1", "5,1,1");
    let mut radio = model(&from_radio);
    radio.restore_lost_settings(&sent, &T15);
    assert!(radio.has_same_part(Part::SpecialFunctions, &sent));
    assert_eq!(radio.special_functions(), sent.special_functions());
    // Someone changed this on the radio.
    let mut radio = model(&from_radio.replace("5,1,1", "5,1,0"));
    radio.restore_lost_settings(&sent, &T15);
    let action = Action::OverrideChannel {
        channel: 5,
        percent: 1,
    };
    assert_eq!(radio.special_functions()[5].action, action);
}

#[test]
fn offers_what_the_radio_has() {
    let offers = |settings: &str, action: &Action| {
        let settings = RadioSettings::from_bytes(settings.as_bytes());
        settings.hardware().offers(action)
    };
    let plain = |action| Action::Plain(action);
    let lights = Action::RunLights {
        file: "police".into(),
        keep_running: true,
    };
    for (action, t15, mk3) in [
        (plain(PlainAction::Test), false, false),
        (plain(PlainAction::RangeCheck), false, false),
        (plain(PlainAction::Bind), false, false),
        (plain(PlainAction::DisableAmplifier), true, false),
        (plain(PlainAction::DisableTouch), true, true),
        (plain(PlainAction::DisableKeys), false, false),
        (lights, false, true),
        (
            Action::PressButton {
                button: 1,
                tenths: 5,
            },
            true,
            true,
        ),
        (Action::None, true, true),
    ] {
        assert_eq!(offers("board: t15\n", &action), t15, "{action:?}");
        assert_eq!(offers("board: tx16smk3\n", &action), mk3, "{action:?}");
    }
    let locked = "board: t15\nkeyLockEnabled: 1\n";
    assert!(offers(locked, &plain(PlainAction::DisableKeys)));
}
