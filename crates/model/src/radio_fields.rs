// SPDX-License-Identifier: GPL-3.0-or-later

//! The radio's own settings, as its menus have them: their names, their values,
//! and what each can be changed to.

use crate::button::{COLOURS, PARTS};
use crate::module_type::{Bluetooth, ModuleType};
use crate::names::{Source, SourceKind, SourceNames, SwitchLetter};
use crate::on_card::{BUILT_IN_THEME, OnCard, THEME_NAME_BYTES};
use crate::page::Page;
use crate::radio::{
    MODEL_NUMBER, Setting, SettingGroup, goes_by_number, is_model_name, number_of_model,
    numbered_model, order_of_channels,
};
use crate::radio_control::{RadioChoice, RadioControl, RadioNumber, RadioUnit, RadioValue, Scale};
use crate::radio_support::{Screen, StatusLight};
use crate::radios::{KnobType, RadioType, SwitchType};
use crate::text::{Line, Node, find};

/// Longest name of a switch, knob or stick.
pub(crate) const CONTROL_NAME_BYTES: usize = 3;
pub(crate) const OWNER_ID: &str = "ownerRegistrationID";
/// The settings that say which model a radio starts with. It has one of them.
pub(crate) const SELECTED_MODEL: [&str; 2] = ["currModelFilename", MODEL_NUMBER];
/// How many favourites the quick menu has room for.
const FAVOURITES: usize = 12;
const BUTTON_START: &str = "START_PREVIOUS";

/// The file, for reading several settings.
pub(crate) struct File<'a> {
    pub radio: &'static RadioType,
    pub lines: &'a [Line],
    pub nodes: &'a [Node],
    pub names: &'a SourceNames,
    pub card: Option<&'a OnCard>,
}

impl File<'_> {
    pub fn get(&self, key: &str) -> Option<String> {
        find(self.nodes, key).map(|node| node.text(self.lines))
    }

    pub fn at(&self, path: &[&str]) -> Option<&Node> {
        let (first, rest) = path.split_first()?;
        (rest.iter()).try_fold(find(self.nodes, first)?, |node, key| node.child(key))
    }

    /// The setting that the radio takes its selected model from.
    pub fn selected_model_key(&self) -> &'static str {
        let [name, number] = SELECTED_MODEL;
        match goes_by_number(self.nodes, self.lines) {
            true => number,
            false => name,
        }
    }

    /// The parts of a colour are in one text, such as `255,128,0`.
    pub fn text(&self, path: &[&str]) -> Option<String> {
        let node = self.at(path)?;
        let [list, entry, key] = path else {
            return Some(node.text(self.lines));
        };
        if !is_colour(path) {
            return Some(node.text(self.lines));
        }
        let usual = usual(self, list, entry, key);
        let parts = PARTS.into_iter().zip(usual.split(','));
        let parts = parts.map(|(part, usual)| match node.child_text(self.lines, part) {
            Some(text) => text,
            None => usual.to_owned(),
        });
        Some(parts.collect::<Vec<_>>().join(","))
    }

    /// Exactly as it is in the file.
    pub fn raw(&self, path: &[&str]) -> Option<Vec<u8>> {
        self.at(path).map(|node| node.raw(self.lines).to_vec())
    }

    fn number(&self, key: &str) -> Option<i32> {
        self.get(key)?.parse().ok()
    }
}

/// What a setting holds.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// It can't be changed. Turns the text in the file into a readable value,
    /// or gives `None` to show it as it is.
    Shown(fn(&File, &str) -> Option<String>),
    /// 1 is on.
    OnOff,
    /// Written as `ON` and `OFF`.
    OnOffWord,
    /// 1 is off, for settings that turn something off.
    OffOn,
    /// The texts in the file and what they mean, in the order of the radio.
    Named(&'static [(&'static str, &'static str)]),
    /// The same if it depends on the radio or on other settings.
    Listed(fn(&File, &[&str]) -> Vec<RadioChoice>),
    Number(fn(&File) -> Scale),
    /// Hours, with the quarters in a setting of their own.
    TimeZone,
    /// The most bytes.
    Name(usize),
    /// See [`File::text`].
    Colour,
}
use Kind::{Colour, Listed, Name, Named, Number, OffOn, OnOff, OnOffWord, Shown, TimeZone};

/// Whether this is a colour, which has settings of its own in the file.
pub(crate) fn is_colour(path: &[&str]) -> bool {
    matches!(path, ["switchConfig", _, key] if COLOURS.contains(key))
}

fn colour(text: &str) -> Option<u32> {
    let mut parts = text.split(',').map(|part| part.parse::<u8>().ok());
    let mut part = || parts.next().flatten();
    Some(u32::from_be_bytes([0, part()?, part()?, part()?]))
}

/// The same value in the form that is among the choices.
fn usual_form(file: &File, path: &[&str], raw: &str) -> String {
    let blue = file.radio.status_light() == StatusLight::RedAndBlue;
    let text = match (path, raw) {
        (["statusLedError"], "LED_COLOR_DEFAULT") => "LED_COLOR_RED",
        (["statusLedReady"], "LED_COLOR_DEFAULT") => "LED_COLOR_BLUE",
        (["statusLedEmit"], "LED_COLOR_DEFAULT") if blue => "LED_COLOR_BLUE",
        (["statusLedEmit"], "LED_COLOR_DEFAULT") => "LED_COLOR_GREEN",
        // Radios with a colour screen treat "off" as keys.
        (["backlightMode"], "backlight_mode_off") if file.radio.has_colour_screen => {
            "backlight_mode_keys"
        }
        // And shows 0 as the first step.
        (["lightAutoOff"], "0") if file.radio.has_colour_screen => "1",
        (["selectedTheme"], "") => BUILT_IN_THEME,
        (["selectedTheme"], _) => &raw[..raw.floor_char_boundary(THEME_NAME_BYTES)],
        (["currModelFilename"], _) => {
            let mut models = file.card.iter().flat_map(|card| &card.models);
            let same = models.find(|model| model.file.eq_ignore_ascii_case(raw));
            same.map_or(raw, |model| &model.file)
        }
        (["modelGVDisabled"], "1") if !file.radio.can_hide_variables() => "0",
        // The radio raises it to at least the other one.
        (["backlightBright"], _) => match (raw.parse::<i32>(), file.radio.screen_brightness()) {
            (Ok(below), Screen::Colour(_, highest)) => {
                let off = file.number("blOffBright").unwrap_or(0).clamp(0, highest);
                return below.min(highest - off).to_string();
            }
            _ => raw,
        },
        // It rounds down.
        (["speakerPitch"], _) => match raw.parse::<i32>() {
            Ok(pitch) => return (pitch / 15 * 15).to_string(),
            Err(_) => raw,
        },
        (["potsConfig", _, "type"], _) if raw.eq_ignore_ascii_case("none") => "NONE",
        (["serialPort", port, "mode"], _) if raw == "NONE" || file.radio.port_is_fixed(port) => {
            unused_port(file, port)
        }
        _ => raw,
    };
    text.to_owned()
}

impl Kind {
    pub fn control(&self, file: &File, path: &[&str], raw: &str) -> Option<RadioControl> {
        let raw = usual_form(file, path, raw);
        let among = |choices: Vec<RadioChoice>| RadioControl::Choices {
            chosen: choices.iter().position(|choice| choice.code == raw),
            choices,
        };
        let flag = |on: &str, off: &str| match raw.as_str() {
            text if text == on => Some(true),
            text if text == off => Some(false),
            _ => None,
        };
        Some(match self {
            Shown(_) => return None,
            OnOff => RadioControl::OnOff(flag("1", "0")),
            OffOn => RadioControl::OnOff(flag("0", "1")),
            OnOffWord => RadioControl::OnOff(flag("ON", "OFF")),
            Colour => RadioControl::Colour(colour(&raw)),
            Named(choices) => among(
                choices
                    .iter()
                    .map(|(code, label)| choice(code, label))
                    .collect(),
            ),
            Listed(choices) => among(choices(file, path)),
            Number(scale) => RadioControl::Number(scale(file).number(raw.parse().ok())),
            TimeZone => {
                let quarters = match file.get("timezoneMinutes") {
                    Some(quarters) => quarters.parse().ok(),
                    None => Some(0),
                };
                let hours = raw
                    .parse::<i32>()
                    .ok()
                    .filter(|hours| hours.unsigned_abs() < 100);
                let now = hours.zip(quarters.filter(|q: &i32| q.unsigned_abs() < 100));
                let now = now.map(|(hours, quarters)| hours * 4 + quarters);
                let choices = time_zones(file);
                RadioControl::Choices {
                    chosen: choices.iter().position(|(zone, _)| Some(*zone) == now),
                    choices: choices.into_iter().map(|(_, choice)| choice).collect(),
                }
            }
            Name(max_bytes) => RadioControl::Text {
                value: raw,
                max_bytes: *max_bytes,
            },
        })
    }

