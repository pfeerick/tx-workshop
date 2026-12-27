// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::Error;
use crate::model::CHANNELS;
use crate::names::{Source, SourceKind, Support, Switch};
use crate::radios::RadioType;
use crate::text::{Line, Node, Style, decode, encode, parse};

pub const FLIGHT_MODES: usize = 9;
/// Weights and offsets go from minus this to this.
pub const MAX_PERCENT: i32 = 500;
/// Longest delay or speed, in the units that [`TimeUnit`] says.
pub const MAX_TIME: u32 = 250;
pub const MAX_NAME_BYTES: usize = 6;

/// The settings of a mix that hold a single value.
pub(crate) const VALUES: [&str; 16] = [
    "destCh",
    "srcRaw",
    "weight",
    "offset",
    "mltpx",
    "swtch",
    "flightModes",
    "name",
    "carryTrim",
    "mixWarn",
    "delayPrec",
    "speedPrec",
    "delayUp",
    "delayDown",
    "speedUp",
    "speedDown",
];

/// Identifies a mix while its model is open, wherever it moves in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MixId(u64);

impl MixId {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        MixId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// How a line combines with the lines above it on the same channel. A channel's
/// first line sets the value, whatever this says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Multiplex {
    Add,
    Multiply,
    Replace,
    /// Not a word this library knows, or the setting is missing (empty text).
    Unknown(String),
}

impl Multiplex {
    fn parse(text: &str) -> Self {
        match text {
            "ADD" => Multiplex::Add,
            "MUL" => Multiplex::Multiply,
            "REPL" => Multiplex::Replace,
            _ => Multiplex::Unknown(text.to_owned()),
        }
    }

    fn code(&self) -> &str {
        match self {
            Multiplex::Add => "ADD",
            Multiplex::Multiply => "MUL",
            Multiplex::Replace => "REPL",
            Multiplex::Unknown(text) => text,
        }
    }
}

/// A weight or an offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Amount {
    Percent(i32),
    Source(Source),
}

impl Amount {
    fn parse(text: &str) -> Self {
        if text.is_empty() {
            return Amount::Percent(0);
        }
        match text.parse() {
            Ok(percent) => Amount::Percent(percent),
            Err(_) => Amount::Source(Source::parse_amount(text)),
        }
    }

    fn code(&self) -> String {
        match self {
            Amount::Percent(percent) => percent.to_string(),
            Amount::Source(source) => source.to_string(),
        }
    }

    fn check(&self) -> Result<(), Error> {
        match self {
            Amount::Percent(p) if p.abs() > MAX_PERCENT => Err(Error::BadValue(
                "a weight or offset must be from -500 to 500",
            )),
            Amount::Source(s) if s.is_none() || !s.is_writable() => {
                Err(Error::BadValue("not a source for a weight or offset"))
            }
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeUnit {
    /// Tenths of a second.
    Tenths,
    /// Hundredths of a second.
    Hundredths,
}

/// What one line of the mix table shows. Change it with
/// [`Model::edit_mix`](crate::Model::edit_mix).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mix {
    pub id: MixId,
    /// Counted from 0. `None` if the file has something that isn't a number.
    pub channel: Option<u32>,
    pub source: Source,
    pub weight: Amount,
    pub offset: Amount,
    pub multiplex: Multiplex,
    pub switch: Switch,
    /// Whether the line works in each flight mode, FM0 first.
    pub flight_modes: [bool; FLIGHT_MODES],
    pub name: String,
    pub delay_up: i32,
    pub delay_down: i32,
    pub delay_unit: TimeUnit,
    /// Time for a full move from -100% to 100%. 0 is no limit on speed.
    pub speed_up: i32,
    pub speed_down: i32,
    pub speed_unit: TimeUnit,
    pub includes_trim: bool,
    /// Warning sound, or 0 for none.
    pub warning: i32,
    /// The line has a curve. It is kept, but can't be shown or edited yet.
    pub has_curve: bool,
}

impl Mix {
    /// Names in this mix of things that the radio doesn't have. It replaces
    /// them when it saves the model.
    pub fn missing_on(&self, radio: &RadioType) -> Vec<String> {
        let mut names = Vec::new();
        let mut check = |support, name: String| {
            if support == Support::Missing && !names.contains(&name) {
                names.push(name);
            }
        };
        check(self.source.support(radio), self.source.to_string());
        for amount in [&self.weight, &self.offset] {
            if let Amount::Source(source) = amount {
                check(source.support(radio), source.to_string());
            }
        }
        check(self.switch.support(radio), self.switch.to_string());
        names
    }
}

/// One change to one setting of a mix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixEdit {
    Source(Source),
    Weight(Amount),
    Offset(Amount),
    Multiplex(Multiplex),
    Switch(Switch),
    /// Whether the line works in each flight mode, FM0 first.
    FlightModes([bool; FLIGHT_MODES]),
    Name(String),
    DelayUp(u32),
    DelayDown(u32),
    DelayUnit(TimeUnit),
    SpeedUp(u32),
    SpeedDown(u32),
    SpeedUnit(TimeUnit),
    IncludesTrim(bool),
    /// 0 to 3.
    Warning(u8),
}

/// A mix as its lines in the file.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub id: MixId,
    pub lines: Vec<Line>,
}

