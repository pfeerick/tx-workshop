// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const RADIO: &str = r#"semver: 3.1.0
logicalSw:
   0:
      func: FUNC_VPOS
      def: "Thr,-20"
      andsw: "SA2"
      delay: 5
      duration: 300
      lsPersist: 0
      lsState: 1
      futureSetting: 5
   1:
      func: FUNC_EDGE
      def: "SB0,5,<"
   2:
      func: FUNC_TIMER
      def: "27,15"
   4:
      func: FUNC_STICKY
      def: "SA2,!L3"
      lsPersist: 1
   63:
      func: FUNC_FUTURE
      def: "Thr,20"
gvars:
   0:
      min: 1014
      max: 974
telemetrySensors:
   3:
      label: "RxBt"
other: 1
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn condition(function: &str, values: &str) -> Condition {
    let text = format!("logicalSw:\n  0:\n    func: {function}\n    def: \"{values}\"\n");
    model(&text).logical_switches()[0].condition.clone()
}

fn above(source: &str, number: i32) -> Condition {
    Condition::Number {
        comparison: Comparison::Above,
        source: Source::parse(source),
        number,
    }
}

#[test]
fn reads_logical_switches() {
    let switches = model(RADIO).logical_switches();
    assert_eq!(switches.len(), LOGICAL_SWITCHES);
    let first = &switches[0];
    assert_eq!(first.number, 1);
    assert_eq!(first.condition, above("Thr", -20));
    assert_eq!(first.and_switch, Switch::parse("SA2"));
    assert_eq!((first.delay, first.duration), (5, 300));
    assert!(first.is_used() && !first.keeps_state);
    let expected = Condition::Edge {
        switch: Switch::parse("SB0"),
        start: 5,
        end: EdgeEnd::AtOnce,
    };
    assert_eq!(switches[1].condition, expected);
    assert_eq!(switches[2].condition, Condition::Timer { on: 27, off: 15 });
    assert!(!switches[3].is_used() && switches[3].and_switch.is_none());
    let expected = Condition::Sticky {
        on: Switch::parse("SA2"),
        off: Switch::parse("!L3"),
    };
    assert_eq!(switches[4].condition, expected);
    assert!(switches[4].keeps_state);
    let expected = Condition::Unknown("FUNC_FUTURE".into());
    assert_eq!(switches[63].condition, expected);

    // A comma in a source's name.
    let script = condition("FUNC_VPOS", "lua(0,1),7");
    assert_eq!(script, above("lua(0,1)", 7));
    assert_eq!(condition("FUNC_VPOS", "Thr"), above("Thr", 0));
}

#[test]
fn every_condition_reads_back() {
    let (thr, sa) = (Source::parse("!Thr"), Switch::parse("SA2"));
    let mut conditions = Vec::new();
    for comparison in Comparison::ALL.iter().copied() {
        let (source, number) = (thr.clone(), 40);
        conditions.push(Condition::Number {
            comparison,
            source,
            number,
        });
    }
    for comparison in SourceComparison::ALL.iter().copied() {
        let (first, second) = (thr.clone(), Source::parse("tele(-3)"));
        conditions.push(Condition::Sources {
            comparison,
            first,
            second,
        });
    }
    for combination in Combination::ALL.iter().copied() {
        let (first, second) = (sa.clone(), Switch::NONE);
        conditions.push(Condition::Switches {
            combination,
            first,
            second,
        });
    }
    let (on, off) = (sa.clone(), Switch::parse("!SB0"));
    conditions.push(Condition::Sticky { on, off });
    for end in [EdgeEnd::Before(2750), EdgeEnd::Never, EdgeEnd::AtOnce] {
        let (switch, start) = (sa.clone(), 0);
        conditions.push(Condition::Edge { switch, start, end });
    }
    conditions.push(Condition::Timer { on: 1, off: 1750 });
    conditions.push(Condition::None);
    let mut edited = model(RADIO);
    for condition in conditions {
        let edit = LogicalSwitchEdit::Condition(condition.clone());
        edited.edit_logical_switch(10, edit).unwrap();
        let read = Model::from_bytes("model1.yml", edited.to_bytes());
        assert_eq!(read.logical_switches()[9].condition, condition);
    }
    assert_eq!(edited.changed_parts(), [Part::LogicalSwitches]);
}