    /// The settings to change for a value, with their texts in the file.
    pub fn stored(
        &self,
        file: &File,
        path: &[&str],
        value: &RadioValue,
    ) -> Option<Vec<(Vec<String>, String)>> {
        let at = |path: &[&str]| path.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>();
        let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
        let mut others = Vec::new();
        let text = match (self, value) {
            (OnOff, RadioValue::OnOff(on)) => flag(*on),
            (OffOn, RadioValue::OnOff(on)) => flag(!on),
            (OnOffWord, RadioValue::OnOff(on)) => if *on { "ON" } else { "OFF" }.to_owned(),
            (Colour, RadioValue::Colour(colour)) => {
                let [_, red, green, blue] = colour.to_be_bytes();
                format!("{red},{green},{blue}")
            }
            (Named(_) | Listed(_), RadioValue::Choice(code)) => code.clone(),
            (TimeZone, RadioValue::Choice(code)) => {
                let (hours, quarters) = code.split_once(':')?;
                if file.get("timezoneMinutes").is_some() {
                    others.push((at(&["timezoneMinutes"]), quarters.to_owned()));
                }
                hours.to_owned()
            }
            (Number(scale), RadioValue::Number(shown)) => {
                let stored = scale(file).stored(*shown)?;
                // The highest pitch moves along, but has limits of its own on
                // colour radios.
                if path == ["varioPitch"]
                    && file.radio.has_colour_screen
                    && let Some(range) = file.number("varioRange")
                {
                    let range = range.clamp(-800 - stored, 800 - stored);
                    others.push((at(&["varioRange"]), range.to_string()));
                }
                // Keeps the other one as the radio has raised it.
                if path == ["blOffBright"]
                    && let Some(on) = file.get("backlightBright")
                {
                    let raised = usual_form(file, &["backlightBright"], &on);
                    if raised != on {
                        others.push((at(&["backlightBright"]), raised));
                    }
                }
                stored.to_string()
            }
            (Name(_), RadioValue::Text(text)) => text.clone(),
            _ => return None,
        };
        others.push((at(path), text));
        Some(others)
    }

    fn text(&self, file: &File, path: &[&str], raw: &str) -> String {
        let readable = match (self, self.control(file, path, raw)) {
            (Shown(format), _) => format(file, raw),
            (_, Some(control)) => control.text(),
            _ => None,
        };
        readable.unwrap_or_else(|| raw.to_owned())
    }
}

impl RadioControl {
    /// The value for people to read. `None` if the file has something else.
    fn text(&self) -> Option<String> {
        match self {
            RadioControl::OnOff(on) => Some(if (*on)? { "On" } else { "Off" }.to_owned()),
            RadioControl::Choices { choices, chosen } => Some(choices[(*chosen)?].label.clone()),
            RadioControl::Number(RadioNumber {
                value,
                unit,
                limits,
                ..
            }) => {
                let value = (*value)?;
                let is_likely = match unit {
                    RadioUnit::Level(_) | RadioUnit::Strength => limits.contains(&value),
                    // A battery can't be below zero, for example.
                    _ => value >= 0 || *limits.start() < 0,
                };
                is_likely.then(|| unit.text(value))
            }
            RadioControl::Text { value, .. } => Some(value.clone()),
            RadioControl::Colour(colour) => Some(format!("#{:06X}", (*colour)?)),
        }
    }
}

fn choice(code: &str, label: &str) -> RadioChoice {
    RadioChoice {
        code: code.to_owned(),
        label: label.to_owned(),
    }
}

/// The time zones in quarters of an hour. The code has the hours and quarters
/// of the file.
fn time_zones(file: &File) -> Vec<(i32, RadioChoice)> {
    let step = match file.get("timezoneMinutes") {
        Some(_) => 1,
        None => 4,
    };
    let zones = (-12 * 4..=14 * 4).step_by(step).map(|zone: i32| {
        let sign = if zone < 0 { '-' } else { '+' };
        let label = format!("UTC{sign}{}:{:02}", zone.abs() / 4, zone.abs() % 4 * 15);
        (zone, choice(&format!("{}:{}", zone / 4, zone % 4), &label))
    });
    zones.collect()
}

/// A setting at the top of the file: its name there, its name on the radio and
/// what it holds.
type Entry = (&'static str, &'static str, Kind);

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

/// For settings that aren't in the radio's menus, or not that this library knows.
pub(crate) const NOT_SHOWN: &str = "Not shown on the radio";
const RADIO_SETUP: &str = "Radio setup";
const HARDWARE: &str = "Hardware";

const LEVEL: Kind = Number(|_| Scale::plain(0, 4, RadioUnit::Strength));
const VOLTS: RadioUnit = RadioUnit::Volts;
const ALERTS: Kind = Named(&[
    ("mode_quiet", "Quiet"),
    ("mode_alarms", "Alarm"),
    ("mode_nokeys", "NoKey"),
    ("mode_all", "All"),
]);
const LED: Kind = Listed(|file, _| {
    let mut colours = vec![
        choice("LED_COLOR_RED", "Red"),
        choice("LED_COLOR_GREEN", "Green"),
        choice("LED_COLOR_BLUE", "Blue"),
    ];
    if file.radio.status_light() == StatusLight::RedAndBlue {
        colours.remove(1);
    }
    colours
});
const AS_WRITTEN: Kind = Shown(|_, _| None);
const SOURCE: Kind = Listed(|file, path| {
    let radio = file.radio;
    let mut kinds = vec![SourceKind::None];
    kinds.extend((radio.knobs.iter()).map(|place| SourceKind::Knob(place.knob)));
    let light = radio.has_light_sensor();
    kinds.extend(light.then(|| SourceKind::Unknown(LIGHT_SENSOR.to_owned())));
    let switches = SwitchLetter::ALL.into_iter();
    kinds.extend((switches.filter(|letter| radio.has_switch(*letter))).map(SourceKind::Switch));
    kinds.extend((1..=radio.buttons).map(SourceKind::Button));
    let is_there = |kind: &SourceKind| match kind {
        SourceKind::Knob(knob) => !is_none(file, "potsConfig", knob.code()),
        SourceKind::Switch(letter) => !is_none(file, "switchConfig", &letter.to_string()),
        _ => true,
    };
    let sources = kinds.into_iter().filter(is_there);
    let mut codes: Vec<_> = sources.map(|kind| kind.to_string()).collect();
    // Another one has a name too, but isn't offered.
    let now = file.text(path);
    codes.extend(now.filter(|now| !now.is_empty() && !codes.contains(now)));
    let sources = codes.into_iter().map(|code| {
        let label = match code.as_str() {
            LIGHT_SENSOR => "Ambient light".to_owned(),
            _ => file.names.label(&Source::parse(&code)),
        };
        RadioChoice { code, label }
    });
    sources.collect()
});
const LIGHT_SENSOR: &str = "LIGHT";

/// Whether the settings say that this switch or knob isn't there.
fn is_none(file: &File, list: &str, entry: &str) -> bool {
    text_or_usual(file, [list, entry, "type"]).eq_ignore_ascii_case("none")
}

const THEME: Kind = Listed(|file, path| {
    let own = file.card.iter().flat_map(|card| &card.themes);
    let own = own.map(|name| choice(name, name));
    let themes = [choice(BUILT_IN_THEME, BUILT_IN_THEME)].into_iter();
    with_present(file, path, themes.chain(own).collect(), str::to_owned)
});
const MODEL: Kind = Listed(|file, path| {
    let is_numbered = path == [MODEL_NUMBER];
    let models = file.card.iter().flat_map(|card| &card.models);
    let models = models.filter_map(|model| {
        let code = match is_numbered {
            true => number_of_model(&model.file)?.to_string(),
            false if is_model_name(&model.file) => model.file.clone(),
            false => return None,
        };
        Some(choice(&code, &model.name))
    });
    with_present(file, path, models.collect(), |code| {
        let number = code.parse().ok().filter(|_| is_numbered);
        number.map_or_else(|| code.to_owned(), numbered_model)
    })
});

