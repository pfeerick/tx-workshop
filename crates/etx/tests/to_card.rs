// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio, a simulator or another program.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use tx_workshop_etx::*;
use tx_workshop_model::{Card, RadioBackups, RadioTrial};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

type Files = BTreeMap<String, String>;

/// The settings of a radio with this calibration, owner's ID and volume.
fn radio(board: &str, unit: u32, volume: u32) -> String {
    format!(
        "semver: 3.1.0\nboard: {board}\nownerRegistrationID: \"OWNER{unit}\"\n\
         currModelFilename: \"model1.yml\"\ncalib:\n  LH:\n    mid: {unit}\nbeepVolume: {volume}\n"
    )
}

fn model(name: &str, more: &str) -> String {
    format!("semver: 3.1.0\nheader:\n   name: \"{name}\"\n{more}")
}

fn picture(name: &str) -> String {
    format!("   bitmap: \"{name}\"\n")
}

fn labels(names: &[&str]) -> String {
    let names: String = names.iter().map(|name| format!("  {name}:\n")).collect();
    format!("Labels:\n{names}Sort: 0\n")
}

fn files(files: &[(&str, String)]) -> Files {
    let files = files.iter();
    files
        .map(|(name, text)| (name.to_string(), text.clone()))
        .collect()
}

/// A card, an open file, and the folders of the app on the computer.
struct Desk {
    folder: TempDir,
    file: EtxFile,
}

