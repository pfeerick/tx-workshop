// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

/// Written like the radio does. `futureSetting` stands for anything unknown.
const PLANE: &str = r#"semver: 3.1.0
header:
   name: "Plane"
mixData:
 -
   destCh: 0
   srcRaw: I0
   weight: 100
   mltpx: ADD
   swtch: "NONE"
   flightModes: "000000000"
   name: "first"
   futureSetting: 7
 -
   destCh: 0
   srcRaw: ls(1)
   weight: gv(0)
   mltpx: REPL
   swtch: "L2"
   flightModes: "001000000"
   name: "second"
   curve:
      type: 3
      value: -2
 -
   destCh: 2
   srcRaw: ch(0)
   weight: 50
   mltpx: ADD
expoData:
 -
   srcRaw: Ail
   chn: 0
   mode: 3
   weight: 100
   name: "low"
 -
   srcRaw: tele(0)
   chn: 0
   mode: 3
   scale: 200
 -
   srcRaw: Ele
   chn: 1
   mode: 3
   weight: 80
inputNames:
   0:
      val: "Roll"
   1:
      val: "Ptch"
limitData:
   0:
      name: "AilR"
curves:
   1:
      type: 1
      points: -2
      name: "Exp"
      futureSetting: 5
   3:
      smooth: 1
points:
   5:
      val: -100
   6:
      val: 10
   7:
      val: 100
   8:
      val: 5
   14:
      val: 1
flightModeData:
   2:
      name: "Launch"
      swtch: "SB0"
gvars:
   0:
      name: "Rte"
logicalSw:
   0:
      func: FUNC_VPOS
      def: "I0,20"
      lsState: 1
      futureSetting: 5
   1:
      func: FUNC_AND
      def: "SA2,!L1"
      andsw: "L2"
      delay: 5
   2:
      func: FUNC_VEQUAL
      def: "ls(2),0"
customFn:
   0:
      swtch: "SA2"
      func: PLAY_TRACK
      def: "hello,1,1x"
   1:
      swtch: "L2"
      func: OVERRIDE_CHANNEL
      def: "0,120,1"
   2:
      swtch: "SF2"
      func: RESET
      def: "Tmr1,1"
extendedLimits: 1
telemetrySensors:
   0:
      type: TYPE_CUSTOM
      id1:
         id: 5
      id2:
         instance: 3
      label: "VFAS"
      unit: 1
      prec: 1
   1:
      type: TYPE_CALCULATED
      id1:
         persistentValue: 312
      id2:
         formula: FORMULA_CONSUMPTION
      label: "mAh"
      unit: 14
      persistent: 1
      cfg:
         consumption:
            source: 3
   2:
      type: TYPE_CUSTOM
      id1:
         id: 6
      label: "Curr"
      unit: 2
      prec: 1
"#;

/// Written like other tools do, with little in it.
const GLIDER: &str = "semver: 3.1.0
mixData:
  - destCh: 3
    srcRaw: Thr
    weight: 100
logicalSw:
  4:
    func: FUNC_TIMER
    def: \"5,5\"
other: 1
";

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn radio(settings: &str) -> Hardware {
    let settings = RadioSettings::from_bytes(settings.as_bytes());
    settings.hardware().clone()
}

fn t15() -> Hardware {
    radio("board: t15\n")
}

fn mix(model: &Model, index: usize) -> LineId {
    LineId::Mix(model.mixes()[index].id)
}

fn input_line(model: &Model, index: usize) -> LineId {
    LineId::InputLine(model.input_lines()[index].id)
}

fn pasted(outcome: Result<PasteOutcome, Error>) -> Pasted {
    match outcome.unwrap() {
        PasteOutcome::Pasted(pasted) => pasted,
        PasteOutcome::Filled(filled) => panic!("{filled:?} have something"),
    }
}

/// Copies lines and pastes them where they were.
fn copy_to(from: &Model, lines: &[LineId], to: &mut Model) -> Pasted {
    let copied = from.copy_lines(lines, &t15()).unwrap();
    pasted(to.paste_lines(&copied, PastePlace::Own, false, &t15()))
}

fn notes(pasted: &Pasted) -> Vec<(NoteKind, &str)> {
    let notes = pasted.notes.iter();
    notes.map(|note| (note.kind, note.text.as_str())).collect()
}

/// What a line of one model says about its new place in another one.
fn notes_for(from: &str, line: impl Fn(&Model) -> LineId, to: &str) -> Vec<(NoteKind, String)> {
    let from = model(from);
    let pasted = copy_to(&from, &[line(&from)], &mut model(to));
    let notes = pasted.notes.into_iter();
    notes.map(|note| (note.kind, note.text)).collect()
}

/// The names of the mixes in each channel.
fn mix_names(model: &Model) -> Vec<(u32, String)> {
    let mixes = model.mixes().into_iter();
    mixes.map(|mix| (mix.channel.unwrap(), mix.name)).collect()
}

fn named(names: &[(u32, &str)]) -> Vec<(u32, String)> {
    let names = names.iter();
    names.map(|(at, name)| (*at, name.to_string())).collect()
}

#[test]
fn duplicate_mixes() {
    let mut plane = model(PLANE);
    let original = plane.mixes()[0].clone();
    let result = plane
        .duplicate_lines(&[mix(&model(PLANE), 0)], &t15())
        .unwrap_err();
    assert!(matches!(result, Error::NoSuchMix));

    let line = LineId::Mix(original.id);
    let result = plane.duplicate_lines(&[line], &t15()).unwrap();
    assert_eq!(result.notes, []);
    assert_eq!(result.lines, [mix(&plane, 1)]);
    assert_ne!(result.lines, [line]);
    // Everything else is as it was, also what the app doesn't know.
    let start = PLANE.find(" -\n").unwrap();
    let end = start + PLANE[start + 3..].find(" -\n").unwrap() + 3;
    let expected = format!("{}{}", &PLANE[..end], &PLANE[start..]);
    assert_eq!(text(&plane), expected);

    // Several go after the last one of their channel.
    let mut plane = model(PLANE);
    let extra = plane.add_mix(0, 9, SourceKind::Max.into()).unwrap();
    let name = MixEdit::Name("third".into());
    plane.edit_mix(extra, name).unwrap();
    let lines = [mix(&plane, 3), mix(&plane, 1), mix(&plane, 0)];
    let result = plane.duplicate_lines(&lines, &t15()).unwrap();
    let expected = [
        (0, "first"),
        (0, "second"),
        (0, "first"),
        (0, "second"),
        (0, "third"),
        (2, ""),
        (2, ""),
    ];
    assert_eq!(mix_names(&plane), named(&expected));
    assert_eq!(
        result.lines,
        [mix(&plane, 2), mix(&plane, 3), mix(&plane, 6)]
    );
}

#[test]
fn paste_mixes_in_another_channel() {
    let mut plane = model(PLANE);
    let both = [mix(&plane, 0), mix(&plane, 1)];
    let copied = plane.copy_lines(&both, &t15()).unwrap();
    assert_eq!(copied.kind(), LineKind::Mix);
    // The copies stay as they were.
    let (LineId::Mix(first), LineId::Mix(second)) = (both[0], both[1]) else {
        panic!("not mixes");
    };
    plane.edit_mix(first, MixEdit::Name("new".into())).unwrap();
    plane.delete_mix(second).unwrap();
    let place = PastePlace::In {
        group: 2,
        position: 0,
    };
    let result = pasted(plane.paste_lines(&copied, place, false, &t15()));
    assert_eq!(result.notes, []);
    let expected = [(0, "new"), (2, "first"), (2, "second"), (2, "")];
    assert_eq!(mix_names(&plane), named(&expected));
    assert_eq!(result.lines, [mix(&plane, 1), mix(&plane, 2)]);
    // Again, and last.
    let place = PastePlace::In {
        group: 2,
        position: usize::MAX,
    };
    let again = pasted(plane.paste_lines(&copied, place, false, &t15()));
    assert_eq!(again.lines, [mix(&plane, 4), mix(&plane, 5)]);
    assert_ne!(again.lines, result.lines);

    for place in [
        PastePlace::In {
            group: 32,
            position: 0,
        },
        PastePlace::At(1),
    ] {
        let before = text(&plane);
        let result = plane.paste_lines(&copied, place, false, &t15());
        assert!(matches!(result, Err(Error::BadValue(_))));
        assert_eq!(text(&plane), before);
    }
}

