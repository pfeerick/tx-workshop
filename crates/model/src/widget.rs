// SPDX-License-Identifier: GPL-3.0-or-later

//! What can be in a place of a main screen or of the top bar.

use std::fs;
use std::path::Path;

use crate::amount::source_after_saving;
use crate::colour::Colour;
use crate::error::Error;
use crate::item::check_name;
use crate::lua_text::{Table, Value, returned_value, script_text};
use crate::names::{Source, SourceKind, SwitchLetter};
use crate::radios::RadioType;
use crate::section::{Reader, Section};
use crate::timer::TIMERS;

/// The most settings of a widget. The radio ignores any that come after them.
const MOST_OPTIONS: usize = 50;
/// The longest text in a widget's setting.
pub const MAX_WIDGET_TEXT_BYTES: usize = 255;

const TEXT_SIZES: [&str; 8] = ["STD", "BOLD", "XXS", "XS", "L", "XL", "XXL", "LXL"];
const ALIGNMENTS: [&str; 3] = ["Left", "Centre", "Right"];

/// A widget in a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Widget {
    /// The name in the file. [`WidgetTypes::find`] gives what else is known
    /// about it.
    pub name: String,
    /// Its settings as far as the file has them, in order.
    /// [`WidgetTypes::settings`] has all of them with their names.
    pub values: Vec<Option<WidgetValue>>,
}

/// What a setting of a widget is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetValue {
    Number(i32),
    /// A number from 0. For most settings it stands for something: see
    /// [`WidgetSettingKind::choices`].
    Count(u32),
    OnOff(bool),
    Text(String),
    Source(Source),
    Colour(Colour),
    /// Something that this library can't read.
    Unknown,
}

/// What a setting of a widget is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetSettingKind {
    /// A [`WidgetValue::Number`]. What it is at first can be outside the limits.
    Number {
        lowest: i32,
        highest: i32,
    },
    /// A [`WidgetValue::Count`].
    Slider {
        lowest: u32,
        highest: u32,
    },
    OnOff,
    Text,
    /// A [`WidgetValue::Text`] with the name of a file in this folder of the
    /// card.
    File {
        folder: String,
    },
    /// Any source that the radio has. It can't be inverted.
    Source,
    Colour,
    /// This and the next ones are a [`WidgetValue::Count`].
    TextSize,
    Alignment,
    Timer,
    /// One of these texts, which count from 1.
    Choice(Vec<String>),
    /// The radio's own number of a switch, which differs from radio to radio.
    /// Leave it as it is, and let the person change it on the simulated radio.
    Switch,
}

/// A setting that a type of widget has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidgetSetting {
    pub name: String,
    pub kind: WidgetSettingKind,
    /// What it is until someone changes it. `None` if only running the script
    /// would tell. [`WidgetEdit::Choose`] then makes it 0 or empty.
    pub usual: Option<WidgetValue>,
}

/// A type of widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidgetType {
    /// The name in the model file.
    pub name: String,
    /// The name that the radio shows.
    pub title: String,
    /// `None` if only running the script would tell. A person can then still
    /// choose the widget on the simulated radio.
    pub settings: Option<Vec<WidgetSetting>>,
    /// The folder of its script in the card's `WIDGETS`. `None` for the ones
    /// that are part of the radio.
    pub folder: Option<String>,
}

/// The types of widget that a radio has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidgetTypes {
    pub(crate) radio: &'static RadioType,
    all: Vec<WidgetType>,
    unread: Vec<String>,
}

/// Changes what is in one place.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WidgetEdit {
    /// Puts a widget of the type with this name there, with its usual settings.
    /// This does nothing if it already is one.
    Choose(String),
    /// Changes one setting, counted from 0.
    Set(usize, WidgetValue),
    Remove,
}

