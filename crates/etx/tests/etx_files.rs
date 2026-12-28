// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio, a simulator or another program.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use tempfile::TempDir;
use tx_workshop_etx::{DiskState, Error, EtxFile};
use tx_workshop_model::{Card, ModelCopy, ModelOrder, NewModel};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const RADIO: &str = "semver: 3.1.0\nboard: t15\ncurrModelFilename: \"model1.yml\"\n";
const LABELS: &str = "Labels:\n  Wings:\nSort: 1\n";

fn model(name: &str, picture: &str) -> String {
    format!("semver: 3.1.0\nheader:\n   name: \"{name}\"\n   bitmap: \"{picture}\"\nnew: 5\n")
}

/// Like a file from another program: two models, one with a picture and a
/// checklist, and something that nothing here knows.
fn usual() -> Vec<(&'static str, String)> {
    vec![
        ("RADIO/radio.yml", RADIO.to_owned()),
        ("MODELS/model1.yml", model("My Plane", "plane.png")),
        ("MODELS/model4.yml", model("Boat", "")),
        ("MODELS/labels.yml", LABELS.to_owned()),
        ("MODELS/my_plane.txt", "=Wings\n".to_owned()),
        ("IMAGES/plane.png", "a picture".to_owned()),
        ("EXTRA/notes.txt", "mine".to_owned()),
    ]
}

