// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use std::fs;

use tx_workshop_model::*;

/// Written like the radio does. `futureSetting` stands for anything unknown.
const RADIO: &str = r#"semver: 3.1.0
header:
   name: "Test"
extendedLimits: 0
mixData:
 -
   destCh: 4
   srcRaw: "I0"
   weight: 100
 -
   destCh: 0
   srcRaw: "I2"
   weight: 100
limitData:
   0:
      min: 500
      max: -300
      ppmCenter: 20
      offset: -125
      symetrical: 1
      revert: 1
      curve: -3
      name: "Motor"
      futureSetting: 5
   4:
      min: -GV1
      max: "gv(1)"
      name: ""
expoData:
 -
   mode: 2
   scale: 0
   flightModes: 010000000
   srcRaw: "Ail"
   weight: 80
   trimSource: -4
   offset: GV2
   swtch: "SA2"
   curve:
      type: 1
      value: 30
   chn: 0
   name: "Low"
   futureSetting: 7
 -
   mode: 3
   srcRaw: "Ail"
   weight: 100
   chn: 0
 -
   srcRaw: SL1
   weight: 100
   chn: 2
   curve:
      type: 2
      value: 9
inputNames:
   0:
      val: "Roll"
   2:
      val: "007"
unknownTop:
   nested: "x\x01y"
"#;

/// Written like other tools do.
const OTHER: &str = "semver: 2.12.0
header:
  name: Test
limitData:
  2:
    max: 100
expoData:
  - srcRaw: Thr
    chn: 3
    weight: 100
  - chn: 1
    srcRaw: Ele";

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn reread(model: &Model) -> Model {
    Model::from_bytes("model1.yml", model.to_bytes())
}

fn sources(model: &Model) -> Vec<(u32, String)> {
    let lines = model.input_lines().into_iter();
    lines
        .map(|line| (line.input.unwrap(), line.source.to_string()))
        .collect()
}

#[test]
fn reads_input_lines() {
    let model = model(RADIO);
    let lines = model.input_lines();
    assert_eq!(lines.len(), 3);
    let first = &lines[0];
    assert_eq!(first.input, Some(0));
    assert_eq!(first.source, Source::parse("Ail"));
    assert_eq!(first.side, Side::Positive);
    assert_eq!(first.weight, Amount::Percent(80));
    assert_eq!(first.offset, Amount::Source(Source::parse("gv(1)")));
    assert_eq!(first.curve, Curve::Expo(Amount::Percent(30)));
    assert_eq!(first.switch, Switch::parse("SA2"));
    assert!(first.flight_modes[0] && !first.flight_modes[1]);
    assert_eq!(first.trim, InputTrim::Trim(4));
    assert_eq!(first.name, "Low");
    assert!(first.missing_on(&T15).is_empty());
    assert_eq!(lines[1].trim, InputTrim::OwnStick);
    assert!(lines[1].curve.is_none());
    assert_eq!(lines[2].side, Side::Never);
    assert_eq!(lines[2].missing_on(&T15), ["SL1"]);
    assert!(matches!(lines[2].curve, Curve::Unknown { .. }));
    assert_eq!(model.input_name(0), "Roll");
    assert_eq!(model.input_name(1), "");
    assert_eq!(model.input_name(2), "007");
}

#[test]
fn reads_outputs() {
    let model = model(RADIO);
    let outputs = model.outputs();
    assert_eq!(outputs.len(), 32);
    let first = &outputs[0];
    assert_eq!(first.min, Limit::Tenths(-500));
    assert_eq!(first.max, Limit::Tenths(700));
    assert_eq!(first.subtrim, Limit::Tenths(-125));
    assert!(first.symmetrical && first.reversed);
    assert_eq!((first.curve, first.center), (-3, 1520));
    assert_eq!(first.name, "Motor");
    assert!(!first.is_default());
    assert!(outputs[1].is_default());
    assert_eq!(outputs[1].min, Limit::Tenths(-1000));
    assert_eq!(outputs[1].max, Limit::Tenths(1000));
    assert_eq!(outputs[1].center, 1500);
    assert_eq!(outputs[4].min, Limit::Source(Source::parse("!gv(0)")));
    assert_eq!(outputs[4].max, Limit::Source(Source::parse("gv(1)")));
    assert!(!model.extended_limits());
}

