// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use std::fs;

use tx_workshop_describe::{
    ComparedItem, ComparedModel, ComparedPart, ItemName, ModelComparison, Outcome, Place, Value,
};
use tx_workshop_model::{Card, Model, Part, ProblemKind, RadioSettings, RadioType};

const GLIDER: &str = include_str!("glider.yml");
const QUAD: &str = include_str!("quad.yml");

/// Uses everything that refers to something else.
const MODEL: &str = r#"semver: 3.1.0
header:
   name: "Glider"
   labels: "Soar"
expoData:
 -
   srcRaw: "Ail"
   chn: 0
   mode: 3
   weight: 100
   curve:
      type: 3
      value: 1
 -
   srcRaw: "tele(1)"
   chn: 1
   mode: 3
   weight: "gv(0)"
   scale: 200
   swtch: "L1"
inputNames:
   0:
      val: "Rol"
   1:
      val: "Bat"
mixData:
 -
   destCh: 0
   srcRaw: "I0"
   weight: 100
   mltpx: ADD
 -
   destCh: 0
   srcRaw: "Rud"
   weight: "gv(0)"
   offset: -5
   mltpx: ADD
   swtch: "L2"
   flightModes: "010000000"
   curve:
      type: 3
      value: -2
 -
   destCh: 1
   srcRaw: "I1"
   weight: 50
   mltpx: ADD
   swtch: "FM1"
limitData:
   0:
      name: "Rudd"
      curve: 2
   1:
      revert: 1
curves:
   0:
      name: "Exp"
      type: 0
      smooth: 1
   1:
      name: "Dif"
points:
   0:
      val: -80
   4:
      val: 80
   5:
      val: -50
   9:
      val: 100
flightModeData:
   0:
      name: "Cruise"
      gvars:
         0:
            val: 40
   1:
      name: "Land"
      swtch: "SA2"
      trim:
         0:
            value: 5
            mode: 1
      gvars:
         0:
            val: 60
gvars:
   0:
      name: "Rat"
      min: 1024
      max: 924
logicalSw:
   0:
      func: FUNC_VNEG
      def: "tele(1),70"
      andsw: "SB0"
   1:
      func: FUNC_AND
      def: "L1,!SC2"
      andsw: "NONE"
   2:
      func: FUNC_GREATER
      def: "gv(0),ls(1)"
customFn:
   0:
      swtch: "L1"
      func: PLAY_VALUE
      def: "tele(1),1,10"
   1:
      swtch: "FM1"
      func: ADJUST_GVAR
      def: "0,Src,tele(0),1"
   2:
      swtch: "!L2"
      func: BACKLIGHT
      def: "P1,1"
   3:
      swtch: "SA2"
      func: RESET
      def: "1,1"
timers:
   0:
      mode: ON
      swtch: "L2"
      start: 300
      value: 25
      name: "Fly"
telemetrySensors:
   0:
      id1:
         id: 20
      id2:
         instance: 1
      label: "1RSS"
      type: TYPE_CUSTOM
      unit: 17
   1:
      id1:
         id: 8
      id2:
         instance: 1
      label: "RxBt"
      type: TYPE_CUSTOM
      unit: 1
      prec: 1
   2:
      id2:
         formula: FORMULA_MULTIPLY
      label: "Pwr"
      type: TYPE_CALCULATED
      unit: 15
      cfg:
         calc:
            sources:
               0:
                  val: 2
               1:
                  val: 1
varioData:
   source: 1
moduleData:
   1:
      type: TYPE_CROSSFIRE
      channelsCount: 8
      mod:
         crsf:
            telemetryBaudrate: 1
            crsfArmingMode: 1
            crsfArmingTrigger: "L2"
"#;

/// A model with the settings of a radio.
struct Loaded {
    model: Model,
    settings: RadioSettings,
}

impl Loaded {
    fn new(board: &str, text: &str) -> Loaded {
        let settings = format!("board: {board}\n");
        Loaded {
            model: Model::from_bytes("model1.yml", text.into()),
            settings: RadioSettings::from_bytes(settings.as_bytes()),
        }
    }

    fn compared(&self) -> ComparedModel<'_> {
        ComparedModel {
            model: &self.model,
            names: self.settings.names(),
            hardware: self.settings.hardware(),
            widgets: None,
        }
    }
}