#[test]
fn paste_in_a_file_with_another_style() {
    let plane = model(PLANE);
    let mut glider = model(GLIDER);
    copy_to(&plane, &[mix(&plane, 1)], &mut glider);
    copy_to(&plane, &[LineId::LogicalSwitch(1)], &mut glider);
    copy_to(&plane, &[LineId::Sensor(3)], &mut glider);
    copy_to(&plane, &[input_line(&plane, 0)], &mut glider);
    let expected = r#"semver: 3.1.0
mixData:
  - destCh: 0
    srcRaw: ls(1)
    weight: gv(0)
    mltpx: REPL
    swtch: "L2"
    flightModes: "001000000"
    name: "second"
    curve:
      type: 3
      value: -2
  - destCh: 3
    srcRaw: Thr
    weight: 100
logicalSw:
  0:
    func: FUNC_VPOS
    def: "I0,20"
    futureSetting: 5
  4:
    func: FUNC_TIMER
    def: "5,5"
other: 1
expoData:
  - srcRaw: Ail
    chn: 0
    mode: 3
    weight: 100
    name: "low"
inputNames:
  0:
    val: "Roll"
telemetrySensors:
  2:
    type: TYPE_CUSTOM
    id1:
      id: 6
    label: "Curr"
    unit: 2
    prec: 1
"#;
    assert_eq!(text(&glider), expected);

    // And back.
    let mut plane = model("semver: 3.1.0\nheader:\n   name: \"x\"\n");
    copy_to(&glider, &[LineId::LogicalSwitch(1)], &mut plane);
    let expected = "semver: 3.1.0\nheader:\n   name: \"x\"\nlogicalSw:\n   0:\n      \
                    func: FUNC_VPOS\n      def: \"I0,20\"\n      futureSetting: 5\n";
    assert_eq!(text(&plane), expected);
}

#[test]
fn input_lines_bring_a_name() {
    let mut plane = model(PLANE);
    let roll = [input_line(&plane, 0), input_line(&plane, 1)];
    let copied = plane.copy_lines(&roll, &t15()).unwrap();
    // A whole input.
    let free = plane.free_input().unwrap();
    assert_eq!(free, 2);
    let place = PastePlace::In {
        group: free,
        position: 0,
    };
    let result = pasted(plane.paste_lines(&copied, place, false, &t15()));
    assert_eq!(result.notes, []);
    assert_eq!(plane.input_name(free), "Roll");
    let of_input = |input| {
        let lines = plane.input_lines().into_iter();
        let own = lines.filter(|line| line.input == Some(input));
        own.map(|line| (line.name, line.scale)).collect::<Vec<_>>()
    };
    assert_eq!(of_input(free), [("low".into(), 0), (String::new(), 200)]);
    assert_eq!(of_input(free), of_input(0));
    // Not to an input that has its own.
    let place = PastePlace::In {
        group: 1,
        position: 0,
    };
    let result = pasted(plane.paste_lines(&copied, place, false, &t15()));
    assert_eq!(result.lines[0], input_line(&plane, 2));
    assert_eq!(plane.input_name(1), "Ptch");

    // One that is used or named isn't free.
    let used = "mixData:\n - \n   destCh: 0\n   srcRaw: I0\ninputNames:\n   1:\n      val: \"x\"\n\
                logicalSw:\n   0:\n      func: FUNC_VPOS\n      def: \"!I2,5\"\n";
    assert_eq!(model(used).free_input(), Some(3));
}

#[test]
fn duplicate_numbered_lines() {
    let mut plane = model(PLANE);
    let one = plane
        .duplicate_lines(&[LineId::Function(1)], &t15())
        .unwrap();
    assert_eq!(one.lines, [LineId::Function(4)]);
    assert_eq!(one.notes, []);
    let functions = plane.special_functions();
    assert_eq!(functions[3].action, functions[0].action);
    assert_eq!(functions[3].switch, functions[0].switch);
    let expected = PLANE.replace(
        "extendedLimits",
        "   3:\n      swtch: \"SA2\"\n      func: PLAY_TRACK\n      def: \"hello,1,1x\"\n\
         extendedLimits",
    );
    assert_eq!(text(&plane), expected);

    // What the radio stored stays behind.
    let two = plane.duplicate_lines(&[LineId::Sensor(2)], &t15()).unwrap();
    assert_eq!(two.lines, [LineId::Sensor(4)]);
    assert_eq!(two.notes, []);
    let expected = "   3:\n      type: TYPE_CALCULATED\n      id2:\n         \
                    formula: FORMULA_CONSUMPTION\n      label: \"mAh\"\n      unit: 14\n      \
                    persistent: 1\n      cfg:\n         consumption:\n            source: 3\n";
    assert!(text(&plane).ends_with(expected));

    let nothing = plane.duplicate_lines(&[LineId::Function(9)], &t15());
    assert!(matches!(nothing, Err(Error::BadValue(_))));
    let mixed = [LineId::Function(1), LineId::Sensor(1)];
    assert!(plane.copy_lines(&mixed, &t15()).is_err());
    assert!(plane.copy_lines(&[], &t15()).is_err());
    assert!(plane.copy_lines(&[LineId::Curve(0)], &t15()).is_err());
}

#[test]
fn lines_that_use_each_other_follow() {
    let mut plane = model(PLANE);
    let lines = [2, 3, 1].map(LineId::LogicalSwitch);
    let result = plane.duplicate_lines(&lines, &t15()).unwrap();
    assert_eq!(result.lines, [4, 5, 6].map(LineId::LogicalSwitch));
    let file = text(&plane);
    for expected in [
        "   3:\n      func: FUNC_VPOS\n      def: \"I0,20\"\n      futureSetting: 5\n",
        "   4:\n      func: FUNC_AND\n      def: \"SA2,!L4\"\n      andsw: \"L5\"\n      delay: 5\n",
        "   5:\n      func: FUNC_VEQUAL\n      def: \"ls(5),0\"\n",
    ] {
        assert!(file.contains(expected), "{expected}");
    }
    // The originals are untouched.
    assert!(file.starts_with(&PLANE[..PLANE.find("customFn").unwrap()]));
    assert_eq!(
        notes(&result),
        [
            (
                NoteKind::FollowsCopy,
                "What used L01 uses its copy now, L04."
            ),
            (
                NoteKind::FollowsCopy,
                "What used L02 uses its copy now, L05."
            ),
        ]
    );
    assert!(result.notes.iter().all(|note| !note.kind.is_warning()));
    let both = [5, 6].map(LineId::LogicalSwitch);
    assert_eq!(result.notes[1].lines, both);

    // Alone, the copy keeps using the original.
    let result = plane
        .duplicate_lines(&[LineId::LogicalSwitch(3)], &t15())
        .unwrap();
    assert_eq!(result.notes, []);
    assert!(text(&plane).contains("   6:\n      func: FUNC_VEQUAL\n      def: \"ls(2),0\"\n"));

    // Sensors do the same.
    let mut plane = model(PLANE);
    let lines = [2, 3].map(LineId::Sensor);
    let result = plane.duplicate_lines(&lines, &t15()).unwrap();
    assert_eq!(result.lines, [4, 5].map(LineId::Sensor));
    let calculation = Calculation::Consumption { sensor: 5 };
    assert_eq!(plane.sensors()[3].kind, SensorKind::Calculated(calculation));
    let text = "What used Sensor 3 uses its copy now, Sensor 5.";
    assert_eq!(notes(&result), [(NoteKind::FollowsCopy, text)]);
}