#[test]
fn one_edit_changes_one_line() {
    let original = model(RADIO);
    let id = original.input_lines()[0].id;
    let check = |edit: &dyn Fn(&mut Model), from: &str, to: &str| {
        let mut model = original.clone();
        edit(&mut model);
        assert_eq!(text(&model), RADIO.replacen(from, to, 1));
    };
    check(
        &|m| {
            m.edit_input_line(id, InputEdit::Weight(Amount::Percent(-80)))
                .unwrap()
        },
        "weight: 80",
        "weight: -80",
    );
    check(
        &|m| {
            let curve = Curve::Expo(Amount::Percent(-30));
            m.edit_input_line(id, InputEdit::Curve(curve)).unwrap()
        },
        "value: 30",
        "value: -30",
    );
    check(
        &|m| m.set_input_name(0, "Ro\"l").unwrap(),
        "\"Roll\"",
        "\"Ro\\x22l\"",
    );
    check(
        &|m| {
            m.edit_output(0, OutputEdit::Max(Limit::Tenths(1000)))
                .unwrap()
        },
        "max: -300",
        "max: 0",
    );
    check(
        &|m| m.set_extended_limits(true).unwrap(),
        "extendedLimits: 0",
        "extendedLimits: 1",
    );
}

#[test]
fn a_value_that_means_the_same_is_not_rewritten() {
    let mut model = model(RADIO);
    for line in model.input_lines() {
        for edit in [
            InputEdit::Weight(line.weight),
            InputEdit::Offset(line.offset),
            InputEdit::Curve(line.curve),
            InputEdit::Trim(line.trim),
            InputEdit::Scale(0),
            InputEdit::Name(line.name),
            InputEdit::FlightModes(line.flight_modes),
        ] {
            model.edit_input_line(line.id, edit).unwrap();
        }
    }
    for output in model.outputs() {
        for edit in [
            OutputEdit::Min(output.min),
            OutputEdit::Max(output.max),
            OutputEdit::Subtrim(output.subtrim),
            OutputEdit::Symmetrical(output.symmetrical),
            OutputEdit::Reversed(output.reversed),
            OutputEdit::Curve(output.curve),
            OutputEdit::Center(output.center),
            OutputEdit::Name(output.name),
        ] {
            model.edit_output(output.channel, edit).unwrap();
        }
    }
    for input in 0..INPUTS {
        let name = model.input_name(input);
        model.set_input_name(input, &name).unwrap();
    }
    model.set_extended_limits(false).unwrap();
    assert!(!model.has_changes());
}

#[test]
fn every_input_edit_reads_back() {
    for file in [RADIO, OTHER] {
        let mut model = model(file);
        let id = model.input_lines()[1].id;
        let modes = [true, false, true, true, true, true, true, true, false];
        for edit in [
            InputEdit::Source(Source::parse("tele(0)")),
            InputEdit::Side(Side::Negative),
            InputEdit::Weight(Amount::Source(Source::parse("!gv(3)"))),
            InputEdit::Offset(Amount::Percent(-100)),
            InputEdit::Curve(Curve::Function(CurveFunction::Absolute)),
            InputEdit::Switch(Switch::parse("!L12")),
            InputEdit::FlightModes(modes),
            InputEdit::Trim(InputTrim::Trim(2)),
            InputEdit::Scale(200),
            InputEdit::Name("Slow".into()),
        ] {
            model.edit_input_line(id, edit).unwrap();
        }
        let line = model.input_line(id).unwrap();
        let mut read = reread(&model).input_lines()[1].clone();
        read.id = id;
        assert_eq!(read, line);
        assert_eq!(line.source.to_string(), "tele(0)");
        assert_eq!(line.side, Side::Negative);
        assert_eq!(line.offset, Amount::Percent(-100));
        assert_eq!(line.curve, Curve::Function(CurveFunction::Absolute));
        assert_eq!(line.flight_modes, modes);
        assert_eq!(line.trim, InputTrim::Trim(2));
        assert_eq!((line.scale, line.name.as_str()), (200, "Slow"));
        for curve in [
            Curve::Differential(Amount::Source(Source::parse("gv(0)"))),
            Curve::Custom(-32),
            Curve::Expo(Amount::Percent(100)),
            Curve::NONE,
        ] {
            let edit = InputEdit::Curve(curve.clone());
            model.edit_input_line(id, edit).unwrap();
            assert_eq!(reread(&model).input_lines()[1].curve, curve);
        }
    }
}

