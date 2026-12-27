// SPDX-License-Identifier: GPL-3.0-or-later

//! The radio's own settings as readable text. They can't be changed.

use std::fmt;
use std::sync::Arc;

use crate::labels::LabelLanguage;
use crate::model_list::LabelMatch;
use crate::module_type::ModuleType;
use crate::names::{Source, SourceKind, SourceNames};
use crate::page::Page;
use crate::radios::{Hardware, OtherSettings, RadioType, T15};
use crate::script_file::ScriptFile;
use crate::text::{Line, Node, encode, find, in_each, join_lines, parse, split_lines};

/// Settings that can identify a person.
const PRIVATE: [&str; 2] = ["ownerRegistrationID", "bluetoothName"];

/// Radios without colour have this instead of `currModelFilename`.
const MODEL_NUMBER: &str = "currModel";

/// The file with this number on a radio without colour.
pub(crate) fn numbered_model(number: u8) -> String {
    format!("model{number:02}.yml")
}

/// One setting, or a group of nested ones.
#[derive(Clone, PartialEq, Eq)]
pub struct Setting {
    /// The name in the file.
    pub key: String,
    /// The readable name, or the name in the file if this library doesn't know
    /// the setting.
    pub label: String,
    /// The readable value, or the text in the file if it isn't one that this
    /// library knows. Empty for a setting that only has nested ones.
    pub value: String,
    pub children: Vec<Setting>,
}

impl Setting {
    /// Whether the value can identify a person. Keep it out of logs.
    pub fn is_private(&self) -> bool {
        PRIVATE.contains(&self.key.as_str())
    }
}