impl Item {
    pub fn new(lines: Vec<Line>) -> Self {
        Item {
            id: MixId::new(),
            lines,
        }
    }

    /// A new line with every setting the radio needs, and no curve.
    pub fn create(style: &Style, base: usize, channel: u32, source: &Source) -> Item {
        let text = |value: &str| encode(value, false);
        let modes = encode(&"0".repeat(FLIGHT_MODES), true);
        Item::new(style.item(
            base,
            &[
                ("destCh", text(&channel.to_string())),
                ("srcRaw", text(&source.to_string())),
                ("weight", text("100")),
                ("offset", text("0")),
                ("mltpx", text(Multiplex::Add.code())),
                ("swtch", text("NONE")),
                ("flightModes", modes),
                ("name", text("")),
                ("carryTrim", text("0")),
                ("mixWarn", text("0")),
                ("delayPrec", text("0")),
                ("speedPrec", text("0")),
                ("delayUp", text("0")),
                ("delayDown", text("0")),
                ("speedUp", text("0")),
                ("speedDown", text("0")),
            ],
        ))
    }

    fn node(&self) -> Option<Node> {
        parse(&self.lines).into_iter().next()
    }

    fn get(&self, key: &str) -> String {
        self.node()
            .and_then(|n| n.child_text(&self.lines, key))
            .unwrap_or_default()
    }

    pub fn channel(&self) -> Option<u32> {
        match self.get("destCh").as_str() {
            "" => Some(0),
            text => text.parse().ok(),
        }
    }

    pub fn view(&self) -> Mix {
        let number = |key| self.get(key).parse::<i32>().unwrap_or(0);
        let unit = |key| match number(key) {
            1 => TimeUnit::Hundredths,
            _ => TimeUnit::Tenths,
        };
        let or_none = |key| match self.get(key) {
            text if text.is_empty() => "NONE".to_owned(),
            text => text,
        };
        let mut flight_modes = [true; FLIGHT_MODES];
        for (mode, digit) in flight_modes.iter_mut().zip(self.get("flightModes").bytes()) {
            *mode = digit != b'1';
        }
        Mix {
            id: self.id,
            channel: self.channel(),
            source: Source::parse(&or_none("srcRaw")),
            weight: Amount::parse(&self.get("weight")),
            offset: Amount::parse(&self.get("offset")),
            multiplex: Multiplex::parse(&self.get("mltpx")),
            switch: Switch::parse(&or_none("swtch")),
            flight_modes,
            name: self.get("name"),
            delay_up: number("delayUp"),
            delay_down: number("delayDown"),
            delay_unit: unit("delayPrec"),
            speed_up: number("speedUp"),
            speed_down: number("speedDown"),
            speed_unit: unit("speedPrec"),
            includes_trim: number("carryTrim") == 0,
            warning: number("mixWarn"),
            has_curve: (self.meaning().keys())
                .any(|key| key == "curve" || key.starts_with("curve.")),
        }
    }

