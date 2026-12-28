// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand. They don't come from a radio.

use tx_workshop_model::*;

const OWN: &str = "semver: 3.1.0\nboard: t15\nownerRegistrationID: \"EXAMPLE1\"\n\
    bluetoothName: \"One\"\ncurrModelFilename: \"model1.yml\"\ncalib:\n  LH:\n    mid: 1019\n\
    \x20   spanNeg: 987\ntxVoltageCalibration: 3\nbeepVolume: 2\nwavVolume: 2\n";

fn file(text: &str) -> RadioFile {
    RadioFile::from_bytes("radio.yml", text.as_bytes().to_vec())
}

fn other() -> RadioFile {
    let text = OWN
        .replace("EXAMPLE1", "EXAMPLE2")
        .replace("One", "Two")
        .replace("model1", "model4")
        .replace("1019", "1030")
        .replace("txVoltageCalibration: 3", "txVoltageCalibration: -4")
        .replace("beepVolume: 2", "beepVolume: 4");
    file(&text)
}

fn text(contents: Result<RadioContents, Error>) -> String {
    match contents.unwrap() {
        RadioContents::Good(bytes) => String::from_utf8(bytes).unwrap(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_radio_keeps_what_only_fits_itself() {
    let mut own = file(OWN);
    let changes = own.differences_in(&other());
    let labels = changes.iter().flat_map(|change| &change.differences);
    let labels: Vec<_> = labels.map(|difference| &difference.label).collect();
    assert_eq!(labels.len(), 1, "{changes:?}");
    own.take_over(&changes, &other()).unwrap();
    let expected = OWN.replace("beepVolume: 2", "beepVolume: 4");
    assert_eq!(text(own.contents_with(None, None)), expected);
    // Capitals don't matter on a card.
    assert_eq!(text(own.contents_with(Some("Model1.yml"), None)), expected);
    let expected = expected.replace("model1.yml", "model7.yml");
    assert_eq!(text(own.contents_with(Some("model7.yml"), None)), expected);
}

#[test]
fn warns_of_settings_that_have_to_fit_the_radio() {
    let theirs = OWN.replace("beepVolume: 2", "beepVolume: 4") + "internalModule: TYPE_NONE\n";
    let own = file(&(OWN.to_owned() + "internalModule: TYPE_CROSSFIRE\n"));
    let changes = own.differences_in(&file(&theirs));
    let cautions = changes.iter().flat_map(|change| &change.differences);
    let cautions: Vec<_> = cautions.map(|it| it.caution.is_some()).collect();
    assert_eq!(cautions, [false, true], "{changes:?}");
}

#[test]
fn another_radio_gets_settings_without_the_parts_of_the_first() {
    let own = OWN.to_owned() + "globalTimer: 7200\nantennaMode: MODE_EXTERNAL\n";
    let new = file(&own).without_own_parts();
    assert!(file(&own).has_calibration() && !new.has_calibration());
    let new = text(new.contents_with(None, None));
    let expected = "semver: 3.1.0\nboard: t15\ncurrModelFilename: \"model1.yml\"\n\
        beepVolume: 2\nwavVolume: 2\n";
    assert_eq!(new, expected);
}

#[test]
fn new_contents_have_a_checksum_if_the_old_ones_had() {
    let without = file(OWN);
    let bytes = without.to_bytes();
    // The app writes one only after a right one, so get that from the crate too.
    let with = |sum: u32| [format!("checksum: {sum}\n").as_bytes(), &bytes].concat();
    let is_right = |sum: &u32| !RadioFile::from_bytes("radio.yml", with(*sum)).is_damaged();
    let right = (1..=0xFFFF).find(is_right).unwrap();
    let own = RadioFile::from_bytes("radio.yml", with(right));
    let unchanged = text(own.contents_with(Some("model1.yml"), None));
    assert_eq!(unchanged.as_bytes(), with(right));
    let new = text(own.contents_with(Some("model2.yml"), None));
    assert!(new.starts_with("checksum: "));
    assert!(!file(&new).is_damaged());
    let damaged = RadioFile::from_bytes("radio.yml", with(right ^ 1));
    let result = damaged.contents_with(None, None);
    assert!(matches!(result, Err(Error::Damaged(_))));
}

#[test]
fn the_simulated_radio_has_to_keep_the_settings() {
    let mut own = file(OWN);
    let changes = own.differences_in(&other());
    own.take_over(&changes, &other()).unwrap();
    let refused = own.contents_with(None, Some(&|_| Ok(None)));
    assert_eq!(refused.unwrap(), RadioContents::Refused);
    let changed = own.contents_with(
        None,
        Some(&|bytes| {
            let text = String::from_utf8(bytes.to_vec()).unwrap();
            Ok(Some(
                text.replace("beepVolume: 4", "beepVolume: 1").into_bytes(),
            ))
        }),
    );
    let RadioContents::NotKept(changes) = changed.unwrap() else {
        panic!();
    };
    assert_eq!(changes.len(), 1);
    let kept = own.contents_with(None, Some(&|bytes| Ok(Some(bytes.to_vec()))));
    assert!(matches!(kept, Ok(RadioContents::Good(_))));
}

#[test]
fn tells_whether_two_files_are_of_the_same_radio() {
    let own = file(OWN);
    assert!(own.is_of_same_radio(&file(&OWN.replace("beepVolume: 2", "beepVolume: 4"))));
    assert!(!own.is_of_same_radio(&other()));
    let another_type = file(&OWN.replace("t15", "tx16s"));
    assert!(!own.is_of_same_radio(&another_type));
    // People can give two radios the same ID.
    assert!(!own.is_of_same_radio(&file(&OWN.replace("1019", "1021"))));
    let without_id = |text: &str| file(&text.replace("ownerRegistrationID: \"EXAMPLE1\"\n", ""));
    assert!(own.is_of_same_radio(&without_id(OWN)));
    assert!(without_id(OWN).is_of_same_radio(&own));
    let without_either = own.without_own_parts();
    assert!(!own.is_of_same_radio(&without_either));
    assert!(!without_either.is_of_same_radio(&without_either));
}

#[test]
fn models_keep_the_id_that_their_receivers_know() {
    let model = |module: &str| {
        format!("semver: 3.1.0\nheader:\n  name: A\nmoduleData:\n  0:\n    type: {module}\n")
    };
    let (own, other) = (file(OWN), other());
    let access = model("TYPE_ISRM_PXX2");
    let new = own.model_for(&other, access.as_bytes()).unwrap();
    let new = String::from_utf8(new).unwrap();
    assert_eq!(new, access.clone() + "modelRegistrationID: \"EXAMPLE1\"\n");
    // It has one now.
    assert_eq!(own.model_for(&other, new.as_bytes()), None);
    assert_eq!(own.model_for(&own, access.as_bytes()), None);
    assert_eq!(
        own.model_for(&other, model("TYPE_CROSSFIRE").as_bytes()),
        None
    );
    let none = own.without_own_parts();
    assert_eq!(none.model_for(&other, access.as_bytes()), None);
    assert!(own.model_for(&none, access.as_bytes()).is_some());
}

#[test]
fn numbers_files_as_the_radio_does() {
    let settings = |text: &str| RadioSettings::from_bytes(text.as_bytes());
    let colour = settings(OWN);
    assert_eq!(colour.model_file(0), None);
    assert_eq!(colour.model_file(1).as_deref(), Some("model1.yml"));
    assert_eq!(colour.model_file(120).as_deref(), Some("model120.yml"));
    let plain = settings("board: gx12\ncurrModel: 3\n");
    assert_eq!(plain.model_file(0).as_deref(), Some("model00.yml"));
    assert_eq!(plain.model_file(59).as_deref(), Some("model59.yml"));
    assert_eq!(plain.model_file(60), None);
}

#[test]
fn a_model_from_another_radio_names_what_is_missing() {
    let text = "semver: 3.1.0\nmixData:\n - weight: 100\n   destCh: 0\n   srcRaw: SL1\n\
        \x20  swtch: \"SA2\"\n - weight: 100\n   destCh: 1\n   srcRaw: SL1\n";
    let model = Model::from_bytes("model1.yml", text.as_bytes().to_vec());
    assert_eq!(model.missing_on(&T15), ["SL1"]);
}