/// Adds what the file has now, if the card no longer has that.
fn with_present(
    file: &File,
    path: &[&str],
    mut choices: Vec<RadioChoice>,
    name: impl Fn(&str) -> String,
) -> Vec<RadioChoice> {
    let now = usual_form(file, path, &file.text(path).unwrap_or_default());
    if !now.is_empty() && !choices.iter().any(|choice| choice.code == now) {
        let label = match file.card {
            Some(_) => format!("{} (not on this card)", name(&now)),
            None => name(&now),
        };
        choices.push(choice(&now, &label));
    }
    choices
}

pub(crate) const VOICES: [(&str, &str); 22] = [
    ("ar", "Arabic"),
    ("cn", "Chinese"),
    ("cz", "Czech"),
    ("da", "Danish"),
    ("de", "German"),
    ("en", "English"),
    ("es", "Spanish"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("he", "Hebrew"),
    ("hu", "Hungarian"),
    ("it", "Italian"),
    ("jp", "Japanese"),
    ("ko", "Korean"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("se", "Swedish"),
    ("sk", "Slovak"),
    ("tw", "Taiwanese"),
    ("ua", "Ukrainian"),
];

/// The settings as the radio's menus have them, in the same order. A few are
/// from other menus than Radio Setup.
const GROUPS: &[(&str, &str, Contents)] = &[
    (
        RADIO_SETUP,
        "Sound",
        Settings(&[
            ("beepMode", "Mode", ALERTS),
            (
                "speakerVolume",
                "Volume",
                Number(|file| {
                    let highest = file.radio.highest_volume();
                    Scale::plain(0, highest, RadioUnit::Level(highest))
                }),
            ),
            ("beepVolume", "Beep volume", LEVEL),
            ("beepLength", "Beep length", LEVEL),
            (
                "speakerPitch",
                "Beep pitch",
                Number(|_| Scale {
                    step: 15,
                    ..Scale::plain(0, 300, RadioUnit::AddedHertz)
                }),
            ),
            ("wavVolume", "Wav volume", LEVEL),
            ("backgroundVolume", "Background volume", LEVEL),
            ("volumeSrc", "Control", SOURCE),
        ]),
    ),
    (
        RADIO_SETUP,
        "Variometer",
        Settings(&[
            ("varioVolume", "Volume", LEVEL),
            (
                "varioPitch",
                "Pitch zero",
                Number(|_| Scale {
                    step: 10,
                    add: 700,
                    ..Scale::plain(-400, 400, RadioUnit::Hertz)
                }),
            ),
            (
                "varioRange",
                "Pitch max",
                Number(|file| {
                    let pitch = file.number("varioPitch").unwrap_or(0).clamp(-400, 400);
                    // Colour radios go from 900 to 2500 Hz, whatever the pitch at
                    // zero is.
                    let moved = if file.radio.has_colour_screen {
                        pitch
                    } else {
                        0
                    };
                    Scale {
                        step: 10,
                        add: 1700 + pitch,
                        ..Scale::plain(-800 - moved, 800 - moved, RadioUnit::Hertz)
                    }
                }),
            ),
            (
                "varioRepeat",
                "Repeat zero",
                Number(|_| Scale {
                    add: 500,
                    times: 10,
                    ..Scale::plain(-30, 50, RadioUnit::Milliseconds)
                }),
            ),
        ]),
    ),
    (
        RADIO_SETUP,
        "Haptic",
        Settings(&[
            ("hapticMode", "Mode", ALERTS),
            ("hapticLength", "Length", LEVEL),
            ("hapticStrength", "Strength", LEVEL),
        ]),
    ),
    (
        RADIO_SETUP,
        "Alarms",
        Settings(&[
            (
                "vBatWarn",
                "Battery low",
                Number(|file| Scale::plain(file.radio.lowest_battery_warning(), 120, VOLTS)),
            ),
            (
                "inactivityTimer",
                "Inactivity",
                Number(|_| Scale::plain(0, 250, RadioUnit::Minutes)),
            ),
            ("disableMemoryWarning", "Memory low warning", OffOn),
            ("disableAlarmWarning", "Sound off warning", OffOn),
            ("disableRssiPoweroffAlarm", "Check RSSI on shutdown", OffOn),
            (
                "disableTrainerPoweroffAlarm",
                "Check trainer on shutdown",
                OffOn,
            ),
        ]),
    ),
    (
        RADIO_SETUP,
        "Backlight",
        Settings(&[
            (
                "backlightMode",
                "Mode",
                Listed(|file, _| {
                    let mut modes = vec![
                        choice("backlight_mode_off", "OFF"),
                        choice("backlight_mode_keys", "Keys"),
                        choice("backlight_mode_sticks", "Controls"),
                        choice("backlight_mode_all", "Both"),
                        choice("backlight_mode_on", "ON"),
                    ];
                    if file.radio.has_colour_screen {
                        modes.remove(0);
                    }
                    modes
                }),
            ),
            (
                "lightAutoOff",
                "Inactivity timeout",
                Number(|file| Scale {
                    times: 5,
                    ..Scale::plain(file.radio.has_colour_screen.into(), 120, RadioUnit::Seconds)
                }),
            ),
            (
                "backlightBright",
                "ON brightness",
                Number(|file| {
                    let (lowest, highest) = match file.radio.screen_brightness() {
                        Screen::Colour(lowest, highest) => {
                            let off = file.number("blOffBright").unwrap_or(lowest);
                            (off.clamp(lowest, highest), highest)
                        }
                        _ => (0, 100),
                    };
                    Scale {
                        add: highest,
                        times: -1,
                        ..Scale::plain(0, highest - lowest, RadioUnit::Percent)
                    }
                }),
            ),
            (
                "blOffBright",
                "OFF brightness",
                Number(|file| match file.radio.screen_brightness() {
                    Screen::Colour(lowest, highest) => {
                        let on = file.get("backlightBright").unwrap_or_default();
                        let on = usual_form(file, &["backlightBright"], &on);
                        let on = highest - on.parse().unwrap_or(0).clamp(0, 100);
                        Scale::plain(lowest, on.clamp(lowest, highest), RadioUnit::Percent)
                    }
                    _ => Scale::plain(0, 100, RadioUnit::Percent),
                }),
            ),
            (
                "contrast",
                "Contrast",
                Number(|file| match file.radio.screen_brightness() {
                    Screen::Lcd(lowest, highest) | Screen::Oled(lowest, highest) => {
                        Scale::plain(lowest, highest, RadioUnit::None)
                    }
                    Screen::Colour(..) => Scale::plain(0, 255, RadioUnit::None),
                }),
            ),
            (
                "backlightColor",
                "Color",
                Number(|_| Scale::plain(0, 20, RadioUnit::Mix(20))),
            ),
            ("backlightSrc", "Control", SOURCE),
            ("keysBacklight", "Keys backlight", OnOff),
            ("alarmsFlash", "Alarm", OnOff),
        ]),
    ),
    (
        RADIO_SETUP,
        "Status LED",
        Settings(&[
            (
                "statusLedDim",
                "Brightness",
                Number(|_| Scale {
                    step: 10,
                    add: 100,
                    times: -1,
                    ..Scale::plain(0, 90, RadioUnit::Percent)
                }),
            ),
            ("statusLedSrc", "Control", SOURCE),
            ("statusLedError", "Error", LED),
            ("statusLedReady", "Ready", LED),
            ("statusLedEmit", "Transmitting", LED),
        ]),
    ),
    (
        RADIO_SETUP,
        "GPS",
        Settings(&[
            ("timezone", "Time zone", TimeZone),
            ("adjustRTC", "Adjust RTC", OnOff),
            (
                "gpsFormat",
                "Coordinate format",
                Named(&[("0", "DMS"), ("1", "NMEA")]),
            ),
        ]),
    ),
    (
        RADIO_SETUP,
        "Enabled features",
        Settings(&[
            ("radioThemesDisabled", "Themes", OffOn),
            ("radioGFDisabled", "Global functions", OffOn),
            ("radioTrainerDisabled", "Trainer", OffOn),
            ("modelHeliDisabled", "Heli settings", OffOn),
            ("modelFMDisabled", "Flight modes", OffOn),
            ("modelGVDisabled", "Global variables", OffOn),
            ("modelCurvesDisabled", "Curves", OffOn),
            ("modelLSDisabled", "Logical switches", OffOn),
            ("modelSFDisabled", "Special functions", OffOn),
            ("modelCustomScriptsDisabled", "Mixer scripts", OffOn),
            ("modelTelemetryDisabled", "Telemetry", OffOn),
        ]),
    ),
    (
        RADIO_SETUP,
        "Manage models",
        Settings(&[
            ("currModelFilename", "Selected model", MODEL),
            (MODEL_NUMBER, "Selected model", MODEL),
            (
                "modelSelectLayout",
                "Layout",
                Named(&[
                    ("0", "Large pictures"),
                    ("1", "Small pictures"),
                    ("2", "Names in two columns"),
                    ("3", "Names in one column"),
                ]),
            ),
            ("modelQuickSelect", "Model quick select", OnOff),
            (
                "labelSingleSelect",
                "Label select",
                Named(&[("0", "Multi select"), ("1", "Single select")]),
            ),
            (
                "labelMultiMode",
                "Label matching",
                Named(&[("0", "Match all"), ("1", "Match any")]),
            ),
            (
                "favMultiMode",
                "Favorites matching",
                Named(&[("0", "Must match"), ("1", "Optional match")]),
            ),
        ]),
    ),
    (
        RADIO_SETUP,
        "Key shortcuts",
        Settings(&[
            ("keyLockEnabled", "Key lock", OnOff),
            ("keyShortcuts", "Keys", AS_WRITTEN),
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
            ("oneLogPerDay", "One log per day", OnOff),
            (
                "splashMode",
                "Splash screen",
                Named(&[
                    ("3", "1 s"),
                    ("2", "2 s"),
                    ("1", "3 s"),
                    ("0", "4 s"),
                    ("-1", "6 s"),
                    ("-2", "8 s"),
                    ("-3", "10 s"),
                    ("-4", "15 s"),
                ]),
            ),
            ("dontPlayHello", "Startup sound", OffOn),
            (
                "pwrOnSpeed",
                "Pwr On delay",
                Named(&[("2", "0 s"), ("1", "1 s"), ("0", "2 s"), ("-1", "3 s")]),
            ),
            (
                "pwrOffSpeed",
                "Pwr Off delay",
                Named(&[
                    ("2", "0 s"),
                    ("-2", "0.5 s"),
                    ("1", "1 s"),
                    ("0", "2 s"),
                    ("-1", "3 s"),
                ]),
            ),
            (
                "pwrOffIfInactive",
                "Power Auto Off",
                Number(|_| Scale::plain(0, 255, RadioUnit::Minutes)),
            ),
            ("disablePwrOnOffHaptic", "Power ON/OFF Haptic", OffOn),
            (OWNER_ID, "Owner ID", Name(8)),
            (
                "countryCode",
                "Country code",
                Named(&[("0", "America"), ("1", "Japan"), ("2", "Europe")]),
            ),
            ("ttsLanguage", "Voice language", Named(&VOICES)),
            (
                "uiLanguage",
                "Text language",
                Listed(|_, _| {
                    let texts = VOICES.iter().filter(|(code, _)| *code != "hu");
                    texts.map(|(code, label)| choice(code, label)).collect()
                }),
            ),
            (
                "imperial",
                "Units",
                Named(&[("0", "Metric"), ("1", "Imperial")]),
            ),
            (
                "ppmunit",
                "PPM Units",
                Named(&[("0", "0.--"), ("1", "0.0"), ("2", "us")]),
            ),
            (
                "switchesDelay",
                "Play delay (sw. mid pos)",
                Number(|_| Scale {
                    add: 150,
                    times: 10,
                    ..Scale::plain(-15, 85, RadioUnit::Milliseconds)
                }),
            ),
            (
                "USBMode",
                "USB mode",
                Named(&[
                    ("0", "Ask"),
                    ("1", "Joystick"),
                    ("2", "Storage"),
                    ("3", "Serial"),
                ]),
            ),
            ("usbChargeDisabled", "Charge while radio on", OffOn),
            (
                "rotEncMode",
                "Rotary Encoder Mode",
                Named(&[("0", "Normal"), ("1", "Inverted")]),
            ),
            (
                "hatsMode",
                "Hats mode",
                Named(&[
                    ("TRIMS_ONLY", "Trims only"),
                    ("KEYS_ONLY", "Keys only"),
                    ("SWITCHABLE", "Switchable"),
                ]),
            ),
            (
                "templateSetup",
                "Default channel order",
                Listed(|file, _| {
                    let orders = (0..).map_while(|number| {
                        let order = order_of_channels(number, file.radio)?;
                        Some(choice(&number.to_string(), &order))
                    });
                    orders.collect()
                }),
            ),
            (
                "stickMode",
                "Mode",
                Named(&[
                    ("0", "1: Left = Rud+Ele"),
                    ("1", "2: Left = Rud+Thr"),
                    ("2", "3: Left = Ail+Ele"),
                    ("3", "4: Left = Ail+Thr"),
                ]),
            ),
        ]),
    ),
    (
        "Global functions",
        "Global functions",
        Inside(&["customFn"], any),
    ),
    ("Trainer", "Trainer", Inside(&["trainer", "mix"], any)),
    (
        "Trainer",
        "Trainer",
        // The radio shows it only with the teacher's radio on a cable.
        Settings(&[(
            "PPM_Multiplier",
            "Multiplier",
            Number(|_| Scale {
                add: 10,
                ..Scale::plain(-10, 40, RadioUnit::Tenths)
            }),
        )]),
    ),
    (
        "Themes",
        "Themes",
        Settings(&[("selectedTheme", "Theme", THEME)]),
    ),
    (
        HARDWARE,
        "Battery and filter",
        Settings(&[
            (
                "vBatMin",
                "Battery meter range, lowest",
                Number(|file| {
                    let end = file.number("vBatMax").unwrap_or(160).clamp(31, 160);
                    Scale::plain(30, end - 1, VOLTS)
                }),
            ),
            (
                "vBatMax",
                "Battery meter range, highest",
                Number(|file| {
                    let start = file.number("vBatMin").unwrap_or(30).clamp(30, 159);
                    Scale::plain(start + 1, 160, VOLTS)
                }),
            ),
            (
                "txVoltageCalibration",
                "Battery calibration",
                Number(|file| {
                    let steps = file.radio.calibration_steps();
                    let unit = steps.map_or(RadioUnit::None, RadioUnit::Correction);
                    Scale::plain(-127, 127, unit)
                }),
            ),
            ("disableRtcWarning", "Check RTC voltage", OffOn),
            ("noJitterFilter", "ADC filter", OffOn),
            ("audioMuteEnable", "Mute if no sound", OnOff),
            (
                "trainerTipOnly",
                "Trainer lead",
                Named(&[("0", "Crossover"), ("1", "Standard")]),
            ),
        ]),
    ),
    (
        HARDWARE,
        "Internal RF",
        Settings(&[
            (
                "internalModule",
                "Type",
                Listed(|file, _| {
                    let mut types = file.radio.internal_modules().to_vec();
                    // Another one has a name too, but isn't offered.
                    let now = file.get("internalModule").unwrap_or_default();
                    types.extend(ModuleType::parse(&now).filter(|now| !types.contains(now)));
                    let types = types.into_iter();
                    let types = types.map(|kind| choice(kind.name_in_file(), kind.label()));
                    let none = (now == "TYPE_NONE").then(|| choice(&now, "None"));
                    types.chain(none).collect()
                }),
            ),
            (
                "internalModuleBaudrate",
                "Baudrate",
                Listed(|file, _| {
                    let speeds = file.radio.internal_speeds().into_iter();
                    speeds
                        .map(|(number, name)| choice(&number.to_string(), name))
                        .collect()
                }),
            ),
            (
                "antennaMode",
                "Antenna",
                Listed(|file, _| {
                    let modes = [
                        ("MODE_INTERNAL", "Internal"),
                        ("MODE_ASK", "Ask"),
                        ("MODE_PER_MODEL", "Per model"),
                        ("MODE_EXTERNAL", file.radio.external_antenna()),
                    ];
                    modes.map(|(code, label)| choice(code, label)).into()
                }),
            ),
        ]),
    ),
    (
        HARDWARE,
        "External RF",
        Settings(&[(
            "uartSampleMode",
            "Sample Mode",
            Named(&[("0", "Normal"), ("1", "OneBit")]),
        )]),
    ),
    (
        HARDWARE,
        "Bluetooth",
        Settings(&[
            (
                "bluetoothMode",
                "Mode",
                Listed(|file, _| {
                    let mut modes = vec![choice("OFF", "Off"), choice("TELEMETRY", "Telemetry")];
                    if file.radio.bluetooth != Bluetooth::OnlyTelemetry {
                        modes.push(choice("TRAINER", "Trainer"));
                    }
                    modes
                }),
            ),
            ("bluetoothName", "Name", Name(10)),
        ]),
    ),
    (HARDWARE, "Serial port", Inside(&["serialPort"], any)),
    (HARDWARE, "Axis", Inside(&["sticksConfig"], any)),
    (
        HARDWARE,
        "Axis",
        Settings(&[
            (
                "imuInvert",
                "Invert tilt",
                Named(&[
                    ("0", "None"),
                    ("1", "TltX"),
                    ("2", "TltY"),
                    ("3", "TltX and TltY"),
                ]),
            ),
            (
                "stickDeadZone",
                "Dead zone",
                Named(&[
                    ("0", "0"),
                    ("1", "2"),
                    ("2", "4"),
                    ("3", "8"),
                    ("4", "16"),
                    ("5", "32"),
                    ("6", "64"),
                    ("7", "128"),
                ]),
            ),
        ]),
    ),
    (HARDWARE, "Pots", Inside(&["potsConfig"], any)),
    (
        HARDWARE,
        "Switches",
        Inside(&["switchConfig"], |key| !is_button(key)),
    ),
    (
        HARDWARE,
        "Flexible switches",
        Inside(&["flexSwitches"], any),
    ),
    (
        HARDWARE,
        "Customizable switches",
        Inside(&["switchConfig"], is_button),
    ),
    (
        HARDWARE,
        "Screen",
        Settings(&[("invertLCD", "Invert", OnOff)]),
    ),
    (
        "Other",
        "Other",
        Settings(&[
            ("board", "Radio", AS_WRITTEN),
            ("semver", "Firmware version", AS_WRITTEN),
            (
                "globalTimer",
                "Total running time",
                Shown(|_, v| duration(v)),
            ),
        ]),
    ),
    // The radio measures these itself.
    (NOT_SHOWN, "Calibration", Inside(&["calib"], any)),
];

fn duration(text: &str) -> Option<String> {
    let seconds = text
        .parse()
        .ok()
        .filter(|seconds: &u32| *seconds < 1 << 31)?;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    Some(format!("{hours}:{minutes:02}:{:02}", seconds % 60))
}

/// Whether this radio has a setting that is in its file. Many files have
/// settings that the radio ignores.
fn is_offered(file: &File, key: &str) -> bool {
    let radio = file.radio;
    let has = |key| find(file.nodes, key).is_some();
    match key {
        "audioMuteEnable" => radio.can_mute_amplifier,
        "keyLockEnabled" => radio.can_lock_keys,
        "rotEncMode" => !has("hatsMode"),
        "statusLedDim" | "statusLedSrc" | "statusLedError" | "statusLedReady" | "statusLedEmit" => {
            radio.status_light() != StatusLight::None
        }
        "trainerTipOnly" => radio.has_trainer_lead(),
        "keysBacklight" => radio.has_key_lights(),
        "contrast" => !radio.has_colour_screen,
        "invertLCD" => radio.screen == (128, 64),
        "backlightColor" => radio.has_backlight_colours(),
        OWNER_ID => radio.has_owner_id(),
        "selectedTheme" => radio.has_colour_screen,
        "currModelFilename" | MODEL_NUMBER => key == file.selected_model_key(),
        "backlightBright" => !matches!(radio.screen_brightness(), Screen::Oled(..)),
        "pwrOnSpeed" | "disableMemoryWarning" => !radio.has_colour_screen,
        "pwrOffSpeed" => radio.has_power_off_delay(),
        "bluetoothMode" | "bluetoothName" => radio.has_bluetooth(),
        "antennaMode" => !radio.modules.switchable_antenna.is_empty(),
        "internalModule" => !radio.internal_modules().is_empty(),
        "internalModuleBaudrate" => {
            let module = file.get("internalModule");
            module.is_some_and(|name| ModuleType::parse(&name) == Some(ModuleType::Crossfire))
        }
        // All four mean the same with a wheel.
        "stickMode" => !radio.is_for_cars(),
        "modelHeliDisabled" => radio.has_helicopter,
        "modelGVDisabled" => radio.can_hide_variables(),
        _ => true,
    }
}

/// Whether an entry of a list has this setting in the file of this radio.
pub(crate) fn has_setting(radio: &RadioType, list: &str, entry: &str, key: &str) -> bool {
    if list != "switchConfig" || matches!(key, "name" | "type") {
        return true;
    }
    let is_button = match Source::parse(entry).kind {
        SourceKind::Button(_) => true,
        SourceKind::Switch(letter) => radio.button_switches.contains(&letter),
        _ => false,
    };
    is_button && (key == "start" || radio.has_button_colours())
}

/// Whether the radio's menus have a setting of an entry in a list, which can depend
/// on the others of that entry.
fn is_offered_inside(file: &File, list: &str, entry: &str, key: &str) -> bool {
    let kind = || text_or_usual(file, [list, entry, "type"]);
    match (list, key) {
        ("serialPort", "power") => file.radio.switches_port_power() && entry != "VCP",
        ("potsConfig", "inv") => kind() != KnobType::SixPositions.code(),
        // One that has to be held always starts off.
        ("switchConfig", "start") if kind() == SwitchType::Toggle.code() => false,
        ("switchConfig", _) if key != "name" && key != "type" => {
            has_setting(file.radio, list, entry, key) && !is_none(file, list, entry)
        }
        _ => true,
    }
}

/// What to tell a person before they change a setting.
pub(crate) fn caution(radio: &RadioType, path: &[&str]) -> Option<&'static str> {
    Some(match path {
        ["internalModule"] => {
            "It must be the transmitter that is built into the radio. With another one, no model \
             can transmit."
        }
        ["internalModuleBaudrate" | "uartSampleMode"] => {
            "It must suit the transmitter module. With a wrong one, no model can transmit."
        }
        ["antennaMode"] if radio.modules.switchable_antenna == [ModuleType::XjtPxx1] => {
            "This only works with models that use the built-in XJT. The others use the internal \
             antenna. Fit the external one before you choose it. Transmitting without one can \
             damage the module."
        }
        ["antennaMode"] => {
            "Fit the external antenna before you choose it. Transmitting without one can damage \
             the module."
        }
        ["countryCode"] => "It must match where you fly.",
        [OWNER_ID] => {
            "FrSky ACCESS receivers are registered with this ID. The models on this card keep the \
             ID that they have, so their receivers should go on working. If some have none yet, \
             you can choose one for them when you save. New models get the new one, and then a \
             receiver may have to be registered again. So write the old one down first."
        }
        ["txVoltageCalibration"] => match radio.calibration_steps() {
            Some(_) => {
                "Set it on the radio if you can, with a voltmeter beside it, because this program \
                 can't show the voltage. With a wrong value, the radio warns of a low battery too \
                 early or too late."
            }
            None => "This changes nothing on this radio, because it has a separate voltage sensor.",
        },
        ["currModelFilename" | MODEL_NUMBER] => {
            "The radio starts with this model. Check that it is the one you want before you fly."
        }
        ["stickMode"] => "This counts for every model. Check the controls before you fly.",
        ["sticksConfig" | "potsConfig", _, "inv"] | ["imuInvert"] => {
            "This counts for every model. Check the controls before you fly."
        }
        ["switchConfig" | "potsConfig", _, "type"] | ["flexSwitches", ..] => {
            "It must match the hardware, and it counts for every model."
        }
        ["serialPort", _, "mode" | "power"] => {
            "It must match what is connected to the port, and the AUX ports take no more than 3.3 V. \
             Switch the radio off and on afterwards."
        }
        [key] => {
            let page = Page::ALL
                .into_iter()
                .find(|page| page.setting().key == *key);
            page.filter(|page| page.stops_when_hidden())?;
            "Hiding this page also turns off what is on it, in every model that leaves it to the \
             radio."
        }
        _ => return None,
    })
}

/// The pages that a key or a favourite can open.
const PAGES: [(&str, &str); 38] = [
    ("MANAGE_MODELS", "Manage Models"),
    ("MODEL_SETUP", "Model Setup - Model Settings"),
    ("MODEL_FLIGHTMODES", "Model Setup - Flight Modes"),
    ("MODEL_INPUTS", "Model Setup - Inputs"),
    ("MODEL_MIXES", "Model Setup - Mixes"),
    ("MODEL_OUTPUTS", "Model Setup - Outputs"),
    ("MODEL_CURVES", "Model Setup - Curves"),
    ("MODEL_GVARS", "Model Setup - Global Variables"),
    ("MODEL_LS", "Model Setup - Logical Switches"),
    ("MODEL_SF", "Model Setup - Special Functions"),
    ("MODEL_SCRIPTS", "Model Setup - Mixer Scripts"),
    ("MODEL_TELEMETRY", "Model Setup - Telemetry"),
    ("MODEL_NOTES", "Model Setup - Model Notes"),
    ("RADIO_SETUP", "Radio Setup - Radio Settings"),
    ("RADIO_GF", "Radio Setup - Global Functions"),
    ("RADIO_TRAINER", "Radio Setup - Trainer"),
    ("RADIO_HARDWARE", "Radio Setup - Hardware"),
    ("RADIO_VERSION", "Radio Setup - About"),
    ("UI_THEMES", "UI Setup - Themes"),
    ("UI_SETUP", "UI Setup - Top Bar"),
    ("UI_SCREEN1", "UI Setup - Screen 1"),
    ("UI_SCREEN2", "UI Setup - Screen 2"),
    ("UI_SCREEN3", "UI Setup - Screen 3"),
    ("UI_SCREEN4", "UI Setup - Screen 4"),
    ("UI_SCREEN5", "UI Setup - Screen 5"),
    ("UI_SCREEN6", "UI Setup - Screen 6"),
    ("UI_SCREEN7", "UI Setup - Screen 7"),
    ("UI_SCREEN8", "UI Setup - Screen 8"),
    ("UI_SCREEN9", "UI Setup - Screen 9"),
    ("UI_SCREEN10", "UI Setup - Screen 10"),
    ("UI_ADD_PG", "UI Setup - Add Screen"),
    ("TOOLS_APPS", "Tools - Apps"),
    ("TOOLS_STORAGE", "Tools - Storage"),
    ("TOOLS_RESET", "Tools - Flight Reset"),
    ("TOOLS_CHAN_MON", "Tools - Channel Monitor"),
    ("TOOLS_LS_MON", "Tools - Logical Switch Monitor"),
    ("TOOLS_STATS", "Tools - Statistics"),
    ("TOOLS_DEBUG", "Tools - Debug"),
];
/// What the key shortcuts open in a new radio, and again after one was taken away.
const USUAL_PAGES: [&str; 6] = [
    "MODEL_SETUP",
    "OPEN_QUICK_MENU",
    "UI_SCREEN1",
    "MANAGE_MODELS",
    "TOOLS_APPS",
    "TOOLS_CHAN_MON",
];
/// What a favourite has that opens nothing. The file then has no entry for it.
pub(crate) const NO_PAGE: &str = "NONE";

/// The lists where no two entries can have the same, and the setting that says
/// what they have.
pub(crate) const NO_TWO_ALIKE: [(&str, &str); 4] = [
    ("serialPort", "mode"),
    ("keyShortcuts", "shortcut"),
    ("qmFavorites", "shortcut"),
    ("flexSwitches", "channel"),
];

/// What each entry of such a list has, without those that are off.
pub(crate) fn in_use(file: &File, list: &str) -> Vec<(String, String)> {
    let setting = NO_TWO_ALIKE.iter().find(|(other, _)| *other == list);
    let Some((_, key)) = setting else {
        return Vec::new();
    };
    let entries: Vec<_> = match list {
        // The radio counts those of keys that it doesn't have too.
        "keyShortcuts" => (0..USUAL_PAGES.len()).map(|n| n.to_string()).collect(),
        _ => entries(file.radio, &[list]),
    };
    let used = entries.into_iter().map(|entry| {
        let path = [list, &entry, key];
        let value = usual_form(file, &path, &text_or_usual(file, path));
        (entry, value)
    });
    used.filter(|(_, value)| value != NO_PAGE).collect()
}

/// What the other entries of such a list have.
fn taken(file: &File, path: &[&str]) -> Vec<String> {
    let used = in_use(file, path[0]).into_iter();
    used.filter(|(entry, _)| entry != path[1])
        .map(|(_, value)| value)
        .collect()
}

fn text_or_usual(file: &File, path: [&str; 3]) -> String {
    let text = file.text(&path);
    text.unwrap_or_else(|| usual(file, path[0], path[1], path[2]))
}

fn pages(file: &File, path: &[&str]) -> Vec<RadioChoice> {
    let is_key = path[0] == "keyShortcuts";
    let own = text_or_usual(file, [path[0], path[1], path[2]]);
    // The radio leaves out what another key or favourite already opens.
    let mut taken = taken(file, path);
    taken.retain(|page| *page != own);
    let mut pages = Vec::new();
    // A key without a page gets its usual one back when the radio starts.
    pages.push(match is_key {
        true => choice("OPEN_QUICK_MENU", "Open Quick Menu"),
        false => choice(NO_PAGE, "None"),
    });
    for (code, label) in PAGES {
        let label = match code {
            "UI_SCREEN1" if is_key => "UI Setup - Current Screen".to_owned(),
            _ if is_key && (code.starts_with("UI_SCREEN") || code == "UI_ADD_PG") => continue,
            _ if file.radio.is_for_cars() => label.replace("Flight", "Drive"),
            _ => label.to_owned(),
        };
        let code = code.to_owned();
        pages.push(RadioChoice { code, label });
    }
    pages.retain(|page| !taken.contains(&page.code));
    pages
}

const POSITIONS: [(SwitchType, &str); 4] = [
    (SwitchType::None, "None"),
    (SwitchType::Toggle, "Toggle"),
    (SwitchType::TwoPositions, "2POS"),
    (SwitchType::ThreePositions, "3POS"),
];

fn switch_types(file: &File, path: &[&str]) -> Vec<RadioChoice> {
    let has_three = match Source::parse(path[1]).kind {
        SourceKind::Switch(letter) => file.radio.has_three_positions(letter),
        // What is wired to a knob's place can be anything.
        SourceKind::FlexSwitch(_) => true,
        _ => false,
    };
    let types = (POSITIONS.iter())
        .filter(|(kind, _)| *kind != SwitchType::ThreePositions || has_three)
        .map(|(kind, label)| choice(kind.code(), label));
    types.collect()
}

fn knob_types(file: &File, _: &[&str]) -> Vec<RadioChoice> {
    let types = [
        (KnobType::None, "None"),
        (KnobType::Knob, "Pot"),
        (KnobType::KnobWithCentre, "Pot with detent"),
        (KnobType::Slider, "Slider"),
        (KnobType::SixPositions, "Multipos Switch"),
        (KnobType::JoystickAcross, "Axis X"),
        (KnobType::JoystickUp, "Axis Y"),
        (KnobType::Switch, "Switch"),
    ];
    let types = types.into_iter();
    types
        .filter(|(kind, _)| *kind != KnobType::Switch || file.radio.flex_switches > 0)
        .map(|(kind, label)| choice(kind.code(), label))
        .collect()
}

/// The knobs and sliders that are set up as a switch and don't work another
/// one.
fn flex_channels(file: &File, path: &[&str]) -> Vec<RadioChoice> {
    let own = file.text(path);
    let mut taken = taken(file, path);
    taken.retain(|knob| Some(knob) != own.as_ref());
    let mut knobs = vec![choice(NO_PAGE, "None")];
    for place in file.radio.knobs {
        let code = place.knob.code();
        let is_switch = file.text(&["potsConfig", code, "type"]).as_deref() == Some("switch");
        if is_switch && !taken.iter().any(|knob| knob == code) {
            let source = Source::from(SourceKind::Knob(place.knob));
            knobs.push(choice(code, &file.names.label(&source)));
        }
    }
    knobs
}

/// What the radio makes of a serial port that is off or isn't in the file.
pub(crate) fn unused_port(file: &File, port: &str) -> &'static str {
    let module = file.get("internalModule");
    let module = module.and_then(|name| ModuleType::parse(&name));
    match port {
        "VCP" if module == Some(ModuleType::Crossfire) => "CLI",
        _ if file.radio.port_is_fixed(port) => "GPS",
        _ => "NONE",
    }
}