impl WidgetSettingKind {
    /// What a [`WidgetValue::Count`] can be and what each stands for, for a list
    /// to choose from. Empty if it isn't such a setting.
    pub fn choices(&self) -> Vec<(u32, String)> {
        let count = |from: u32, names: &[&str]| {
            (from..)
                .zip(names.iter().map(|name| (*name).to_owned()))
                .collect()
        };
        match self {
            WidgetSettingKind::TextSize => count(0, &TEXT_SIZES),
            WidgetSettingKind::Alignment => count(0, &ALIGNMENTS),
            WidgetSettingKind::Timer => (0..TIMERS as u32)
                .map(|number| (number, format!("Timer {}", number + 1)))
                .collect(),
            WidgetSettingKind::Choice(names) => (1..).zip(names.iter().cloned()).collect(),
            _ => Vec::new(),
        }
    }

    /// What the radio makes of it if the file of a script doesn't have it.
    fn empty(&self) -> WidgetValue {
        match self {
            WidgetSettingKind::Number { .. } => WidgetValue::Number(0),
            WidgetSettingKind::OnOff => WidgetValue::OnOff(false),
            WidgetSettingKind::Text | WidgetSettingKind::File { .. } => {
                WidgetValue::Text(String::new())
            }
            WidgetSettingKind::Source => WidgetValue::Source(Source::NONE),
            WidgetSettingKind::Colour => WidgetValue::Colour(Colour::Own(0)),
            _ => WidgetValue::Count(0),
        }
    }

    fn check(&self, value: &WidgetValue) -> Result<(), Error> {
        let bad = |is_good: bool, error| match is_good {
            true => Ok(()),
            false => Err(Error::BadValue(error)),
        };
        if self.empty().file_type() != value.file_type() {
            return Err(Error::BadValue("this setting takes something else"));
        }
        match (self, value) {
            (WidgetSettingKind::Number { lowest, highest }, WidgetValue::Number(number)) => bad(
                (lowest..=highest).contains(&number),
                "the number is outside the widget's limits",
            ),
            (WidgetSettingKind::Slider { lowest, highest }, WidgetValue::Count(number)) => bad(
                (lowest..=highest).contains(&number),
                "the number is outside the widget's limits",
            ),
            (WidgetSettingKind::Switch, _) => Ok(()),
            (_, WidgetValue::Count(number)) => bad(
                self.choices().iter().any(|(choice, _)| choice == number),
                "the widget doesn't have this choice",
            ),
            (_, WidgetValue::Text(text)) => check_name(
                text,
                MAX_WIDGET_TEXT_BYTES,
                "a widget's text can have up to 255 unaccented letters, digits and symbols",
            ),
            (_, WidgetValue::Source(source)) => bad(
                source.is_writable() && !source.inverted,
                "not a source for a widget",
            ),
            _ => Ok(()),
        }
    }
}