/// Leaves out values that can identify a person.
impl fmt::Debug for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = if self.is_private() {
            "(private)"
        } else {
            &self.value
        };
        f.debug_struct("Setting")
            .field("key", &self.key)
            .field("value", &value)
            .field("children", &self.children)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingGroup {
    /// The page of the radio's menus that has the group. Groups of the same
    /// page follow each other.
    pub page: &'static str,
    pub title: &'static str,
    pub settings: Vec<Setting>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioSettings {
    groups: Vec<SettingGroup>,
    selected_model: Option<String>,
    numbers_models: bool,
    board: Option<String>,
    version: Option<String>,
    voice_language: Option<String>,
    stick_mode: Option<u8>,
    channel_order: Option<u8>,
    hidden_pages: Vec<Page>,
    label_match: LabelMatch,
    names: SourceNames,
    hardware: Hardware,
}

impl RadioSettings {
    /// Reads the contents of `radio.yml`.
    pub fn from_bytes(bytes: &[u8]) -> RadioSettings {
        let lines = split_lines(bytes);
        let nodes = parse(&lines);
        let board = find(&nodes, "board").map(|node| node.text(&lines));
        let radio = board.as_deref().and_then(RadioType::for_board);
        // Closer than nothing for a radio that the app doesn't know.
        let radio = radio.unwrap_or(&T15);
        let file = File {
            radio,
            lines: &lines,
            nodes: &nodes,
        };
        let mut used = vec!["checksum", "timezoneMinutes"];
        let mut groups = Vec::new();
        for (page, title, contents) in GROUPS {
            let settings = match contents {
                Settings(entries) => {
                    used.extend(entries.iter().map(|(key, ..)| *key));
                    let found = entries.iter().filter_map(|(key, label, format)| {
                        let node = find(&nodes, key)?;
                        let raw = node.text(&lines);
                        Some(Setting {
                            key: (*key).to_owned(),
                            label: (*label).to_owned(),
                            value: format(&file, &raw).unwrap_or(raw),
                            children: file.nested(key, &node.children),
                        })
                    });
                    found.collect()
                }
                Inside(path, belongs) => {
                    used.push(path[0]);
                    let mut list = nodes.as_slice();
                    for key in *path {
                        list = find(list, key).map_or(&[], |node| &node.children);
                    }
                    let mut settings = file.nested(&path.join("."), list);
                    settings.retain(|setting| belongs(&setting.key));
                    settings
                }
            };
            groups.push(SettingGroup {
                page,
                title,
                settings,
            });
        }
        let mut other = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            let Some(key) = node.key.as_deref() else {
                continue;
            };
            let repeated = (nodes[index + 1..].iter()).any(|n| n.key.as_deref() == Some(key));
            if used.contains(&key) || repeated {
                continue;
            }
            let raw = node.text(&lines);
            other.push(Setting {
                key: key.to_owned(),
                label: key.to_owned(),
                value: raw,
                children: file.nested(key, &node.children),
            });
        }
        groups.push(SettingGroup {
            page: "Not shown on the radio",
            title: "Other settings",
            settings: other,
        });
        groups.retain(|group| !group.settings.is_empty());
        let set = |list: &str, control: &str, setting: &str| {
            in_each(&lines, &nodes, list, setting)
                .find_map(|(name, value)| (name == control).then_some(value))
        };
        let text = |key| file.get(key).filter(|value| !value.is_empty());
        let has_port_for = |purpose| {
            in_each(&lines, &nodes, "serialPort", "mode").any(|(_, mode)| mode == purpose)
        };
        let is_on = |key| text(key).as_deref() == Some("1");
        RadioSettings {
            groups,
            selected_model: text("currModelFilename")
                .or_else(|| text(MODEL_NUMBER)?.parse().ok().map(numbered_model)),
            numbers_models: text("currModelFilename").is_none() && text(MODEL_NUMBER).is_some(),
            board: text("board"),
            version: text("semver"),
            voice_language: text("ttsLanguage"),
            stick_mode: text("stickMode")
                .and_then(|mode| mode.parse().ok())
                .filter(|mode| *mode < 4),
            hidden_pages: (Page::ALL.into_iter())
                .filter(|page| is_on(page.setting().key))
                .collect(),
            label_match: LabelMatch {
                only_one: is_on("labelSingleSelect"),
                any: is_on("labelMultiMode"),
                favorites_optional: is_on("favMultiMode"),
                language: LabelLanguage::of(&text("uiLanguage").unwrap_or_default()),
            },
            channel_order: text("templateSetup").and_then(|order| order.parse().ok()),
            names: SourceNames::new(
                radio,
                (in_each(&lines, &nodes, "switchConfig", "name"))
                    .chain(in_each(&lines, &nodes, "potsConfig", "name"))
                    .map(|(source, name)| (Source::parse(&source).kind, name))
                    .chain(in_each(&lines, &nodes, "sticksConfig", "name").filter_map(
                        |(number, name)| {
                            let stick = radio.sticks.get(number.parse::<usize>().ok()?)?;
                            Some((SourceKind::Stick(*stick), name))
                        },
                    )),
            ),
            hardware: Hardware::new(
                radio,
                set,
                OtherSettings {
                    has_key_lock: is_on("keyLockEnabled"),
                    internal_module: text("internalModule"),
                    has_module_on_aux_port: has_port_for("EXT_MODULE"),
                    has_trainer_on_aux_port: has_port_for("SBUS_TRAINER"),
                    antenna_mode: text("antennaMode"),
                    bluetooth_mode: text("bluetoothMode"),
                },
            ),
        }
    }

    pub(crate) fn set_script_files(&mut self, files: Option<Vec<ScriptFile>>) {
        let files: Option<Arc<[ScriptFile]>> = files.map(Arc::from);
        self.names.script_files = files.clone();
        self.hardware.script_files = files;
    }

    /// The settings in the file, in the groups and order of the radio's menus.
    pub fn groups(&self) -> &[SettingGroup] {
        &self.groups
    }

    /// The selected model's file name, such as `model1.yml`.
    pub fn selected_model(&self) -> Option<&str> {
        self.selected_model.as_deref()
    }

    /// Whether the radio knows its models by a number from 0 to 59, which is
    /// that of the file. The first is `model00.yml`.
    pub(crate) fn numbers_models(&self) -> bool {
        self.numbers_models
    }

    /// The radio that wrote the file, such as `t15`.
    pub fn board(&self) -> Option<&str> {
        self.board.as_deref()
    }

    /// The type of radio that wrote the file, or `None` if this library
    /// doesn't know it. A file that doesn't say is taken for a T15's.
    pub fn radio(&self) -> Option<&'static RadioType> {
        match &self.board {
            Some(board) => RadioType::for_board(board),
            None => Some(&T15),
        }
    }

    /// The version of the firmware that wrote the file.
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// The value of `ttsLanguage`, such as `en`. The radio speaks English if there
    /// is none, or if it doesn't know it.
    pub fn voice_language(&self) -> Option<&str> {
        self.voice_language.as_deref()
    }

    /// What the sticks control, from 0 for mode 1 to 3 for mode 4.
    pub fn stick_mode(&self) -> Option<u8> {
        self.stick_mode
    }

    /// Whether the radio hides a page of the models that leave it to the radio.
    pub fn hides(&self, page: Page) -> bool {
        self.hidden_pages.contains(&page)
    }

    /// How the radio chooses the models to show for the labels that are ticked.
    pub fn label_match(&self) -> LabelMatch {
        self.label_match
    }

    /// The order of the sticks on the first channels of a new model: a place in
    /// [`NewCard::channel_orders`](crate::NewCard::channel_orders).
    pub fn channel_order(&self) -> Option<u8> {
        self.channel_order
    }

    /// The names that the person gave the switches, buttons, knobs and sticks.
    /// [`Model::source_names`](crate::Model::source_names) adds a model's own.
    pub fn names(&self) -> &SourceNames {
        &self.names
    }

    /// The radio's controls. For a radio that this library doesn't know, they
    /// are the T15's.
    pub fn hardware(&self) -> &Hardware {
        &self.hardware
    }
}