/// Compares two models of two radios.
fn compare_on(first: (&str, &str), second: (&str, &str)) -> ModelComparison {
    let [first, second] = [first, second].map(|(board, text)| Loaded::new(board, text));
    let comparison = ModelComparison::new(first.compared(), second.compared());
    let turned = ModelComparison::new(second.compared(), first.compared());
    assert_eq!(turned.count(), comparison.count());
    assert_eq!(summary(&turned, true), summary(&comparison, false));
    comparison
}

fn compare(first: &str, second: &str) -> ModelComparison {
    compare_on(("t15", first), ("t15", second))
}

/// What there is to say about each part, whichever model came first.
fn summary(comparison: &ModelComparison, turned: bool) -> Vec<String> {
    let parts = comparison.parts.iter().map(|part| {
        let items = part.items.iter().filter(|item| item.differs());
        let mut items: Vec<_> = items
            .map(|item| {
                let (first, second) = (&item.names.first, &item.names.second);
                let names = if turned {
                    (second, first)
                } else {
                    (first, second)
                };
                let mut settings: Vec<_> = (item.settings.iter())
                    .filter(|setting| setting.differs)
                    .map(|setting| {
                        let (first, second) = (&setting.values.first, &setting.values.second);
                        let values = if turned {
                            (second, first)
                        } else {
                            (first, second)
                        };
                        format!("{} {values:?}", setting.key.name)
                    })
                    .collect();
                settings.sort();
                match item.outcome {
                    // Which of two is in another place is a matter of taste.
                    Outcome::Same => "in another place".into(),
                    outcome => format!("{names:?} {outcome:?} {settings:?}"),
                }
            })
            .collect();
        items.sort();
        format!("{:?} {items:?} {:?}", part.part, part.others)
    });
    parts.collect()
}

fn label(name: &Option<ItemName>) -> String {
    match name {
        None => "-".into(),
        Some(name) if name.name.is_empty() => name.label.clone(),
        Some(name) => format!("{} {}", name.label, name.name),
    }
}

fn describe(item: &ComparedItem) -> String {
    let (first, second) = (label(&item.names.first), label(&item.names.second));
    let mut all = vec![format!("{first} | {second}")];
    match item.outcome {
        Outcome::Changed => {
            let settings = item.settings.iter().filter(|setting| setting.differs);
            all.extend(settings.map(|setting| {
                let text = |value: &Option<Value>| {
                    (value.as_ref()).map_or("-".to_owned(), |value| value.text.clone())
                };
                let (first, second) = (&setting.values.first, &setting.values.second);
                format!("{}: {} | {}", setting.label, text(first), text(second))
            }));
        }
        Outcome::Missing => all.push("missing".into()),
        Outcome::NotOnRadio => all.push("not on the radio".into()),
        Outcome::Same => {}
    }
    match item.place {
        Place::Same => {}
        Place::OtherNumber => all.push("other number".into()),
        Place::OtherOrder => all.push("other order".into()),
    }
    all.join(", ")
}

/// What differs, one line for each thing.
fn differences(comparison: &ModelComparison) -> Vec<String> {
    let parts = comparison.parts.iter().flat_map(|part| {
        let differing = part.items.iter().filter(|item| item.differs());
        let items = differing.map(move |item| format!("{}: {}", part.part, describe(item)));
        let others = part.others.iter();
        items.chain(others.map(move |other| format!("{} in the file: {other}", part.part)))
    });
    parts.collect()
}

fn part(comparison: &ModelComparison, wanted: Part) -> &ComparedPart {
    let mut parts = comparison.parts.iter();
    parts.find(|part| part.part == wanted).unwrap()
}

/// What only has another number.
fn moved(comparison: &ModelComparison) -> Vec<String> {
    let items = comparison.parts.iter().flat_map(|part| &part.items);
    items
        .filter(|item| item.place != Place::Same)
        .map(describe)
        .collect()
}

const NONE: [&str; 0] = [];

/// Replaces texts that must be there, all at the same time.
fn with(text: &str, changes: &[(&str, &str)]) -> String {
    let mut text = text.to_owned();
    for (index, (old, _)) in changes.iter().enumerate() {
        assert!(text.contains(old), "{old}");
        text = text.replace(old, &format!("\u{1}{index}\u{2}"));
    }
    for (index, (_, new)) in changes.iter().enumerate() {
        text = text.replace(&format!("\u{1}{index}\u{2}"), new);
    }
    text
}