#[test]
fn curves_move_their_points() {
    let mut plane = model(PLANE);
    let before = plane.custom_curves();
    let result = plane.duplicate_lines(&[LineId::Curve(2)], &t15()).unwrap();
    // CV3 is unused, CV4 is not.
    assert_eq!(result.lines, [LineId::Curve(3)]);
    assert_eq!(result.notes, []);
    let after = plane.custom_curves();
    for (index, curve) in after.iter().enumerate() {
        let expected = if index == 2 { 1 } else { index };
        let expected = &before[expected];
        assert_eq!(
            (&curve.name, &curve.heights, &curve.positions, curve.smooth),
            (
                &expected.name,
                &expected.heights,
                &expected.positions,
                expected.smooth
            ),
        );
    }
    assert!(text(&plane).contains(
        "   2:\n      type: 1\n      points: -2\n      name: \"Exp\"\n      futureSetting: 5\n"
    ));

    // To another model, over a longer one.
    let long = "curves:\n  1:\n    points: 12\n  2:\n    name: \"Nxt\"\npoints:\n  5:\n    val: 9\n  \
                21:\n    val: 9\n  22:\n    val: 33\n";
    let mut other = model(long);
    assert_eq!(other.custom_curves()[2].heights, [33, 0, 0, 0, 0]);
    let copied = model(PLANE)
        .copy_lines(&[LineId::Curve(2)], &t15())
        .unwrap();
    let outcome = other.paste_lines(&copied, PastePlace::At(2), false, &t15());
    let filled = PasteOutcome::Filled(vec![LineId::Curve(2)]);
    assert_eq!(outcome.unwrap(), filled);
    assert_eq!(text(&other), long);
    pasted(other.paste_lines(&copied, PastePlace::At(2), true, &t15()));
    let curves = other.custom_curves();
    assert_eq!(curves[1], before[1]);
    assert_eq!(curves[2].heights, [33, 0, 0, 0, 0]);
    assert_eq!(curves[2].name, "Nxt");
}

#[test]
fn curves_only_fit_together() {
    // 23 curves of 17 points, one of 16 and 8 of 5 make 447.
    let long = |count: u8, more: &str| {
        let long = (0..count).map(|curve| format!("   {curve}:\n      points: 12\n"));
        format!("curves:\n{}{more}", long.collect::<String>())
    };
    let source = model(&long(2, "   2:\n      points: -3\n"));
    // 32 curves of 16 numbers are exactly enough.
    let full = (0..32).map(|curve| format!("   {curve}:\n      points: 11\n"));
    let full = format!("curves:\n{}", full.collect::<String>());
    let mut other = model(&full);
    let two = [1, 3].map(LineId::Curve);
    let copied = source.copy_lines(&two, &t15()).unwrap();
    // The first needs one more, and the second gives back more than that.
    let result = pasted(other.paste_lines(&copied, PastePlace::At(1), true, &t15()));
    assert_eq!(result.lines, [1, 2].map(LineId::Curve));
    assert_eq!(other.custom_curves()[0].heights.len(), 17);
    assert_eq!(other.custom_curves()[1].heights.len(), 2);

    let mut other = model(&full);
    let two = [1, 2].map(LineId::Curve);
    let copied = source.copy_lines(&two, &t15()).unwrap();
    let result = other.paste_lines(&copied, PastePlace::At(1), true, &t15());
    assert!(matches!(result, Err(Error::TooManyCurvePoints)));
    assert_eq!(text(&other), full);
    // Without a free one.
    let result = other.paste_lines(&copied, PastePlace::Own, false, &t15());
    assert!(matches!(result, Err(Error::BadValue(_))));
}

#[test]
fn filled_places_need_a_yes() {
    let plane = model(PLANE);
    let copied = plane
        .copy_lines(&[1, 2].map(LineId::LogicalSwitch), &t15())
        .unwrap();
    let mut glider = model(GLIDER);
    let outcome = glider.paste_lines(&copied, PastePlace::At(4), false, &t15());
    let filled = PasteOutcome::Filled(vec![LineId::LogicalSwitch(5)]);
    assert_eq!(outcome.unwrap(), filled);
    assert_eq!(text(&glider), GLIDER);
    let result = pasted(glider.paste_lines(&copied, PastePlace::At(4), true, &t15()));
    assert_eq!(result.lines, [4, 5].map(LineId::LogicalSwitch));
    assert!(text(&glider).contains("  4:\n    func: FUNC_AND\n    def: \"SA2,!L4\"\n"));

    // On its own number it goes to the next free one.
    let mut other = model(&GLIDER.replace("  4:", "  0:"));
    let result = pasted(other.paste_lines(&copied, PastePlace::Own, false, &t15()));
    assert_eq!(result.lines, [2, 3].map(LineId::LogicalSwitch));

    // Past the end.
    let result = glider.paste_lines(&copied, PastePlace::At(64), true, &t15());
    assert!(matches!(result, Err(Error::BadValue(_))));
    let result = glider.paste_lines(&copied, PastePlace::At(0), true, &t15());
    assert!(matches!(result, Err(Error::BadValue(_))));
    let place = PastePlace::In {
        group: 0,
        position: 0,
    };
    assert!(glider.paste_lines(&copied, place, true, &t15()).is_err());

    // A function that someone has only given a switch.
    let started = "customFn:\n   0:\n      swtch: \"SA0\"\n";
    let copied = plane.copy_lines(&[LineId::Function(1)], &t15()).unwrap();
    let outcome = model(started).paste_lines(&copied, PastePlace::At(1), false, &t15());
    let filled = PasteOutcome::Filled(vec![LineId::Function(1)]);
    assert_eq!(outcome.unwrap(), filled);
}

#[test]
fn replacing_a_sensor_leaves_nothing_of_it() {
    let mut plane = model(PLANE);
    let copied = plane.copy_lines(&[LineId::Sensor(1)], &t15()).unwrap();
    let result = pasted(plane.paste_lines(&copied, PastePlace::At(2), true, &t15()));
    assert_eq!(result.notes, []);
    let expected = "   1:\n      type: TYPE_CUSTOM\n      id1:\n         id: 5\n      id2:\n         \
                    instance: 3\n      label: \"VFAS\"\n      unit: 1\n      prec: 1\n   2:\n";
    assert!(text(&plane).contains(expected));
}