struct File<'a> {
    radio: &'static RadioType,
    lines: &'a [Line],
    nodes: &'a [Node],
}

impl File<'_> {
    fn get(&self, key: &str) -> Option<String> {
        find(self.nodes, key).map(|node| node.text(self.lines))
    }

    fn number(&self, key: &str) -> Option<i64> {
        number(&self.get(key)?)
    }

    fn nested(&self, parent: &str, nodes: &[Node]) -> Vec<Setting> {
        nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let key = node.key.clone().unwrap_or_else(|| index.to_string());
                let raw = node.text(self.lines);
                let (label, value) = nested_text(self.radio, parent, &key, &raw);
                let path = format!("{parent}.{key}");
                Setting {
                    label: label.unwrap_or_else(|| key.clone()),
                    value: value.unwrap_or(raw),
                    children: self.nested(&path, &node.children),
                    key,
                }
            })
            .collect()
    }
}

/// The readable name and value of a setting inside another one. `parent` is the
/// path down to it, such as `trainer.mix.0`.
fn nested_text(
    radio: &RadioType,
    parent: &str,
    key: &str,
    raw: &str,
) -> (Option<String>, Option<String>) {
    let (top, rest) = parent.split_once('.').unwrap_or((parent, ""));
    if matches!(parent, "calib" | "potsConfig")
        && let SourceKind::Knob(knob) = Source::parse(key).kind
        && let Some(place) = radio.knob(knob)
    {
        return (Some(place.label.to_owned()), None);
    }
    let (label, value) = match (top, key) {
        ("calib", "LH") => ("Left stick, across", None),
        ("calib", "LV") => ("Left stick, up", None),
        ("calib", "RV") => ("Right stick, up", None),
        ("calib", "RH") => ("Right stick, across", None),
        ("calib", "ST") => ("Steering", None),
        ("calib", "TH") => ("Throttle", None),
        ("calib", "mid") => ("Middle", None),
        ("calib", "spanNeg") => ("Range below the middle", None),
        ("calib", "spanPos") => ("Range above the middle", None),
        ("sticksConfig", _) if rest.is_empty() => {
            let stick = key.parse().ok().and_then(|n: usize| radio.sticks.get(n));
            return (stick.map(|s| s.label().to_owned()), None);
        }
        ("switchConfig" | "potsConfig" | "sticksConfig", "name") => ("Name", None),
        ("switchConfig", "type") => (
            "Type",
            match raw {
                "NONE" => Some("None"),
                "TOGGLE" => Some("Toggle"),
                _ => None,
            },
        ),
        ("switchConfig", "start") => (
            "Startup",
            match raw {
                "START_ON" => Some("↓"),
                "START_OFF" => Some("↑"),
                "START_PREVIOUS" => Some("Last"),
                _ => None,
            },
        ),
        ("potsConfig", "type") => (
            "Type",
            match raw {
                "slider" => Some("Slider"),
                "with_detent" => Some("Pot with detent"),
                "without_detent" => Some("Pot"),
                "multipos_switch" => Some("Multipos Switch"),
                "axis_x" => Some("Axis X"),
                "axis_y" => Some("Axis Y"),
                "NONE" => Some("None"),
                "switch" => Some("Switch"),
                _ => None,
            },
        ),
        ("potsConfig" | "sticksConfig", "inv") => (
            "Invert",
            match raw {
                "0" => Some("Off"),
                "1" => Some("On"),
                _ => None,
            },
        ),
        ("trainer", "mix") => ("Controls", None),
        ("trainer", _) if rest == "mix" => {
            let stick = key.parse().ok().and_then(|n: usize| radio.sticks.get(n));
            return (stick.map(|s| s.label().to_owned()), None);
        }
        ("trainer", "srcChn") => {
            let channel = number(raw).map(|n| format!("CH{}", n + 1));
            return (Some("Trainer channel".to_owned()), channel);
        }
        ("trainer", "mode") => (
            "Mode",
            match raw {
                "OFF" => Some("Off"),
                "ADD" => Some("Add"),
                "REPL" => Some("Replace"),
                _ => None,
            },
        ),
        ("trainer", "studWeight") => {
            let weight = number(raw).map(|n| format!("{n}%"));
            return (Some("Weight".to_owned()), weight);
        }
        ("serialPort", _) if rest.is_empty() => {
            let label = match key {
                "VCP" => "USB-VCP",
                port => port,
            };
            return (Some(label.to_owned()), None);
        }
        ("serialPort", "mode") => (
            "Mode",
            match raw {
                "EXT_MODULE" => Some("External module"),
                "SBUS_TRAINER" => Some("SBUS Trainer"),
                _ => None,
            },
        ),
        ("serialPort", "power") => (
            "Port power",
            match raw {
                "0" => Some("Off"),
                "1" => Some("On"),
                _ => None,
            },
        ),
        ("customFn", _) if rest.is_empty() => {
            let label = number(key).map(|n| format!("GF{}", n + 1));
            return (label, None);
        }
        ("customFn", "swtch") => ("Switch", None),
        ("customFn", "func") => ("Function", None),
        ("customFn", "def") => ("Value", None),
        ("qmFavorites", _) if rest.is_empty() => {
            return (number(key).map(|n| format!("#{}", n + 1)), None);
        }
        ("keyShortcuts" | "qmFavorites", "shortcut") => (
            "Opens",
            match raw {
                "OPEN_QUICK_MENU" => Some("Open Quick Menu"),
                "MODEL_SETUP" => Some("Model Setup - Model Settings"),
                "MANAGE_MODELS" => Some("Manage Models"),
                "TOOLS_APPS" => Some("Tools - Apps"),
                _ => None,
            },
        ),
        ("keyShortcuts", _) if rest.is_empty() => (
            match key {
                "0" => "MDL, short press",
                "1" => "SYS, short press",
                "2" => "TELE, short press",
                "3" => "MDL, long press",
                "4" => "SYS, long press",
                "5" => "TELE, long press",
                _ => return (None, None),
            },
            None,
        ),
        _ => return (None, None),
    };
    (Some(label.to_owned()), value.map(str::to_owned))
}