#[test]
fn every_output_edit_reads_back() {
    for file in [RADIO, OTHER, "semver: 3.1.0"] {
        let mut model = model(file);
        for channel in [31, 0, 2, 3] {
            for edit in [
                OutputEdit::Name("Flap 1".into()),
                OutputEdit::Min(Limit::Tenths(-955)),
                OutputEdit::Max(Limit::Source(Source::parse("!gv(8)"))),
                OutputEdit::Subtrim(Limit::Tenths(1000)),
                OutputEdit::Symmetrical(true),
                OutputEdit::Reversed(true),
                OutputEdit::Curve(32),
                OutputEdit::Center(1000),
            ] {
                model.edit_output(channel, edit).unwrap();
            }
        }
        let read = reread(&model);
        assert_eq!(read.outputs(), model.outputs());
        for channel in [0, 2, 3, 31] {
            let output = &read.outputs()[channel];
            assert_eq!(output.name, "Flap 1");
            assert_eq!(output.min, Limit::Tenths(-955));
            assert_eq!(output.max, Limit::Source(Source::parse("!gv(8)")));
            assert_eq!(output.subtrim, Limit::Tenths(1000));
            assert!(output.symmetrical && output.reversed);
            assert_eq!((output.curve, output.center), (32, 1000));
        }
        assert!(read.outputs()[1].is_default());
    }
}

#[test]
fn refuses_values_the_radio_would_not_take() {
    let mut model = model(RADIO);
    let id = model.input_lines()[0].id;
    for edit in [
        InputEdit::Weight(Amount::Percent(101)),
        InputEdit::Offset(Amount::Source(Source::NONE)),
        InputEdit::Curve(Curve::Custom(33)),
        InputEdit::Curve(Curve::Expo(Amount::Percent(-101))),
        InputEdit::Side(Side::Never),
        InputEdit::Trim(InputTrim::Trim(5)),
        InputEdit::Scale(16384),
        InputEdit::Name("seven77".into()),
    ] {
        let result = model.edit_input_line(id, edit.clone());
        assert!(matches!(result, Err(Error::BadValue(_))), "{edit:?}");
    }
    for edit in [
        OutputEdit::Min(Limit::Tenths(-1001)),
        OutputEdit::Min(Limit::Tenths(1)),
        OutputEdit::Max(Limit::Tenths(1001)),
        OutputEdit::Max(Limit::Tenths(-1)),
        OutputEdit::Max(Limit::Source(Source::NONE)),
        OutputEdit::Subtrim(Limit::Tenths(1001)),
        OutputEdit::Subtrim(Limit::Tenths(i32::MIN)),
        OutputEdit::Curve(-33),
        OutputEdit::Center(2001),
        OutputEdit::Center(i32::MIN),
        OutputEdit::Name("seven77".into()),
    ] {
        let result = model.edit_output(1, edit.clone());
        assert!(matches!(result, Err(Error::BadValue(_))), "{edit:?}");
    }
    assert!(model.set_input_name(0, "fives").is_err());
    assert!(model.set_input_name(32, "a").is_err());
    assert!(model.add_input_line(32, 0, Source::NONE).is_err());
    assert!(model.edit_output(32, OutputEdit::Curve(0)).is_err());
    assert!(!model.has_changes());
}

