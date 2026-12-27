// SPDX-License-Identifier: GPL-3.0-or-later

//! The file in this test was written by hand from the specification. It doesn't
//! come from a radio or a simulator.

use tx_workshop_model::{RadioSettings, Setting, Source, SwitchLetter};

const RADIO: &str = r#"checksum: 12345
semver: 3.1.0
board: t15
ownerRegistrationID: "EXAMPLE1"
currModelFilename: "model1.yml"
stickMode: 1
timezone: -3
timezoneMinutes: -2
splashMode: -4
switchesDelay: -5
dontPlayHello: 1
globalTimer: 3725
speakerVolume: 12
beepVolume: 2
varioPitch: 100
varioRange: -200
vBatWarn: 66
volumeSrc: "P1"
backlightBright: 20
backlightMode: backlight_mode_all
statusLedReady: LED_COLOR_DEFAULT
disableRtcWarning: 1
modelHeliDisabled: 1
modelCurvesDisabled: 0
mysterySetting: 42
USBMode: 9
switchConfig:
   SA:
      type: 3POS
      name: "flap"
trainer:
   mix:
      2:
         srcChn: 0
         mode: REPL
         studWeight: 80
"#;

fn read(text: &str) -> RadioSettings {
    RadioSettings::from_bytes(text.replace('\n', "\r\n").as_bytes())
}

fn get(settings: &RadioSettings, key: &str) -> Setting {
    let mut all = settings.groups().iter().flat_map(|g| &g.settings);
    all.find(|s| s.key == key).expect(key).clone()
}

#[test]
fn shows_readable_values() {
    let settings = read(RADIO);
    assert_eq!(settings.selected_model(), Some("model1.yml"));
    assert_eq!(settings.board(), Some("t15"));
    assert_eq!(settings.stick_mode(), Some(1));
    for (key, label, value) in [
        (
            "stickMode",
            "Stick mode",
            "Mode 2 (left stick: rudder and throttle)",
        ),
        ("timezone", "Time zone", "UTC-3:30"),
        ("splashMode", "Start-up picture", "15 s"),
        ("switchesDelay", "Switch middle position delay", "100 ms"),
        ("dontPlayHello", "Start-up sound", "Off"),
        ("globalTimer", "Total running time", "1:02:05"),
        ("speakerVolume", "Volume", "12 of 23"),
        ("beepVolume", "Beep volume", "2 of 4 (normal)"),
        ("varioPitch", "Climb sound pitch at zero", "800 Hz"),
        ("varioRange", "Climb sound highest pitch", "1600 Hz"),
        ("vBatWarn", "Low battery warning", "6.6 V"),
        ("volumeSrc", "Volume control", "S1"),
        ("backlightBright", "Brightness when on", "80%"),
        ("backlightMode", "Wake the screen with", "Keys and sticks"),
        ("statusLedReady", "Status light, ready", "Default (blue)"),
        ("disableRtcWarning", "Clock battery warning", "Off"),
        ("modelHeliDisabled", "Helicopter page", "Hidden"),
        ("modelCurvesDisabled", "Model curves page", "Shown"),
        ("mysterySetting", "mysterySetting", "42"),
        // Not a value the specification lists, so shown as it is.
        ("USBMode", "When USB is connected", "9"),
    ] {
        let setting = get(&settings, key);
        assert_eq!((&*setting.label, &*setting.value), (label, value));
    }
    let keys: Vec<_> = settings.groups().iter().flat_map(|g| &g.settings).collect();
    assert!(!keys.iter().any(|s| s.key == "checksum"));

    let switch = &get(&settings, "switchConfig").children[0];
    assert_eq!(switch.label, "SA");
    assert_eq!(switch.children[0].value, "3 positions");
    let throttle = &get(&settings, "trainer").children[0].children[0];
    assert_eq!(throttle.label, "Throttle");
    let values: Vec<_> = throttle.children.iter().map(|s| &*s.value).collect();
    assert_eq!(values, ["CH1", "Replace", "80%"]);
}

#[test]
fn channel_orders() {
    for (number, order) in [
        (0, "RETA"),
        (1, "REAT"),
        (17, "TAER"),
        (20, "AERT"),
        (23, "ATER"),
        (24, "24"),
    ] {
        let settings = read(&format!("templateSetup: {number}\n"));
        assert_eq!(get(&settings, "templateSetup").value, order);
    }
}

#[test]
fn debug_output_leaves_out_private_values() {
    let settings = read(RADIO);
    assert_eq!(get(&settings, "ownerRegistrationID").value, "EXAMPLE1");
    assert!(!format!("{settings:?}").contains("EXAMPLE1"));
}

#[test]
fn stepped_values() {
    for (key, number, value) in [
        ("lightAutoOff", 0, "5 s"),
        ("lightAutoOff", 2, "10 s"),
        ("lightAutoOff", 120, "600 s"),
        ("lightAutoOff", 121, "121"),
        ("speakerPitch", 0, "+0 Hz"),
        ("speakerPitch", 30, "+30 Hz"),
        ("speakerPitch", 44, "+30 Hz"),
        ("speakerPitch", 301, "301"),
    ] {
        let settings = read(&format!("{key}: {number}\n"));
        assert_eq!(get(&settings, key).value, value);
    }
}

#[test]
fn names_switches_and_knobs() {
    let text = "switchConfig:\n  SA:\n    type: 3POS\n    name: Flaps\n  SB:\n    name: \"\"\n  \
                SW2:\n    name: Lights\npotsConfig:\n  P1:\n    name: Volume\n";
    let settings = read(text);
    let label = |source| settings.names().label(&Source::parse(source));
    assert_eq!(label("SA"), "SA Flaps");
    assert_eq!(label("!SA"), "-SA Flaps");
    assert_eq!(label("SB"), "SB");
    assert_eq!(label("SW2"), "SW2 Lights");
    assert_eq!(label("P1"), "S1 Volume");
    assert_eq!(label("P2"), "S2");
}

#[test]
fn knows_which_switches_spring_back() {
    let settings = read("switchConfig:\n  SE:\n    type: TOGGLE\n  SF:\n    type: 2POS\n");
    assert!(settings.hardware().springs_back(SwitchLetter::E));
    assert!(!settings.hardware().springs_back(SwitchLetter::F));
    assert!(!settings.hardware().springs_back(SwitchLetter::A));
    // Without the setting, the way the radio is built decides.
    assert!(
        read("board: t15\n")
            .hardware()
            .springs_back(SwitchLetter::F)
    );
    assert!(
        !read("board: t15\n")
            .hardware()
            .springs_back(SwitchLetter::E)
    );
}
