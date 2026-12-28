// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification and
//! from the names of the settings. They don't come from a radio or a simulator.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use tx_workshop_model::*;

/// Has every setting that this library knows, whichever radio has it.
/// With this checksum, the radio doesn't check it.
const RADIO: &str = r#"checksum: 0
semver: 2.11.0
board: t15
# Kept as it is
ownerRegistrationID: "EXAMPLE1"
currModelFilename: "model1.yml"
calib:
   LH:
      mid: 1019
      spanNeg: 987
      spanPos: 1003
stickMode: 1
templateSetup: 0
timezone: -3
timezoneMinutes: -2
adjustRTC: 0
gpsFormat: 0
imperial: 0
ppmunit: 0
countryCode: 0
USBMode: 0
hatsMode: TRIMS_ONLY
splashMode: 0
pwrOnSpeed: 0
pwrOffSpeed: 0
pwrOffIfInactive: 0
disablePwrOnOffHaptic: 0
usbChargeDisabled: 0
switchesDelay: 0
dontPlayHello: 0
globalTimer: 3725
ttsLanguage: "en"
uiLanguage: "en"
beepMode: mode_all
hapticMode: mode_nokeys
speakerVolume: 12
beepVolume: 2
wavVolume: 2
backgroundVolume: 2
varioVolume: 2
beepLength: 2
PPM_Multiplier: 0
hapticLength: 2
hapticStrength: 2
speakerPitch: 0
varioPitch: 0
varioRange: 0
varioRepeat: 0
volumeSrc: "NONE"
vBatWarn: 66
vBatMin: 60
vBatMax: 84
txVoltageCalibration: 0
inactivityTimer: 10
disableMemoryWarning: 0
disableAlarmWarning: 0
disableRssiPoweroffAlarm: 0
disableTrainerPoweroffAlarm: 0
disableRtcWarning: 0
backlightMode: backlight_mode_all
lightAutoOff: 2
backlightBright: 0
blOffBright: 50
contrast: 20
backlightColor: 0
invertLCD: 0
backlightSrc: "NONE"
keysBacklight: 0
alarmsFlash: 0
statusLedDim: 0
statusLedSrc: "NONE"
statusLedError: LED_COLOR_DEFAULT
statusLedReady: LED_COLOR_DEFAULT
statusLedEmit: LED_COLOR_DEFAULT
radioThemesDisabled: 0
radioGFDisabled: 0
radioTrainerDisabled: 0
modelHeliDisabled: 0
modelFMDisabled: 0
modelGVDisabled: 0
modelCurvesDisabled: 0
modelLSDisabled: 0
modelSFDisabled: 0
modelCustomScriptsDisabled: 0
modelTelemetryDisabled: 0
modelSelectLayout: 0
modelQuickSelect: 0
labelSingleSelect: 0
labelMultiMode: 0
favMultiMode: 0
keyLockEnabled: 0
oneLogPerDay: 0
noJitterFilter: 0
audioMuteEnable: 0
trainerTipOnly: 0
internalModule: TYPE_CROSSFIRE
internalModuleBaudrate: 0
antennaMode: MODE_INTERNAL
uartSampleMode: 0
bluetoothMode: OFF
bluetoothName: "EXAMPLE2"
imuInvert: 0
stickDeadZone: 0
mysterySetting: 42
customFn:
   0:
      swtch: "SA0"
      func: PLAY_SOUND
      def: "Bp1,1,1x"
   3:
      swtch: "SB2"
      func: VOLUME
      def: "P1,1"
switchConfig:
   SA:
      name: "Flp"
      type: 3POS
   SW2:
      name: ""
      type: 2POS
      start: START_PREVIOUS
      onColor:
         r: 255
         g: 255
         b: 255
potsConfig:
   P1:
      type: with_detent
      inv: 0
      name: ""
trainer:
   mix:
      2:
         srcChn: 0
         mode: REPL
         studWeight: 80
keyShortcuts:
   0:
      shortcut: MODEL_SETUP
qmFavorites:
   0:
      shortcut: TOOLS_APPS
selectedTheme: "Dark"
"#;

fn contents(text: &str) -> Vec<u8> {
    text.replace('\n', "\r\n").into_bytes()
}

/// With the checksum that a radio gives it. The text has another one.
fn with_checksum(text: &str) -> String {
    let (_, rest) = text.split_once('\n').unwrap();
    let checksum = contents(rest).iter().fold(0xFFFF, |crc: u16, byte| {
        (0..8).fold(crc ^ (u16::from(*byte) << 8), |crc, _| match crc >> 15 {
            0 => crc << 1,
            _ => crc << 1 ^ 0x1021,
        })
    });
    format!("checksum: {checksum}\n{rest}")
}

fn read(text: &str) -> RadioFile {
    RadioFile::from_bytes("radio.yml", contents(text))
}

fn on(board: &str) -> RadioFile {
    read(&RADIO.replace("board: t15", &format!("board: {board}")))
}

fn text(file: &RadioFile) -> String {
    let text = String::from_utf8(file.to_bytes()).unwrap();
    assert_eq!(text.matches('\n').count(), text.matches("\r\n").count());
    text.replace("\r\n", "\n")
}

fn choice(code: &str) -> RadioValue {
    RadioValue::Choice(code.to_owned())
}

fn name(text: &str) -> RadioValue {
    RadioValue::Text(text.to_owned())
}

/// The path of a setting, written with dots.
fn at(path: &str) -> Vec<&str> {
    path.split('.').collect()
}

fn control(file: &RadioFile, path: &str) -> Option<RadioControl> {
    file.settings().setting(&at(path))?.control.clone()
}

fn labels(file: &RadioFile, path: &str) -> Vec<String> {
    match control(file, path) {
        Some(RadioControl::Choices { choices, .. }) => {
            choices.into_iter().map(|choice| choice.label).collect()
        }
        other => panic!("{path}: {other:?}"),
    }
}

/// Every setting that can be changed.
fn editable(file: &RadioFile) -> Vec<Setting> {
    fn visit(settings: &[Setting], all: &mut Vec<Setting>) {
        for setting in settings {
            if setting.control.is_some() {
                all.push(setting.clone());
            }
            visit(&setting.children, all);
        }
    }
    let mut all = Vec::new();
    for group in file.settings().groups() {
        visit(&group.settings, &mut all);
    }
    all
}

/// Enough of its values to try, with the first and last one.
fn values(control: &RadioControl) -> Vec<RadioValue> {
    match control {
        RadioControl::OnOff(_) => [true, false].map(RadioValue::OnOff).into(),
        RadioControl::Choices { choices, .. } => {
            let step = choices.len().div_ceil(3);
            let some = choices.iter().rev().step_by(step);
            let some = some.chain(choices.first());
            some.map(|c| choice(&c.code)).collect()
        }
        RadioControl::Number(number) => {
            let (lowest, highest) = (*number.limits.start(), *number.limits.end());
            [lowest, lowest + number.step, highest]
                .map(RadioValue::Number)
                .into()
        }
        RadioControl::Text { max_bytes, .. } => {
            // Only a name of a switch or knob can be empty.
            let shortest = if *max_bytes == 3 { "" } else { "a" };
            ["Abc", "\"\\\"", shortest, "- 1"].map(name).into()
        }
        RadioControl::Colour(_) => [0, 0x12_34_56, 0xFF_FF_FF].map(RadioValue::Colour).into(),
    }
}

/// The lines that are only in one of two texts.
fn changed_lines(before: &str, after: &str) -> Vec<String> {
    let after: Vec<_> = after.lines().collect();
    let gone = before.lines().filter(|line| !after.contains(line));
    gone.map(str::to_owned).collect()
}

#[test]
fn only_the_changed_line_changes() {
    let mut file = read(RADIO);
    assert!(!file.has_changes());
    assert_eq!(text(&file), RADIO);
    // What it already is changes nothing, however it is written.
    file.set(&["stickMode"], &choice("1")).unwrap();
    file.set(&["statusLedError"], &choice("LED_COLOR_RED"))
        .unwrap();
    assert!(!file.has_changes());

    file.set(&["dontPlayHello"], &RadioValue::OnOff(false))
        .unwrap();
    file.set(&["volumeSrc"], &choice("SA")).unwrap();
    file.set(&["switchConfig", "SW2", "start"], &choice("START_ON"))
        .unwrap();
    file.set(&["speakerVolume"], &RadioValue::Number(23))
        .unwrap();
    assert!(file.has_changes());
    let expected = RADIO
        .replace("checksum: 0\n", "")
        .replace("dontPlayHello: 0", "dontPlayHello: 1")
        .replace("volumeSrc: \"NONE\"", "volumeSrc: \"SA\"")
        .replace("START_PREVIOUS", "START_ON")
        .replace("speakerVolume: 12", "speakerVolume: 23");
    assert_eq!(text(&file), expected);

    // Undoing it all by hand gives the file back, with its checksum.
    file.set(&["dontPlayHello"], &RadioValue::OnOff(true))
        .unwrap();
    file.set(&["volumeSrc"], &choice("NONE")).unwrap();
    file.set(&["switchConfig", "SW2", "start"], &choice("START_PREVIOUS"))
        .unwrap();
    file.set(&["speakerVolume"], &RadioValue::Number(12))
        .unwrap();
    assert_eq!(file.to_bytes(), contents(RADIO));
}

/// Every value that any radio offers can be written, and reads back as itself.
#[test]
fn every_offered_value_works() {
    let mut seen = HashSet::new();
    for radio in RadioType::ALL {
        let file = on(radio.board);
        let settings = editable(&file);
        assert!(settings.len() > 50, "{}", radio.board);
        for setting in settings {
            // The same on another radio needs no second look.
            if !seen.insert(format!("{setting:?}{:?}", setting.path)) {
                continue;
            }
            let mut last = file.clone();
            for value in values(setting.control.as_ref().unwrap()) {
                let mut changed = file.clone();
                let what = format!("{} {:?} {value:?}", radio.board, setting.path);
                changed.set(&setting.path, &value).expect(&what);
                let path: Vec<_> = setting.path.iter().map(String::as_str).collect();
                let now = control(&changed, &path.join("."));
                assert_eq!(now.and_then(|now| now.value()), Some(value), "{what}");
                let before = String::from_utf8(contents(RADIO)).unwrap();
                let gone = changed_lines(&before, &text(&changed));
                assert!(gone.len() <= 5, "{what}: {gone:?}");
                assert!(text(&changed).contains("spanNeg: 987"));
                last = changed;
            }
            // The USB port depends on the built-in module.
            let most = 1 + usize::from(setting.path == ["internalModule"]);
            let changes = last.changes().len();
            assert_eq!(changes > 0, last.has_changes());
            assert!(changes <= most, "{:?}: {changes}", setting.path);
        }
    }
}

#[test]
fn some_settings_only_show() {
    let file = read(RADIO);
    for path in [
        "semver",
        "board",
        "globalTimer",
        "calib.LH.mid",
        "mysterySetting",
        // The T15 has none of these.
        "antennaMode",
        "bluetoothMode",
        "bluetoothName",
        "trainerTipOnly",
        "contrast",
        "backlightColor",
        "invertLCD",
    ] {
        let mut file = file.clone();
        assert!(file.settings().setting(&at(path)).is_some(), "{path}");
        assert_eq!(control(&file, path), None, "{path}");
        let error = file.set(&at(path), &choice("1")).unwrap_err();
        assert!(matches!(error, Error::BadValue(_)), "{path}");
        assert!(!file.has_changes());
    }
    // Reading a file without the wish to change it offers nothing.
    let settings = RadioSettings::from_bytes(&contents(RADIO));
    assert_eq!(settings.setting(&["stickMode"]).unwrap().control, None);
    assert_eq!(settings.setting(&["serialPort"]), None);
}

