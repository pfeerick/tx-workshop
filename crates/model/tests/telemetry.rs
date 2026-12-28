// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const RADIO: &str = r#"semver: 3.1.0
mixData:
 -
   destCh: 0
   srcRaw: tele(1)
   weight: 100
   swtch: "T1"
   mltpx: ADD
 -
   destCh: 1
   srcRaw: T3
   weight: 100
logicalSw:
   0:
      func: FUNC_AND
      def: "T4,SA0"
   1:
      func: FUNC_VPOS
      def: "T5,0"
customFn:
   0:
      swtch: "ON"
      func: RESET
      def: 5,1
rfAlarms:
   warning: 50
   critical: 0
disableTelemetryWarning: 1
ignoreSensorIds: 1
varioData:
   source: 7
   centerSilent: 1
   centerMax: -3
   centerMin: 2
   min: 3
   max: -4
telemetrySensors:
   0:
      id1:
         id: 20
      id2:
         instance: 3
      label: "RxBt"
      subId: 2
      type: TYPE_CUSTOM
      unit: 1
      prec: 1
      filter: 1
      cfg:
         custom:
            ratio: 510
            offset: -5
   1:
      id1:
         id: 21
      label: "Cur"
      unit: 2
      prec: 1
      futureSetting: 7
   2:
      id2:
         formula: FORMULA_ADD
      label: "Sum"
      type: TYPE_CALCULATED
      unit: 1
      cfg:
         calc:
            sources:
               0:
                  val: 1
               1:
                  val: -2
               3:
                  val: -GV3
   3:
      id1:
         persistentValue: 1234
      id2:
         formula: FORMULA_CONSUMPTION
      label: "mAh"
      type: TYPE_CALCULATED
      unit: 14
      persistent: 1
      logs: 1
      cfg:
         consumption:
            source: 2
   7:
      label: "VSpd"
      unit: 5
      prec: 2
      autoOffset: 1
      onlyPositive: 1
   9:
      label: "Cels"
      unit: 38
      prec: 2
view: 0
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn with(changes: &[(&str, &str)]) -> String {
    changes.iter().fold(RADIO.to_owned(), |text, (old, new)| {
        assert!(text.contains(old), "{old}");
        text.replacen(old, new, 1)
    })
}

fn sensor(model: &Model, number: u8) -> Sensor {
    let mut sensors = model.sensors().into_iter();
    sensors.find(|sensor| sensor.number == number).unwrap()
}

fn of(number: u8) -> SensorSource {
    SensorSource::Sensor {
        number,
        negative: false,
    }
}

#[test]
fn reads_sensors() {
    let model = model(RADIO);
    let numbers: Vec<_> = model.sensors().iter().map(|s| s.number).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 8, 10]);
    let battery = sensor(&model, 1);
    assert_eq!((battery.name.as_str(), battery.precision), ("RxBt", 1));
    assert_eq!(battery.unit, Some(Unit::Volts));
    assert!(battery.is_smoothed && !battery.is_logged);
    let kind = SensorKind::Received {
        id: 20,
        instance: 3,
        sub_id: 2,
        ratio: 510,
        offset: -5,
    };
    assert_eq!(battery.kind, kind);

    let sources = [
        of(1),
        SensorSource::Sensor {
            number: 2,
            negative: true,
        },
        SensorSource::None,
        SensorSource::Variable {
            number: 3,
            negative: true,
        },
    ];
    let how = SensorCombination::Sum;
    let sum = Calculation::Combine { how, sources };
    assert_eq!(sensor(&model, 3).kind, SensorKind::Calculated(sum));
    assert_eq!(sum.sensors(), [1, 2]);
    let used = sensor(&model, 4);
    let consumption = Calculation::Consumption { sensor: 2 };
    assert_eq!(used.kind, SensorKind::Calculated(consumption));
    assert!(used.keeps_value && used.is_logged);
    let speed = sensor(&model, 8);
    assert!(speed.starts_at_zero && speed.only_positive);
}