impl WidgetValue {
    fn file_type(&self) -> &'static str {
        match self {
            WidgetValue::Number(_) => "Signed",
            WidgetValue::Count(_) => "Unsigned",
            WidgetValue::OnOff(_) => "Bool",
            WidgetValue::Text(_) => "String",
            WidgetValue::Source(_) => "Source",
            WidgetValue::Colour(_) => "Color",
            WidgetValue::Unknown => "",
        }
    }

    /// The setting below `value` that has a value of this type.
    fn key(file_type: &str) -> Option<&'static str> {
        Some(match file_type {
            "Signed" => "signedValue",
            "Unsigned" => "unsignedValue",
            "Bool" => "boolValue",
            "String" => "stringValue",
            "Source" => "source",
            "Color" => "color",
            _ => return None,
        })
    }

    fn read_text(file_type: &str, text: &str) -> Option<WidgetValue> {
        // The radio reads a missing number as 0.
        let number = if text.is_empty() { "0" } else { text };
        Some(match file_type {
            "Signed" => WidgetValue::Number(number.parse().ok()?),
            "Unsigned" => WidgetValue::Count(number.parse().ok()?),
            "Bool" => WidgetValue::OnOff(number.parse::<i64>().ok()? != 0),
            "String" => WidgetValue::Text(text.to_owned()),
            "Source" if text.is_empty() => WidgetValue::Source(Source::NONE),
            "Source" => WidgetValue::Source(Source::parse(text)),
            "Color" => WidgetValue::Colour(Colour::parse(text)?),
            _ => return None,
        })
    }

    fn text(&self) -> String {
        match self {
            WidgetValue::Number(number) => number.to_string(),
            WidgetValue::Count(number) => number.to_string(),
            WidgetValue::OnOff(on) => u8::from(*on).to_string(),
            WidgetValue::Text(text) => text.clone(),
            WidgetValue::Source(source) => source.to_string(),
            WidgetValue::Colour(colour) => colour.to_string(),
            WidgetValue::Unknown => String::new(),
        }
    }

    /// Whether the radio makes `saved` of this, or of nothing at all, when it
    /// saves it without anyone having changed it.
    fn is_after_saving(
        given: Option<&WidgetValue>,
        saved: &WidgetValue,
        usual: Option<&WidgetValue>,
        radio: &RadioType,
    ) -> bool {
        let is_usual = usual.map_or_else(|| saved.is_empty(), |usual| usual == saved);
        match (given, saved) {
            (Some(WidgetValue::Source(given)), WidgetValue::Source(saved)) => {
                source_after_saving(given, saved, radio) || (given.inverted && saved.is_none())
            }
            (Some(WidgetValue::Colour(given)), WidgetValue::Colour(saved)) => {
                given.rounded() == saved.rounded()
            }
            // It keeps the number of a type that it doesn't know.
            (Some(WidgetValue::Unknown), WidgetValue::Count(_)) => true,
            (Some(given), saved) if given.file_type() == saved.file_type() => given == saved,
            _ => is_usual,
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            WidgetValue::Text(text) => text.is_empty(),
            WidgetValue::Source(source) => source.is_none(),
            WidgetValue::Colour(colour) => *colour == Colour::Own(0),
            value => matches!(value.text().as_str(), "" | "0"),
        }
    }
}

/// Reads a list of settings, which are those of a widget or of a layout.
/// `path` is where the list is. Leaves out any after the first `most`.
pub(crate) fn read_values(
    section: &Reader,
    path: &[&str],
    most: usize,
) -> Vec<Option<WidgetValue>> {
    let numbers = section.keys(path).into_iter();
    let numbers = numbers.filter_map(|key| key.parse::<usize>().ok());
    let count = numbers.filter(|n| *n < most).max().map_or(0, |n| n + 1);
    let read = |index: usize| {
        let index = index.to_string();
        let own = [path, &[&index]].concat();
        let file_type = section.get(&[&own[..], &["type"]].concat());
        if file_type.is_empty() {
            return None;
        }
        let key = WidgetValue::key(&file_type);
        let value = key.and_then(|key| {
            let text = section.get(&[&own[..], &["value", key]].concat());
            WidgetValue::read_text(&file_type, &text)
        });
        Some(value.unwrap_or(WidgetValue::Unknown))
    };
    (0..count).map(read).collect()
}

/// Writes one setting of a list. Changes nothing if it is that already.
pub(crate) fn write_value(
    section: &mut Section,
    path: &[&str],
    index: usize,
    value: &WidgetValue,
) -> Result<(), Error> {
    let file_type = value.file_type();
    let key = WidgetValue::key(file_type).ok_or(Error::BadValue("not a setting for a widget"))?;
    let now = read_values(&section.reader(), path, index + 1);
    if now.get(index).and_then(Option::as_ref) == Some(value) {
        return Ok(());
    }
    let index = index.to_string();
    let own = [path, &[&index]].concat();
    let has_type = section.get(&[&own[..], &["type"]].concat()) == file_type;
    if !has_type {
        section.remove(&own);
        section.set(&[&own[..], &["type"]].concat(), file_type);
    }
    section.set(&[&own[..], &["value", key]].concat(), &value.text());
    Ok(())
}

impl Widget {
    /// Reads what is in a place. `path` is where the place is.
    pub(crate) fn read(section: &Reader, path: &[&str]) -> Option<Widget> {
        let name = section.get(&[path, &["widgetName"]].concat());
        let options = [path, &["widgetData", "options"]].concat();
        (!name.is_empty()).then(|| Widget {
            name,
            values: read_values(section, &options, MOST_OPTIONS),
        })
    }