#[test]
fn choices_follow_the_radio() {
    let t15 = read(RADIO);
    let number = |file: &RadioFile, path: &str| match control(file, path) {
        Some(RadioControl::Number(number)) => (number.value.unwrap(), number.limits),
        other => panic!("{path}: {other:?}"),
    };
    assert_eq!(number(&t15, "speakerVolume"), (12, 0..=23));
    assert_eq!(number(&on("tx16smk3"), "speakerVolume"), (12, 0..=20));
    // The screen is never darker than when it is dimmed.
    assert_eq!(number(&t15, "backlightBright"), (100, 50..=100));
    assert_eq!(number(&t15, "blOffBright"), (50, 1..=100));
    assert_eq!(number(&on("h17"), "blOffBright"), (50, 35..=100));
    // The C14 goes up to 99.
    assert_eq!(number(&on("c14"), "backlightBright"), (99, 50..=99));
    let dimmed = RADIO.replace("backlightBright: 0", "backlightBright: 40");
    assert_eq!(number(&read(&dimmed), "blOffBright"), (50, 1..=60));
    let dimmed = read(&dimmed.replace("board: t15", "board: c14"));
    assert_eq!(number(&dimmed, "blOffBright"), (50, 1..=59));
    assert_eq!(number(&t15, "vBatMin"), (60, 30..=83));
    assert_eq!(number(&t15, "vBatMax"), (84, 61..=160));
    assert_eq!(number(&on("zorro"), "contrast"), (20, 10..=30));
    assert_eq!(number(&on("gx12"), "contrast"), (20, 2..=254));
    assert_eq!(control(&on("gx12"), "backlightBright"), None);
    let label = |board: &str| {
        on(board)
            .settings()
            .setting(&["contrast"])
            .unwrap()
            .label
            .clone()
    };
    assert_eq!([label("zorro"), label("gx12")], ["Contrast", "Brightness"]);
    // Without a colour screen, the light can stay off. The others take that for
    // the first choice.
    let off = RADIO.replace("backlight_mode_all", "backlight_mode_off");
    for (board, choices, first) in [("t15", 4, "Keys"), ("zorro", 5, "OFF")] {
        let file = read(&off.replace("board: t15", &format!("board: {board}")));
        let offered = labels(&file, "backlightMode");
        assert_eq!((offered.len(), &*offered[0]), (choices, first));
        let now = file.settings();
        assert_eq!(now.setting(&["backlightMode"]).unwrap().value, first);
    }

    assert_eq!(
        labels(&t15, "switchConfig.SE.type"),
        ["None", "Toggle", "2POS"]
    );
    assert_eq!(
        labels(&t15, "switchConfig.SA.type"),
        ["None", "Toggle", "2POS", "3POS"]
    );
    // A switch in a knob's place can have any type.
    assert_eq!(labels(&on("tx16smk3"), "switchConfig.FL1.type").len(), 4);
    let knobs = labels(&t15, "potsConfig.P1.type");
    assert!(!knobs.iter().any(|label| label == "Switch"));
    let knobs = labels(&on("tx16smk3"), "potsConfig.P1.type");
    assert!(knobs.iter().any(|label| label == "Switch"));

    // P2 isn't in the file, so it is turned off. The same goes for the whole list.
    let sources = labels(&t15, "volumeSrc");
    assert_eq!(sources[..3], ["---", "S1", "SA Flp"], "{sources:?}");
    let sources = labels(&read("board: t15\nvolumeSrc: NONE\n"), "volumeSrc");
    assert_eq!(sources[..2], ["---", "SA"], "{sources:?}");

    for (board, count) in [("t20", 4), ("tprov2", 4), ("t20v2", 6)] {
        let speeds = labels(&on(board), "internalModuleBaudrate");
        assert_eq!(speeds.len(), count, "{board}");
        assert_eq!((&*speeds[0], &*speeds[3]), ("115k", "1.87M"));
    }
    for (board, has_it) in [("t15", false), ("x9d+2019", false), ("zorro", true)] {
        assert_eq!(control(&on(board), "invertLCD").is_some(), has_it);
    }
    for (board, external, needs_xjt) in [
        ("v12", "External", false),
        ("x10", "External", true),
        ("x10express", "External", true),
        ("x12s", "Internal + External", true),
    ] {
        let file = on(board);
        let modes = labels(&file, "antennaMode");
        assert_eq!(modes, ["Internal", "Ask", "Per model", external], "{board}");
        let settings = file.settings();
        let caution = settings.setting(&["antennaMode"]).unwrap().caution.unwrap();
        assert_eq!(caution.contains("XJT"), needs_xjt, "{board}");
    }
    let sources = labels(&on("tx16smk3"), "volumeSrc");
    assert!(sources.iter().any(|label| label == "Ambient light"));

    // In tenths. On the radio's trainer page it is the last one.
    assert_eq!(number(&t15, "PPM_Multiplier"), (10, 0..=50));

    // Only the newer processor can read a normal SBUS receiver.
    let normal = |board: &str| {
        let file = on(board);
        ["serialPort.AUX1.mode", "serialPort.AUX2.mode"]
            .into_iter()
            .filter(|port| control(&file, port).is_some())
            .flat_map(|port| labels(&file, port))
            .any(|label| label.starts_with("SBUS Trainer ("))
    };
    let newer = RadioType::ALL.iter().map(|radio| radio.board);
    let mut newer: Vec<_> = newer.filter(|board| normal(board)).collect();
    newer.sort_unstable();
    // Seven more have it, but no port to use it on.
    let expected = [
        "gx10", "gx15", "h17", "t15h7", "tx15", "tx16smk3", "v12", "v15",
    ];
    assert_eq!(newer, expected);

    let usb = labels(&t15, "serialPort.VCP.mode");
    assert_eq!(usb, ["Telem Mirror", "LUA", "CLI"]);
    // With a built-in CRSF module, no radio leaves it off.
    let mut usb = on("tx16s");
    assert_eq!(labels(&usb, "serialPort.VCP.mode")[0], "Telem Mirror");
    let chosen = |file: &RadioFile| {
        let path = at("serialPort.VCP.mode");
        file.settings().setting(&path).unwrap().value.clone()
    };
    assert_eq!(chosen(&usb), "CLI");
    (usb.set(&["internalModule"], &choice("TYPE_MULTIMODULE"))).unwrap();
    assert_eq!(labels(&usb, "serialPort.VCP.mode")[0], "OFF");
    assert_eq!(chosen(&usb), "OFF");
    // One port of the X12S belongs to its own GPS.
    let x12s = on("x12s");
    assert_eq!(labels(&x12s, "serialPort.AUX2.mode"), ["GPS"]);
    let first = labels(&x12s, "serialPort.AUX1.mode");
    assert!(!first.iter().any(|label| label == "GPS"), "{first:?}");
    let modules = labels(&on("tx16s"), "internalModule");
    assert_eq!(modules.len(), 4, "{modules:?}");
    assert_eq!(labels(&on("tx16smk3"), "internalModule"), ["CRSF"]);
    // The file has one that this radio can't have.
    assert_eq!(labels(&on("nv14"), "internalModule"), ["AFHDS2A", "CRSF"]);
    let caution = |path: &str| t15.settings().setting(&at(path)).unwrap().caution;
    assert!(caution("switchConfig.SA.type").is_some());
    assert!(caution("switchConfig.SA.name").is_none());
    assert!(caution("modelSFDisabled").is_some());
    assert!(caution("modelCurvesDisabled").is_none());

    // The small screens show the global variables again after a restart.
    assert_eq!(control(&on("gx12"), "modelGVDisabled"), None);
    assert!(control(&on("gx12"), "modelLSDisabled").is_some());
    assert!(control(&on("x9d+2019"), "modelGVDisabled").is_some());

    let hides = read(&RADIO.replace("modelGVDisabled: 0", "modelGVDisabled: 1")).settings();
    assert!(hides.hides(Page::GlobalVariables));
    let small = RADIO.replace("modelGVDisabled: 0", "modelGVDisabled: 1");
    let small = read(&small.replace("board: t15", "board: gx12")).settings();
    assert!(!small.hides(Page::GlobalVariables));
    assert_eq!(small.setting(&["modelGVDisabled"]).unwrap().value, "On");

    // A key that isn't in the file has its usual page, which no other can have.
    let codes = |file: &RadioFile, path: &str| match control(file, path) {
        Some(RadioControl::Choices { choices, .. }) => {
            choices.into_iter().map(|choice| choice.code).collect()
        }
        _ => Vec::new(),
    };
    let mdl = codes(&t15, "keyShortcuts.0.shortcut");
    assert!(mdl.contains(&"MODEL_SETUP".to_owned()) && !mdl.contains(&"TOOLS_APPS".to_owned()));
    // The number of its only key is another one.
    let pa01 = on("pa01");
    assert!(codes(&pa01, "keyShortcuts.0.shortcut").is_empty());
    assert!(!codes(&pa01, "keyShortcuts.1.shortcut").is_empty());
    let favourites = "board: t15\nqmFavorites:\n   0:\n      shortcut: NONE\n";
    assert_eq!(
        codes(&read(favourites), "qmFavorites.1.shortcut")[0],
        "NONE"
    );

    let sources = labels(&on("t22"), "volumeSrc");
    assert_eq!(sources.iter().filter(|label| *label == "SL").count(), 1);

    let car = on("mt12");
    assert_eq!(control(&car, "stickMode"), None);
    assert_eq!(control(&car, "modelHeliDisabled"), None);
    assert_eq!(labels(&car, "templateSetup"), ["ST, TH", "TH, ST"]);
}

#[test]
fn refuses_what_the_radio_does_not_offer() {
    let mut file = read(RADIO);
    for (path, value) in [
        ("speakerVolume", RadioValue::Number(24)),
        ("speakerPitch", RadioValue::Number(10)),
        ("speakerVolume", choice("3")),
        ("beepMode", choice("mode_other")),
        ("switchConfig.SA.name", name("Flap")),
        ("switchConfig.SA.name", name("Fl\u{e4}")),
        ("switchConfig.SE.type", choice("3POS")),
        ("switchConfig.SZ.type", choice("2POS")),
        ("switchConfig", choice("")),
        ("oneLogPerDay", RadioValue::Number(1)),
    ] {
        let error = file.set(&at(path), &value).unwrap_err();
        assert!(matches!(error, Error::BadValue(_)), "{path}: {error:?}");
    }
    assert_eq!(file.to_bytes(), contents(RADIO));
}

#[test]
fn settings_that_depend_on_each_other() {
    let mut file = read(RADIO);
    file.set(&["timezone"], &choice("5:3")).unwrap();
    assert!(text(&file).contains("timezone: 5\ntimezoneMinutes: 3\n"));
    file.set(&["timezone"], &choice("0:-2")).unwrap();
    assert!(text(&file).contains("timezone: 0\ntimezoneMinutes: -2\n"));
    let value =
        |file: &RadioFile, key: &str| file.settings().setting(&[key]).unwrap().value.clone();
    assert_eq!(value(&file, "timezone"), "UTC-0:30");

    // The radio raises the brightness when on, and keeps that.
    let dark = RADIO.replace("backlightBright: 0", "backlightBright: 90");
    let mut dark = read(&dark);
    assert_eq!(value(&dark, "backlightBright"), "50%");
    dark.set(&["blOffBright"], &RadioValue::Number(20)).unwrap();
    assert_eq!(value(&dark, "backlightBright"), "50%");
    assert!(text(&dark).contains("backlightBright: 50\nblOffBright: 20\n"));

    // An older file has only whole hours.
    let mut older = read("board: t15\ntimezone: 1\n");
    assert_eq!(labels(&older, "timezone").len(), 27);
    older.set(&["timezone"], &choice("-3:0")).unwrap();
    assert_eq!(text(&older), "board: t15\ntimezone: -3\n");

    // The highest pitch moves along, up to where the radio's setting ends.
    file.set(&["varioRange"], &RadioValue::Number(2400))
        .unwrap();
    file.set(&["varioPitch"], &RadioValue::Number(710)).unwrap();
    assert_eq!(value(&file, "varioRange"), "2410 Hz");
    file.set(&["varioPitch"], &RadioValue::Number(1100))
        .unwrap();
    assert_eq!(value(&file, "varioRange"), "2500 Hz");
    assert!(text(&file).contains("varioPitch: 400\nvarioRange: 400\n"));

    // Without colour it goes as far above and below, whatever the pitch at zero is.
    let mut file = on("gx12");
    file.set(&["varioRange"], &RadioValue::Number(2500))
        .unwrap();
    assert!(
        file.set(&["varioRange"], &RadioValue::Number(2510))
            .is_err()
    );
    file.set(&["varioPitch"], &RadioValue::Number(1100))
        .unwrap();
    assert_eq!(value(&file, "varioRange"), "2900 Hz");
    file.set(&["varioRange"], &RadioValue::Number(1300))
        .unwrap();
    file.set(&["varioPitch"], &RadioValue::Number(300)).unwrap();
    assert_eq!(value(&file, "varioRange"), "500 Hz");
    assert!(text(&file).contains("varioPitch: -400\nvarioRange: -800\n"));
}

