// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::RangeInclusive;

use crate::amount::source_after_saving;
use crate::codes::codes;
use crate::error::Error;
use crate::global_variable::{GlobalVariable, MAX_GLOBAL_VALUE};
use crate::item::normal_number;
use crate::mix::{MAX_TIME, switch_after_saving};
use crate::names::{Source, SourceKind, Switch, SwitchKind};
use crate::radios::RadioType;
use crate::section::{Layout, Reader, Section, SectionKind};

pub const LOGICAL_SWITCHES: usize = 64;
/// The longest time for [`Condition::Timer`] and for the first time of
/// [`Condition::Edge`], in tenths of a second.
pub const MAX_LOGICAL_TIME: u32 = 1750;
/// The longest [`EdgeEnd::Before`], in tenths of a second.
pub const MAX_EDGE_END: u32 = 2750;

pub(crate) const LOGICAL_SWITCH_DATA: SectionKind = SectionKind {
    key: "logicalSw",
    layout: Layout::Numbered,
    values: &[
        "func",
        "def",
        "andsw",
        "delay",
        "duration",
        "lsPersist",
        "lsState",
    ],
    nested: &[],
    texts: &["def"],
    amounts: &[],
    written_by_radio: &["lsState"],
    normal: |path, text| match (path.rsplit('.').next(), text) {
        (Some("func"), "FUNC_NONE") | (Some("andsw"), "NONE") => None,
        _ => normal_number(text),
    },
};

codes! {
    /// How a source is compared with a number.
    Comparison {
        Equal = "FUNC_VEQUAL",
        AlmostEqual = "FUNC_VALMOSTEQUAL",
        Above = "FUNC_VPOS",
        Below = "FUNC_VNEG",
        /// Above the number if the source's sign is ignored.
        AbsoluteAbove = "FUNC_APOS",
        AbsoluteBelow = "FUNC_ANEG",
        /// The source moved by at least the number since the switch was last on.
        /// A negative number means downwards.
        Change = "FUNC_DIFFEGREATER",
        /// The same in either direction.
        AbsoluteChange = "FUNC_ADIFFEGREATER",
    }
}

codes! {
    /// How a source is compared with another one.
    SourceComparison {
        Equal = "FUNC_EQUAL",
        Greater = "FUNC_GREATER",
        Less = "FUNC_LESS",
    }
}

codes! {
    /// How two switches are combined. A switch that is `NONE` counts as on, so
    /// `Or` with one of them is always on.
    Combination {
        And = "FUNC_AND",
        Or = "FUNC_OR",
        /// Exactly one of them is on.
        Xor = "FUNC_XOR",
    }
}

/// When [`Condition::Edge`] stops waiting for the switch to go off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeEnd {
    /// The switch must go off within this many tenths of a second after it came
    /// on.
    Before(u32),
    /// It can stay on for as long as it likes.
    Never,
    /// It doesn't have to go off. The pulse comes once the first time is over.
    AtOnce,
}

/// When a logical switch is on. All times are in tenths of a second, in the
/// steps of [`nearest_time`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Condition {
    /// The logical switch isn't used.
    None,
    /// [`Model::comparison_range`](crate::Model::comparison_range) says which
    /// numbers can be used.
    Number {
        comparison: Comparison,
        source: Source,
        number: i32,
    },
    Sources {
        comparison: SourceComparison,
        first: Source,
        second: Source,
    },
    Switches {
        combination: Combination,
        first: Switch,
        second: Switch,
    },
    /// Stays on from when `on` comes on until `off` does.
    Sticky { on: Switch, off: Switch },
    /// Gives a short pulse when the switch goes off after having been on for at
    /// least `start`, from 0 to [`MAX_LOGICAL_TIME`].
    Edge {
        switch: Switch,
        start: u32,
        end: EdgeEnd,
    },
    /// Keeps going on and off for these times, from 1 to [`MAX_LOGICAL_TIME`].
    Timer { on: u32, off: u32 },
    /// A function that this library doesn't know. The radio turns it into
    /// [`Condition::None`].
    Unknown(String),
}