/// Replaces everything from the line `from` up to the line `to`.
fn with_section(text: &str, from: &str, to: &str, new: &str) -> String {
    let start = text.find(&format!("\n{from}\n")).unwrap() + 1;
    let end = start + text[start..].find(&format!("\n{to}\n")).unwrap() + 1;
    format!("{}{new}{}", &text[..start], &text[end..])
}

#[test]
fn a_model_is_the_same_as_itself_on_every_radio() {
    for radio in RadioType::ALL {
        for text in [MODEL, GLIDER, QUAD, ""] {
            let model = Loaded::new(radio.board, text);
            let comparison = ModelComparison::new(model.compared(), model.compared());
            assert_eq!(differences(&comparison), NONE, "{}", radio.board);
            assert_eq!(moved(&comparison), NONE, "{}", radio.board);
            assert_eq!(comparison.count(), 0);
        }
    }
}

#[test]
fn names_the_settings_that_differ() {
    let other = with(MODEL, &[("weight: 50\n", "weight: 80\n"), ("Rudd", "Tail")]);
    let comparison = compare(MODEL, &other);
    let expected = [
        "mixes: CH2 | CH2, Weight: 50% | 80%",
        "outputs: CH1 Rudd | CH1 Tail, Name: Rudd | Tail",
    ];
    assert_eq!(differences(&comparison), expected);
    assert_eq!(comparison.count(), 2);
    // The others are there too.
    let mixes = &part(&comparison, Part::Mixes).items;
    let outcomes: Vec<_> = mixes.iter().map(|item| item.outcome).collect();
    assert_eq!(outcomes, [Outcome::Same, Outcome::Same, Outcome::Changed]);
    let weight = &mixes[2].settings[2];
    assert_eq!(weight.label, "Weight");
    assert!(!weight.values.first.as_ref().unwrap().is_default);
}

#[test]
fn a_line_can_be_missing_or_in_another_place() {
    let first = MODEL.find("mixData:\n -\n").unwrap() + "mixData:\n".len();
    let line = " -\n   destCh: 0\n   srcRaw: \"Ele\"\n   weight: 30\n   mltpx: ADD\n";
    let other = format!("{}{line}{}", &MODEL[..first], &MODEL[first..]);
    let comparison = compare(MODEL, &other);
    // The old first line now adds to the new one, but nobody changed it.
    assert_eq!(differences(&comparison), ["mixes: - | CH1, missing"]);

    let lines: Vec<_> = MODEL[first..].split_inclusive(" -\n").collect();
    let (one, two) = (lines[1], lines[2]);
    let swapped = MODEL.replacen(&format!("{one}{two}"), &format!("{two}{one}"), 1);
    assert_ne!(swapped, MODEL);
    let comparison = compare(MODEL, &swapped);
    assert_eq!(differences(&comparison), ["mixes: CH1 | CH1, other order"]);
}

#[test]
fn sensors_go_by_their_names() {
    let sensor = |number: u8, text: &str| format!("   {number}:\n{text}");
    let start = MODEL.find("telemetrySensors:\n").unwrap() + "telemetrySensors:\n".len();
    let end = MODEL.find("varioData:\n").unwrap();
    let sensors: Vec<_> = MODEL[start..end].split_inclusive("\n").collect();
    let place = |key: &str| sensors.iter().position(|line| *line == key).unwrap();
    let (second, third) = (place("   1:\n"), place("   2:\n"));
    // The radio found them in another order, and one more.
    let gps = "      label: \"GPS\"\n      type: TYPE_CUSTOM\n      unit: 16\n".to_owned();
    let calculated = with(
        &sensors[third + 1..].concat(),
        &[("val: 2", "val: 1"), ("val: 1", "val: 6")],
    );
    let list = [
        sensor(0, &sensors[second + 1..third].concat()),
        sensor(2, &gps),
        sensor(3, &calculated),
        sensor(5, &sensors[1..second].concat()),
    ];
    let text = format!("{}{}{}", &MODEL[..start], list.concat(), &MODEL[end..]);
    let text = with(
        &text,
        &[
            ("tele(1)", "tele(0)"),
            ("tele(0)", "tele(5)"),
            ("   source: 1\nmoduleData", "   source: 0\nmoduleData"),
            ("def: \"1,1\"", "def: \"0,1\""),
        ],
    );
    let comparison = compare(MODEL, &text);
    let found = differences(&comparison);
    assert_eq!(found, ["telemetry: - | Sensor 3 GPS, missing"]);
    let expected = [
        "Sensor 1 1RSS | Sensor 6 1RSS, other number",
        "Sensor 2 RxBt | Sensor 1 RxBt, other number",
        "Sensor 3 Pwr | Sensor 4 Pwr, other number",
    ];
    let mut moved = moved(&comparison);
    moved.sort();
    assert_eq!(moved, expected);
}