#[test]
fn one_edit_changes_one_line() {
    use LogicalSwitchEdit::*;
    for (edit, from, to) in [
        (Condition(above("Thr", 100)), "Thr,-20", "Thr,100"),
        (AndSwitch(Switch::NONE), "andsw: \"SA2\"", "andsw: \"NONE\""),
        (Delay(250), "delay: 5", "delay: 250"),
        (Duration(0), "duration: 300", "duration: 0"),
        (KeepsState(true), "lsPersist: 0", "lsPersist: 1"),
    ] {
        let mut model = model(RADIO);
        model.edit_logical_switch(1, edit).unwrap();
        assert_eq!(text(&model), RADIO.replacen(from, to, 1));
    }
}

#[test]
fn values_that_are_already_there_are_kept() {
    let mut model = model(RADIO);
    for switch in model.logical_switches() {
        for edit in [
            LogicalSwitchEdit::Condition(switch.condition),
            LogicalSwitchEdit::AndSwitch(switch.and_switch),
            LogicalSwitchEdit::Delay(switch.delay as u32),
            LogicalSwitchEdit::Duration(switch.duration as u32),
            LogicalSwitchEdit::KeepsState(switch.keeps_state),
        ] {
            model.edit_logical_switch(switch.number, edit).unwrap();
        }
    }
    assert!(!model.has_changes());
}

#[test]
fn clears_a_logical_switch() {
    let mut cleared = model(RADIO);
    cleared.clear_logical_switch(3).unwrap();
    let entry = "   2:\n      func: FUNC_TIMER\n      def: \"27,15\"\n";
    assert_eq!(text(&cleared), RADIO.replacen(entry, "", 1));
    // One that isn't there.
    let mut same = model(RADIO);
    same.clear_logical_switch(4).unwrap();
    assert!(!same.has_changes());
    for number in 1..=64 {
        cleared.clear_logical_switch(number).unwrap();
    }
    assert!(!text(&cleared).contains("logicalSw"));
    assert!(cleared.clear_logical_switch(0).is_err());
    assert!(cleared.clear_logical_switch(65).is_err());
}

#[test]
fn offers_the_numbers_that_the_radio_does() {
    use Comparison::*;
    let model = model(RADIO);
    for (comparison, source, expected) in [
        (Above, "Thr", -100..=100),
        (Equal, "NONE", -100..=100),
        (AbsoluteBelow, "Thr", 0..=100),
        (Above, "ch(0)", -100..=100),
        (Above, "T1", -128..=128),
        (Change, "Thr", -200..=200),
        (AbsoluteChange, "Thr", 0..=200),
        (Above, "!gv(0)", -10..=50),
        (AbsoluteAbove, "gv(0)", 0..=50),
        (Change, "gv(0)", -60..=60),
        (Below, "gv(1)", -1024..=1024),
        (Above, "Tmr1", -32399..=32399),
        (Change, "Tmr1", -30000..=30000),
        (Above, "TX_VOLTAGE", 0..=255),
        (Change, "TX_VOLTAGE", -255..=255),
        (Above, "TX_TIME", 0..=1439),
        (Above, "tele(0)", -30000..=30000),
        (AbsoluteChange, "tele(+0)", 0..=30000),
    ] {
        let range = model.comparison_range(comparison, &Source::parse(source));
        assert_eq!(range, expected, "{comparison:?} {source}");
    }
    let extended = format!("extendedLimits: 1\nextendedTrims: 1\n{RADIO}");
    let extended = Model::from_bytes("model1.yml", extended.into_bytes());
    for (comparison, source, expected) in [
        (Above, "Thr", -100..=100),
        (Above, "ch(0)", -150..=150),
        (Change, "ch(0)", -300..=300),
        (Below, "T1", -512..=512),
        (AbsoluteAbove, "T1", 0..=512),
        (Change, "T1", -1024..=1024),
    ] {
        let range = extended.comparison_range(comparison, &Source::parse(source));
        assert_eq!(range, expected, "{comparison:?} {source}, extended");
    }
}

#[test]
fn rounds_times_to_the_steps_of_the_radio() {
    for (time, nearest) in [
        (0, 0),
        (19, 19),
        (22, 20),
        (23, 25),
        (598, 600),
        (604, 600),
        (605, 610),
        (1750, 1750),
    ] {
        assert_eq!(nearest_time(time), nearest, "{time}");
    }
    nearest_time(u32::MAX);
}

