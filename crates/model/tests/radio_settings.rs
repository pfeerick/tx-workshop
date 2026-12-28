// SPDX-License-Identifier: GPL-3.0-or-later

//! The file in this test was written by hand from the specification. It doesn't
//! come from a radio or a simulator.

use tx_workshop_model::*;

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
selectedTheme: "Night"
mysterySetting: 42
USBMode: 9
switchConfig:
   SA:
      type: 3POS
      name: "flap"
   SW2:
      start: START_PREVIOUS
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
        ("stickMode", "Mode", "2: Left = Rud+Thr"),
        ("timezone", "Time zone", "UTC-3:30"),
        ("splashMode", "Splash screen", "15 s"),
        ("switchesDelay", "Play delay (sw. mid pos)", "100 ms"),
        ("dontPlayHello", "Startup sound", "Off"),
        ("globalTimer", "Total running time", "1:02:05"),
        ("speakerVolume", "Volume", "12 of 23"),
        ("beepVolume", "Beep volume", "2 of 4 (normal)"),
        ("varioPitch", "Pitch zero", "800 Hz"),
        ("varioRange", "Pitch max", "1600 Hz"),
        ("vBatWarn", "Battery low", "6.6 V"),
        ("volumeSrc", "Control", "S1"),
        ("backlightBright", "ON brightness", "80%"),
        ("backlightMode", "Mode", "Both"),
        ("statusLedReady", "Ready", "Blue"),
        ("disableRtcWarning", "Check RTC voltage", "Off"),
        ("modelHeliDisabled", "Heli settings", "Off"),
        ("modelCurvesDisabled", "Curves", "On"),
        ("mysterySetting", "mysterySetting", "42"),
        // Not a value the specification lists, so shown as it is.
        ("USBMode", "USB mode", "9"),
    ] {
        let setting = get(&settings, key);
        assert_eq!((&*setting.label, &*setting.value), (label, value));
    }
    let keys: Vec<_> = settings.groups().iter().flat_map(|g| &g.settings).collect();
    assert!(!keys.iter().any(|s| s.key == "checksum"));

    let group = |title| {
        let mut groups = settings.groups().iter();
        groups.find(|group| group.title == title).expect(title)
    };
    let switches = &group("Switches").settings;
    assert_eq!(switches.len(), 1);
    assert_eq!(switches[0].label, "SA");
    assert_eq!(switches[0].children[0].value, "3POS");
    let buttons = &group("Customizable switches").settings;
    assert_eq!(buttons[0].label, "SW2");
    assert_eq!(buttons[0].children[0].value, "Last");
    assert_eq!(group("Other settings").settings.len(), 1);
    let throttle = &group("Trainer").settings[0];
    assert_eq!(throttle.label, "Throttle");
    let values: Vec<_> = throttle.children.iter().map(|s| &*s.value).collect();
    assert_eq!(values, ["CH1", "Replace", "80%"]);
}

/// Each page's groups must follow each other, for a heading above them.
#[test]
fn the_groups_go_by_page() {
    let settings = read(RADIO);
    let mut pages: Vec<_> = settings.groups().iter().map(|group| group.page).collect();
    pages.dedup();
    let expected = [
        "Radio setup",
        "Trainer",
        "Themes",
        "Hardware",
        "Other",
        "Not shown on the radio",
    ];
    assert_eq!(pages, expected);
}