impl Desk {
    fn new(file: &Files, card: &Files) -> Desk {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in file {
            writer
                .start_file(&**name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
        fs::write(path("a.etx"), writer.finish().unwrap().into_inner()).unwrap();
        fs::create_dir_all(path("card")).unwrap();
        for (name, text) in card {
            let path = path("card").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let file = EtxFile::open(path("a.etx"), &path("work")).unwrap();
        Desk { folder, file }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn plan(&self) -> CardPlan {
        CardPlan::new(&self.file, &self.path("card")).unwrap()
    }

    fn radio_backups(&self) -> RadioBackups {
        RadioBackups::new(self.path("radio-backups"))
    }

    fn try_to_write(&self, plan: &CardPlan, trial: Option<&RadioTrial>) -> Result<CardOutcome> {
        let mut go_on = |_| ControlFlow::Continue(());
        plan.write(
            &self.path("backups"),
            &self.radio_backups(),
            trial,
            &mut go_on,
        )
    }

    /// Writes the plan, and checks that it does what its preview says. Returns the
    /// files of the card.
    fn write(&self, plan: &CardPlan) -> Files {
        let before = read(&self.path("card"));
        let preview = plan.preview().unwrap();
        let outcome = self.try_to_write(plan, None).unwrap();
        let CardOutcome::Written { backup } = outcome else {
            panic!("{outcome:?}");
        };
        let after = read(&self.path("card"));
        let mut changed: Vec<_> = (before.keys().chain(after.keys()))
            .filter(|path| before.get(*path) != after.get(*path))
            .collect();
        changed.sort();
        changed.dedup();
        let mut shown: Vec<_> = preview.changes.iter().map(|change| &change.path).collect();
        shown.sort();
        assert_eq!(changed, shown);
        let kept = backup.map_or_else(Files::new, |folder| read(&folder));
        for change in &preview.changes {
            let (old, new) = (before.get(&change.path), after.get(&change.path));
            assert_eq!(kept.get(&change.path), old, "{change:?}");
            let action = match (old, new) {
                (None, _) => Action::Add,
                (_, None) => Action::Remove,
                _ => Action::Replace,
            };
            assert_eq!(change.action, action);
        }
        assert!(!tx_workshop_card::needs_recovery(&self.path("card")));
        after
    }
}

/// All files in a folder.
fn read(folder: &Path) -> Files {
    fn visit(folder: &Path, prefix: &str, files: &mut Files) {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_str().unwrap());
            if entry.file_name().to_str().unwrap().starts_with("._") {
                // macOS makes these for its own notes on a card.
                continue;
            }
            match entry.path().is_dir() {
                true => visit(&entry.path(), &format!("{name}/"), files),
                false => _ = files.insert(name, fs::read_to_string(entry.path()).unwrap()),
            }
        }
    }
    let mut files = Files::new();
    visit(folder, "", &mut files);
    files
}

fn destinations(plan: &CardPlan) -> Vec<Destination> {
    let models = plan.models().iter();
    models.map(|model| model.destination.clone()).collect()
}

fn to(file: &str) -> Destination {
    Destination::Replace(file.to_owned())
}

/// The files that change, with a sign for how.
fn changes(plan: &CardPlan) -> Vec<String> {
    let changes = plan.preview().unwrap().changes.into_iter();
    let mut changes: Vec<_> = changes
        .map(|change| {
            let sign = match change.action {
                Action::Add => '+',
                Action::Replace => '!',
                Action::Remove => '-',
            };
            format!("{sign}{}", change.path)
        })
        .collect();
    changes.sort_by_key(|change| change[1..].to_owned());
    changes
}

/// A card with two models, and a file with a newer copy of one of them and a new
/// one with a checklist and a picture.
fn usual(file_unit: u32) -> Desk {
    let card = files(&[
        ("RADIO/radio.yml", radio("t15", 1, 2)),
        ("MODELS/model1.yml", model("Wing", "")),
        ("MODELS/model2.yml", model("Boat", &picture("boat.png"))),
        ("MODELS/boat.txt", "=Boat\n".into()),
        ("MODELS/labels.yml", labels(&["Air", "Water"])),
        ("IMAGES/boat.png", "a boat".into()),
        ("SOUNDS/en/mine.wav", "a sound".into()),
    ]);
    let file = files(&[
        ("RADIO/radio.yml", radio("t15", file_unit, 4)),
        ("MODELS/model1.yml", model("Wing", "timers: 1\n")),
        (
            "MODELS/model2.yml",
            model("My Plane", &picture("plane.png")),
        ),
        ("MODELS/my_plane.txt", "=Wings\n".into()),
        ("MODELS/labels.yml", labels(&["Water", "Air"])),
        ("IMAGES/plane.png", "a plane".into()),
    ]);
    Desk::new(&file, &card)
}

#[test]
fn puts_a_file_on_the_card_of_the_same_radio() {
    let desk = usual(1);
    let plan = desk.plan();
    assert_eq!(plan.radio_match(), RadioMatch::SameRadio);
    assert_eq!(destinations(&plan), [to("model1.yml"), Destination::New]);
    let expected = [
        "+IMAGES/plane.png",
        "!MODELS/model1.yml",
        "+MODELS/model3.yml",
        "+MODELS/my_plane.txt",
        "!RADIO/radio.yml",
    ];
    assert_eq!(changes(&plan), expected);
    let preview = plan.preview().unwrap();
    assert!(preview.changes_settings());
    let names = |models: &[CardModel]| -> Vec<_> {
        let models = models.iter();
        models.map(|model| model.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(&preview.unchanged), ["Boat"]);
    assert_eq!(preview.starts_with.unwrap().name, "Wing");
    assert!(preview.lost_checklists.is_empty());

    let old = fs::read_to_string(desk.path("card/RADIO/radio.yml")).unwrap();
    let card = desk.write(&plan);
    assert_eq!(card["MODELS/model1.yml"], model("Wing", "timers: 1\n"));
    assert_eq!(card["RADIO/radio.yml"], radio("t15", 1, 4));
    let backups = desk.radio_backups().all().unwrap();
    assert_eq!(fs::read_to_string(&backups[0].path).unwrap(), old);
    // Doing it again changes nothing.
    let plan = desk.plan();
    assert_eq!(changes(&plan), [""; 0]);
    assert!(matches!(plan.settings(), SettingsChoice::Same));
    desk.write(&plan);
}

#[test]
fn another_radio_of_the_type_keeps_its_settings() {
    let desk = usual(2);
    let mut plan = desk.plan();
    assert_eq!(plan.radio_match(), RadioMatch::SameType);
    assert!(!plan.preview().unwrap().changes_settings());
    let SettingsChoice::Changes(settings) = plan.settings() else {
        panic!();
    };
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0].change.differences.len(), 1);
    plan.take_setting(0, true).unwrap();
    assert!(plan.take_setting(1, true).is_err());
    // Still its own calibration and owner.
    assert_eq!(desk.write(&plan)["RADIO/radio.yml"], radio("t15", 1, 4));
}

#[test]
fn a_radio_of_another_type_gets_only_what_someone_chooses() {
    let card = files(&[
        ("RADIO/radio.yml", radio("tx16s", 2, 2)),
        ("MODELS/model1.yml", model("Wing", "")),
    ]);
    let mix = "mixData:\n - weight: 100\n   destCh: 0\n   srcRaw: SL9\n";
    let file = files(&[
        ("RADIO/radio.yml", radio("t15", 1, 4)),
        ("MODELS/model1.yml", model("Wing", mix)),
        ("MODELS/model2.yml", model("Boat", "")),
    ]);
    let desk = Desk::new(&file, &card);
    let mut plan = desk.plan();
    assert_eq!(plan.radio_match(), RadioMatch::OtherType);
    assert!(matches!(plan.settings(), SettingsChoice::OtherType));
    assert_eq!(destinations(&plan), [const { Destination::LeaveOut }; 2]);
    assert_eq!(plan.models()[0].missing, ["SL9"]);
    assert!(plan.models()[1].missing.is_empty());
    assert_eq!(changes(&plan), [""; 0]);
    assert_eq!(plan.board(), Some("tx16s"));
    plan.set_destination("model1.yml", Destination::New)
        .unwrap();
    assert_eq!(changes(&plan), ["+MODELS/model2.yml"]);
    desk.write(&plan);
}

#[test]
fn radios_without_colour_number_their_models() {
    let plain =
        |board: &str, number: u32| format!("semver: 3.1.0\nboard: {board}\ncurrModel: {number}\n");
    let card = files(&[
        ("RADIO/radio.yml", plain("gx12", 0)),
        ("MODELS/model00.yml", model("A", "")),
        ("MODELS/model02.yml", model("B", "")),
        // Only the radio's own rule for new models counts this one.
        ("MODELS/model03.txt", "left over".into()),
    ]);
    let file = files(&[
        ("RADIO/radio.yml", plain("gx12", 2)),
        ("MODELS/model00.yml", model("C", "")),
        ("MODELS/model02.yml", model("D", "")),
        ("MODELS/model03.yml", model("E", "")),
        ("MODELS/model01.yml", model("F", "")),
    ]);
    let desk = Desk::new(&file, &card);
    let mut plan = desk.plan();
    let expected = [
        "+MODELS/model01.yml",
        "+MODELS/model04.yml",
        "+MODELS/model05.yml",
        "+MODELS/model06.yml",
    ];
    assert_eq!(changes(&plan), expected);
    plan.set_starts_with_files_model(true);
    let start = plan.preview().unwrap().starts_with.unwrap();
    assert_eq!((&*start.file, &*start.name), ("model05.yml", "D"));
    let after = desk.write(&plan);
    assert_eq!(after["RADIO/radio.yml"], plain("gx12", 5));
    assert_eq!(after["MODELS/model01.yml"], model("F", ""));

    // Capitals don't matter on a card.
    let card = files(&[
        ("RADIO/radio.yml", plain("gx12", 2)),
        ("MODELS/Model02.YML", model("B", "")),
    ]);
    let desk = Desk::new(&file, &card);
    let mut plan = desk.plan();
    plan.set_destination("model02.yml", Destination::LeaveOut)
        .unwrap();
    assert_eq!(plan.preview().unwrap().starts_with.unwrap().name, "B");
    assert_eq!(desk.write(&plan)["RADIO/radio.yml"], plain("gx12", 2));

    // It has room for 60.
    let full = (0..60).map(|number| (format!("MODELS/model{number:02}.yml"), model("", "")));
    let mut full: Files = full.collect();
    full.insert("RADIO/radio.yml".into(), plain("gx12", 0));
    let desk = Desk::new(&file, &full);
    let mut plan = desk.plan();
    assert!(matches!(plan.preview(), Err(Error::BadChoice(_))));
    for number in 0..60 {
        plan.set_removed(&format!("model{number:02}.yml"), true)
            .unwrap();
    }
    let after = desk.write(&plan);
    assert_eq!(after.len(), 5);
    assert_eq!(after["MODELS/model00.yml"], model("C", ""));
}

#[test]
fn a_new_card_gets_everything() {
    let file = files(&[
        ("RADIO/radio.yml", radio("t15", 1, 4)),
        ("MODELS/model1.yml", model("Wing", "")),
        ("MODELS/model7.yml", model("Boat", "")),
        ("MODELS/labels.yml", labels(&["Water", "Air"])),
    ]);
    let desk = Desk::new(&file, &Files::new());
    let mut plan = desk.plan();
    assert_eq!(plan.radio_match(), RadioMatch::Unknown);
    let SettingsChoice::Whole {
        take: true,
        is_same_radio: false,
    } = plan.settings()
    else {
        panic!("{:?}", plan.settings());
    };
    // Nobody knows whether it is for the same radio.
    let new = plan.preview().unwrap();
    assert!(new.changes.iter().all(|it| it.action == Action::Add));
    assert!(new.needs_calibration);
    plan.take_whole_settings(false, false).unwrap();
    // The radio asks for it if it has no settings at all.
    assert!(!plan.preview().unwrap().needs_calibration);
    plan.take_whole_settings(true, true).unwrap();
    assert!(!plan.preview().unwrap().needs_calibration);
    assert_eq!(desk.write(&plan), file);

    let desk = Desk::new(&file, &Files::new());
    let after = desk.write(&desk.plan());
    let expected = "semver: 3.1.0\nboard: t15\ncurrModelFilename: \"model1.yml\"\nbeepVolume: 4\n";
    assert_eq!(after["RADIO/radio.yml"], expected);

    let mut plan = desk.plan();
    assert!(plan.take_whole_settings(true, true).is_err());
}

#[test]
fn damaged_settings_can_be_replaced() {
    let mut card = files(&[("RADIO/radio.yml", "checksum: 1\n".to_owned())]);
    card.get_mut("RADIO/radio.yml")
        .unwrap()
        .push_str(&radio("t15", 1, 2));
    let file = files(&[("RADIO/radio.yml", radio("t15", 1, 4))]);
    let desk = Desk::new(&file, &card);
    let plan = desk.plan();
    // The calibration is that of the same radio.
    let SettingsChoice::Whole {
        take: true,
        is_same_radio: true,
    } = plan.settings()
    else {
        panic!("{:?}", plan.settings());
    };
    assert_eq!(desk.write(&plan), file);

    // Those in the file can be damaged too.
    let desk = Desk::new(&card, &file);
    let plan = desk.plan();
    assert!(matches!(plan.settings(), SettingsChoice::Damaged));
    assert_eq!(changes(&plan), [""; 0]);
}

#[test]
fn the_simulated_radio_decides_about_new_settings() {
    let desk = usual(1);
    let plan = desk.plan();
    let before = read(&desk.path("card"));
    let refuse: &RadioTrial = &|_| Ok(None);
    let outcome = desk.try_to_write(&plan, Some(refuse)).unwrap();
    assert_eq!(outcome, CardOutcome::SettingsRefused);
    let change: &RadioTrial = &|bytes| {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        Ok(Some(
            text.replace("beepVolume: 4", "beepVolume: 3").into_bytes(),
        ))
    };
    let outcome = desk.try_to_write(&plan, Some(change)).unwrap();
    let CardOutcome::SettingsNotKept(changes) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(changes.len(), 1);
    let broken: &RadioTrial = &|_| Err("no simulator".into());
    assert!(desk.try_to_write(&plan, Some(broken)).is_err());
    assert_eq!(read(&desk.path("card")), before);
    assert!(desk.radio_backups().all().unwrap().is_empty());
    let keep: &RadioTrial = &|bytes| Ok(Some(bytes.to_vec()));
    desk.try_to_write(&plan, Some(keep)).unwrap();
    assert_eq!(
        read(&desk.path("card"))["RADIO/radio.yml"],
        radio("t15", 1, 4)
    );
    // Without new settings there is nothing to try.
    let desk = usual(2);
    let panics: &RadioTrial = &|_| panic!("a trial");
    desk.try_to_write(&desk.plan(), Some(panics)).unwrap();
}

#[test]
fn leaves_a_card_alone_that_changed_or_was_interrupted() {
    let desk = usual(1);
    let plan = desk.plan();
    let radio_yml = desk.path("card/RADIO/radio.yml");
    fs::write(&radio_yml, radio("t15", 1, 3)).unwrap();
    let before = read(&desk.path("card"));
    let result = desk.try_to_write(&plan, None);
    let is_changed = |result| {
        matches!(
            result,
            Err(Error::Change(tx_workshop_card::Error::Changed(_)))
        )
    };
    assert!(is_changed(result));
    assert_eq!(read(&desk.path("card")), before);
    // A new model at a place that was free.
    let plan = desk.plan();
    fs::write(desk.path("card/MODELS/model3.yml"), model("New", "")).unwrap();
    assert!(is_changed(desk.try_to_write(&plan, None)));

    let plan = desk.plan();
    let before = read(&desk.path("card"));
    let mut cancel = |steps: tx_workshop_card::Steps| match steps.done > 0 {
        true => ControlFlow::Break(()),
        false => ControlFlow::Continue(()),
    };
    let backups = desk.radio_backups();
    let result = plan.write(&desk.path("backups"), &backups, None, &mut cancel);
    let cancelled = tx_workshop_card::Error::Cancelled;
    assert_eq!(result.unwrap_err().to_string(), cancelled.to_string());
    assert_eq!(read(&desk.path("card")), before);

    fs::create_dir(desk.path("card/.tx-workshop")).unwrap();
    let plan = || CardPlan::new(&desk.file, &desk.path("card"));
    let interrupted = Err(tx_workshop_card::Error::Interrupted.to_string());
    assert_eq!(plan().map(|_| ()).map_err(|e| e.to_string()), interrupted);
    tx_workshop_card::recover(&desk.path("card"), &desk.path("backups")).unwrap();
    plan().unwrap();
}

#[test]
fn chooses_places_for_models() {
    let card = files(&[
        ("RADIO/radio.yml", radio("t15", 1, 2)),
        ("MODELS/model1.yml", model("A", "")),
        ("MODELS/model2.yml", model("B", "")),
        ("MODELS/model3.yml", model("B", "x: 1\n")),
        ("MODELS/model5.yml", model("C", "")),
        ("MODELS/model1.txt", "=A\n".into()),
    ]);
    let file = files(&[
        ("RADIO/radio.yml", radio("t15", 1, 2)),
        ("MODELS/model2.yml", model("B", "x: 2\n")),
        // Two on the card have this name, and one is taken.
        ("MODELS/model1.yml", model("B", "x: 3\n")),
        ("MODELS/model4.yml", model("C", "x: 4\n")),
        ("MODELS/model9.yml", model("", "")),
    ]);
    let desk = Desk::new(&file, &card);
    let mut plan = desk.plan();
    let expected = [
        Destination::New,
        to("model2.yml"),
        to("model5.yml"),
        Destination::New,
    ];
    assert_eq!(destinations(&plan), expected);
    let expected = [
        "!MODELS/model2.yml",
        "+MODELS/model4.yml",
        "!MODELS/model5.yml",
        "+MODELS/model9.yml",
    ];
    assert_eq!(changes(&plan), expected);

    assert!(
        plan.set_destination("model1.yml", to("MODEL2.yml"))
            .is_err()
    );
    assert!(
        plan.set_destination("model1.yml", to("model7.yml"))
            .is_err()
    );
    assert!(
        plan.set_destination("model7.yml", Destination::New)
            .is_err()
    );
    assert!(plan.set_removed("model7.yml", true).is_err());
    // The one that the radio starts with, with its checklist.
    plan.set_destination("model1.yml", to("model1.yml"))
        .unwrap();
    plan.set_removed("model3.yml", true).unwrap();
    let changed = changes(&plan);
    assert!(changed.contains(&"-MODELS/model1.txt".to_owned()));
    assert!(changed.contains(&"-MODELS/model3.yml".to_owned()));
    assert_eq!(plan.preview().unwrap().starts_with.unwrap().name, "B");
    desk.write(&plan);
}

#[test]
fn the_radio_always_starts_with_a_model_that_is_there() {
    let desk = usual(2);
    let mut plan = desk.plan();
    plan.set_destination("model1.yml", Destination::LeaveOut)
        .unwrap();
    plan.set_destination("model2.yml", to("model2.yml"))
        .unwrap();
    plan.set_removed("model1.yml", true).unwrap();
    // The one that is selected in the file doesn't go to the card either.
    let preview = plan.preview().unwrap();
    assert_eq!(preview.starts_with.unwrap().file, "model2.yml");
    let after = desk.write(&plan);
    let expected = radio("t15", 1, 2).replace("model1", "model2");
    assert_eq!(after["RADIO/radio.yml"], expected);

    // The radio itself has to deal with one that was missing before.
    fs::remove_file(desk.path("card/MODELS/model2.yml")).unwrap();
    let mut plan = desk.plan();
    for file in ["model1.yml", "model2.yml"] {
        plan.set_destination(file, Destination::LeaveOut).unwrap();
    }
    assert_eq!(plan.preview().unwrap().starts_with, None);
    assert_eq!(changes(&plan), [""; 0]);
}

#[test]
fn asks_about_pictures_that_differ() {
    let card = files(&[
        ("RADIO/radio.yml", radio("t15", 1, 2)),
        ("MODELS/model1.yml", model("A", &picture("Same.png"))),
        ("MODELS/model2.yml", model("B", &picture("other.png"))),
        ("IMAGES/SAME.PNG", "old".into()),
        ("IMAGES/other.png", "old".into()),
        ("IMAGES/third.png", "same".into()),
    ]);
    let file = files(&[
        ("RADIO/radio.yml", radio("t15", 1, 2)),
        ("MODELS/model3.yml", model("C", &picture("same.png"))),
        ("MODELS/model4.yml", model("D", &picture("free.png"))),
        ("MODELS/model5.yml", model("E", &picture("third.png"))),
        ("MODELS/model2.yml", model("B", &picture("other.png"))),
        ("IMAGES/same.png", "new".into()),
        ("IMAGES/free.png", "new".into()),
        ("IMAGES/third.png", "same".into()),
        ("IMAGES/other.png", "new".into()),
    ]);
    let desk = Desk::new(&file, &card);
    let mut plan = desk.plan();
    let choice = |name: &str, shown_by: &[&str]| PictureChoice {
        name: name.to_owned(),
        shown_by: shown_by.iter().map(|name| name.to_string()).collect(),
        replace: shown_by.is_empty(),
    };
    let expected = [choice("other.png", &[]), choice("same.png", &["A"])];
    assert_eq!(plan.preview().unwrap().pictures, expected);
    let pictures = |plan: &CardPlan| {
        let mut changes = changes(plan);
        changes.retain(|change| change.contains("IMAGES"));
        changes
    };
    let expected = ["+IMAGES/free.png", "!IMAGES/other.png"];
    assert_eq!(pictures(&plan), expected);
    plan.replace_picture("same.png", true);
    plan.replace_picture("other.png", false);
    assert_eq!(pictures(&plan), ["!IMAGES/SAME.PNG", "+IMAGES/free.png"]);
    assert_eq!(desk.write(&plan)["IMAGES/SAME.PNG"], "new");
}

#[test]
fn restores_the_order_of_labels_only_with_all_models() {
    let desk = usual(1);
    let mut plan = desk.plan();
    let is_changed = |plan: &CardPlan| changes(plan).contains(&"!MODELS/labels.yml".to_owned());
    assert!(!is_changed(&plan));
    plan.set_removed("model2.yml", true).unwrap();
    assert!(is_changed(&plan));
    let after = desk.write(&plan);
    assert_eq!(after["MODELS/labels.yml"], labels(&["Water", "Air"]));
    assert!(!after.contains_key("MODELS/model3.yml"));
}

#[test]
fn warns_of_other_versions_and_transmitters() {
    let with = |version: &str, module: &str| {
        let radio = radio("t15", 1, 2).replace("3.1.0", version);
        format!("{radio}internalModule: {module}\n")
    };
    let module = "moduleData:\n  0:\n    type: TYPE_CROSSFIRE\n";
    let card = files(&[("RADIO/radio.yml", with("2.12.1", "TYPE_MULTIMODULE"))]);
    let file = files(&[
        ("RADIO/radio.yml", with("3.1.0", "TYPE_CROSSFIRE")),
        ("MODELS/model1.yml", model("A", module)),
        ("MODELS/model2.yml", model("B", "")),
    ]);
    let desk = Desk::new(&file, &card);
    let mut plan = desk.plan();
    assert_eq!(plan.versions(), (Some("3.1.0"), Some("2.12.1")));
    assert!(plan.is_from_newer_version());
    assert!(!Desk::new(&card, &file).plan().is_from_newer_version());
    // The file has a radio with another transmitter, so taking its settings helps.
    assert!(plan.preview().unwrap().other_transmitter.is_empty());
    let SettingsChoice::Changes(changes) = plan.settings() else {
        panic!();
    };
    for index in 0..changes.len() {
        plan.take_setting(index, false).unwrap();
    }
    let other = plan.preview().unwrap().other_transmitter;
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].name, "A");
}