/// Turns the text in the file into a readable value. `None` shows it as it is.
type Format = fn(&File, &str) -> Option<String>;
type Entry = (&'static str, &'static str, Format);

/// What a group shows.
enum Contents {
    Settings(&'static [Entry]),
    /// The entries of the list at this path whose key passes the check.
    Inside(&'static [&'static str], fn(&str) -> bool),
}
use Contents::{Inside, Settings};

fn any(_: &str) -> bool {
    true
}

fn is_button(key: &str) -> bool {
    matches!(Source::parse(key).kind, SourceKind::Button(_))
}

const RADIO_SETUP: &str = "Radio setup";
const HARDWARE: &str = "Hardware";

/// The settings as the radio's menus have them, in the same order. A few are
/// from other menus than Radio Setup.
const GROUPS: &[(&str, &str, Contents)] = &[
    (
        RADIO_SETUP,
        "Sound",
        Settings(&[
            ("beepMode", "Mode", alert_mode),
            ("speakerVolume", "Volume", |_, v| level(v, 23)),
            ("beepVolume", "Beep volume", normal_is_two),
            ("beepLength", "Beep length", normal_is_two),
            ("speakerPitch", "Beep pitch", |_, v| {
                // The radio rounds down to a multiple of 15.
                let pitch = number(v).filter(|n| (0..=300).contains(n))?;
                Some(format!("+{} Hz", pitch / 15 * 15))
            }),
            ("wavVolume", "Wav volume", normal_is_two),
            ("backgroundVolume", "Background volume", normal_is_two),
            ("volumeSrc", "Control", source),
        ]),
    ),
    (
        RADIO_SETUP,
        "Variometer",
        Settings(&[
            ("varioVolume", "Volume", normal_is_two),
            ("varioPitch", "Pitch zero", |_, v| {
                Some(format!("{} Hz", 700 + number(v)?))
            }),
            ("varioRange", "Pitch max", |file, v| {
                let pitch = file.number("varioPitch").unwrap_or(0);
                Some(format!("{} Hz", 1700 + pitch + number(v)?))
            }),
            ("varioRepeat", "Repeat zero", |_, v| {
                Some(format!("{} ms", 500 + 10 * number(v)?))
            }),
        ]),
    ),
    (
        RADIO_SETUP,
        "Haptic",
        Settings(&[
            ("hapticMode", "Mode", alert_mode),
            ("hapticLength", "Length", normal_is_two),
            ("hapticStrength", "Strength", normal_is_two),
        ]),
    ),
    (
        RADIO_SETUP,
        "Alarms",
        Settings(&[
            ("vBatWarn", "Battery low", volts),
            ("inactivityTimer", "Inactivity", minutes_or_off),
            ("disableAlarmWarning", "Sound off", off_on),
            ("disableRssiPoweroffAlarm", "Check RSSI on shutdown", off_on),
            (
                "disableTrainerPoweroffAlarm",
                "Check trainer on shutdown",
                off_on,
            ),
        ]),
    ),
    (
        RADIO_SETUP,
        "Backlight",
        Settings(&[
            ("backlightMode", "Mode", |_, v| {
                let text = match v {
                    // The T15 treats "off" as keys.
                    "backlight_mode_keys" | "backlight_mode_off" => "Keys",
                    "backlight_mode_sticks" => "Controls",
                    "backlight_mode_all" => "Both",
                    "backlight_mode_on" => "ON",
                    _ => return None,
                };
                Some(text.to_owned())
            }),
            ("lightAutoOff", "Inactivity timeout", |_, v| {
                // Steps of 5 seconds. The T15 shows 0 as the first step.
                let steps = number(v).filter(|n| (0..=120).contains(n))?;
                Some(format!("{} s", steps.max(1) * 5))
            }),
            ("backlightBright", "ON brightness", |_, v| {
                Some(format!("{}%", 100 - number(v)?))
            }),
            ("blOffBright", "OFF brightness", |_, v| {
                Some(format!("{}%", number(v)?))
            }),
            ("contrast", "Contrast or brightness", as_written),
            ("backlightSrc", "Control", source),
            ("keysBacklight", "Keys backlight", on_off),
            ("alarmsFlash", "Alarm", on_off),
        ]),
    ),
    (
        RADIO_SETUP,
        "Status LED",
        Settings(&[
            ("statusLedDim", "Brightness", |_, v| {
                Some(format!("{}%", 100 - number(v)?))
            }),
            ("statusLedSrc", "Control", source),
            ("statusLedError", "Error", |_, v| led(v, "Red")),
            ("statusLedReady", "Ready", |_, v| led(v, "Blue")),
            ("statusLedEmit", "Transmitting", |_, v| led(v, "Green")),
        ]),
    ),
    (
        RADIO_SETUP,
        "GPS",
        Settings(&[
            ("timezone", "Time zone", time_zone),
            ("adjustRTC", "Adjust RTC", on_off),
            ("gpsFormat", "Coordinate format", |_, v| {
                choose(v, 0, &["DMS", "NMEA"])
            }),
        ]),
    ),
    (
        RADIO_SETUP,
        "Enabled features",
        Settings(&[
            ("radioThemesDisabled", "Themes", off_on),
            ("radioGFDisabled", "Global functions", off_on),
            ("radioTrainerDisabled", "Trainer", off_on),
            ("modelHeliDisabled", "Heli settings", off_on),
            ("modelFMDisabled", "Flight modes", off_on),
            ("modelGVDisabled", "Global variables", off_on),
            ("modelCurvesDisabled", "Curves", off_on),
            ("modelLSDisabled", "Logical switches", off_on),
            ("modelSFDisabled", "Special functions", off_on),
            ("modelCustomScriptsDisabled", "Mixer scripts", off_on),
            ("modelTelemetryDisabled", "Telemetry", off_on),
        ]),
    ),
    (
        RADIO_SETUP,
        "Manage models",
        Settings(&[
            ("currModelFilename", "Selected model's file", as_written),
            (MODEL_NUMBER, "Selected model's file", |_, v| {
                v.parse().ok().map(numbered_model)
            }),
            ("modelQuickSelect", "Model quick select", on_off),
            ("labelSingleSelect", "Label select", |_, v| {
                choose(v, 0, &["Multi select", "Single select"])
            }),
            ("labelMultiMode", "Label matching", |_, v| {
                choose(v, 0, &["Match all", "Match any"])
            }),
            ("favMultiMode", "Favorites matching", |_, v| {
                choose(v, 0, &["Must match", "Optional match"])
            }),
            ("modelSelectLayout", "Layout", |_, v| {
                let choices = [
                    "Large pictures",
                    "Small pictures",
                    "Names in two columns",
                    "Names in one column",
                ];
                choose(v, 0, &choices)
            }),
        ]),
    ),
    (
        RADIO_SETUP,
        "Key shortcuts",
        Settings(&[
            ("keyLockEnabled", "Key lock", on_off),
            ("keyShortcuts", "Keys", as_written),
        ]),
    ),
    (
        RADIO_SETUP,
        "Quick menu favorites",
        Inside(&["qmFavorites"], any),
    ),
    (
        RADIO_SETUP,
        "General",
        Settings(&[
            ("oneLogPerDay", "One log per day", on_off),
            ("splashMode", "Splash screen", |_, v| {
                let seconds = ["15 s", "10 s", "8 s", "6 s", "4 s", "3 s", "2 s", "1 s"];
                choose(v, -4, &seconds)
            }),
            ("dontPlayHello", "Startup sound", off_on),
            ("pwrOffSpeed", "Pwr Off delay", |_, v| {
                choose(v, -2, &["0.5 s", "3 s", "2 s", "1 s", "0 s"])
            }),
            ("pwrOffIfInactive", "Power Auto Off", minutes_or_off),
            ("disablePwrOnOffHaptic", "Power ON/OFF Haptic", off_on),
            ("ownerRegistrationID", "Owner ID", as_written),
            ("countryCode", "Country code", |_, v| {
                choose(v, 0, &["America", "Japan", "Europe"])
            }),
            ("ttsLanguage", "Voice language", as_written),
            ("uiLanguage", "Text language", as_written),
            ("imperial", "Units", |_, v| {
                choose(v, 0, &["Metric", "Imperial"])
            }),
            ("ppmunit", "PPM Units", |_, v| {
                choose(v, 0, &["0.--", "0.0", "us"])
            }),
            ("switchesDelay", "Play delay (sw. mid pos)", |_, v| {
                Some(format!("{} ms", (number(v)? + 15) * 10))
            }),
            ("USBMode", "USB mode", |_, v| {
                choose(v, 0, &["Ask", "Joystick", "Storage", "Serial"])
            }),
            ("usbChargeDisabled", "Charge while radio on", off_on),
            ("rotEncMode", "Rotary Encoder Mode", |_, v| {
                choose(v, 0, &["Normal", "Inverted"])
            }),
            ("invertLCD", "Swap black and white", on_off),
            ("templateSetup", "Default channel order", channel_order),
            ("stickMode", "Mode", stick_mode),
        ]),
    ),
    (RADIO_SETUP, "Global functions", Inside(&["customFn"], any)),
    (RADIO_SETUP, "Trainer", Inside(&["trainer", "mix"], any)),
    (
        HARDWARE,
        "Battery and filter",
        Settings(&[
            ("vBatMin", "Battery meter range, lowest", volts),
            ("vBatMax", "Battery meter range, highest", volts),
            ("txVoltageCalibration", "Battery calibration", as_written),
            ("disableRtcWarning", "Check RTC voltage", off_on),
            ("noJitterFilter", "ADC filter", off_on),
            ("audioMuteEnable", "Mute if no sound", on_off),
        ]),
    ),
    (
        HARDWARE,
        "Internal RF",
        Settings(&[
            ("internalModule", "Type", |_, v| {
                Some(ModuleType::parse(v)?.label().to_owned())
            }),
            ("internalModuleBaudrate", "Baudrate", |file, v| {
                Some(file.radio.module_speed(v.parse().ok()?)?.to_owned())
            }),
            ("antennaMode", "Antenna", |_, v| {
                let text = match v {
                    "MODE_INTERNAL" => "Internal",
                    "MODE_ASK" => "Ask",
                    "MODE_PER_MODEL" => "Per model",
                    "MODE_EXTERNAL" => "External",
                    _ => return None,
                };
                Some(text.to_owned())
            }),
        ]),
    ),
    (
        HARDWARE,
        "External RF",
        Settings(&[("uartSampleMode", "Sample Mode", as_written)]),
    ),
    (
        HARDWARE,
        "Bluetooth",
        Settings(&[
            ("bluetoothMode", "Mode", |_, v| {
                let text = match v {
                    "OFF" => "Off",
                    "TELEMETRY" => "Telemetry",
                    "TRAINER" => "Trainer",
                    _ => return None,
                };
                Some(text.to_owned())
            }),
            ("bluetoothName", "Name", as_written),
        ]),
    ),
    (HARDWARE, "Serial port", Inside(&["serialPort"], any)),
    (HARDWARE, "Calibration", Inside(&["calib"], any)),
    (HARDWARE, "Axis", Inside(&["sticksConfig"], any)),
    (HARDWARE, "Pots", Inside(&["potsConfig"], any)),
    (
        HARDWARE,
        "Switches",
        Inside(&["switchConfig"], |key| !is_button(key)),
    ),
    (
        HARDWARE,
        "Customizable switches",
        Inside(&["switchConfig"], is_button),
    ),
    (
        "Other menus",
        "Themes",
        Settings(&[("selectedTheme", "Theme", as_written)]),
    ),
    (
        "Other menus",
        "Statistics",
        Settings(&[("globalTimer", "Total running time", duration)]),
    ),
    (
        "Other menus",
        "About",
        Settings(&[
            ("board", "Radio", as_written),
            ("semver", "Firmware version", as_written),
        ]),
    ),
];