#[test]
fn some_settings_are_not_on_the_radio() {
    let text = "board: t15\ncontrast: 20\nspeakerVolume: 9\nmysterySetting: 42\nswitchConfig:\n  \
                SA:\n    type: 3POS\n  SR:\n    type: 2POS\n";
    let shown = |text: &str| {
        let settings = read(text);
        let groups = settings.shown_groups().iter();
        let keys = groups
            .flat_map(|group| &group.settings)
            .map(|s| s.key.clone());
        keys.collect::<Vec<_>>()
    };
    assert_eq!(shown(text), ["speakerVolume", "SA", "board"]);
    assert_eq!(get(&read(text), "contrast").value, "20");
    assert_eq!(get(&read(text), "mysterySetting").value, "42");
    // Nobody knows what another radio shows.
    let other = text.replace("t15", "newradio");
    let expected = ["speakerVolume", "contrast", "SA", "SR", "board"];
    assert_eq!(shown(&other), expected);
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
        ("lightAutoOff", 121, "605 s"),
        ("speakerPitch", 0, "+0 Hz"),
        ("speakerPitch", 30, "+30 Hz"),
        ("speakerPitch", 44, "+30 Hz"),
        ("speakerPitch", 301, "+300 Hz"),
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

#[test]
fn an_mk3_has_more_controls() {
    let settings = read(
        "board: tx16smk3\npotsConfig:\n  SL1:\n    type: slider\n    name: Vol\n  SL2:\n    \
         type: NONE\n  EXT2:\n    type: pot\nswitchConfig:\n  SA:\n    type: 2POS\n  SH:\n    \
         type: TOGGLE\n  SI:\n    type: 3POS\n  SG:\n    type: NONE\n",
    );
    assert_eq!(settings.radio(), Some(&TX16S_MK3));
    let hardware = settings.hardware();
    let knobs: Vec<_> = hardware.knobs().map(|(n, knob)| (n, knob.label)).collect();
    // The numbers are the radio's own, so they don't move up. S1 and S2 are
    // turned off, because the radio leaves such knobs out of its file.
    assert_eq!(knobs, [(2, "LS"), (5, "EXT2")]);
    let knobs = |text: &str| read(text).hardware().knobs().count();
    assert_eq!(
        knobs("board: tx16smk3\nswitchConfig:\n  SA:\n    type: 3POS\n"),
        0
    );
    assert_eq!(knobs("board: tx16smk3\n"), 4);
    let switches: Vec<_> = hardware.switches().map(|s| s.to_string()).collect();
    assert_eq!(switches, ["SA", "SB", "SC", "SD", "SE", "SF", "SH", "SI"]);
    assert_eq!(hardware.switch(SwitchLetter::A), SwitchType::TwoPositions);
    assert_eq!(hardware.switch(SwitchLetter::B), SwitchType::ThreePositions);
    assert!(hardware.springs_back(SwitchLetter::H));
    let choices: Vec<_> = (hardware.switch_choices().iter())
        .map(ToString::to_string)
        .collect();
    for offered in ["SA2", "SB1", "SI1", "TrimT5Down", "TrimT6Up"] {
        assert!(choices.iter().any(|choice| choice == offered), "{offered}");
    }
    for left_out in ["SA1", "SG0", "SJ0"] {
        assert!(
            choices.iter().all(|choice| choice != left_out),
            "{left_out}"
        );
    }

    let label = |source| settings.names().label(&Source::parse(source));
    assert_eq!(label("SL1"), "LS Vol");
    assert_eq!(label("!SL2"), "-RS");
    assert_eq!(label("T5"), "Trim T5");
    let support = |source: &str| Source::parse(source).support(&TX16S_MK3);
    for available in ["SL1", "EXT1", "SG", "SJ", "T6", "gv(14)"] {
        assert_eq!(support(available), Support::Available, "{available}");
        assert_eq!(Source::parse(available).to_string(), available);
    }
    assert_eq!(support("P3"), Support::Missing);

    assert_eq!(read("board: other\n").radio(), None);
    assert_eq!(read("stickMode: 1\n").radio(), Some(&T15));
}

/// The numbers were measured in simulated radios (2026-12-28).
#[test]
fn settings_change_the_sounds() {
    let tones = |settings: &str, sound| read(&format!("board: t15\n{settings}")).tones(sound);
    let beep = |hertz, milliseconds| Tone {
        hertz,
        rise: 0,
        milliseconds,
        pause: 20,
    };
    for (settings, hertz, milliseconds) in [
        ("", 2250, 60),
        ("speakerPitch: 40\nbeepLength: 0\n", 2280, 20),
        ("speakerPitch: 45\nbeepLength: 1\n", 2295, 30),
        ("speakerPitch: 300\nbeepLength: 2\n", 2550, 60),
        ("beepLength: 3\n", 2250, 120),
        ("beepLength: 4\n", 2250, 180),
        ("speakerPitch: x\nbeepLength: -2\n", 2250, 60),
    ] {
        let expected = [beep(hertz, milliseconds)];
        assert_eq!(tones(settings, Sound::Beep1), expected, "{settings}");
    }
    let cheep = tones("beepLength: 4\n", Sound::Cheep);
    assert_eq!(cheep.len(), 3);
    assert_eq!((cheep[0].rise, cheep[0].milliseconds), (20, 240));
    // How long each takes, with the pause at its end.
    let times = Sound::ALL.iter().map(|sound| {
        let tones = tones("", *sound).into_iter();
        tones
            .map(|tone| tone.milliseconds + tone.pause)
            .sum::<u32>()
    });
    let expected = [
        80, 140, 220, 480, 480, 300, 1320, 1320, 600, 1560, 700, 680, 420, 540, 1360, 1560,
    ];
    assert!(times.eq(expected));
}

#[test]
fn settings_silence_the_sounds() {
    let actions = [
        Action::PlaySound {
            sound: Sound::Beep1,
            repeat: Repeat::Once,
        },
        Action::PlayTrack {
            file: "gear".into(),
            repeat: Repeat::Once,
        },
        Action::PlayMusic {
            file: "gear".into(),
        },
        Action::Plain(PlainAction::Vario),
    ];
    for (mode, expected) in [
        ("mode_quiet", [true, true, true, false]),
        ("mode_alarms", [true, false, false, false]),
        ("mode_nokeys", [false; 4]),
        ("mode_all", [false; 4]),
    ] {
        let settings = read(&format!("board: t15\nbeepMode: {mode}\n"));
        let silent = actions.each_ref().map(|action| settings.silences(action));
        assert_eq!(silent, expected, "{mode}");
    }
}
