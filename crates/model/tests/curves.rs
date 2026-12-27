// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio. The expected numbers were read off the simulated T15,
//! which was given the same curves.

use tx_workshop_model::CustomCurveEdit::*;
use tx_workshop_model::*;

const SETTINGS: &str = r#"semver: 3.1.0
curves:
   0:
      type: 0
      smooth: 0
      points: 0
      name: "abc"
   1:
      type: 1
      smooth: 1
      points: 2
      name: "de"
      futureSetting: 5
   3:
      points: -3
"#;

/// CV1, the heights and positions of CV2, CV3, CV4 and CV5.
const NUMBERS: [i32; 29] = [
    -100, -50, 10, 50, 100, // CV1
    -90, -60, -20, 20, 40, 60, 80, // CV2
    -70, -30, 0, 30, 70, // CV2, positions
    11, 12, 13, 14, 15, // CV3
    -40, 40, // CV4
    1, 2, 0, 0, 3, // CV5
];

fn file(numbers: &[i32]) -> String {
    let mut file = format!("{SETTINGS}points:\n");
    for (place, number) in numbers.iter().enumerate().filter(|(_, n)| **n != 0) {
        file += &format!("   {place}:\n      val: {number}\n");
    }
    file + "view: 0\n"
}

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

/// The start of the shared list of numbers in the file.
fn numbers(model: &Model, count: usize) -> Vec<i32> {
    let text = text(model);
    let mut numbers = vec![0; count];
    let mut lines = text.lines().skip_while(|line| !line.starts_with("points:"));
    lines.next();
    let lines: Vec<_> = lines.take_while(|line| line.starts_with(' ')).collect();
    for entry in lines.chunks(2) {
        let place: usize = entry[0].trim().trim_end_matches(':').parse().unwrap();
        let number = entry[1].trim().strip_prefix("val: ").unwrap();
        numbers[place] = number.parse().unwrap();
    }
    numbers
}

/// Edits one curve, checks that no other curve changed, and gives the new one.
fn edited(before: &Model, number: u8, edits: &[CustomCurveEdit]) -> (Model, CustomCurve) {
    let mut model = before.clone();
    for edit in edits {
        model.edit_custom_curve(number, edit.clone()).unwrap();
    }
    assert_others_same(before, &model, number);
    let curve = model.custom_curves()[usize::from(number) - 1].clone();
    (model, curve)
}

fn assert_others_same(before: &Model, after: &Model, number: u8) {
    let (before, after) = (before.custom_curves(), after.custom_curves());
    for (before, after) in before
        .iter()
        .zip(&after)
        .filter(|(c, _)| c.number != number)
    {
        assert_eq!(before, after);
    }
}

fn error(model: &Model, number: u8, edit: CustomCurveEdit) {
    let mut edited = model.clone();
    assert!(edited.edit_custom_curve(number, edit).is_err());
    assert!(!edited.has_changes());
}

#[test]
fn reads_curves_from_the_shared_list() {
    let curves = model(&file(&NUMBERS)).custom_curves();
    assert_eq!(curves.len(), 32);

    assert_eq!((curves[0].number, curves[0].name.as_str()), (1, "abc"));
    assert_eq!(curves[0].heights, [-100, -50, 10, 50, 100]);
    assert_eq!(curves[0].positions, None);
    assert_eq!(curves[0].position(1), -50.0);
    assert!(!curves[0].smooth);

    assert_eq!(curves[1].heights, [-90, -60, -20, 20, 40, 60, 80]);
    let positions = [-100, -70, -30, 0, 30, 70, 100];
    assert_eq!(curves[1].positions.as_deref(), Some(&positions[..]));
    assert!(curves[1].smooth);

    // Not in the list of curves, but it still has its 5 places.
    assert_eq!(curves[2].heights, [11, 12, 13, 14, 15]);
    assert!(curves[2].is_used());
    assert_eq!(curves[3].heights, [-40, 40]);
    assert_eq!(curves[4].heights, [1, 2, 0, 0, 3]);
    assert!(!curves[5].is_used());

    assert!(!model("semver: 3.1.0\n").custom_curves()[0].is_used());
}

