// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const RADIO: &str = r#"semver: 3.1.0
header:
   name: "Glider"
   bitmap: "wing.png"
   labels: "Slope,F3F"
   modelId:
      0:
         val: 4
trimInc: -1
displayTrims: 2
extendedTrims: 1
throttleReversed: 1
thrTraceSrc: ch(2)
thrTrim: 1
thrTrimSw: 3
jitterFilter: "OFF"
beepANACenter: 2068
disableThrottleWarning: 1
enableCustomThrottleWarning: 1
customThrottleWarningPosition: -40
displayChecklist: 1
checklistInteractive: 1
potsWarnMode: WARN_MANUAL
potsWarnEnabled: 2
switchWarning:
   SA:
      pos: up
   SB:
      pos: mid
   SW2:
      pos: down
potsWarnPosition:
   1:
      val: -64
customSwitches:
   SW1:
      type: 2POS
      group: 1
      start: START_PREVIOUS
      state: 1
      name: "Mot"
   SW2:
      type: 2POS
      group: 1
      start: START_PREVIOUS
      state: 0
      name: ""
   SW3:
      type: TOGGLE
      group: 2
      start: START_OFF
      state: 0
      name: ""
   SW4:
      type: GLOBAL
      group: 1
      start: START_ON
      state: 0
      name: ""
   SW5:
      type: LATER
      group: 9
      start: LATER
      state: 0
      name: ""
cfsGroupOn:
   0:
      v: 0
   1:
      v: 1
futureSetting: 5
"#;
const NEW: &str = "semver: 3.1.0\nheader:\n   name: \"New\"\n";

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn t15() -> RadioSettings {
    RadioSettings::from_bytes(b"board: t15\n")
}

/// The model with some of its text replaced.
fn with(changes: &[(&str, &str)]) -> String {
    changes.iter().fold(RADIO.to_owned(), |text, (old, new)| {
        assert!(text.contains(old), "{old}");
        text.replacen(old, new, 1)
    })
}

#[test]
fn reads_the_main_settings() {
    let setup = model(RADIO).setup(&T15);
    assert_eq!(setup.name, "Glider");
    assert_eq!(setup.picture, "wing.png");
    assert_eq!(setup.labels, ["Slope", "F3F"]);
    assert_eq!(setup.trim_step, Some(TrimStep::ExtraFine));
    assert_eq!(setup.trim_display, Some(TrimDisplay::Always));
    assert!(setup.extended_trims && setup.throttle_reversed && setup.trims_idle_only);
    assert_eq!(setup.throttle_source.to_string(), "ch(2)");
    assert_eq!(setup.throttle_trim, Some(Stick::Aileron));
    assert_eq!(setup.stick_filter, Some(StickFilter::Off));
    // The bit for 2048 isn't a control of this radio.
    let beeps = [
        SourceKind::Stick(Stick::Throttle),
        SourceKind::Knob(Knob::P1),
    ];
    assert_eq!(setup.center_beeps, beeps);

    let setup = model(NEW).setup(&T15);
    assert!(setup.labels.is_empty() && setup.center_beeps.is_empty());
    assert_eq!(setup.picture, "");
    assert_eq!(setup.trim_step, Some(TrimStep::Fine));
    assert_eq!(setup.trim_display, Some(TrimDisplay::Never));
    assert!(!setup.extended_trims && !setup.throttle_reversed && !setup.trims_idle_only);
    assert_eq!(setup.throttle_source.to_string(), "Thr");
    assert_eq!(setup.throttle_trim, Some(Stick::Throttle));
    assert_eq!(setup.stick_filter, Some(StickFilter::Radio));

    let unknown = "trimInc: 7\ndisplayTrims: 9\nthrTrimSw: 4\njitterFilter: LATER\n";
    let setup = model(unknown).setup(&T15);
    assert_eq!((setup.trim_step, setup.trim_display), (None, None));
    assert_eq!((setup.throttle_trim, setup.stick_filter), (None, None));
}

