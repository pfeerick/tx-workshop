// SPDX-License-Identifier: GPL-3.0-or-later

//! The telemetry screens of a radio without colour.

use crate::amount::source_after_saving;
use crate::codes::codes;
use crate::error::Error;
use crate::item::{check_name, normal_number};
use crate::names::Source;
use crate::radios::RadioType;
use crate::section::{Layout, Reader, Section, SectionKind};

/// How many telemetry screens there are.
pub const TELEMETRY_SCREENS: usize = 4;
/// How many lines or bars a telemetry screen has.
pub const TELEMETRY_LINES: usize = 4;
/// The longest name of a script for a telemetry screen, without its extension.
pub const MAX_TELEMETRY_SCRIPT_BYTES: usize = 6;

pub(crate) const TELEMETRY_SCREEN_DATA: SectionKind = SectionKind {
    layout: Layout::Numbered,
    values: &["type"],
    texts: &["file"],
    ..SectionKind::value("screens", normal)
};

fn normal(_: &str, text: &str) -> Option<Vec<u8>> {
    (text != "NONE").then(|| normal_number(text))?
}

/// What a telemetry screen shows.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TelemetryScreen {
    None,
    /// [`TELEMETRY_LINES`] lines, each with as many sources as
    /// [`RadioType::telemetry_columns`] says.
    Values(Vec<Vec<Source>>),
    /// [`TELEMETRY_LINES`] bars.
    Bars(Vec<TelemetryBar>),
    /// The name of a script in the card's `SCRIPTS/TELEMETRY`, without its
    /// extension.
    Script(String),
    /// A type that this library doesn't know. The radio doesn't know it either.
    Unknown,
}

/// A bar that shows a source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TelemetryBar {
    pub source: Source,
    /// The numbers at its left and right end, in the units of
    /// [`Model::telemetry_bar_range`](crate::Model::telemetry_bar_range). The
    /// first can be the higher one: the bar then fills the other way.
    pub left: i32,
    pub right: i32,
}

codes! {
    /// The types of telemetry screen.
    TelemetryScreenKind {
        None = "NONE",
        Values = "VALUES",
        Bars = "BARS",
        Script = "SCRIPT",
    }
}

/// Changes one thing about a telemetry screen.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TelemetryScreenEdit {
    /// Another type starts out empty.
    Kind(TelemetryScreenKind),
    /// Sets the source at a line and a column, both counted from 0.
    Value(usize, usize, Source),
    /// Sets a bar, counted from 0. A bar without a source has no numbers.
    Bar(usize, TelemetryBar),
    /// The name of the script, without its extension. An empty name takes it
    /// away.
    Script(String),
}

impl RadioType {
    /// How many sources a line of a telemetry screen has. 0 for a radio with a
    /// colour screen, which has main screens instead.
    pub fn telemetry_columns(&self) -> usize {
        match self.screen.0 {
            _ if self.has_colour_screen => 0,
            212.. => 3,
            _ => 2,
        }
    }
}

impl TelemetryScreen {
    pub fn kind(&self) -> Option<TelemetryScreenKind> {
        Some(match self {
            TelemetryScreen::None => TelemetryScreenKind::None,
            TelemetryScreen::Values(_) => TelemetryScreenKind::Values,
            TelemetryScreen::Bars(_) => TelemetryScreenKind::Bars,
            TelemetryScreen::Script(_) => TelemetryScreenKind::Script,
            TelemetryScreen::Unknown => return None,
        })
    }

    pub(crate) fn read(screens: &Reader, entry: &str, columns: usize) -> TelemetryScreen {
        let source = |path: &[&str]| match screens.get(path) {
            name if name.is_empty() => Source::NONE,
            name => Source::parse(&name),
        };
        let kind = screens.get(&[entry, "type"]);
        if kind.is_empty() {
            return TelemetryScreen::None;
        }
        let lines = (0..TELEMETRY_LINES).map(|line| line.to_string());
        match TelemetryScreenKind::parse(&kind) {
            None => TelemetryScreen::Unknown,
            Some(TelemetryScreenKind::None) => TelemetryScreen::None,
            Some(TelemetryScreenKind::Values) => {
                let read = |line: String| {
                    let columns = (0..columns).map(|column| column.to_string());
                    let read = |column: String| source(&value_path(entry, &line, &column));
                    columns.map(read).collect()
                };
                TelemetryScreen::Values(lines.map(read).collect())
            }
            Some(TelemetryScreenKind::Bars) => {
                let read = |bar: String| {
                    let path = |key| [entry, "u", "bars", &bar, key];
                    let number = |key| screens.get(&path(key)).parse().unwrap_or(0);
                    TelemetryBar {
                        source: source(&path("source")),
                        left: number("barMin"),
                        right: number("barMax"),
                    }
                };
                TelemetryScreen::Bars(lines.map(read).collect())
            }
            Some(TelemetryScreenKind::Script) => {
                TelemetryScreen::Script(screens.get(&script_path(entry)))
            }
        }
    }

    /// Whether the radio keeps nothing of it.
    fn is_empty(&self) -> bool {
        match self {
            TelemetryScreen::None | TelemetryScreen::Unknown => true,
            TelemetryScreen::Values(lines) => lines.iter().flatten().all(Source::is_none),
            TelemetryScreen::Bars(bars) => bars
                .iter()
                .all(|bar| bar.source.is_none() && bar.left == 0 && bar.right == 0),
            TelemetryScreen::Script(file) => file.is_empty(),
        }
    }

