// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const RADIO: &str = r#"semver: 3.1.0
timers:
   0:
      start: 300
      swtch: "SA2"
      value: 77
      mode: THR_REL
      countdownBeep: 2
      minuteBeep: 1
      persistent: 1
      countdownStart: -1
      showElapsed: 1
      extraHaptic: 1
      name: "Motor"
      futureSetting: 5
   2:
      mode: LATER
      countdownBeep: 9
      countdownStart: 7
      persistent: 3
view: 0
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

#[test]
fn reads_timers() {
    let timers = model(RADIO).timers();
    assert_eq!(timers.len(), 3);
    let first = &timers[0];
    assert_eq!((first.number, first.name.as_str()), (1, "Motor"));
    assert_eq!(first.mode, Some(TimerMode::ThrottlePercent));
    assert_eq!(first.switch, Switch::parse("SA2"));
    assert_eq!((first.start, first.stored), (300, 77));
    assert!(first.shows_elapsed && first.announces_minutes && first.also_vibrates);
    assert_eq!(first.countdown_sound, Some(CountdownSound::Voice));
    assert_eq!(first.countdown_start, Some(10));
    assert_eq!(first.memory, Some(TimerMemory::UntilFlightReset));

    let unused = &timers[1];
    assert!(!unused.is_used() && unused.switch.is_none());
    assert_eq!(unused.mode, Some(TimerMode::Off));
    assert_eq!(unused.countdown_sound, Some(CountdownSound::Silent));
    assert_eq!(unused.countdown_start, Some(20));
    assert_eq!(unused.memory, Some(TimerMemory::None));

    let unknown = &timers[2];
    assert!(!unknown.is_used());
    assert_eq!(unknown.mode, None);
    assert_eq!(unknown.countdown_sound, None);
    assert_eq!(unknown.countdown_start, None);
    assert_eq!(unknown.memory, None);
}

#[test]
fn every_edit_reads_back() {
    let mut model = model(RADIO);
    for edit in [
        TimerEdit::Name("Flight 2".into()),
        TimerEdit::Mode(TimerMode::Start),
        TimerEdit::Switch(Switch::parse("!L3")),
        TimerEdit::Start(MAX_TIMER_START),
        TimerEdit::ShowsElapsed(true),
        TimerEdit::AnnouncesMinutes(true),
        TimerEdit::CountdownSound(CountdownSound::Vibration),
        TimerEdit::CountdownStart(30),
        TimerEdit::AlsoVibrates(true),
        TimerEdit::Memory(TimerMemory::UntilTimerReset),
    ] {
        model.edit_timer(2, edit, &T15).unwrap();
    }
    assert_eq!(model.changed_parts(), [Part::Timers]);
    let read = Model::from_bytes("model1.yml", model.to_bytes()).timers()[1].clone();
    assert_eq!(read, model.timers()[1]);
    assert_eq!(read.name, "Flight 2");
    assert_eq!(read.mode, Some(TimerMode::Start));
    assert_eq!(read.switch.to_string(), "!L3");
    assert_eq!(read.start, 4_194_303);
    assert!(read.shows_elapsed && read.announces_minutes && read.also_vibrates);
    assert_eq!(read.countdown_sound, Some(CountdownSound::Vibration));
    assert_eq!(read.countdown_start, Some(30));
    assert_eq!(read.memory, Some(TimerMemory::UntilTimerReset));
}

#[test]
fn only_touches_what_was_edited() {
    let mut same = model(RADIO);
    for edit in [
        TimerEdit::Name("Motor".into()),
        TimerEdit::Mode(TimerMode::ThrottlePercent),
        TimerEdit::Switch(Switch::parse("SA2")),
        TimerEdit::Start(300),
        TimerEdit::ShowsElapsed(true),
        TimerEdit::CountdownStart(10),
        TimerEdit::Memory(TimerMemory::UntilFlightReset),
    ] {
        same.edit_timer(1, edit, &T15).unwrap();
    }
    same.edit_timer(2, TimerEdit::Mode(TimerMode::Off), &T15)
        .unwrap();
    assert!(!same.has_changes());

    let mut edited = model(RADIO);
    edited
        .edit_timer(1, TimerEdit::CountdownStart(5), &T15)
        .unwrap();
    let expected = RADIO.replace("countdownStart: -1", "countdownStart: -2");
    assert_eq!(text(&edited), expected);
}

#[test]
fn refuses_what_the_radio_does_not_offer() {
    let mut model = model(RADIO);
    for (timer, edit) in [
        (0, TimerEdit::Mode(TimerMode::On)),
        (4, TimerEdit::Mode(TimerMode::On)),
        (1, TimerEdit::Name("Nine char".into())),
        (1, TimerEdit::Name("é".into())),
        (1, TimerEdit::Switch(Switch::parse(""))),
        (1, TimerEdit::Start(MAX_TIMER_START + 1)),
        (1, TimerEdit::CountdownStart(15)),
    ] {
        assert!(
            model.edit_timer(timer, edit.clone(), &T15).is_err(),
            "{edit:?}"
        );
    }
    assert!(!model.has_changes());
}

/// The radio stores a timer's time whenever it saves the model.
#[test]
fn a_stored_time_is_never_put_back() {
    let folder = std::env::temp_dir().join(format!("tx-workshop-timers-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("model1.yml");
    std::fs::write(&path, RADIO).unwrap();
    let mut ours = Model::open(&path).unwrap();
    ours.edit_timer(1, TimerEdit::Name("Fuel".into()), &T15)
        .unwrap();

    // The radio flew on in the meantime.
    std::fs::write(&path, RADIO.replace("value: 77", "value: 99")).unwrap();
    assert_eq!(ours.check_disk().unwrap(), DiskState::Changed);
    assert!(matches!(ours.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
    let expected = RADIO.replace("value: 77", "value: 99");
    let expected = expected.replace("\"Motor\"", "\"Fuel\"");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    std::fs::remove_dir_all(&folder).unwrap();

    // The simulator's time stays in the simulator.
    let mut mine = model(RADIO);
    let simulated = RADIO.replace("value: 77", "value: 500");
    assert!(mine.has_same_part(Part::Timers, &model(&simulated)));
    let simulated = model(&simulated.replace("start: 300", "start: 200"));
    mine.replace_part(Part::Timers, &simulated).unwrap();
    assert_eq!((mine.timers()[0].start, mine.timers()[0].stored), (200, 77));
}

#[test]
fn restores_what_the_radio_drops() {
    let sent = model(
        &RADIO
            .replace("\"SA2\"", "\"SI2\"")
            .replace("\"Motor\"", "\"Motor run\""),
    );
    let saved = RADIO
        .replace("\"SA2\"", "\"NONE\"")
        .replace("\"Motor\"", "\"Motor ru\"")
        .replace("value: 77", "value: 80")
        .replace("      futureSetting: 5\n", "");
    let mut untouched = model(&saved);
    untouched.restore_lost_settings(&sent, &T15);
    assert!(untouched.has_same_part(Part::Timers, &sent));
    assert_eq!(untouched.timers()[0].stored, 80);

    let mut changed = model(&saved.replace("start: 300", "start: 301"));
    changed.restore_lost_settings(&sent, &T15);
    assert!(changed.timers()[0].switch.is_none());
}