    /// Whether `saved` is what the radio makes of this when it saves it without
    /// anyone having changed it.
    pub(crate) fn is_after_saving(&self, saved: &Widget, radio: &RadioType) -> bool {
        // Those that this library doesn't know become 0 or empty.
        let settings = built_in(radio)
            .into_iter()
            .find(|own| own.name == self.name)
            .and_then(|own| own.settings);
        let count = match &settings {
            // More than the widget has don't matter.
            Some(settings) => settings.len(),
            None => self.values.len().max(saved.values.len()),
        };
        let value = |values: &[Option<WidgetValue>], index| values.get(index).cloned().flatten();
        self.name == saved.name
            && (0..count).all(|index| {
                let given = value(&self.values, index);
                let setting = settings.as_ref().and_then(|settings| settings.get(index));
                match value(&saved.values, index) {
                    Some(saved) => {
                        let usual = setting.and_then(|setting| setting.usual.as_ref());
                        WidgetValue::is_after_saving(given.as_ref(), &saved, usual, radio)
                    }
                    None => given.is_none(),
                }
            })
    }
}

impl WidgetEdit {
    /// `path` is where the place is.
    pub(crate) fn apply(
        &self,
        section: &mut Section,
        path: &[&str],
        types: &WidgetTypes,
    ) -> Result<(), Error> {
        let now = Widget::read(&section.reader(), path);
        let options = [path, &["widgetData", "options"]].concat();
        match self {
            WidgetEdit::Remove => section.remove_branch(path),
            WidgetEdit::Choose(name) => {
                if now.is_some_and(|widget| widget.name == *name) {
                    return Ok(());
                }
                let own = types
                    .find(name)
                    .ok_or(Error::BadValue("the radio doesn't have this widget"))?;
                let settings = own.settings.as_ref().ok_or(Error::BadValue(
                    "this widget's settings aren't known. Choose it on the simulated radio",
                ))?;
                section.remove(path);
                section.set(&[path, &["widgetName"]].concat(), name);
                // The radio would make 0 of those of a script that are missing.
                for (index, setting) in settings.iter().enumerate() {
                    let value = setting.usual.clone();
                    let value = value.unwrap_or_else(|| setting.kind.empty());
                    write_value(section, &options, index, &value)?;
                }
            }
            WidgetEdit::Set(index, value) => {
                let widget = now.ok_or(Error::BadValue("there is no widget here"))?;
                let settings = types
                    .settings(&widget)
                    .ok_or(Error::BadValue("this widget's settings aren't known"))?;
                let (setting, _) = settings
                    .get(*index)
                    .ok_or(Error::BadValue("the widget doesn't have this setting"))?;
                if widget.values.get(*index).and_then(Option::as_ref) == Some(value) {
                    return Ok(());
                }
                setting.kind.check(value)?;
                // Those before it have to be there too.
                let is_missing =
                    |place: usize| widget.values.get(place).is_none_or(Option::is_none);
                for (place, (_, value)) in settings.iter().enumerate() {
                    if place != *index && is_missing(place) {
                        write_value(section, &options, place, value)?;
                    }
                }
                write_value(section, &options, *index, value)?;
            }
        }
        Ok(())
    }
}

impl WidgetTypes {
    /// The widgets that are part of the radio. [`Card::widget_types`] has those
    /// of the scripts on its card too.
    ///
    /// [`Card::widget_types`]: crate::Card::widget_types
    pub fn built_in(radio: &'static RadioType) -> WidgetTypes {
        WidgetTypes {
            radio,
            all: built_in(radio),
            unread: Vec::new(),
        }
    }