const PORT_MODES: [(&str, &str); 10] = [
    ("NONE", "OFF"),
    ("TELEMETRY_MIRROR", "Telem Mirror"),
    ("TELEMETRY_IN", "Telemetry In"),
    // The names in the file are the other way round. A normal receiver sends
    // an inverted signal, and only the second one turns it back.
    ("SBUS_TRAINER", "SBUS Trainer Inv. (already turned round)"),
    ("SBUS_TRAINER_INV", "SBUS Trainer (normal receiver)"),
    ("LUA", "LUA"),
    ("GPS", "GPS"),
    ("EXT_MODULE", "External module"),
    ("CLI", "CLI"),
    // Only named if the file has it: the simulated radios don't offer it.
    ("SPACEMOUSE", "SpaceMouse"),
];

/// The name of what a serial port does.
pub(crate) fn port_mode(code: &str) -> &str {
    let mut modes = PORT_MODES.into_iter();
    let mode = modes.find(|(other, _)| *other == code);
    mode.map_or(code, |(_, label)| label)
}

/// What a serial port can do, without what another port already does.
fn port_modes(file: &File, path: &[&str]) -> Vec<RadioChoice> {
    let port = path[1];
    let own = file.text(path).unwrap_or_else(|| "NONE".to_owned());
    let own = usual_form(file, path, &own);
    let taken = taken(file, path);
    let modes = PORT_MODES.into_iter().filter(|(mode, _)| {
        let is_free = match *mode {
            "NONE" => unused_port(file, port) == "NONE",
            _ => !taken.iter().any(|other| other == mode),
        };
        own == *mode || (is_free && file.radio.offers_port_mode(port, mode))
    });
    modes.map(|(code, label)| choice(code, label)).collect()
}