fn number(text: &str) -> Option<i64> {
    // No setting comes near this, and it keeps the sums below from overflowing.
    text.parse().ok().filter(|n: &i64| n.abs() < 1 << 40)
}

/// Picks a text by number, where `first` is the number of the first one.
fn choose(text: &str, first: i64, choices: &[&str]) -> Option<String> {
    let index = usize::try_from(number(text)? - first).ok()?;
    choices.get(index).map(|&choice| choice.to_owned())
}

fn as_written(_: &File, _: &str) -> Option<String> {
    None
}

fn on_off(_: &File, text: &str) -> Option<String> {
    choose(text, 0, &["Off", "On"])
}

/// For settings that turn something off.
fn off_on(_: &File, text: &str) -> Option<String> {
    choose(text, 0, &["On", "Off"])
}

/// What the sticks can control, in the order of the file's numbers.
pub const STICK_MODES: [&str; 4] = [
    "Mode 1 (left stick: rudder and elevator)",
    "Mode 2 (left stick: rudder and throttle)",
    "Mode 3 (left stick: aileron and elevator)",
    "Mode 4 (left stick: aileron and throttle)",
];

fn stick_mode(_: &File, text: &str) -> Option<String> {
    let modes = [
        "1: Left = Rud+Ele",
        "2: Left = Rud+Thr",
        "3: Left = Ail+Ele",
        "4: Left = Ail+Thr",
    ];
    choose(text, 0, &modes)
}

