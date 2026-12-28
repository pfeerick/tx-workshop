// SPDX-License-Identifier: GPL-3.0-or-later

//! The radio's own settings as readable text. [`RadioFile`](crate::RadioFile)
//! changes them.

use std::fmt;
use std::sync::Arc;

use crate::labels::LabelLanguage;
use crate::model_list::LabelMatch;
use crate::names::{Source, SourceKind, SourceNames};
use crate::on_card::OnCard;
use crate::page::Page;
use crate::radio_control::RadioControl;
use crate::radio_fields::{File, NOT_SHOWN, VOICES, Which, groups};
use crate::radios::{Hardware, OtherSettings, RadioType, T15};
use crate::script_file::ScriptFile;
use crate::special_function::{Action, Sound};
use crate::text::{Line, Node, encode, find, in_each, join_lines, parse, split_lines};
use crate::theme::theme_in_use;
use crate::tone::{SoundSettings, Tone};

/// Settings that can identify a person.
const PRIVATE: [&str; 2] = ["ownerRegistrationID", "bluetoothName"];

/// Radios without colour have this instead of `currModelFilename`.
pub(crate) const MODEL_NUMBER: &str = "currModel";

/// The file with this number on a radio without colour.
pub(crate) fn numbered_model(number: u8) -> String {
    format!("model{number:02}.yml")
}

