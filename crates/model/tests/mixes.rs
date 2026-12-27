// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use std::fs;
use std::path::{Path, PathBuf};

use tx_workshop_model::*;

/// Written like the radio does. `futureSetting` stands for anything unknown.
const RADIO: &str = r#"semver: 3.1.0
header:
   name: "Test\x20one"
   bitmap: ""
   labels: "Made up"
mixData:
 -
   destCh: 0
   srcRaw: I0
   weight: 100
   offset: 0
   mltpx: ADD
   swtch: "NONE"
   flightModes: "000000000"
   name: "first"
   futureSetting: 7
   curve:
      type: TYPE_DIFF
      value: 20
 -
   destCh: 0
   srcRaw: ch(4)
   weight: GV1
   mltpx: MUL
   swtch: "!SA2"
   flightModes: "010000000"
   name: ""
 -
   destCh: 2
   srcRaw: SL1
   weight: -50
   mltpx: ADD
expoData:
 -
   srcRaw: Ail
   chn: 0
   name: "line"
 -
   srcRaw: Ele
   chn: 1
   name: ""
inputNames:
   0:
      val: "Roll"
unknownTop:
   nested: "x\x01y"
"#;

/// Written like other tools do, with channels out of order.
const OTHER: &str = "semver: 2.12.0
mixData:
  - destCh: 3
    srcRaw: Thr
    weight: 100
  - destCh: 1
    weight: 25
    srcRaw: MAX
flightModeData:
  0:
    name: Cruise
trainerData:
  mode: MASTER";

fn radio() -> Vec<u8> {
    RADIO.replace('\n', "\r\n").into_bytes()
}

fn model(bytes: impl Into<Vec<u8>>) -> Model {
    Model::from_bytes("model1.yml", bytes.into())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

/// A folder that is deleted at the end of a test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("txw-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open(folder: &Folder, bytes: &[u8]) -> (PathBuf, Model) {
    let path = folder.0.join("model1.yml");
    fs::write(&path, bytes).unwrap();
    (path.clone(), Model::open(path).unwrap())
}

fn write(path: &Path, text: &str) {
    fs::write(path, text.replace('\n', "\r\n")).unwrap();
}

#[test]
fn reads_mixes() {
    let model = model(radio());
    assert_eq!(model.name(), "Test one");
    assert_eq!(model.firmware_version().unwrap(), "3.1.0");
    let mixes = model.mixes();
    assert_eq!(mixes.len(), 3);
    let names = model.source_names(&SourceNames::default());
    assert_eq!(names.label(&mixes[0].source), "I01 Roll");
    assert_eq!(mixes[0].name, "first");
    assert!(mixes[0].has_curve);
    assert!(mixes[0].includes_trim);
    assert_eq!(mixes[1].weight, Amount::Source(Source::parse("gv(0)")));
    assert_eq!(mixes[1].multiplex, Multiplex::Multiply);
    assert_eq!(mixes[1].switch, Switch::parse("!SA2"));
    assert!(mixes[1].flight_modes[0] && !mixes[1].flight_modes[1]);
    assert!(!mixes[1].has_curve);
    assert_eq!(mixes[2].channel, Some(2));
    assert_eq!(mixes[2].weight, Amount::Percent(-50));
    assert!(mixes[2].switch.is_none());
    assert_eq!(mixes[2].missing_on(&T15), ["SL1"]);
    assert!(mixes[1].missing_on(&T15).is_empty());
}

#[test]
fn one_edit_changes_one_line() {
    let mut model = model(radio());
    let id = model.mixes()[0].id;
    model
        .edit_mix(id, MixEdit::Weight(Amount::Percent(-75)))
        .unwrap();
    let expected = RADIO
        .replacen("weight: 100", "weight: -75", 1)
        .replace('\n', "\r\n");
    assert_eq!(text(&model), expected);
    model
        .edit_mix(id, MixEdit::Weight(Amount::Percent(100)))
        .unwrap();
    assert!(!model.has_changes());
    assert_eq!(model.to_bytes(), radio());
}