#[test]
fn a_sensor_with_a_new_name_is_still_the_same() {
    let other = with(MODEL, &[("\"RxBt\"", "\"Batt\""), ("\"1RSS\"", "\"RxBt\"")]);
    let other = with(&other, &[("id: 20\n", "id: 21\n")]);
    let found = differences(&compare(MODEL, &other));
    // The name counts for more than what the receiver calls it.
    assert!(
        found
            .iter()
            .any(|text| text.contains("Sensor 2 RxBt | Sensor 1 RxBt")),
        "{found:#?}"
    );

    let other = with(MODEL, &[("\"RxBt\"", "\"Batt\"")]);
    let moved = other.replacen(
        "   1:\n      id1:\n         id: 8",
        "   8:\n      id1:\n         id: 8",
        1,
    );
    let moved = with(
        &moved,
        &[
            ("tele(1)", "tele(8)"),
            ("val: 2\n", "val: 9\n"),
            ("   source: 1\nmoduleData", "   source: 8\nmoduleData"),
            ("def: \"1,1\"", "def: \"8,1\""),
        ],
    );
    let found = differences(&compare(MODEL, &other));
    let renamed = "telemetry: Sensor 2 RxBt | Sensor 2 Batt, Name: RxBt | Batt";
    assert_eq!(found, [renamed]);
    let found = differences(&compare(MODEL, &moved));
    let renamed = "telemetry: Sensor 2 RxBt | Sensor 9 Batt, Name: RxBt | Batt, other number";
    assert_eq!(found, [renamed]);
}

#[test]
fn a_new_logical_switch_does_not_change_the_others() {
    let switches = "logicalSw:\n   0:\n      func: FUNC_OR\n      def: \"SA0,SD0\"\n   1:\n      \
                    func: FUNC_VNEG\n      def: \"tele(1),70\"\n      andsw: \"SB0\"\n   2:\n      \
                    func: FUNC_AND\n      def: \"L2,!SC2\"\n      andsw: \"NONE\"\n   3:\n      \
                    func: FUNC_GREATER\n      def: \"gv(0),ls(2)\"\n";
    let other = with(
        MODEL,
        &[
            ("\"L1\"", "\"L2\""),
            ("\"L2\"", "\"L3\""),
            ("\"!L2\"", "\"!L3\""),
        ],
    );
    let other = with_section(&other, "logicalSw:", "customFn:", switches);
    let comparison = compare(MODEL, &other);
    assert_eq!(
        differences(&comparison),
        ["logical switches: - | L01, missing"]
    );
    let expected = [
        "L01 | L02, other number",
        "L02 | L03, other number",
        "L03 | L04, other number",
    ];
    assert_eq!(moved(&comparison), expected);
}

#[test]
fn a_reference_can_have_the_same_words_and_still_differ() {
    // The switches moved, but a mix still has the old number.
    let other = with(
        MODEL,
        &[
            ("logicalSw:\n   0:", "logicalSw:\n   5:"),
            ("L1,!SC2", "L6,!SC2"),
        ],
    );
    let comparison = compare(MODEL, &other);
    let found = differences(&comparison);
    assert!(
        found.contains(&"inputs: I02 | I02, Used when: L01 | L01".to_owned()),
        "{found:#?}"
    );
}

#[test]
fn flight_modes_and_variables_go_by_their_names() {
    // The second flight mode became the third one, and the first variable the
    // second one.
    let other = with(
        MODEL,
        &[
            ("   1:\n      name: \"Land\"", "   2:\n      name: \"Land\""),
            ("\"010000000\"", "\"001000000\""),
            ("\"FM1\"", "\"FM2\""),
            ("gv(0)", "gv(1)"),
            ("gvars:\n   0:\n", "gvars:\n   1:\n"),
            ("gvars:\n         0:\n", "gvars:\n         1:\n"),
            ("\"0,Src,", "\"1,Src,"),
        ],
    );
    let comparison = compare(MODEL, &other);
    assert_eq!(differences(&comparison), NONE);
    let expected = [
        "FM1 Land | FM2 Land, other number",
        "GV1 Rat | GV2 Rat, other number",
    ];
    assert_eq!(moved(&comparison), expected);
}