/// Names that end in a slash become folders.
fn zip(files: &[(&str, String)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let date = zip::DateTime::from_date_and_time(2026, 5, 4, 3, 2, 6).unwrap();
    let options = SimpleFileOptions::default().last_modified_time(date);
    for (name, text) in files {
        if name.ends_with('/') {
            writer.add_directory(*name, options).unwrap();
        } else {
            writer.start_file(*name, options).unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

fn unzip(path: &Path) -> BTreeMap<String, String> {
    let mut zip = ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut files = BTreeMap::new();
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        files.insert(file.name().unwrap().to_string(), text);
    }
    files
}

/// A folder on the computer, and the app's own for working folders.
struct Desk {
    folder: TempDir,
    work: TempDir,
}

impl Desk {
    fn new() -> Desk {
        Desk {
            folder: tempfile::tempdir().unwrap(),
            work: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn open(&self, files: &[(&str, String)]) -> EtxFile {
        self.open_bytes(&zip(files)).unwrap()
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<EtxFile, Error> {
        fs::write(self.path("a.etx"), bytes).unwrap();
        EtxFile::open(self.path("a.etx"), self.work.path())
    }

    /// Saves the file and opens it again. Returns what is in it.
    fn saved(&self, file: &mut EtxFile) -> BTreeMap<String, String> {
        file.save().unwrap();
        assert!(!file.has_changes().unwrap());
        let path = file.path().unwrap();
        let again = EtxFile::open(path, self.work.path()).unwrap();
        assert!(!again.has_changes().unwrap());
        unzip(path)
    }

    /// A card with these files.
    fn card(&self, files: &[(&str, String)]) -> Card {
        let folder = self.path("card");
        for (name, text) in files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Card::open(folder).unwrap()
    }

    /// A copy of a working folder, as for a simulated radio.
    fn copy_of(&self, file: &EtxFile) -> Card {
        let folder = file.card().folder();
        let mut copy = Vec::new();
        for name in ["RADIO", "MODELS", "IMAGES"] {
            for entry in fs::read_dir(folder.join(name)).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(folder).unwrap().to_str().unwrap();
                copy.push((name.to_owned(), fs::read_to_string(&path).unwrap()));
            }
        }
        let copy = copy.iter().map(|(name, text)| (&**name, text.clone()));
        self.card(&copy.collect::<Vec<_>>())
    }

    /// The working folders that are there.
    fn work_folders(&self) -> usize {
        fs::read_dir(self.work.path()).unwrap().count()
    }
}

fn edit(file: &EtxFile, path: &str, text: &str) {
    fs::write(file.card().folder().join(path), text).unwrap();
}

fn copy(name: &str) -> ModelCopy {
    ModelCopy {
        name: name.to_owned(),
        has_new_receivers: false,
        resets_values: false,
    }
}

/// The checklist that belongs to each model, by its file.
fn checklists(card: &Card) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    for file in card.numbered_model_files().unwrap() {
        if let Some(path) = card.checklist(&file).unwrap() {
            all.insert(file, fs::read_to_string(path).unwrap());
        }
    }
    all
}

/// The checklists that a radio shows with these files on its card.
fn on_a_radio(files: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let desk = Desk::new();
    let files: Vec<_> = (files.iter())
        .map(|(name, text)| (name.as_str(), text.clone()))
        .collect();
    checklists(&desk.card(&files))
}

fn pairs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    let pairs = pairs.iter();
    pairs
        .map(|(file, text)| (file.to_string(), text.to_string()))
        .collect()
}

fn names(files: &BTreeMap<String, String>) -> Vec<&str> {
    files.keys().map(String::as_str).collect()
}

#[test]
fn opens_a_file_as_a_card_and_leaves_it_alone() {
    let desk = Desk::new();
    let mut file = desk.open(&usual());
    let before = fs::read(desk.path("a.etx")).unwrap();
    let card = file.card();
    assert_eq!(card.open_selected_model().unwrap().name(), "My Plane");
    let list = card.model_list().unwrap();
    let models: Vec<_> = list.models.iter().map(|model| &*model.name).collect();
    assert_eq!(models, ["My Plane", "Boat"]);
    assert_eq!(list.labels, ["Wings"]);
    assert_eq!(list.order, ModelOrder::NameUp);
    assert!(file.missing_pictures().unwrap().is_empty());

    assert!(!file.has_changes().unwrap());
    assert_eq!(file.check_disk().unwrap(), DiskState::Same);
    file.save().unwrap();
    edit(&file, "MODELS/model4.yml", &model("Ship", ""));
    assert!(file.has_changes().unwrap());
    assert_eq!(fs::read(desk.path("a.etx")).unwrap(), before);
    assert_eq!(fs::read_dir(desk.folder.path()).unwrap().count(), 1);

    assert_eq!(desk.work_folders(), 1);
    drop(file);
    assert_eq!(desk.work_folders(), 0);
}

#[test]
fn saves_everything_back_with_only_the_change() {
    let desk = Desk::new();
    let mut file = desk.open(&usual());
    edit(&file, "MODELS/model4.yml", &model("Ship", ""));
    // Not part of the file.
    edit(&file, "MODELS/model4.yml.tmp", "half");
    edit(&file, "MODELS/.DS_Store", "");
    let mut expected: BTreeMap<_, _> = usual()
        .into_iter()
        .map(|(name, text)| (name.to_owned(), text))
        .collect();
    expected.insert("MODELS/model4.yml".to_owned(), model("Ship", ""));
    assert_eq!(desk.saved(&mut file), expected);
    assert_eq!(fs::read_dir(desk.folder.path()).unwrap().count(), 1);

    let mut zip = ZipArchive::new(fs::File::open(desk.path("a.etx")).unwrap()).unwrap();
    for index in 0..zip.len() {
        let entry = zip.by_index(index).unwrap();
        let is_changed = entry.name().unwrap() == "MODELS/model4.yml";
        // The others keep their dates.
        assert_eq!(
            entry.last_modified().unwrap().year() == 2026
                && entry.last_modified().unwrap().month() == 5,
            !is_changed
        );
    }
}

#[test]
fn leaves_out_what_only_a_deleted_model_had() {
    let desk = Desk::new();
    let mut files = usual();
    files[0].1 = RADIO.replace("model1", "model4");
    let mut file = desk.open(&files);
    file.card().delete_model("model1.yml").unwrap();
    let saved = desk.saved(&mut file);
    let rest = [
        "EXTRA/notes.txt",
        "MODELS/labels.yml",
        "MODELS/model4.yml",
        "RADIO/radio.yml",
    ];
    assert_eq!(names(&saved), rest);

    // It comes back with everything, also after saving.
    file.card().restore_model("model1.yml").unwrap();
    assert_eq!(names(&desk.saved(&mut file)).len(), files.len());
    edit(&file, "MODELS/model1.yml", &model("My Plane", "other.png"));
    assert_eq!(file.missing_pictures().unwrap(), ["other.png"]);
    let saved = desk.saved(&mut file);
    assert!(!names(&saved).iter().any(|name| name.starts_with("IMAGES")));
}

#[test]
fn a_checklist_follows_its_model() {
    let desk = Desk::new();
    let mut file = desk.open(&usual());
    let copied = file.card().copy_model("model1.yml", &copy("Copy")).unwrap();
    assert_eq!(copied, "model2.yml");
    for (name, own) in [("Big Red Plane", "big_red_plane.txt"), ("Red", "red.txt")] {
        edit(&file, "MODELS/model1.yml", &model(name, "plane.png"));
        let saved = desk.saved(&mut file);
        let texts = names(&saved)
            .into_iter()
            .filter(|name| name.ends_with(".txt"));
        let mut expected = vec!["EXTRA/notes.txt".to_owned(), "MODELS/copy.txt".to_owned()];
        expected.push(format!("MODELS/{own}"));
        expected.sort();
        assert_eq!(texts.collect::<Vec<_>>(), expected);
        let expected = pairs(&[("model1.yml", "=Wings\n"), ("model2.yml", "=Wings\n")]);
        assert_eq!(on_a_radio(&saved), expected);
        assert_eq!(checklists(file.card()), expected);
    }
}

#[test]
fn a_new_model_gets_nothing_from_a_deleted_one() {
    let desk = Desk::new();
    let mut files = usual();
    files[0].1 = RADIO.replace("model1", "model4");
    let new = NewModel {
        name: "Glider".to_owned(),
        has_internal_module: false,
    };
    for saves_between in [false, true] {
        let mut file = desk.open(&files);
        file.card().delete_model("model1.yml").unwrap();
        if saves_between {
            desk.saved(&mut file);
        }
        assert_eq!(file.card().create_model(&new).unwrap(), "model1.yml");
        assert_eq!(on_a_radio(&desk.saved(&mut file)), pairs(&[]));
        assert_eq!(
            file.card().restore_model("model1.yml").unwrap(),
            "model2.yml"
        );
        let expected = pairs(&[("model2.yml", "=Wings\n")]);
        assert_eq!(on_a_radio(&desk.saved(&mut file)), expected);
    }
}

#[test]
fn no_checklist_replaces_another() {
    let desk = Desk::new();
    let mut files: Vec<(&str, String)> = vec![("RADIO/radio.yml", RADIO.to_owned())];
    let models = [
        ("MODELS/model1.yml", "Same"),
        ("MODELS/model2.yml", "Same"),
        ("MODELS/model3.yml", ""),
        ("MODELS/model4.yml", "a/../../b"),
        ("MODELS/model5.yml", "My Plane"),
        ("MODELS/model6.yml", "A Boat"),
        // macOS has files of its own with such names.
        ("MODELS/model7.yml", "._Car"),
        ("MODELS/model8.yml", "Alone"),
        ("MODELS/model9.yml", "alone"),
    ];
    files.extend(models.map(|(file, name)| (file, model(name, "../RADIO/radio.yml"))));
    let checklists_there = [
        ("MODELS/model1.txt", "=One\n"),
        ("MODELS/model2.txt", "=Two\n"),
        ("MODELS/model3.txt", "=Three\n"),
        ("MODELS/model4.txt", "=Four\n"),
        ("MODELS/Slash.txt", "=Not a model's\n"),
        // The radio shows the first one.
        ("MODELS/My Plane.txt", "=Spaces\n"),
        ("MODELS/my_plane.txt", "=Lines\n"),
        ("MODELS/model5.txt", "=Never shown\n"),
        ("MODELS/A Boat.txt", "=Boat\n"),
        ("MODELS/model7.txt", "=Car\n"),
        ("MODELS/model8.txt", "=Eight\n"),
    ];
    files.extend(checklists_there.map(|(file, text)| (file, text.to_owned())));
    let shown = pairs(&[
        ("model1.yml", "=One\n"),
        ("model2.yml", "=Two\n"),
        ("model3.yml", "=Three\n"),
        ("model4.yml", "=Four\n"),
        ("model5.yml", "=Spaces\n"),
        ("model6.yml", "=Boat\n"),
        ("model7.yml", "=Car\n"),
        ("model8.yml", "=Eight\n"),
    ]);
    let mut file = desk.open(&files);
    assert!(!file.has_changes().unwrap());
    assert_eq!(checklists(file.card()), shown);
    edit(&file, "MODELS/labels.yml", LABELS);
    let saved = desk.saved(&mut file);
    assert_eq!(on_a_radio(&saved), shown);
    assert_eq!(saved["MODELS/a_boat.txt"], "=Boat\n");
    assert_eq!(saved["MODELS/my_plane.txt"], "=Spaces\n");
    // The files that belong to no model stay as well, some with another name.
    let mut texts: Vec<_> = saved
        .values()
        .filter(|text| text.starts_with('='))
        .collect();
    let mut before: Vec<_> = checklists_there.iter().map(|(_, text)| text).collect();
    texts.sort();
    before.sort();
    assert_eq!(texts, before);
    assert_eq!(names(&saved).len(), files.len() + 1);
}

#[test]
fn opens_a_zip_of_a_working_folder() {
    let desk = Desk::new();
    let mut files = usual();
    let first = desk.open(&files);
    for entry in fs::read_dir(first.card().folder().join("MODELS")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.starts_with('.') {
            let path = Box::leak(format!("MODELS/{name}").into_boxed_str());
            files.push((path, String::new()));
        }
    }
    assert_eq!(files.len(), usual().len() + 1);
    let mut file = desk.open(&files);
    let expected = pairs(&[("model1.yml", "=Wings\n")]);
    assert_eq!(checklists(file.card()), expected);
    edit(&file, "MODELS/model1.yml", &model("Red", ""));
    let saved = desk.saved(&mut file);
    assert_eq!(on_a_radio(&saved), expected);
    assert!(names(&saved).iter().all(|name| !name.contains("/.")));
}

#[test]
fn a_checklist_is_never_out_of_reach() {
    let desk = Desk::new();
    let files = [
        ("RADIO/radio.yml", RADIO.to_owned()),
        ("MODELS/model1.yml", model("Plane", "")),
        ("MODELS/model2.yml", model("Dummy", "")),
        ("MODELS/model4.yml", model("Ship", "")),
        ("MODELS/plane.txt", "=Plane\n".to_owned()),
        ("MODELS/ship.txt", "=Ship\n".to_owned()),
    ];
    let mut file = desk.open(&files);
    // Takes the name that the other one would have because of the third.
    edit(&file, "MODELS/model1.yml", &model("model4", ""));
    edit(&file, "MODELS/model2.yml", &model("SHIP", ""));
    let shown = on_a_radio(&desk.saved(&mut file));
    assert_eq!(shown["model1.yml"], "=Plane\n");
    assert_eq!(shown["model4.yml"], "=Ship\n");
}

#[test]
fn makes_room_for_a_models_checklist() {
    let desk = Desk::new();
    let mut files = usual();
    files.push(("MODELS/red.txt", "=Not a model's\n".to_owned()));
    let mut file = desk.open(&files);
    edit(&file, "MODELS/model1.yml", &model("Red", ""));
    let saved = desk.saved(&mut file);
    assert_eq!(saved["MODELS/red.txt"], "=Wings\n");
    assert_eq!(saved["MODELS/red-2.txt"], "=Not a model's\n");
}

/// Numbers that look random, but are the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (self.0 >> 33) as usize % sides
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.roll(from.len())]
    }
}