#[test]
fn limits_of_a_model() {
    let mut plane = model(PLANE);
    let source: Source = SourceKind::Max.into();
    while plane.mixes().len() < MAX_MIXES - 2 {
        plane.add_mix(9, 0, source.clone()).unwrap();
    }
    let three = [0, 1, 2].map(|index| mix(&plane, index));
    let before = text(&plane);
    let result = plane.duplicate_lines(&three, &t15());
    assert!(matches!(result, Err(Error::TooManyMixes)));
    assert_eq!(text(&plane), before);
    plane.duplicate_lines(&three[1..], &t15()).unwrap();
    assert_eq!(plane.mixes().len(), MAX_MIXES);

    while plane.input_lines().len() < MAX_INPUT_LINES {
        plane.add_input_line(9, 0, source.clone()).unwrap();
    }
    let line = input_line(&plane, 0);
    let result = plane.duplicate_lines(&[line], &t15());
    assert!(matches!(result, Err(Error::TooManyInputLines)));

    // Sensors go by the radio.
    let sensors = |count: u8| {
        let all = (0..count).map(|number| format!("   {number}:\n      label: \"S{number}\"\n"));
        format!("telemetrySensors:\n{}", all.collect::<String>())
    };
    let gx12 = radio("board: gx12\n");
    let mut full = model(&sensors(gx12.radio.sensors));
    let one = [LineId::Sensor(1)];
    assert!(full.duplicate_lines(&one, &gx12).is_err());
    assert!(full.duplicate_lines(&one, &t15()).is_ok());
    // A high number becomes a low one.
    let copied = full
        .copy_lines(&[LineId::Sensor(gx12.radio.sensors + 1)], &t15())
        .unwrap();
    let mut other = model(&sensors(3));
    let result = pasted(other.paste_lines(&copied, PastePlace::Own, false, &gx12));
    assert_eq!(result.lines, [LineId::Sensor(4)]);
}

#[test]
fn numbers_that_something_uses() {
    let used = r#"semver: 3.1.0
mixData:
 -
   destCh: 0
   srcRaw: MAX
   swtch: "L2"
logicalSw:
   0:
      func: FUNC_TIMER
      def: "5,5"
flightModeData:
   1:
      swtch: "!L1"
customFn:
   0:
      swtch: "L2"
      func: VOLUME
      def: "ls(1),1"
limitData:
   3:
      curve: -7
"#;
    // L02 is free, but it isn't unused.
    let mut other = model(used);
    let result = other
        .duplicate_lines(&[LineId::LogicalSwitch(1)], &t15())
        .unwrap();
    assert_eq!(result.lines, [LineId::LogicalSwitch(3)]);
    assert_eq!(result.notes, []);
    // It keeps its own number even then, because it may be what they are for.
    let result = copy_to(&model(PLANE), &[LineId::LogicalSwitch(2)], &mut other);
    assert_eq!(result.lines, [LineId::LogicalSwitch(2)]);
    let text = "The mixes and special functions here already used L02, so they use this one now.";
    assert_eq!(result.notes[0].text, text);
    assert_eq!(result.notes[0].kind, NoteKind::AlreadyUsed);

    let copied = model(PLANE)
        .copy_lines(&[LineId::LogicalSwitch(1)], &t15())
        .unwrap();
    let result = pasted(other.paste_lines(&copied, PastePlace::At(1), true, &t15()));
    let text = "The flight modes, logical switches and special functions here already used L01, so \
                they use this one now.";
    assert_eq!(result.notes[0].text, text);

    let copied = model(PLANE)
        .copy_lines(&[LineId::Curve(2)], &t15())
        .unwrap();
    let result = pasted(other.paste_lines(&copied, PastePlace::At(7), false, &t15()));
    let text = "The outputs here already used CV7, so they use this one now.";
    assert_eq!(notes(&result), [(NoteKind::AlreadyUsed, text)]);
}

#[test]
fn what_a_mix_uses_can_be_missing() {
    // The same model is always the same, whatever changed in it.
    let plane = model(PLANE);
    let mut changed = plane.clone();
    changed.set_input_name(0, "Left").unwrap();
    changed.clear_custom_curve(2).unwrap();
    changed.clear_logical_switch(1).unwrap();
    let mixes = [0, 1, 2].map(|index| mix(&plane, index));
    assert_eq!(copy_to(&plane, &mixes, &mut changed).notes, []);
    // And so is one with the same in it.
    let mut twin = model(PLANE);
    let copied = plane.copy_lines(&mixes, &t15()).unwrap();
    let place = PastePlace::In {
        group: 9,
        position: 0,
    };
    let result = pasted(twin.paste_lines(&copied, place, false, &t15()));
    assert_eq!(result.notes, []);

    let mut glider = model(GLIDER);
    let result = copy_to(&plane, &mixes, &mut glider);
    let not_set_up = |text| (NoteKind::NotSetUp, text);
    assert_eq!(
        notes(&result),
        [
            not_set_up("I01 isn't set up here, and was “Roll”."),
            not_set_up("L01 isn't set up here."),
            not_set_up("GV1 isn't set up here, and was “Rte”."),
            not_set_up("CV2 isn't set up here, and was “Exp”."),
            not_set_up("L02 isn't set up here."),
            not_set_up("FM2 isn't set up here, and was “Launch”."),
        ]
    );
    assert_eq!(result.notes[0].lines, [mix(&glider, 0)]);
    assert_eq!(result.notes[1].lines, [mix(&glider, 1)]);
    assert!(result.notes.iter().all(|note| note.kind.is_warning()));
    // CH1 came along, and only its name is missing.
    let third = copy_to(&plane, &[mix(&plane, 2)], &mut glider);
    let text = "CH3 already had mixes here, which work together with this.";
    assert_eq!(notes(&third), [(NoteKind::JoinsOthers, text)]);
}

#[test]
fn what_a_line_uses_can_be_something_else() {
    let other = PLANE
        .replace("\"Roll\"", "\"Thr\"")
        .replace("\"Rte\"", "\"\"")
        .replace("\"Launch\"", "\"Land\"")
        .replace("      val: 10\n", "      val: 20\n")
        .replace("\"I0,20\"", "\"I0,30\"")
        .replace("\"SA2,!L1\"", "\"SA0,!L1\"");
    let plane = model(PLANE);
    let place = PastePlace::In {
        group: 9,
        position: 0,
    };
    let copied = plane
        .copy_lines(&[0, 1].map(|index| mix(&plane, index)), &t15())
        .unwrap();
    let result = pasted(model(&other).paste_lines(&copied, place, false, &t15()));
    assert_eq!(
        notes(&result),
        [
            (NoteKind::OtherName, "I01 is “Thr” here, and was “Roll”."),
            (
                NoteKind::SetUpDifferently,
                "L01 is set up differently here."
            ),
            (NoteKind::NotSetUp, "GV1 isn't set up here, and was “Rte”."),
            (
                NoteKind::SetUpDifferently,
                "CV2 is set up differently here."
            ),
            (
                NoteKind::SetUpDifferently,
                "L02 is set up differently here."
            ),
            (NoteKind::OtherName, "FM2 is “Land” here, and was “Launch”."),
        ]
    );

    // The channel itself, and an input that has the same name but not the same
    // lines.
    let other = other
        .replace("\"AilR\"", "\"Gear\"")
        .replace("\"Thr\"", "\"Roll\"")
        .replace("weight: 100", "weight: 90");
    let result = notes_for(PLANE, |plane| mix(plane, 0), &other);
    let expected = [
        (NoteKind::OtherName, "CH1 is “Gear” here, and was “AilR”."),
        (
            NoteKind::JoinsOthers,
            "CH1 already had mixes here, which work together with this.",
        ),
    ];
    assert_eq!(result, expected.map(|(kind, text)| (kind, text.into())));
}

/// The notes for the first special function of one model in another one.
fn function_notes(from: &str, to: &str) -> Vec<(NoteKind, String)> {
    notes_for(from, |_| LineId::Function(1), to)
}

fn function(switch: &str, function: &str, values: &str) -> String {
    format!(
        "customFn:\n   0:\n      swtch: \"{switch}\"\n      func: {function}\n      \
         def: \"{values}\"\n"
    )
}

#[track_caller]
fn check(notes: Vec<(NoteKind, String)>, expected: &[(NoteKind, &str)]) {
    let notes: Vec<_> = notes.iter().map(|(kind, text)| (*kind, &**text)).collect();
    assert_eq!(notes, expected);
}