/// The entries that the radio itself has in a list, by their names in the file.
/// `None` for anything else than such a list.
fn known_entries(radio: &RadioType, list: &[&str]) -> Option<Vec<String>> {
    let numbers = |count: usize| (0..count).map(|number| number.to_string()).collect();
    let flex = (1..=radio.flex_switches).map(|number| format!("FL{number}"));
    Some(match list {
        ["switchConfig"] => {
            let switches = SwitchLetter::ALL.into_iter();
            let switches = switches.filter(|letter| radio.has_switch(*letter));
            let switches = switches.map(|letter| letter.to_string());
            let buttons = (1..=radio.buttons).map(|number| format!("SW{number}"));
            switches.chain(flex).chain(buttons).collect()
        }
        ["flexSwitches"] => flex.collect(),
        ["potsConfig"] => {
            let knobs = radio.knobs.iter();
            knobs.map(|place| place.knob.code().to_owned()).collect()
        }
        ["serialPort"] => (radio.serial_ports().iter())
            .map(|port| (*port).to_owned())
            .collect(),
        ["keyShortcuts"] => (radio.shortcuts().iter())
            .map(|(number, _)| (*number).to_owned())
            .collect(),
        ["qmFavorites"] if radio.has_colour_screen => numbers(FAVOURITES),
        ["qmFavorites"] => Vec::new(),
        ["sticksConfig"] | ["trainer", "mix"] => numbers(radio.sticks.len()),
        _ => return None,
    })
}