    /// Whether `saved` is what the radio makes of this mix when it saves it
    /// without anyone having changed it.
    pub fn is_after_saving(&self, saved: &Item, radio: &RadioType) -> bool {
        let source = |given: &Source, saved: &Source| {
            given == saved
                || match given.support(radio) {
                    Support::Available => false,
                    // It becomes a source of another kind, such as a timer.
                    Support::Missing if matches!(given.kind, SourceKind::GlobalVariable(_)) => {
                        matches!(saved.kind, SourceKind::Unknown(_))
                    }
                    _ => saved.is_none(),
                }
        };
        let amount = |given: &Amount, saved: &Amount| match (given, saved) {
            (Amount::Source(given), Amount::Source(saved)) => source(given, saved),
            _ => given == saved,
        };
        let curve = |item: &Item| -> Vec<_> {
            (item.meaning().into_iter())
                .filter(|(key, _)| key == "curve" || key.starts_with("curve."))
                .collect()
        };
        let (mut given, view) = (self.view(), saved.view());
        if !source(&given.source, &view.source)
            || !amount(&given.weight, &view.weight)
            || !amount(&given.offset, &view.offset)
            || !(given.switch == view.switch
                || (view.switch.is_none() && given.switch.support(radio) != Support::Available))
        {
            return false;
        }
        if matches!(given.multiplex, Multiplex::Unknown(_)) {
            given.multiplex = Multiplex::Add;
        }
        let end = given.name.floor_char_boundary(MAX_NAME_BYTES);
        given.name.truncate(end);
        // Compared above.
        given.id = view.id;
        given.source = view.source.clone();
        given.weight = view.weight.clone();
        given.offset = view.offset.clone();
        given.switch = view.switch.clone();
        given == view && curve(self) == curve(saved)
    }

    /// Changes one setting. A value that already means the same is left as it
    /// is written.
    pub fn edit(&mut self, edit: &MixEdit, style: &Style) -> Result<(), Error> {
        let now = self.view();
        let time = |value: u32, now: i32| {
            if value > MAX_TIME {
                return Err(Error::BadValue("a delay or speed must be from 0 to 250"));
            }
            Ok((value.to_string(), i64::from(value) == i64::from(now)))
        };
        let unit = |value: TimeUnit, now: TimeUnit| {
            let code = match value {
                TimeUnit::Tenths => "0",
                TimeUnit::Hundredths => "1",
            };
            (code.to_owned(), value == now)
        };
        let (key, (value, same)) = match edit {
            MixEdit::Source(source) => {
                if !source.is_writable() {
                    return Err(Error::BadValue("not a source"));
                }
                ("srcRaw", (source.to_string(), *source == now.source))
            }
            MixEdit::Weight(amount) => {
                amount.check()?;
                ("weight", (amount.code(), *amount == now.weight))
            }
            MixEdit::Offset(amount) => {
                amount.check()?;
                ("offset", (amount.code(), *amount == now.offset))
            }
            MixEdit::Multiplex(multiplex) => {
                if matches!(multiplex, Multiplex::Unknown(_)) {
                    return Err(Error::BadValue("not a way to combine lines"));
                }
                let same = *multiplex == now.multiplex;
                ("mltpx", (multiplex.code().to_owned(), same))
            }
            MixEdit::Switch(switch) => {
                if !switch.is_writable() {
                    return Err(Error::BadValue("not a switch"));
                }
                ("swtch", (switch.to_string(), *switch == now.switch))
            }
            MixEdit::FlightModes(modes) => {
                let digits = modes.iter().map(|on| if *on { '0' } else { '1' });
                let same = *modes == now.flight_modes;
                ("flightModes", (digits.collect(), same))
            }
            MixEdit::Name(name) => {
                if name.len() > MAX_NAME_BYTES || !name.bytes().all(|b| matches!(b, b' '..=b'~')) {
                    return Err(Error::BadValue(
                        "a mix name can have up to 6 unaccented letters, digits and symbols",
                    ));
                }
                ("name", (name.clone(), *name == now.name))
            }
            MixEdit::DelayUp(value) => ("delayUp", time(*value, now.delay_up)?),
            MixEdit::DelayDown(value) => ("delayDown", time(*value, now.delay_down)?),
            MixEdit::DelayUnit(value) => ("delayPrec", unit(*value, now.delay_unit)),
            MixEdit::SpeedUp(value) => ("speedUp", time(*value, now.speed_up)?),
            MixEdit::SpeedDown(value) => ("speedDown", time(*value, now.speed_down)?),
            MixEdit::SpeedUnit(value) => ("speedPrec", unit(*value, now.speed_unit)),
            MixEdit::IncludesTrim(on) => {
                let code = if *on { "0" } else { "1" };
                ("carryTrim", (code.to_owned(), *on == now.includes_trim))
            }
            MixEdit::Warning(sound) => {
                if *sound > 3 {
                    return Err(Error::BadValue("a warning sound must be from 0 to 3"));
                }
                let same = i32::from(*sound) == now.warning;
                ("mixWarn", (sound.to_string(), same))
            }
        };
        if !same {
            self.set(key, &value, style);
        }
        Ok(())
    }