#[test]
fn edits_the_main_settings() {
    let edits = [
        SetupEdit::Name("Fifteen letters".into()),
        SetupEdit::Picture("14 letters.png".into()),
        SetupEdit::Labels(vec!["Fun".into(), "Old one".into()]),
        SetupEdit::TrimStep(TrimStep::Exponential),
        SetupEdit::TrimDisplay(TrimDisplay::AfterChange),
        SetupEdit::ExtendedTrims(true),
        SetupEdit::ThrottleReversed(true),
        SetupEdit::ThrottleSource(Source::parse("P2")),
        SetupEdit::TrimsIdleOnly(true),
        SetupEdit::ThrottleTrim(Stick::Rudder),
        SetupEdit::StickFilter(StickFilter::On),
        SetupEdit::CenterBeep(SourceKind::Stick(Stick::Aileron), true),
        SetupEdit::CenterBeep(SourceKind::Knob(Knob::P2), true),
    ];
    let mut edited = model(NEW);
    for edit in edits.clone() {
        edited.edit_setup(edit, &T15).unwrap();
    }
    assert_eq!(edited.changed_parts(), [Part::FlightModes, Part::Setup]);
    let again = model(&text(&edited)).setup(&T15);
    assert_eq!(again, edited.setup(&T15));
    assert_eq!(again.name, "Fifteen letters");
    assert_eq!(again.picture, "14 letters.png");
    assert_eq!(again.labels, ["Fun", "Old one"]);
    assert_eq!(again.trim_step, Some(TrimStep::Exponential));
    assert_eq!(again.trim_display, Some(TrimDisplay::AfterChange));
    assert!(again.extended_trims && again.throttle_reversed && again.trims_idle_only);
    assert_eq!(again.throttle_source.to_string(), "P2");
    assert_eq!(again.throttle_trim, Some(Stick::Rudder));
    assert_eq!(again.stick_filter, Some(StickFilter::On));
    assert_eq!(again.center_beeps.len(), 2);

    // Setting what is there already changes nothing.
    let before = text(&edited);
    let mut edited = model(&text(&edited));
    for edit in edits {
        edited.edit_setup(edit, &T15).unwrap();
    }
    assert!(!edited.has_changes());
    assert_eq!(text(&edited), before);

    // Only the one line changes, and beeps that the radio doesn't know stay.
    let mut one = model(RADIO);
    let beep = SetupEdit::CenterBeep(SourceKind::Knob(Knob::P1), false);
    one.edit_setup(beep, &T15).unwrap();
    assert_eq!(
        text(&one),
        with(&[("beepANACenter: 2068", "beepANACenter: 2052")])
    );
}

#[test]
fn refuses_main_settings_that_the_radio_does_not_offer() {
    let mut model = model(RADIO);
    for edit in [
        SetupEdit::Name("Sixteen letters!".into()),
        SetupEdit::Name("é".into()),
        SetupEdit::Picture("fifteen_let.png".into()),
        SetupEdit::Picture("é.png".into()),
        SetupEdit::Picture("wing".into()),
        SetupEdit::Picture("wing.gif".into()),
        SetupEdit::Labels(vec!["a:b".into()]),
        SetupEdit::Label("a:b".into(), true),
        SetupEdit::Labels(vec![String::new()]),
        SetupEdit::ThrottleSource(Source::parse("Ail")),
        SetupEdit::ThrottleSource(Source::parse("!Thr")),
        SetupEdit::ThrottleSource(Source::parse("SL1")),
        SetupEdit::CenterBeep(SourceKind::Knob(Knob::SL1), true),
        SetupEdit::CenterBeep(SourceKind::Channel(0), true),
    ] {
        assert!(model.edit_setup(edit.clone(), &T15).is_err(), "{edit:?}");
    }
    assert!(!model.has_changes());
    let settings = t15();
    let choices = throttle_source_choices(settings.hardware());
    assert_eq!(choices.len(), 1 + 2 + 32);
    for choice in choices {
        model
            .edit_setup(SetupEdit::ThrottleSource(choice), &T15)
            .unwrap();
    }
}