#[test]
fn adds_what_a_list_lacks() {
    let mut file = read(RADIO);
    file.set(&["switchConfig", "SC", "name"], &name("Arm"))
        .unwrap();
    file.set(&["potsConfig", "P2", "type"], &choice("without_detent"))
        .unwrap();
    file.set(&["serialPort", "AUX1", "mode"], &choice("LUA"))
        .unwrap();
    file.set(&["trainer", "mix", "0", "mode"], &choice("ADD"))
        .unwrap();
    file.set(&["sticksConfig", "1", "inv"], &RadioValue::OnOff(true))
        .unwrap();
    file.set(&["qmFavorites", "0", "shortcut"], &choice("NONE"))
        .unwrap();
    file.set(&["keyShortcuts", "3", "shortcut"], &choice("MODEL_MIXES"))
        .unwrap();
    let text = text(&file);
    for part in [
        "         b: 255\n   SC:\n      name: \"Arm\"\n      type: 3POS\npotsConfig:\n",
        "   P2:\n      type: without_detent\n      inv: 0\n      name: \"\"\ntrainer:\n",
        "   mix:\n      0:\n         srcChn: 0\n         mode: ADD\n         studWeight: 0\n      2:\n",
        "   0:\n      shortcut: MODEL_SETUP\n   3:\n      shortcut: MODEL_MIXES\nselectedTheme",
        "\nserialPort:\n   AUX1:\n      mode: LUA\n      power: 0\nsticksConfig:\n   1:\n      inv: 1\n      name: \"\"\n",
    ] {
        assert!(text.contains(part), "{part}\n\n{text}");
    }
    assert!(!text.contains("qmFavorites"));

    // The knobs come before the switches that they work.
    let mut file = read("board: tx16smk3\nflexSwitches:\n   FL1:\n      channel: NONE\nview: 0\n");
    file.set(&["potsConfig", "SL1", "type"], &choice("switch"))
        .unwrap();
    file.set(&["flexSwitches", "FL1", "channel"], &choice("SL1"))
        .unwrap();
    assert_eq!(
        self::text(&file),
        "board: tx16smk3\npotsConfig:\n   SL1:\n      type: switch\n      inv: 0\n      name: \
         \"\"\nflexSwitches:\n   FL1:\n      channel: SL1\nview: 0\n"
    );
    // The other switch can't use the same one.
    assert_eq!(labels(&file, "flexSwitches.FL2.channel"), ["None"]);
}

#[test]
fn leaves_unclear_files_alone() {
    let can_edit = |text: &str, path: &str| control(&read(text), path).is_some();
    assert!(can_edit("board: t15\nstickMode: 1\n", "stickMode"));
    for text in [
        "board: other\nstickMode: 1\n",
        "stickMode: 1\n",
        // Cut short while the radio wrote it, or partly empty.
        "checksum: 1\nboard: t15\nstickMode: 1\nimper",
        "board: t15\nstickMode: 1\n\0\0\0\0",
        "board: t15\nstickMode: 1\nstickMode: 2\n",
        "board: t15\nswitchConfig:\n\tSA:\n\t\ttype: 2POS\nstickMode: 1\n",
        "board: t15\nstickMode:\n   a: 1\n",
    ] {
        assert!(!can_edit(text, "stickMode"), "{text}");
        assert!(!read(text).settings().groups().is_empty());
    }
    let uneven =
        "board: t15\nstickMode: 1\nswitchConfig:\n   SA:\n      type: 2POS\n     name: a\n";
    assert!(can_edit(uneven, "stickMode"));
    assert!(!can_edit(uneven, "switchConfig.SA.type"));
}

const AWAY_FROM_CONTROLS: [&str; 3] =
    ["TELEMETRY_STREAMING", "RADIO_ACTIVITY", "TRAINER_CONNECTED"];

#[test]
fn global_functions_have_no_part_of_a_model() {
    let mut file = read(RADIO);
    assert!(file.can_edit_global_functions());
    let functions = file.global_functions();
    let used: Vec<_> = (functions.iter().filter(|f| f.is_used()))
        .map(|f| f.number)
        .collect();
    assert_eq!(used, [1, 4]);
    let switch = |text: &str| SpecialFunctionEdit::Switch(Switch::parse(text));
    file.edit_global_function(2, switch("SC2")).unwrap();
    let haptic = SpecialFunctionEdit::Action(Action::Haptic {
        pattern: 1,
        repeat: Repeat::Once,
    });
    file.edit_global_function(2, haptic).unwrap();
    file.edit_global_function(1, SpecialFunctionEdit::Enabled(false))
        .unwrap();
    file.clear_global_function(4).unwrap();
    let expected = "customFn:\n   0:\n      swtch: \"SA0\"\n      func: PLAY_SOUND\n      def: \
                    \"Bp1,0,1x\"\n   1:\n      swtch: SC2\n      func: HAPTIC\n      def: \
                    \"1,1,1x\"\nswitchConfig:\n";
    assert!(text(&file).contains(expected), "{}", text(&file));
    let changes = file.changes();
    let names: Vec<_> = changes.iter().map(|c| c.name.as_deref().unwrap()).collect();
    assert_eq!(names, ["GF1", "GF2", "GF4"]);

    for trigger in ["ONE", "RADIO_ACTIVITY", "!TRAINER_CONNECTED"] {
        file.edit_global_function(5, switch(trigger)).unwrap();
        assert_eq!(file.global_functions()[4].switch.to_string(), trigger);
    }

    for edit in [
        switch("!ON"),
        switch("!ONE"),
        switch("L1"),
        switch("FM1"),
        switch("SW12"),
        SpecialFunctionEdit::Action(Action::OverrideChannel {
            channel: 0,
            percent: 0,
        }),
        SpecialFunctionEdit::Action(Action::PressButton {
            button: 1,
            tenths: 1,
        }),
    ] {
        let error = file.edit_global_function(1, edit.clone()).unwrap_err();
        assert!(matches!(error, Error::BadValue(_)), "{edit:?}");
    }
    let settings = file.settings();
    let choices = settings.hardware().global_switch_choices();
    let names: Vec<_> = choices.iter().map(ToString::to_string).collect();
    let count = names.len();
    assert_eq!(names[count - 3..], AWAY_FROM_CONTROLS);
    let on = names.iter().position(|name| name == "ON").unwrap();
    assert_eq!(names[on + 1], "ONE");
    assert!(names.contains(&"SA0".to_owned()));
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with("SW") || name.starts_with('L'))
    );
}

struct TestCard(PathBuf);

impl TestCard {
    fn new(name: &str) -> TestCard {
        let folder = std::env::temp_dir().join(format!("txw-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for inside in ["RADIO", "MODELS"] {
            fs::create_dir_all(folder.join(inside)).unwrap();
        }
        let card = TestCard(folder);
        fs::write(card.0.join("MODELS/model1.yml"), "header:\n").unwrap();
        card.write(RADIO);
        card
    }

    fn write(&self, text: &str) {
        fs::write(self.0.join("RADIO/radio.yml"), contents(text)).unwrap();
    }

    fn text(&self) -> String {
        let text = fs::read_to_string(self.0.join("RADIO/radio.yml")).unwrap();
        text.replace("\r\n", "\n")
    }

    fn open(&self) -> RadioFile {
        Card::open(&self.0).unwrap().radio_file().unwrap()
    }

    fn backups(&self) -> RadioBackups {
        RadioBackups::new(self.0.join("backups"))
    }

    fn backed_up(&self) -> Vec<String> {
        let all = self.backups().all().unwrap().into_iter();
        all.map(|backup| {
            fs::read_to_string(backup.path)
                .unwrap()
                .replace("\r\n", "\n")
        })
        .collect()
    }
}

impl Drop for TestCard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn saving_keeps_a_copy_and_what_the_radio_changed() {
    let card = TestCard::new("radio-save");
    let mut file = card.open();
    let backups = card.backups();
    let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::NothingToSave);
    assert_eq!(card.backed_up(), Vec::<String>::new());

    file.set(&["imperial"], &choice("1")).unwrap();
    let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let first = RADIO
        .replace("checksum: 0\n", "")
        .replace("imperial: 0", "imperial: 1");
    assert_eq!(card.text(), first);
    assert_eq!(card.backed_up(), [RADIO]);
    assert!(!file.has_changes());

    // The radio adds a checksum, and counts on.
    let counted = first.replace("globalTimer: 3725", "globalTimer: 4000");
    let later = with_checksum(&format!("checksum: 0\n{counted}"));
    card.write(&later);
    file.set(&["ppmunit"], &choice("2")).unwrap();
    file.set(&["switchConfig", "SA", "name"], &name("Gr"))
        .unwrap();
    assert_eq!(file.check_disk().unwrap(), RadioDiskState::Changed);
    let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let second = counted
        .replace("ppmunit: 0", "ppmunit: 2")
        .replace("\"Flp\"", "\"Gr\"");
    // The file had a checksum this time, so it gets a new one.
    let summed = with_checksum(&format!("checksum: 0\n{second}"));
    assert_eq!(card.text(), summed);
    assert!(!read(&summed).is_damaged());
    assert_eq!(card.backed_up(), [later.as_str(), RADIO]);
    assert_eq!(file.check_disk().unwrap(), RadioDiskState::Same);

    // Now it changes the same setting, and someone took the checksum out.
    let third = second.replace("ppmunit: 2", "ppmunit: 1");
    card.write(&third);
    file.set(&["ppmunit"], &choice("0")).unwrap();
    file.set(&["imperial"], &choice("0")).unwrap();
    let conflicts = match file.save(Overwrite::Ask, &backups, None).unwrap() {
        RadioSaveOutcome::ChangedOnDisk(conflicts) => conflicts,
        other => panic!("{other:?}"),
    };
    assert_eq!(conflicts.len(), 1);
    assert!(conflicts[0].is_conflict);
    assert_eq!(conflicts[0].group, "General");
    let difference = &conflicts[0].differences[0];
    assert_eq!(difference.label, "PPM Units");
    assert_eq!((&*difference.before, &*difference.after), ("0.--", "0.0"));
    assert_eq!(card.text(), third);
    let state = RadioDiskState::Conflict(conflicts);
    assert_eq!(file.check_disk().unwrap(), state);
    let outcome = file.save(Overwrite::ChangedParts, &backups, None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let fourth = second
        .replace("ppmunit: 2", "ppmunit: 0")
        .replace("imperial: 1", "imperial: 0");
    assert_eq!(card.text(), fourth);

    // Another radio's card in the same place.
    card.write(&RADIO.replace("board: t15", "board: tx16s"));
    file.set(&["ppmunit"], &choice("1")).unwrap();
    assert!(file.save(Overwrite::ChangedParts, &backups, None).is_err());
    assert_eq!(card.backed_up().len(), 3);
}

#[test]
fn asks_about_what_changed_out_of_sight() {
    let card = TestCard::new("radio-out-of-sight");
    let mut before = on("tx16smk3");
    let kind = at("switchConfig.SW2.type");
    before.set(&kind, &choice("NONE")).unwrap();
    card.write(&text(&before));
    let mut file = card.open();
    let backups = card.backups();
    // The colour only shows with a type.
    let there = text(&before).replacen("g: 255", "g: 7", 1);
    card.write(&there);
    file.set(&at("switchConfig.SW1.name"), &name("Go")).unwrap();
    assert_eq!(file.check_disk().unwrap(), RadioDiskState::Changed);
    file.set(&kind, &choice("2POS")).unwrap();
    let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
    let RadioSaveOutcome::ChangedOnDisk(conflicts) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].name.as_deref(), Some("SW2"));
    assert_eq!(card.text(), there);
}

/// What a radio saves that changes these texts in every file by itself. It also
/// counts how long it is on, and makes a model of its own.
fn saved_by_radio(file: &[u8], changes: &[(&str, &str)]) -> Vec<u8> {
    let text = String::from_utf8(file.to_vec()).unwrap();
    let text = text.replace("\r\n", "\n");
    let text = text.split_once("semver").unwrap().1;
    let text = format!("semver{text}");
    let text = text.replace("globalTimer: 3725", "globalTimer: 3730");
    let text = text.replace("semver: 2.11.0", "semver: 3.1.0");
    let text = text.replace("model1.yml", "model2.yml");
    let text = (changes.iter()).fold(text, |text, (from, to)| text.replace(from, to));
    contents(&with_checksum(&format!("checksum: 0\n{text}")))
}