fn entries(radio: &RadioType, list: &[&str]) -> Vec<String> {
    known_entries(radio, list).unwrap_or_default()
}

/// The settings of an entry in a list, in the order of the file.
pub(crate) fn settings_of(list: &str) -> Vec<Entry> {
    const INVERT: Entry = ("inv", "Invert", OnOff);
    const NAME: Entry = ("name", "Name", Name(CONTROL_NAME_BYTES));
    match list {
        "switchConfig" => {
            let starts = &[
                ("START_OFF", "↑"),
                ("START_ON", "↓"),
                (BUTTON_START, "Last"),
            ];
            vec![
                NAME,
                ("type", "Type", Listed(switch_types)),
                ("start", "Startup", Named(starts)),
                (COLOURS[0], "On colour", Colour),
                (COLOURS[1], "Off colour", Colour),
                ("onColorLuaOverride", "Allow Lua override (on)", OnOffWord),
                ("offColorLuaOverride", "Allow Lua override (off)", OnOffWord),
            ]
        }
        "flexSwitches" => vec![("channel", "Worked by", Listed(flex_channels))],
        "potsConfig" => vec![("type", "Type", Listed(knob_types)), INVERT, NAME],
        "sticksConfig" => vec![INVERT, NAME],
        "serialPort" => vec![
            ("mode", "Mode", Listed(port_modes)),
            ("power", "Port power", OnOff),
        ],
        "keyShortcuts" | "qmFavorites" => vec![("shortcut", "Opens", Listed(pages))],
        "trainer" => {
            let channels = &[("0", "CH1"), ("1", "CH2"), ("2", "CH3"), ("3", "CH4")];
            let modes = &[("OFF", "Off"), ("ADD", "Add"), ("REPL", "Replace")];
            vec![
                ("srcChn", "Trainer channel", Named(channels)),
                ("mode", "Mode", Named(modes)),
                (
                    "studWeight",
                    "Weight",
                    Number(|_| Scale::plain(-125, 125, RadioUnit::Percent)),
                ),
            ]
        }
        _ => Vec::new(),
    }
}