#[test]
fn inputs_go_by_their_names() {
    let other = with(
        MODEL,
        &[
            ("chn: 1\n", "chn: 6\n"),
            ("\"I1\"", "\"I6\""),
            ("   1:\n      val: \"Bat\"", "   6:\n      val: \"Bat\""),
        ],
    );
    let comparison = compare(MODEL, &other);
    assert_eq!(differences(&comparison), NONE);
    assert_eq!(moved(&comparison), ["I02 Bat | I07 Bat, other number"]);

    // An input counts once, however many lines it has.
    let other = with(
        MODEL,
        &[
            ("chn: 1\n", "chn: 0\n"),
            ("   1:\n      val: \"Bat\"\n", ""),
        ],
    );
    let comparison = compare(MODEL, &other);
    let inputs = part(&comparison, Part::Inputs);
    assert_eq!(inputs.items.iter().filter(|item| item.differs()).count(), 3);
    assert_eq!(inputs.count(), 2);
}

#[test]
fn radios_have_their_own_things() {
    let screen = "screenData:\n   0:\n      LayoutId: \"Layout1x1\"\nvarioData:\n";
    let first = with(MODEL, &[("varioData:\n", screen)]);
    let second = with(
        MODEL,
        &[(
            "varioData:\n",
            "screens:\n   0:\n      type: VALUES\n      u:\n         lines:\n            \
             0:\n               sources:\n                  0:\n                     \
             val: \"tele(1)\"\nvarioData:\n",
        )],
    );
    let comparison = compare_on(("t15", &first), ("gx12", &second));
    let expected = [
        "special functions: SF3 | SF3, Value: from S1 | from P1",
        "main screens: Screen 1 | -, not on the radio",
        "telemetry screens: - | Screen 1, not on the radio",
    ];
    assert_eq!(differences(&comparison), expected);
    let functions = &part(&comparison, Part::SpecialFunctions).items;
    let mut settings = functions[2].settings.iter();
    let function = settings.find(|own| own.key.name == "function").unwrap();
    let text = |value: &Option<Value>| value.as_ref().unwrap().text.clone();
    assert_eq!(text(&function.values.first), "Backlight");
    assert_eq!(text(&function.values.second), "Brightness");
    assert!(!function.differs);
}

#[test]
fn says_what_it_cannot_compare() {
    let broken = with(MODEL, &[("customFn:\n", "customFn: 5\ncustomFn:\n")]);
    let comparison = compare(MODEL, &broken);
    let functions = part(&comparison, Part::SpecialFunctions);
    assert_eq!(functions.problems.first, None);
    let problem = functions.problems.second.unwrap();
    assert_eq!(problem.kind, ProblemKind::Repeated);
    assert!(functions.items.is_empty() && functions.others.is_empty());
    assert_eq!(comparison.count(), 0);
}

#[test]
fn says_what_else_differs() {
    let other = with(
        MODEL,
        &[
            (
                "header:\n",
                "header:\n   later: 3\n   modelId:\n      1:\n         val: 7\n",
            ),
            (
                "      swtch: \"L2\"\n      start",
                "      other: 3\n      swtch: \"L2\"\n      start",
            ),
            ("value: 25", "value: 99"),
            ("id: 20\n", "id: 21\n"),
            ("      instance: 1\n      ", "      instance: 1\n      "),
        ],
    );
    let found = differences(&compare(MODEL, &other));
    let expected = [
        "timers in the file: timers.0.other",
        "main settings in the file: header.later",
        "transmitter settings: External RF | External RF, Receiver number: 0 | 7",
    ];
    assert_eq!(found, expected);
}