#[test]
fn a_value_that_means_the_same_is_not_rewritten() {
    let mut model = model(radio());
    let id = model.mixes()[1].id;
    let now = model.mix(id).unwrap();
    for edit in [
        MixEdit::Weight(now.weight),
        MixEdit::Offset(Amount::Percent(0)),
        MixEdit::Curve(Curve::NONE),
        MixEdit::DelayUp(0),
        MixEdit::IncludesTrim(true),
        MixEdit::FlightModes(now.flight_modes),
    ] {
        model.edit_mix(id, edit).unwrap();
    }
    assert!(!model.has_changes());
}

#[test]
fn a_missing_setting_is_added_to_its_mix() {
    let mut model = model(OTHER);
    let id = model.mixes()[0].id;
    model.edit_mix(id, MixEdit::Name("a\"b".into())).unwrap();
    let edited = Model::from_bytes("model1.yml", model.to_bytes());
    assert_eq!(edited.mixes()[0].name, "a\"b");
    assert_eq!(edited.mixes()[1].name, "");
    assert!(text(&model).contains("    srcRaw: MAX\n    name: \"a\\x22b\"\n  - destCh: 3\n"));
}

#[test]
fn every_edit_reads_back() {
    let mut model = model(radio());
    let id = model.mixes()[2].id;
    let modes = [true, false, true, true, true, true, true, true, false];
    for edit in [
        MixEdit::Source(Source::parse("!P2")),
        MixEdit::Weight(Amount::Source(Source::parse("!gv(3)"))),
        MixEdit::Offset(Amount::Percent(12)),
        MixEdit::Curve(Curve::Custom(-3)),
        MixEdit::Multiplex(Multiplex::Replace),
        MixEdit::Switch(Switch::parse("L12")),
        MixEdit::FlightModes(modes),
        MixEdit::Name("Flap 1".into()),
        MixEdit::DelayUp(1),
        MixEdit::DelayDown(2),
        MixEdit::DelayUnit(TimeUnit::Hundredths),
        MixEdit::SpeedUp(3),
        MixEdit::SpeedDown(4),
        MixEdit::SpeedUnit(TimeUnit::Hundredths),
        MixEdit::IncludesTrim(false),
        MixEdit::Warning(3),
    ] {
        model.edit_mix(id, edit).unwrap();
    }
    let mut read = Model::from_bytes("model1.yml", model.to_bytes()).mixes()[2].clone();
    read.id = id;
    let mix = model.mix(id).unwrap();
    assert_eq!(read, mix);
    assert_eq!(mix.source.to_string(), "!P2");
    assert_eq!(mix.flight_modes, modes);
    assert_eq!((mix.delay_up, mix.delay_down), (1, 2));
    assert_eq!((mix.speed_up, mix.speed_down), (3, 4));
    assert!(!mix.includes_trim);
    assert_eq!(mix.curve, Curve::Custom(-3));
}

#[test]
fn refuses_values_the_radio_would_not_take() {
    let mut model = model(radio());
    let id = model.mixes()[0].id;
    for edit in [
        MixEdit::Weight(Amount::Percent(501)),
        MixEdit::Offset(Amount::Source(Source::NONE)),
        MixEdit::Name("seven77".into()),
        MixEdit::Name("é".into()),
        MixEdit::DelayUp(251),
        MixEdit::Warning(4),
        MixEdit::Source(SourceKind::Channel(32).into()),
        MixEdit::Source(SourceKind::Unknown("a\nb".into()).into()),
        MixEdit::Multiplex(Multiplex::Unknown("X".into())),
    ] {
        let result = model.edit_mix(id, edit.clone());
        assert!(matches!(result, Err(Error::BadValue(_))), "{edit:?}");
    }
    assert!(model.add_mix(32, 0, Source::NONE).is_err());
    assert!(!model.has_changes());
}