    pub fn set_channel(&mut self, channel: u32, style: &Style) {
        debug_assert!(channel < CHANNELS);
        if self.channel() != Some(channel) {
            self.set("destCh", &channel.to_string(), style);
        }
    }

    fn set(&mut self, key: &str, value: &str, style: &Style) {
        let needs_quotes = matches!(key, "flightModes" | "name");
        let Some(item) = self.node() else { return };
        if let Some(setting) = item.child(key) {
            let text = &mut self.lines[setting.line].text;
            match &setting.value {
                Some(range) => {
                    let quoted = text[range.start] == b'"';
                    text.splice(range.clone(), encode(value, quoted || needs_quotes));
                }
                None => {
                    text.truncate(text.trim_ascii_end().len());
                    text.push(b' ');
                    text.extend(encode(value, needs_quotes));
                }
            }
            return;
        }
        let col = match item.children.first() {
            Some(setting) => setting.col,
            None => item.col + style.content - style.dash.min(style.content),
        };
        let mut text = vec![b' '; col];
        text.extend_from_slice(format!("{key}: ").as_bytes());
        text.extend(encode(value, needs_quotes));
        let after = item.last_line();
        if self.lines[after].ending.is_empty() {
            self.lines[after].ending = style.ending;
        }
        self.lines.insert(after + 1, style.line(text));
    }

    /// The mix's settings without anything that is only a matter of writing
    /// style, to tell whether two mixes are the same.
    pub fn meaning(&self) -> BTreeMap<String, Vec<u8>> {
        fn visit(
            nodes: &[Node],
            prefix: &str,
            lines: &[Line],
            out: &mut BTreeMap<String, Vec<u8>>,
        ) {
            let mut seen: Vec<&str> = Vec::new();
            // Backwards, because the last of two equal settings counts.
            for (index, node) in nodes.iter().enumerate().rev() {
                let position = index.to_string();
                let key = match &node.key {
                    Some(key) => key.as_str(),
                    None => position.as_str(),
                };
                if node.key.is_some() {
                    if seen.contains(&key) {
                        continue;
                    }
                    seen.push(node.key.as_deref().unwrap_or_default());
                }
                let path = format!("{prefix}{key}");
                visit(&node.children, &format!("{path}."), lines, out);
                if let Some(value) = normal(&path, decode(node.raw(lines))) {
                    out.insert(path, value);
                }
            }
        }
        let mut out = BTreeMap::new();
        if let Some(item) = self.node() {
            visit(&item.children, "", &self.lines, &mut out);
        }
        out
    }
}

/// `None` if leaving the setting out means the same.
fn normal(path: &str, value: Vec<u8>) -> Option<Vec<u8>> {
    if value.is_empty() {
        return None;
    }
    let Ok(text) = std::str::from_utf8(&value) else {
        return Some(value);
    };
    let text = match path {
        "name" => return Some(value),
        "flightModes" if text.bytes().all(|b| b == b'0') => return None,
        "flightModes" => return Some(value),
        "srcRaw" | "swtch" if text == "NONE" => return None,
        "weight" | "offset" => match Amount::parse(text) {
            Amount::Source(Source {
                kind: SourceKind::Unknown(_),
                ..
            }) => text.to_owned(),
            amount => amount.code(),
        },
        _ => match text.parse::<i64>() {
            Ok(number) => number.to_string(),
            Err(_) => text.to_owned(),
        },
    };
    (text != "0").then(|| text.into_bytes())
}