#[test]
fn the_card_gets_only_what_the_simulated_radio_starts_with() {
    let card = TestCard::new("radio-trial");
    let mut file = card.open();
    let backups = card.backups();
    let outcome = file.save(Overwrite::Ask, &backups, Some(&|_| panic!("a trial")));
    assert_eq!(outcome.unwrap(), RadioSaveOutcome::NothingToSave);

    file.set(&["imperial"], &choice("1")).unwrap();
    let old = RADIO.replace("checksum: 0\n", "");
    let new = old.replace("imperial: 0", "imperial: 1");
    let mut save = |trial: &RadioTrial| {
        let outcome = file.save(Overwrite::Ask, &backups, Some(trial));
        assert_eq!(card.text(), RADIO);
        assert_eq!(card.backed_up(), Vec::<String>::new());
        assert!(file.has_changes());
        outcome
    };
    let not_kept = |outcome: Result<_, Error>| match outcome.unwrap() {
        RadioSaveOutcome::NotKept(changes) => changes,
        other => panic!("{other:?}"),
    };
    let outcome = save(&|_| Ok(None)).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Refused);
    let error = save(&|_| Err("it has no memory left".into())).unwrap_err();
    let text = error.to_string();
    assert!(text.ends_with("in the simulator: it has no memory left"));

    // Not what a radio of this kind saves.
    let bad = [
        saved_by_radio(&contents(&new), &[("board: t15", "board: tx16s")]),
        contents(&format!("checksum: 1\n{new}")),
        contents(&new[..new.len() / 2])
            .into_iter()
            .chain([0])
            .collect(),
        Vec::new(),
    ];
    for bad in bad {
        let error = save(&|_| Ok(Some(bad.clone()))).unwrap_err();
        assert!(matches!(error, Error::NotTried(_)), "{error}");
    }

    // It changes the new setting back. The other one it changes in the old file
    // too.
    let own = [("gpsFormat: 0", "gpsFormat: 1")];
    let more = [own[0], ("imperial: 1", "imperial: 0")];
    let tried = RefCell::new(Vec::new());
    let outcome = save(&|file| {
        tried.borrow_mut().push(file.to_vec());
        Ok(Some(saved_by_radio(file, &more)))
    });
    let changes = not_kept(outcome);
    assert_eq!(*tried.borrow(), [contents(&new), contents(&old)]);
    let labels: Vec<_> = (changes.iter())
        .flat_map(|change| change.differences.iter().map(|d| &*d.label))
        .collect();
    assert_eq!(labels, ["Units"]);
    assert!(!changes[0].is_conflict);

    // It loses a part of the calibration, which nobody changed. Neither file
    // keeps a setting that it doesn't know.
    let unknown = ("mysterySetting: 42\n", "");
    let always = [own[0], unknown, ("spanNeg: 987", "spanNeg: 900")];
    let lost = ("mid: 1019", "mid: 1024");
    let outcome = save(&|file| {
        let saved = saved_by_radio(file, &always);
        Ok(Some(match file == contents(&new) {
            true => saved_by_radio(&saved, &[lost]),
            false => saved,
        }))
    });
    let changes = not_kept(outcome);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].group, "Calibration");
    assert_eq!(changes[0].name.as_deref(), Some("Left stick, across"));
    let [difference] = &*changes[0].differences else {
        panic!("{changes:?}")
    };
    assert_eq!((&*difference.before, &*difference.after), ("1019", "1024"));
    // What it does with the old file has to be known then.
    let loses_one = |file: &[u8], old: Result<Option<Vec<u8>>, _>| match file == contents(&new) {
        true => Ok(Some(saved_by_radio(file, &[unknown]))),
        false => old,
    };
    let error = save(&|file| loses_one(file, Err("it has stopped".into()))).unwrap_err();
    assert!(matches!(error, Error::NotTried(_)));
    let outcome = save(&|file| loses_one(file, Ok(None)));
    let changes = not_kept(outcome);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].differences.len(), 1);
    assert_eq!(changes[0].differences[0].label, "mysterySetting");

    // Without that, the file is fine. The trial has what the card then gets.
    let trial = |file: &[u8]| Ok(Some(saved_by_radio(file, &own)));
    let outcome = file.save(Overwrite::Ask, &backups, Some(&trial));
    assert_eq!(outcome.unwrap(), RadioSaveOutcome::Saved);
    assert_eq!(card.text(), new);
    assert_eq!(card.backed_up(), [RADIO]);
}

#[test]
fn a_trial_finds_only_what_the_radio_does_not_keep() {
    let card = TestCard::new("radio-trial-usual");
    let backups = card.backups();
    let saves = |file: &mut RadioFile, changes: &[(&str, &str)]| {
        let trial = |file: &[u8]| Ok(Some(saved_by_radio(file, changes)));
        let outcome = file.save(Overwrite::Ask, &backups, Some(&trial));
        assert_eq!(outcome.unwrap(), RadioSaveOutcome::Saved);
    };

    // The radio leaves out a trainer control that is off and has only zeros.
    let mut file = card.open();
    let path = |key| ["trainer", "mix", "2", key];
    file.set(&path("mode"), &choice("OFF")).unwrap();
    file.set(&path("studWeight"), &RadioValue::Number(0))
        .unwrap();
    let empty =
        "   mix:\n      2:\n         srcChn: 0\n         mode: OFF\n         studWeight: 0\n";
    saves(&mut file, &[(empty, "")]);
    assert!(card.text().contains(empty));
    let settings = file.settings();
    let trainer = ["srcChn", "mode", "studWeight"];
    let trainer = trainer.map(|key| settings.setting(&["trainer", "mix", "0", key]).unwrap());
    let values = trainer.map(|setting| &*setting.value);
    assert_eq!(values, ["CH1", "Off", "0%"]);

    // Newer firmware has another name for a knob, which now gets one of its own.
    card.write(&RADIO.replace("volumeSrc: \"NONE\"", "volumeSrc: \"S1\""));
    let mut file = card.open();
    file.set(&["potsConfig", "P1", "name"], &name("Vol"))
        .unwrap();
    saves(&mut file, &[("\"S1\"", "\"P1\"")]);
}

#[test]
fn the_trial_has_what_the_radio_changed_on_the_card() {
    let card = TestCard::new("radio-trial-merged");
    let mut file = card.open();
    let backups = card.backups();
    let radio = with_checksum(&RADIO.replace("ppmunit: 0", "ppmunit: 1"));
    card.write(&radio);
    file.set(&["ppmunit"], &choice("2")).unwrap();
    file.set(&["imperial"], &choice("1")).unwrap();
    let outcome = file.save(Overwrite::Ask, &backups, Some(&|_| panic!("a trial")));
    let is_conflict = matches!(outcome, Ok(RadioSaveOutcome::ChangedOnDisk(_)));
    assert!(is_conflict);

    // Someone saves on the radio while the trial runs.
    let later = with_checksum(&radio.replace("gpsFormat: 0", "gpsFormat: 1"));
    let slow = |file: &[u8]| {
        card.write(&later);
        Ok(Some(saved_by_radio(file, &[])))
    };
    let outcome = file.save(Overwrite::ChangedParts, &backups, Some(&slow));
    assert!(matches!(outcome, Err(Error::StillChanging(_))));
    assert_eq!(card.text(), later);

    let tried = RefCell::new(Vec::new());
    let trial = |file: &[u8]| {
        tried.borrow_mut().push(file.to_vec());
        Ok(Some(saved_by_radio(file, &[])))
    };
    let outcome = file.save(Overwrite::ChangedParts, &backups, Some(&trial));
    assert_eq!(outcome.unwrap(), RadioSaveOutcome::Saved);
    let both = later
        .replace("ppmunit: 1", "ppmunit: 2")
        .replace("imperial: 0", "imperial: 1");
    let both = with_checksum(&both);
    assert_eq!(card.text(), both);
    assert_eq!(*tried.borrow(), [contents(&both)]);
}

#[test]
fn a_damaged_file_stays_until_a_copy_is_put_back() {
    let card = TestCard::new("radio-damaged");
    let backups = card.backups();
    let mut file = card.open();
    file.set(&["imperial"], &choice("1")).unwrap();
    let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let good = backups.all().unwrap().remove(0);

    // The radio loses power while it writes: inside a line, and after one.
    let path = card.0.join("RADIO/radio.yml");
    let whole = with_checksum(RADIO);
    for end in ["2.11.0\n", "board: t1", "pwrOnSp", "pwrOnSpeed: 0\n"] {
        let end = whole.find(end).unwrap() + end.len();
        fs::write(&path, contents(&whole[..end])).unwrap();
        file.set(&["ppmunit"], &choice("1")).unwrap();
        let error = file.check_disk().unwrap_err();
        assert!(matches!(error, Error::Damaged(_)), "{error:?}");
        for overwrite in [Overwrite::Ask, Overwrite::ChangedParts] {
            let error = file.save(overwrite, &backups, None).unwrap_err();
            assert!(matches!(error, Error::Damaged(_)), "{error:?}");
        }
        assert_eq!(card.text(), whole[..end]);
        assert!(file.has_changes());
    }
    // This one is whole, but of another card.
    fs::write(&path, "board: tx16s\nstickMode: 1\n").unwrap();
    let errors = [
        file.check_disk().unwrap_err(),
        file.save(Overwrite::Ask, &backups, None).unwrap_err(),
    ];
    assert!(errors.iter().all(|e| matches!(e, Error::BadValue(_))));

    let empty = || RadioFile::from_bytes(&path, Vec::new());
    for damaged in [
        "checksum: 1\nmanually",
        "checksum: 1\nboard: t1",
        "\0\0\0\0",
        "",
    ] {
        fs::write(&path, damaged).unwrap();
        empty().restore(&good, &backups).unwrap();
        assert_eq!(card.text(), RADIO, "{damaged:?}");
    }
    fs::remove_file(&path).unwrap();
    empty().restore(&good, &backups).unwrap();
    assert_eq!(card.text(), RADIO);

    // A copy of a damaged file is no use.
    let bad = RadioBackup {
        path: card.0.join("bad.yml"),
        ..good.clone()
    };
    for end in ["wrOnSp", "pwrOnSpeed"] {
        fs::write(&bad.path, contents(&whole[..whole.find(end).unwrap()])).unwrap();
        let error = file.restore(&bad, &backups).unwrap_err();
        assert!(matches!(error, Error::Damaged(_)), "{error:?}");
    }
    // One of another version can have fewer settings.
    fs::write(&bad.path, "semver: 2.10.0\nboard: t15\nstickMode: 1\n").unwrap();
    file.restore(&bad, &backups).unwrap();
}

#[test]
fn the_checksum_shows_what_is_missing() {
    let whole = "checksum: 17030\nsemver: 3.1.0\nboard: t15\nstickMode: 1\nimperial: 0\n";
    assert_eq!(with_checksum(whole), whole);
    let is_damaged = |text: &str| read(text).is_damaged();
    assert!(!is_damaged(whole));
    let cut = whole.replace("imperial: 0\n", "");
    assert!(is_damaged(&cut));
    assert!(control(&read(&cut), "stickMode").is_none());
    // The radio accepts these.
    assert!(!is_damaged(&cut.replace("checksum: 17030\n", "")));
    assert!(!is_damaged(&cut.replace("17030", "0")));
    assert!(!is_damaged(
        &cut.replace("board", "manuallyEdited: 1\nboard")
    ));

    let card = TestCard::new("radio-checksum");
    card.write(whole);
    let mut file = card.open();
    file.set(&["stickMode"], &choice("0")).unwrap();
    card.write(&whole.replace("imperial: 0", "imperial: ?"));
    let error = file
        .save(Overwrite::Ask, &card.backups(), None)
        .unwrap_err();
    assert!(matches!(error, Error::Damaged(_)), "{error:?}");
}

#[test]
fn a_copy_stays_if_putting_it_back_fails() {
    let card = TestCard::new("radio-restore-fails");
    let backups = card.backups();
    let mut file = card.open();
    for number in 0..21 {
        let on = RadioValue::OnOff(number % 2 == 0);
        file.set(&["alarmsFlash"], &on).unwrap();
        let name = name(&number.to_string());
        file.set(&["switchConfig", "SA", "name"], &name).unwrap();
        let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
        assert_eq!(outcome, RadioSaveOutcome::Saved);
    }
    let all = backups.all().unwrap();
    assert_eq!(all.len(), 20);
    let oldest = all.last().unwrap();
    // The new file has no room.
    let in_the_way = card.0.join("RADIO/radio.yml.tmp");
    fs::create_dir(&in_the_way).unwrap();
    assert!(file.restore(oldest, &backups).is_err());
    fs::remove_dir(&in_the_way).unwrap();
    let contents = fs::read(&oldest.path).unwrap();
    file.restore(oldest, &backups).unwrap();
    assert_eq!(file.to_bytes(), contents);
}