#[test]
fn extended_limits_allow_more() {
    let mut model = model(OTHER);
    let far = OutputEdit::Max(Limit::Tenths(1500));
    assert!(model.edit_output(0, far.clone()).is_err());
    model.set_extended_limits(true).unwrap();
    model.edit_output(0, far.clone()).unwrap();
    assert!(
        model
            .edit_output(0, OutputEdit::Min(Limit::Tenths(-1501)))
            .is_err()
    );
    // The radio keeps to such a limit, so it isn't changed behind one's back.
    model.set_extended_limits(false).unwrap();
    model.edit_output(0, far).unwrap();
    let read = reread(&model);
    assert!(!read.extended_limits());
    assert_eq!(read.outputs()[0].max, Limit::Tenths(1500));
}

#[test]
fn adds_moves_and_deletes_lines_in_input_order() {
    for file in [RADIO, OTHER] {
        let mut model = model(file);
        let before = sources(&model);
        assert!(before.is_sorted_by_key(|line| line.0));
        let id = model.add_input_line(1, 0, Source::parse("Rud")).unwrap();
        let line = model.input_line(id).unwrap();
        assert_eq!(line.side, Side::Both);
        assert_eq!(line.weight, Amount::Percent(100));
        assert!(line.curve.is_none());
        model.move_input_line(id, 0, 0).unwrap();
        assert_eq!(sources(&reread(&model))[0], (0, "Rud".into()));
        model.move_input_line(id, 31, 0).unwrap();
        assert_eq!(
            sources(&reread(&model)).last().unwrap(),
            &(31, "Rud".into())
        );
        model.delete_input_line(id).unwrap();
        assert!(matches!(
            model.delete_input_line(id),
            Err(Error::NoSuchInputLine)
        ));
        assert_eq!(sources(&model), before);
        assert!(!model.has_changes());
        while model.add_input_line(5, 0, Source::parse("Rud")).is_ok() {}
        assert_eq!(model.input_lines().len(), MAX_INPUT_LINES);
    }
}

#[test]
fn a_new_name_or_input_is_offered_at_once() {
    let mut model = model(RADIO);
    let input = Source::from(SourceKind::Input(9));
    let settings = RadioSettings::from_bytes(b"board: t15\n");
    assert!(!model.source_choices(settings.hardware()).contains(&input));
    model.add_input_line(9, 0, Source::parse("Rud")).unwrap();
    model.set_input_name(9, "New").unwrap();
    model
        .edit_output(6, OutputEdit::Name("Gear".into()))
        .unwrap();
    assert!(model.source_choices(settings.hardware()).contains(&input));
    let names = model.source_names(&SourceNames::default());
    assert_eq!(names.get(&SourceKind::Input(9)), Some("New"));
    assert_eq!(names.get(&SourceKind::Channel(6)), Some("Gear"));
}

/// The mixes in the file aren't in channel order. They only move if a mix is
/// edited.
#[test]
fn editing_one_part_leaves_the_others_as_they_are() {
    let mut edited = model(RADIO);
    edited.edit_output(3, OutputEdit::Reversed(true)).unwrap();
    assert_eq!(edited.changed_parts(), [Part::Outputs]);
    let expected = RADIO.replacen("   4:\n", "   3:\n      revert: 1\n   4:\n", 1);
    assert_eq!(text(&edited), expected);

    edited.reset_output(3).unwrap();
    edited.reset_output(0).unwrap();
    let output = &edited.outputs()[0];
    assert!(output.is_default());
    assert_eq!(output.name, "Motor");
    assert!(text(&edited).contains("futureSetting: 5"));
}

#[test]
fn new_sections_are_laid_out_like_the_file() {
    let mut edited = model("semver: 3.1.0\r\nheader: \r\n   name: \"A\"");
    edited.set_input_name(2, "b").unwrap();
    edited.set_input_name(1, "a").unwrap();
    assert_eq!(
        text(&edited),
        "semver: 3.1.0\r\nheader: \r\n   name: \"A\"\r\ninputNames:\r\n   1:\r\n      val: \"a\"\r\n   \
         2:\r\n      val: \"b\"\r\n"
    );
    let mut edited = model("semver: 2.12.0\nheader:\n  name: A\n");
    edited.edit_output(0, OutputEdit::Curve(1)).unwrap();
    assert!(text(&edited).ends_with("limitData:\n  0:\n    curve: 1\n"));
}

