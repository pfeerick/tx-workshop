// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand, in the form that a simulated
//! T15 gives them. None comes from a radio or a simulator.

use std::fs;
use std::path::PathBuf;

use tx_workshop_model::*;

const RADIO: &str = "semver: 3.1.0\r\nboard: t15\r\ncurrModelFilename: \"model1.yml\"\r\n";
const INDEX: &str = "Labels:\r\n  \"Favorites\":\r\n  \"Slope\":\r\n    selected: true\r\n  \
                     \"Spare\":\r\n  \"Fun\":\r\nSort: 1\r\nModels:\r\n  model1.yml:\r\n    \
                     hash: \"0123456789abcdef\"\r\n    name: \"Wing\"\r\n    \
                     labels: \"Slope,Fun\"\r\n    bitmap: \"\"\r\n    lastopen: 1700000200\r\n  \
                     model2.yml:\r\n    hash: \"0123456789abcdee\"\r\n    name: \"glider\"\r\n    \
                     labels: \"Slope\"\r\n    bitmap: \"\"\r\n    lastopen: 1700000100\r\n  \
                     model3.yml:\r\n    name: \"Boat\"\r\n    lastopen: 0\r\n\r\n";

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> (Card, Folder) {
        let folder = std::env::temp_dir().join(format!("txw-labels-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for inside in ["RADIO", "MODELS"] {
            fs::create_dir_all(folder.join(inside)).unwrap();
        }
        let folder = Folder(folder);
        folder.write("../RADIO/radio.yml", RADIO);
        folder.write("labels.yml", INDEX);
        folder.write("model1.yml", &model("Wing", "\"Slope,Fun\""));
        folder.write("model2.yml", &model("glider", "Slope"));
        folder.write("model3.yml", &model("Boat", "\"\""));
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

    /// All files in `MODELS` with their contents.
    fn all(&self) -> Vec<(String, String)> {
        let files = fs::read_dir(self.0.join("MODELS")).unwrap();
        let mut files: Vec<_> = files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .map(|name| (name.clone(), self.read(&name)))
            .collect();
        files.sort();
        files
    }

    fn set_read_only(&self, file: &str, on: bool) {
        let mut permissions = fs::metadata(self.path(file)).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(on);
        fs::set_permissions(self.path(file), permissions).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// With an older tool's way of writing lists, which must stay.
fn model(name: &str, labels: &str) -> String {
    format!(
        "semver: 3.1.0\nheader:\n  name: {name}\n  labels: {labels}\nmixData:\n  - destCh: 0\n    \
         srcRaw: \"I0\"\n    weight: 100\nfutureSetting: 5\n"
    )
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn lists_labels_in_the_order_of_the_radio() {
    let (card, folder) = Folder::new("list");
    // The radio doesn't know the last one yet.
    folder.write("model3.yml", &model("Boat", "\"New,Fun\""));
    let list = card.model_list().unwrap();
    assert_eq!(list.labels, ["Favorites", "Slope", "Spare", "Fun", "New"]);
    assert_eq!(list.order, ModelOrder::NameUp);
    let names = |label| list.models_with(label).map(|model| model.name.as_str());
    assert_eq!(names("Slope").collect::<Vec<_>>(), ["Wing", "glider"]);
    assert_eq!(names("Fun").collect::<Vec<_>>(), ["Wing", "Boat"]);
    assert_eq!(names("Spare").count(), 0);
    let times = list.models.iter().map(|model| model.selected_at);
    let times: Vec<_> = times.collect();
    assert_eq!(times, [Some(1_700_000_200), Some(1_700_000_100), None]);

    // The radio makes a new index if there is none.
    fs::remove_file(folder.path("labels.yml")).unwrap();
    let list = card.model_list().unwrap();
    assert_eq!(list.labels, ["Slope", "Fun", "New"]);
    assert_eq!(list.order, ModelOrder::NameUp);
}

#[test]
fn renames_a_label_on_all_models_and_changes_nothing_else() {
    let (card, folder) = Folder::new("rename");
    card.rename_label("Slope", "Hills, big").unwrap();
    assert_eq!(
        folder.read("model1.yml"),
        model("Wing", "\"Hills/c big,Fun\"")
    );
    assert_eq!(
        folder.read("model2.yml"),
        model("glider", "\"Hills/c big\"")
    );
    assert_eq!(folder.read("model3.yml"), model("Boat", "\"\""));
    let index = INDEX.replace(
        "  \"Slope\":\r\n    selected: true\r\n",
        "  \"Hills, big\":\r\n",
    );
    assert_eq!(folder.read("labels.yml"), index);
    assert_eq!(folder.all().len(), 4);

    card.rename_label("Hills, big", "Hills, big").unwrap();
    // Into one that is there already.
    card.rename_label("Hills, big", "Fun").unwrap();
    assert_eq!(folder.read("model1.yml"), model("Wing", "\"Fun\""));
    assert_eq!(folder.read("model2.yml"), model("glider", "\"Fun\""));
    assert_eq!(
        card.model_list().unwrap().labels,
        ["Favorites", "Spare", "Fun"]
    );

    // One that no model has.
    card.rename_label("Spare", "Old").unwrap();
    assert_eq!(
        card.model_list().unwrap().labels,
        ["Favorites", "Old", "Fun"]
    );
    let before = folder.all();
    for (label, new) in [
        ("Gone", "New"),
        ("Fun", "Un-fun"),
        ("Fun", UNLABELED),
        ("Fun", ""),
    ] {
        assert!(matches!(
            card.rename_label(label, new),
            Err(Error::BadValue(_))
        ));
    }
    assert_eq!(folder.all(), before);
}

#[test]
fn deletes_a_label_from_all_models() {
    let (card, folder) = Folder::new("delete");
    card.delete_label("Slope").unwrap();
    assert_eq!(folder.read("model1.yml"), model("Wing", "\"Fun\""));
    assert_eq!(folder.read("model2.yml"), model("glider", "\"\""));
    let index = INDEX.replace("  \"Slope\":\r\n    selected: true\r\n", "");
    assert_eq!(folder.read("labels.yml"), index);
    for label in ["Fun", "Favorites", "Spare"] {
        card.delete_label(label).unwrap();
    }
    assert!(
        folder
            .read("labels.yml")
            .starts_with("Labels:\r\nSort: 1\r\n")
    );
    assert!(card.model_list().unwrap().labels.is_empty());
    assert!(card.delete_label("Fun").is_err());
}

#[test]
fn changes_all_models_or_none() {
    let (card, folder) = Folder::new("all-or-none");
    let before = folder.all();
    for file in ["model2.yml", "labels.yml"] {
        folder.set_read_only(file, true);
        assert!(
            matches!(card.rename_label("Slope", "Hill"), Err(Error::Io { path, .. })
            if path.ends_with(file))
        );
        assert!(card.delete_label("Slope").is_err());
        folder.set_read_only(file, false);
        assert_eq!(folder.all(), before);
    }

    // A model whose settings can't be edited, and one without room.
    let two = "header:\n  labels: Slope\nheader:\n  labels: Slope\n";
    let full: Vec<_> = (0..5).map(|n| format!("Label number {n:03}")).collect();
    let full = model("Full", &format!("\"Slope,{},Last\"", full.join(",")));
    for (text, name) in [(two, "model4.yml"), (&full, "Full (model4.yml)")] {
        folder.write("model4.yml", text);
        let before = folder.all();
        let error = card.rename_label("Slope", "Steep slope").unwrap_err();
        assert!(
            matches!(&error, Error::InModel { model, .. } if model == name),
            "{error}"
        );
        assert_eq!(folder.all(), before);
    }
    // There is room for this.
    card.rename_label("Slope", "Hill").unwrap();
    assert!(
        folder
            .read("model4.yml")
            .contains("\"Hill,Label number 000,")
    );
}

#[test]
fn moves_and_adds_labels() {
    let (card, folder) = Folder::new("move");
    let labels = || card.model_list().unwrap().labels;
    card.move_label("Slope", 0).unwrap();
    assert_eq!(labels(), ["Slope", "Favorites", "Spare", "Fun"]);
    let index = folder.read("labels.yml");
    assert!(index.starts_with("Labels:\r\n  \"Slope\":\r\n    selected: true\r\n  \"Favorites\":"));
    card.move_label("Slope", 9).unwrap();
    assert_eq!(labels(), ["Favorites", "Spare", "Fun", "Slope"]);
    card.move_label("Slope", 1).unwrap();
    assert_eq!(folder.read("labels.yml"), INDEX);
    assert!(card.move_label("Gone", 1).is_err());

    card.add_label("km/h").unwrap();
    let index = INDEX.replace("  \"Fun\":\r\n", "  \"Fun\":\r\n  \"km/h\":\r\n");
    assert_eq!(folder.read("labels.yml"), index);
    for bad in ["km/h", "Slope", "a:b", "café"] {
        assert!(card.add_label(bad).is_err());
    }
    assert_eq!(folder.read("labels.yml"), index);
    assert_eq!(folder.read("model1.yml"), model("Wing", "\"Slope,Fun\""));

    // Without an index, or with an unusual one.
    fs::remove_file(folder.path("labels.yml")).unwrap();
    card.move_label("Fun", 0).unwrap();
    let new = "Labels:\r\n  \"Fun\":\r\n  \"Slope\":\r\n";
    assert_eq!(folder.read("labels.yml"), new);
    folder.write(
        "labels.yml",
        "Sort: 2\nLabels:\n    # mine\n    Fun:\n    Slope:",
    );
    card.add_label("New").unwrap();
    let new = "Sort: 2\nLabels:\n    # mine\n    Fun:\n    Slope:\n    \"New\":\n";
    assert_eq!(folder.read("labels.yml"), new);
}

#[test]
fn sorts_models_as_the_radio_does() {
    let (card, folder) = Folder::new("sort");
    let shown = |order| {
        let list = card.model_list().unwrap();
        let models = list.shown(&[], LabelMatch::default(), order);
        let names: Vec<_> = models.iter().map(|model| model.name.clone()).collect();
        names.join(" ")
    };
    assert_eq!(shown(ModelOrder::NameUp), "Boat glider Wing");
    assert_eq!(shown(ModelOrder::NameDown), "Wing glider Boat");
    assert_eq!(shown(ModelOrder::LongestAgo), "Boat glider Wing");
    assert_eq!(shown(ModelOrder::LatestFirst), "Wing glider Boat");

    card.set_model_order(ModelOrder::LatestFirst).unwrap();
    assert_eq!(
        folder.read("labels.yml"),
        INDEX.replace("Sort: 1", "Sort: 4")
    );
    assert_eq!(card.model_list().unwrap().order, ModelOrder::LatestFirst);
    folder.write("labels.yml", "Labels:\r\n  \"Fun\":\r\nModels:\r\n");
    card.set_model_order(ModelOrder::NameDown).unwrap();
    let new = "Labels:\r\n  \"Fun\":\r\nSort: 2\r\nModels:\r\n";
    assert_eq!(folder.read("labels.yml"), new);
}

/// Each of these was tried on the simulated T15.
#[test]
fn shows_the_models_that_the_radio_shows() {
    let sets = [
        &["Favorites", "a"][..],
        &["a", "b"],
        &["b"],
        &["Favorites"],
        &[],
        &["Favorites", "a", "b"],
    ];
    let sets = sets.map(strings);
    let shown = |matching: LabelMatch, chosen: &[&str]| {
        let chosen = strings(chosen);
        let accepted = (1..).zip(&sets);
        let accepted = accepted.filter(|(_, labels)| matching.accepts(labels, &chosen));
        accepted.map(|(number, _)| number).collect::<Vec<u8>>()
    };
    let radio = |any: u8, optional: u8| {
        let settings = format!("board: t15\nlabelMultiMode: {any}\nfavMultiMode: {optional}\n");
        RadioSettings::from_bytes(settings.as_bytes()).label_match()
    };
    for all in [radio(0, 0), radio(0, 1)] {
        assert_eq!(shown(all, &[]), [1, 2, 3, 4, 5, 6]);
        assert_eq!(shown(all, &["a", "b"]), [2, 6]);
        assert_eq!(shown(all, &["a", "b", "Favorites"]), [6]);
        assert_eq!(shown(all, &["a", "Favorites"]), [1, 6]);
        assert_eq!(shown(all, &["Unlabeled"]), [5]);
    }
    let any = radio(1, 0);
    assert_eq!(shown(any, &["a", "b"]), [1, 2, 3, 6]);
    assert_eq!(shown(any, &["a", "b", "Favorites"]), [1, 6]);
    assert_eq!(shown(any, &["Favorites"]), [1, 4, 6]);
    let optional = radio(1, 1);
    assert_eq!(shown(optional, &["a", "b", "Favorites"]), [1, 2, 3, 4, 6]);
    assert_eq!(shown(optional, &["a", "Favorites"]), [1, 2, 4, 6]);

    let clicks = |matching: LabelMatch, labels: &[&str]| {
        let click = |chosen: Vec<_>, label: &&str| matching.after_click(&chosen, label);
        labels.iter().fold(Vec::new(), click)
    };
    assert_eq!(clicks(any, &["a", "b"]), ["a", "b"]);
    assert_eq!(clicks(any, &["a", "b", "a"]), ["b"]);
    assert_eq!(clicks(any, &["a", "b", "Unlabeled"]), ["Unlabeled"]);
    assert_eq!(clicks(any, &["Unlabeled", "a"]), ["a"]);
    let one = RadioSettings::from_bytes(b"labelSingleSelect: 1\n").label_match();
    assert_eq!(clicks(one, &["a", "b"]), ["b"]);
    assert_eq!(clicks(one, &["a", "a"]), [""; 0]);
}

#[test]
fn ticks_a_label_on_one_model() {
    let (card, folder) = Folder::new("tick");
    card.label_model("model1.yml", "Favorites", true).unwrap();
    card.label_model("model1.yml", "Fun", false).unwrap();
    assert_eq!(
        folder.read("model1.yml"),
        model("Wing", "\"Slope,Favorites\"")
    );
    card.label_model("model2.yml", "Slope", false).unwrap();
    assert_eq!(folder.read("model2.yml"), model("glider", "\"\""));
    assert_eq!(folder.read("labels.yml"), INDEX);
    let before = folder.all();
    card.label_model("model1.yml", "Slope", true).unwrap();
    card.label_model("model2.yml", "Gone", false).unwrap();
    assert!(card.label_model("model2.yml", "a-b", true).is_err());
    assert_eq!(folder.all(), before);
}

#[test]
fn edits_the_labels_of_a_model() {
    let mut open = Model::from_bytes("model1.yml", model("Wing", "\"a/cb,Fun\"").into());
    assert_eq!(open.setup(&T15).labels, ["a,b", "Fun"]);
    let edit = |open: &mut Model, label: &str, on| {
        open.edit_setup(SetupEdit::Label(label.into(), on), &T15)
    };
    edit(&mut open, "a,b", true).unwrap();
    assert!(!open.has_changes());
    edit(&mut open, "New", true).unwrap();
    edit(&mut open, "Fun", false).unwrap();
    assert_eq!(open.changed_parts(), [Part::Setup]);
    let text = String::from_utf8(open.to_bytes()).unwrap();
    assert_eq!(text, model("Wing", "\"a/cb,New\""));
    let all = strings(&["New", "x/y", "New"]);
    open.edit_setup(SetupEdit::Labels(all), &T15).unwrap();
    assert_eq!(open.labels(), ["New", "x/y"]);

    let mut labels = Vec::new();
    for number in 0.. {
        let label = format!("Label number {number:03}");
        let fits = label_fits(&labels, &label);
        labels.push(label);
        let result = open.edit_setup(SetupEdit::Labels(labels.clone()), &T15);
        assert_eq!(result.is_ok(), fits);
        if !fits {
            break;
        }
    }
    assert_eq!(open.labels().len(), 5);
    assert!(label_fits(&open.labels(), "Fourteen bytes"));
    assert!(!label_fits(&open.labels(), "Fifteen letters"));
    assert!(!label_fits(&open.labels(), "Twelve, and /"));
}

/// Someone can have made labels in another program that the app doesn't offer to
/// type.
#[test]
fn uses_labels_that_the_card_has_already() {
    let (card, folder) = Folder::new("already");
    folder.write("labels.yml", "Labels:\r\n  \"café\":\r\n  \" b\":\r\n");
    folder.write("model2.yml", &model("glider", "\"Hill\""));
    card.label_model("model2.yml", "café", true).unwrap();
    card.rename_label("Hill", " b").unwrap();
    assert_eq!(
        folder.read("model2.yml"),
        model("glider", "\" b,caf\\xC3\\xA9\"")
    );
    assert!(card.rename_label(" b", " c").is_err());
    assert!(card.add_label("thé").is_err());
}

/// The radio cuts a label in the middle of a letter.
#[test]
fn keeps_letters_that_it_cannot_read() {
    let mut bytes = model("Wing", "\"LABEL,Fun\"").into_bytes();
    let place = bytes.windows(5).position(|part| part == b"LABEL").unwrap();
    bytes.splice(place..place + 5, *b"Pap\\xC3");
    let mut open = Model::from_bytes("model1.yml", bytes);
    assert_eq!(open.labels(), ["Pap\u{FFFD}", "Fun"]);
    open.edit_setup(SetupEdit::Label("New".into(), true), &T15)
        .unwrap();
    let text = String::from_utf8(open.to_bytes()).unwrap();
    assert_eq!(text, model("Wing", "\"Pap\\xC3,Fun,New\""));
    open.edit_setup(SetupEdit::Label("Pap\u{FFFD}".into(), false), &T15)
        .unwrap();
    assert_eq!(open.labels(), ["Fun", "New"]);
}

#[test]
fn radios_without_colour_have_no_labels() {
    let (card, folder) = Folder::new("plain");
    fs::remove_file(folder.path("labels.yml")).unwrap();
    folder.write(
        "../RADIO/radio.yml",
        "semver: 3.1.0\nboard: gx12\ncurrModel: 0\n",
    );
    let before = folder.all();
    assert!(card.add_label("New").is_err() && card.delete_label("Fun").is_err());
    assert!(card.set_model_order(ModelOrder::NameDown).is_err());
    assert!(card.label_model("model1.yml", "New", true).is_err());
    assert_eq!(folder.all(), before);
    assert!(T15.has_labels() && !GX12.has_labels());

    // Such a radio leaves them out when it saves a model from another one.
    let sent = Model::from_bytes("model1.yml", model("Wing", "\"Fun\"").into());
    let saved = model("Wing", "").replace("  labels: \n", "");
    let mut saved = Model::from_bytes("model1.yml", saved.into());
    saved.restore_lost_settings(&sent, &GX12);
    assert_eq!(saved.labels(), ["Fun"]);
    // This is a person's change.
    let mut emptied = Model::from_bytes("model1.yml", model("Wing", "\"\"").into());
    emptied.restore_lost_settings(&sent, &T15);
    assert!(emptied.labels().is_empty());
}