#[test]
fn merging_keeps_what_belongs_together() {
    let card = TestCard::new("radio-merge");
    let backups = card.backups();
    let on_card = RADIO
        .replace("board: t15", "board: tx16s")
        .replace("TYPE_CROSSFIRE", "TYPE_MULTIMODULE")
        + "serialPort:\n   AUX1:\n      mode: NONE\n      power: 0\n   AUX2:\n      mode: NONE\n      \
           power: 0\n";
    let later = on_card.replace("globalTimer: 3725", "globalTimer: 4000");

    // The speed counts only with this module.
    card.write(&on_card);
    let mut file = card.open();
    file.set(&["internalModule"], &choice("TYPE_CROSSFIRE"))
        .unwrap();
    let speeds = match control(&file, "internalModuleBaudrate") {
        Some(RadioControl::Choices { choices, .. }) => choices,
        other => panic!("{other:?}"),
    };
    let speed = choice(&speeds.last().unwrap().code);
    file.set(&["internalModuleBaudrate"], &speed).unwrap();
    let changes = file.changes();
    let changed: Vec<_> = (changes.iter().flat_map(|change| &change.differences))
        .map(|difference| &*difference.label)
        .collect();
    assert_eq!(changed, ["Type", "Baudrate"]);
    let expected = text(&file).replace("globalTimer: 3725", "globalTimer: 4000");
    // The USB port means something else with the new module, but nobody changed it.
    let usb = "   VCP:\n      mode: LUA\n      power: 0\n";
    card.write(&(later.clone() + usb));
    let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    assert_eq!(card.text(), expected + usb);

    // Two ports can't do the same.
    let lua = |port: &str, text: &str| {
        let off = format!("   {port}:\n      mode: NONE");
        text.replace(&off, &off.replace("NONE", "LUA"))
    };
    for overwrite in [Overwrite::Ask, Overwrite::ChangedParts] {
        card.write(&on_card);
        let mut file = card.open();
        file.set(&at("serialPort.AUX1.mode"), &choice("LUA"))
            .unwrap();
        let sent = read(&on_card);
        let simulated = read(&lua("AUX2", &on_card));
        let changes = file.changes_in_simulator(&sent, &simulated);
        let names: Vec<_> = changes.iter().map(|c| c.name.as_deref().unwrap()).collect();
        assert_eq!(names, ["AUX1", "AUX2"]);
        assert!(changes.iter().all(|change| change.is_conflict));
        assert!(file.clone().take_over(&changes[1..], &simulated).is_err());
        let mut other = file.clone();
        other.take_over(&changes, &simulated).unwrap();
        let ports = text(&other);
        assert!(
            ports.contains("AUX1:\n      mode: NONE") && ports.contains("AUX2:\n      mode: LUA")
        );

        card.write(&lua("AUX2", &later));
        match file.save(overwrite, &backups, None).unwrap() {
            RadioSaveOutcome::ChangedOnDisk(conflicts) => {
                assert_eq!((overwrite, conflicts.len()), (Overwrite::Ask, 2));
            }
            outcome => {
                assert_eq!(outcome, RadioSaveOutcome::Saved);
                let expected = lua("AUX1", &later).replace("checksum: 0\n", "");
                assert_eq!(card.text(), expected);
            }
        }
    }
}

#[test]
fn merging_keeps_a_usb_port_that_was_chosen() {
    let card = TestCard::new("radio-merge-usb");
    let on_card = RADIO.replace("board: t15", "board: tx16s");
    card.write(&on_card);
    let mut file = card.open();
    let usb = at("serialPort.VCP.mode");
    let module = choice("TYPE_MULTIMODULE");
    file.set(&["internalModule"], &module).unwrap();
    assert_eq!(file.changes().len(), 1);
    file.set(&usb, &choice("CLI")).unwrap();
    let changes = file.changes();
    let port = &changes.last().unwrap().differences[0];
    assert_eq!((&*port.before, &*port.after), ("OFF", "CLI"));

    let mut simulated = read(&on_card);
    simulated.take_over(&changes, &file).unwrap();
    assert_eq!(text(&simulated), text(&file));
    card.write(&on_card.replace("globalTimer: 3725", "globalTimer: 4000"));
    let outcome = file.save(Overwrite::Ask, &card.backups(), None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    assert!(card.text().contains("   VCP:\n      mode: CLI\n"));
}

#[test]
fn two_keys_can_open_the_same_page_already() {
    // The radio does this when a key without a page gets its usual one back.
    let keys = |key: &str, page: &str| {
        let new = format!("shortcut: TOOLS_APPS\n   {key}:\n      shortcut: {page}\n");
        RADIO.replace("shortcut: MODEL_SETUP\n", &new)
    };
    let both = RADIO.replace("shortcut: MODEL_SETUP", "shortcut: TOOLS_APPS");
    let shown = read(&both).settings();
    let shown = shown.setting(&at("keyShortcuts.4.shortcut")).unwrap();
    assert_eq!(shown.value, "Tools - Apps");

    let sent = read(RADIO);
    let simulated = read(&both.replace("imperial: 0", "imperial: 1"));
    let changes = sent.changes_in_simulator(&sent, &simulated);
    assert_eq!(changes.len(), 2);
    assert!(changes.iter().all(|change| !change.is_conflict));
    let mut file = sent.clone();
    file.take_over(&changes, &simulated).unwrap();
    assert_eq!(file.changes_in_simulator(&sent, &simulated), []);

    // Another pair is new, also if this one goes away.
    let card = TestCard::new("radio-merge-keys");
    let set = |key: &str| {
        card.write(&both);
        let mut file = card.open();
        let path = ["keyShortcuts", key, "shortcut"];
        file.set(&path, &choice("MODEL_MIXES")).unwrap();
        file
    };
    for (here, there) in [("4", "5"), ("5", "4")] {
        let mut file = set(here);
        card.write(&keys(there, "MODEL_MIXES"));
        let outcome = file.save(Overwrite::Ask, &card.backups(), None).unwrap();
        let RadioSaveOutcome::ChangedOnDisk(conflicts) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(conflicts.len(), 2);
        let expected = labels_of_keys(&file);
        let outcome = file.save(Overwrite::ChangedParts, &card.backups(), None);
        assert_eq!(outcome.unwrap(), RadioSaveOutcome::Saved);
        assert_eq!(labels_of_keys(&file), expected);
    }
}

fn labels_of_keys(file: &RadioFile) -> Vec<String> {
    let settings = file.settings();
    let page = |key| settings.setting(&["keyShortcuts", key, "shortcut"]);
    let pages = ["0", "1", "2", "3", "4", "5"].into_iter().map(page);
    pages.map(|page| page.unwrap().value.clone()).collect()
}

#[test]
fn a_cut_simulated_file_changes_nothing() {
    let (sent, mut file) = (read(RADIO), read(RADIO));
    let whole = with_checksum(RADIO);
    assert!(!read(&whole).is_damaged());
    let cut = read(&whole[..whole.find("pwrOnSp").unwrap()]);
    assert_eq!(file.changes_in_simulator(&sent, &cut), []);
    let changes =
        file.changes_in_simulator(&sent, &read(&RADIO.replace("ppmunit: 0", "ppmunit: 1")));
    let error = file.take_over(&changes, &cut).unwrap_err();
    assert!(matches!(error, Error::Damaged(_)), "{error:?}");
}

#[test]
fn merging_leaves_other_bytes_alone() {
    let card = TestCard::new("radio-merge-bytes");
    let path = card.0.join("RADIO/radio.yml");
    let with_name = |text: &str| {
        let bytes = contents(text);
        let at = bytes.windows(3).position(|part| part == b"Flp").unwrap();
        [&bytes[..at], b"a\xC3", &bytes[at + 3..]].concat()
    };
    fs::write(&path, with_name(RADIO)).unwrap();
    let mut file = card.open();
    file.set(&at("switchConfig.SA.type"), &choice("2POS"))
        .unwrap();
    let later = RADIO.replace("globalTimer: 3725", "globalTimer: 4000");
    fs::write(&path, with_name(&later)).unwrap();
    let outcome = file.save(Overwrite::Ask, &card.backups(), None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let expected = later
        .replace("checksum: 0\n", "")
        .replace("type: 3POS", "type: 2POS");
    assert_eq!(fs::read(&path).unwrap(), with_name(&expected));

    // A name that counts as changed.
    fs::write(&path, with_name(RADIO)).unwrap();
    let mut file = card.open();
    file.set(&at("switchConfig.SA.type"), &choice("2POS"))
        .unwrap();
    fs::write(&path, contents(&later)).unwrap();
    let outcome = file
        .save(Overwrite::ChangedParts, &card.backups(), None)
        .unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    // Written in the way of the radio.
    assert_eq!(card.text(), expected.replace("Flp", "a\\xC3"));

    // The radio cuts a name of three characters that need four bytes.
    let given = |text: &str| read(&text.replace("Flp", "abÄ"));
    let cut = contents(&RADIO.replace("type: 3POS", "type: 2POS"));
    let name = cut.windows(3).position(|part| part == b"Flp").unwrap();
    let cut = [&cut[..name], b"ab\xC3", &cut[name + 3..]].concat();
    let simulated = RadioFile::from_bytes("radio.yml", cut);
    let sent = given(RADIO);
    let mut file = sent.clone();
    let changes = file.changes_in_simulator(&sent, &simulated);
    let differences = &changes[0].differences;
    assert_eq!((changes.len(), differences.len()), (1, 1));
    file.take_over(&changes, &simulated).unwrap();
    let expected = given(&RADIO.replace("type: 3POS", "type: 2POS"));
    assert_eq!(text(&file), text(&expected).replace("checksum: 0\n", ""));
}

#[test]
fn a_copy_can_be_put_back() {
    let card = TestCard::new("radio-restore");
    let backups = card.backups();
    let mut file = card.open();
    file.set(&["imperial"], &choice("1")).unwrap();
    let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let changed = card.text();
    file.set(&["ppmunit"], &choice("1")).unwrap();
    let backup = backups.all().unwrap().remove(0);
    file.restore(&backup, &backups).unwrap();
    // As it was, with the checksum that belongs to it.
    assert_eq!(card.text(), RADIO);
    assert!(!file.has_changes());
    assert_eq!(card.backed_up(), [changed.as_str(), RADIO]);

    // The model that was selected is gone.
    let models = card.0.join("MODELS");
    fs::rename(models.join("model1.yml"), models.join("model2.yml")).unwrap();
    card.write(&RADIO.replace("model1.yml", "model2.yml"));
    file.restore(&backup, &backups).unwrap();
    let expected = RADIO
        .replace("checksum: 0\n", "")
        .replace("model1.yml", "model2.yml");
    assert_eq!(card.text(), expected);
    // The card's file no longer says which it was, but it was read before.
    card.write("semver: 2.11.0\n");
    file.restore(&backup, &backups).unwrap();
    assert_eq!(card.text(), expected);

    card.write("board: tx16s\n");
    assert!(file.restore(&backup, &backups).is_err());
    assert_eq!(card.text(), "board: tx16s\n");
}

#[test]
fn a_copy_from_older_firmware_can_be_put_back() {
    // Up to 2.12.5, a radio can save the checksum of the file as it was edited by
    // hand. Newer firmware refuses that.
    let card = TestCard::new("radio-restore-edited");
    let backups = card.backups();
    let with = |edited: &str| {
        let text = format!("semver: 2.11.0\nmanuallyEdited: {edited}");
        RADIO.replace("semver: 2.11.0", &text)
    };
    let by_radio = with_checksum(&with("0"));
    let older = with_checksum(&with("1")).replace("manuallyEdited: 1", "manuallyEdited: 0");
    for saved in [&by_radio, &older] {
        card.write(saved);
        let mut file = card.open();
        file.set(&["imperial"], &choice("1")).unwrap();
        let outcome = file.save(Overwrite::Ask, &backups, None).unwrap();
        assert_eq!(outcome, RadioSaveOutcome::Saved);
        let changed = with("0").replace("imperial: 0", "imperial: 1");
        assert_eq!(card.text(), with_checksum(&changed));
        let backup = backups.all().unwrap().remove(0);
        assert_eq!(card.backed_up()[0], *saved);
        file.restore(&backup, &backups).unwrap();
        assert_eq!(card.text(), by_radio);
    }

    // Another model is selected now.
    let models = card.0.join("MODELS");
    fs::rename(models.join("model1.yml"), models.join("model2.yml")).unwrap();
    let other = with("0").replace("model1.yml", "model2.yml");
    card.write(&other);
    assert_eq!(card.backed_up()[1], older);
    let copy = backups.all().unwrap().remove(1);
    card.open().restore(&copy, &backups).unwrap();
    assert_eq!(card.text(), with_checksum(&other));

    // The simulated radio would start with settings of its own.
    let unchanged = RadioFile::from_bytes("radio.yml", contents(&older));
    let temporary = Card::open(&card.0).unwrap();
    card.write(&older);
    temporary.use_settings_for_simulator(&unchanged).unwrap();
    assert_eq!(card.text(), by_radio);
}

#[test]
fn takes_over_what_the_simulated_radio_changed() {
    let card = TestCard::new("radio-simulated");
    let mut file = read(&RADIO.replace("model1.yml", "model7.yml"));
    file.set(&["imperial"], &choice("1")).unwrap();
    let temporary = Card::open(&card.0).unwrap();
    let sent = temporary.use_settings_for_simulator(&file).unwrap();
    // The card's own selected model stays.
    let expected = RADIO
        .replace("checksum: 0\n", "")
        .replace("imperial: 0", "imperial: 1");
    assert_eq!(card.text(), expected);

    // What a radio writes without anyone having changed a setting.
    let own = format!("checksum: 0\n{expected}")
        .replace("globalTimer: 3725", "globalTimer: 3730")
        .replace(
            "statusLedError: LED_COLOR_DEFAULT",
            "statusLedError: LED_COLOR_RED",
        )
        + "serialPort:\n   VCP:\n      mode: CLI\n      power: 0\n";
    card.write(&own);
    let simulated = temporary.radio_file().unwrap();
    assert_eq!(file.changes_in_simulator(&sent, &simulated), []);

    // A key that has nothing gets its usual page back.
    let without = own.replace("keyShortcuts:\n   0:\n      shortcut: MODEL_SETUP\n", "");
    let simulated = read(&without);
    assert_eq!(file.changes_in_simulator(&sent, &simulated), []);

    // Someone changes settings on the radio, and others here.
    let changed = own
        .replace("oneLogPerDay: 0", "oneLogPerDay: 1")
        .replace(
            "name: \"Flp\"\n      type: 3POS",
            "name: \"\"\n      type: 2POS",
        )
        .replace("ppmunit: 0", "ppmunit: 1")
        .replace("\"Bp1,1,1x\"", "\"Bp2,1,1x\"");
    card.write(&changed);
    let simulated = temporary.radio_file().unwrap();
    file.set(&["ppmunit"], &choice("2")).unwrap();
    file.set(&["gpsFormat"], &choice("1")).unwrap();
    let mut changes = file.changes_in_simulator(&sent, &simulated);
    let conflicts = changes.iter().filter(|change| change.is_conflict).count();
    assert_eq!((changes.len(), conflicts), (4, 1));
    let switch = changes
        .iter()
        .find(|c| c.name.as_deref() == Some("SA"))
        .unwrap();
    assert_eq!(switch.group, "Switches");
    let labels: Vec<_> = switch.differences.iter().map(|d| &*d.label).collect();
    assert_eq!(labels, ["Name", "Type"]);

    changes.retain(|change| !change.is_conflict);
    file.take_over(&changes, &simulated).unwrap();
    let expected = RADIO
        .replace("checksum: 0\n", "")
        .replace("model1.yml", "model7.yml")
        .replace("imperial: 0", "imperial: 1")
        .replace("ppmunit: 0", "ppmunit: 2")
        .replace("gpsFormat: 0", "gpsFormat: 1")
        .replace("oneLogPerDay: 0", "oneLogPerDay: 1")
        .replace(
            "name: \"Flp\"\n      type: 3POS",
            "name: \"\"\n      type: 2POS",
        )
        .replace("\"Bp1,1,1x\"", "\"Bp2,1,1x\"");
    assert_eq!(text(&file), expected);
    let left = file.changes_in_simulator(&sent, &simulated);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].differences[0].label, "PPM Units");
}