#[test]
fn reads_and_edits_the_checks() {
    let settings = t15();
    let hardware = settings.hardware();
    let checks = model(RADIO).checks(hardware);
    assert!(!checks.throttle && checks.has_throttle_place);
    assert_eq!(checks.throttle_place, -40);
    assert!(checks.shows_checklist && checks.has_boxes);
    assert_eq!(checks.knob_checks, Some(KnobChecks::On));
    let knobs: Vec<_> = (checks.knobs.iter())
        .map(|check| (check.knob, check.is_checked, check.place))
        .collect();
    assert_eq!(knobs, [(Knob::P1, false, 0), (Knob::P2, true, -64)]);
    // SF springs back, so the radio doesn't check it.
    let switches: Vec<_> = (checks.switches.iter())
        .map(|(switch, position)| (switch.to_string(), *position))
        .collect();
    let names: Vec<_> = switches.iter().map(|(name, _)| name.as_str()).collect();
    let all = "SA SB SC SD SE SW1 SW2 SW3 SW4 SW5 SW6";
    assert_eq!(names.join(" "), all);
    assert_eq!(switches[0].1, Some(Position::Up));
    assert_eq!(switches[1].1, Some(Position::Middle));
    assert_eq!((switches[2].1, switches[6].1), (None, Some(Position::Down)));

    let new = model(NEW).checks(hardware);
    assert!(new.throttle && !new.has_throttle_place && !new.shows_checklist);
    assert_eq!(new.knob_checks, Some(KnobChecks::Off));
    assert!(new.switches.iter().all(|(_, position)| position.is_none()));

    let mut edited = model(NEW);
    let switch = CheckedSwitch::Switch;
    let edits = [
        CheckEdit::Throttle(false),
        CheckEdit::HasThrottlePlace(true),
        CheckEdit::ThrottlePlace(100),
        CheckEdit::Switch(switch(SwitchLetter::C), Some(Position::Middle)),
        CheckEdit::Switch(CheckedSwitch::Button(6), Some(Position::Up)),
        CheckEdit::KnobChecks(KnobChecks::On),
        CheckEdit::Knob(Knob::P1, true),
        CheckEdit::KnobPlace(Knob::P1, KNOB_CHECK_STEPS),
        CheckEdit::ShowsChecklist(true),
        CheckEdit::HasBoxes(true),
    ];
    for edit in edits {
        edited.edit_check(edit, hardware).unwrap();
    }
    assert_eq!(edited.changed_parts(), [Part::Checks]);
    let read = model(&text(&edited)).checks(hardware);
    assert_eq!(read, edited.checks(hardware));
    assert_eq!((read.throttle, read.throttle_place), (false, 100));
    assert_eq!(read.switches[2].1, Some(Position::Middle));
    assert_eq!(read.switches[10].1, Some(Position::Up));
    assert_eq!((read.knobs[0].is_checked, read.knobs[0].place), (true, 64));
    let mut edited = model(&text(&edited));
    for edit in edits {
        edited.edit_check(edit, hardware).unwrap();
    }
    assert!(!edited.has_changes());

    // A switch that is no longer checked is left out, as the radio does.
    let mut one = model(RADIO);
    let edit = CheckEdit::Switch(switch(SwitchLetter::B), None);
    one.edit_check(edit, hardware).unwrap();
    let expected = with(&[("   SB:\n      pos: mid\n", "")]);
    assert_eq!(text(&one), expected);

    for edit in [
        CheckEdit::ThrottlePlace(101),
        CheckEdit::Switch(switch(SwitchLetter::F), Some(Position::Up)),
        CheckEdit::Switch(switch(SwitchLetter::G), Some(Position::Up)),
        CheckEdit::Switch(switch(SwitchLetter::E), Some(Position::Middle)),
        CheckEdit::Switch(CheckedSwitch::Button(1), Some(Position::Middle)),
        CheckEdit::Switch(CheckedSwitch::Button(7), Some(Position::Up)),
        CheckEdit::Knob(Knob::SL1, true),
        CheckEdit::KnobPlace(Knob::P1, 65),
    ] {
        assert!(one.edit_check(edit, hardware).is_err(), "{edit:?}");
    }
    assert_eq!(text(&one), expected);
}

