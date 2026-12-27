// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification and
//! from the names of the settings. They don't come from a radio or a simulator.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use tx_workshop_model::*;

/// Has every setting that this library knows, whichever radio has it.
const RADIO: &str = r#"checksum: 12345
semver: 3.1.0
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
        RadioControl::Text { .. } => ["Abc", "\"\\\"", "", "- 1"].map(name).into(),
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
        .replace("checksum: 12345\n", "")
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
        "ownerRegistrationID",
        "bluetoothName",
        "currModelFilename",
        "globalTimer",
        "calib.LH.mid",
        "mysterySetting",
        "selectedTheme",
        // The T15 has none of these.
        "antennaMode",
        "bluetoothMode",
        "trainerTipOnly",
        "contrast",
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
    assert_eq!(number(&on("c14"), "backlightBright"), (100, 51..=99));
    let dimmed = RADIO.replace("backlightBright: 0", "backlightBright: 40");
    assert_eq!(number(&read(&dimmed), "blOffBright"), (50, 1..=60));
    let dimmed = read(&dimmed.replace("board: t15", "board: c14"));
    assert_eq!(number(&dimmed, "blOffBright"), (50, 1..=59));
    assert_eq!(number(&t15, "vBatMin"), (60, 30..=83));
    assert_eq!(number(&t15, "vBatMax"), (84, 61..=160));
    assert_eq!(number(&on("zorro"), "contrast"), (20, 10..=30));
    assert_eq!(number(&on("gx12"), "contrast"), (20, 2..=254));
    assert_eq!(control(&on("gx12"), "backlightBright"), None);

    assert_eq!(
        labels(&t15, "switchConfig.SE.type"),
        ["None", "Toggle", "2POS"]
    );
    assert_eq!(
        labels(&t15, "switchConfig.SA.type"),
        ["None", "Toggle", "2POS", "3POS"]
    );
    let knobs = labels(&t15, "potsConfig.P1.type");
    assert!(!knobs.iter().any(|label| label == "Switch"));
    let knobs = labels(&on("tx16smk3"), "potsConfig.P1.type");
    assert!(knobs.iter().any(|label| label == "Switch"));

    // P2 isn't in the file, so it is turned off.
    let sources = labels(&t15, "volumeSrc");
    assert_eq!(sources[..3], ["---", "S1", "SA Flp"], "{sources:?}");
    let sources = labels(&on("tx16smk3"), "volumeSrc");
    assert!(sources.iter().any(|label| label == "Ambient light"));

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
    file.set(&["keyShortcuts", "3", "shortcut"], &choice("MANAGE_MODELS"))
        .unwrap();
    let text = text(&file);
    for part in [
        "         b: 255\n   SC:\n      name: \"Arm\"\n      type: 3POS\npotsConfig:\n",
        "   P2:\n      type: without_detent\n      inv: 0\n      name: \"\"\ntrainer:\n",
        "   mix:\n      0:\n         srcChn: 0\n         mode: ADD\n         studWeight: 100\n      2:\n",
        "   0:\n      shortcut: MODEL_SETUP\n   3:\n      shortcut: MANAGE_MODELS\nselectedTheme",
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

    for edit in [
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
    assert!(names.contains(&"SA0".to_owned()) && names.contains(&"ON".to_owned()));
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
    let outcome = file.save(Overwrite::Ask, &backups).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::NothingToSave);
    assert_eq!(card.backed_up(), Vec::<String>::new());

    file.set(&["imperial"], &choice("1")).unwrap();
    let outcome = file.save(Overwrite::Ask, &backups).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let first = RADIO
        .replace("checksum: 12345\n", "")
        .replace("imperial: 0", "imperial: 1");
    assert_eq!(card.text(), first);
    assert_eq!(card.backed_up(), [RADIO]);
    assert!(!file.has_changes());

    // The radio adds a checksum, and counts on.
    let later = format!("checksum: 777\n{first}").replace("globalTimer: 3725", "globalTimer: 4000");
    card.write(&later);
    file.set(&["ppmunit"], &choice("2")).unwrap();
    file.set(&["switchConfig", "SA", "name"], &name("Gr"))
        .unwrap();
    assert_eq!(file.check_disk().unwrap(), RadioDiskState::Changed);
    let outcome = file.save(Overwrite::Ask, &backups).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let second = later
        .replace("checksum: 777\n", "")
        .replace("ppmunit: 0", "ppmunit: 2")
        .replace("\"Flp\"", "\"Gr\"");
    assert_eq!(card.text(), second);
    assert_eq!(card.backed_up(), [later.as_str(), RADIO]);
    assert_eq!(file.check_disk().unwrap(), RadioDiskState::Same);

    // Now it changes the same setting.
    let third = second.replace("ppmunit: 2", "ppmunit: 1");
    card.write(&third);
    file.set(&["ppmunit"], &choice("0")).unwrap();
    file.set(&["imperial"], &choice("0")).unwrap();
    let conflicts = match file.save(Overwrite::Ask, &backups).unwrap() {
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
    let outcome = file.save(Overwrite::ChangedParts, &backups).unwrap();
    assert_eq!(outcome, RadioSaveOutcome::Saved);
    let fourth = second
        .replace("ppmunit: 2", "ppmunit: 0")
        .replace("imperial: 1", "imperial: 0");
    assert_eq!(card.text(), fourth);

    // Another radio's card in the same place.
    card.write(&RADIO.replace("board: t15", "board: tx16s"));
    file.set(&["ppmunit"], &choice("1")).unwrap();
    assert!(file.save(Overwrite::ChangedParts, &backups).is_err());
    assert_eq!(card.backed_up().len(), 3);
}

#[test]
fn a_copy_can_be_put_back() {
    let card = TestCard::new("radio-restore");
    let backups = card.backups();
    let mut file = card.open();
    file.set(&["imperial"], &choice("1")).unwrap();
    let outcome = file.save(Overwrite::Ask, &backups).unwrap();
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
        .replace("checksum: 12345\n", "")
        .replace("model1.yml", "model2.yml");
    assert_eq!(card.text(), expected);

    card.write("board: tx16s\n");
    assert!(file.restore(&backup, &backups).is_err());
    assert_eq!(card.text(), "board: tx16s\n");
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
        .replace("checksum: 12345\n", "")
        .replace("imperial: 0", "imperial: 1");
    assert_eq!(card.text(), expected);

    // What a radio writes without anyone having changed a setting.
    let own = format!("checksum: 9\n{expected}")
        .replace("globalTimer: 3725", "globalTimer: 3730")
        .replace(
            "statusLedError: LED_COLOR_DEFAULT",
            "statusLedError: LED_COLOR_RED",
        )
        + "serialPort:\n   VCP:\n      mode: CLI\n      power: 0\n";
    card.write(&own);
    let simulated = temporary.radio_file().unwrap();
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
        .replace("checksum: 12345\n", "")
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
fn debug_output_leaves_out_private_values() {
    let file = read(RADIO);
    let text = format!("{file:?} {:?} {:?}", file.settings(), file.changes());
    assert!(!text.contains("EXAMPLE"));
}