    /// Adds those in a card's folder.
    pub(crate) fn add_scripts(&mut self, card: &Path) {
        let folder = card.join("WIDGETS");
        let entries = fs::read_dir(&folder).into_iter().flatten().flatten();
        let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
        let mut names: Vec<_> = names.filter(|name| !name.starts_with('.')).collect();
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        for name in names {
            let script = folder.join(&name).join("main.lua");
            if !script.is_file() {
                continue;
            }
            match script_text(&script).and_then(|text| WidgetType::read(&text, &name)) {
                // The radio has the first of two with the same name.
                Some(own) if self.find(&own.name).is_none() => self.all.push(own),
                Some(_) => {}
                None => self.unread.push(name),
            }
        }
        self.all
            .sort_by_cached_key(|own| own.title.to_ascii_lowercase());
    }

    /// Also knows the types of another card, unless this one has a type of that
    /// name whose settings are known. To compare models of two cards, so that a
    /// widget that both use has the same words in both.
    pub fn with_types_of(mut self, other: &WidgetTypes) -> WidgetTypes {
        for theirs in &other.all {
            match self.all.iter_mut().find(|own| own.name == theirs.name) {
                Some(own) if own.settings.is_none() && theirs.settings.is_some() => {
                    *own = theirs.clone();
                }
                Some(_) => {}
                None => self.all.push(theirs.clone()),
            }
        }
        (self.all).sort_by_cached_key(|own| own.title.to_ascii_lowercase());
        self
    }

    /// Every type, by the name that the radio shows.
    pub fn all(&self) -> &[WidgetType] {
        &self.all
    }

    /// The folders in `WIDGETS` with a script that doesn't say plainly what its
    /// widget is called.
    pub fn unread_folders(&self) -> &[String] {
        &self.unread
    }

    /// The type with this name in the model file.
    pub fn find(&self, name: &str) -> Option<&WidgetType> {
        self.all.iter().find(|own| own.name == name)
    }

    /// All settings of a widget with what they are set to. `None` if this
    /// library doesn't know them.
    pub fn settings(&self, widget: &Widget) -> Option<Vec<(&WidgetSetting, WidgetValue)>> {
        let own = self.find(&widget.name)?;
        let settings = own.settings.as_ref()?.iter().enumerate();
        let read = |(index, setting): (usize, &WidgetSetting)| {
            let empty = setting.kind.empty();
            let usual = || setting.usual.clone().unwrap_or_else(|| empty.clone());
            let given = widget.values.get(index).cloned().flatten();
            match given {
                Some(value) if value.file_type() == empty.file_type() => value,
                // The radio does the same.
                Some(_) => usual(),
                None if own.folder.is_none() => usual(),
                None => empty,
            }
        };
        Some(
            settings
                .map(|(index, setting)| (setting, read((index, setting))))
                .collect(),
        )
    }
}