impl Condition {
    /// Whether any of its sources or switches is the one asked for.
    pub(crate) fn uses(
        &self,
        is_source: impl Fn(&Source) -> bool,
        is_switch: impl Fn(&Switch) -> bool,
    ) -> bool {
        match self {
            Condition::Number { source, .. } => is_source(source),
            Condition::Sources { first, second, .. } => is_source(first) || is_source(second),
            Condition::Switches { first, second, .. } => is_switch(first) || is_switch(second),
            Condition::Sticky { on, off } => is_switch(on) || is_switch(off),
            Condition::Edge { switch, .. } => is_switch(switch),
            Condition::None | Condition::Timer { .. } | Condition::Unknown(_) => false,
        }
    }

    fn parse(function: &str, values: &str) -> Condition {
        let values = split_values(values);
        let value = |index: usize| values.get(index).copied().unwrap_or_default();
        let source = |index| match value(index) {
            "" => Source::NONE,
            name => Source::parse(name),
        };
        let switch = |index| match value(index) {
            "" => Switch::NONE,
            name => Switch::parse(name),
        };
        let time = |index| value(index).parse().unwrap_or(0);
        if let Some(comparison) = Comparison::parse(function) {
            return Condition::Number {
                comparison,
                source: source(0),
                number: value(1).parse().unwrap_or(0),
            };
        }
        if let Some(comparison) = SourceComparison::parse(function) {
            return Condition::Sources {
                comparison,
                first: source(0),
                second: source(1),
            };
        }
        if let Some(combination) = Combination::parse(function) {
            return Condition::Switches {
                combination,
                first: switch(0),
                second: switch(1),
            };
        }
        match function {
            "" | "FUNC_NONE" => Condition::None,
            "FUNC_STICKY" => Condition::Sticky {
                on: switch(0),
                off: switch(1),
            },
            "FUNC_EDGE" => Condition::Edge {
                switch: switch(0),
                start: time(1),
                end: match value(2) {
                    "-" => EdgeEnd::Never,
                    "<" => EdgeEnd::AtOnce,
                    _ => EdgeEnd::Before(time(2)),
                },
            },
            "FUNC_TIMER" => Condition::Timer {
                on: time(0),
                off: time(1),
            },
            _ => Condition::Unknown(function.to_owned()),
        }
    }

    /// The function and values as in the file.
    fn code(&self) -> (&str, String) {
        match self {
            Condition::None => ("FUNC_NONE", "NONE,0".into()),
            Condition::Number {
                comparison,
                source,
                number,
            } => (comparison.code(), format!("{source},{number}")),
            Condition::Sources {
                comparison,
                first,
                second,
            } => (comparison.code(), format!("{first},{second}")),
            Condition::Switches {
                combination,
                first,
                second,
            } => (combination.code(), format!("{first},{second}")),
            Condition::Sticky { on, off } => ("FUNC_STICKY", format!("{on},{off}")),
            Condition::Edge { switch, start, end } => {
                let end = match end {
                    EdgeEnd::Before(end) => end.to_string(),
                    EdgeEnd::Never => "-".into(),
                    EdgeEnd::AtOnce => "<".into(),
                };
                ("FUNC_EDGE", format!("{switch},{start},{end}"))
            }
            Condition::Timer { on, off } => ("FUNC_TIMER", format!("{on},{off}")),
            Condition::Unknown(function) => (function, String::new()),
        }
    }

    pub(crate) fn sources(&self) -> Vec<&Source> {
        match self {
            Condition::Number { source, .. } => vec![source],
            Condition::Sources { first, second, .. } => vec![first, second],
            _ => Vec::new(),
        }
    }

    pub(crate) fn switches(&self) -> Vec<&Switch> {
        match self {
            Condition::Switches { first, second, .. } => vec![first, second],
            Condition::Sticky { on, off } => vec![on, off],
            Condition::Edge { switch, .. } => vec![switch],
            _ => Vec::new(),
        }
    }