/// Numbers that look random, the same ones each time.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 8) as usize % end
    }

    fn pick<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.below(all.len())]
    }

    /// A card or a file with some models, checklists and pictures.
    fn files(&mut self, unit: u32) -> Files {
        let mut files = files(&[("RADIO/radio.yml", radio("t15", unit, self.below(4) as u32))]);
        for _ in 0..self.below(6) {
            let number = self.below(6) + 1;
            let name = self.pick(&["A", "a", "A B", "A_B", "model2", "", "C"]);
            let more = match self.below(2) {
                0 => String::new(),
                _ => picture(self.pick(&["a.png", "b.png"])),
            };
            let more = format!("{more}new: {}\n", self.below(3));
            files.insert(format!("MODELS/model{number}.yml"), model(name, &more));
        }
        for _ in 0..self.below(6) {
            let name = self.pick(&["a", "a_b", "A B", "model1", "model2", "model3", "c"]);
            let text = format!("={}\n", self.below(3));
            let path = format!("MODELS/{name}.txt");
            let is_there = |other: &String| other.eq_ignore_ascii_case(&path);
            if !files.keys().any(is_there) {
                files.insert(path, text);
            }
        }
        for name in ["a.png", "b.png"] {
            if self.below(2) == 0 {
                files.insert(format!("IMAGES/{name}"), format!("{}", self.below(2)));
            }
        }
        files
    }
}