fn channel_order(file: &File, text: &str) -> Option<String> {
    order_of_channels(text.parse().ok()?, file.radio)
}

/// The order of the sticks on the first channels. The orders are listed as in a
/// dictionary whose alphabet is R, E, T, A.
pub(crate) fn order_of_channels(number: u8, radio: &RadioType) -> Option<String> {
    if radio.is_for_cars() {
        return ["ST, TH", "TH, ST"]
            .get(usize::from(number))
            .map(|order| (*order).to_owned());
    }
    let mut rest = usize::from(number);
    if rest >= 24 {
        return None;
    }
    let mut letters = vec!['R', 'E', 'T', 'A'];
    let mut order = String::new();
    for block in [6, 2, 1, 1] {
        order.push(letters.remove(rest / block));
        rest %= block;
    }
    Some(order)
}

fn time_zone(file: &File, text: &str) -> Option<String> {
    let quarters = match file.get("timezoneMinutes") {
        Some(quarters) => number(&quarters)?,
        None => 0,
    };
    let minutes = number(text)? * 60 + quarters * 15;
    let sign = if minutes < 0 { '-' } else { '+' };
    let minutes = minutes.abs();
    Some(format!("UTC{sign}{}:{:02}", minutes / 60, minutes % 60))
}

fn minutes_or_off(_: &File, text: &str) -> Option<String> {
    Some(match number(text)? {
        0 => "Off".to_owned(),
        1 => "1 minute".to_owned(),
        minutes => format!("{minutes} minutes"),
    })
}