#[test]
fn models_keep_the_owner_id_that_their_receivers_know() {
    let card = TestCard::new("radio-owner-id");
    let backups = card.backups();
    let path = |number: u8| card.0.join(format!("MODELS/model{number}.yml"));
    let access = "header: \n   name: \"A\"\nmoduleData: \n   1:\n      type: TYPE_R9M_PXX2\n";
    let inside = access.replace(
        "   1:\n      type: TYPE_R9M_PXX2",
        "   0:\n      type: TYPE_ISRM_PXX2",
    );
    let own = |id: &str| format!("modelRegistrationID: \"{id}\"\n");
    // With each model as it should be after another ID was saved.
    let models = [
        (access.to_owned(), access.to_owned() + &own("EXAMPLE1")),
        // The radio takes an empty one for a missing one.
        (own("") + &inside, own("EXAMPLE1") + &inside),
        (
            access.to_owned() + &own("OTHER"),
            access.to_owned() + &own("OTHER"),
        ),
        (
            access.replace("R9M_PXX2", "CROSSFIRE"),
            access.replace("R9M_PXX2", "CROSSFIRE"),
        ),
        (String::new(), String::new()),
    ];
    let write = || {
        for (number, (before, _)) in (1..).zip(&models) {
            fs::write(path(number), before).unwrap();
        }
    };
    let read_models = || -> Vec<_> {
        let numbers = 1..=models.len();
        numbers
            .map(|number| fs::read_to_string(path(number as u8)).unwrap())
            .collect()
    };
    let before: Vec<_> = models.iter().map(|(before, _)| before.clone()).collect();
    let after: Vec<_> = models.iter().map(|(_, after)| after.clone()).collect();
    write();
    fs::create_dir(path(9)).unwrap();
    let mut file = card.open();
    file.set(&["imperial"], &choice("1")).unwrap();
    let save = |file: &mut RadioFile| file.save(Overwrite::Ask, &backups, None);
    assert_eq!(save(&mut file).unwrap(), RadioSaveOutcome::Saved);
    assert_eq!(read_models(), before);
    // Nothing changes either if the radio wouldn't start with the new settings.
    let set_id = |file: &mut RadioFile, id: &str| {
        file.set(&["ownerRegistrationID"], &name(id)).unwrap();
    };
    set_id(&mut file, "EXAMPLE2");
    let outcome = file.save(Overwrite::Ask, &backups, Some(&|_| Ok(None)));
    assert_eq!(outcome.unwrap(), RadioSaveOutcome::Refused);

    // Someone has to choose for every one of these models.
    let copies = |start: &str| -> Vec<_> {
        let files = fs::read_dir(card.0.join("backups")).unwrap();
        let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        files.retain(|file| {
            file.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(start)
        });
        files.sort();
        files
    };
    let asked = |result: Result<RadioSaveOutcome, Error>| match result.unwrap_err() {
        Error::AsksAboutModels(models) => models,
        error => panic!("{error}"),
    };
    let on_card = card.text();
    let seen = asked(save(&mut file));
    assert_eq!([&*seen.old, &*seen.new], ["EXAMPLE1", "EXAMPLE2"]);
    let shown = format!("{seen:?} {}", Error::AsksAboutModels(seen.clone()));
    assert!(shown.contains("model1.yml") && !shown.contains("EXAMPLE"));
    let files: Vec<_> = (seen.models.iter())
        .map(|model| (&*model.name, &*model.file))
        .collect();
    assert_eq!(files, [("A", "model1.yml"), ("A", "model2.yml")]);
    let mut fewer = seen.clone();
    fewer.models.pop();
    let other_id = ModelsWithoutId {
        new: "EXAMPLE3".to_owned(),
        ..seen.clone()
    };
    for other in [fewer, other_id] {
        file.set_models_owner_id(other, ModelsOwnerId::Old);
        assert_eq!(asked(save(&mut file)), seen);
    }
    let is_untouched = card.text() == on_card && read_models() == before;
    assert!(is_untouched && copies("radio-").len() == 1 && copies("models-").is_empty());

    let mut other = file.clone();
    other.set_models_owner_id(seen.clone(), ModelsOwnerId::New);
    assert_eq!(save(&mut other).unwrap(), RadioSaveOutcome::Saved);
    assert_eq!(read_models(), before);
    card.write(&on_card);
    file.set_models_owner_id(seen.clone(), ModelsOwnerId::Old);
    assert_eq!(save(&mut file).unwrap(), RadioSaveOutcome::Saved);
    assert_eq!(read_models(), after);
    let [copy] = &copies("models-")[..] else {
        panic!("{:?}", copies("models-"));
    };
    assert_eq!(fs::read_dir(copy).unwrap().count(), 2);
    for (model, before) in seen.models.iter().zip(&before) {
        assert_eq!(&fs::read_to_string(copy.join(&model.file)).unwrap(), before);
    }
    // It counts once.
    write();
    set_id(&mut file, "EXAMPLE3");
    assert_eq!(asked(save(&mut file)).models, seen.models);

    // An older copy can have another one too.
    let mut file = card.open();
    let oldest = backups.all().unwrap().pop().unwrap();
    let saved = |result: Result<(), Error>| result.map(|()| RadioSaveOutcome::Saved);
    let back = ModelsWithoutId {
        old: seen.new,
        new: seen.old,
        models: seen.models,
    };
    assert_eq!(asked(saved(file.restore(&oldest, &backups))), back);
    assert!(card.text().contains("EXAMPLE2") && read_models() == before);
    file.set_models_owner_id(back.clone(), ModelsOwnerId::Old);
    file.restore(&oldest, &backups).unwrap();
    assert!(card.text().contains("EXAMPLE1"));
    let with_other: Vec<_> = after
        .iter()
        .map(|text| text.replace("EXAMPLE1", "EXAMPLE2"))
        .collect();
    assert_eq!(read_models(), with_other);

    // A file that the radio didn't finish, with half an ID and with a whole one.
    let whole = with_checksum(&RADIO.replace("EXAMPLE1", "EXAMPLE2"));
    for (last, expected) in [("EXAM", &before), ("EXAMPLE2\"\ncurr", &with_other)] {
        write();
        let end = whole.find(last).unwrap() + last.len();
        fs::write(card.0.join("RADIO/radio.yml"), &whole[..end]).unwrap();
        // Also without the rest of the card.
        let mut file = RadioFile::from_bytes(card.0.join("RADIO/radio.yml"), Vec::new());
        file.set_models_owner_id(back.clone(), ModelsOwnerId::Old);
        file.restore(&oldest, &backups).unwrap();
        assert_eq!(read_models(), *expected, "{last}");
    }

    // A card can have settings and no models.
    fs::remove_dir_all(card.0.join("MODELS")).unwrap();
    let mut file = card.open();
    set_id(&mut file, "EXAMPLE2");
    assert_eq!(save(&mut file).unwrap(), RadioSaveOutcome::Saved);
}

