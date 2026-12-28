// SPDX-License-Identifier: GPL-3.0-or-later

//! Whole models, setting by setting.

use tx_workshop_describe::{Described, Item, ItemKind, differences};
use tx_workshop_model::{Model, Part, RadioSettings, RadioType};

const GLIDER: &str = include_str!("glider.yml");
const QUAD: &str = include_str!("quad.yml");
const RADIO: &str = include_str!("radio.yml");

fn radio(board: &str) -> RadioSettings {
    let radio = RadioSettings::from_bytes(RADIO.replace("tx16smk3", board).as_bytes());
    assert_eq!(radio.hardware().radio.board, board);
    radio
}

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.into())
}

fn described(text: &str, board: &str) -> Described {
    let radio = radio(board);
    Described::new(&model(text), radio.names(), radio.hardware())
}

fn neutral(text: &str, board: &str, renumber: &dyn Fn(ItemKind, u32) -> u32) -> Described {
    Described::neutral(&model(text), radio(board).hardware(), renumber)
}

fn all(described: &Described) -> Vec<Item> {
    let parts = Part::ALL.iter();
    parts.flat_map(|part| described.items(*part)).collect()
}

fn find(items: &[Item], kind: ItemKind, number: u32, line: u32) -> &Item {
    let mut found = (items.iter())
        .filter(|item| (item.id.kind, item.id.number, item.id.line) == (kind, number, line));
    let item = found.next().unwrap();
    assert_eq!(found.next(), None, "{:?} is there twice", item.id);
    item
}

/// What isn't as in a new model, except for the name.
fn changed(item: &Item) -> String {
    let settings =
        (item.settings.iter()).filter(|setting| !setting.is_default && setting.key.name != "name");
    let texts: Vec<_> = settings
        .map(|setting| format!("{}: {}", setting.label, setting.value))
        .collect();
    texts.join("; ")
}

#[test]
fn nothing_is_changed_in_an_empty_model() {
    for radio in RadioType::ALL {
        for item in all(&described("", radio.board)) {
            assert_eq!(changed(&item), "", "{} on {}", item.label, radio.board);
        }
    }
}

#[test]
fn a_module_can_register_its_receivers() {
    let id = |module: &str, id: &str| {
        let text = format!("moduleData:\n   1:\n      type: {module}\n{id}");
        let items = described(&text, "tx16smk3").items(Part::Transmitter);
        assert!(!format!("{items:?}").contains("EXAMPLE"));
        let module = find(&items, ItemKind::Module, 2, 0);
        module.get("registration").map(|own| own.value.clone())
    };
    let own = "modelRegistrationID: \"EXAMPLE1\"\n";
    assert_eq!(id("TYPE_R9M_PXX2", own).as_deref(), Some("EXAMPLE1"));
    assert_eq!(id("TYPE_R9M_PXX2", "").as_deref(), Some("None yet"));
    assert_eq!(id("TYPE_CROSSFIRE", own), None);

    let [mine, theirs] = ["EXAMPLE1", "EXAMPLE2"]
        .map(|id| described(&format!("modelRegistrationID: \"{id}\"\n"), "tx16smk3"));
    let found = differences(&mine, &theirs, &[Part::RegistrationId]);
    assert_eq!(found[0].theirs, ["EXAMPLE2"]);
    assert!(!format!("{found:?}").contains("EXAMPLE"));
}