#[test]
fn one_part_that_is_unclear_leaves_the_others_editable() {
    for (bad, part) in [
        (
            "limitData:\n   0:\n      min: 1\n   0:\n      min: 2\n",
            Part::Outputs,
        ),
        ("limitData: 5\n", Part::Outputs),
        ("limitData:\n   x:\n      min: 1\n", Part::Outputs),
        (
            "limitData:\n   0:\n      min: 1\n     max: 2\n",
            Part::Outputs,
        ),
        ("extendedLimits:\n   a: 1\n", Part::Outputs),
        ("expoData:\n   0:\n      chn: 1\n", Part::Inputs),
        ("inputNames:\n -\n   val: a\n", Part::Inputs),
    ] {
        let mut model = model(&format!("semver: 3.1.0\n{bad}"));
        assert_eq!(
            model.problem(part).unwrap().kind,
            ProblemKind::BadLayout,
            "{bad}"
        );
        let result = match part {
            Part::Outputs => model.edit_output(0, OutputEdit::Curve(1)),
            _ => model.set_input_name(0, "a"),
        };
        assert!(matches!(result, Err(Error::NotEditable(_))));
        assert!(!model.has_same_part(part, &model.clone()));
        model.add_mix(0, 0, Source::parse("Rud")).unwrap();
        assert!(text(&model).starts_with(&format!("semver: 3.1.0\n{bad}")));
    }
}

#[test]
fn passes_parts_between_copies() {
    let mut other = model(OTHER);
    let original = model(RADIO);
    let parts = [Part::Mixes, Part::Inputs, Part::Outputs];
    assert_eq!(other.differences(&original), parts);
    for part in Part::ALL {
        other.replace_part(part, &original).unwrap();
        assert!(other.has_same_part(part, &original), "{part}");
        assert!(reread(&other).has_same_part(part, &original), "{part}");
    }
    assert!(other.differences(&original).is_empty());
    let text = text(&other);
    assert!(text.contains("limitData:\n  0:\n    min: 500\n"), "{text}");
    assert!(text.contains("    futureSetting: 5\n"));
    assert!(!text.contains("  2:\n    max: 100\n"));
}