#[test]
fn a_picture_is_compared_if_the_radio_shows_one() {
    let own = |picture: &str| format!("header:\n   name: \"A\"\n   bitmap: \"{picture}\"\n");
    let on = |first: (&str, &str), second: (&str, &str)| {
        let texts = (own(first.1), own(second.1));
        differences(&compare_on((first.0, &texts.0), (second.0, &texts.1)))
    };
    let nothing: [&str; 0] = [];
    let expected = ["main settings: Model | Model, Picture: a.png | None"];
    assert_eq!(on(("t15", "a.png"), ("t15", "")), expected);
    assert_eq!(on(("t15", "a.png"), ("t15", "a.png")), nothing);
    // It is only a setting that the radio leaves out.
    let expected = ["main settings in the file: header.bitmap"];
    assert_eq!(on(("gx12", "a"), ("gx12", "")), expected);
    assert_eq!(on(("t15", ""), ("gx12", "")), nothing);
    let expected = ["main settings: Model | Model, Picture: a.png | -"];
    assert_eq!(on(("t15", "a.png"), ("gx12", "")), expected);
    // This radio only knows one kind, and leaves out its ending.
    assert_eq!(on(("t15", "a.bmp"), ("x9d+2019", "a")), nothing);
    let expected = ["main settings: Model | Model, Picture: a.png | a"];
    assert_eq!(on(("t15", "a.png"), ("x9d+2019", "a")), expected);
}

/// Changes every setting of a model in turn. The comparison must notice it, also
/// if it is one that the app doesn't show.
#[test]
fn notices_every_change() {
    for (board, text) in [("t15", MODEL), ("tx16smk3", GLIDER), ("gx12", QUAD)] {
        let first = Loaded::new(board, text);
        let lines: Vec<_> = text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let Some((key, value)) = line.split_once(": ") else {
                continue;
            };
            // What the receiver calls a sensor isn't a setting.
            if ["id", "instance", "semver"].contains(&key.trim()) {
                continue;
            }
            let others = ["7", "\"SB2\"", "NONE", "1"];
            let start = index % others.len();
            let mut others = others[start..].iter().chain(&others[..start]);
            let value = value.trim_matches('"');
            let new = others.find(|new| new.trim_matches('"') != value).unwrap();
            let changed = format!("{key}: {new}");
            let mut lines = lines.clone();
            lines[index] = &changed;
            let second = Loaded::new(board, &(lines.join("\n") + "\n"));
            let comparison = ModelComparison::new(first.compared(), second.compared());
            let has_problem = |part: &ComparedPart| part.problems != Default::default();
            let is_noticed = !differences(&comparison).is_empty()
                || !moved(&comparison).is_empty()
                || comparison.parts.iter().any(has_problem);
            let is_different = !first.model.differences(&second.model).is_empty();
            assert_eq!(is_noticed, is_different, "{line} to {new} on {board}");
        }
    }
}

const RADIO: &str = "semver: 3.1.0\nboard: t15\ncurrModelFilename: \"model1.yml\"\n";
const GAIN: &str = r#"
local inputs = { { "Src", SOURCE }, { "Gain", VALUE, 0, 200, 100 } }
return { input = inputs, output = { "OutA" }, run = run }
"#;
const WIDGET: &str = r#"
return { name = "Ours", options = { { "Low", VALUE, 5, 0, 9 }, { "From", SOURCE, "ch3" } } }
"#;
const WITH_SCRIPTS: &str = r#"semver: 3.1.0
mixData:
 -
   destCh: 0
   srcRaw: "lua(0,0)"
   weight: 100
   mltpx: ADD
scriptsData:
   0:
      file: "gain"
      inputs:
         0:
            u:
               source: "Thr"
         1:
            u:
               value: -30
screenData:
   0:
      LayoutId: "Layout1x1"
      layoutData:
         zones:
            0:
               widgetName: "Ours"
               widgetData:
                  options:
                     0:
                        type: Signed
                        value:
                           signedValue: 7
"#;