/// With automatic checks, the radio stores where its knobs are each time it
/// saves the model.
#[test]
fn leaves_automatic_knob_places_to_the_radio() {
    let settings = t15();
    let automatic = with(&[("WARN_MANUAL", "WARN_AUTO")]);
    let mut mine = model(&automatic);
    let edit = CheckEdit::KnobPlace(Knob::P1, 5);
    assert!(mine.edit_check(edit, settings.hardware()).is_err());

    let simulated = model(&automatic.replace("val: -64", "val: 30"));
    assert!(mine.has_same_part(Part::Checks, &simulated));
    mine.replace_part(Part::Checks, &simulated).unwrap();
    assert!(!mine.has_changes());

    let by_hand = model(&with(&[("val: -64", "val: 30")]));
    assert!(!model(RADIO).has_same_part(Part::Checks, &by_hand));
    assert!(!mine.has_same_part(Part::Checks, &by_hand));
}

/// The radio leaves out every switch that comes after one that it doesn't have.
#[test]
fn a_missing_switch_does_not_lose_the_others() {
    let settings = t15();
    let hardware = settings.hardware();
    let sent = with(&[("   SB:\n", "   SI:\n      pos: up\n   SB:\n")]);
    let saved = with(&[
        ("   SB:\n      pos: mid\n", ""),
        ("   SW2:\n      pos: down\n", ""),
    ]);
    let mut restored = model(&saved);
    restored.restore_lost_settings(&model(&sent), &T15);
    assert!(restored.has_same_part(Part::Checks, &model(&sent)));
    // Without such a switch, it was the person who took them out on the radio.
    let mut kept = model(&saved);
    kept.restore_lost_settings(&model(RADIO), &T15);
    assert_eq!(text(&kept), saved);

    let mut edited = model(&sent);
    let check = CheckedSwitch::Switch(SwitchLetter::C);
    let edit = CheckEdit::Switch(check, Some(Position::Down));
    edited.edit_check(edit, hardware).unwrap();
    let text = text(&edited);
    let at = |name: &str| text.find(&format!("   {name}:\n      pos")).unwrap();
    assert!(at("SB") < at("SI") && at("SC") < at("SI") && at("SW2") < at("SI"));
    assert_eq!(text.matches("pos: ").count(), 5);
}