#[test]
fn what_a_function_uses() {
    let over = function("SA2", "OVERRIDE_CHANNEL", "0,120,1");
    let names = |name| format!("extendedLimits: 1\nlimitData:\n   0:\n      name: \"{name}\"\n");
    let from = format!("{over}{}", names("Thr"));
    check(function_notes(&from, &names("Thr")), &[]);
    check(
        function_notes(&from, &names("Ail").replace("Limits: 1", "Limits: 0")),
        &[
            (NoteKind::OtherName, "CH1 is “Ail” here, and was “Thr”."),
            (
                NoteKind::OutsideLimits,
                "The value that CH1 gets is outside its limits here.",
            ),
        ],
    );
    // Nothing used the channel there, and the value was outside its limits
    // already.
    check(
        function_notes(&over, "mixData:\n - \n   destCh: 0\n   srcRaw: MAX\n"),
        &[(
            NoteKind::NowSetUp,
            "CH1 is set up here, and wasn't set up where this came from.",
        )],
    );

    // A variable from -10 to 50 in steps of 1, and one of tenths.
    let variable = |name, decimals| {
        format!(
            "gvars:\n   1:\n      name: \"{name}\"\n      min: 1014\n      max: 974\n      \
             prec: {decimals}\n"
        )
    };
    let set = |values| {
        let function = function("SA2", "ADJUST_GVAR", values);
        format!("{function}{}", variable("Rte", 0))
    };
    let narrow = variable("Rte", 0).replace("974", "984");
    check(function_notes(&set("1,Cst,40,1"), &narrow), &[]);
    let outside = (
        NoteKind::OutsideLimits,
        "The value that GV2 gets is outside its limits here.",
    );
    check(function_notes(&set("1,Cst,50,1"), &narrow), &[outside]);
    check(function_notes(&set("1,IncDec,-60,1"), &narrow), &[outside]);
    check(
        function_notes(&set("1,Cst,5,1"), &variable("Rte", 1)),
        &[(
            NoteKind::SetUpDifferently,
            "GV2 has another number of decimals here.",
        )],
    );
    check(
        function_notes(&set("2,GVar,!gv(1),1"), &variable("Exp", 1)),
        &[(NoteKind::OtherName, "GV2 is “Exp” here, and was “Rte”.")],
    );

    // Timers, screens and sensors.
    let timer = "timers:\n   1:\n      mode: ON\n      swtch: \"SA2\"\n";
    let from = format!("{}{timer}", function("SA2", "RESET", "Tmr2,1"));
    check(function_notes(&from, timer), &[]);
    let expected = (NoteKind::NotSetUp, "Tmr2 isn't set up here.");
    check(function_notes(&from, "other: 1\n"), &[expected]);
    let from = format!("{}{timer}", function("SA2", "SET_TIMER", "Tmr2,60,1"));
    check(
        function_notes(&from, &timer.replace("SA2", "SA0")),
        &[(
            NoteKind::SetUpDifferently,
            "Tmr2 is set up differently here.",
        )],
    );
    let screens = "screenData:\n   0:\n      LayoutId: \"Layout1x1\"\n   1:\n      \
                   LayoutId: \"Layout1x1\"\n";
    let from = format!("{}{screens}", function("SA2", "SET_SCREEN", "2,1,1x"));
    check(function_notes(&from, screens), &[]);
    let expected = (NoteKind::NotSetUp, "Screen 2 isn't set up here.");
    check(function_notes(&from, "other: 1\n"), &[expected]);
    let sensor = "telemetrySensors:\n   4:\n      label: \"mAh\"\n      unit: 14\n";
    let from = format!("{}{sensor}", function("SA2", "RESET", "4,1"));
    check(function_notes(&from, sensor), &[]);
    let expected = (
        NoteKind::NotSetUp,
        "Sensor 5 isn't set up here, and was “mAh”.",
    );
    check(function_notes(&from, "other: 1\n"), &[expected]);
    let from = format!("{}{sensor}", function("T5", "PLAY_VALUE", "tele(-4),1,1x"));
    check(
        function_notes(&from, &sensor.replace("unit: 14", "unit: 1")),
        &[(
            NoteKind::SetUpDifferently,
            "Sensor 5 has another unit or number of decimals here.",
        )],
    );
}

#[test]
fn what_other_settings_can_be() {
    let source = |name: &str| {
        format!("mixData:\n - \n   destCh: 5\n   srcRaw: {name}\n   swtch: \"NONE\"\n")
    };
    let first = |model: &Model| mix(model, 0);
    let trainer = "trainerData:\n   mode: MASTER_TRAINER_JACK\n";
    let from = format!("{}{trainer}", source("tr(0)"));
    check(notes_for(&from, first, trainer), &[]);
    let expected = (NoteKind::NotSetUp, "The trainer isn't set up here.");
    let student = "trainerData:\n   mode: SLAVE\n";
    check(notes_for(&from, first, student), &[expected]);

    let helicopter = "swashR:\n   type: TYPE_120\n   value: 0\n";
    let from = format!("{}{helicopter}", source("CYC2"));
    check(notes_for(&from, first, helicopter), &[]);
    check(
        notes_for(&from, first, "other: 1\n"),
        &[(NoteKind::NotSetUp, "The helicopter mix isn't set up here.")],
    );
    let hidden = format!("{helicopter}modelHeliDisabled: OFF\n");
    check(
        notes_for(&from, first, &hidden),
        &[(NoteKind::NotSetUp, "The helicopter mix isn't set up here.")],
    );
    check(
        notes_for(&from, first, &helicopter.replace("120", "90")),
        &[(
            NoteKind::SetUpDifferently,
            "The helicopter mix is set up differently here.",
        )],
    );

    let script = |file| format!("scriptsData:\n   0:\n      file: \"{file}\"\n");
    let from = format!("{}{}", source("lua(0,1)"), script("gain"));
    check(notes_for(&from, first, &script("gain")), &[]);
    check(
        notes_for(&from, first, &script("other")),
        &[(
            NoteKind::SetUpDifferently,
            "LUA1 is set up differently here.",
        )],
    );

    let button = |name, kind| {
        format!("customSwitches:\n   SW2:\n      type: {kind}\n      name: \"{name}\"\n")
    };
    let from = source("MAX").replace("NONE", "SW22") + &button("Arm", "2POS");
    check(notes_for(&from, first, &button("Arm", "2POS")), &[]);
    check(
        notes_for(&from, first, &button("Gr", "TOGGLE")),
        &[(NoteKind::OtherName, "SW2 is “Gr” here, and was “Arm”.")],
    );
    let from = source("GR1") + &button("", "2POS");
    check(notes_for(&from, first, &button("", "2POS")), &[]);
    let group = button("", "2POS") + "      group: 2\n";
    check(
        notes_for(&from, first, &group),
        &[(
            NoteKind::SetUpDifferently,
            "GR1 is set up differently here.",
        )],
    );

    // A part that can't be read.
    let twice = "curves:\n   0:\n      smooth: 1\ncurves:\n   1:\n      smooth: 1\n";
    let from = source("MAX") + "   curve:\n      type: 3\n      value: 1\n";
    check(
        notes_for(&from, first, twice),
        &[(NoteKind::Unclear, "CV1 can't be compared, so check it.")],
    );
    let copied = model(PLANE)
        .copy_lines(&[LineId::Curve(2)], &t15())
        .unwrap();
    let mut other = model(twice);
    let result = other.paste_lines(&copied, PastePlace::Own, false, &t15());
    assert!(matches!(result, Err(Error::NotEditable(_))));
    assert_eq!(text(&other), twice);
    assert!(other.copy_lines(&[LineId::Curve(1)], &t15()).is_err());
}