#[test]
fn keeps_other_curves_when_one_changes_its_size() {
    let model = model(&file(&NUMBERS));

    let (more, curve) = edited(&model, 1, &[Points(7)]);
    assert_eq!(curve.heights, [-100, -67, -30, 10, 37, 67, 100]);
    assert_eq!(numbers(&more, 31)[7..], NUMBERS[5..]);

    let (fewer, curve) = edited(&model, 2, &[Points(6)]);
    assert_eq!(curve.heights, [-90, -50, -7, 34, 55, 80]);
    assert_eq!(curve.positions.unwrap(), [-100, -60, -20, 20, 60, 100]);
    assert_eq!(numbers(&fewer, 27)[15..], NUMBERS[17..]);

    let (even, curve) = edited(&model, 2, &[ChosenPositions(false)]);
    assert_eq!(curve.heights, [-90, -57, -24, 20, 42, 58, 80]);
    assert_eq!(numbers(&even, 24)[12..], NUMBERS[17..]);

    let (chosen, curve) = edited(&model, 1, &[ChosenPositions(true)]);
    assert_eq!(curve.heights, [-100, -50, 10, 50, 100]);
    assert_eq!(curve.positions.unwrap(), [-100, -50, 0, 50, 100]);
    assert_eq!(numbers(&chosen, 32)[8..], NUMBERS[5..]);

    // Every size, there and back.
    for number in [1, 2, 3, 32] {
        for count in MIN_CURVE_POINTS..=MAX_CURVE_POINTS {
            for chosen in [true, false] {
                let edits = [ChosenPositions(chosen), Points(count)];
                let (resized, curve) = edited(&model, number, &edits);
                assert_eq!(curve.heights.len(), count);
                assert_eq!(curve.positions.is_some(), chosen);
                edited(&resized, number, &[Points(5), ChosenPositions(!chosen)]);
            }
        }
    }
}

#[test]
fn only_touches_what_was_edited() {
    let before = file(&NUMBERS);
    let model = model(&before);
    let (same, _) = edited(
        &model,
        2,
        &[
            Name("de".into()),
            Smooth(true),
            Points(7),
            ChosenPositions(true),
            Height(0, -90),
            Position(0, -100),
            Position(1, -70),
        ],
    );
    assert!(!same.has_changes());

    let (named, _) = edited(&model, 2, &[Name("xyz".into())]);
    assert_eq!(text(&named), before.replace("\"de\"", "\"xyz\""));
    let (height, _) = edited(&model, 2, &[Height(1, -61)]);
    assert_eq!(text(&height), before.replace("val: -60\n", "val: -61\n"));
    let (position, _) = edited(&model, 2, &[Position(1, -71)]);
    assert_eq!(text(&position), before.replace("val: -70\n", "val: -71\n"));
    assert_eq!(position.changed_parts(), [Part::Curves]);
    // The radio leaves numbers out that are 0.
    let (zero, _) = edited(&model, 2, &[Height(1, 0)]);
    assert_eq!(text(&zero), before.replace("   6:\n      val: -60\n", ""));
}

#[test]
fn makes_a_curve_in_a_model_without_any() {
    let empty = model("semver: 3.1.0\nview: 0\n");
    let (new, curve) = edited(&empty, 2, &[Smooth(true), Straight(45), Name("new".into())]);
    assert_eq!(curve.heights, [-100, -50, 0, 50, 100]);
    assert_eq!(numbers(&new, 10), [0, 0, 0, 0, 0, -100, -50, 0, 50, 100]);
    assert!(text(&new).contains("curves:\n   1:\n      smooth: 1\n      name: \"new\"\n"));

    let mut cleared = new.clone();
    cleared.clear_custom_curve(2).unwrap();
    assert_eq!(text(&cleared), text(&empty));
}

#[test]
fn mirrors_clears_and_straightens() {
    let model = model(&file(&NUMBERS));

    let (_, curve) = edited(&model, 2, &[Mirror]);
    assert_eq!(curve.heights, [90, 60, 20, -20, -40, -60, -80]);
    let positions = [-100, -70, -30, 0, 30, 70, 100];
    assert_eq!(curve.positions.unwrap(), positions);

    let (_, curve) = edited(&model, 2, &[Straight(-45)]);
    assert_eq!(curve.heights, [100, 67, 33, 0, -33, -67, -100]);
    let positions = [-100, -67, -33, 0, 33, 67, 100];
    assert_eq!(curve.positions.unwrap(), positions);
    assert!(curve.smooth);
    let (_, curve) = edited(&model, 1, &[Straight(-30)]);
    assert_eq!(curve.heights, [67, 33, 0, -33, -67]);
    let (_, curve) = edited(&model, 1, &[Straight(-15)]);
    assert_eq!(curve.heights, [33, 17, 0, -17, -33]);
    error(&model, 1, Straight(20));

    let mut cleared = model.clone();
    cleared.clear_custom_curve(2).unwrap();
    assert_others_same(&model, &cleared, 2);
    assert!(!cleared.custom_curves()[1].is_used());
    assert_eq!(numbers(&cleared, 22)[10..], NUMBERS[17..]);
    assert!(cleared.clear_custom_curve(0).is_err());
    assert!(cleared.clear_custom_curve(33).is_err());
}