#[test]
fn reads_and_edits_buttons() {
    let mut buttons = model(RADIO);
    assert_eq!(buttons.always_on_groups(), [true, false, false]);
    let read = buttons.buttons(&T15);
    assert_eq!(read.len(), 6);
    assert_eq!((read[0].number, read[0].name.as_str()), (1, "Mot"));
    assert_eq!(read[0].start, Some(ButtonStart::Previous));
    assert_eq!(read[2].kind, Some(ButtonKind::Toggle));
    assert_eq!(read[3].kind, Some(ButtonKind::Radio));
    assert_eq!(
        (read[4].kind, read[4].group, read[4].start),
        (None, None, None)
    );
    // One that isn't in the file.
    assert_eq!(read[5].kind, Some(ButtonKind::TwoPositions));
    assert_eq!(
        (read[5].group, read[5].start),
        (Some(1), Some(ButtonStart::Off))
    );
    let new = model(NEW).buttons(&T15);
    assert_eq!(new[0].start, Some(ButtonStart::On));
    assert_eq!(model(NEW).always_on_groups(), [true, false, false]);

    let starts = |model: &Model| -> Vec<_> {
        let buttons = model.buttons(&T15);
        buttons.iter().map(|button| button.start.unwrap()).collect()
    };
    use ButtonStart::{Off, On, Previous};
    let mut new = model(NEW);
    // The others in the group follow.
    new.edit_button(2, ButtonEdit::Start(Previous), &T15)
        .unwrap();
    assert_eq!(starts(&new), [Previous; 6]);
    new.edit_button(3, ButtonEdit::Start(On), &T15).unwrap();
    assert_eq!(starts(&new), [Off, Off, On, Off, Off, Off]);
    new.edit_button(1, ButtonEdit::Start(On), &T15).unwrap();
    assert_eq!(starts(&new), [On, Off, Off, Off, Off, Off]);
    // Outside a group, each has its own.
    new.edit_button(4, ButtonEdit::Group(0), &T15).unwrap();
    new.edit_button(4, ButtonEdit::Start(On), &T15).unwrap();
    assert_eq!(starts(&new), [On, Off, Off, On, Off, Off]);
    // Coming back, it fits in with the group.
    new.edit_button(4, ButtonEdit::Group(1), &T15).unwrap();
    assert_eq!(starts(&new), [On, Off, Off, Off, Off, Off]);
    assert_eq!(new.changed_parts(), [Part::Buttons]);
    assert_eq!(model(&text(&new)).buttons(&T15), new.buttons(&T15));

    // A group where one stays on can't have a button that is only held.
    let toggle = ButtonEdit::Kind(ButtonKind::Toggle);
    assert!(new.edit_button(5, toggle.clone(), &T15).is_err());
    new.set_always_on(1, false, &T15).unwrap();
    new.edit_button(5, toggle, &T15).unwrap();
    assert!(new.set_always_on(1, true, &T15).is_err());
    assert!(!new.always_on_groups()[0]);
    assert!(new.set_always_on(0, true, &T15).is_err());
    assert!(new.set_always_on(4, true, &T15).is_err());

    for (number, edit) in [
        (0, ButtonEdit::Name("A".into())),
        (7, ButtonEdit::Name("A".into())),
        (1, ButtonEdit::Name("Four".into())),
        (1, ButtonEdit::Group(4)),
        (3, ButtonEdit::Group(1)),
    ] {
        let result = buttons.edit_button(number, edit.clone(), &T15);
        assert!(result.is_err(), "{edit:?}");
    }
    buttons.set_always_on(1, true, &T15).unwrap();
    let same = ButtonEdit::Kind(ButtonKind::TwoPositions);
    buttons.edit_button(1, same, &T15).unwrap();
    assert!(!buttons.has_changes());
    buttons
        .edit_button(1, ButtonEdit::Name("Gr".into()), &T15)
        .unwrap();
    assert_eq!(text(&buttons), with(&[("\"Mot\"", "\"Gr\"")]));
}

/// A radio with colored buttons adds the usual colors to a new model.
#[test]
fn usual_button_colors_are_not_a_change() {
    let colors = |on: u8, off: u8| {
        model(&format!(
            "{NEW}customSwitches:\n   SW2:\n      type: 2POS\n      onColorLuaOverride: OFF\n      \
             onColor:\n         r: {on}\n         g: 255\n         b: 255\n      offColor:\n         \
             r: {off}\n         g: 0\n         b: 0\n"
        ))
    };
    assert!(model(NEW).has_same_part(Part::Buttons, &colors(255, 0)));
    assert!(!model(NEW).has_same_part(Part::Buttons, &colors(0, 0)));
    assert!(!model(NEW).has_same_part(Part::Buttons, &colors(255, 9)));
}