    fn sources_mut(&mut self) -> Vec<&mut Source> {
        match self {
            Condition::Number { source, .. } => vec![source],
            Condition::Sources { first, second, .. } => vec![first, second],
            _ => Vec::new(),
        }
    }

    fn switches_mut(&mut self) -> Vec<&mut Switch> {
        match self {
            Condition::Switches { first, second, .. } => vec![first, second],
            Condition::Sticky { on, off } => vec![on, off],
            Condition::Edge { switch, .. } => vec![switch],
            _ => Vec::new(),
        }
    }

    fn check(&self, limits: &NumberLimits) -> Result<(), Error> {
        if !self.sources().iter().all(|source| source.is_writable()) {
            return Err(Error::BadValue("not a source"));
        }
        if !self.switches().iter().all(|switch| switch.is_writable()) {
            return Err(Error::BadValue("not a switch"));
        }
        let time = |time: u32, range: RangeInclusive<u32>, error| {
            if !range.contains(&time) {
                return Err(Error::BadValue(error));
            }
            if nearest_time(time) != time {
                return Err(Error::BadValue(
                    "the radio only has steps of 0.1 seconds up to 2 seconds, 0.5 up to a minute \
                     and 1 above that",
                ));
            }
            Ok(())
        };
        match self {
            Condition::Number {
                comparison,
                source,
                number,
            } if !number_range(*comparison, source, limits).contains(number) => Err(
                Error::BadValue("the number is outside what this source can be compared with"),
            ),
            Condition::Edge { start, end, .. } => {
                let error = "the shortest time must be from 0 to 175 seconds";
                time(*start, 0..=MAX_LOGICAL_TIME, error)?;
                if let EdgeEnd::Before(end) = end {
                    let error = "the longest time must be above the shortest one and up to 275 \
                                 seconds";
                    time(*end, start + 1..=MAX_EDGE_END, error)?;
                }
                Ok(())
            }
            Condition::Timer { on, off } => {
                let error = "a time must be from 0.1 to 175 seconds";
                time(*on, 1..=MAX_LOGICAL_TIME, error)?;
                time(*off, 1..=MAX_LOGICAL_TIME, error)
            }
            Condition::Unknown(_) => Err(Error::BadValue("not a function")),
            _ => Ok(()),
        }
    }

    /// Whether `saved` is what the radio makes of this when it saves it.
    fn is_after_saving(&self, saved: &Condition, radio: &RadioType) -> bool {
        if matches!(self, Condition::Unknown(_)) {
            return *saved == Condition::None;
        }
        let (ours, theirs) = (self.sources(), saved.sources());
        let sources = ours.len() == theirs.len()
            && ours
                .iter()
                .zip(theirs)
                .all(|(a, b)| source_after_saving(a, b, radio));
        let (ours, theirs) = (self.switches(), saved.switches());
        let switches = ours.len() == theirs.len()
            && ours
                .iter()
                .zip(theirs)
                .all(|(a, b)| switch_after_saving(a, b, radio));
        sources && switches && self.rest() == saved.rest()
    }

    /// The function with its numbers, as the radio writes them.
    fn rest(&self) -> (&str, Vec<i64>) {
        let time = |time: u32| i64::from(step_below(time));
        let numbers = match self {
            Condition::Number { number, .. } => vec![i64::from(*number)],
            Condition::Edge { start, end, .. } => {
                let end = match end {
                    EdgeEnd::Before(end) => time(*end),
                    EdgeEnd::Never => -1,
                    EdgeEnd::AtOnce => -2,
                };
                vec![time(*start), end]
            }
            Condition::Timer { on, off } => vec![time(*on), time(*off)],
            _ => Vec::new(),
        };
        (self.code().0, numbers)
    }
}