#[test]
fn what_logical_switches_use() {
    // L02 is the same in both, but the L01 and I03 that it uses aren't.
    let switches = |first| {
        format!(
            "logicalSw:\n   0:\n      func: FUNC_VPOS\n      def: \"{first}\"\n   1:\n      \
             func: FUNC_AND\n      def: \"SA2,L1\"\n      andsw: \"L2\"\n"
        )
    };
    let from = format!("{}{}", function("L2", "VARIO", "1"), switches("I2,5"));
    check(function_notes(&from, &switches("I2,5")), &[]);
    check(
        function_notes(&from, &switches("I2,6")),
        &[(
            NoteKind::SetUpDifferently,
            "L01, which L02 uses, is set up differently here.",
        )],
    );
    let names = |name| format!("inputNames:\n   2:\n      val: \"{name}\"\n");
    let line = "expoData:\n - \n   srcRaw: Ail\n   chn: 2\n   mode: 3\n";
    let from = format!("{from}{}{line}", names("Roll"));
    let to = format!("{}{}{line}", switches("I2,5"), names("Thr"));
    let through = (
        NoteKind::OtherName,
        "I03, which L01 uses, is “Thr” here, and was “Roll”.",
    );
    check(function_notes(&from, &to), &[through]);

    // A number that is compared with something.
    let above = |source: &str, number| {
        format!("logicalSw:\n   0:\n      func: FUNC_VPOS\n      def: \"{source},{number}\"\n")
    };
    let limits = "extendedLimits: 1\n";
    let from = above("ch(4)", 120) + limits;
    let own = |_: &Model| LineId::LogicalSwitch(1);
    check(notes_for(&from, own, limits), &[]);
    check(
        notes_for(&from, own, "other: 1\n"),
        &[(
            NoteKind::OutsideLimits,
            "The number that CH5 is compared with is outside its limits here.",
        )],
    );
}

#[test]
fn lines_join_others() {
    let plane = model(PLANE);
    let other = "expoData:\n - \n   srcRaw: Thr\n   chn: 0\n   mode: 3\ninputNames:\n   0:\n      \
                 val: \"Thr\"\n";
    check(
        notes_for(PLANE, |plane| input_line(plane, 0), other),
        &[
            (NoteKind::OtherName, "I01 is “Thr” here, and was “Roll”."),
            (
                NoteKind::JoinsOthers,
                "I01 already had lines here. The radio uses the first one that fits, so the ones \
                 after it may do nothing.",
            ),
        ],
    );
    // Someone who chooses the input knows what is in it.
    let copied = plane.copy_lines(&[input_line(&plane, 0)], &t15()).unwrap();
    let place = PastePlace::In {
        group: 0,
        position: 0,
    };
    let result = pasted(model(other).paste_lines(&copied, place, false, &t15()));
    assert_eq!(result.notes, []);
}

#[test]
fn sensors_in_another_model() {
    let plane = model(PLANE);
    // The radio found the same one there.
    let other = "telemetrySensors:\n   4:\n      type: TYPE_CUSTOM\n      id1:\n         id: 5\n      \
                 id2:\n         instance: 3\n      label: \"Batt\"\n      unit: 1\n      prec: 1\n";
    let mut other = model(other);
    let result = copy_to(&plane, &[1, 2].map(LineId::Sensor), &mut other);
    assert_eq!(result.lines, [1, 2].map(LineId::Sensor));
    assert_eq!(
        notes(&result),
        [
            (
                NoteKind::SameSensor,
                "Sensor 5 “Batt” already gets the same value from the receiver."
            ),
            (
                NoteKind::NotSetUp,
                "Sensor 3 isn't set up here, and was “Curr”."
            ),
        ]
    );
    assert_eq!(result.notes[0].lines, [LineId::Sensor(1)]);
    // Replacing that one is fine.
    let copied = plane.copy_lines(&[LineId::Sensor(1)], &t15()).unwrap();
    other.delete_sensor(1).unwrap();
    let result = pasted(other.paste_lines(&copied, PastePlace::At(5), true, &t15()));
    assert_eq!(result.notes, []);
}

#[test]
fn another_radio() {
    let source = |name: &str, switch: &str| {
        format!("mixData:\n - \n   destCh: 5\n   srcRaw: {name}\n   swtch: \"{switch}\"\n")
    };
    let paste = |from: &str, there: &Hardware, here: &Hardware| {
        let from = model(from);
        let copied = from.copy_lines(&[mix(&from, 0)], there).unwrap();
        let mut other = model("other: 1\n");
        let result = pasted(other.paste_lines(&copied, PastePlace::Own, false, here));
        let notes = result.notes.into_iter();
        notes.map(|note| (note.kind, note.text)).collect::<Vec<_>>()
    };
    let (small, large) = (t15(), radio("board: tx16s\n"));
    check(paste(&source("Rud", "SA2"), &large, &small), &[]);
    check(paste(&source("SH", "SA1"), &large, &large), &[]);
    check(
        paste(&source("SH", "SG0"), &large, &small),
        &[
            (NoteKind::NotOnRadio, "SH isn't on the T15."),
            (NoteKind::NotOnRadio, "SG↑ isn't on the T15."),
        ],
    );
    check(
        paste(&source("gv(12)", "NONE"), &small, &small),
        // It was wrong there too.
        &[],
    );
    // A switch with fewer positions, and one that is turned off.
    let changed = radio(
        "board: tx16s\nswitchConfig:\n   SA:\n      type: 2pos\n   SB:\n      type: NONE\n   SC:\n      type: 2POS\n",
    );
    check(
        paste(&source("SB", "SC1"), &large, &changed),
        &[
            (
                NoteKind::TurnedOff,
                "SB isn't there with this radio's settings.",
            ),
            (
                NoteKind::TurnedOff,
                "SC- isn't there with this radio's settings.",
            ),
        ],
    );
    // The same name in the file is another control.
    let car = radio("board: nb4p\n");
    check(
        paste(&source("P1", "TrimRudLeft"), &small, &car),
        &[
            (
                NoteKind::OtherControl,
                "VR1L takes the place of S1 on the NB4+.",
            ),
            (
                NoteKind::OtherControl,
                "Trim ST- takes the place of Trim Rud- on the NB4+.",
            ),
        ],
    );

    // Functions that a radio doesn't have.
    let lights = model(&function("SA2", "PUSH_CUST_SWITCH", "1,5,1"));
    let copied = lights.copy_lines(&[LineId::Function(1)], &small).unwrap();
    let mut other = model("other: 1\n");
    let result = pasted(other.paste_lines(&copied, PastePlace::Own, false, &large));
    assert_eq!(
        notes(&result),
        [
            (NoteKind::NotOnRadio, "SW2 isn't on the TX16S."),
            (
                NoteKind::NotOffered,
                "The TX16S doesn't offer this function."
            ),
        ]
    );
}

const RADIO: &str = r#"semver: 3.1.0
board: t15
customFn:
   0:
      swtch: "SA0"
      func: PLAY_TRACK
      def: "hello,1,1x"
   1:
      swtch: "L3"
      func: VOLUME
      def: "ls(3),1"
   2:
      swtch: "SB0"
      func: PLAY_VALUE
      def: "I0,1,1x"
"#;

/// What the app does with the list of global functions.
fn give(functions: &Model, file: &mut RadioFile) {
    for new in functions.special_functions() {
        let edits = [
            SpecialFunctionEdit::Switch(new.switch.clone()),
            SpecialFunctionEdit::Action(new.action.clone()),
            SpecialFunctionEdit::Enabled(new.enabled),
        ];
        if new.is_used() {
            for edit in edits {
                file.edit_global_function(new.number, edit).unwrap();
            }
        }
    }
}

