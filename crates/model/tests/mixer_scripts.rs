// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification and
//! what a simulated radio did with others like them. None comes from a radio or
//! a simulator.

use std::fs;

use tx_workshop_model::*;

const RADIO: &str =
    "checksum: 12345\nsemver: 3.1.0\nboard: t15\ncurrModelFilename: \"model1.yml\"\n";
const GAIN: &str = r#"
local inputs = { { "Src", SOURCE }, { "Gain", VALUE, 0, 200, 100 } }
local function run(src, gain) return src * gain / 100, 0 end
return { input = inputs, output = { "OutA", "Second" }, run = run }
"#;
/// Only running it would tell what it asks for.
const UNCLEAR: &str = "return make()";
/// A type in quotation marks makes the radio stop all scripts.
const FAULTY: &str = "return { input = { { \"Gain\", \"VALUE\" } } }";
/// With six inputs.
const LARGE: &str = r#"
local src = { "Src", SOURCE }
return { input = { src, src, src, src, src, src }, output = {} }
"#;
const MODEL: &str = r#"semver: 3.1.0
header:
   name: "Glider"
mixData:
 -
   weight: 100
   destCh: 0
   srcRaw: lua(0,1)
   mltpx: ADD
   name: ""
 -
   weight: "!lua(1,0)"
   destCh: 1
   srcRaw: Thr
   mltpx: ADD
   name: ""
customFn:
   0:
      swtch: "SA2"
      func: PLAY_VALUE
      def: "lua(3,2),1,1x"
scriptsData:
   0:
      file: "gain"
      name: "Tail"
      inputs:
         0:
            u:
               value: 89
         1:
            u:
               value: -30
   1:
      file: "odd"
      name: ""
      inputs:
         1:
            u:
               source: "Thr"
         5:
            u:
               value: 40000
   3:
      file: "lost"
      name: ""
futureSetting: 5
"#;