/// Whether a radio that selects its model by the file's name can select this one.
/// It ignores files with another name, and those with more digits than it can
/// store.
pub(crate) fn is_model_name(file: &str) -> bool {
    let file = file.to_ascii_lowercase();
    let number = file
        .strip_prefix("model")
        .and_then(|n| n.strip_suffix(".yml"));
    number.is_some_and(|n| (1..=8).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// How many models such a radio can have.
pub(crate) const NUMBERED_MODELS: u8 = 60;

/// The number that such a radio has for a file, if it can select it.
pub(crate) fn number_of_model(file: &str) -> Option<u8> {
    let mut numbers = 0..NUMBERED_MODELS;
    numbers.find(|number| numbered_model(*number).eq_ignore_ascii_case(file))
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
    /// The names in the file down to this one.
    pub path: Vec<String>,
    /// How to change it. `None` if that isn't possible, or if the settings don't
    /// come from a [`RadioFile`](crate::RadioFile).
    pub control: Option<RadioControl>,
    /// What to tell a person before they change it.
    pub caution: Option<&'static str>,
    /// Whether this type of radio has the setting in its menus. Many files have
    /// others, which the radio ignores.
    pub(crate) is_on_radio: bool,
}

impl Setting {
    /// Whether the value can identify a person. Keep it out of logs.
    pub fn is_private(&self) -> bool {
        is_private(&self.path)
    }
}

pub(crate) fn is_private(path: &[String]) -> bool {
    path.first()
        .is_some_and(|key| PRIVATE.contains(&key.as_str()))
}

/// Leaves out values that can identify a person.
impl fmt::Debug for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("Setting");
        debug.field("key", &self.key);
        if self.is_private() {
            return debug.finish_non_exhaustive();
        }
        debug
            .field("value", &self.value)
            .field("control", &self.control)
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

/// Leaves out what the radio doesn't show, as far as that is known.
fn shown(groups: &[SettingGroup], knows_radio: bool) -> Vec<SettingGroup> {
    fn prune(settings: &mut Vec<Setting>) {
        settings.retain_mut(|setting| {
            let had_some = !setting.children.is_empty();
            prune(&mut setting.children);
            setting.is_on_radio && !(had_some && setting.children.is_empty())
        });
    }
    let mut groups = groups.to_vec();
    groups.retain(|group| group.page != NOT_SHOWN);
    if knows_radio {
        for group in &mut groups {
            prune(&mut group.settings);
        }
    }
    groups.retain(|group| !group.settings.is_empty());
    groups
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioSettings {
    groups: Vec<SettingGroup>,
    shown: Vec<SettingGroup>,
    selected_model: Option<String>,
    selected_theme: String,
    numbers_models: bool,
    board: Option<String>,
    version: Option<String>,
    voice_language: Option<String>,
    sound: SoundSettings,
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
        RadioSettings::read(&split_lines(bytes), None, Which::InFile, &|_| false)
    }

    /// `can_edit` says whether a setting at the top of the file, with those
    /// inside it, can be changed.
    pub(crate) fn read(
        lines: &[Line],
        card: Option<&OnCard>,
        which: Which,
        can_edit: &dyn Fn(&str) -> bool,
    ) -> RadioSettings {
        let nodes = parse(lines);
        let board = find(&nodes, "board").map(|node| node.text(lines));
        let radio = board.as_deref().and_then(RadioType::for_board);
        let is_known = board.is_none() || radio.is_some();
        // Closer than nothing for a radio that the app doesn't know.
        let radio = radio.unwrap_or(&T15);
        let names = given_names(radio, lines, &nodes);
        let file = File {
            radio,
            lines,
            nodes: &nodes,
            names: &names,
            card,
        };
        let set = |list: &str, control: &str, setting: &str| {
            in_each(lines, &nodes, list, setting)
                .find_map(|(name, value)| (name == control).then_some(value))
        };
        let text = |key: &str| file.get(key).filter(|value| !value.is_empty());
        let has_port_for =
            |purpose| in_each(lines, &nodes, "serialPort", "mode").any(|(_, mode)| mode == purpose);
        let is_on = |key| text(key).as_deref() == Some("1");
        let groups = groups(&file, which, can_edit);
        let numbers_models = goes_by_number(&nodes, lines);
        RadioSettings {
            shown: shown(&groups, is_known),
            groups,
            selected_model: match numbers_models {
                // Without a number, the radio takes its first model.
                true => {
                    (text(MODEL_NUMBER).as_deref().unwrap_or("0").parse().ok()).map(numbered_model)
                }
                false => text("currModelFilename"),
            },
            selected_theme: theme_in_use(&text("selectedTheme").unwrap_or_default()).to_owned(),
            numbers_models,
            board: text("board"),
            version: text("semver"),
            voice_language: text("ttsLanguage"),
            sound: SoundSettings::read(text),
            stick_mode: text("stickMode")
                .and_then(|mode| mode.parse().ok())
                .filter(|mode| *mode < 4),
            hidden_pages: (Page::ALL.into_iter())
                .filter(|page| *page != Page::GlobalVariables || radio.can_hide_variables())
                .filter(|page| is_on(page.setting().key))
                .collect(),
            label_match: LabelMatch {
                only_one: is_on("labelSingleSelect"),
                any: is_on("labelMultiMode"),
                favorites_optional: is_on("favMultiMode"),
                language: LabelLanguage::of(&text("uiLanguage").unwrap_or_default()),
            },
            channel_order: text("templateSetup").and_then(|order| order.parse().ok()),
            hardware: Hardware::new(
                radio,
                set,
                OtherSettings {
                    has_key_lock: is_on("keyLockEnabled"),
                    internal_module: text("internalModule"),
                    has_module_on_aux_port: has_port_for("EXT_MODULE"),
                    has_trainer_on_aux_port: has_port_for("SBUS_TRAINER")
                        || has_port_for("SBUS_TRAINER_INV"),
                    antenna_mode: text("antennaMode"),
                    bluetooth_mode: text("bluetoothMode"),
                },
            ),
            names,
        }
    }

    pub(crate) fn set_script_files(&mut self, files: Option<Vec<ScriptFile>>) {
        let files: Option<Arc<[ScriptFile]>> = files.map(Arc::from);
        self.names.script_files = files.clone();
        self.hardware.script_files = files;
    }

    /// The settings in the file, in the groups and order of the radio's menus.
    /// From a [`RadioFile`](crate::RadioFile), also those that can be added.
    pub fn groups(&self) -> &[SettingGroup] {
        &self.groups
    }

    /// The same without those that the radio has no place for in its menus. They
    /// stay in the file as they are.
    pub fn shown_groups(&self) -> &[SettingGroup] {
        &self.shown
    }

    /// The ID that the radio gives to models which have none of their own, for FrSky
    /// ACCESS receivers. `None` if it isn't in the file yet, or if this radio
    /// doesn't have one.
    pub fn owner_id(&self) -> Option<String> {
        let id = self.setting(&["ownerRegistrationID"])?;
        (id.is_on_radio && !id.value.is_empty()).then(|| id.value.clone())
    }

    /// The setting with this [`path`](Setting::path), if there is one.
    pub fn setting(&self, path: &[impl AsRef<str>]) -> Option<&Setting> {
        fn find<'a>(settings: &'a [Setting], path: &[&str]) -> Option<&'a Setting> {
            settings.iter().find_map(|setting| {
                let mut both = setting.path.iter().zip(path);
                let is_on_the_way =
                    setting.path.len() <= path.len() && both.all(|(own, key)| own == key);
                if !is_on_the_way {
                    return None;
                }
                match setting.path.len() == path.len() {
                    true => Some(setting),
                    false => find(&setting.children, path),
                }
            })
        }
        let path: Vec<_> = path.iter().map(AsRef::as_ref).collect();
        self.groups
            .iter()
            .find_map(|group| find(&group.settings, &path))
    }

    /// The selected model's file name, such as `model1.yml`.
    pub fn selected_model(&self) -> Option<&str> {
        self.selected_model.as_deref()
    }

    /// The name of the theme that the radio looks for on its card. It uses its own
    /// one if the card doesn't have that.
    pub fn selected_theme(&self) -> &str {
        &self.selected_theme
    }

    /// Whether the radio knows its models by a number from 0 to 59, which is
    /// that of the file. The first is `model00.yml`.
    pub fn numbers_models(&self) -> bool {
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

    /// The folder in `SOUNDS` with the voice that the radio speaks with, which also
    /// has the person's own tracks.
    pub fn voice_folder(&self) -> &'static str {
        let language = self.voice_language().unwrap_or("en");
        let mut known = VOICES.iter();
        let known = known.find(|(code, _)| *code == language);
        known.map_or("en", |(code, _)| code)
    }

    /// The tones of one of the radio's own sounds, with the pitch and length that
    /// the settings give them.
    pub fn tones(&self, sound: Sound) -> Vec<Tone> {
        sound.tones().map(|tone| self.sound.apply(tone)).collect()
    }

    /// Whether a radio with these settings plays nothing for this action,
    /// because its sounds are turned off.
    pub fn silences(&self, action: &Action) -> bool {
        self.sound.silences(action)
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

/// The names that a person gave the switches, buttons, knobs and sticks.
pub(crate) fn given_names(
    radio: &'static RadioType,
    lines: &[Line],
    nodes: &[Node],
) -> SourceNames {
    let switches = in_each(lines, nodes, "switchConfig", "name");
    let knobs = in_each(lines, nodes, "potsConfig", "name");
    let sticks = in_each(lines, nodes, "sticksConfig", "name");
    let sticks = sticks.filter_map(|(number, name)| {
        let stick = radio.sticks.get(number.parse::<usize>().ok()?)?;
        Some((SourceKind::Stick(*stick), name))
    });
    let others = switches.chain(knobs);
    let others = others.map(|(source, name)| (Source::parse(&source).kind, name));
    SourceNames::new(radio, others.chain(sticks))
}

/// What the sticks can control, in the order of the file's numbers.
pub const STICK_MODES: [&str; 4] = [
    "Mode 1 (left stick: rudder and elevator)",
    "Mode 2 (left stick: rudder and throttle)",
    "Mode 3 (left stick: aileron and elevator)",
    "Mode 4 (left stick: aileron and throttle)",
];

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

/// Whether the file selects a model by its number. Radios with colour go by the
/// name of the model's file, and others by the number. Each ignores the other
/// setting if a file has it, even without its own.
pub(crate) fn goes_by_number(nodes: &[Node], lines: &[Line]) -> bool {
    let has = |key| find(nodes, key).is_some();
    let board = find(nodes, "board").map(|node| node.text(lines));
    match board.as_deref().and_then(RadioType::for_board) {
        Some(radio) => !radio.has_colour_screen,
        // For a radio that the app doesn't know, only the settings can tell.
        None => has(MODEL_NUMBER) && !has("currModelFilename"),
    }
}

/// The contents of a `radio.yml` with another model selected. Leaves out its
/// `checksum`, which would no longer match. `None` if the radio can't select
/// this file, because it numbers its models and this has no such name.
pub(crate) fn with_selected_model(bytes: &[u8], file: &str) -> Option<Vec<u8>> {
    let lines = split_lines(bytes);
    let nodes = parse(&lines);
    if goes_by_number(&nodes, &lines) {
        let number = number_of_model(file)?;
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

/// A setting at the top of a file. Empty if it isn't there.
pub(crate) fn top_setting(bytes: &[u8], key: &str) -> Vec<u8> {
    let lines = split_lines(bytes);
    let nodes = parse(&lines);
    find(&nodes, key).map_or_else(Vec::new, |node| node.bytes(&lines))
}

/// The contents with other settings, whose values are as in a file.
pub(crate) fn with_lines(bytes: &[u8], settings: &[(&str, Vec<u8>)]) -> Vec<u8> {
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
    let is_checksum = |node: &&Node| node.key.as_deref() == Some("checksum");
    for checksum in nodes.iter().rev().filter(is_checksum) {
        lines.remove(checksum.line);
    }
    join_lines(lines.iter(), ending)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_names_can_not_be_selected() {
        for name in ["model1.yml", "MODEL2.YML", "Model12345678.yml"] {
            assert!(is_model_name(name), "{name}");
        }
        for name in [
            "model.yml",
            "model123456789.yml",
            "model1.txt",
            "model1a.yml",
            "my1.yml",
        ] {
            assert!(!is_model_name(name), "{name}");
        }
    }

    #[test]
    fn some_radios_number_the_selected_model() {
        let bytes = b"checksum: 1\nchecksum: 2\nboard: gx12\ncurrModel: 3\ninvertLCD: 0\n";
        let settings = RadioSettings::from_bytes(bytes);
        assert_eq!(settings.selected_model(), Some("model03.yml"));
        let changed = with_selected_model(bytes, "model12.yml").unwrap();
        assert_eq!(changed, b"board: gx12\ncurrModel: 12\ninvertLCD: 0\n");
        let capitals = with_selected_model(bytes, "Model12.YML");
        assert_eq!(capitals.unwrap(), changed);
        // It has no way to select these.
        for other in ["model3.yml", "model60.yml", "model256.yml", "other.yml"] {
            assert_eq!(with_selected_model(bytes, other), None);
        }
        // A file saved by Companion 2.10 had both, for different models.
        let both = b"board: gx12\ncurrModel: 3\ncurrModelFilename: model04.yml\n";
        let settings = RadioSettings::from_bytes(both);
        assert_eq!(settings.selected_model(), Some("model03.yml"));
        assert!(settings.numbers_models());
        let changed = with_selected_model(both, "model05.yml").unwrap();
        let settings = RadioSettings::from_bytes(&changed);
        assert_eq!(settings.selected_model(), Some("model05.yml"));

        assert_eq!(settings.voice_language(), None);
        let german = RadioSettings::from_bytes(b"ttsLanguage: \"de\"\n");
        assert_eq!(german.voice_language(), Some("de"));
        let by_name = with_selected_model(b"board: t15\n", "model3.yml").unwrap();
        assert_eq!(by_name, b"board: t15\ncurrModelFilename: \"model3.yml\"\n");
    }

    /// As the simulated GX12, Pocket, T15 and NV14 do (2026-12-28).
    #[test]
    fn the_screen_decides_how_a_model_is_selected() {
        let select = |board: &str, settings: &str| {
            let text = format!("{board}{settings}");
            let selected = RadioSettings::from_bytes(text.as_bytes());
            let changed = with_selected_model(text.as_bytes(), "model02.yml").unwrap();
            let changed = String::from_utf8(changed).unwrap();
            let rest = changed.strip_prefix(board).unwrap().to_owned();
            (selected.selected_model().map(str::to_owned), rest)
        };
        let both = "currModel: 9\ncurrModelFilename: \"model4.yml\"\n";
        let (by_number, by_name) = (
            "currModel: 2\ncurrModelFilename: \"model4.yml\"\n",
            "currModel: 9\ncurrModelFilename: \"model02.yml\"\n",
        );
        for (board, settings, selected, changed) in [
            ("board: pocket\n", both, Some("model09.yml"), by_number),
            ("board: x9d+2019\n", both, Some("model09.yml"), by_number),
            ("board: nv14\n", both, Some("model4.yml"), by_name),
            ("board: t15\n", both, Some("model4.yml"), by_name),
            // Not known, so the name is the best guess.
            ("board: other\n", both, Some("model4.yml"), by_name),
            (
                "board: other\n",
                "currModel: 9\n",
                Some("model09.yml"),
                "currModel: 2\n",
            ),
            (
                "board: gx12\n",
                "currModelFilename: \"model4.yml\"\n",
                Some("model00.yml"),
                "currModelFilename: \"model4.yml\"\ncurrModel: 2\n",
            ),
            (
                "board: t15\n",
                "currModel: 9\n",
                None,
                "currModel: 9\ncurrModelFilename: \"model02.yml\"\n",
            ),
        ] {
            let expected = (selected.map(str::to_owned), changed.to_owned());
            assert_eq!(select(board, settings), expected, "{board}{settings}");
        }
    }
}