#[test]
fn special_functions_become_global() {
    let mut file = RadioFile::from_bytes("radio.yml", RADIO.as_bytes().to_vec());
    let mut global = file.global_functions_as_model();
    let functions = [
        ("SA2", "PLAY_TRACK", "again,0,1x"),
        ("!SB2", "PLAY_VALUE", "tele(0),1,2"),
        ("ON", "SET_SCREEN", "2,1,1x"),
        ("TrimEleUp", "RESET", "Tmr2,1"),
        ("L1", "VARIO", "1"),
        ("SA2", "OVERRIDE_CHANNEL", "0,50,1"),
        ("SA2", "ADJUST_GVAR", "0,Cst,5,1"),
        ("SA2", "SOMETHING", "0,1"),
        ("NONE", "VARIO", "1"),
    ];
    let functions: String = (functions.iter().enumerate())
        .map(|(number, (switch, function, values))| {
            format!(
                "   {number}:\n      swtch: \"{switch}\"\n      func: {function}\n      \
                 def: \"{values}\"\n"
            )
        })
        .collect();
    let plane = model(&format!("customFn:\n{functions}"));
    let copied = plane
        .copy_lines(&[1, 2, 3, 4].map(LineId::Function), &t15())
        .unwrap();
    assert!(!copied.are_global());
    let result = pasted(global.paste_lines(&copied, PastePlace::Own, false, &t15()));
    assert_eq!(result.lines, [4, 5, 6, 7].map(LineId::Function));
    assert_eq!(
        notes(&result),
        [
            (
                NoteKind::OfAnyModel,
                "Sensor 1 is that of whichever model is selected."
            ),
            (
                NoteKind::OfAnyModel,
                "Screen 2 is that of whichever model is selected."
            ),
            (
                NoteKind::OfAnyModel,
                "Tmr2 is that of whichever model is selected."
            ),
        ]
    );
    assert_eq!(result.notes[0].lines, [LineId::Function(5)]);
    give(&global, &mut file);
    assert_eq!(file.global_functions(), global.special_functions());
    assert!(file.to_bytes().starts_with(RADIO.as_bytes()));
    for (copy, original) in (file.global_functions()[3..7].iter()).zip(plane.special_functions()) {
        assert_eq!(copy.switch, original.switch);
        assert_eq!(copy.action, original.action);
        assert_eq!(copy.enabled, original.enabled);
    }

    for (number, reason) in [
        (5, "a global function can't have this switch"),
        (6, "the radio doesn't offer this for all models"),
        (7, "the radio doesn't offer this for all models"),
        (8, "the radio doesn't offer this for all models"),
        (9, "a global function needs a switch"),
    ] {
        let lines = [1, number].map(LineId::Function);
        let copied = plane.copy_lines(&lines, &t15()).unwrap();
        let before = text(&global);
        let result = global.paste_lines(&copied, PastePlace::Own, false, &t15());
        let Err(Error::NotPasted { line, source }) = result else {
            panic!("SF{number} was pasted");
        };
        assert_eq!(line, format!("SF{number}"));
        assert!(source.to_string().contains(reason), "{source}");
        assert_eq!(text(&global), before);
    }
}

#[test]
fn global_functions_become_special() {
    let file = RadioFile::from_bytes("radio.yml", RADIO.as_bytes().to_vec());
    let mut global = file.global_functions_as_model();
    let copied = global
        .copy_lines(&[1, 3].map(LineId::Function), &t15())
        .unwrap();
    assert!(copied.are_global());
    let mut glider = model(GLIDER);
    let result = pasted(glider.paste_lines(&copied, PastePlace::Own, false, &t15()));
    assert_eq!(result.lines, [1, 3].map(LineId::Function));
    // The input was that of whichever model is selected, and still is.
    assert_eq!(result.notes, []);
    let expected = "customFn:
  0:
    swtch: \"SA0\"
    func: PLAY_TRACK
    def: \"hello,1,1x\"
  2:
    swtch: \"SB0\"
    func: PLAY_VALUE
    def: \"I0,1,1x\"
";
    assert_eq!(text(&glider), format!("{GLIDER}{expected}"));

    // Among themselves, nothing new needs saying.
    let result = global
        .duplicate_lines(&[LineId::Function(3)], &t15())
        .unwrap();
    assert_eq!(result.lines, [LineId::Function(4)]);
    assert_eq!(result.notes, []);
    // The app can't make one like this, but a file can have it.
    let result = global.duplicate_lines(&[LineId::Function(2)], &t15());
    let message = result.unwrap_err().to_string();
    assert!(
        message.starts_with("GF2 can't be pasted here: "),
        "{message}"
    );
}

#[test]
fn functions_keep_their_order() {
    let functions = |numbers: &[u8]| {
        let all = numbers.iter().map(|number| {
            format!(
                "   {}:\n      swtch: \"SA2\"\n      func: PLAY_TRACK\n      def: \"f{number},1,1x\"\n",
                number - 1
            )
        });
        format!("customFn:\n{}", all.collect::<String>())
    };
    let paste = |from: &[u8], to: &[u8]| {
        let from = model(&functions(from));
        let all: Vec<_> = from
            .special_functions()
            .iter()
            .map(|one| one.number)
            .collect();
        let used = |number: &u8| from.special_functions()[usize::from(number - 1)].is_used();
        let lines: Vec<_> = all.into_iter().filter(used).map(LineId::Function).collect();
        let copied = from.copy_lines(&lines, &t15()).unwrap();
        let outcome = model(&functions(to)).paste_lines(&copied, PastePlace::Own, false, &t15());
        outcome.map(|outcome| match outcome {
            PasteOutcome::Pasted(pasted) => (pasted.lines.into_iter())
                .map(|line| match line {
                    LineId::Function(number) => number,
                    line => panic!("{line:?}"),
                })
                .collect::<Vec<_>>(),
            filled => panic!("{filled:?}"),
        })
    };
    assert_eq!(paste(&[2, 5], &[1, 3]).unwrap(), [2, 5]);
    assert_eq!(paste(&[1, 2, 5], &[1, 3]).unwrap(), [2, 4, 5]);
    // Both can't be after 62, so they start over.
    assert_eq!(paste(&[62, 64], &[2, 62, 64]).unwrap(), [1, 3]);
    let nearly: Vec<_> = (1..=63).collect();
    assert_eq!(paste(&[7], &nearly).unwrap(), [64]);
    let result = paste(&[7, 9], &nearly);
    assert!(matches!(result, Err(Error::BadValue(_))));
}

#[test]
fn text_that_only_the_radio_wrote_stays_behind() {
    // Also when it replaces a line that had some.
    let from = "logicalSw:\n   0:\n      func: FUNC_STICKY\n      def: \"SA2,SB2\"\n      \
                lsPersist: 1\n      lsState: 1\n";
    let mut other = model(
        "logicalSw:\n   0:\n      func: FUNC_STICKY\n      def: \"SC2,SB2\"\n      lsPersist: 1\n      lsState: 1\n",
    );
    let copied = model(from)
        .copy_lines(&[LineId::LogicalSwitch(1)], &t15())
        .unwrap();
    pasted(other.paste_lines(&copied, PastePlace::At(1), true, &t15()));
    assert_eq!(text(&other), from.replace("      lsState: 1\n", ""));
}