#[test]
fn adds_moves_and_deletes_in_channel_order() {
    for bytes in [radio(), OTHER.as_bytes().to_vec()] {
        let mut model = model(bytes);
        let outline = |model: &Model| -> Vec<(u32, String)> {
            let read = Model::from_bytes("model1.yml", model.to_bytes());
            assert!(read.has_same_mixes(model));
            let mixes = read.mixes().into_iter();
            mixes
                .map(|m| (m.channel.unwrap(), m.source.to_string()))
                .collect()
        };
        let before = outline(&model);
        assert!(before.is_sorted_by_key(|m| m.0));
        let id = model.add_mix(1, 0, Source::parse("Rud")).unwrap();
        assert_eq!(outline(&model).len(), before.len() + 1);
        model.move_mix(id, 0, 1).unwrap();
        let last = model.add_mix(0, 99, Source::parse("Ele")).unwrap();
        model.move_mix(last, 0, 0).unwrap();
        assert_eq!(outline(&model)[0], (0, "Ele".into()));
        assert!(outline(&model).is_sorted_by_key(|m| m.0));
        model.move_mix(last, 31, 0).unwrap();
        assert_eq!(outline(&model).last().unwrap(), &(31, "Ele".into()));
        model.delete_mix(id).unwrap();
        model.delete_mix(last).unwrap();
        assert!(matches!(model.delete_mix(last), Err(Error::NoSuchMix)));
        assert!(!model.has_changes());
    }
}

#[test]
fn moved_mix_keeps_what_the_library_does_not_know() {
    let mut model = model(radio());
    let id = model.mixes()[0].id;
    model.move_mix(id, 5, 0).unwrap();
    let text = text(&model);
    let block = "   destCh: 5\r\n   srcRaw: I0\r\n   weight: 100\r\n   offset: 0\r\n   mltpx: ADD\r\n   \
        swtch: \"NONE\"\r\n   flightModes: \"000000000\"\r\n   name: \"first\"\r\n   futureSetting: 7\r\n   \
        curve:\r\n      type: TYPE_DIFF\r\n      value: 20\r\nexpoData:\r\n";
    assert!(text.contains(block), "{text}");
    assert_eq!(text.len(), radio().len());
}

#[test]
fn an_empty_list_is_left_out() {
    let mut model = model(radio());
    for mix in model.mixes() {
        model.delete_mix(mix.id).unwrap();
    }
    let empty = text(&model);
    assert!(!empty.contains("mixData"));
    assert!(empty.contains("labels: \"Made up\"\r\nexpoData:\r\n"));

    let mut model = Model::from_bytes("model1.yml", b"semver: 3.1.0".to_vec());
    model.add_mix(0, 0, Source::parse("I0")).unwrap();
    let text = text(&model);
    assert!(text.starts_with("semver: 3.1.0\r\nmixData:\r\n -\r\n   destCh: 0\r\n"));
    assert!(text.contains("   flightModes: \"000000000\"\r\n"));
}

#[test]
fn allows_64_mixes() {
    let mut model = model("semver: 3.1.0\r\n");
    for n in 0..64 {
        model.add_mix(n % 32, 0, Source::NONE).unwrap();
    }
    let result = model.add_mix(0, 0, Source::NONE);
    assert!(matches!(result, Err(Error::TooManyMixes)));
}

#[test]
fn does_not_edit_a_list_it_cannot_read() {
    for (bytes, problem) in [
        ("mixData:\n  0:\n    destCh: 0\n", ProblemKind::BadLayout),
        ("mixData: []\n", ProblemKind::BadLayout),
        (
            "mixData:\n  - destCh: 0\n - destCh: 1\n",
            ProblemKind::BadLayout,
        ),
        ("mixData:\n - \n\tdestCh: 0\n", ProblemKind::Tabs),
        (
            "mixData:\n -\n   destCh: 0\nmixData:\n",
            ProblemKind::Repeated,
        ),
    ] {
        let mut model = model(bytes);
        assert_eq!(model.mix_list_problem().map(|p| p.kind), Some(problem));
        assert!(model.add_mix(0, 0, Source::NONE).is_err());
        assert_eq!(model.to_bytes(), bytes.as_bytes());
    }
}