#[test]
fn copies_of_models_go_back() {
    let card = TestCard::new("radio-model-copies");
    let backups = card.backups();
    let on_card = Card::open(&card.0).unwrap();
    assert_eq!(on_card.model_backups(&backups).unwrap(), []);
    let path = |file: &str| card.0.join("MODELS").join(file);
    let model = |name: &str, id: &str| {
        let module = "moduleData: \n   1:\n      type: TYPE_R9M_PXX2\n";
        let id = match id {
            "" => String::new(),
            id => format!("modelRegistrationID: \"{id}\"\n"),
        };
        format!("header: \n   name: \"{name}\"\n{id}{module}")
    };
    let files = ["model1.yml", "model2.yml", "model3.yml", "model10.yml"];
    // The folder names have the time, so only the order tells these apart.
    let write_copy = |folder: &str, models: &[(&str, String)]| {
        let folder = card.0.join("backups").join(folder);
        fs::create_dir_all(&folder).unwrap();
        for (file, text) in models {
            fs::write(folder.join(file), text).unwrap();
        }
    };
    let plain = |name: &str| model(name, "");
    write_copy("models-20260101-120000", &[(files[0], plain("Old"))]);
    let copies = [plain("A"), plain("B"), plain("C"), plain("D")];
    let with_names: Vec<_> = files.into_iter().zip(copies.clone()).collect();
    write_copy("models-20260102-120000", &with_names);
    // None of these is a copy of models.
    write_copy("models-20260103-120000", &[]);
    write_copy("models-mine", &[(files[0], plain("Mine"))]);
    write_copy("radio-20260104-120000.yml", &[]);
    fs::write(card.0.join("backups/models-20260105-120000"), "").unwrap();

    let now = [plain("A"), model("B", "EXAMPLE1"), plain("Another one")];
    for (file, text) in files.iter().zip(&now) {
        fs::write(path(file), text).unwrap();
    }
    let all = on_card.model_backups(&backups).unwrap();
    assert!(!format!("{all:?}").contains("EXAMPLE"));
    let [latest, oldest] = &all[..] else {
        panic!("{all:?}");
    };
    assert!(latest.made_at > oldest.made_at);
    assert_eq!(oldest.models.len(), 1);
    let states: Vec<_> = (latest.models.iter())
        .map(|copy| {
            let on_card = match &copy.on_card {
                CopyState::Same => "same".to_owned(),
                CopyState::Changed { model, loses_id } => format!("{} {loses_id}", model.name),
                CopyState::Missing => "missing".to_owned(),
            };
            (&*copy.model.file, &*copy.model.name, on_card)
        })
        .collect();
    let expected = [
        ("model1.yml", "A", "same"),
        ("model2.yml", "B", "B true"),
        ("model3.yml", "C", "Another one false"),
        ("model10.yml", "D", "missing"),
    ];
    assert_eq!(states, expected.map(|(a, b, c)| (a, b, c.to_owned())));

    // A name that isn't in the copy, or leads elsewhere, changes nothing.
    let restore = |backup: &ModelBackup, files: &[&str]| {
        let files: Vec<_> = files.iter().map(|file| file.to_string()).collect();
        on_card.restore_models(backup, &files, &backups)
    };
    let read = |file: &str| fs::read_to_string(path(file)).unwrap();
    let count = || on_card.model_backups(&backups).unwrap().len();
    for other in ["model4.yml", "../model1.yml", ""] {
        assert!(restore(latest, &["model2.yml", other]).is_err(), "{other}");
    }
    assert_eq!((read("model2.yml"), count()), (now[1].clone(), 2));

    // Only the chosen ones go back, and what was there has a copy first.
    restore(
        latest,
        &["model1.yml", "model2.yml", "model2.yml", "model10.yml"],
    )
    .unwrap();
    let after = files.map(read);
    let expected = [&copies[0], &copies[1], &now[2], &copies[3]];
    assert_eq!(after.each_ref(), expected);
    let all = on_card.model_backups(&backups).unwrap();
    assert_eq!(all.len(), 3);
    let kept = &all[0];
    assert_eq!(kept.models.len(), 1);
    assert_eq!(
        fs::read_to_string(kept.folder.join("model2.yml")).unwrap(),
        now[1]
    );

    // Going back and forth makes no more copies, and the same again does nothing.
    for backup in [kept, latest, latest] {
        restore(backup, &["model2.yml"]).unwrap();
        let expected = fs::read_to_string(backup.folder.join("model2.yml")).unwrap();
        assert_eq!((read("model2.yml"), count()), (expected, 3));
    }
    restore(latest, &[]).unwrap();

    // The radio can leave an empty file behind. That needs no copy.
    fs::write(path("model2.yml"), "").unwrap();
    restore(latest, &["model2.yml"]).unwrap();
    assert_eq!((read("model2.yml"), count()), (copies[1].clone(), 3));

    // What can't be read shows as another file, and stays as it is.
    fs::remove_file(path("model3.yml")).unwrap();
    fs::create_dir(path("model3.yml")).unwrap();
    let all = on_card.model_backups(&backups).unwrap();
    let state = &all[1].models[2].on_card;
    assert!(matches!(
        state,
        CopyState::Changed {
            loses_id: false,
            ..
        }
    ));
    assert!(restore(latest, &["model1.yml", "model3.yml"]).is_err());
    assert!(path("model3.yml").is_dir());

    // A card without models still has its copies.
    fs::remove_dir_all(card.0.join("MODELS")).unwrap();
    let all = on_card.model_backups(&backups).unwrap();
    let mut states = all.iter().flat_map(|backup| &backup.models);
    assert!(states.all(|copy| copy.on_card == CopyState::Missing));
    assert!(restore(latest, &["model1.yml"]).is_err());
}

#[test]
fn some_numbers_say_what_they_do() {
    let value = |board: &str, key: &str, number: i32| {
        let mut file = on(board);
        file.set(&[key], &RadioValue::Number(number)).unwrap();
        let settings = file.settings();
        let setting = settings.setting(&[key]).unwrap();
        (setting.value.clone(), setting.caution.unwrap_or_default())
    };
    let calibration = "txVoltageCalibration";
    for (board, number, expected) in [
        ("t15", 12, "+1.2%"),
        ("t15", 0, "No correction"),
        ("t15", -127, "-12.7%"),
        ("x9e", 1, "+0.8%"),
        ("x9e", -127, "-99.2%"),
        ("v14", 12, "12"),
    ] {
        let (text, caution) = value(board, calibration, number);
        assert_eq!(text, expected, "{board}");
        assert_eq!(caution.contains("changes nothing"), board == "v14");
    }
    for (number, expected) in [
        (0, "Only colour 1"),
        (6, "6 of 20 towards colour 2"),
        (10, "Half of each colour"),
        (20, "Only colour 2"),
    ] {
        assert_eq!(value("x9e", "backlightColor", number).0, expected);
    }
}

#[test]
fn a_theme_of_the_card_can_be_chosen() {
    let card = TestCard::new("radio-themes");
    let theme = |folder: &str, name: &str| {
        let folder = card.0.join("THEMES").join(folder);
        fs::create_dir_all(&folder).unwrap();
        let text = format!("---\nsummary:\n  name: {name}\n  author: Me\n");
        fs::write(folder.join("theme.yml"), text).unwrap();
    };
    for (folder, name) in [
        ("A", "Night"),
        ("B", "Day light"),
        ("C", "\"Night\""),
        ("D", "Ärger"),
        ("E", "A name that is much too long"),
        // With only half of its last letter, the radio couldn't find it again.
        ("F", "A name that is much too xäh"),
        ("G", ""),
        ("G2", "\"\""),
        ("H", "\"Not closed"),
        ("I", "EdgeTX Default"),
        (".J", "Hidden"),
        ("K", "Space "),
    ] {
        theme(folder, name);
    }
    fs::create_dir_all(card.0.join("THEMES/Empty")).unwrap();
    let mut file = card.open();
    let all = [
        "EdgeTX Default",
        "A name that is much too lo",
        "Day light",
        "Night",
        "Space ",
        "Ärger",
        "Dark (not on this card)",
    ];
    assert_eq!(labels(&file, "selectedTheme"), all);
    let settings = file.settings();
    let setting = settings.setting(&["selectedTheme"]).unwrap();
    assert_eq!(setting.value, all[6]);
    let control = setting.control.as_ref().unwrap();
    assert_eq!(control.value(), Some(choice("Dark")));

    // The one that isn't there can stay, also when something else changes.
    file.set(&["selectedTheme"], &choice("Dark")).unwrap();
    assert!(!file.has_changes());
    file.set(&["imperial"], &choice("1")).unwrap();
    assert!(text(&file).contains("selectedTheme: \"Dark\"\n"));
    assert!(file.set(&["selectedTheme"], &choice("Hidden")).is_err());
    for (code, written) in [
        ("Ärger", "\\xC3\\x84rger"),
        ("A name that is much too lo", "A name that is much too lo"),
        ("EdgeTX Default", "EdgeTX Default"),
        ("Night", "Night"),
    ] {
        file.set(&["selectedTheme"], &choice(code)).unwrap();
        let line = format!("selectedTheme: \"{written}\"\n");
        assert!(text(&file).contains(&line), "{code}");
        assert_eq!(labels(&file, "selectedTheme"), all[..6], "{code}");
    }
    // What the radio makes of a missing or a long name.
    for (name, chosen) in [
        ("", all[0]),
        ("A name that is much too long", all[1]),
        ("Day light", all[2]),
    ] {
        card.write(&RADIO.replace("\"Dark\"", &format!("\"{name}\"")));
        let settings = card.open().settings();
        let setting = settings.setting(&["selectedTheme"]).unwrap();
        assert_eq!(setting.value, chosen);
    }
    // Without the card, nothing says that the theme is missing.
    let file = read(RADIO);
    assert_eq!(labels(&file, "selectedTheme"), [all[0], "Dark"]);
    let settings = RadioSettings::from_bytes(&contents(RADIO));
    assert_eq!(settings.setting(&["selectedTheme"]).unwrap().value, "Dark");
}

#[test]
fn another_model_can_be_selected() {
    let card = TestCard::new("radio-select");
    let model = |file: &str, name: &str| {
        let text = format!("semver: 2.11.0\nheader:\n   name: \"{name}\"\n");
        fs::write(card.0.join("MODELS").join(file), text).unwrap();
    };
    for (file, name) in [
        ("model1.yml", "Glider"),
        ("model2.yml", ""),
        ("model3.yml", "Twin"),
        ("model10.yml", "Twin"),
        // The radio ignores these.
        ("glider.yml", "Ignored"),
        ("model.yml", ""),
        ("model123456789.yml", "Long"),
    ] {
        model(file, name);
    }
    let (backups, key) = (card.backups(), ["currModelFilename"]);
    let mut file = card.open();
    let all = [
        "Glider",
        "model2.yml",
        "Twin (model3.yml)",
        "Twin (model10.yml)",
    ];
    assert_eq!(labels(&file, key[0]), all);
    assert_eq!(file.settings().setting(&key).unwrap().value, "Glider");
    assert!(file.settings().setting(&key).unwrap().caution.is_some());

    // The simulated radio has no models, so it says nothing about them. It gets
    // the new settings all the same.
    let tried = RefCell::new(Vec::new());
    let trial = |file: &[u8]| {
        tried.borrow_mut().push(file.to_vec());
        Ok(Some(saved_by_radio(file, &[])))
    };
    let on_card = Card::open(&card.0).unwrap();
    let select = |file: &str| on_card.select_model(file, &backups, Some(&trial));
    let error = select("model4.yml").unwrap_err();
    assert!(matches!(error, Error::BadValue(_)), "{error}");
    let outcome = select("model1.yml").unwrap();
    assert_eq!(outcome, RadioSaveOutcome::NothingToSave);
    assert!(tried.borrow().is_empty());
    let changed = with_checksum(RADIO);
    card.write(&changed);
    assert_eq!(select("model10.yml").unwrap(), RadioSaveOutcome::Saved);
    assert_eq!(tried.borrow().len(), 1);
    let selected = |file: &str| RADIO.replace("\"model1.yml\"", &format!("\"{file}\""));
    assert_eq!(card.text(), with_checksum(&selected("model10.yml")));
    assert_eq!(card.backed_up(), [changed]);

    // Settings that were read before that are saved too, and leave it alone.
    file.set(&["imperial"], &choice("1")).unwrap();
    assert_eq!(file.check_disk().unwrap(), RadioDiskState::Changed);
    let outcome = file.save(Overwrite::Ask, &backups, Some(&trial)).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let both = selected("model10.yml").replace("imperial: 0", "imperial: 1");
    assert_eq!(card.text(), with_checksum(&both));

    // Both places select another one.
    file.set(&key, &choice("model2.yml")).unwrap();
    assert_eq!(select("model3.yml").unwrap(), RadioSaveOutcome::Saved);
    let conflicts = match file.save(Overwrite::Ask, &backups, None).unwrap() {
        RadioSaveOutcome::ChangedOnDisk(conflicts) => conflicts,
        other => panic!("{other:?}"),
    };
    let difference = &conflicts[0].differences[0];
    assert_eq!(difference.label, "Selected model");
    assert_eq!((&*difference.before, &*difference.after), (all[1], all[2]));

    // It was deleted since.
    on_card.delete_model("model2.yml").unwrap();
    let error = file.save(Overwrite::ChangedParts, &backups, None);
    assert!(matches!(error, Err(Error::BadValue(_))), "{error:?}");
    assert!(on_card.delete_model("model3.yml").is_err());
    card.write(&selected("model2.yml"));
    let expected = [
        all[0],
        "Twin (model3.yml)",
        "Twin (model10.yml)",
        "model2.yml (not on this card)",
    ];
    assert_eq!(labels(&card.open(), key[0]), expected);
    card.write(&selected("MODEL3.YML"));
    let settings = card.open().settings();
    assert_eq!(settings.setting(&key).unwrap().value, "Twin (model3.yml)");
}