/// Splits at commas, but not at those in a name such as `lua(0,1)`.
pub(crate) fn split_values(text: &str) -> Vec<&str> {
    let mut depth = 0;
    text.split(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        c == ',' && depth <= 0
    })
    .collect()
}

fn step(time: u32) -> u32 {
    match time {
        0..20 => 1,
        20..600 => 5,
        _ => 10,
    }
}

fn step_below(time: u32) -> u32 {
    time - time % step(time)
}

/// The time nearest to this one that the radio can keep in a [`Condition`], in
/// tenths of a second. It has steps of 0.1 seconds up to 2 seconds, 0.5 up to a
/// minute and 1 above that.
pub fn nearest_time(time: u32) -> u32 {
    let below = step_below(time);
    let above = below.saturating_add(step(below));
    if time - below < above - time {
        below
    } else {
        above
    }
}

/// What the numbers in a model's logical switches depend on.
pub(crate) struct NumberLimits {
    pub variables: Vec<GlobalVariable>,
    /// The furthest that a channel goes, in percent.
    pub channel: i32,
    /// The furthest that a trim goes, in its own steps.
    pub trim: i32,
}

/// The numbers that the radio offers for a source.
pub(crate) fn number_range(
    comparison: Comparison,
    source: &Source,
    limits: &NumberLimits,
) -> RangeInclusive<i32> {
    /// More than this doesn't fit.
    const MOST: i32 = 30000;
    let (low, high) = match &source.kind {
        SourceKind::GlobalVariable(number) => match limits.variables.get(usize::from(*number)) {
            Some(variable) => variable.limits().into_inner(),
            None => (-MAX_GLOBAL_VALUE, MAX_GLOBAL_VALUE),
        },
        SourceKind::Channel(_) => (-limits.channel, limits.channel),
        SourceKind::Trim(_) => (-limits.trim, limits.trim),
        // Seconds. Just under nine hours.
        SourceKind::Timer(_) => (-32399, 32399),
        // Tenths of a volt.
        SourceKind::Battery => (0, 255),
        // Minutes since midnight.
        SourceKind::Clock => (0, 24 * 60 - 1),
        // In percent, but a script can give more than 100. For an unknown
        // source, the radio may offer less.
        SourceKind::Telemetry { .. } | SourceKind::ScriptOutput { .. } | SourceKind::Unknown(_) => {
            (-MOST, MOST)
        }
        _ => (-100, 100),
    };
    let furthest = (high - low).min(MOST);
    match comparison {
        Comparison::AbsoluteAbove | Comparison::AbsoluteBelow => 0..=high.max(0),
        Comparison::Change => -furthest..=furthest,
        Comparison::AbsoluteChange => 0..=furthest,
        _ => low..=high,
    }
}

/// Change one with
/// [`Model::edit_logical_switch`](crate::Model::edit_logical_switch).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LogicalSwitch {
    /// Counted from 1, as in [`SwitchKind::Logical`](crate::SwitchKind::Logical).
    pub number: u8,
    pub condition: Condition,
    /// Must be on too, unless it is `NONE`.
    pub and_switch: Switch,
    /// Comes on only after this many tenths of a second. [`Condition::Edge`]
    /// doesn't use it.
    pub delay: i32,
    /// Goes off again after this many tenths of a second. 0 is no limit.
    pub duration: i32,
    /// Whether the state is kept when the radio restarts. Only
    /// [`Condition::Sticky`] uses it.
    pub keeps_state: bool,
}

/// `number` counts from 1, but the file from 0.
pub(crate) fn entry(number: u8) -> Result<String, Error> {
    match number.checked_sub(1) {
        Some(index) if usize::from(index) < LOGICAL_SWITCHES => Ok(index.to_string()),
        _ => Err(Error::BadValue("a logical switch must be from L1 to L64")),
    }
}