#[test]
fn copies_read_like_the_originals() {
    let plane = model(PLANE);
    let movable: [Vec<LineId>; 2] = [
        (0..3).map(|index| mix(&plane, index)).collect(),
        (0..3).map(|index| input_line(&plane, index)).collect(),
    ];
    let numbered: [Vec<LineId>; 4] = [
        [2, 4].map(LineId::Curve).into(),
        [1, 2, 3].map(LineId::LogicalSwitch).into(),
        [1, 2, 3].map(LineId::Function).into(),
        [1, 2, 3].map(LineId::Sensor).into(),
    ];
    for start in [
        "other: 1\n",
        "semver: 3.1.0\nheader:\n   name: \"x\"\n",
        GLIDER,
    ] {
        let mut other = model(start);
        for lines in &movable {
            assert_eq!(copy_to(&plane, lines, &mut other).lines.len(), 3);
        }
        for lines in &numbered {
            assert_eq!(copy_to(&plane, lines, &mut other).lines, *lines);
        }
        // As another program would open it.
        let other = model(&text(&other));
        let ours = other.mixes().into_iter();
        let ours = ours.filter(|mix| mix.channel != Some(3));
        for (copy, mut original) in ours.zip(plane.mixes()) {
            original.id = copy.id;
            assert_eq!(copy, original);
        }
        for (copy, mut original) in other.input_lines().into_iter().zip(plane.input_lines()) {
            original.id = copy.id;
            assert_eq!(copy, original);
        }
        assert_eq!(other.input_lines().len(), 3);
        assert_eq!(other.input_name(1), "Ptch");
        assert_eq!(other.custom_curves(), plane.custom_curves());
        assert_eq!(other.logical_switches()[..3], plane.logical_switches()[..3]);
        assert_eq!(other.special_functions(), plane.special_functions());
        assert_eq!(other.sensors(), plane.sensors());
    }
}

#[test]
fn a_radio_without_colour_differs() {
    let gx12 = radio("board: gx12\n");
    let paste = |from: &str, line: fn(&Model) -> LineId, here: &str| {
        let from = model(from);
        let copied = from.copy_lines(&[line(&from)], &t15()).unwrap();
        let mut here = model(here);
        let result = pasted(here.paste_lines(&copied, PastePlace::Own, false, &gx12));
        (result, here)
    };

    // It stops at a mix without a source that it has.
    let mixes = |sources: &[(u8, &str)]| {
        let mixes = sources.iter().map(|(channel, source)| {
            format!(" - \n   destCh: {channel}\n   srcRaw: {source}\n   weight: 100\n")
        });
        format!("mixData:\n{}", mixes.collect::<String>())
    };
    let here = mixes(&[(0, "MAX"), (1, "MAX")]);
    let first = |model: &Model| mix(model, 0);
    let stops = "The GX12 stops at a mix without a source that it can use, so the mixes after this \
                 one do nothing now.";
    let (result, model_here) = paste(&mixes(&[(0, "EXT1")]), first, &here);
    assert_eq!(notes(&result).last(), Some(&(NoteKind::StopsMixes, stops)));
    assert_eq!(result.notes.last().unwrap().lines, [mix(&model_here, 1)]);
    let (result, _) = paste(&mixes(&[(0, "NONE")]), first, &here);
    assert_eq!(notes(&result).last(), Some(&(NoteKind::StopsMixes, stops)));
    // None is after it.
    let (result, _) = paste(&mixes(&[(1, "NONE")]), first, &here);
    assert!(
        result
            .notes
            .iter()
            .all(|note| note.kind != NoteKind::StopsMixes)
    );
    // The radio stopped there already.
    let (result, _) = paste(
        &mixes(&[(1, "NONE")]),
        first,
        &mixes(&[(0, "NONE"), (2, "MAX")]),
    );
    assert!(
        result
            .notes
            .iter()
            .all(|note| note.kind != NoteKind::StopsMixes)
    );
    // Others only skip it.
    check(
        notes_for(&mixes(&[(0, "NONE")]), first, &here),
        &[(
            NoteKind::JoinsOthers,
            "CH1 already had mixes here, which work together with this.",
        )],
    );
    // Also when both are in the same model.
    let mut own = model(&mixes(&[(0, "MAX"), (1, "MAX"), (2, "NONE")]));
    let copied = own.copy_lines(&[mix(&own, 2)], &gx12).unwrap();
    let place = PastePlace::In {
        group: 0,
        position: 0,
    };
    let result = pasted(own.paste_lines(&copied, place, false, &gx12));
    assert_eq!(notes(&result), [(NoteKind::StopsMixes, stops)]);

    // Its names are shorter.
    let named = |input: &str, channel: &str| {
        format!(
            "{}inputNames:\n   0:\n      val: \"{input}\"\nexpoData:\n - \n   srcRaw: Ail\n   \
             chn: 0\n   mode: 3\nlimitData:\n   0:\n      name: \"{channel}\"\n",
            mixes(&[(0, "I0")])
        )
    };
    let joins = (
        NoteKind::JoinsOthers,
        "CH1 already had mixes here, which work together with this.",
    );
    let (result, _) = paste(&named("Roll", "Ail Rt"), first, &named("Rol", "Flap"));
    let expected = (NoteKind::OtherName, "CH1 is “Flap” here, and was “Ail Rt”.");
    assert_eq!(notes(&result), [expected, joins]);
    let (result, _) = paste(&named("Roll", "AilRgt"), first, &named("Rol", "AilR"));
    assert_eq!(notes(&result), [joins]);

    // It has telemetry screens and no main screens.
    let first = |_: &Model| LineId::Function(1);
    let screen = |number: u8| function("SA2", "SET_SCREEN", &format!("{number},1,1x"));
    let (result, _) = paste(&screen(1), first, "other: 1\n");
    let text = "Screen 1 is a telemetry screen on the GX12, and not a main screen.";
    assert_eq!(notes(&result), [(NoteKind::OtherControl, text)]);
    let (result, _) = paste(&screen(5), first, "other: 1\n");
    let text = "Screen 5 isn't on the GX12.";
    assert_eq!(notes(&result), [(NoteKind::NotOnRadio, text)]);
    let screens = "screens:\n   1:\n      type: VALUES\n";
    let from = model(&format!("{}{screens}", screen(2)));
    let copied = from.copy_lines(&[LineId::Function(1)], &gx12).unwrap();
    let to = |here: &str| {
        let result = model(here).paste_lines(&copied, PastePlace::Own, false, &gx12);
        pasted(result).notes
    };
    assert_eq!(to(screens), []);
    assert_eq!(to("other: 1\n")[0].text, "Screen 2 isn't set up here.");
}

#[test]
fn names_of_older_files_count() {
    // They write global variables as GV1, also with a minus.
    let from = "mixData:\n - \n   destCh: 0\n   srcRaw: MAX\n   weight: -GV2\n   offset: GV1\n\
                gvars:\n   0:\n      name: \"Rte\"\n   1:\n      name: \"Exp\"\n";
    check(
        notes_for(from, |from| mix(from, 0), "other: 1\n"),
        &[
            (NoteKind::NotSetUp, "GV2 isn't set up here, and was “Exp”."),
            (NoteKind::NotSetUp, "GV1 isn't set up here, and was “Rte”."),
        ],
    );
    let from = "telemetrySensors:\n   0:\n      type: TYPE_CALCULATED\n      id2:\n         \
                formula: FORMULA_ADD\n      label: \"Sum\"\n      cfg:\n         calc:\n            \
                sources:\n               0:\n                  val: -GV1\n               1:\n                  \
                val: 1\ngvars:\n   0:\n      name: \"Rte\"\n";
    let from = model(from);
    let mut to = model("telemetrySensors:\n   0:\n      label: \"x\"\n");
    let result = copy_to(&from, &[LineId::Sensor(1)], &mut to);
    let expected = [
        (
            NoteKind::FollowsCopy,
            "What used Sensor 1 uses its copy now, Sensor 2.",
        ),
        (NoteKind::NotSetUp, "GV1 isn't set up here, and was “Rte”."),
    ];
    assert_eq!(notes(&result), expected);
    let written = text(&to);
    assert!(written.contains("val: -GV1\n"), "{written}");
    assert!(written.ends_with("val: 2\n"), "{written}");
}