#[test]
fn describes_a_whole_model() {
    let items = all(&described(GLIDER, "tx16smk3"));
    let expected = [
        (
            ItemKind::OutputLimits,
            0,
            0,
            "Extended limits: Yes, up to 150%",
        ),
        (ItemKind::Mix, 1, 0, "Source: I01 Ail; Curve: Diff GV1 Dif"),
        (
            ItemKind::Mix,
            1,
            1,
            "Source: I04 Brk; Weight: 45%; Offset: -10%; On when: L02; \
             Flight modes: Only in FM2; Delay down: 0.5 s; Slow up: 1.5 s; Slow down: 2 s",
        ),
        (
            ItemKind::Mix,
            3,
            1,
            "Source: I04 Brk; Weight: GV2 Cam; On when: FM2; Curve: CV2 Brk from right to left",
        ),
        (
            ItemKind::Mix,
            5,
            1,
            "Source: Thr; Combine: Replaces; On when: L01; Warning while on: Sound 2",
        ),
        (
            ItemKind::InputLine,
            1,
            0,
            "Source: Ail; Weight: 70%; Used when: SB↓; Curve: Expo 25%",
        ),
        (ItemKind::InputLine, 1, 1, "Source: Ail; Curve: Expo 40%"),
        (
            ItemKind::InputLine,
            4,
            0,
            "Source: Thr; Offset: 5%; Trim: None",
        ),
        (
            ItemKind::Output,
            1,
            0,
            "Min: -80%; Max: 80%; Subtrim: -3.5%",
        ),
        (
            ItemKind::Output,
            2,
            0,
            "Min: -110%; Max: 110%; With a subtrim: Keep the slope; Direction: Reversed",
        ),
        (ItemKind::Output, 3, 0, "Curve: CV1 Ele; Centre: 1512 µs"),
        (
            ItemKind::Curve,
            2,
            0,
            "Type: Custom; Points: (-100, -100), (-60, -100), (0, 10), (40, 60), (100, 80)",
        ),
        (
            ItemKind::FlightMode,
            1,
            0,
            "Switch: SA↑ Mode; Fade in: 0.5 s; Fade out: 1 s; Trim Ele: FM0 Cruise -20; \
             GV1 Dif: 40%",
        ),
        (
            ItemKind::FlightMode,
            2,
            0,
            "Switch: SA↓ Mode; Fade in: 1.5 s; Trim Thr: None; GV1 Dif: 60%; \
             GV2 Cam: As in FM1 Launch",
        ),
        (
            ItemKind::GlobalVariable,
            1,
            0,
            "Lowest: 0%; Highest: 100%; Unit: %",
        ),
        (
            ItemKind::LogicalSwitch,
            1,
            0,
            "Function: Sticky; On when: From L03 until !SF↓ Mot; Keep its state: Yes",
        ),
        (
            ItemKind::LogicalSwitch,
            4,
            0,
            "Function: a<x; On when: Sensor 1 RxBt is below 10.2 V; Delay: 2 s",
        ),
        (
            ItemKind::SpecialFunction,
            1,
            0,
            "On when: L04; Function: Play Track; Value: “lowbat”; Repeat: Every 10 s",
        ),
        (
            ItemKind::SpecialFunction,
            6,
            0,
            "On when: FM1; Function: Reset; Value: Tmr1; Turned on: No",
        ),
        (
            ItemKind::Timer,
            1,
            0,
            "Mode: Start; Switch: SA↓ Mode; Start: 10:00; Countdown: Voice & Haptic; \
             Countdown from: 30 s; Minute call: Yes; Persistent: Flight; Stored time: -2:05",
        ),
        (
            ItemKind::Setup,
            1,
            0,
            "Labels: Gliders, Club field; Picture: ventus.png",
        ),
        (
            ItemKind::Setup,
            3,
            0,
            "Source: CH5 ESC; Trim idle only: Yes",
        ),
        (ItemKind::Checks, 2, 0, "SA Mode: Up; SF Mot: Down"),
        (ItemKind::Checks, 3, 0, "Pots & sliders: On; S1: At -100%"),
        (
            ItemKind::Sensor,
            4,
            0,
            "Value: Consumpt (mAh used): Sensor 1 RxBt; Unit: mAh; Persistent: Yes",
        ),
        (ItemKind::Module, 1, 0, "Mode: CRSF; Channels: CH1 to CH16"),
        (
            ItemKind::Module,
            2,
            0,
            "Mode: MULTI; Protocol: FrSky X; Subtype: CH_16; Channels: CH1 to CH12; \
             Failsafe: Custom",
        ),
        (ItemKind::Failsafe, 1, 0, "Failsafe: 50%"),
        (ItemKind::Failsafe, 5, 0, "Failsafe: -100%"),
        (ItemKind::Pages, 0, 0, "Heli: Off; Flight modes: On"),
        (
            ItemKind::MainScreen,
            1,
            0,
            "Show: Top bar, Flight mode, Trims; Widget 1: Value (Source: Sensor 3 Alt); \
             Widget 2: Timer (Timer source: Timer 2); Widget 3: Model info",
        ),
        (
            ItemKind::TopBar,
            0,
            0,
            "Place 1: Radio Info; Place 2: Date & Time",
        ),
    ];
    for (kind, number, line, text) in expected {
        let item = find(&items, kind, number, line);
        assert_eq!(changed(item), text);
        assert!(item.is_used);
    }
    let stored: Vec<_> = (items.iter().flat_map(|item| &item.settings))
        .filter(|setting| setting.is_stored)
        .map(|setting| setting.label.as_str())
        .collect();
    assert_eq!(stored, ["Stored time"; 3]);
}

#[test]
fn describes_a_model_of_a_radio_without_colour() {
    let items = all(&described(QUAD, "gx12"));
    for (kind, number, text) in [
        (
            ItemKind::SpecialFunction,
            2,
            "On when: SB↓; Function: Brightness; Value: from S1",
        ),
        (
            ItemKind::Button,
            1,
            "Group: None; At startup: Off; On colour: #FF8000",
        ),
        (ItemKind::ButtonGroup, 1, "At startup: SW2"),
        (ItemKind::UsbChannel, 5, "Mode: Btn 0, Normal, Push"),
        (
            ItemKind::TelemetryScreen,
            1,
            "Type: Values; Line 1: Sensor 2 RxBt, Tmr1; Line 2: Sensor 1 RQly",
        ),
        (
            ItemKind::TelemetryScreen,
            2,
            "Type: Bars; Bar 1: Sensor 2 RxBt from 13.2 V to 16.8 V",
        ),
    ] {
        assert_eq!(changed(find(&items, kind, number, 0)), text);
    }
    assert!(
        items
            .iter()
            .all(|item| item.id.kind != ItemKind::MainScreen)
    );
}