#[test]
fn offers_trainer_channels_only_when_in_use() {
    let trainer = Source::parse("tr(0)");
    let settings = RadioSettings::from_bytes(b"board: t15\n");
    let hardware = settings.hardware();
    assert!(!model(radio()).source_choices(hardware).contains(&trainer));
    assert!(model(OTHER).source_choices(hardware).contains(&trainer));
}

#[test]
fn saves_and_then_has_nothing_to_save() {
    let folder = Folder::new("save");
    let (path, mut model) = open(&folder, &radio());
    assert!(matches!(
        model.save(Overwrite::Ask),
        Ok(SaveOutcome::NothingToSave)
    ));
    let id = model.mixes()[0].id;
    model.edit_mix(id, MixEdit::Name("new".into())).unwrap();
    assert!(matches!(model.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
    let expected = RADIO.replace("\"first\"", "\"new\"").replace('\n', "\r\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert!(!model.has_changes());
    assert_eq!(model.check_disk().unwrap(), DiskState::Same);
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
}

#[test]
fn keeps_other_settings_that_changed_on_disk() {
    let folder = Folder::new("merge");
    // The file starts in the other style, and the radio rewrites it in its own.
    let (path, mut model) = open(&folder, OTHER.as_bytes());
    let id = model.mixes()[0].id;
    model.edit_mix(id, MixEdit::Name("new".into())).unwrap();
    let rewritten = "semver: 3.1.0
mixData:
 -
   destCh: 1
   srcRaw: \"MAX\"
   weight: 25
   offset: 0
   swtch: \"NONE\"
   flightModes: \"000000000\"
 -
   destCh: 3
   srcRaw: \"Thr\"
   weight: 100
   offset: 0
added: 1
";
    write(&path, rewritten);
    assert_eq!(model.check_disk().unwrap(), DiskState::Changed);
    assert!(matches!(model.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
    let expected = "semver: 3.1.0
mixData:
 -
   destCh: 1
   weight: 25
   srcRaw: MAX
   name: \"new\"
 -
   destCh: 3
   srcRaw: \"Thr\"
   weight: 100
   offset: 0
added: 1
";
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(saved, expected.replace('\n', "\r\n"));
    assert_eq!(model.mix(id).unwrap().name, "new");
    assert_eq!(model.firmware_version().unwrap(), "3.1.0");
    assert!(!model.has_changes());
}

#[test]
fn asks_before_overwriting_mixes_that_changed_on_disk() {
    let folder = Folder::new("conflict");
    let (path, mut model) = open(&folder, &radio());
    let id = model.mixes()[0].id;
    model.edit_mix(id, MixEdit::Name("mine".into())).unwrap();
    let theirs = RADIO
        .replace("weight: -50", "weight: -60")
        .replace("Made up", "Theirs");
    write(&path, &theirs);
    assert_eq!(
        model.check_disk().unwrap(),
        DiskState::Conflict(vec![Part::Mixes])
    );
    let outcome = model.save(Overwrite::Ask).unwrap();
    let SaveOutcome::ChangedOnDisk { on_disk, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(on_disk.mixes()[2].weight, Amount::Percent(-60));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        theirs.replace('\n', "\r\n")
    );
    assert!(model.has_changes());

    let outcome = model.save(Overwrite::ChangedParts);
    assert!(matches!(outcome, Ok(SaveOutcome::Saved)));
    let expected = RADIO
        .replace("\"first\"", "\"mine\"")
        .replace("Made up", "Theirs");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        expected.replace('\n', "\r\n")
    );
}

#[test]
fn a_deleted_file_is_only_recreated_on_request() {
    let folder = Folder::new("deleted");
    let (path, mut model) = open(&folder, &radio());
    let id = model.mixes()[0].id;
    model.delete_mix(id).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(model.save(Overwrite::Ask).is_err());
    assert!(model.has_changes());
    let outcome = model.save(Overwrite::ChangedParts);
    assert!(matches!(outcome, Ok(SaveOutcome::Saved)));
    assert_eq!(fs::read(&path).unwrap(), model.to_bytes());
}

#[test]
fn passes_mixes_between_copies() {
    let mut original = model(radio());
    let mut copy = Model::from_bytes("copy.yml", radio());
    let id = copy.mixes()[2].id;
    copy.move_mix(id, 0, 0).unwrap();
    copy.add_mix(4, 0, Source::parse("SA")).unwrap();
    assert!(!original.has_same_mixes(&copy));
    original.replace_mixes(&copy).unwrap();
    assert!(original.has_same_mixes(&copy));
    assert_eq!(original.to_bytes(), copy.to_bytes());
    let mut ids: Vec<_> = original.mixes().iter().map(|m| m.id).collect();
    ids.dedup();
    assert_eq!(ids.len(), 4);
    for id in ids {
        assert!(original.mix(id).is_some());
    }
}

#[test]
fn opens_a_card() {
    let folder = Folder::new("card");
    assert!(matches!(Card::open(&folder.0), Err(Error::NotACard(_))));
    fs::create_dir_all(folder.0.join("RADIO")).unwrap();
    fs::create_dir_all(folder.0.join("MODELS")).unwrap();
    let settings = folder.0.join("RADIO/radio.yml");
    write(
        &settings,
        "checksum: 1\ncurrModelFilename: \"model2.yml\"\n",
    );
    fs::write(folder.0.join("MODELS/model2.yml"), radio()).unwrap();
    fs::write(folder.0.join("MODELS/model1.yml"), OTHER).unwrap();
    fs::write(folder.0.join("MODELS/model10.yml"), "").unwrap();
    fs::write(folder.0.join("MODELS/labels.yml"), "x: 1\n").unwrap();
    fs::write(folder.0.join("MODELS/._model1.yml"), "x: 1\n").unwrap();

    let card = Card::open(&folder.0).unwrap();
    assert_eq!(
        card.model_files().unwrap(),
        ["model1.yml", "model2.yml", "model10.yml"]
    );
    let models = card.models().unwrap().into_iter().map(|model| model.name);
    assert_eq!(
        models.collect::<Vec<_>>(),
        [
            Model::from_bytes("", OTHER.into()).name().as_str(),
            "Test one",
            ""
        ]
    );
    let missing = Card::open(folder.0.join("missing"));
    assert!(matches!(missing, Err(Error::NoSuchFolder(_))));
    let model = card.open_selected_model().unwrap();
    assert_eq!(model.name(), "Test one");

    write(&settings, "currModelFilename: \"../model2.yml\"\n");
    assert!(matches!(
        card.open_selected_model(),
        Err(Error::BadModelName(_))
    ));
    write(&settings, "board: t15\n");
    assert!(matches!(
        card.open_selected_model(),
        Err(Error::NoSelectedModel)
    ));
}

/// Damages the sample files in repeatable ways. Whatever is left must open
/// without a crash, and editing must not touch anything outside the mixes.
#[test]
fn damaged_files_are_kept_as_they_are() {
    let mut state = 1u32;
    let mut random = |below: usize| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as usize % below
    };
    let pieces: [&[u8]; 10] = [
        b"\n", b"\r\n", b" ", b"-", b":", b"\"", b"\\x", b"\t", b" -\n", b"\xff",
    ];
    for round in 0..3000 {
        let mut bytes = if round % 2 == 0 {
            radio()
        } else {
            OTHER.as_bytes().to_vec()
        };
        for _ in 0..=random(4) {
            let start = random(bytes.len());
            let end = (start + random(12)).min(bytes.len());
            bytes.splice(start..end, pieces[random(pieces.len())].iter().copied());
        }
        let mut model = model(bytes.clone());
        assert_eq!(model.to_bytes(), bytes);
        let Some(mix) = model.mixes().first().cloned() else {
            continue;
        };
        model
            .edit_mix(mix.id, MixEdit::Name("edited".into()))
            .unwrap();
        let read = Model::from_bytes("model1.yml", model.to_bytes());
        assert!(read.has_same_mixes(&model), "{}", bytes.escape_ascii());
        assert_eq!(read.name(), model.name());
        let names = |model: &Model| model.source_names(&SourceNames::default());
        assert_eq!(names(&read), names(&model));
        let added = model.add_mix(3, 0, Source::parse("I1"));
        if added.is_ok() {
            let read = Model::from_bytes("model1.yml", model.to_bytes());
            assert!(read.has_same_mixes(&model), "{}", bytes.escape_ascii());
        }
    }
}

#[test]
fn what_the_radio_drops_by_itself_is_restored() {
    let sent = model(RADIO);
    // What a radio makes of these mixes when it saves them.
    let saved = text(&sent)
        .replace("   futureSetting: 7\n", "")
        .replace("weight: GV1", "weight: \"gv(0)\"")
        .replace("srcRaw: SL1", "srcRaw: \"NONE\"");
    let mut untouched = model(saved.clone());
    assert!(!untouched.has_same_mixes(&sent));
    untouched.restore_lost_settings(&sent, &T15);
    assert!(untouched.has_same_mixes(&sent));

    // A person changed one mix and deleted another.
    let mut changed = model(saved.replace("swtch: \"!SA2\"", "swtch: \"SB0\""));
    changed.delete_mix(changed.mixes()[0].id).unwrap();
    changed.restore_lost_settings(&sent, &T15);
    let mixes = changed.mixes();
    assert_eq!(mixes.len(), 2);
    assert_eq!(mixes[0].switch.to_string(), "SB0");
    assert_eq!(mixes[1].source.to_string(), "SL1");
}

#[test]
fn a_changed_control_is_not_taken_for_a_dropped_one() {
    let sent = model(RADIO);
    // The T15 has this source, so a person must have removed it.
    let mut saved = model(RADIO.replace("srcRaw: ch(4)", "srcRaw: NONE"));
    saved.restore_lost_settings(&sent, &T15);
    assert!(!saved.has_same_mixes(&sent));

    // The same for a curve.
    let sent = RADIO.replace("type: TYPE_DIFF", "type: 1");
    let radio = model(sent.replace("value: 20", "value: NONE"));
    let restored = |sent: &str| {
        let sent = model(sent);
        let mut saved = radio.clone();
        saved.restore_lost_settings(&sent, &T15);
        saved.has_same_mixes(&sent)
    };
    assert!(!restored(&sent));
    assert!(restored(&sent.replace("value: 20", "value: SL1")));
}

#[test]
fn takes_each_name_from_its_own_place() {
    let radio = "switchConfig:\n  SA:\n    name: Flp\n  SW1:\n    name: Own\n  SW2:\n    name: Glb\n  \
                 SW3:\n    name: No\nsticksConfig:\n  3:\n    name: Tlt\n";
    let radio = RadioSettings::from_bytes(radio.as_bytes());
    let model = "expoData:\n - chn: 0\n   name: Line\n - chn: 1\n   name: Line\ninputNames:\n  0:\n    \
                 val: Roll\nlimitData:\n  2:\n    name: Flaps\ngvars:\n  0:\n    name: Rat\n\
                 flightModeData:\n  0:\n    gvars:\n      1:\n        val: 5\ncustomSwitches:\n  SW1:\n    \
                 type: 2POS\n    name: Lgt\n  SW2:\n    type: GLOBAL\n    name: No\n  SW3:\n    \
                 type: TOGGLE\n    name: \"\"\n";
    let model = Model::from_bytes("model1.yml", model.into());
    let names = model.source_names(radio.names());
    let label = |source| names.label(&Source::parse(source));
    assert_eq!(label("I0"), "I01 Roll");
    // The name of a line is not the name of its input.
    assert_eq!(label("I1"), "I02");
    assert_eq!(label("!ch(2)"), "-CH3 Flaps");
    assert_eq!(label("gv(0)"), "GV1 Rat");
    assert_eq!(label("gv(1)"), "GV2");
    assert_eq!(label("SA"), "SA Flp");
    assert_eq!(label("Ail"), "Ail Tlt");
    assert_eq!(label("SW1"), "SW1 Lgt");
    assert_eq!(label("SW2"), "SW2 Glb");
    assert_eq!(label("SW3"), "SW3");
    assert_eq!(label("T4"), "Trim Ail Tlt");
    let label = |switch| names.switch_label(&Switch::parse(switch));
    assert_eq!(label("!SA2"), "!SA↓ Flp");
    assert_eq!(label("SW12"), "SW1↓ Lgt");
    assert_eq!(label("TrimAilLeft"), "Trim Ail- Tlt");
}

/// As the simulated radio writes them in its list of mixes.
#[test]
fn writes_sources_and_switches_like_the_radio() {
    let sources = [
        ("NONE", "---"),
        ("Rud", "Rud"),
        ("Ele", "Ele"),
        ("Thr", "Thr"),
        ("Ail", "Ail"),
        ("I0", "I01"),
        ("I31", "I32"),
        ("P1", "S1"),
        ("P2", "S2"),
        ("MIN", "MIN"),
        ("MAX", "MAX"),
        ("SF", "SF"),
        ("SW1", "SW1"),
        ("GR1", "GR1"),
        ("T1", "Trim Rud"),
        ("T2", "Trim Ele"),
        ("T3", "Trim Thr"),
        ("T4", "Trim Ail"),
        ("ch(0)", "CH1"),
        ("ch(11)", "CH12"),
        ("gv(8)", "GV9"),
        ("ls(1)", "L01"),
        ("ls(12)", "L12"),
        ("tr(0)", "TR1"),
        ("tr(15)", "TR16"),
        ("CYC3", "CYC3"),
        ("!SA", "-SA"),
        ("!I0", "-I01"),
    ];
    for (file, radio) in sources {
        assert_eq!(Source::parse(file).label(&T15), radio);
    }
    let switches = [
        ("SA0", "SA↑"),
        ("SA1", "SA-"),
        ("SA2", "SA↓"),
        ("SW10", "SW1↑"),
        ("SW12", "SW1↓"),
        ("L1", "L01"),
        ("L12", "L12"),
        ("FM0", "FM0"),
        ("ON", "ON"),
        ("TrimRudLeft", "Trim Rud-"),
        ("TrimRudRight", "Trim Rud+"),
        ("TrimEleDown", "Trim Ele-"),
        ("TrimEleUp", "Trim Ele+"),
        ("TrimThrDown", "Trim Thr-"),
        ("TrimThrUp", "Trim Thr+"),
        ("TrimAilLeft", "Trim Ail-"),
        ("TrimAilRight", "Trim Ail+"),
        ("!L3", "!L03"),
    ];
    for (file, radio) in switches {
        assert_eq!(Switch::parse(file).label(), radio);
    }
}

#[test]
fn a_global_variable_that_the_radio_lacks_is_restored() {
    let sent = model(RADIO.replace("srcRaw: SL1", "srcRaw: gv(9)"));
    // A T15 takes the name for that of another source.
    let mut saved = model(text(&sent).replace("srcRaw: gv(9)", "srcRaw: TX_VOLTAGE"));
    saved.restore_lost_settings(&sent, &T15);
    assert!(saved.has_same_mixes(&sent));
    // On an MK3, only a person can have changed it.
    let mut saved = model(text(&sent).replace("srcRaw: gv(9)", "srcRaw: TX_VOLTAGE"));
    saved.restore_lost_settings(&sent, &TX16S_MK3);
    assert!(!saved.has_same_mixes(&sent));
}