#[test]
fn every_calculation_reads_back() {
    let mut all: Vec<_> = (SensorCombination::ALL.iter())
        .map(|how| Calculation::Combine {
            how: *how,
            sources: [of(1), of(8), SensorSource::None, SensorSource::None],
        })
        .collect();
    all.extend((BatteryCell::ALL.iter()).map(|cell| Calculation::Cell {
        sensor: 10,
        cell: Some(*cell),
    }));
    all.extend([
        Calculation::Total { sensor: 2 },
        Calculation::Consumption { sensor: 2 },
        Calculation::Distance {
            position: 1,
            altitude: 0,
        },
        Calculation::Combine {
            how: SensorCombination::Average,
            sources: [SensorSource::Variable {
                number: 9,
                negative: false,
            }; 4],
        },
    ]);
    let mut edited = model(RADIO);
    for calculation in all {
        let edit = SensorEdit::Calculation(calculation);
        edited.edit_sensor(3, edit.clone(), &T15).unwrap();
        let mut again = model(&text(&edited));
        assert!(again.problem(Part::Telemetry).is_none());
        let kind = SensorKind::Calculated(calculation);
        assert_eq!(sensor(&again, 3).kind, kind);
        again.edit_sensor(3, edit, &T15).unwrap();
        assert!(!again.has_changes());

        let number = edited.add_sensor("New", calculation, &T15).unwrap();
        assert_eq!(number, 5);
        assert_eq!(sensor(&edited, 5).kind, kind);
        edited.delete_sensor(5).unwrap();
    }
    // The radio does the same with the unit.
    let cell = Calculation::Cell {
        sensor: 10,
        cell: Some(BatteryCell::Highest),
    };
    edited
        .edit_sensor(3, SensorEdit::Calculation(cell), &T15)
        .unwrap();
    let edited = sensor(&edited, 3);
    assert_eq!((edited.unit, edited.precision), (Some(Unit::Volts), 2));
}

#[test]
fn edits_one_setting_at_a_time() {
    for (number, edit, old, new) in [
        (1, SensorEdit::Name("Pack".into()), "\"RxBt\"", "\"Pack\""),
        (1, SensorEdit::Ratio(0), "ratio: 510", "ratio: 0"),
        (1, SensorEdit::Offset(30000), "offset: -5", "offset: 30000"),
        (1, SensorEdit::IsSmoothed(false), "filter: 1", "filter: 0"),
        (
            4,
            SensorEdit::KeepsValue(false),
            "persistent: 1",
            "persistent: 0",
        ),
        (4, SensorEdit::IsLogged(false), "logs: 1", "logs: 0"),
        (
            8,
            SensorEdit::StartsAtZero(false),
            "autoOffset: 1",
            "autoOffset: 0",
        ),
        (
            8,
            SensorEdit::OnlyPositive(false),
            "onlyPositive: 1",
            "onlyPositive: 0",
        ),
        (8, SensorEdit::Unit(Unit::Seconds), "unit: 5", "unit: 37"),
        (
            8,
            SensorEdit::Precision(0),
            "unit: 5\n      prec: 2",
            "unit: 5\n      prec: 0",
        ),
    ] {
        let mut edited = model(RADIO);
        edited.edit_sensor(number, edit, &T15).unwrap();
        assert_eq!(text(&edited), with(&[(old, new)]));
        assert_eq!(edited.changed_parts(), [Part::Telemetry]);
    }
    // One of four sources.
    let mut edited = model(RADIO);
    let SensorKind::Calculated(Calculation::Combine { how, mut sources }) = sensor(&edited, 3).kind
    else {
        panic!()
    };
    sources[1] = SensorSource::None;
    let edit = SensorEdit::Calculation(Calculation::Combine { how, sources });
    edited.edit_sensor(3, edit, &T15).unwrap();
    assert_eq!(text(&edited), with(&[("val: -2", "val: 0")]));
    // A setting that wasn't there.
    let mut edited = model(RADIO);
    edited.edit_sensor(2, SensorEdit::Ratio(100), &T15).unwrap();
    let custom = "futureSetting: 7\n      cfg:\n         custom:\n            ratio: 100\n";
    assert_eq!(text(&edited), with(&[("futureSetting: 7\n", custom)]));
}