#[test]
fn keeps_parts_that_only_changed_on_disk() {
    let folder = tempdir("parts");
    let path = folder.join("model1.yml");
    fs::write(&path, RADIO).unwrap();
    let mut model = Model::open(&path).unwrap();
    let id = model.input_lines()[0].id;
    model
        .edit_input_line(id, InputEdit::Name("Mine".into()))
        .unwrap();

    // Another part changed there: both changes are kept.
    let theirs = RADIO.replace("\"Motor\"", "\"Pump\"");
    fs::write(&path, &theirs).unwrap();
    assert_eq!(model.check_disk().unwrap(), DiskState::Changed);
    assert!(matches!(model.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
    let both = theirs.replace("\"Low\"", "\"Mine\"");
    assert_eq!(fs::read_to_string(&path).unwrap(), both);
    assert_eq!(model.outputs()[0].name, "Pump");
    assert_eq!(model.input_line(id).unwrap().name, "Mine");

    // The same part changed there: ask.
    model.set_input_name(0, "Me").unwrap();
    let theirs = both.replace("weight: 80", "weight: 70");
    fs::write(&path, &theirs).unwrap();
    let conflict = DiskState::Conflict(vec![Part::Inputs]);
    assert_eq!(model.check_disk().unwrap(), conflict);
    let Ok(SaveOutcome::ChangedOnDisk { on_disk, parts }) = model.save(Overwrite::Ask) else {
        panic!("not asked");
    };
    assert_eq!(parts, [Part::Inputs]);
    assert_eq!(on_disk.input_lines()[0].weight, Amount::Percent(70));
    assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
    let outcome = model.save(Overwrite::ChangedParts);
    assert!(matches!(outcome, Ok(SaveOutcome::Saved)));
    let mine = both.replace("\"Roll\"", "\"Me\"");
    assert_eq!(fs::read_to_string(&path).unwrap(), mine);
    fs::remove_dir_all(folder).unwrap();
}

fn tempdir(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("txw-{}-{name}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// What the radio does by itself to a model, as the specification describes it.
#[test]
fn undoes_what_the_radio_drops() {
    let sent = model(
        "limitData:
   0:
      min: SL1
      max: GV1
      name: \"Longname\"
      futureSetting: 5
   1:
      max: 100
expoData:
 -
   chn: 0
   srcRaw: SL1
   mode: 3
   weight: P3
   name: \"Longname\"
   curve:
      type: 1
      value: SL1
 -
   chn: 1
   srcRaw: Rud
   mode: 3
   weight: 100
inputNames:
   0:
      val: \"Aileron\"
",
    );
    let mut radio = model(
        "limitData:
   0:
      min: \"NONE\"
      max: \"gv(0)\"
      revert: 0
      name: \"Longna\"
   1:
      max: 200
expoData:
 -
   chn: 0
   srcRaw: \"NONE\"
   mode: 3
   weight: \"NONE\"
   name: \"Longna\"
   curve:
      type: 1
      value: \"NONE\"
 -
   chn: 1
   srcRaw: \"Rud\"
   mode: 3
   weight: 50
inputNames:
   0:
      val: \"Aile\"
",
    );
    radio.restore_lost_settings(&sent, &T15);
    assert_eq!(radio.input_name(0), "Aileron");
    assert_eq!(radio.outputs()[0], sent.outputs()[0]);
    assert!(text(&radio).contains("futureSetting: 5"));
    assert_eq!(radio.input_lines()[0].source.to_string(), "SL1");
    // Someone changed these on the radio.
    assert_eq!(radio.outputs()[1].max, Limit::Tenths(1200));
    assert_eq!(radio.input_lines()[1].weight, Amount::Percent(50));
}

/// Damages the sample files in repeatable ways. Whatever is left must open
/// without a crash, and an edit must not change anything else.
#[test]
fn damaged_files_are_kept_as_they_are() {
    let mut state = 7u32;
    let mut random = |below: usize| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as usize % below
    };
    let pieces = ["\n", "\r\n", " ", "-", ":", "\"", "\\x", "\t", " -\n", "0"];
    let mut edited = 0;
    for round in 0..4000 {
        let mut bytes = if round % 2 == 0 { RADIO } else { OTHER }
            .as_bytes()
            .to_vec();
        for _ in 0..=random(4) {
            let start = random(bytes.len());
            let end = (start + random(12)).min(bytes.len());
            bytes.splice(start..end, pieces[random(pieces.len())].bytes());
        }
        let original = Model::from_bytes("model1.yml", bytes.clone());
        let shown = bytes.escape_ascii();
        assert_eq!(original.to_bytes(), bytes);

        let mut model = original.clone();
        let channel = random(6) as u32;
        let edit = OutputEdit::Name("edited".into());
        if model.edit_output(channel, edit).is_ok() {
            edited += 1;
            let read = reread(&model);
            assert_eq!(read.outputs()[channel as usize].name, "edited", "{shown}");
            for (before, after) in original.outputs().iter().zip(read.outputs()) {
                assert!(before.channel == channel || *before == after, "{shown}");
            }
            for part in [Part::Mixes, Part::Inputs] {
                assert!(
                    original.problem(part).is_some() || read.has_same_part(part, &original),
                    "{shown}"
                );
            }
        }

        let mut model = original.clone();
        let Some(line) = model.input_lines().first().cloned() else {
            continue;
        };
        let curve = Curve::Custom(4);
        let result = model.edit_input_line(line.id, InputEdit::Curve(curve.clone()));
        if result.is_ok() {
            model.set_input_name(1, "new").unwrap();
            edited += 1;
            let read = reread(&model);
            assert!(read.has_same_part(Part::Inputs, &model), "{shown}");
            assert_eq!(read.input_lines()[0].curve, curve, "{shown}");
            assert_eq!(read.input_name(1), "new", "{shown}");
            for part in [Part::Mixes, Part::Outputs] {
                assert!(
                    original.problem(part).is_some() || read.has_same_part(part, &original),
                    "{shown}"
                );
            }
        }
    }
    assert!(edited > 2000, "only {edited} files could be edited");
}
