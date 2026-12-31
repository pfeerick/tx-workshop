// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::PathBuf;

use tx_workshop_model::{
    Card, Error, ModuleType, NewCard, RadioSettings, RadioType, T15, TX16S_MK3,
};

/// A card such as a simulated radio makes, but shorter.
const RADIO: &str = "checksum: 12345\nsemver: 3.1.0\nboard: t15\ninternalModule: TYPE_CROSSFIRE\n\
                     stickMode: 0\ntemplateSetup: 0\ncurrModelFilename: \"model1.yml\"\nother: 5\n";

fn new_card(name: &str) -> (Card, PathBuf) {
    let folder = std::env::temp_dir().join(format!("txw-new-{}-{name}", std::process::id()));
    fs::create_dir_all(folder.join("RADIO")).unwrap();
    fs::create_dir_all(folder.join("MODELS")).unwrap();
    fs::write(folder.join("RADIO/radio.yml"), RADIO).unwrap();
    fs::write(folder.join("MODELS/model1.yml"), "semver: 3.1.0\n").unwrap();
    fs::write(folder.join("MODELS/labels.yml"), "Labels: \n").unwrap();
    (Card::open(&folder).unwrap(), folder)
}

#[test]
fn writes_the_choices_and_lets_the_radio_make_the_model() {
    let (card, folder) = new_card("choices");
    let choices = NewCard {
        stick_mode: 1,
        channel_order: 20,
        internal_module: Some(ModuleType::Multi),
    };
    card.set_up_new(&T15, &choices).unwrap();
    let text = fs::read_to_string(folder.join("RADIO/radio.yml")).unwrap();
    assert_eq!(
        text,
        "semver: 3.1.0\nboard: t15\ninternalModule: TYPE_MULTIMODULE\nstickMode: 1\n\
         templateSetup: 20\ncurrModelFilename: \"model1.yml\"\nother: 5\n"
    );
    assert_eq!(card.model_files().unwrap(), [""; 0]);
    let settings = RadioSettings::from_bytes(text.as_bytes());
    assert_eq!(settings.hardware().built_in_module, Some(ModuleType::Multi));
    assert_eq!(NewCard::on_card(&settings), Some(choices));

    let without = NewCard {
        internal_module: None,
        ..NewCard::usual(&T15)
    };
    card.set_up_new(&T15, &without).unwrap();
    let settings = card.radio_settings().unwrap();
    assert_eq!(settings.hardware().built_in_module, None);
    assert_eq!(NewCard::on_card(&settings), Some(without));
    for (old, new) in [
        ("TYPE_CROSSFIRE", "TYPE_GHOST"),
        ("TYPE_CROSSFIRE", "TYPE_SOMETHING"),
        ("templateSetup: 0", "templateSetup: 24"),
        ("stickMode: 0\n", ""),
        ("board: t15", "board: t99"),
    ] {
        let settings = RadioSettings::from_bytes(RADIO.replace(old, new).as_bytes());
        assert_eq!(NewCard::on_card(&settings), None, "{new}");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn refuses_what_the_radio_does_not_have() {
    let (card, folder) = new_card("refuses");
    let usual = NewCard::usual(&T15);
    let refuses = |radio, choices: NewCard| {
        let result = card.set_up_new(radio, &choices);
        assert!(matches!(result, Err(Error::BadValue(_))), "{choices:?}");
    };
    let with = |change: fn(&mut NewCard)| {
        let mut choices = usual.clone();
        change(&mut choices);
        choices
    };
    refuses(&T15, with(|new| new.stick_mode = 4));
    refuses(&T15, with(|new| new.channel_order = 24));
    refuses(
        &T15,
        with(|new| new.internal_module = Some(ModuleType::Ghost)),
    );
    refuses(&TX16S_MK3, usual.clone());
    fs::write(folder.join("MODELS/model2.yml"), "semver: 3.1.0\n").unwrap();
    refuses(&T15, usual.clone());

    let text = fs::read_to_string(folder.join("RADIO/radio.yml")).unwrap();
    assert_eq!(text, RADIO);
    assert_eq!(card.model_files().unwrap().len(), 2);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn channel_orders_follow_the_sticks() {
    let orders = NewCard::channel_orders(&T15);
    assert_eq!(orders.len(), 24);
    assert_eq!((&*orders[0], &*orders[17]), ("RETA", "TAER"));
    let mut radios = RadioType::ALL.iter();
    let car = radios.find(|radio| radio.is_for_cars()).unwrap();
    assert_eq!(NewCard::channel_orders(car), ["ST, TH", "TH, ST"]);

    use tx_workshop_model::Stick::*;
    let expected = [Throttle, Aileron, Elevator, Rudder];
    assert_eq!(T15.sticks_on_channels(17), expected);
    assert_eq!(car.sticks_on_channels(1), [Trigger, Steering]);
}