#[test]
fn refuses_what_the_radio_can_not_do() {
    let mut model = model(RADIO);
    let combine = |source| {
        SensorEdit::Calculation(Calculation::Combine {
            how: SensorCombination::Sum,
            sources: [
                source,
                SensorSource::None,
                SensorSource::None,
                SensorSource::None,
            ],
        })
    };
    let variable = SensorSource::Variable {
        number: 10,
        negative: false,
    };
    for (number, edit) in [
        (0, SensorEdit::IsLogged(true)),
        (5, SensorEdit::IsLogged(true)),
        (1, SensorEdit::Name("Five5".into())),
        (1, SensorEdit::Unit(Unit::Cells)),
        (10, SensorEdit::Unit(Unit::Volts)),
        (10, SensorEdit::Ratio(1)),
        (1, SensorEdit::Precision(3)),
        (1, SensorEdit::Ratio(-1)),
        (1, SensorEdit::Ratio(30001)),
        (1, SensorEdit::Offset(-30001)),
        (3, SensorEdit::Offset(1)),
        (1, SensorEdit::KeepsValue(true)),
        (1, combine(of(1))),
        (3, combine(of(61))),
        (3, combine(variable)),
        (
            3,
            SensorEdit::Calculation(Calculation::Total { sensor: 61 }),
        ),
        (
            3,
            SensorEdit::Calculation(Calculation::Cell {
                sensor: 1,
                cell: None,
            }),
        ),
    ] {
        let result = model.edit_sensor(number, edit.clone(), &T15);
        assert!(result.is_err(), "{number} {edit:?}");
    }
    let total = Calculation::Total { sensor: 1 };
    assert!(model.add_sensor("", total, &T15).is_err());
    assert!(model.delete_sensor(5).is_err());
    assert!(!model.has_changes());
    // The MK3 has more of both.
    model.edit_sensor(3, combine(of(61)), &TX16S_MK3).unwrap();
    model.edit_sensor(3, combine(variable), &TX16S_MK3).unwrap();
}

#[test]
fn copies_and_deletes_sensors() {
    let mut edited = model(RADIO);
    let second = [LineId::Sensor(2)];
    let hardware = RadioSettings::from_bytes(b"board: t15\n")
        .hardware()
        .clone();
    let copied = edited.duplicate_lines(&second, &hardware).unwrap();
    assert_eq!(copied.lines, [LineId::Sensor(5)]);
    let copy = "   4:\n      id1:\n         id: 21\n      label: \"Cur\"\n      unit: 2\n      \
                prec: 1\n      futureSetting: 7\n";
    let expected = with(&[("   7:\n", &format!("{copy}   7:\n"))]);
    assert_eq!(text(&edited), expected);
    edited.delete_sensor(5).unwrap();
    assert!(!edited.has_changes());

    // The others keep their numbers.
    edited.delete_sensor(2).unwrap();
    let numbers: Vec<_> = edited.sensors().iter().map(|s| s.number).collect();
    assert_eq!(numbers, [1, 3, 4, 8, 10]);

    let mut full = model("view: 0\n");
    let total = Calculation::Total { sensor: 1 };
    for number in 1..=T15.sensors {
        assert_eq!(full.add_sensor("Tot", total, &T15).unwrap(), number);
    }
    assert!(full.add_sensor("Tot", total, &T15).is_err());
    let copied = full
        .duplicate_lines(&[LineId::Sensor(1)], &hardware)
        .unwrap_err();
    assert_eq!(copied.to_string(), "the radio has no room for more sensors");
    let mk3 = RadioSettings::from_bytes(b"board: tx16smk3\n")
        .hardware()
        .clone();
    let copied = full.duplicate_lines(&[LineId::Sensor(1)], &mk3).unwrap();
    assert_eq!(copied.lines, [LineId::Sensor(61)]);
    assert_eq!(model(&text(&full)).sensors().len(), 61);
}

