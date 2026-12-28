// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use std::fs;
use std::path::PathBuf;

use tx_workshop_model::*;

const RADIO: &str = "checksum: 12345\nsemver: 3.1.0\nboard: t15\ninternalModule: TYPE_CROSSFIRE\n\
                     templateSetup: 17\ncurrModelFilename: \"model1.yml\"\n";
const GLIDER: &str = r#"semver: 3.1.0
header:
   name: "Glider"
   modelId:
      0:
         val: 1
timers:
   0:
      start: 60
      value: 25
telemetrySensors:
   0:
      id1:
         persistentValue: 300
      label: "mAh"
      type: TYPE_CALCULATED
      persistent: 1
moduleData:
   0:
      type: TYPE_CROSSFIRE
futureSetting: 5
"#;

struct Folder(PathBuf);

impl Folder {
    /// A card with models 1, 2 and 5.
    fn new(name: &str) -> (Card, Folder) {
        let folder = std::env::temp_dir().join(format!("txw-models-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for inside in ["RADIO", "MODELS"] {
            fs::create_dir_all(folder.join(inside)).unwrap();
        }
        let folder = Folder(folder);
        folder.write("../RADIO/radio.yml", RADIO);
        folder.write("labels.yml", "Labels: \n");
        folder.write("model1.yml", &GLIDER.replace("val: 1", "val: 0"));
        folder.write("model2.yml", GLIDER);
        folder.write(
            "model5.yml",
            &GLIDER.replace("TYPE_CROSSFIRE", "TYPE_GHOST"),
        );
        (Card::open(&folder.0).unwrap(), folder)
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.join("MODELS").join(file)
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.path(file), text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn new(name: &str) -> NewModel {
    NewModel {
        name: name.to_owned(),
        has_internal_module: false,
    }
}

fn copy(name: &str) -> ModelCopy {
    ModelCopy {
        name: name.to_owned(),
        has_new_receivers: false,
        resets_values: false,
    }
}

#[test]
fn creates_a_model_in_the_channel_order_of_the_radio() {
    let (card, folder) = Folder::new("create");
    assert_eq!(card.next_model_name().unwrap(), "MODEL03");
    assert!(card.create_model(&new("")).is_err());
    assert!(card.create_model(&new("A name that is too long")).is_err());
    assert_eq!(card.create_model(&new("Trainer")).unwrap(), "model3.yml");
    let model = Model::open(folder.path("model3.yml")).unwrap();
    assert_eq!(model.name(), "Trainer");
    assert_eq!(model.firmware_version().unwrap(), "3.1.0");
    let names: Vec<_> = (0..5).map(|input| model.input_name(input)).collect();
    assert_eq!(names, ["Thr", "Ail", "Ele", "Rud", ""]);
    let lines = model.input_lines();
    let sources: Vec<_> = lines.iter().map(|line| line.source.to_string()).collect();
    assert_eq!(sources, ["Thr", "Ail", "Ele", "Rud"]);
    let mixes = model.mixes();
    let mixes: Vec<_> = mixes
        .iter()
        .map(|m| (m.channel, m.source.to_string()))
        .collect();
    let expected = [0, 1, 2, 3].map(|n| (Some(n), format!("I{n}")));
    assert_eq!(mixes, expected);
    let hardware = card.radio_settings().unwrap().hardware().clone();
    let checks = model.checks(&hardware).switches;
    assert!(checks.contains(&(CheckedSwitch::Switch(SwitchLetter::A), Some(Position::Up))));
    assert!(checks.contains(&(CheckedSwitch::Button(1), Some(Position::Down))));
    assert!(checks.contains(&(CheckedSwitch::Button(2), Some(Position::Up))));
    assert_eq!(model.module(Module::Internal).kind, ModuleKind::Off);
    // The radio's settings and index stay as they are.
    assert_eq!(folder.read("../RADIO/radio.yml"), RADIO);
    assert_eq!(folder.read("labels.yml"), "Labels: \n");
}

#[test]
fn a_new_model_can_use_the_internal_module() {
    let (card, folder) = Folder::new("module");
    let changes = NewModel {
        has_internal_module: true,
        ..new("Sender")
    };
    let file = card.create_model(&changes).unwrap();
    let module = Model::open(folder.path(&file))
        .unwrap()
        .module(Module::Internal);
    assert_eq!(module.kind, ModuleKind::Known(ModuleType::Crossfire));
    // Models 1 and 2 use 0 and 1.
    assert_eq!(module.receiver, 2);

    let settings = RADIO.replace("TYPE_CROSSFIRE", "TYPE_NONE");
    folder.write("../RADIO/radio.yml", &settings);
    assert!(card.create_model(&changes).is_err());
}

#[test]
fn does_not_take_over_a_forgotten_checklist() {
    let (card, folder) = Folder::new("forgotten");
    folder.write("model3.txt", "=Propeller\n");
    folder.write("MODEL4.YML", GLIDER);
    assert_eq!(card.create_model(&new("New")).unwrap(), "model6.yml");
}

#[test]
fn copies_everything_but_the_name() {
    let (card, folder) = Folder::new("copy");
    folder.write("Glider.txt", "=Wings\n");
    assert_eq!(
        card.copy_model("model2.yml", &copy("Two")).unwrap(),
        "model3.yml"
    );
    assert_eq!(folder.read("model3.yml"), GLIDER.replace("Glider", "Two"));
    assert_eq!(folder.read("model3.txt"), "=Wings\n");
    assert_eq!(folder.read("model2.yml"), GLIDER);
    // The checklist that the radio shows, also if there are others.
    fs::remove_file(folder.path("Glider.txt")).unwrap();
    folder.write("GLIDER.TXT", "=Rudder\n");
    folder.write("model2.txt", "=Old\n");
    let file = card.copy_model("model2.yml", &copy("Three")).unwrap();
    assert_eq!(folder.read(&file.replace("yml", "txt")), "=Rudder\n");
    assert!(card.copy_model("model9.yml", &copy("Nine")).is_err());
    assert!(card.copy_model("../RADIO/radio.yml", &copy("No")).is_err());
}

#[test]
fn finds_the_checklist_that_the_radio_shows() {
    let (card, folder) = Folder::new("checklist");
    folder.write("model1.yml", &GLIDER.replace("Glider", "My Glider"));
    folder.write("notes.yml", GLIDER);
    let models = ["model1.yml", "model2.yml", "model5.yml"];
    assert_eq!(card.numbered_model_files().unwrap(), models);
    // As the simulated T15, GX12 and X9E do (2026-12-28).
    let shown = |file| {
        let path = card.checklist(file).unwrap()?;
        Some(path.file_name()?.to_str()?.to_owned())
    };
    assert_eq!(shown("model1.yml"), None);
    for name in ["model1.txt", "my_glider.txt", "My Glider.txt"] {
        folder.write(name, "=Wings\n");
        assert_eq!(shown("model1.yml").as_deref(), Some(name));
    }
    assert!(card.checklist("model9.yml").is_err());
    folder.write("model5.yml", "header:\n   name: \"\"\n");
    folder.write(".txt", "=Nothing\n");
    assert_eq!(shown("model5.yml"), None);
    // Companion writes these for models without a checklist.
    folder.write("My Glider.txt", "\0");
    assert_eq!(shown("model1.yml"), None);
    folder.write("My Glider.txt", "=Wings\n");

    // Not on a card, but in a folder of the app.
    card.set_checklists_by_file(true).unwrap();
    assert_eq!(shown("model1.yml").as_deref(), Some("model1.txt"));
    card.set_checklists_by_file(false).unwrap();
    assert_eq!(shown("model1.yml").as_deref(), Some("My Glider.txt"));
    assert!(!folder.path(".checklists-by-file").exists());
}

#[test]
fn a_copy_can_have_its_own_receiver_and_start_anew() {
    let (card, folder) = Folder::new("receiver");
    let changes = ModelCopy {
        has_new_receivers: true,
        resets_values: true,
        ..copy("Two")
    };
    let file = card.copy_model("model2.yml", &changes).unwrap();
    let expected = [
        ("Glider", "Two"),
        ("val: 1", "val: 2"),
        ("value: 25", "value: 0"),
        ("persistentValue: 300", "persistentValue: 0"),
    ];
    let expected = (expected.iter()).fold(GLIDER.to_owned(), |t, (a, b)| t.replace(a, b));
    assert_eq!(folder.read(&file), expected);

    let same = card.copy_model("model2.yml", &copy("Same")).unwrap();
    let module = Model::open(folder.path(&same))
        .unwrap()
        .module(Module::Internal);
    let others = card.models_with_same_receiver(&same, &module).unwrap();
    // Model 5 has another type of module.
    let others: Vec<_> = others.into_iter().map(|model| model.file).collect();
    assert_eq!(others, ["model2.yml"]);
    assert_eq!(card.free_receiver(&same, &module).unwrap(), Some(3));
}

#[test]
fn deletes_a_model_so_that_it_can_come_back() {
    let (card, folder) = Folder::new("delete");
    assert!(card.deleted_models().unwrap().is_empty());
    assert!(card.delete_model("model1.yml").is_err());
    assert!(card.delete_model("MODEL1.yml").is_err());
    assert!(card.delete_model("model9.yml").is_err());
    folder.write("model2.txt", "=Wings\n");
    card.delete_model("model2.yml").unwrap();
    assert_eq!(card.model_files().unwrap(), ["model1.yml", "model5.yml"]);
    assert!(!folder.path("model2.txt").exists());

    // Another one with the same number doesn't replace it.
    folder.write("model2.yml", &GLIDER.replace("Glider", "Second"));
    card.delete_model("model2.yml").unwrap();
    let deleted = card.deleted_models().unwrap();
    let names: Vec<_> = deleted.iter().map(|model| model.name.as_str()).collect();
    assert_eq!(names, ["Second", "Glider"]);

    assert_eq!(card.restore_model("model2.yml").unwrap(), "model2.yml");
    assert_eq!(folder.read("model2.yml"), GLIDER);
    assert_eq!(folder.read("model2.txt"), "=Wings\n");
    // Its number is taken by now.
    assert_eq!(card.restore_model("model2-2.yml").unwrap(), "model3.yml");
    assert!(card.deleted_models().unwrap().is_empty());
    assert!(card.restore_model("model2.yml").is_err());
}

#[test]
fn some_radios_number_their_models() {
    let (card, folder) = Folder::new("numbered");
    let settings = RADIO.replace("currModelFilename: \"model1.yml\"", "currModel: 0");
    let settings = settings.replace("board: t15", "board: gx12");
    folder.write("../RADIO/radio.yml", &settings);
    for number in ["1", "2", "5"] {
        fs::remove_file(folder.path(&format!("model{number}.yml"))).unwrap();
    }
    folder.write("model00.yml", GLIDER);
    // As a simulated GX12 names its second model (2026-12-27).
    assert_eq!(card.next_model_name().unwrap(), "MODEL02");
    assert_eq!(card.create_model(&new("New")).unwrap(), "model01.yml");
    let copied = card.copy_model("model00.yml", &copy("Copy")).unwrap();
    assert_eq!(copied, "model02.yml");
    // This one is selected.
    assert!(card.delete_model("model00.yml").is_err());
    card.delete_model("model01.yml").unwrap();
    assert_eq!(card.restore_model("model01.yml").unwrap(), "model01.yml");
    // The radio's own names are one ahead of its files.
    folder.write("model00.yml", &GLIDER.replace("Glider", "MODEL01"));
    folder.write("MODEL01.txt", "=Wings\n");
    card.delete_model("model01.yml").unwrap();
    assert_eq!(folder.read("MODEL01.txt"), "=Wings\n");
    // Neither does a copy give another model a checklist.
    folder.write("model01.yml", &GLIDER.replace("Glider", "MODEL02"));
    fs::remove_file(folder.path("model02.yml")).unwrap();
    let copied = card.copy_model("model00.yml", &copy("Other")).unwrap();
    assert_eq!(copied, "model02.yml");
    assert_eq!(folder.read("Other.txt"), "=Wings\n");
    assert!(!folder.path("model02.txt").exists());
    // In a folder of the app, each has the one with its file's name.
    card.set_checklists_by_file(true).unwrap();
    fs::remove_file(folder.path("model02.yml")).unwrap();
    folder.write("model00.txt", "=Rudder\n");
    assert_eq!(
        card.copy_model("model00.yml", &copy("Other")).unwrap(),
        "model02.yml"
    );
    assert_eq!(folder.read("model02.txt"), "=Rudder\n");
    card.set_checklists_by_file(false).unwrap();
    for number in 3..60 {
        folder.write(&format!("model{number:02}.yml"), GLIDER);
    }
    folder.write("model01.yml", GLIDER);
    assert!(card.create_model(&new("One too many")).is_err());
    assert!(card.next_model_name().is_err());
}

#[test]
fn leaves_cards_of_unknown_radios_alone() {
    let (card, folder) = Folder::new("other");
    let settings = RADIO.replace("currModelFilename: \"model1.yml\"\n", "");
    folder.write("../RADIO/radio.yml", &settings);
    assert!(card.create_model(&new("New")).is_err());
    assert!(card.delete_model("model2.yml").is_err());
}