#[test]
fn a_radio_without_colour_selects_by_number() {
    let card = TestCard::new("radio-select-number");
    for (file, name) in [("model00.yml", "First"), ("model12.yml", "Quad")] {
        let text = format!("header:\n   name: \"{name}\"\n");
        fs::write(card.0.join("MODELS").join(file), text).unwrap();
    }
    let text = "board: gx12\ncurrModel: 3\ncontrast: 20\n";
    card.write(text);
    let file = card.open();
    // It can't select `model1.yml`, which is there too.
    let expected = ["First", "Quad", "model03.yml (not on this card)"];
    assert_eq!(labels(&file, "currModel"), expected);
    let on_card = Card::open(&card.0).unwrap();
    let backups = card.backups();
    assert!(on_card.select_model("model1.yml", &backups, None).is_err());
    let outcome = on_card.select_model("model12.yml", &backups, None).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    assert_eq!(card.text(), text.replace("currModel: 3", "currModel: 12"));
    let settings = on_card.radio_settings().unwrap();
    assert_eq!(settings.selected_model(), Some("model12.yml"));

    // Files can have both, but a radio uses only one of them.
    let both = |board| format!("board: {board}\ncurrModel: 0\ncurrModelFilename: \"model1.yml\"\n");
    let file = read(&both("nv14"));
    assert_eq!(control(&file, "currModel"), None);
    assert!(control(&file, "currModelFilename").is_some());
    card.write(&both("pocket"));
    let mut file = card.open();
    assert_eq!(control(&file, "currModelFilename"), None);
    file.select_model("model12.yml").unwrap();
    let expected = both("pocket").replace("currModel: 0", "currModel: 12");
    assert_eq!(self::text(&file), expected);
}

#[test]
fn a_global_function_shows_the_screens_that_the_radio_can_have() {
    for (board, screens) in [("t15", 1..=10), ("gx12", 0..=4)] {
        let mut file = read(&RADIO.replace("board: t15", &format!("board: {board}")));
        let mut show = |screen| {
            let repeat = Repeat::Once;
            let action = Action::ShowScreen { screen, repeat };
            let edit = SpecialFunctionEdit::Action(action);
            file.edit_global_function(1, edit).is_ok()
        };
        let shown: Vec<_> = (0..=20).filter(|screen| show(*screen)).collect();
        assert_eq!(shown, Vec::from_iter(screens), "{board}");
    }
}

/// The simulator runs the model that a person has open, whichever the radio has.
#[test]
fn a_simulated_radio_keeps_its_own_selected_model() {
    let copies = [
        ("radio.yml", "model1.yml"),
        ("copy/radio.yml", "model2.yml"),
        ("copy/radio.yml", "model3.yml"),
    ];
    let [here, sent, simulated] = copies.map(|(path, model)| {
        let text = RADIO.replace("\"model1.yml\"", &format!("\"{model}\""));
        RadioFile::from_bytes(path, contents(&text))
    });
    assert_eq!(here.changes_in_simulator(&sent, &simulated), []);
    assert_eq!(sent.changes_in_simulator(&sent, &here), []);
    // Between copies of one file it counts.
    let changed = sent.changes_in_simulator(&sent, &simulated);
    assert_eq!(changed.len(), 1);
}

#[test]
fn a_radio_that_registers_receivers_has_an_id() {
    let mut file = read(RADIO);
    let settings = file.settings();
    let setting = settings.setting(&["ownerRegistrationID"]).unwrap();
    assert_eq!(setting.value, "EXAMPLE1");
    assert!(setting.caution.unwrap().contains("receivers"));
    for (id, is_good) in [
        ("example9", true),
        ("a", true),
        ("EXAMPLE10", false),
        ("Exämple", false),
        // The radio makes one of its own then.
        ("", false),
    ] {
        let result = file.set(&["ownerRegistrationID"], &name(id));
        assert_eq!(result.is_ok(), is_good, "{id}");
    }
    assert!(text(&file).contains("ownerRegistrationID: \"a\"\n"));
    // Others don't show it.
    let without = on("t20").settings();
    assert_eq!(control(&on("t20"), "ownerRegistrationID"), None);
    let groups = without.shown_groups().iter();
    let mut shown = groups.flat_map(|group| &group.settings);
    assert!(shown.all(|setting| !setting.is_private()));
}

/// It still has them in its file.
#[test]
fn a_radio_without_keys_has_no_key_shortcuts() {
    let titles = |board: &str| {
        let settings = on(board).settings();
        let shown = settings.shown_groups().iter();
        let keys = shown.flat_map(|group| &group.settings);
        keys.filter(|setting| setting.key == "keyShortcuts").count()
    };
    assert_eq!((titles("t15"), titles("st16")), (1, 0));
}

#[test]
fn a_switch_without_a_type_can_have_a_name() {
    let mut file = read(RADIO);
    let shows = |file: &RadioFile, path: &str| {
        let settings = file.settings();
        let shown = settings.shown_groups().iter();
        let mut entries = shown.flat_map(|group| &group.settings);
        let entry = entries.find(|entry| entry.path == at(path)[..2]);
        let key = at(path)[2];
        entry.is_some_and(|entry| entry.children.iter().any(|child| child.key == key))
    };
    assert!(shows(&file, "switchConfig.SW2.start"));
    for (kind, has_start) in [("TOGGLE", false), ("2POS", true), ("NONE", false)] {
        file.set(&at("switchConfig.SW2.type"), &choice(kind))
            .unwrap();
        assert_eq!(shows(&file, "switchConfig.SW2.start"), has_start, "{kind}");
        let start = control(&file, "switchConfig.SW2.start");
        assert_eq!(start.is_some(), has_start, "{kind}");
    }
    file.set(&at("switchConfig.SW2.name"), &name("Lit"))
        .unwrap();
    // The radio leaves out a knob without a type.
    file.set(&at("potsConfig.P1.type"), &choice("NONE"))
        .unwrap();
    assert_eq!(control(&file, "potsConfig.P1.name"), None);
    assert!(shows(&file, "potsConfig.P1.name"));
}

#[test]
fn a_button_with_a_light_has_colours() {
    let colour = |file: &RadioFile, path: &str| match control(file, path) {
        Some(RadioControl::Colour(colour)) => colour,
        other => panic!("{path}: {other:?}"),
    };
    let mut file = on("tx16smk3");
    let (lit, unlit) = ("switchConfig.SW2.onColor", "switchConfig.SW2.offColor");
    assert_eq!(colour(&file, lit), Some(0xFF_FF_FF));
    assert_eq!(colour(&file, unlit), Some(0));
    let settings = file.settings();
    let setting = settings.setting(&at(lit)).unwrap();
    assert_eq!((&*setting.value, &*setting.children), ("#FFFFFF", &[][..]));
    let button = settings.setting(&at("switchConfig.SW2")).unwrap();
    let labels: Vec<_> = button.children.iter().map(|child| &*child.label).collect();
    let expected = [
        "Name",
        "Type",
        "Startup",
        "On colour",
        "Off colour",
        "Allow Lua override (on)",
        "Allow Lua override (off)",
    ];
    assert_eq!(labels, expected);

    // Only the parts that differ change.
    let old = text(&file).replace("checksum: 0\n", "");
    file.set(&at(lit), &RadioValue::Colour(0xFF_80_FF)).unwrap();
    assert_eq!(text(&file), old.replacen("g: 255", "g: 128", 1));
    let changes = file.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].name.as_deref(), Some("SW2"));
    let difference = &changes[0].differences[..];
    assert_eq!(difference.len(), 1);
    assert_eq!(
        (&*difference[0].before, &*difference[0].after),
        ("#FFFFFF", "#FF80FF")
    );
    // Parts that are missing are as usual, and stay missing.
    let short = |parts: &str| {
        text(&file).replacen(
            "         r: 255\n         g: 128\n         b: 255\n",
            parts,
            1,
        )
    };
    let mut part = read(&short("         g: 128\n"));
    assert_eq!(colour(&part, lit), Some(0xFF_80_FF));
    part.set(&at(lit), &RadioValue::Colour(0xFF_07_FF)).unwrap();
    assert_eq!(text(&part), short("         g: 7\n"));
    file.set(&at(unlit), &RadioValue::Colour(0x01_00_00))
        .unwrap();
    let parts = "      offColor:\n         r: 1\n         g: 0\n         b: 0\n";
    assert!(text(&file).contains(parts), "{}", text(&file));
    file.set(
        &at("switchConfig.SW2.onColorLuaOverride"),
        &RadioValue::OnOff(true),
    )
    .unwrap();
    assert!(text(&file).contains("      onColorLuaOverride: ON\n"));
    let too_high = RadioValue::Colour(0x1_00_00_00);
    assert!(file.set(&at(lit), &too_high).is_err());

    // A button that isn't in the file yet gets all of its settings.
    let new = "switchConfig.SW3.onColor";
    file.set(&at(new), &RadioValue::Colour(0x0A_0B_0C)).unwrap();
    let parts = "   SW3:\n      name: \"\"\n      type: 2POS\n      start: START_PREVIOUS\n      \
                 onColor:\n         r: 10\n         g: 11\n         b: 12\n      offColor:\n         \
                 r: 0\n         g: 0\n         b: 0\n      onColorLuaOverride: OFF\n      \
                 offColorLuaOverride: OFF\n";
    assert!(text(&file).contains(parts), "{}", text(&file));

    // Another copy takes them over as a whole.
    let mut other = on("tx16smk3");
    let changes = other.changes_in_simulator(&other, &file);
    assert_eq!(changes.len(), 2);
    other.take_over(&changes, &file).unwrap();
    assert_eq!(other.settings(), file.settings());
}

#[test]
fn colours_depend_on_the_radio_and_the_type() {
    let lit = "switchConfig.SW2.onColor";
    // The T15 has no lights in its buttons.
    assert_eq!(control(&read(RADIO), lit), None);
    let mut file = on("tx16smk3");
    file.set(&at("switchConfig.SW2.type"), &choice("TOGGLE"))
        .unwrap();
    assert!(control(&file, lit).is_some());
    file.set(&at("switchConfig.SW2.type"), &choice("NONE"))
        .unwrap();
    assert_eq!(control(&file, lit), None);
    // SA and SD of the GX12 are buttons with lights.
    let mut file = on("gx12");
    file.set(&at("switchConfig.SA.type"), &choice("2POS"))
        .unwrap();
    for (switch, is_button) in [("SA", true), ("SD", true), ("SB", false), ("SW1", true)] {
        for key in ["onColor", "offColorLuaOverride"] {
            let path = format!("switchConfig.{switch}.{key}");
            assert_eq!(control(&file, &path).is_some(), is_button, "{path}");
        }
    }
    assert!(control(&file, "switchConfig.SA.start").is_some());
}

#[test]
fn odd_colours_stay_until_someone_chooses_another() {
    let lit = "switchConfig.SW2.onColor";
    let green = "         g: 255\n";
    let with = |other: &str| {
        let text = RADIO.replace("board: t15", "board: tx16smk3");
        read(&text.replacen(green, other, 1))
    };
    let mut file = with("         g: 300\n");
    assert_eq!(control(&file, lit), Some(RadioControl::Colour(None)));
    let settings = file.settings();
    assert_eq!(settings.setting(&at(lit)).unwrap().value, "255,300,255");
    file.set(&at("switchConfig.SW2.name"), &name("Lit"))
        .unwrap();
    assert!(text(&file).contains("g: 300"));
    file.set(&at(lit), &RadioValue::Colour(0xFF_00_FF)).unwrap();
    assert!(text(&file).contains("         g: 0\n"));
    // One part is missing, which means that it is as usual.
    let file = with("");
    assert_eq!(
        control(&file, lit),
        Some(RadioControl::Colour(Some(0xFF_FF_FF)))
    );
    // It isn't clear what these are.
    for odd in [
        "         g:\n            x: 1\n",
        "         g: 1\n         g: 2\n",
        "      onColor:\n         g: 1\n",
        "          g: 1\n",
    ] {
        let mut file = with(odd);
        assert_eq!(control(&file, lit), None, "{odd}");
        assert!(
            file.set(&at("switchConfig.SW2.name"), &name("Lit"))
                .is_err()
        );
    }
}

#[test]
fn debug_output_leaves_out_private_values() {
    let mut file = read(RADIO);
    file.set(&["ownerRegistrationID"], &name("EXAMPLE3"))
        .unwrap();
    let changes = file.changes();
    assert_eq!(changes[0].differences[0].after, "EXAMPLE3");
    let text = format!("{file:?} {:?} {changes:?}", file.settings());
    assert!(text.contains("Owner ID") && !text.contains("EXAMPLE"));
}