#[test]
fn says_what_uses_a_sensor() {
    let model = model(RADIO);
    for (number, uses) in [
        (1, vec![Part::Mixes, Part::Telemetry]),
        (2, vec![Part::Mixes, Part::Telemetry]),
        // The trim with the same name doesn't count.
        (3, vec![]),
        (4, vec![Part::LogicalSwitches]),
        (5, vec![]),
        (6, vec![Part::SpecialFunctions]),
        (8, vec![Part::Telemetry]),
    ] {
        assert_eq!(model.sensor_uses(number), uses, "{number}");
    }
}

#[test]
fn sensors_are_switches_too() {
    let settings = RadioSettings::from_bytes(b"board: t15\n");
    let choices = model(RADIO).switch_choices(settings.hardware());
    let more = ["TELEMETRY_STREAMING", "RADIO_ACTIVITY", "TRAINER_CONNECTED"];
    for name in more.into_iter().chain(["T1", "T10"]) {
        assert!(choices.contains(&Switch::parse(name)), "{name}");
        assert_eq!(Switch::parse(name).to_string(), name);
    }
    assert!(!choices.contains(&Switch::parse("T5")));
    // Only a function can run once.
    let once = Switch::parse("ONE");
    assert!(!choices.contains(&once));
    let functions = model(RADIO).function_switch_choices(settings.hardware());
    assert_eq!(functions.len(), choices.len() + 1);
    assert!(functions.contains(&once) && !once.kind.has_opposite());
    let names = model(RADIO).source_names(settings.names());
    let label = names.switch_label(&Switch::parse("!T2"));
    assert_eq!(label, "!Sensor 2 Cur");
    assert_eq!(Switch::parse("T61").support(&T15), Support::Missing);
    assert_eq!(Switch::parse("T61").support(&TX16S_MK3), Support::Available);
    assert_eq!(Source::parse("tele(-60)").support(&T15), Support::Missing);
    let mk3 = Source::parse("tele(98)").support(&TX16S_MK3);
    assert_eq!(mk3, Support::Available);
}

#[test]
fn reads_and_edits_alarms_and_climb_tones() {
    let telemetry = model(RADIO).telemetry();
    assert!(!telemetry.has_alarms);
    assert!(telemetry.ignores_instances && !telemetry.shows_instances);
    assert_eq!((telemetry.low_alarm, telemetry.critical_alarm), (50, 0));
    let climb = &telemetry.climb_tones;
    assert_eq!((climb.sensor, climb.is_center_silent), (Some(8), true));
    assert_eq!((climb.lowest, climb.highest), (-7, 6));
    assert_eq!((climb.center_lowest, climb.center_highest), (-3, 2));

    let new = model("view: 0\n").telemetry();
    assert!(new.has_alarms && new.climb_tones.sensor.is_none());
    assert_eq!((new.low_alarm, new.critical_alarm), (45, 42));
    assert_eq!((new.climb_tones.lowest, new.climb_tones.highest), (-10, 10));

    let edits = [
        TelemetryEdit::HasAlarms(false),
        TelemetryEdit::LowAlarm(0),
        TelemetryEdit::CriticalAlarm(100),
        TelemetryEdit::IgnoresInstances(true),
        TelemetryEdit::ShowsInstances(true),
        TelemetryEdit::ClimbSensor(Some(8)),
        TelemetryEdit::ClimbLowest(-17),
        TelemetryEdit::ClimbHighest(17),
        TelemetryEdit::ClimbCenterLowest(-15),
        TelemetryEdit::ClimbCenterHighest(-14),
        TelemetryEdit::IsClimbCenterSilent(true),
    ];
    let speed = "telemetrySensors:\n   7:\n      label: \"VSpd\"\n      unit: 5\n";
    let mut edited = model(speed);
    for edit in edits {
        edited.edit_telemetry(edit).unwrap();
    }
    let mut again = model(&text(&edited));
    assert_eq!(again.telemetry(), edited.telemetry());
    let climb = again.telemetry().climb_tones;
    assert_eq!((climb.sensor, climb.is_center_silent), (Some(8), true));
    assert_eq!((climb.lowest, climb.highest), (-17, 17));
    assert_eq!((climb.center_lowest, climb.center_highest), (-15, -14));
    for edit in edits {
        again.edit_telemetry(edit).unwrap();
    }
    assert!(!again.has_changes());

    for edit in [
        TelemetryEdit::LowAlarm(101),
        TelemetryEdit::CriticalAlarm(-1),
        TelemetryEdit::ClimbSensor(Some(1)),
        TelemetryEdit::ClimbSensor(Some(0)),
        TelemetryEdit::ClimbLowest(17),
        TelemetryEdit::ClimbHighest(18),
        TelemetryEdit::ClimbCenterLowest(-14),
        TelemetryEdit::ClimbCenterHighest(16),
    ] {
        assert!(again.edit_telemetry(edit).is_err(), "{edit:?}");
    }
    let edit = TelemetryEdit::ClimbSensor(None);
    again.edit_telemetry(edit).unwrap();
    assert!(text(&again).contains("source: none"));
}