    /// Whether `saved` is what the radio makes of this when it saves it without
    /// anyone having changed it.
    fn is_after_saving(&self, saved: &TelemetryScreen, radio: &RadioType) -> bool {
        let is_source = |sent: &Source, saved: &Source| {
            source_after_saving(sent, saved, radio) || (sent.inverted && saved.is_none())
        };
        match (self, saved) {
            (TelemetryScreen::Values(sent), TelemetryScreen::Values(saved)) => {
                let mut pairs = sent.iter().flatten().zip(saved.iter().flatten());
                pairs.all(|(sent, saved)| is_source(sent, saved))
            }
            (TelemetryScreen::Bars(sent), TelemetryScreen::Bars(saved)) => {
                sent.iter().zip(saved).all(|(sent, saved)| {
                    is_source(&sent.source, &saved.source)
                        && (sent.left, sent.right) == (saved.left, saved.right)
                })
            }
            (TelemetryScreen::Script(sent), TelemetryScreen::Script(saved)) => {
                let end = sent.floor_char_boundary(MAX_TELEMETRY_SCRIPT_BYTES);
                sent[..end] == *saved
            }
            (sent, TelemetryScreen::None) => {
                sent.is_empty()
                    || match sent {
                        TelemetryScreen::Values(lines) => {
                            (lines.iter().flatten()).all(|sent| is_source(sent, &Source::NONE))
                        }
                        _ => false,
                    }
            }
            _ => false,
        }
    }
}

fn value_path<'a>(entry: &'a str, line: &'a str, column: &'a str) -> [&'a str; 7] {
    [entry, "u", "lines", line, "sources", column, "val"]
}

fn script_path(entry: &str) -> [&str; 4] {
    [entry, "u", "script", "file"]
}

pub(crate) fn read(screens: &Section, radio: &RadioType) -> Vec<TelemetryScreen> {
    if radio.has_colour_screen {
        return Vec::new();
    }
    let reader = screens.reader();
    let columns = radio.telemetry_columns();
    (0..TELEMETRY_SCREENS)
        .map(|index| TelemetryScreen::read(&reader, &index.to_string(), columns))
        .collect()
}

/// `limits` gives the numbers that a bar can have for a source.
pub(crate) fn edit(
    screens: &mut Section,
    index: usize,
    edit: &TelemetryScreenEdit,
    radio: &RadioType,
    limits: impl Fn(&Source) -> std::ops::RangeInclusive<i32>,
) -> Result<(), Error> {
    let screen = read(screens, radio).into_iter().nth(index);
    let screen = screen.ok_or(Error::BadValue(
        "the radio doesn't have this telemetry screen",
    ))?;
    let entry = index.to_string();
    let check_line = |line: usize| match line < TELEMETRY_LINES {
        true => Ok(()),
        false => Err(Error::BadValue("a telemetry screen has 4 lines")),
    };
    let check_source = |source: &Source| match source.is_writable() && !source.inverted {
        true => Ok(()),
        false => Err(Error::BadValue("not a source for a telemetry screen")),
    };
    let wrong_kind = Err(Error::BadValue("the telemetry screen is of another type"));
    match edit {
        TelemetryScreenEdit::Kind(kind) => {
            if screen.kind() == Some(*kind) {
                return Ok(());
            }
            screens.remove_entry(&entry);
            if *kind != TelemetryScreenKind::None {
                screens.set(&[&entry, "type"], kind.code());
            }
        }
        TelemetryScreenEdit::Value(line, column, source) => {
            let TelemetryScreen::Values(lines) = &screen else {
                return wrong_kind;
            };
            check_line(*line)?;
            let now = lines[*line].get(*column);
            let now = now.ok_or(Error::BadValue("the radio's screen has no room for this"))?;
            if now != source {
                check_source(source)?;
                let (line, column) = (line.to_string(), column.to_string());
                screens.set(&value_path(&entry, &line, &column), &source.to_string());
            }
        }
        TelemetryScreenEdit::Bar(number, bar) => {
            let TelemetryScreen::Bars(bars) = &screen else {
                return wrong_kind;
            };
            check_line(*number)?;
            if bars[*number] == *bar {
                return Ok(());
            }
            let number = number.to_string();
            let own = [&entry, "u", "bars", &number];
            if bar.source.is_none() {
                // The entry of the screen stays, so that it keeps its type.
                screens.remove(&own);
                return Ok(());
            }
            check_source(&bar.source)?;
            let limits = limits(&bar.source);
            if !limits.contains(&bar.left) || !limits.contains(&bar.right) {
                return Err(Error::BadValue(
                    "the ends of a bar must be within its limits",
                ));
            }
            if bar.left == bar.right {
                return Err(Error::BadValue("the ends of a bar must differ"));
            }
            for (key, value) in [
                ("source", bar.source.to_string()),
                ("barMin", bar.left.to_string()),
                ("barMax", bar.right.to_string()),
            ] {
                screens.set(&[&own[..], &[key]].concat(), &value);
            }
        }
        TelemetryScreenEdit::Script(file) => {
            let TelemetryScreen::Script(now) = &screen else {
                return wrong_kind;
            };
            if now != file {
                let error = "a telemetry script's name can have up to 6 unaccented letters, \
                             digits and symbols";
                check_name(file, MAX_TELEMETRY_SCRIPT_BYTES, error)?;
                screens.set(&script_path(&entry), file);
            }
        }
    }
    Ok(())
}

/// Whether `saved` has what the radio makes of an entry when it saves it without
/// anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    let is_beyond = |number: usize| number >= TELEMETRY_SCREENS;
    if entry.parse().is_ok_and(is_beyond) {
        return saved.entry_meaning(entry).is_empty();
    }
    let columns = radio.telemetry_columns();
    let read = |section: &Section| TelemetryScreen::read(&section.reader(), entry, columns);
    read(sent).is_after_saving(&read(saved), radio)
}