#[test]
fn refuses_values_the_radio_would_not_take() {
    let sa = || Switch::parse("SA2");
    let edge = |start, end| Condition::Edge {
        switch: sa(),
        start,
        end,
    };
    let mut edited = model(RADIO);
    let conditions = [
        above("Thr", 101),
        above("gv(0)", 51),
        above("a b", 1),
        Condition::Sticky {
            on: Switch::parse("a b"),
            off: sa(),
        },
        edge(1760, EdgeEnd::Never),
        edge(21, EdgeEnd::Never),
        edge(5, EdgeEnd::Before(5)),
        edge(5, EdgeEnd::Before(2760)),
        edge(u32::MAX, EdgeEnd::Before(0)),
        Condition::Timer { on: 0, off: 5 },
        Condition::Timer { on: 5, off: 1760 },
        Condition::Timer { on: 27, off: 5 },
        Condition::Unknown("FUNC_VPOS".into()),
    ];
    let mut edits: Vec<_> = conditions.map(LogicalSwitchEdit::Condition).into();
    edits.extend([
        LogicalSwitchEdit::AndSwitch(Switch::parse("a b")),
        LogicalSwitchEdit::Delay(251),
        LogicalSwitchEdit::Duration(251),
    ]);
    for edit in edits {
        let result = edited.edit_logical_switch(2, edit.clone());
        assert!(matches!(result, Err(Error::BadValue(_))), "{edit:?}");
    }
    assert!(
        edited
            .edit_logical_switch(0, LogicalSwitchEdit::Delay(1))
            .is_err()
    );
    assert!(
        edited
            .edit_logical_switch(65, LogicalSwitchEdit::Delay(1))
            .is_err()
    );
    assert!(!edited.has_changes());
}

#[test]
fn offers_timers_and_the_sensors_of_the_model() {
    let model = model(RADIO);
    let settings = RadioSettings::from_bytes(b"board: t15\n");
    let choices = model.logical_source_choices(settings.hardware());
    let has = |name| choices.contains(&Source::parse(name));
    assert!(has("Thr") && has("Tmr3") && has("TX_VOLTAGE") && has("TX_TIME"));
    assert!(has("tele(3)") && has("tele(-3)") && has("tele(+3)") && !has("tele(0)"));
    let names = model.source_names(&SourceNames::default());
    let label = |name| names.label(&Source::parse(name));
    assert_eq!(label("tele(3)"), "Sensor 4 RxBt");
    assert_eq!(label("!tele(-3)"), "-Sensor 4- RxBt");
    assert_eq!(label("TX_VOLTAGE"), "Batt");
}

/// The radio saves the state of a switch as it goes. That isn't an edit.
#[test]
fn the_state_that_the_radio_saves_is_no_change() {
    let original = model(RADIO);
    let radio = model(&RADIO.replace("lsState: 1", "lsState: 0"));
    assert!(original.has_same_part(Part::LogicalSwitches, &radio));
}

#[test]
fn undoes_what_the_radio_drops() {
    let sent = model(
        &RADIO
            .replace("\"SA2\"", "\"SI2\"")
            .replace("Thr,-20", "SL1,-20"),
    );
    assert_eq!(
        sent.logical_switches()[0].and_switch.support(&T15),
        Support::Missing
    );
    let from_radio = RADIO
        .replace("\"SA2\"", "\"NONE\"")
        .replace("Thr,-20", "NONE,-20")
        .replace("      futureSetting: 5\n", "")
        .replace("27,15", "25,15")
        .replace("FUNC_FUTURE", "FUNC_NONE");
    let mut radio = model(&from_radio);
    radio.restore_lost_settings(&sent, &T15);
    assert!(radio.has_same_part(Part::LogicalSwitches, &sent));
    // Someone changed these on the radio.
    let changed = from_radio
        .replace("delay: 5", "delay: 6")
        .replace("5,<", "5,-");
    let mut radio = model(&changed);
    radio.restore_lost_settings(&sent, &T15);
    let switches = radio.logical_switches();
    assert_eq!(switches[0].delay, 6);
    assert_eq!(switches[2].condition, Condition::Timer { on: 27, off: 15 });
    assert_eq!(switches[1].condition, condition("FUNC_EDGE", "SB0,5,-"));
}