/// The usual alarms are left out of new files, but no alarm isn't the same.
#[test]
fn knows_the_usual_alarms() {
    let usual = model("rfAlarms:\n   warning: 45\n   critical: 42\nvarioData:\n   source: none\n");
    assert!(model("view: 0\n").has_same_part(Part::Telemetry, &usual));
    let silent = model("rfAlarms:\n   warning: 0\n");
    assert!(!model("view: 0\n").has_same_part(Part::Telemetry, &silent));
    let first = model("varioData:\n   source: 0\n");
    assert!(!model("view: 0\n").has_same_part(Part::Telemetry, &first));
}

/// The radio stores the values that a sensor keeps.
#[test]
fn a_kept_value_is_not_a_change() {
    let mut mine = model(RADIO);
    let simulated = with(&[("persistentValue: 1234", "persistentValue: 99")]);
    assert!(mine.has_same_part(Part::Telemetry, &model(&simulated)));
    let simulated = simulated.replace("\"mAh\"", "\"Used\"");
    mine.replace_part(Part::Telemetry, &model(&simulated))
        .unwrap();
    assert_eq!(text(&mine), with(&[("\"mAh\"", "\"Used\"")]));
}

#[test]
fn restores_what_the_radio_changes() {
    let sent = with(&[
        ("\"RxBt\"", "\"RxBatt\""),
        ("val: -GV3", "val: -GV12"),
        ("FORMULA_CONSUMPTION", "FORMULA_LATER"),
        ("   9:\n", "   70:\n"),
        ("tele(1)", "tele(69)"),
        ("swtch: \"T1\"", "swtch: \"T70\""),
    ]);
    let sensor = &sent[sent.find("   70:\n").unwrap()..sent.find("view").unwrap()];
    let saved = sent
        .replace("\"RxBatt\"", "\"RxBa\"")
        .replace("               3:\n                  val: -GV12\n", "")
        .replace("FORMULA_LATER", "FORMULA_ADD")
        .replace(
            "         consumption:\n            source: 2\n",
            "         calc:\n",
        )
        .replace(sensor, "")
        .replace("tele(69)", "\"\"")
        .replace("\"T70\"", "\"\"");
    let sent = model(&sent);
    let mut untouched = model(&saved);
    untouched.restore_lost_settings(&sent, &T15);
    assert!(
        untouched.differences(&sent).is_empty(),
        "{}",
        text(&untouched)
    );

    let mut changed = model(&saved.replace("\"Cur\"", "\"Amps\""));
    changed.restore_lost_settings(&sent, &T15);
    assert_eq!(changed.sensors()[1].name, "Amps");
}