/// The name of each model on a card and the checklist that a radio shows for it.
fn on_a_radio(card: &Card) -> BTreeMap<String, (String, Option<String>)> {
    let text = |file: &str| {
        let path = card.checklist(file).unwrap();
        path.map(|path| fs::read_to_string(path).unwrap())
    };
    let models = card.models().unwrap().into_iter();
    models
        .map(|model| {
            let text = text(&model.file);
            (model.file, (model.name, text))
        })
        .collect()
}

#[test]
fn every_model_keeps_what_it_had_whatever_goes_where() {
    let seeds = match std::env::var("SEEDS") {
        Ok(seeds) => seeds.parse().unwrap(),
        Err(_) => 8,
    };
    for seed in 1..=seeds {
        println!("seed {seed}");
        let mut random = Random(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed));
        let unit = 1 + random.below(2) as u32;
        let desk = Desk::new(&random.files(1), &random.files(unit));
        fs::create_dir_all(desk.path("card/MODELS")).unwrap();
        let card = Card::open(desk.path("card")).unwrap();
        let (before, in_file) = (on_a_radio(&card), on_a_radio(desk.file.card()));
        let mut plan = desk.plan();
        let models = plan.models().to_vec();
        for FileModel { file, .. } in &models {
            let destination = match random.below(6) {
                0 => Destination::LeaveOut,
                1 => Destination::New,
                2 if !before.is_empty() => {
                    to(before.keys().nth(random.below(before.len())).unwrap())
                }
                _ => continue,
            };
            // Not when another one goes there.
            let _ = plan.set_destination(file, destination);
        }
        for file in before.keys() {
            plan.set_removed(file, random.below(4) == 0).unwrap();
        }
        plan.set_starts_with_files_model(random.below(2) == 0);
        let preview = plan.preview().unwrap();
        desk.write(&plan);

        let after = on_a_radio(&card);
        let replaced: Vec<_> = (destinations(&plan).into_iter())
            .filter_map(|destination| match destination {
                Destination::Replace(file) => Some(file),
                _ => None,
            })
            .collect();
        let mut new = after.clone();
        for (file, model) in &before {
            if !replaced.contains(file) && !plan.is_removed(file) {
                assert_eq!(new.remove(file).as_ref(), Some(model), "{file}");
            }
        }
        for model in plan.models() {
            let (name, text) = &in_file[&model.file];
            let is_new = |(file, (other, other_text)): (&String, &(String, Option<String>))| {
                let is_in = |models: &[CardModel]| models.iter().any(|it| it.file == *file);
                let is_text = match text {
                    None => other_text.is_some() == is_in(&preview.kept_checklists),
                    Some(_) => text == other_text || is_in(&preview.lost_checklists),
                };
                name == other && is_text
            };
            let place = match &model.destination {
                Destination::LeaveOut => continue,
                Destination::New => {
                    let mut new = new.iter();
                    let place = new.find(|it| !replaced.contains(it.0) && is_new(*it));
                    place.map(|(file, _)| file.clone())
                }
                Destination::Replace(file) => {
                    let place = new.get_key_value(file).filter(|it| is_new(*it));
                    place.map(|(file, _)| file.clone())
                }
            };
            let place = place.unwrap_or_else(|| panic!("{model:?} isn't in {new:?}"));
            new.remove(&place);
        }
        assert!(new.is_empty(), "{new:?}");
        if let Some(start) = preview.starts_with {
            assert_eq!(after[&start.file].0, start.name);
            let settings = card.radio_settings().unwrap();
            assert_eq!(settings.selected_model(), Some(&*start.file));
        }
        let settings = fs::read_to_string(desk.path("card/RADIO/radio.yml")).unwrap();
        assert!(settings.contains(&format!("mid: {unit}\n")));
        assert!(settings.contains(&format!("OWNER{unit}\"\n")));
    }
}