/// What a setting of an entry is if the file doesn't have it.
pub(crate) fn usual(file: &File, list: &str, entry: &str, setting: &str) -> String {
    let radio = file.radio;
    let text = match (list, setting) {
        ("switchConfig", "type") => match Source::parse(entry).kind {
            SourceKind::Switch(letter) => {
                let kind = radio.switches.get(letter as usize);
                kind.map_or("NONE", |kind| kind.code())
            }
            SourceKind::Button(_) => "2POS",
            _ => "NONE",
        },
        ("switchConfig", "start") => BUTTON_START,
        ("switchConfig", "onColor") => "255,255,255",
        ("switchConfig", "offColor") => "0,0,0",
        ("switchConfig", "onColorLuaOverride" | "offColorLuaOverride") => "OFF",
        // The radio leaves out a knob that is turned off, and has none without the
        // whole list.
        ("potsConfig", "type") => "NONE",
        ("serialPort", "mode") => unused_port(file, entry),
        ("flexSwitches", "channel") => "NONE",
        ("qmFavorites", "shortcut") => NO_PAGE,
        ("keyShortcuts", "shortcut") => {
            let page = entry
                .parse()
                .ok()
                .and_then(|key: usize| USUAL_PAGES.get(key));
            page.copied().unwrap_or_default()
        }
        // The radio leaves out an entry that has only these.
        ("trainer", "srcChn" | "studWeight") => "0",
        ("trainer", "mode") => "OFF",
        ("serialPort", "power") | ("potsConfig" | "sticksConfig", "inv") => "0",
        _ => "",
    };
    text.to_owned()
}

/// The readable name of an entry in a list.
fn entry_label(radio: &RadioType, list: &[&str], entry: &str) -> Option<String> {
    let number = entry.parse::<usize>().ok();
    match list {
        ["calib" | "potsConfig"] => {
            if let SourceKind::Knob(knob) = Source::parse(entry).kind
                && let Some(place) = radio.knob(knob)
            {
                return Some(place.label.to_owned());
            }
            let label = match (list[0], entry) {
                ("calib", "LH") => "Left stick, across",
                ("calib", "LV") => "Left stick, up",
                ("calib", "RV") => "Right stick, up",
                ("calib", "RH") => "Right stick, across",
                ("calib", "ST") => "Steering",
                ("calib", "TH") => "Throttle",
                _ => return None,
            };
            Some(label.to_owned())
        }
        ["sticksConfig"] | ["trainer", "mix"] => {
            Some(radio.sticks.get(number?)?.label().to_owned())
        }
        ["trainer"] if entry == "mix" => Some("Controls".to_owned()),
        ["serialPort"] if entry == "VCP" => Some("USB-VCP".to_owned()),
        ["customFn"] => Some(format!("GF{}", number?.checked_add(1)?)),
        ["qmFavorites"] => Some(format!("#{}", number?.checked_add(1)?)),
        ["keyShortcuts"] => {
            let mut shortcuts = radio.shortcuts().iter();
            let label = shortcuts.find(|(number, _)| *number == entry);
            // The file has these for keys that the radio lacks too.
            Some(match label {
                Some((_, label)) => (*label).to_owned(),
                None => format!("{entry} (no such key)"),
            })
        }
        _ => None,
    }
}