#[test]
fn neutral_words_have_the_same_places() {
    for (text, board) in [
        (GLIDER, "tx16smk3"),
        (GLIDER, "t15"),
        (QUAD, "gx12"),
        ("", "nb4p"),
    ] {
        let shown = all(&described(text, board));
        let compared = all(&neutral(text, board, &|_, number| number));
        assert_eq!(shown.len(), compared.len());
        for (shown, compared) in shown.iter().zip(&compared) {
            let place = |item: &Item| {
                let keys = item.settings.iter();
                let keys = keys.map(|setting| (setting.key, setting.is_default, setting.is_stored));
                (
                    item.id,
                    item.label.clone(),
                    item.name.clone(),
                    item.is_used,
                    keys.collect::<Vec<_>>(),
                )
            };
            assert_eq!(place(shown), place(compared));
        }
    }
}

#[test]
fn neutral_words_refer_to_things_by_the_other_number() {
    let swap = |kind, number| match (kind, number) {
        (ItemKind::Input, 1) => 2,
        (ItemKind::Input, 4) => 1003,
        (ItemKind::Curve, 2) => 7,
        (ItemKind::FlightMode, 2) => 4,
        (ItemKind::FlightMode, 0) => 3,
        (ItemKind::GlobalVariable, 1) => 1000,
        (ItemKind::LogicalSwitch, 2) => 12,
        (ItemKind::LogicalSwitch, 4) => 1001,
        (ItemKind::Sensor, 1) => 9,
        (ItemKind::Sensor, 3) => 1002,
        (ItemKind::Timer, 1) => 3,
        (ItemKind::Timer, 2) => 1,
        (_, number) => number,
    };
    let items = all(&neutral(GLIDER, "tx16smk3", &swap));
    for (kind, number, line, text) in [
        (ItemKind::Mix, 1, 0, "Source: I02; Curve: Diff GV1000"),
        (
            ItemKind::Mix,
            1,
            1,
            "Source: I1003; Weight: 45%; Offset: -10%; On when: L12; \
             Flight modes: Only in FM4; Delay down: 0.5 s; Slow up: 1.5 s; Slow down: 2 s",
        ),
        (
            ItemKind::Mix,
            3,
            1,
            "Source: I1003; Weight: GV2; On when: FM4; Curve: CV7 from right to left",
        ),
        (
            ItemKind::FlightMode,
            1,
            0,
            "Switch: SA↑; Fade in: 0.5 s; Fade out: 1 s; Trim Ele: FM3 -20; GV1000: 40%",
        ),
        (
            ItemKind::LogicalSwitch,
            4,
            0,
            "Function: a<x; On when: Sensor 9 is below 10.2 V; Delay: 2 s",
        ),
        (
            ItemKind::SpecialFunction,
            1,
            0,
            "On when: L1001; Function: Play Track; Value: “lowbat”; Repeat: Every 10 s",
        ),
        (
            ItemKind::SpecialFunction,
            6,
            0,
            "On when: FM1; Function: Reset; Value: Tmr3; Turned on: No",
        ),
        (
            ItemKind::Setup,
            1,
            0,
            "Labels: Club field, Gliders; Picture: ventus.png",
        ),
        (ItemKind::Setup, 3, 0, "Source: CH5; Trim idle only: Yes"),
        (
            ItemKind::Sensor,
            4,
            0,
            "Value: Consumpt (mAh used): Sensor 9; Unit: mAh; Persistent: Yes",
        ),
        (
            ItemKind::MainScreen,
            1,
            0,
            "Show: Top bar, Flight mode, Trims; Widget 1: Value (Source: Sensor 1002); \
             Widget 2: Timer (Timer source: Timer 1); Widget 3: Model info",
        ),
    ] {
        assert_eq!(changed(find(&items, kind, number, line)), text);
    }
    let mode = find(&items, ItemKind::FlightMode, 1, 0);
    let variables = mode
        .settings
        .iter()
        .filter(|setting| setting.key.name == "variable");
    let numbers: Vec<_> = variables.map(|setting| setting.key.number).collect();
    assert_eq!(numbers[..3], [1000, 2, 3]);
}

#[test]
fn neutral_words_are_the_same_for_every_radio() {
    let words = |board| {
        let items = all(&neutral(QUAD, board, &|_, number| number));
        let functions = [1, 2].map(|number| {
            let function = find(&items, ItemKind::SpecialFunction, number, 0);
            function.get("function").unwrap().value.clone()
        });
        functions.join(", ")
    };
    assert_eq!(words("gx12"), "Play Track, Backlight");
    assert_eq!(words("tx16smk3"), "Play Track, Backlight");
}