/// Does many things to files in a random order, and looks after each save whether
/// every model still has what belongs to it.
#[test]
fn keeps_models_and_checklists_together_whatever_happens() {
    // Copying a model waits for its file, so this takes some seconds.
    std::thread::scope(|scope| {
        for seed in 0..8 {
            scope.spawn(move || do_many_things(seed));
        }
    });
}

fn do_many_things(seed: u64) {
    const NAMES: [&str; 11] = [
        "My Plane",
        "my_plane",
        "Boat",
        "BOAT",
        "Red",
        "A.B",
        "MODEL01",
        "Two  Spaces",
        "_A__B",
        "A: B",
        "A? B",
    ];
    // Windows can't have a radio's card with the last two.
    let (names, last_text) = match cfg!(windows) {
        true => (&NAMES[..9], "MODELS/_a__b.txt"),
        false => (&NAMES[..], "MODELS/a:_b.txt"),
    };
    let desk = Desk::new();
    let mut dice = Dice(seed);
    let mut files = vec![("RADIO/radio.yml", RADIO.replace("model1", "model9"))];
    files.push(("MODELS/model9.yml", model("Selected", "")));
    files.push(("EXTRA/notes.txt", "mine".to_owned()));
    for name in [
        "MODELS/model1.yml",
        "MODELS/model2.yml",
        "MODELS/model4.yml",
    ] {
        files.push((
            name,
            model(dice.pick(names), dice.pick(&["", "a.png", "B.PNG"])),
        ));
    }
    let texts = [
        "MODELS/My Plane.txt",
        "MODELS/my_plane.txt",
        "MODELS/boat.txt",
        "MODELS/model1.txt",
        "MODELS/model2.txt",
        "MODELS/A.B.txt",
        last_text,
    ];
    for name in texts {
        if dice.roll(2) == 0 && !files.iter().any(|(other, _)| other == &name) {
            files.push((name, format!("={name}\n")));
        }
    }
    files.push(("IMAGES/A.PNG", "a".to_owned()));
    files.push(("IMAGES/b.png", "b".to_owned()));
    let on_card: BTreeMap<_, _> = (files.iter())
        .map(|(name, text)| (name.to_string(), text.clone()))
        .collect();
    let mut expected = on_a_radio(&on_card);
    // The radio shows it for this model too, but it is the one of MODEL01.
    let mut file = desk.open(&files);
    let owned = checklists(file.card());
    expected.retain(|model, text| {
        owned.get(model) == Some(text) || {
            let stem = model.replace(".yml", ".txt");
            assert_eq!(*text, format!("=MODELS/{stem}\n"), "seed {seed}");
            false
        }
    });
    assert_eq!(owned, expected, "seed {seed}");

    for _ in 0..30 {
        let card = file.card().clone();
        let models = card.numbered_model_files().unwrap();
        let one = dice.pick(&models).clone();
        let name = *dice.pick(names);
        match dice.roll(6) {
            0 if one != "model9.yml" => {
                card.delete_model(&one).unwrap();
                expected.remove(&one);
            }
            1 if models.len() < 8 => {
                let new = card.copy_model(&one, &copy(name)).unwrap();
                if let Some(text) = expected.get(&one).cloned() {
                    expected.insert(new, text);
                }
            }
            2 => {
                let picture = dice.pick(&["", "a.png", "b.png"]);
                edit(&file, &format!("MODELS/{one}"), &model(name, picture));
            }
            3 => {
                let deleted = card.deleted_models().unwrap();
                if !deleted.is_empty() {
                    let old = &dice.pick(&deleted).file;
                    let text = card.folder().join("MODELS/DELETED").join(old);
                    let text = fs::read_to_string(text.with_extension("txt"));
                    let new = card.restore_model(old).unwrap();
                    if let Ok(text) = text {
                        expected.insert(new, text);
                    }
                }
            }
            4 => {
                let text = format!("=New {}\n", dice.roll(1000));
                let path = one.replace(".yml", ".txt");
                edit(&file, &format!("MODELS/{path}"), &text);
                expected.insert(one, text);
            }
            _ => {
                let saved = desk.saved(&mut file);
                assert_eq!(saved["EXTRA/notes.txt"], "mine");
                let again = desk.open_bytes(&fs::read(desk.path("a.etx")).unwrap());
                let now = checklists(again.unwrap().card());
                let radio = on_a_radio(&saved);
                for (model, text) in &expected {
                    assert_eq!(now.get(model), Some(text), "seed {seed} {saved:#?}");
                    assert_eq!(radio.get(model), Some(text), "seed {seed} {saved:#?}");
                }
                assert_eq!(now.len(), expected.len(), "seed {seed} {now:?} {saved:#?}");
            }
        }
        assert_eq!(checklists(file.card()), expected, "seed {seed}");
    }
}