impl LogicalSwitch {
    pub(crate) fn read(switches: &Reader, entry: &str, number: u8) -> LogicalSwitch {
        let text = |key| switches.get(&[entry, key]);
        let whole = |key| text(key).parse().unwrap_or(0);
        LogicalSwitch {
            number,
            condition: Condition::parse(&text("func"), &text("def")),
            and_switch: match text("andsw") {
                switch if switch.is_empty() => Switch::NONE,
                switch => Switch::parse(&switch),
            },
            delay: whole("delay"),
            duration: whole("duration"),
            keeps_state: whole("lsPersist") == 1,
        }
    }

    pub fn is_used(&self) -> bool {
        self.condition != Condition::None
    }
}

/// One change to one setting of a logical switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogicalSwitchEdit {
    Condition(Condition),
    AndSwitch(Switch),
    /// Up to 250.
    Delay(u32),
    /// Up to 250.
    Duration(u32),
    KeepsState(bool),
}

impl LogicalSwitchEdit {
    /// Changes one setting. A value that already means the same is left as it
    /// is written, even if it is out of range.
    pub(crate) fn apply(
        &self,
        switches: &mut Section,
        number: u8,
        limits: &NumberLimits,
    ) -> Result<(), Error> {
        let entry = entry(number)?;
        let now = LogicalSwitch::read(&switches.reader(), &entry, number);
        let time = |value: u32, now: i32| {
            let same = i64::from(value) == i64::from(now);
            if !same && value > MAX_TIME {
                return Err(Error::BadValue(
                    "a delay or duration must be from 0 to 25 seconds",
                ));
            }
            Ok((value.to_string(), same))
        };
        let (key, (value, same)) = match self {
            LogicalSwitchEdit::Condition(condition) => {
                if *condition != now.condition {
                    condition.check(limits)?;
                    let (function, values) = condition.code();
                    switches.set(&[&entry, "func"], function);
                    switches.set(&[&entry, "def"], &values);
                }
                return Ok(());
            }
            LogicalSwitchEdit::AndSwitch(switch) => {
                if !switch.is_writable() {
                    return Err(Error::BadValue("not a switch"));
                }
                ("andsw", (switch.to_string(), *switch == now.and_switch))
            }
            LogicalSwitchEdit::Delay(value) => ("delay", time(*value, now.delay)?),
            LogicalSwitchEdit::Duration(value) => ("duration", time(*value, now.duration)?),
            LogicalSwitchEdit::KeepsState(on) => {
                let value = if *on { "1" } else { "0" };
                ("lsPersist", (value.to_owned(), *on == now.keeps_state))
            }
        };
        if !same {
            switches.set(&[&entry, key], &value);
        }
        Ok(())
    }
}

/// Gives other numbers to the logical switches that one uses. All count from 1.
pub(crate) fn renumber(switches: &mut Section, entry: &str, number: impl Fn(u8) -> u8) {
    let now = LogicalSwitch::read(&switches.reader(), entry, 0);
    let mut new = now.clone();
    let mut used = new.condition.switches_mut();
    used.push(&mut new.and_switch);
    for switch in used {
        if let SwitchKind::Logical(own) = &mut switch.kind {
            *own = number(*own);
        }
    }
    for source in new.condition.sources_mut() {
        if let SourceKind::LogicalSwitch(own) = &mut source.kind {
            *own = number(*own);
        }
    }
    if new.condition != now.condition {
        switches.set(&[entry, "def"], &new.condition.code().1);
    }
    if new.and_switch != now.and_switch {
        switches.set(&[entry, "andsw"], &new.and_switch.to_string());
    }
}

/// Whether `saved` has what the radio makes of a logical switch of `sent` when
/// it saves it without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    let given = LogicalSwitch::read(&sent.reader(), entry, 0);
    let view = LogicalSwitch::read(&saved.reader(), entry, 0);
    given.condition.is_after_saving(&view.condition, radio)
        && switch_after_saving(&given.and_switch, &view.and_switch, radio)
        && (given.delay, given.duration, given.keeps_state)
            == (view.delay, view.duration, view.keeps_state)
}