#[test]
fn knows_the_scripts_of_both_cards() {
    let folder = std::env::temp_dir().join(format!("txw-{}-compare", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let write = |file: &str, text: &str| {
        let path = folder.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("one/SCRIPTS/MIXES/gain.lua", GAIN);
    write("one/WIDGETS/Ours/main.lua", WIDGET);
    let cards = ["one", "two"].map(|name| {
        write(&format!("{name}/RADIO/radio.yml"), RADIO);
        write(&format!("{name}/MODELS/model1.yml"), WITH_SCRIPTS);
        let card = Card::open(folder.join(name)).unwrap();
        let settings = card.radio_settings().unwrap();
        let widgets = card.widget_types(settings.hardware().radio);
        (settings, widgets)
    });
    fs::remove_dir_all(&folder).unwrap();

    let other = with(
        WITH_SCRIPTS,
        &[
            ("value: -30", "value: 20"),
            ("signedValue: 7", "signedValue: 8"),
        ],
    );
    let [first, same, other] = [WITH_SCRIPTS, WITH_SCRIPTS, &other]
        .map(|text| Model::from_bytes("model1.yml", text.into()));
    let on = |card: usize, model| {
        let (settings, widgets) = &cards[card];
        ComparedModel {
            model,
            names: settings.names(),
            hardware: settings.hardware(),
            widgets: Some(widgets),
        }
    };
    for (one, two) in [(0, 1), (1, 0)] {
        let comparison = ModelComparison::new(on(one, &first), on(two, &same));
        assert_eq!(differences(&comparison), NONE);
        let comparison = ModelComparison::new(on(one, &first), on(two, &other));
        let expected = [
            "mixer scripts: LUA1 | LUA1, Gain: 70 | 120",
            "main screens: Screen 1 | Screen 1, Widget 1: Ours (Low: 7, From: ---) | Ours (Low: 8, From: ---)",
        ];
        assert_eq!(differences(&comparison), expected);
    }
}

#[test]
fn counts_only_what_was_changed() {
    let comparison = compare_on(("tx16smk3", GLIDER), ("tx16smk3", QUAD));
    // Both the failsafe of twelve channels, and the module that has it.
    let transmitter = part(&comparison, Part::Transmitter);
    assert_eq!(
        transmitter
            .items
            .iter()
            .filter(|item| item.differs())
            .count(),
        13
    );
    assert_eq!(transmitter.count(), 1);
    // The joystick's own settings, and not those of its channels.
    assert_eq!(part(&comparison, Part::Usb).count(), 1);
    // An input that is missing counts by its lines.
    let inputs = &part(&comparison, Part::Inputs);
    let missing = inputs
        .items
        .iter()
        .filter(|item| item.outcome == Outcome::Missing);
    assert_eq!(
        missing.map(describe).collect::<Vec<_>>(),
        [
            "I01 Low | -, missing",
            "I05 | -, missing",
            "I05 Vario | -, missing",
        ]
    );
    let differing = inputs.items.iter().filter(|item| item.differs()).count();
    assert_eq!(inputs.count(), differing - 1);
}

#[test]
fn compares_one_model_on_two_radios() {
    let comparison = compare_on(("t15", GLIDER), ("mt12", GLIDER));
    // The usual source of the throttle, for example, has another name there.
    assert_eq!(part(&comparison, Part::Transmitter).count(), 0);
    let first = with(GLIDER, &[("thrTraceSrc: ch(4)\n", "")]);
    let comparison = compare_on(("t15", &first), ("mt12", &first));
    let setup = &part(&comparison, Part::Setup).items;
    let throttle = setup
        .iter()
        .find(|item| label(&item.names.first) == "Throttle");
    let source = throttle.unwrap().settings[0].clone();
    let text = |value: Option<Value>| value.unwrap().text;
    assert!(!source.differs);
    assert_eq!(text(source.values.first), "Thr");
    assert_eq!(text(source.values.second), "TH");

    // The first two trims belong to other controls.
    let modes = &part(&comparison, Part::FlightModes).items;
    let expected = "FM0 Cruise | FM0 Cruise, Trim TH: - | 12, Trim Ele: 12 | -";
    assert!(modes.iter().any(|mode| describe(mode) == expected));
}

#[test]
fn other_numbers_alone_are_no_difference() {
    let moved_glider = include_str!("glider_moved.yml");
    let comparison = compare_on(("tx16smk3", GLIDER), ("tx16smk3", moved_glider));
    assert_eq!(differences(&comparison), NONE);
    let expected = "\
        I01 Ail | I02 Ail, I02 Ele | I05 Ele, I03 Rud | I04 Rud, I04 Brk | I03 Brk, I05 | I01, \
        FM1 Launch | FM2 Launch, FM2 Landing | FM6 Landing, GV1 Dif | GV3 Dif, \
        GV2 Cam | GV7 Cam, L01 | L26, L02 | L36, L03 | L23, L04 | L29, L05 | L45, \
        Timer 1 Flight | Timer 3 Flight, Timer 2 Motor | Timer 1 Motor, \
        Sensor 1 RxBt | Sensor 6 RxBt, Sensor 2 VSpd | Sensor 12 VSpd, \
        Sensor 3 Alt | Sensor 7 Alt, Sensor 4 mAh | Sensor 16 mAh";
    let moved = moved(&comparison);
    let moved: Vec<_> = moved
        .iter()
        .filter_map(|text| text.strip_suffix(", other number"))
        .collect();
    assert_eq!(moved.join(", "), expected);
}