/// The readable name of a setting that can't be edited.
fn plain_label(list: &str, key: &str) -> Option<&'static str> {
    Some(match (list, key) {
        ("calib", "mid") => "Middle",
        ("calib", "spanNeg") => "Range below the middle",
        ("calib", "spanPos") => "Range above the middle",
        ("customFn", "swtch") => "Switch",
        ("customFn", "func") => "Function",
        ("customFn", "def") => "Value",
        _ => return None,
    })
}

/// Which settings to give.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Which {
    /// Those in the file.
    InFile,
    /// Those that the radio's lists can have too.
    All,
}

struct Fields<'a> {
    file: &'a File<'a>,
    which: Which,
    /// Whether a list is written as this library expects.
    can_edit: &'a dyn Fn(&str) -> bool,
}

impl Fields<'_> {
    fn top(&self, key: &str, label: &str, kind: &Kind) -> Option<Setting> {
        let file = self.file;
        let node = find(file.nodes, key);
        if node.is_none() && (self.which == Which::InFile || entries(file.radio, &[key]).is_empty())
        {
            return None;
        }
        let raw = node.map_or_else(String::new, |node| node.text(file.lines));
        let is_single = node.is_some_and(|node| node.children.is_empty());
        let control = (self.can_edit)(key) && is_offered(file, key) && is_single;
        let control = control.then(|| kind.control(file, &[key], &raw)).flatten();
        let label = match (key, file.radio.screen_brightness()) {
            ("contrast", Screen::Oled(..)) => "Brightness",
            _ => label,
        };
        Some(Setting {
            key: key.to_owned(),
            label: label.to_owned(),
            value: kind.text(file, &[key], &raw),
            children: self.inside(&[key]),
            path: vec![key.to_owned()],
            caution: control.as_ref().and_then(|_| caution(file.radio, &[key])),
            control,
            is_on_radio: is_offered(file, key),
        })
    }

    /// The settings below the one at a path.
    fn inside(&self, path: &[&str]) -> Vec<Setting> {
        let in_file = self.file.at(path).map_or(&[][..], |node| &node.children);
        let mut keys: Vec<(String, Option<&Node>)> = (in_file.iter().enumerate())
            .map(|(index, node)| {
                let key = node.key.clone();
                (key.unwrap_or_else(|| index.to_string()), Some(node))
            })
            .collect();
        let own = match path {
            [
                list @ ("switchConfig" | "potsConfig" | "sticksConfig" | "flexSwitches"
                | "serialPort" | "keyShortcuts" | "qmFavorites"),
                entry,
            ]
            | [list @ "trainer", "mix", entry] => {
                let mut own = settings_of(list);
                let in_file = |key| in_file.iter().any(|node| node.key.as_deref() == Some(key));
                own.retain(|(key, ..)| {
                    in_file(key) || has_setting(self.file.radio, list, entry, key)
                });
                own
            }
            _ => Vec::new(),
        };
        if self.which == Which::All && (self.can_edit)(path[0]) {
            let radio = self.file.radio;
            let mut expected = entries(radio, path);
            // Its order is the radio's, and anything unknown comes last.
            if !expected.is_empty() {
                let place = |key: &String| {
                    let place = expected.iter().position(|other| other == key);
                    place.unwrap_or(expected.len())
                };
                keys.sort_by_key(|(key, _)| place(key));
            }
            expected.extend(own.iter().map(|(key, ..)| (*key).to_owned()));
            for (index, key) in expected.into_iter().enumerate() {
                if !keys.iter().any(|(other, _)| *other == key) {
                    keys.insert(index.min(keys.len()), (key, None));
                }
            }
            if !own.is_empty() {
                keys.sort_by_key(|(key, _)| {
                    let place = own.iter().position(|(own, ..)| own == key);
                    place.unwrap_or(own.len())
                });
            }
        }
        let known = known_entries(self.file.radio, path);
        let settings = keys.into_iter().map(|(key, node)| {
            let below: Vec<_> = path.iter().copied().chain([key.as_str()]).collect();
            let field = own.iter().find(|(own, ..)| *own == key);
            match field {
                Some((_, label, kind)) => self.leaf(&below, label, kind, node),
                None => Setting {
                    label: (entry_label(self.file.radio, path, &key))
                        .or_else(|| plain_label(path[0], &key).map(str::to_owned))
                        .unwrap_or_else(|| key.clone()),
                    value: node.map_or_else(String::new, |node| node.text(self.file.lines)),
                    children: match node.is_some_and(|node| node.key.is_none()) {
                        true => Vec::new(),
                        false => self.inside(&below),
                    },
                    path: below.iter().map(|key| (*key).to_owned()).collect(),
                    control: None,
                    caution: None,
                    is_on_radio: known.as_ref().is_none_or(|known| known.contains(&key)),
                    key,
                },
            }
        });
        settings.collect()
    }

    fn leaf(&self, path: &[&str], label: &str, kind: &Kind, node: Option<&Node>) -> Setting {
        let file = self.file;
        let [list, .., entry, key] = path else {
            unreachable!("a list has entries with settings");
        };
        let raw = match node {
            Some(_) if is_colour(path) => file.text(path).unwrap_or_default(),
            Some(node) => node.text(file.lines),
            None => usual(file, list, entry, key),
        };
        let is_on_radio = is_offered_inside(file, list, entry, key);
        let is_offered = (self.can_edit)(list)
            && is_on_radio
            // The radio leaves out a knob without a type, with its name.
            && (*list != "potsConfig" || *key == "type" || !is_none(file, list, entry))
            && match self.which {
                Which::InFile => true,
                Which::All => entries(file.radio, &path[..path.len() - 2])
                    .iter()
                    .any(|other| other == entry),
            };
        let control = is_offered.then(|| kind.control(file, path, &raw)).flatten();
        Setting {
            key: (*key).to_owned(),
            label: label.to_owned(),
            value: kind.text(file, path, &raw),
            children: Vec::new(),
            path: path.iter().map(|key| (*key).to_owned()).collect(),
            caution: control.as_ref().and_then(|_| caution(file.radio, path)),
            control,
            is_on_radio,
        }
    }
}

/// The settings in the groups and order of the radio's menus.
pub(crate) fn groups(
    file: &File,
    which: Which,
    can_edit: &dyn Fn(&str) -> bool,
) -> Vec<SettingGroup> {
    let fields = Fields {
        file,
        which,
        can_edit,
    };
    let mut used = vec!["checksum", "timezoneMinutes"];
    let mut groups: Vec<SettingGroup> = Vec::new();
    for (page, title, contents) in GROUPS {
        let settings = match contents {
            Settings(entries) => {
                used.extend(entries.iter().map(|(key, ..)| *key));
                let found =
                    (entries.iter()).filter_map(|(key, label, kind)| fields.top(key, label, kind));
                found.collect()
            }
            Inside(path, belongs) => {
                used.push(path[0]);
                let mut settings = fields.inside(path);
                settings.retain(|setting| belongs(&setting.key));
                settings
            }
        };
        match groups.last_mut() {
            Some(last) if last.title == *title && last.page == *page => {
                last.settings.extend(settings);
            }
            _ => groups.push(SettingGroup {
                page,
                title,
                settings,
            }),
        }
    }
    let mut other = Vec::new();
    for (index, node) in file.nodes.iter().enumerate() {
        let Some(key) = node.key.as_deref() else {
            continue;
        };
        let repeated = (file.nodes[index + 1..].iter()).any(|n| n.key.as_deref() == Some(key));
        if !used.contains(&key) && !repeated {
            other.extend(fields.top(key, key, &AS_WRITTEN));
        }
    }
    groups.push(SettingGroup {
        page: NOT_SHOWN,
        title: "Other settings",
        settings: other,
    });
    groups.retain(|group| !group.settings.is_empty());
    groups
}

/// What a setting holds, by its path.
pub(crate) fn kind_of(path: &[&str]) -> Option<Kind> {
    let find = |list: &str, key: &str| {
        let settings = settings_of(list).into_iter();
        settings
            .filter(|(own, ..)| *own == key)
            .map(|(.., kind)| kind)
            .next()
    };
    match path {
        [key] => GROUPS.iter().find_map(|(.., contents)| match contents {
            Settings(entries) => {
                let (.., kind) = entries.iter().find(|(own, ..)| own == key)?;
                Some(*kind)
            }
            Inside(..) => None,
        }),
        ["trainer", "mix", _, key] => find("trainer", key),
        [list, _, key] => find(list, key),
        _ => None,
    }
}