#[test]
fn edits_button_colors() {
    let mk3 = RadioType::for_board("tx16smk3").unwrap();
    let mut new = model(NEW);
    let colors = |model: &Model, radio| {
        let button = model.buttons(radio)[1].clone();
        (button.on_colour, button.off_colour)
    };
    assert_eq!(colors(&new, &T15), (None, None));
    assert!(new.edit_button(2, ButtonEdit::OnColour(1), &T15).is_err());
    assert_eq!(colors(&new, mk3), (Some(0xFF_FFFF), Some(0)));
    new.edit_button(2, ButtonEdit::OnColour(0xFF_FFFF), mk3)
        .unwrap();
    assert!(!new.has_changes());
    assert!(
        new.edit_button(2, ButtonEdit::OnColour(1 << 24), mk3)
            .is_err()
    );
    new.edit_button(2, ButtonEdit::OnColour(0xFF_80_00), mk3)
        .unwrap();
    new.edit_button(2, ButtonEdit::OffColour(0x00_00_09), mk3)
        .unwrap();
    assert!(text(&new).contains("onColor:\n         r: 255\n         g: 128\n         b: 0\n"));
    // Another radio's file can have them too.
    let again = model(&text(&new));
    assert_eq!(colors(&again, &T15), (Some(0xFF_80_00), Some(9)));
    assert_eq!(new.changed_parts(), [Part::Buttons]);
}

/// Whether a button is on isn't a setting.
#[test]
fn a_pressed_button_is_not_a_change() {
    let mut mine = model(RADIO);
    let pressed = model(&with(&[("state: 1", "state: 0")]));
    assert!(mine.has_same_part(Part::Buttons, &pressed));
    mine.replace_part(Part::Buttons, &pressed).unwrap();
    assert!(!mine.has_changes());
}

#[test]
fn a_picture_that_is_already_there_stays() {
    // Older files fill the name up. The picture doesn't have to be on the card,
    // and its name can be one that the radio can't use.
    for name in [
        "wing.png\\x00\\x00",
        "h\\xC3\\xB6he.png",
        "a very long name.png",
    ] {
        let text = with(&[("wing.png", name)]);
        let mut model = model(&text);
        let now = model.setup(&T15).picture;
        for radio in [&T15, &GX12] {
            let edit = SetupEdit::Picture(now.clone());
            model.edit_setup(edit, radio).unwrap();
        }
        assert_eq!(self::text(&model), text);
        model
            .edit_setup(SetupEdit::Picture(String::new()), &T15)
            .unwrap();
        assert_eq!(self::text(&model), with(&[("wing.png", "")]));
    }
}

#[test]
fn a_picture_fits_the_radio() {
    let x9e = RadioType::for_board("x9e").unwrap();
    let picture = |name: &str| SetupEdit::Picture(name.into());
    let mut model = model(NEW);
    model.edit_setup(picture("tenletters"), x9e).unwrap();
    assert!(model.edit_setup(picture("wing.png"), &GX12).is_err());
    assert!(model.edit_setup(picture("elevenlette"), x9e).is_err());
    assert!(model.edit_setup(picture("wing.bmp"), x9e).is_err());
    model.edit_setup(picture("wing.2"), x9e).unwrap();
    model.edit_setup(picture(""), &GX12).unwrap();

    // The radio cuts off a longer one.
    let sent = "header:\n   name: \"A\"\n   bitmap: \"abcdefghijk.png\"\n";
    for (radio, end) in [(&T15, "defghijk.pn"), (x9e, "defghij")] {
        let saved = self::model(&sent.replace("defghijk.png", end));
        let mut restored = saved.clone();
        restored.restore_lost_settings(&self::model(sent), radio);
        assert_eq!(restored.differences(&self::model(sent)), [], "{end}");
        let mut other = self::model(&sent.replace("abcdefghijk", "other"));
        other.restore_lost_settings(&self::model(sent), radio);
        assert_eq!(other.setup(radio).picture, "other.png");
    }
}