fn duration(_: &File, text: &str) -> Option<String> {
    let seconds = number(text).filter(|n| *n >= 0)?;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    Some(format!("{hours}:{minutes:02}:{:02}", seconds % 60))
}

fn alert_mode(_: &File, text: &str) -> Option<String> {
    let text = match text {
        "mode_quiet" => "Quiet",
        "mode_alarms" => "Alarm",
        "mode_nokeys" => "NoKey",
        "mode_all" => "All",
        _ => return None,
    };
    Some(text.to_owned())
}

fn level(text: &str, highest: i64) -> Option<String> {
    let level = number(text).filter(|n| (0..=highest).contains(n))?;
    Some(format!("{level} of {highest}"))
}

fn normal_is_two(_: &File, text: &str) -> Option<String> {
    let level = level(text, 4)?;
    Some(if text == "2" {
        format!("{level} (normal)")
    } else {
        level
    })
}

fn volts(_: &File, text: &str) -> Option<String> {
    // A battery can't be below zero, so show such a number as it is written.
    let tenths = number(text).filter(|n| *n >= 0)?;
    Some(format!("{}.{} V", tenths / 10, tenths % 10))
}

fn source(file: &File, text: &str) -> Option<String> {
    Some(Source::parse(text).label(file.radio))
}

fn led(text: &str, default: &str) -> Option<String> {
    Some(match text {
        "LED_COLOR_RED" => "Red".to_owned(),
        "LED_COLOR_GREEN" => "Green".to_owned(),
        "LED_COLOR_BLUE" => "Blue".to_owned(),
        // The radio shows only the colour.
        "LED_COLOR_DEFAULT" => default.to_owned(),
        _ => return None,
    })
}