/// The widgets that are part of a radio, in the order of its list.
fn built_in(radio: &RadioType) -> Vec<WidgetType> {
    use WidgetSettingKind::{Alignment, OnOff, TextSize, Timer};
    let setting = |name: &str, kind, usual| WidgetSetting {
        name: name.to_owned(),
        kind,
        usual: Some(usual),
    };
    let colour = |name, usual| {
        let kind = WidgetSettingKind::Colour;
        setting(name, kind, WidgetValue::Colour(usual))
    };
    let theme = |name, number| colour(name, Colour::Own(number));
    let on_off = |name, usual| setting(name, OnOff, WidgetValue::OnOff(usual));
    let choice = |name, kind| setting(name, kind, WidgetValue::Count(0));
    let number = |name, lowest, highest, usual| {
        let kind = WidgetSettingKind::Number { lowest, highest };
        setting(name, kind, WidgetValue::Number(usual))
    };
    let source = |kind| {
        let usual = WidgetValue::Source(Source::from(kind));
        setting("Source", WidgetSettingKind::Source, usual)
    };
    let widget = |name: &str, title: &str, settings: Vec<_>| WidgetType {
        name: name.to_owned(),
        title: title.to_owned(),
        settings: Some(settings),
        folder: None,
    };
    let label = WidgetValue::Text("My Label".to_owned());
    let mut all = vec![
        widget("Date Time", "Date & Time", vec![theme("Color", 1)]),
        widget(
            "Gauge",
            "Gauge",
            vec![
                source(SourceKind::Input(0)),
                number("Min", -1024, 1024, -1024),
                number("Max", -1024, 1024, 1024),
                theme("Color", 9),
            ],
        ),
        widget("Internal GPS", "Internal GPS", Vec::new()),
        widget(
            "ModelBmp",
            "Model info",
            vec![
                theme("Color", 3),
                choice("Size", TextSize),
                on_off("Fill background?", false),
                theme("BG Color", 5),
                on_off("Use theme color", true),
            ],
        ),
        widget(
            "Outputs",
            "Outputs",
            vec![
                number("First channel", 1, 32, 1),
                number("Last channel", 1, 32, 32),
                on_off("Fill background?", false),
                theme("BG Color", 5),
                theme("Text color", 0),
                theme("Color", 3),
            ],
        ),
        widget(
            "Radio Info",
            "Radio Info",
            vec![
                colour("Low battery", Colour::Mixed(0xF04030)),
                colour("Mid battery", Colour::Mixed(0xF8C000)),
                colour("High battery", Colour::Mixed(0x48AC50)),
            ],
        ),
        widget(
            "Text",
            "Text",
            vec![
                setting("Text", WidgetSettingKind::Text, label),
                theme("Color", 3),
                choice("Size", TextSize),
                on_off("Shadow", false),
                choice("Alignment", Alignment),
            ],
        ),
        widget("Timer", "Timer", vec![choice("Timer source", Timer)]),
        widget(
            "Value",
            "Value",
            vec![
                source(SourceKind::Stick(radio.sticks[0])),
                theme("Color", 1),
                on_off("Shadow", false),
                choice("Align label", Alignment),
                choice("Align value", Alignment),
            ],
        ),
    ];
    all.retain(|own| radio.has_gps || own.name != "Internal GPS");
    all
}

impl WidgetType {
    /// Finds a widget's name and settings in the text of its script. `None` if
    /// not even the name is certain.
    fn read(script: &str, folder: &str) -> Option<WidgetType> {
        let Value::Table(result) = returned_value(script)? else {
            return None;
        };
        let Some(Value::Text(name)) = result.get("name") else {
            return None;
        };
        let settings = match result.get("options") {
            Some(Value::Table(Table { list, fields })) if fields.is_empty() => {
                let settings = list.iter().take(MOST_OPTIONS);
                settings.map(WidgetSetting::read).collect()
            }
            _ => None,
        };
        (!name.is_empty()).then(|| WidgetType {
            name: name.clone(),
            title: name.clone(),
            settings,
            folder: Some(folder.to_owned()),
        })
    }
}

impl WidgetSetting {
    /// Reads a setting such as `{ "Size", VALUE, 5, -10, 2000 }`.
    fn read(setting: &Value) -> Option<WidgetSetting> {
        let Value::Table(Table { list, fields }) = setting else {
            return None;
        };
        let [Value::Text(name), Value::Name(kind), rest @ ..] = &list[..] else {
            return None;
        };
        let at = |index: usize| rest.get(index).filter(|value| **value != Value::Nil);
        let limit = |index, usual| match at(index) {
            None => Some(usual),
            Some(Value::Number(number)) => Some(*number),
            Some(_) => None,
        };
        let kind = match kind.as_str() {
            "VALUE" => WidgetSettingKind::Number {
                lowest: limit(1, -100)?,
                highest: limit(2, 100)?,
            },
            "SLIDER" => WidgetSettingKind::Slider {
                lowest: limit(1, 0)?.try_into().ok()?,
                highest: limit(2, 9)?.try_into().ok()?,
            },
            "BOOL" => WidgetSettingKind::OnOff,
            "STRING" => WidgetSettingKind::Text,
            "FILE" => WidgetSettingKind::File {
                folder: match at(1) {
                    Some(Value::Text(folder)) => folder.clone(),
                    _ => return None,
                },
            },
            "SOURCE" => WidgetSettingKind::Source,
            "COLOR" => WidgetSettingKind::Colour,
            "TEXT_SIZE" => WidgetSettingKind::TextSize,
            "ALIGNMENT" => WidgetSettingKind::Alignment,
            "TIMER" => WidgetSettingKind::Timer,
            "CHOICE" => match at(1) {
                Some(Value::Table(Table { list, fields })) if fields.is_empty() => {
                    let texts = list.iter().map(|value| match value {
                        Value::Text(text) => Some(text.clone()),
                        _ => None,
                    });
                    WidgetSettingKind::Choice(texts.collect::<Option<_>>()?)
                }
                _ => return None,
            },
            "SWITCH" => WidgetSettingKind::Switch,
            _ => return None,
        };
        fields.is_empty().then(|| WidgetSetting {
            name: name.clone(),
            usual: match at(0) {
                None => Some(kind.empty()),
                Some(value) => kind.read_usual(value),
            },
            kind,
        })
    }
}