#[test]
fn restores_what_the_radio_changes() {
    let sent = model(&with(&[
        ("\"Glider\"", "\"A name of 20 letters\""),
        ("ch(2)", "SL1"),
        ("\"Mot\"", "\"Motor\""),
    ]));
    let saved = with(&[
        ("\"Glider\"", "\"A name of 20 le\""),
        ("ch(2)", "Thr"),
        (
            "LATER\n      group: 9\n      start: LATER",
            "NONE\n      group: 1\n      start: START_OFF",
        ),
        ("state: 1", "state: 0"),
    ]);
    let mut untouched = model(&saved);
    untouched.restore_lost_settings(&sent, &T15);
    assert!(
        untouched.differences(&sent).is_empty(),
        "{}",
        text(&untouched)
    );

    // What the person changed on the radio stays.
    let mut changed = model(&with(&[("\"Glider\"", "\"Plane\""), ("ch(2)", "ch(5)")]));
    changed.restore_lost_settings(&sent, &T15);
    let setup = changed.setup(&T15);
    assert_eq!(
        (
            setup.name.as_str(),
            setup.throttle_source.to_string().as_str()
        ),
        ("Plane", "ch(5)")
    );
}

#[test]
fn leaves_an_older_form_alone() {
    let settings = t15();
    for (old, part) in [
        ("switchWarningState: AuB-Cd\n", Part::Checks),
        ("functionSwitchConfig: 5\n", Part::Buttons),
    ] {
        let mut model = model(&format!("{NEW}{old}"));
        let problem = model.problem(part).map(|problem| problem.kind);
        assert_eq!(problem, Some(ProblemKind::OlderFormat));
        assert!(
            model.edit_button(1, ButtonEdit::Group(2), &T15).is_err() == (part == Part::Buttons)
        );
        let edit = CheckEdit::Throttle(false);
        let result = model.edit_check(edit, settings.hardware());
        assert!(result.is_err() == (part == Part::Checks));
        assert!(text(&model).contains(old));
    }
    let empty = model(&format!("{NEW}switchWarningState: \"\"\n"));
    assert!(empty.problem(Part::Checks).is_none());
}

/// What the simulated GX12 did with these (2026-12-27).
#[test]
fn a_switch_can_be_a_button() {
    let text_with = |switches: &str| format!("{NEW}customSwitches:\n{switches}");
    let mut new = model(NEW);
    let buttons = new.buttons(&GX12);
    let switches: Vec<_> = buttons.iter().map(|button| button.switch).collect();
    let (a, d) = (Some(SwitchLetter::A), Some(SwitchLetter::D));
    assert_eq!(switches, [None, None, None, None, None, None, d, a]);
    let usual = &buttons[7];
    assert_eq!((usual.number, usual.kind), (8, Some(ButtonKind::Radio)));
    assert_eq!(
        (usual.group, usual.start),
        (Some(0), Some(ButtonStart::Previous))
    );
    // The radio writes them all out, which changes nothing.
    let written = "   SA:\n      name: \"\"\n      type: GLOBAL\n      group: 0\n      \
                   start: START_PREVIOUS\n      state: 1\n";
    assert_eq!(model(&text_with(written)).differences(&new), []);

    let kind = ButtonEdit::Kind(ButtonKind::TwoPositions);
    new.edit_button(8, kind.clone(), &GX12).unwrap();
    new.edit_button(8, ButtonEdit::Start(ButtonStart::On), &GX12)
        .unwrap();
    new.edit_button(8, ButtonEdit::Name("Arm".into()), &GX12)
        .unwrap();
    assert!(new.edit_button(9, kind.clone(), &GX12).is_err());
    assert!(model(NEW).edit_button(8, kind, &T15).is_err());
    let written = text(&new);
    assert!(written.contains("   SA:\n      type: 2POS\n"), "{written}");
    assert_eq!(model(&written).buttons(&GX12), new.buttons(&GX12));

    // The model's name for it wins over the radio's, unless it says to use that.
    let radio = b"board: t15\nswitchConfig:\n   SA:\n      name: \"Old\"\n";
    let radio = RadioSettings::from_bytes(radio);
    let name = |model: &Model| {
        let names = model.source_names(radio.names());
        names
            .get(&SourceKind::Switch(SwitchLetter::A))
            .map(str::to_owned)
    };
    assert_eq!(name(&new).as_deref(), Some("Arm"));
    new.edit_button(8, ButtonEdit::Kind(ButtonKind::Radio), &GX12)
        .unwrap();
    assert_eq!(name(&new).as_deref(), Some("Old"));
}