#[test]
fn refuses_what_the_radio_does_not_offer() {
    let model = model(&file(&NUMBERS));
    error(&model, 0, Smooth(true));
    error(&model, 33, Smooth(true));
    error(&model, 1, Name("long".into()));
    error(&model, 1, Points(1));
    error(&model, 1, Points(18));
    error(&model, 1, Height(5, 0));
    error(&model, 1, Height(0, 101));
    error(&model, 1, Position(1, -40));
    error(&model, 2, Position(0, -90));
    error(&model, 2, Position(6, 90));
    error(&model, 2, Position(7, 0));
    // As far as the points beside it, and no further.
    error(&model, 2, Position(2, -71));
    error(&model, 2, Position(2, 1));
    edited(&model, 2, &[Position(2, -70), Position(2, 0)]);
}

#[test]
fn stops_where_the_radio_has_no_more_room() {
    let mut full = model("semver: 3.1.0\n");
    for number in 1..=13 {
        for edit in [ChosenPositions(true), Points(17)] {
            full.edit_custom_curve(number, edit).unwrap();
        }
    }
    // That is 511 numbers, with 5 for each curve that isn't used.
    full.edit_custom_curve(14, Points(6)).unwrap();
    let before = text(&full);
    for edit in [Points(7), ChosenPositions(true)] {
        let result = full.edit_custom_curve(15, edit);
        assert!(matches!(result, Err(Error::TooManyCurvePoints)));
    }
    assert_eq!(text(&full), before);
    full.edit_custom_curve(14, Points(5)).unwrap();
    full.edit_custom_curve(15, Points(6)).unwrap();

    // A file that already has too many can still get smaller.
    let mut file = String::from("curves:\n");
    for number in 0..20 {
        file += &format!("   {number}:\n      type: 1\n      points: 12\n");
    }
    let mut over = model(&file);
    assert!(over.edit_custom_curve(21, Points(6)).is_err());
    over.edit_custom_curve(1, Points(16)).unwrap();
    over.edit_custom_curve(1, Height(0, 5)).unwrap();
}

#[test]
fn draws_the_line_that_the_radio_follows() {
    let empty = model("semver: 3.1.0\n");
    let curve = |smooth: bool, heights: &[i32], positions: &[i32]| {
        let mut edits = vec![Smooth(smooth), Points(heights.len())];
        let heights = heights.iter().enumerate();
        edits.extend(heights.map(|(point, height)| Height(point, *height)));
        if !positions.is_empty() {
            edits.insert(0, ChosenPositions(true));
            // From the right, so that no point has to pass another.
            for (point, position) in positions.iter().enumerate().rev() {
                edits.push(Position(point + 1, *position));
            }
        }
        edited(&empty, 1, &edits).1
    };
    let close = |curve: &CustomCurve, measured: &[(i32, f64)]| {
        for (position, height) in measured {
            let ours = curve.height_at(f64::from(*position));
            assert!(
                (ours - height).abs() < 1.0,
                "{position}: {ours}, not {height}"
            );
        }
    };
    // The slope is the mean of both sides.
    let measured = [
        (-98, -88.1),
        (-84, -73.9),
        (-70, -60.0),
        (-56, -46.4),
        (-42, -33.0),
        (-28, -17.7),
        (-14, 2.1),
        (0, 20.0),
        (14, 30.9),
        (28, 38.9),
        (42, 46.3),
        (56, 52.6),
        (70, 60.0),
        (84, 68.8),
        (98, 78.6),
    ];
    close(
        &curve(
            true,
            &[-90, -60, -20, 20, 40, 60, 80],
            &[-70, -30, 0, 30, 70],
        ),
        &measured,
    );
    // Flat at each peak.
    let measured = [
        (-98, 4.0),
        (-84, 39.1),
        (-70, 74.4),
        (-56, 97.4),
        (-42, 86.3),
        (-28, 18.2),
        (-14, -61.9),
        (0, -100.0),
        (14, -62.3),
        (28, 18.2),
        (42, 86.3),
        (56, 97.4),
        (70, 74.3),
        (84, 39.0),
        (98, 4.1),
    ];
    close(&curve(true, &[0, 100, -100, 100, 0], &[]), &measured);
    // No more than three times the flatter side.
    let measured = [
        (-96, -100.0),
        (-76, -100.0),
        (-56, -97.7),
        (-36, -78.6),
        (-16, -65.7),
        (4, -23.6),
        (12, 15.3),
        (17, 72.7),
        (22, 90.7),
        (36, 95.3),
        (56, 98.8),
        (76, 99.9),
        (91, 100.0),
        (96, 100.0),
    ];
    close(
        &curve(
            true,
            &[-100, -100, -90, 0, 90, 100, 100],
            &[-60, -50, 10, 20, 90],
        ),
        &measured,
    );
    let measured = [
        (-96, -92.2),
        (-84, -79.5),
        (-72, -75.9),
        (-60, -41.9),
        (-48, -6.5),
        (-36, 0.6),
        (-24, 4.1),
        (-12, 40.9),
        (0, 50.0),
        (12, 98.6),
        (24, 99.9),
        (36, 100.0),
        (48, 25.2),
        (60, 20.8),
        (72, -48.0),
        (84, -44.0),
    ];
    close(
        &curve(
            true,
            &[
                -100, -80, -79, -50, -10, 0, 3, 40, 50, 99, 100, 100, 20, 21, -60, -30, 50,
            ],
            &[],
        ),
        &measured,
    );
    let measured = [
        (-96, -48.6),
        (-84, -44.6),
        (-72, -40.6),
        (-60, -36.6),
        (-48, -32.6),
        (-36, 57.7),
        (-24, 51.1),
        (-12, 44.4),
        (0, 37.7),
        (12, 31.1),
        (24, 24.4),
        (36, 17.7),
        (48, 11.0),
        (60, 11.9),
        (72, 14.4),
        (84, 16.8),
    ];
    close(
        &curve(false, &[-50, -30, 60, 10, 20], &[-40, -40, 50]),
        &measured,
    );
    // Straight up where two points are in the same place.
    let step = curve(false, &[-50, -30, 60, 10, 20], &[-40, -40, 50]);
    assert_eq!(step.height_at(-40.0), -30.0);
    assert!(step.height_at(-39.9) > 59.0);
    assert_eq!(step.height_at(-150.0), -50.0);
    assert_eq!(step.height_at(150.0), 20.0);
}

