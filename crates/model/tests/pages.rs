// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const MODEL: &str = "semver: 3.1.0\nradioThemesDisabled: GLOBAL\nmodelHeliDisabled: ON\n\
                     modelSFDisabled: OFF\nmodelGVDisabled: 1\nfutureSetting: 5\n";

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

#[test]
fn shows_and_hides_pages() {
    let mut model = model(MODEL);
    assert_eq!(model.page(Page::Helicopter), PageChoice::Show);
    assert_eq!(model.page(Page::SpecialFunctions), PageChoice::Hide);
    // An older file.
    assert_eq!(model.page(Page::GlobalVariables), PageChoice::Radio);
    assert_eq!(model.page(Page::Curves), PageChoice::Radio);

    // This changes nothing.
    let same = [Page::GlobalVariables, Page::Curves, Page::Themes];
    for page in same {
        model.set_page(page, PageChoice::Radio).unwrap();
    }
    assert_eq!(model.to_bytes(), MODEL.as_bytes());

    model.set_page(Page::Helicopter, PageChoice::Hide).unwrap();
    model
        .set_page(Page::GlobalVariables, PageChoice::Show)
        .unwrap();
    let expected = MODEL.replace(": ON", ": OFF").replace(": 1", ": ON");
    assert_eq!(model.to_bytes(), expected.as_bytes());
    assert_eq!(model.changed_parts(), [Part::Pages]);
}

#[test]
fn the_radio_rewriting_an_older_file_is_no_change() {
    let saved = MODEL.replace("modelGVDisabled: 1", "modelGVDisabled: GLOBAL");
    assert!(model(MODEL).differences(&model(&saved)).is_empty());
}

#[test]
fn the_radio_has_settings_of_its_own() {
    let settings = "board: t15\nmodelHeliDisabled: 1\nradioGFDisabled: 0\n";
    let settings = RadioSettings::from_bytes(settings.as_bytes());
    assert!(settings.hides(Page::Helicopter));
    assert!(!settings.hides(Page::GlobalFunctions) && !settings.hides(Page::Curves));
    let has_themes = |radio: &&&RadioType| Page::Themes.is_on(radio);
    assert_eq!(RadioType::DESCRIBED.iter().filter(has_themes).count(), 29);
    assert!(Page::Helicopter.stops_when_hidden() && !Page::LogicalSwitches.stops_when_hidden());
}