/// The contents of a `radio.yml` with another model selected. Leaves out its
/// `checksum`, which would no longer match. `None` if the radio can't select
/// this file, because it numbers its models and this has no such name.
pub(crate) fn with_selected_model(bytes: &[u8], file: &str) -> Option<Vec<u8>> {
    let lines = split_lines(bytes);
    let nodes = parse(&lines);
    let has = |key| find(&nodes, key).is_some();
    if has(MODEL_NUMBER) && !has("currModelFilename") {
        let number = (0..=u8::MAX).find(|number| numbered_model(*number) == file)?;
        return Some(with_settings(bytes, &[(MODEL_NUMBER, &number.to_string())]));
    }
    Some(with_lines(
        bytes,
        &[("currModelFilename", encode(file, true))],
    ))
}

/// The contents with other settings that are single words or numbers.
pub(crate) fn with_settings(bytes: &[u8], settings: &[(&str, &str)]) -> Vec<u8> {
    let settings = settings.iter();
    let encoded: Vec<_> = settings
        .map(|(key, value)| (*key, encode(value, false)))
        .collect();
    with_lines(bytes, &encoded)
}

fn with_lines(bytes: &[u8], settings: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut lines = split_lines(bytes);
    let nodes = parse(&lines);
    let ending = lines.first().map_or("\n", |line| line.ending);
    for (key, value) in settings {
        let line = Line {
            text: [key.as_bytes(), b": ", value].concat(),
            ending,
        };
        match find(&nodes, key) {
            Some(node) => lines[node.line] = line,
            None => lines.push(line),
        }
    }
    if let Some(checksum) = find(&nodes, "checksum") {
        lines.remove(checksum.line);
    }
    join_lines(lines.iter(), ending)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_radios_number_the_selected_model() {
        let bytes = b"checksum: 1\nboard: gx12\ncurrModel: 3\ninvertLCD: 0\n";
        let settings = RadioSettings::from_bytes(bytes);
        assert_eq!(settings.selected_model(), Some("model03.yml"));
        let changed = with_selected_model(bytes, "model12.yml").unwrap();
        assert_eq!(changed, b"board: gx12\ncurrModel: 12\ninvertLCD: 0\n");
        // It has no way to select these.
        for other in ["model3.yml", "model256.yml", "other.yml"] {
            assert_eq!(with_selected_model(bytes, other), None);
        }
        assert_eq!(settings.voice_language(), None);
        let german = RadioSettings::from_bytes(b"ttsLanguage: \"de\"\n");
        assert_eq!(german.voice_language(), Some("de"));
        let by_name = with_selected_model(b"board: t15\n", "model3.yml").unwrap();
        assert_eq!(by_name, b"board: t15\ncurrModelFilename: \"model3.yml\"\n");
    }
}