#[test]
fn knows_radios_without_colour() {
    let desk = Desk::new();
    let radio = |board: &str| format!("semver: 2.12.0\nboard: {board}\ncurrModel: 1\n");
    let mut files = vec![
        ("RADIO/radio.yml", radio("gx12")),
        // The radio's own names are one ahead of its files.
        ("MODELS/model00.yml", model("MODEL01", "plane")),
        ("MODELS/model01.yml", model("MODEL02", "")),
        ("MODELS/model01.txt", "=Wings\n".to_owned()),
        ("IMAGES/plane.bmp", "a picture".to_owned()),
    ];
    let mut file = desk.open(&files);
    assert_eq!(file.card().open_selected_model().unwrap().name(), "MODEL02");
    assert!(file.missing_pictures().unwrap().is_empty());
    edit(&file, "MODELS/model01.yml", &model("Boat", ""));
    let saved = desk.saved(&mut file);
    assert_eq!(names(&saved), {
        let mut names: Vec<_> = files.iter().map(|(name, _)| *name).collect();
        names.sort();
        names
    });

    // Companion reads names with one digit, but the radio doesn't.
    let mut one_digit = files.clone();
    one_digit[0].1 += "currModelFilename: model02.yml\n";
    one_digit[2].0 = "MODELS/model1.yml";
    one_digit.push(("MODELS/model0.yml", model("Second", "")));
    let file = desk.open(&one_digit);
    assert_eq!(file.card().open_selected_model().unwrap().name(), "MODEL02");
    let models = ["model0.yml", "model00.yml", "model01.yml"];
    assert_eq!(file.card().model_files().unwrap(), models);

    // These show pictures, and don't write the ending.
    files[0].1 = radio("x9e");
    files[2].1 = model("MODEL02", "boat");
    let mut file = desk.open(&files);
    assert_eq!(file.missing_pictures().unwrap(), ["boat.bmp"]);
    file.card()
        .copy_model("model00.yml", &copy("Copy"))
        .unwrap();
    let saved = desk.saved(&mut file);
    assert!(saved.contains_key("MODELS/model02.yml"));
    assert!(saved.contains_key("MODELS/copy.txt"));
    assert_eq!(saved["IMAGES/plane.bmp"], "a picture");
    // Only then does nobody need it.
    for name in ["model00.yml", "model02.yml"] {
        file.card().delete_model(name).unwrap();
    }
    assert!(!desk.saved(&mut file).contains_key("IMAGES/plane.bmp"));
}