impl WidgetSettingKind {
    fn read_usual(&self, value: &Value) -> Option<WidgetValue> {
        Some(match (self.empty(), value) {
            (WidgetValue::Number(_), Value::Number(number)) => WidgetValue::Number(*number),
            (WidgetValue::Count(_), Value::Number(number)) => {
                WidgetValue::Count((*number).try_into().ok()?)
            }
            (WidgetValue::OnOff(_), Value::Number(number)) => WidgetValue::OnOff(*number != 0),
            (WidgetValue::Text(_), Value::Text(text)) => WidgetValue::Text(text.clone()),
            (WidgetValue::Colour(_), Value::Name(name)) => {
                WidgetValue::Colour(Colour::in_script(name)?)
            }
            (WidgetValue::Source(_), Value::Text(name)) => {
                WidgetValue::Source(source_in_script(name)?)
            }
            _ => return None,
        })
    }
}

/// The source that a script calls by this name, for the few names that mean the
/// same in every model.
fn source_in_script(name: &str) -> Option<Source> {
    let name = name.to_ascii_lowercase();
    let kind = match name.strip_prefix("ch") {
        Some(number) => {
            let number: u8 = number.parse().ok()?;
            let is_channel = (1..=32).contains(&number) && name == format!("ch{number}");
            is_channel.then(|| SourceKind::Channel(number - 1))
        }
        None => (SwitchLetter::ALL.into_iter())
            .find(|letter| letter.to_string().eq_ignore_ascii_case(&name))
            .map(SourceKind::Switch),
    };
    kind.map(Source::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radios::T15;

    fn setting(name: &str, kind: WidgetSettingKind, usual: Option<WidgetValue>) -> WidgetSetting {
        WidgetSetting {
            name: name.to_owned(),
            kind,
            usual,
        }
    }

    #[test]
    fn reads_what_a_script_says() {
        let script = r#"
            local app = "Ours"
            local options = {
              { "Size", VALUE, 500, -10, 2000 },
              { "Turn", VALUE },
              { "Steps", SLIDER, 4, 1, 8 },
              { "On", BOOL, 1 },
              { "Label", STRING, "Hi" },
              { "Tint", COLOR, COLOR_THEME_FOCUS },
              { "Edge", COLOR, lcd.RGB(1, 2, 3) },
              { "From", SOURCE, "ch3" },
              { "Best", SOURCE, "RSSI" },
              { "Pick", CHOICE, 2, { "One", "Two" } },
              { "Look", FILE, "a.png", "/IMAGES" },
              { "When", SWITCH, "SA-" },
              { "Lap", TIMER, 1 },
            }
            return { name = app, options = options, create = function() end }
        "#;
        let own = WidgetType::read(script, "Folder").unwrap();
        assert_eq!((own.name.as_str(), own.title.as_str()), ("Ours", "Ours"));
        assert_eq!(own.folder.as_deref(), Some("Folder"));
        let number = |lowest, highest| WidgetSettingKind::Number { lowest, highest };
        let colour = |colour| Some(WidgetValue::Colour(colour));
        let text = |text: &str| Some(WidgetValue::Text(text.to_owned()));
        let count = |number| Some(WidgetValue::Count(number));
        let channel = Source::from(SourceKind::Channel(2));
        let expected = [
            setting("Size", number(-10, 2000), Some(WidgetValue::Number(500))),
            setting("Turn", number(-100, 100), Some(WidgetValue::Number(0))),
            setting(
                "Steps",
                WidgetSettingKind::Slider {
                    lowest: 1,
                    highest: 8,
                },
                count(4),
            ),
            setting(
                "On",
                WidgetSettingKind::OnOff,
                Some(WidgetValue::OnOff(true)),
            ),
            setting("Label", WidgetSettingKind::Text, text("Hi")),
            setting("Tint", WidgetSettingKind::Colour, colour(Colour::Own(6))),
            setting("Edge", WidgetSettingKind::Colour, None),
            setting(
                "From",
                WidgetSettingKind::Source,
                Some(WidgetValue::Source(channel)),
            ),
            setting("Best", WidgetSettingKind::Source, None),
            setting(
                "Pick",
                WidgetSettingKind::Choice(vec!["One".to_owned(), "Two".to_owned()]),
                count(2),
            ),
            setting(
                "Look",
                WidgetSettingKind::File {
                    folder: "/IMAGES".to_owned(),
                },
                text("a.png"),
            ),
            setting("When", WidgetSettingKind::Switch, None),
            setting("Lap", WidgetSettingKind::Timer, count(1)),
        ];
        assert_eq!(own.settings.unwrap(), expected);
    }

    #[test]
    fn does_not_guess() {
        let read = |script: &str| WidgetType::read(script, "Folder");
        for script in [
            "",
            "return { options = {} }",
            "return { name = make(), options = {} }",
            "return { name = \"\", options = {} }",
        ] {
            assert_eq!(read(script), None, "{script}");
        }
        for options in [
            "",
            "options = make()",
            "options = { { \"A\", OTHER } }",
            "options = { { \"A\", 5 } }",
            "options = { { make(), VALUE } }",
            "options = { { \"A\", VALUE, 1, low(), 5 } }",
            "options = { { \"A\", CHOICE, 1 } }",
            "options = { { \"A\", CHOICE, 1, { \"One\", two() } } }",
            "options = { { \"A\", SLIDER, 1, -5, 5 } }",
            "options = { { \"A\", FILE, \"a\" } }",
            "options = { { \"A\", BOOL }, 5 }",
        ] {
            let own = read(&format!("return {{ name = \"A\", {options} }}")).unwrap();
            assert_eq!(own.settings, None, "{options}");
        }
        let plain = read("return { name = \"A\", options = {} }").unwrap();
        assert_eq!(plain.settings, Some(Vec::new()));
        for name in ["", "ch", "ch0", "ch33", "ch03", "ch+3", "thr", "s", "sa1"] {
            assert_eq!(source_in_script(name), None, "{name}");
        }
        let switch = Source::from(SourceKind::Switch(SwitchLetter::ALL[1]));
        assert_eq!(source_in_script("sb"), Some(switch));
    }

    #[test]
    fn lists_what_a_number_stands_for() {
        let names = |kind: WidgetSettingKind| -> Vec<_> {
            let choices = kind.choices().into_iter();
            choices.map(|(n, name)| format!("{n} {name}")).collect()
        };
        assert_eq!(
            names(WidgetSettingKind::Alignment),
            ["0 Left", "1 Centre", "2 Right"]
        );
        assert_eq!(
            names(WidgetSettingKind::Timer),
            ["0 Timer 1", "1 Timer 2", "2 Timer 3"]
        );
        assert_eq!(
            names(WidgetSettingKind::Choice(vec!["A".to_owned()])),
            ["1 A"]
        );
        assert_eq!(names(WidgetSettingKind::TextSize).len(), 8);
        assert!(names(WidgetSettingKind::Switch).is_empty());
    }

    #[test]
    fn every_built_in_widget_fits_itself() {
        for own in WidgetTypes::built_in(&T15).all() {
            for setting in own.settings.as_ref().unwrap() {
                let usual = setting.usual.as_ref().unwrap();
                setting.kind.check(usual).unwrap();
            }
        }
    }
}