/// A simulated GX12 cut these names off like this (2026-12-27).
#[test]
fn radios_without_colour_cut_names_off() {
    let sent = "limitData:\n   0:\n      name: \"ABCDEF\"\ninputNames:\n   0:\n      val: \
                \"ABCD\"\nflightModeData:\n   1:\n      name: \"ABCDEFGHIJ\"\n";
    let saved = sent
        .replace("ABCDEFGHIJ", "ABCDEF")
        .replace("\"ABCDEF\"\ninput", "\"ABCD\"\ninput")
        .replace("\"ABCD\"\nflight", "\"ABC\"\nflight");
    let mut restored = model(&saved);
    restored.restore_lost_settings(&model(sent), &GX12);
    assert_eq!(restored.differences(&model(sent)), []);
    let mut other = model(&saved);
    other.restore_lost_settings(&model(sent), &T15);
    assert_ne!(other.differences(&model(sent)), []);

    let mut modes = model(NEW);
    let name = FlightModeEdit::Name("Landing".into());
    assert!(modes.edit_flight_mode(1, name.clone(), &GX12).is_err());
    modes.edit_flight_mode(1, name, &T15).unwrap();
}

/// The simulated GX12 did nothing with the second line (2026-12-27).
#[test]
fn a_mix_without_a_source_can_stop_the_others() {
    let mixes = |first: &str| {
        let lines = format!(" -\n   srcRaw: {first}\n -\n   destCh: 1\n   srcRaw: MAX\n");
        model(&format!("mixData:\n{lines}"))
    };
    for source in ["NONE", "P3"] {
        let unreached = mixes(source).unreached_mixes(&GX12);
        assert_eq!(unreached.len(), 1, "{source}");
        assert_eq!(unreached[0].channel, Some(1));
        assert_eq!(mixes(source).unreached_mixes(&T15), []);
    }
    for source in ["P2", "gv(14)", "tele(59)"] {
        assert_eq!(mixes(source).unreached_mixes(&GX12), [], "{source}");
    }
}

#[test]
fn names_the_settings_that_differ() {
    let own = model(RADIO);
    let other = model(&with(&[
        ("bitmap: \"wing.png\"", "bitmap: \"\""),
        ("val: 4", "val: 5"),
        ("trimInc: -1", "trimInc: 2"),
        ("semver: 3.1.0", "semver: 3.2.0"),
        ("name: \"Glider\"", "name: \"Glider\"\n   later: 3"),
        ("state: 1", "state: 0"),
    ]));
    let expected = [
        "header.bitmap",
        "header.later",
        "header.modelId.0.val",
        "trimInc",
    ];
    assert_eq!(own.different_settings(Part::Setup, &other), expected);
    assert_eq!(other.different_settings(Part::Setup, &own), expected);
    let none: [&str; 0] = [];
    for part in [Part::Mixes, Part::Buttons] {
        assert_eq!(own.different_settings(part, &other), none);
    }
    let mixes = model("mixData:\n -\n   destCh: 1\n");
    assert_eq!(own.different_settings(Part::Mixes, &mixes), ["mixData"]);
}