/// Written like the files that Companion writes, with made-up contents.
fn like_companions(files: &[(&str, &str)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    // This writes the sizes after each file, like Companion.
    let mut zip = ZipWriter::new_stream(&mut bytes);
    for (name, text) in files {
        let options = SimpleFileOptions::default();
        let options = options.compression_method(match text.len() {
            1 => CompressionMethod::Stored,
            _ => CompressionMethod::Deflated,
        });
        match name.strip_suffix('/') {
            Some(folder) => zip.add_directory(folder, options).unwrap(),
            None => zip.start_file(*name, options).unwrap(),
        }
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    bytes
}

const TRAINER: &str =
    "semver: 3.0.0\nheader:\n  name: \"Trainer: Master\"\n  bitmap: Wing.png\n  labels: Plane\n";

#[test]
fn opens_files_like_companions() {
    let desk = Desk::new();
    let glider = TRAINER.replace("\"Trainer: Master\"", "My Glider");
    let twin = TRAINER.replace("Wing", "WING");
    let con = TRAINER.replace("Trainer: Master", "Con");
    let bytes = like_companions(&[
        // Without a line ending after the last line.
        (
            "RADIO/radio.yml",
            "board: t15\nsemver: 3.0.0\ncurrModelFilename: model9.yml",
        ),
        ("MODELS/", ""),
        ("MODELS/model1.yml", TRAINER),
        ("MODELS/trainer:_master.txt", "=Check\n"),
        ("MODELS/model2.yml", &glider),
        ("MODELS/my_glider.txt", "\0"),
        ("MODELS/model3.yml", &twin),
        ("MODELS/model4.yml", &con),
        ("MODELS/con.txt", "=Con\n"),
        ("IMAGES/Wing.png", "a picture"),
        (
            "MODELS/labels.yml",
            "Labels:\n  Plane: ~\n  Jet: ~\nSort: 0\n",
        ),
        ("__MACOSX/MODELS/._model1.yml", "a Mac's"),
    ]);
    let mut file = desk.open_bytes(&bytes).unwrap();
    assert!(!file.has_changes().unwrap());
    let there = pairs(&[
        ("model1.yml", "=Check\n"),
        ("model3.yml", "=Check\n"),
        ("model4.yml", "=Con\n"),
    ]);
    assert_eq!(checklists(file.card()), there);
    assert!(file.missing_pictures().unwrap().is_empty());
    let list = file.card().model_list().unwrap();
    assert_eq!(list.labels, ["Plane", "Jet"]);
    assert!(list.models.iter().all(|model| model.labels == ["Plane"]));

    // Companion finds them again, and so does this app. A radio needs other names.
    edit(&file, "MODELS/model5.yml", &model("Ship", ""));
    let saved = desk.saved(&mut file);
    let expected = [
        "IMAGES/Wing.png",
        "MODELS/con.txt",
        "MODELS/labels.yml",
        "MODELS/model1.yml",
        "MODELS/model2.yml",
        "MODELS/model3.yml",
        "MODELS/model4.yml",
        "MODELS/model5.yml",
        "MODELS/trainer:_master.txt",
        "RADIO/radio.yml",
    ];
    assert_eq!(names(&saved), expected);
    let again = EtxFile::open(desk.path("a.etx"), desk.work.path()).unwrap();
    assert_eq!(checklists(again.card()), there);
    let copy = desk.copy_of(&again);
    again.name_checklists_for_radio(copy.folder()).unwrap();
    assert_eq!(checklists(&copy), there);

    // One with different checklists for models that a card names the same.
    let other = "header:\n  name: \"Trainer/ Master\"\n";
    edit(&file, "MODELS/model3.yml", other);
    edit(&file, "MODELS/model3.txt", "=Other\n");
    let saved = desk.saved(&mut file);
    assert_eq!(saved["MODELS/trainer:_master.txt"], "=Check\n");
    assert_eq!(saved["MODELS/model3.txt"], "=Other\n");

    let empty = [("RADIO/radio.yml", "board: t15"), ("MODELS/labels.yml", "")];
    let file = desk.open_bytes(&like_companions(&empty)).unwrap();
    assert!(file.card().model_list().unwrap().models.is_empty());
}

#[test]
fn gives_pictures_other_names_that_a_card_can_not_tell_apart() {
    let desk = Desk::new();
    let pictures = |second: &str| {
        let mut files = usual();
        files.push(("MODELS/model7.yml", model("Upper", "PLANE.png")));
        files.push(("MODELS/model8.yml", model("None", "Plane.png")));
        files.push(("IMAGES/PLANE.png", second.to_owned()));
        files
    };
    let first = usual()
        .into_iter()
        .find(|file| file.0 == "IMAGES/plane.png");
    let file = desk.open(&pictures(&first.unwrap().1));
    assert!(file.renamed_pictures().is_empty());
    assert!(file.missing_pictures().unwrap().is_empty());

    let mut file = desk.open(&pictures("another"));
    let renamed = [("PLANE.png".to_owned(), "PLANE-2.png".to_owned())];
    assert_eq!(file.renamed_pictures(), renamed);
    assert!(file.missing_pictures().unwrap().is_empty());
    for (name, picture) in [
        ("model1.yml", "\"plane.png"),
        ("model7.yml", "\"PLANE-2.png"),
        ("model8.yml", "\"Plane.png"),
    ] {
        let text = fs::read_to_string(file.card().folder().join("MODELS").join(name));
        assert!(text.unwrap().contains(picture), "{name}");
    }
    edit(&file, "MODELS/model4.yml", &model("Ship", ""));
    let saved = desk.saved(&mut file);
    assert_eq!(saved["IMAGES/PLANE-2.png"], "another");
    assert_eq!(saved.len(), pictures("").len());
}

#[test]
fn does_not_care_about_capitals() {
    let desk = Desk::new();
    let files = [
        ("radio/", String::new()),
        ("radio/Radio.YML", RADIO.to_owned()),
        ("Models/MODEL1.yml", model("My Plane", "Plane.png")),
        ("Models/Labels.yml", LABELS.to_owned()),
        ("Models/My_Plane.TXT", "=Wings\n".to_owned()),
        ("Images/PLANE.PNG", "a picture".to_owned()),
    ];
    let mut file = desk.open(&files);
    assert!(!file.has_changes().unwrap());
    assert_eq!(
        file.card().open_selected_model().unwrap().name(),
        "My Plane"
    );
    edit(&file, "MODELS/model2.yml", &model("Boat", "plane.png"));
    let saved = desk.saved(&mut file);
    let expected = [
        "IMAGES/Plane.png",
        "MODELS/labels.yml",
        "MODELS/model1.yml",
        "MODELS/model2.yml",
        "MODELS/my_plane.txt",
        "RADIO/radio.yml",
    ];
    assert_eq!(names(&saved), expected);
}

#[test]
fn makes_a_file_from_a_card() {
    let desk = Desk::new();
    let mut files = usual();
    files.extend([
        ("MODELS/model7.yml", String::new()),
        ("MODELS/old.yml", model("Old", "")),
        ("MODELS/DELETED/model9.yml", model("Gone", "")),
        ("MODELS/Boat.txt", "=Bilge\n".to_owned()),
        ("MODELS/nobody.txt", "=Nothing\n".to_owned()),
        ("IMAGES/other.png", "another picture".to_owned()),
        ("SOUNDS/en/a.wav", "a sound".to_owned()),
    ]);
    files[2].1 = model("Boat", "boat.png");
    let card = desk.card(&files);
    let mut file = EtxFile::of_card(&card, desk.work.path()).unwrap();
    assert_eq!(file.left_out(), ["model7.yml"]);
    assert_eq!(file.missing_pictures().unwrap(), ["boat.png"]);
    assert_eq!(file.path(), None);
    assert!(file.has_changes().unwrap());
    assert!(matches!(file.save(), Err(Error::NoName)));

    file.save_as(desk.path("new.etx")).unwrap();
    assert_eq!(file.path(), Some(&*desk.path("new.etx")));
    let saved = desk.saved(&mut file);
    let expected = [
        "IMAGES/plane.png",
        "MODELS/boat.txt",
        "MODELS/labels.yml",
        "MODELS/model1.yml",
        "MODELS/model4.yml",
        "MODELS/my_plane.txt",
        "RADIO/radio.yml",
    ];
    assert_eq!(names(&saved), expected);
    // It no longer belongs to the card.
    edit(&file, "MODELS/model4.yml", "");
    let on_card = fs::read_to_string(card.folder().join("MODELS/model4.yml"));
    assert_eq!(on_card.unwrap(), files[2].1);

    fs::write(card.folder().join("RADIO/radio.yml"), "").unwrap();
    let error = EtxFile::of_card(&card, desk.work.path()).unwrap_err();
    assert!(matches!(error, Error::NoSettings(_)), "{error}");
}

#[test]
fn remembers_what_came_from_a_card() {
    let desk = Desk::new();
    let card = desk.card(&usual());
    let mut file = EtxFile::of_card(&card, desk.work.path()).unwrap();
    edit(&file, "MODELS/model1.yml", &model("Red", "plane.png"));
    file.save_as(desk.path("new.etx")).unwrap();
    let expected = pairs(&[("model1.yml", "=Wings\n")]);
    assert_eq!(on_a_radio(&unzip(&desk.path("new.etx"))), expected);
    edit(&file, "MODELS/model1.yml", &model("Red", ""));
    let saved = desk.saved(&mut file);
    assert!(!saved.contains_key("IMAGES/plane.png"));
    assert_eq!(on_a_radio(&saved), expected);
}

#[test]
fn looks_for_pictures_of_unknown_radios() {
    let desk = Desk::new();
    let mut files = usual();
    files[0].1 = RADIO.replace("t15", "newradio");
    files[2].1 = model("Boat", "boat");
    files.push(("MODELS/model5.yml", model("Car", "car")));
    files.push(("IMAGES/boat.bmp", "another picture".to_owned()));
    files.push(("IMAGES/other.bmp", "not used".to_owned()));
    let mut file = EtxFile::of_card(&desk.card(&files), desk.work.path()).unwrap();
    assert_eq!(file.missing_pictures().unwrap(), ["car"]);
    file.save_as(desk.path("a.etx")).unwrap();
    let saved = unzip(&desk.path("a.etx"));
    let pictures = names(&saved)
        .into_iter()
        .filter(|name| name.starts_with("IMAGES"));
    assert_eq!(
        pictures.collect::<Vec<_>>(),
        ["IMAGES/boat.bmp", "IMAGES/plane.png"]
    );
}

#[test]
fn a_simulated_radio_finds_the_right_checklists() {
    let desk = Desk::new();
    let radio = "semver: 3.1.0\nboard: gx12\ncurrModel: 0\n".to_owned();
    let files = [
        ("RADIO/radio.yml", radio),
        ("MODELS/model00.yml", model("MODEL01", "")),
        ("MODELS/model01.yml", model("Boat", "")),
        ("MODELS/boat.txt", "=Bilge\n".to_owned()),
    ];
    let mut file = desk.open(&files);
    let expected = pairs(&[("model01.yml", "=Bilge\n")]);
    assert_eq!(checklists(file.card()), expected);
    let copy = desk.copy_of(&file);
    file.name_checklists_for_radio(copy.folder()).unwrap();
    assert_eq!(checklists(&copy), expected);
    assert!(copy.folder().join("MODELS/boat.txt").exists());
    assert_eq!(on_a_radio(&desk.saved(&mut file)), expected);
}

#[test]
fn leaves_out_empty_models() {
    let desk = Desk::new();
    let mut files = usual();
    files.push(("MODELS/model3.yml", String::new()));
    // As after a loss of power.
    files.push(("MODELS/model5.yml", "\0".repeat(512)));
    for (name, contents) in &mut files {
        if *name == "MODELS/labels.yml" {
            *contents = "\0".repeat(512);
        }
    }
    let mut file = desk.open(&files);
    assert_eq!(file.left_out(), ["model3.yml", "model5.yml"]);
    assert_eq!(file.card().model_files().unwrap().len(), 2);
    assert!(!file.has_changes().unwrap());
    edit(&file, "MODELS/model4.yml", &model("Ship", ""));
    let saved = desk.saved(&mut file);
    assert!(!saved.contains_key("MODELS/model3.yml"));
    assert!(!saved.contains_key("MODELS/labels.yml"));

    // One that was good isn't lost in the file too.
    edit(&file, "MODELS/model4.yml", "");
    let error = file.save().unwrap_err();
    assert!(matches!(error, Error::EmptyModel(_)), "{error}");
    assert_eq!(unzip(&desk.path("a.etx")), saved);
    file.card().delete_model("model4.yml").unwrap();
    file.save().unwrap();
}

#[test]
fn asks_before_it_replaces_changes_of_others() {
    let desk = Desk::new();
    let mut file = desk.open(&usual());
    edit(&file, "MODELS/model4.yml", &model("Ship", ""));
    let mut theirs = usual();
    theirs[2].1 = model("Theirs", "");
    fs::write(desk.path("a.etx"), zip(&theirs)).unwrap();
    assert_eq!(file.check_disk().unwrap(), DiskState::Changed);
    assert!(matches!(file.save(), Err(Error::ChangedOnDisk(_))));
    assert_eq!(unzip(&desk.path("a.etx"))["MODELS/model4.yml"], theirs[2].1);
    assert!(file.has_changes().unwrap());

    file.save_as(desk.path("a.etx")).unwrap();
    assert_eq!(
        unzip(&desk.path("a.etx"))["MODELS/model4.yml"],
        model("Ship", "")
    );

    // One that is gone is written again, even without changes.
    fs::remove_file(desk.path("a.etx")).unwrap();
    assert_eq!(file.check_disk().unwrap(), DiskState::Gone);
    desk.saved(&mut file);

    assert!(matches!(
        file.save_as(desk.folder.path()),
        Err(Error::NotAFile(_))
    ));
    assert!(file.save_as(desk.path("missing/b.etx")).is_err());
    assert_eq!(file.path(), Some(&*desk.path("a.etx")));
}

#[cfg(unix)]
#[test]
fn keeps_links_and_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let desk = Desk::new();
    let mut file = desk.open(&usual());
    let mode = |name| fs::metadata(desk.path(name)).unwrap().permissions().mode() & 0o777;
    let set = |mode| fs::set_permissions(desk.path("a.etx"), fs::Permissions::from_mode(mode));
    file.save_as(desk.path("new.etx")).unwrap();
    assert_eq!(mode("new.etx"), mode("a.etx"));
    set(0o600).unwrap();
    symlink(desk.path("a.etx"), desk.path("link.etx")).unwrap();
    edit(&file, "MODELS/model4.yml", &model("Ship", ""));
    file.save_as(desk.path("link.etx")).unwrap();
    assert!(desk.path("link.etx").is_symlink());
    symlink(desk.path("gone.etx"), desk.path("lost.etx")).unwrap();
    assert!(file.save_as(desk.path("lost.etx")).is_err());
    assert!(desk.path("lost.etx").is_symlink());
    assert_eq!(mode("a.etx"), 0o600);
    assert_eq!(
        unzip(&desk.path("a.etx"))["MODELS/model4.yml"],
        model("Ship", "")
    );

    set(0o400).unwrap();
    edit(&file, "MODELS/model4.yml", &model("Boat", ""));
    let error = file.save().unwrap_err().to_string();
    assert!(error.contains("read-only"), "{error}");
}

#[test]
fn refuses_what_is_not_such_a_file() {
    let desk = Desk::new();
    let problem = |files: &[(&str, String)]| desk.open_bytes(&zip(files)).unwrap_err();
    let model = || ("MODELS/model1.yml", model("My Plane", ""));
    let radio = || ("RADIO/radio.yml", RADIO.to_owned());

    let error = EtxFile::open(desk.path("missing.etx"), desk.work.path()).unwrap_err();
    assert!(matches!(error, Error::Io { .. }));
    let error = EtxFile::open(desk.folder.path(), desk.work.path()).unwrap_err();
    assert!(matches!(error, Error::NotAFile(_)));
    let empty = desk.open_bytes(b"").unwrap_err();
    assert!(matches!(empty, Error::Unusable { .. }), "{empty}");
    assert!(matches!(problem(&[model()]), Error::NoSettings(_)));
    let wrapped = [("mine/RADIO/radio.yml", RADIO.to_owned())];
    assert!(matches!(problem(&wrapped), Error::NoSettings(_)));
    let old = [
        ("RADIO/radio.bin", String::new()),
        ("MODELS/model1.bin", String::new()),
    ];
    assert!(matches!(problem(&old), Error::TooOld(_)));
    let empty = desk.open_bytes(&zip(&[("RADIO/radio.yml", String::new())]));
    match empty.unwrap_err() {
        Error::NoSettings(path) => assert_eq!(path, desk.path("a.etx")),
        error => panic!("{error}"),
    }

    let unusable = |files: &[(&str, String)], text: &str| {
        let error = problem(files).to_string();
        assert!(error.contains(text), "{error}");
    };
    for name in [
        "../outside.txt",
        "MODELS/../../outside.txt",
        "/outside.txt",
        r"..\outside.txt",
    ] {
        unusable(
            &[radio(), (name, "gotcha".to_owned())],
            "can't have a file named",
        );
    }
    unusable(&[radio(), ("Models", String::new())], "should be a folder");
    unusable(
        &[radio(), model(), ("models/Model1.yml", String::new())],
        "two files",
    );
    let large = " ".repeat(1024 * 1024 / 2 + 1);
    unusable(
        &[("RADIO/radio.yml", RADIO.to_owned() + &large)],
        "too large",
    );
    unusable(
        &[radio(), ("MODELS/model1.yml", large.clone())],
        "too large",
    );
    let bomb = " ".repeat(16 * 1024 * 1024 + 1);
    unusable(&[radio(), ("IMAGES/a.png", bomb)], "too large");
    // The same size is fine for a picture. Nothing stays after an error.
    assert_eq!(desk.work_folders(), 0);
    desk.open(&[radio(), ("IMAGES/a.png", large)]);
    assert!(!desk.path("outside.txt").exists());
}

/// Whatever is wrong with a file, it opens as it should, or not at all.
#[test]
fn survives_any_damaged_byte() {
    let desk = Desk::new();
    let whole = zip(&usual());
    let contents = |file: &EtxFile| {
        ["MODELS/model1.yml", "MODELS/model4.yml", "RADIO/radio.yml"]
            .map(|name| fs::read(file.card().folder().join(name)).ok())
    };
    let good = contents(&desk.open_bytes(&whole).unwrap());
    let mut opened = 0;
    for place in 0..whole.len() {
        let mut damaged = whole.clone();
        damaged[place] ^= 0x41;
        if let Ok(file) = desk.open_bytes(&damaged) {
            opened += 1;
            for (now, good) in contents(&file).iter().zip(&good) {
                assert!(now.is_none() || now == good, "byte {place}");
            }
        }
        if place % 7 == 0 {
            assert!(desk.open_bytes(&whole[..place]).is_err());
        }
    }
    // Some bytes, such as those of dates, make no difference.
    assert!(opened < whole.len() / 2, "{opened} of {}", whole.len());
    assert_eq!(desk.work_folders(), 0);
    let left = fs::read_dir(desk.folder.path()).unwrap().count();
    assert_eq!(left, 1);
}