#[test]
fn saves_and_merges_curves_as_a_whole() {
    let folder = std::env::temp_dir().join(format!("tx-workshop-curves-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("model1.yml");
    std::fs::write(&path, file(&NUMBERS)).unwrap();
    let mut ours = Model::open(&path).unwrap();
    ours.edit_custom_curve(1, Points(7)).unwrap();

    // The radio changed something else.
    let theirs = file(&NUMBERS).replace("view: 0", "view: 1");
    std::fs::write(&path, theirs).unwrap();
    assert!(matches!(ours.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
    let saved = Model::open(&path).unwrap();
    assert!(text(&saved).contains("view: 1"));
    assert_eq!(saved.custom_curves(), ours.custom_curves());

    // The radio changed a point of another curve. Mixing the two lists would
    // change the shape of others, so this has to be asked.
    ours.edit_custom_curve(1, Points(5)).unwrap();
    let theirs = text(&saved).replace("val: -40\n", "val: -41\n");
    std::fs::write(&path, theirs).unwrap();
    match ours.save(Overwrite::Ask).unwrap() {
        SaveOutcome::ChangedOnDisk { parts, .. } => assert_eq!(parts, [Part::Curves]),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        ours.save(Overwrite::ChangedParts),
        Ok(SaveOutcome::Saved)
    ));
    let saved = Model::open(&path).unwrap();
    assert_eq!(saved.custom_curves(), ours.custom_curves());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn restores_what_the_radio_cuts_off() {
    let sent = model(&file(&NUMBERS).replace("\"abc\"", "\"abcdef\""));
    let mut radio = model(&file(&NUMBERS).replace("      futureSetting: 5\n", ""));
    radio.edit_custom_curve(5, Height(0, 9)).unwrap();
    radio.restore_lost_settings(&sent, &T15);
    let curves = radio.custom_curves();
    assert_eq!(curves[0].name, "abcdef");
    assert!(text(&radio).contains("futureSetting: 5"));
    // Someone changed this on the radio.
    assert_eq!(curves[4].heights[0], 9);
}

#[test]
fn leaves_curves_alone_if_their_sizes_are_unclear() {
    for bad in ["points: 13", "points: -4", "points: x", "type: 2"] {
        let file = format!("curves:\n   0:\n      {bad}\npoints:\n   0:\n      val: 5\n");
        let mut model = model(&file);
        let problem = model.problem(Part::Curves).unwrap();
        assert_eq!(problem.kind, ProblemKind::UnknownCurve, "{bad}");
        assert!(model.edit_custom_curve(1, Smooth(true)).is_err());
        assert!(model.clear_custom_curve(1).is_err());
        assert_eq!(text(&model), file);
    }
}