/// The controls of a radio with these scripts on its card, and the names that
/// its settings give.
fn radio(test: &str) -> RadioSettings {
    let card = std::env::temp_dir().join(format!("txw-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&card);
    for (file, text) in [
        ("RADIO/radio.yml", RADIO),
        ("MODELS/model1.yml", MODEL),
        ("SCRIPTS/MIXES/GAIN.lua", GAIN),
        ("SCRIPTS/MIXES/odd.lua", UNCLEAR),
        ("SCRIPTS/MIXES/faulty.lua", FAULTY),
        ("SCRIPTS/MIXES/large.lua", LARGE),
    ] {
        let path = card.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let settings = Card::open(&card).unwrap().radio_settings().unwrap();
    fs::remove_dir_all(&card).unwrap();
    settings
}

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn number(value: i32) -> ScriptValue {
    ScriptValue::Number {
        value,
        limits: 0..=200,
        usual: 100,
    }
}

#[test]
fn reads_scripts_and_what_they_get() {
    let radio = radio("reads");
    let files: Vec<_> = (radio.hardware().script_files().unwrap().iter())
        .map(|file| (file.name.as_str(), file.form.is_some(), file.is_faulty))
        .collect();
    let expected = [
        ("faulty", false, true),
        ("GAIN", true, false),
        ("large", true, false),
        ("odd", false, false),
    ];
    assert_eq!(files, expected);

    let scripts = model(MODEL).mixer_scripts(radio.hardware());
    assert_eq!(scripts.len(), 9);
    let first = &scripts[0];
    assert_eq!((first.file.as_str(), first.name.as_str()), ("gain", "Tail"));
    assert_eq!(first.state, ScriptState::Known);
    let inputs: Vec<_> = first.inputs.iter().map(|input| &input.value).collect();
    let throttle = ScriptValue::Source(Source::parse("Thr"));
    assert_eq!(inputs, [&throttle, &number(70)]);
    assert_eq!(first.inputs[1].name, "Gain");
    assert_eq!(first.outputs, ["OutA", "Second"]);

    let states: Vec<_> = scripts[1..5].iter().map(|script| script.state).collect();
    let (unclear, unused) = (ScriptState::Unclear, ScriptState::Unused);
    assert_eq!(states, [unclear, unused, ScriptState::NoFile, unused]);
    let values: Vec<_> = scripts[1].inputs.iter().map(|input| &input.value).collect();
    let none = &ScriptValue::Stored(0);
    // The radio has room for 16 bits.
    let last = &ScriptValue::Stored(-25536);
    assert_eq!(values, [none, &throttle, none, none, none, last]);
    assert!(scripts[2].inputs.is_empty());
}

#[test]
fn reads_the_scripts_of_two_cards() {
    let radio = radio("two-cards");
    let here = radio.hardware();
    let elsewhere = RadioSettings::from_bytes(RADIO.as_bytes());
    let elsewhere = elsewhere.hardware();
    assert_eq!(&here.clone().with_scripts_of(elsewhere), here);
    let both = elsewhere.clone().with_scripts_of(here);
    let model = model(MODEL);
    assert_eq!(model.mixer_scripts(&both), model.mixer_scripts(here));
}

#[test]
fn says_when_the_scripts_are_not_known() {
    // Settings without a card.
    let radio = RadioSettings::from_bytes(RADIO.as_bytes());
    assert_eq!(radio.hardware().script_files(), None);
    let model = model(MODEL);
    let scripts = model.mixer_scripts(radio.hardware());
    assert_eq!(scripts[0].state, ScriptState::Unclear);
    assert_eq!(scripts[3].state, ScriptState::Unclear);
    assert_eq!(scripts[0].inputs[0].value, ScriptValue::Stored(89));
    assert_eq!(model.script_links(radio.hardware()), 0);
}

/// The radio's own list of sources isn't the same in every firmware version.
#[test]
fn keeps_the_numbers_of_other_firmware() {
    let radio = radio("firmware");
    let hardware = radio.hardware();
    let input = |model: &Model| model.mixer_scripts(hardware)[0].inputs[0].value.clone();
    let source = |name| ScriptValue::Source(Source::parse(name));
    assert_eq!(input(&model(MODEL)), source("Thr"));
    for version in ["semver: 2.12.1\n", "semver: 3.1.1\n", ""] {
        let other = MODEL.replace("semver: 3.1.0\n", version);
        let mut model = model(&other);
        assert_eq!(input(&model), ScriptValue::NumberedSource(89), "{version}");
        // Other numbers mean the same everywhere.
        let scripts = model.mixer_scripts(hardware);
        assert_eq!(scripts[0].inputs[1].value, number(70));
        assert_eq!(
            input(&self::model(&other.replace("89", "0"))),
            source("NONE")
        );
        assert_eq!(
            input(&self::model(&other.replace("value: 89", "source: Thr"))),
            source("Thr")
        );

        let throttle = || MixerScriptEdit::Source(0, Source::parse("Thr"));
        model.edit_mixer_script(0, throttle(), hardware).unwrap();
        assert_eq!(input(&model), source("Thr"));
        let expected = other.replace("value: 89", "source: \"Thr\"");
        assert_eq!(text(&model), expected);
    }
}

/// As on the radio, the last one counts, unless it is empty.
#[test]
fn reads_an_input_that_has_both_forms() {
    let radio = radio("both");
    let hardware = radio.hardware();
    let name = "               source: \"Ail\"\n";
    let number = "               value: 89\n";
    let empty = "               source: \"\"\n";
    for (both, source) in [
        ([name, number], "Thr"),
        ([number, name], "Ail"),
        ([number, empty], "Thr"),
    ] {
        let mut model = model(&MODEL.replace(number, &both.concat()));
        let scripts = model.mixer_scripts(hardware);
        let expected = ScriptValue::Source(Source::parse(source));
        assert_eq!(scripts[0].inputs[0].value, expected);
        let none = MixerScriptEdit::Source(0, Source::NONE);
        model.edit_mixer_script(0, none, hardware).unwrap();
        assert_eq!(text(&model), MODEL.replace("value: 89", "value: 0"));
    }
}

#[test]
fn points_out_scripts_that_stop_all_others() {
    let radio = radio("faulty");
    let hardware = radio.hardware();
    let mut model = model(MODEL);
    let file = MixerScriptEdit::File("faulty".into());
    model.edit_mixer_script(1, file, hardware).unwrap();
    let scripts = model.mixer_scripts(hardware);
    assert_eq!(scripts[1].state, ScriptState::Faulty);
    assert_eq!(scripts[1].sources().count(), 0);
    assert_eq!(scripts[0].state, ScriptState::Known);
}

#[test]
fn edits_only_what_was_changed() {
    let radio = radio("edits");
    let hardware = radio.hardware();
    let mut model = model(MODEL);
    let mut edit = |number, edit| model.edit_mixer_script(number, edit, hardware);
    use MixerScriptEdit::{File, Name, Number, Source as From, Stored};
    // What it already is.
    for (script, same) in [
        (0, File("gain".into())),
        (0, Name("Tail".into())),
        (0, Number(1, 70)),
        (0, From(0, Source::parse("Thr"))),
        (1, Stored(0, 0)),
        (1, From(1, Source::parse("Thr"))),
    ] {
        edit(script, same).unwrap();
    }
    for (script, wrong) in [
        (9, File("gain".into())),
        (2, File(String::new())),
        (2, File("toolong".into())),
        (2, File("a/b".into())),
        (2, Name("A".into())),
        (2, Stored(0, 1)),
        (0, Name("Toolong".into())),
        (0, Name("é".into())),
        (0, Number(1, 201)),
        (0, Number(1, i32::MIN)),
        (0, Number(0, 5)),
        (0, Number(2, 5)),
        (0, From(1, Source::parse("Thr"))),
        (0, From(0, Source::parse("!Thr"))),
        (0, From(0, Source::parse("SH"))),
        (0, Stored(0, 5)),
        (1, Stored(6, 5)),
        (1, Number(0, 5)),
        (1, From(0, Source::parse("Thr"))),
        (1, From(1, Source::parse("!Thr"))),
    ] {
        let result = edit(script, wrong.clone());
        assert!(
            matches!(result, Err(Error::BadValue(_))),
            "{script} {wrong:?}"
        );
    }
    assert!(!model.has_changes());

    let mut edit = |number, edit| model.edit_mixer_script(number, edit, hardware).unwrap();
    edit(0, Name("Fin".into()));
    edit(0, Number(1, 200));
    edit(0, From(0, Source::parse("lua(1,5)")));
    edit(1, From(1, Source::parse("Ail")));
    edit(1, Stored(2, -7));
    edit(2, File("GAIN".into()));
    edit(2, Number(1, 0));
    // As on the radio, another file starts afresh.
    edit(3, File("odd".into()));
    edit(3, Stored(0, 1));
    edit(3, File("gain".into()));
    let expected = MODEL
        .replace("\"Tail\"", "\"Fin\"")
        .replace("value: 89", "source: \"lua(1,5)\"")
        .replace("value: -30", "value: 100")
        .replace("source: \"Thr\"", "source: \"Ail\"")
        .replace(
            "         5:\n",
            "         2:\n            u:\n               value: -7\n         5:\n",
        )
        .replace(
            "   3:\n      file: \"lost\"",
            "   2:\n      file: \"GAIN\"\n      name: \"\"\n      inputs:\n         1:\n            \
             u:\n               value: -100\n   3:\n      file: \"gain\"",
        );
    assert_eq!(text(&model), expected);
    assert_eq!(model.changed_parts(), [Part::Scripts]);
}

#[test]
fn adds_and_removes_scripts() {
    let radio = radio("adds");
    let mut model = model("semver: 3.1.0\nheader:\n   name: \"Glider\"\n");
    let file = MixerScriptEdit::File("gain".into());
    (model.edit_mixer_script(6, file, radio.hardware())).unwrap();
    let gain = MixerScriptEdit::Number(1, 90);
    (model.edit_mixer_script(6, gain, radio.hardware())).unwrap();
    let added = "scriptsData:\n   6:\n      file: \"gain\"\n      name: \"\"\n      inputs:\n         \
                 1:\n            u:\n               value: -10\n";
    assert!(text(&model).contains(added), "{}", text(&model));
    let scripts = model.mixer_scripts(radio.hardware());
    assert_eq!(scripts[6].inputs[1].value, number(90));
    model.clear_mixer_script(6).unwrap();
    assert!(!text(&model).contains("scriptsData"));
    assert!(model.clear_mixer_script(9).is_err());
}

#[test]
fn finds_what_uses_a_script() {
    let radio = radio("uses");
    let hardware = radio.hardware();
    let mut model = model(MODEL);
    assert_eq!(model.mixer_script_uses(0, hardware), [Part::Mixes]);
    assert_eq!(model.mixer_script_uses(1, hardware), [Part::Mixes]);
    assert_eq!(model.mixer_script_uses(2, hardware), []);
    let functions = [Part::SpecialFunctions];
    assert_eq!(model.mixer_script_uses(3, hardware), functions);
    let source = MixerScriptEdit::Source(0, Source::parse("lua(1,0)"));
    model.edit_mixer_script(0, source, hardware).unwrap();
    let uses = model.mixer_script_uses(1, hardware);
    assert_eq!(uses, [Part::Mixes, Part::Scripts]);
    // One that uses its own output goes along with it.
    let source = MixerScriptEdit::Source(0, Source::parse("lua(0,0)"));
    model.edit_mixer_script(0, source, hardware).unwrap();
    assert_eq!(model.mixer_script_uses(0, hardware), [Part::Mixes]);
}

#[test]
fn offers_the_outputs_as_sources() {
    let radio = radio("offers");
    let model = model(MODEL);
    let offered = |choices: Vec<Source>| -> Vec<String> {
        let names = choices.iter().map(Source::to_string);
        names.filter(|name| name.starts_with("lua(")).collect()
    };
    let expected = [
        "lua(0,0)", "lua(0,1)", "lua(1,0)", "lua(1,1)", "lua(1,2)", "lua(1,3)", "lua(1,4)",
        "lua(1,5)",
    ];
    assert_eq!(offered(model.source_choices(radio.hardware())), expected);
    let conditions = model.logical_source_choices(radio.hardware());
    assert_eq!(offered(conditions), expected);

    let names = model.source_names(radio.names());
    let label = |name| names.label(&Source::parse(name));
    assert_eq!(label("lua(0,1)"), "LUA1b Tail/Second");
    assert_eq!(label("lua(0,2)"), "LUA1c Tail");
    assert_eq!(label("!lua(1,0)"), "-LUA2a odd");
    assert_eq!(label("lua(2,0)"), "LUA3a");
}

#[test]
fn counts_inputs_and_outputs() {
    let radio = radio("counts");
    let mut model = model(MODEL);
    assert_eq!(model.script_links(radio.hardware()), 4);
    let file = |file: &str| MixerScriptEdit::File(file.into());
    for number in 2..9 {
        let gain = file("gain");
        (model.edit_mixer_script(number, gain, radio.hardware())).unwrap();
    }
    assert_eq!(model.script_links(radio.hardware()), MAX_SCRIPT_LINKS);
    // Six more, or two more than another one has.
    let before = text(&model);
    for number in [1, 2] {
        let result = model.edit_mixer_script(number, file("large"), radio.hardware());
        assert!(matches!(result, Err(Error::BadValue(_))), "{number}");
    }
    assert_eq!(text(&model), before);
    // Fewer than before.
    let odd = file("odd");
    (model.edit_mixer_script(2, odd, radio.hardware())).unwrap();
    assert_eq!(model.script_links(radio.hardware()), 28);
}

/// A file can have too many already.
#[test]
fn scripts_with_too_many_inputs_can_be_replaced() {
    let radio = radio("too-many");
    let entries: String = (0..9)
        .map(|number| format!("   {number}:\n      file: \"large\"\n      name: \"\"\n"))
        .collect();
    let mut model = model(&format!("semver: 3.1.0\nscriptsData:\n{entries}"));
    let links = |model: &Model| model.script_links(radio.hardware());
    assert_eq!(links(&model), 54);
    let edits = [
        (0, MixerScriptEdit::Name("A".into())),
        (0, MixerScriptEdit::Source(5, Source::parse("Thr"))),
        // The same file, and one with fewer.
        (1, MixerScriptEdit::File("LARGE".into())),
        (2, MixerScriptEdit::File("gain".into())),
    ];
    for (number, edit) in edits {
        (model.edit_mixer_script(number, edit, radio.hardware())).unwrap();
    }
    assert_eq!(links(&model), 52);
    let back = MixerScriptEdit::File("large".into());
    let result = model.edit_mixer_script(2, back, radio.hardware());
    assert!(result.is_err());
}

/// What the radio writes when it saves the model without a change.
#[test]
fn what_the_radio_makes_of_scripts_is_no_change() {
    let sent = model(MODEL);
    let after = MODEL
        .replace("source: \"Thr\"", "value: 89")
        .replace("40000", "-25536");
    let mut saved = model(&after);
    assert_eq!(saved.differences(&sent), [Part::Scripts]);
    saved.restore_lost_settings(&sent, &T15);
    assert_eq!(saved.differences(&sent), []);

    let mut changed = model(&after.replace("-30", "-31"));
    changed.restore_lost_settings(&sent, &T15);
    assert_eq!(changed.differences(&sent), [Part::Scripts]);

    // It takes these for 0, and leaves that out.
    for name in ["!Thr", "NONE", "SH", "what"] {
        let sent = model(&MODEL.replace("\"Thr\"", &format!("\"{name}\"")));
        let part = "         1:\n            u:\n               source: \"Thr\"\n";
        let mut saved = model(&MODEL.replace(part, "").replace("40000", "-25536"));
        saved.restore_lost_settings(&sent, &T15);
        assert_eq!(saved.differences(&sent), [], "{name}");
    }

    // Names that are too long are cut, and the last ones dropped.
    let sent = model(
        "scriptsData:\n   0:\n      file: \"toolong\"\n      name: \"Tail rotor\"\n   8:\n      file: \"gain\"\n      name: \"\"\n",
    );
    let mut saved = model("scriptsData:\n   0:\n      file: \"toolon\"\n      name: \"Tail r\"\n");
    saved.restore_lost_settings(&sent, &GX12);
    assert_eq!(saved.differences(&sent), []);
}

#[test]
fn radios_without_colour_have_fewer_scripts() {
    let radio = radio("fewer");
    let mut hardware = radio.hardware().clone();
    hardware.radio = &GX12;
    let mut model = model(MODEL);
    assert_eq!(model.mixer_scripts(&hardware).len(), 7);
    let file = || MixerScriptEdit::File("gain".into());
    assert!(model.edit_mixer_script(7, file(), &hardware).is_err());
    model
        .edit_mixer_script(7, file(), radio.hardware())
        .unwrap();

    let source = Source::parse("lua(7,0)");
    assert_eq!(source.support(&T15), Support::Available);
    assert_eq!(source.support(&GX12), Support::Missing);
    // The radio takes it for the source with that number.
    let sent = MODEL.replace("lua(0,1)", "lua(7,0)");
    let after = MODEL.replace("lua(0,1)", "Rud");
    let sent = self::model(&sent);
    let mut saved = self::model(&after);
    saved.restore_lost_settings(&sent, &GX12);
    assert!(saved.has_same_mixes(&sent));
}
