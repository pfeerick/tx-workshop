// SPDX-License-Identifier: GPL-3.0-or-later

//! The names that model files use for sources and switches.
//!
//! A name this library doesn't know is kept exactly as it is written.

use std::collections::HashMap;
use std::fmt;

use crate::radios::{RadioType, T15};

/// What is known about a name on one type of radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Available,
    /// Belongs to a control that the radio doesn't have. The radio replaces it
    /// with `NONE` when it next saves the model, so warn about it.
    Missing,
    /// Not a name this library knows. Show it as it is.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stick {
    Rudder,
    Elevator,
    Throttle,
    Aileron,
}

impl Stick {
    pub const ALL: [Stick; 4] = [
        Stick::Rudder,
        Stick::Elevator,
        Stick::Throttle,
        Stick::Aileron,
    ];

    fn code(self) -> &'static str {
        match self {
            Stick::Rudder => "Rud",
            Stick::Elevator => "Ele",
            Stick::Throttle => "Thr",
            Stick::Aileron => "Ail",
        }
    }

    /// The whole word. The radio writes sources with the short one.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Stick::Rudder => "Rudder",
            Stick::Elevator => "Elevator",
            Stick::Throttle => "Throttle",
            Stick::Aileron => "Aileron",
        }
    }
}

/// SA to SJ. No radio has them all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwitchLetter {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
}

impl SwitchLetter {
    pub const ALL: [SwitchLetter; 10] = [
        SwitchLetter::A,
        SwitchLetter::B,
        SwitchLetter::C,
        SwitchLetter::D,
        SwitchLetter::E,
        SwitchLetter::F,
        SwitchLetter::G,
        SwitchLetter::H,
        SwitchLetter::I,
        SwitchLetter::J,
    ];
}

/// The switch's name, such as `SA`.
impl fmt::Display for SwitchLetter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "S{self:?}")
    }
}

/// A knob or slider, by its name in the file. The radio can show another name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Knob {
    P1,
    P2,
    SL1,
    SL2,
    EXT1,
    EXT2,
}

impl Knob {
    const ALL: [Knob; 6] = [
        Knob::P1,
        Knob::P2,
        Knob::SL1,
        Knob::SL2,
        Knob::EXT1,
        Knob::EXT2,
    ];

    pub(crate) fn code(self) -> &'static str {
        match self {
            Knob::P1 => "P1",
            Knob::P2 => "P2",
            Knob::SL1 => "SL1",
            Knob::SL2 => "SL2",
            Knob::EXT1 => "EXT1",
            Knob::EXT2 => "EXT2",
        }
    }
}

/// The most trims and global variables that any radio has.
const MOST_TRIMS: u8 = 6;
pub(crate) const MOST_GLOBAL_VARIABLES: u8 = 15;

/// What a mix, a weight or an offset takes its value from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Source {
    /// Written as a `!` in front of the name.
    pub inverted: bool,
    pub kind: SourceKind,
}

/// Numbers are as in the file: inputs, channels, global variables and trainer
/// channels count from 0, everything else from 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SourceKind {
    None,
    Input(u8),
    Stick(Stick),
    Knob(Knob),
    Min,
    Max,
    Switch(SwitchLetter),
    /// SW1 to SW6.
    Button(u8),
    /// Which button of group 1 is on.
    ButtonGroup,
    Trim(u8),
    Channel(u8),
    GlobalVariable(u8),
    LogicalSwitch(u8),
    Trainer(u8),
    /// Helicopter swash.
    Cyclic(u8),
    Unknown(String),
}

impl From<SourceKind> for Source {
    fn from(kind: SourceKind) -> Self {
        Source {
            inverted: false,
            kind,
        }
    }
}

impl Source {
    pub const NONE: Source = Source {
        inverted: false,
        kind: SourceKind::None,
    };

    /// Reads a name from a file. This never fails: see [`SourceKind::Unknown`].
    pub fn parse(text: &str) -> Source {
        let (inverted, name) = split_inverted(text);
        Source {
            inverted,
            kind: SourceKind::parse(name),
        }
    }

    /// Reads a source used as a weight or offset, where older files can write
    /// `GV1` or `-GV1` for a global variable.
    pub(crate) fn parse_amount(text: &str) -> Source {
        let (inverted, name) = match text.strip_prefix('-') {
            Some(name) => (true, name),
            None => (false, text),
        };
        match name.strip_prefix("GV").and_then(|n| number(n, 1, 9)) {
            Some(n) => Source {
                inverted,
                kind: SourceKind::GlobalVariable(n - 1),
            },
            None => Source::parse(text),
        }
    }

    pub fn is_none(&self) -> bool {
        self.kind == SourceKind::None
    }

    pub fn support(&self, radio: &RadioType) -> Support {
        let available = match &self.kind {
            SourceKind::Switch(letter) => radio.has_switch(*letter),
            SourceKind::Knob(knob) => radio.knob(*knob).is_some(),
            SourceKind::Trim(number) => *number <= radio.trims,
            // What a radio does with one that it doesn't have isn't known.
            SourceKind::GlobalVariable(n) if *n >= radio.global_variables => {
                return Support::Unknown;
            }
            SourceKind::Unknown(name) => {
                let missing = missing_switch(name).is_some_and(str::is_empty)
                    || ["SL", "P", "T", "SW"]
                        .iter()
                        .any(|p| name.strip_prefix(p).is_some_and(is_index));
                if !missing {
                    return Support::Unknown;
                }
                false
            }
            _ => true,
        };
        if available {
            Support::Available
        } else {
            Support::Missing
        }
    }

    /// The name that the radio shows, such as `CH3` or `-GV1`. The radio has
    /// little pictures for inputs and trims, which are `I` and `Trim` here.
    ///
    /// [`SourceNames::label`] adds the name that the person gave it.
    pub fn label(&self, radio: &RadioType) -> String {
        let name = match &self.kind {
            SourceKind::None => "---".to_owned(),
            SourceKind::Input(n) => format!("I{:02}", n + 1),
            SourceKind::Stick(stick) => stick.code().to_owned(),
            SourceKind::Knob(knob) => (radio.knob(*knob))
                .map_or(knob.code(), |place| place.label)
                .to_owned(),
            SourceKind::Trainer(n) => format!("TR{}", n + 1),
            SourceKind::ButtonGroup => "GR1".to_owned(),
            SourceKind::Trim(n) => match trimmed_stick(*n) {
                Some(stick) => format!("Trim {}", stick.code()),
                None => self.kind.to_string(),
            },
            SourceKind::Channel(n) => format!("CH{}", n + 1),
            SourceKind::GlobalVariable(n) => format!("GV{}", n + 1),
            SourceKind::LogicalSwitch(n) => format!("L{n:02}"),
            SourceKind::Min
            | SourceKind::Max
            | SourceKind::Switch(_)
            | SourceKind::Button(_)
            | SourceKind::Cyclic(_)
            | SourceKind::Unknown(_) => self.kind.to_string(),
        };
        if self.inverted {
            format!("-{name}")
        } else {
            name
        }
    }

    pub(crate) fn is_writable(&self) -> bool {
        let name = self.to_string();
        Source::parse(&name) == *self && is_writable_name(&name)
    }
}

/// The names that a person gave to sources, such as `Roll` for an input.
/// The radio's settings have those of switches, knobs and sticks. A model has
/// the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceNames {
    /// It decides what the radio's own names are.
    radio: &'static RadioType,
    given: HashMap<SourceKind, String>,
}

/// No names, on a T15.
impl Default for SourceNames {
    fn default() -> Self {
        SourceNames::new(&T15, [])
    }
}

impl SourceNames {
    pub(crate) fn new(
        radio: &'static RadioType,
        names: impl IntoIterator<Item = (SourceKind, String)>,
    ) -> SourceNames {
        let mut all = SourceNames {
            radio,
            given: HashMap::new(),
        };
        all.extend(names);
        all
    }

    pub(crate) fn extend(&mut self, names: impl IntoIterator<Item = (SourceKind, String)>) {
        let named = names
            .into_iter()
            .filter(|(_, name)| !name.trim().is_empty());
        self.given.extend(named);
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(&SourceKind) -> bool) {
        self.given.retain(|source, _| keep(source));
    }

    pub fn get(&self, source: &SourceKind) -> Option<&str> {
        // A trim goes by the name of its stick, as on the radio.
        let stick = match source {
            SourceKind::Trim(number) => trimmed_stick(*number).map(SourceKind::Stick),
            _ => None,
        };
        let source = stick.as_ref().unwrap_or(source);
        self.given.get(source).map(String::as_str)
    }

    /// The source's own name, such as `-SA`.
    pub fn own_label(&self, source: &Source) -> String {
        source.label(self.radio)
    }

    /// Both names, such as `-SA Flp`, or only the source's own if the person
    /// gave it none.
    pub fn label(&self, source: &Source) -> String {
        match self.get(&source.kind) {
            Some(name) => format!("{} {name}", self.own_label(source)),
            None => self.own_label(source),
        }
    }

    /// The same for a condition, such as `!SA↓ Flp`.
    pub fn switch_label(&self, switch: &Switch) -> String {
        let source = match &switch.kind {
            SwitchKind::Position(letter, _) => Some(SourceKind::Switch(*letter)),
            SwitchKind::Button { number, .. } => Some(SourceKind::Button(*number)),
            SwitchKind::Trim(button) => Some(SourceKind::Trim(button.trim)),
            _ => None,
        };
        match source.and_then(|source| self.get(&source).map(str::to_owned)) {
            Some(name) => format!("{} {name}", switch.label()),
            None => switch.label(),
        }
    }
}

/// The stick that a trim, counted from 1, belongs to.
fn trimmed_stick(number: u8) -> Option<Stick> {
    Stick::ALL.get(usize::from(number).checked_sub(1)?).copied()
}

impl SourceKind {
    fn parse(name: &str) -> SourceKind {
        let numbered =
            |prefix: &str, low, high| name.strip_prefix(prefix).and_then(|n| number(n, low, high));
        let called = |prefix: &str, low, high| {
            name.strip_prefix(prefix)
                .and_then(|n| n.strip_prefix('('))
                .and_then(|n| n.strip_suffix(')'))
                .and_then(|n| number(n, low, high))
        };
        match name {
            "NONE" => return SourceKind::None,
            "MIN" => return SourceKind::Min,
            "MAX" => return SourceKind::Max,
            "GR1" => return SourceKind::ButtonGroup,
            _ => {}
        }
        if let Some(stick) = Stick::ALL.into_iter().find(|s| s.code() == name) {
            return SourceKind::Stick(stick);
        }
        if let Some((letter, "")) = switch_letter(name) {
            return SourceKind::Switch(letter);
        }
        if let Some(knob) = Knob::ALL.into_iter().find(|k| k.code() == name) {
            return SourceKind::Knob(knob);
        }
        numbered("I", 0, 31)
            .map(SourceKind::Input)
            .or_else(|| numbered("SW", 1, 6).map(SourceKind::Button))
            .or_else(|| numbered("T", 1, MOST_TRIMS).map(SourceKind::Trim))
            .or_else(|| numbered("CYC", 1, 3).map(SourceKind::Cyclic))
            .or_else(|| called("ch", 0, 31).map(SourceKind::Channel))
            .or_else(|| called("gv", 0, MOST_GLOBAL_VARIABLES - 1).map(SourceKind::GlobalVariable))
            .or_else(|| called("ls", 1, 64).map(SourceKind::LogicalSwitch))
            .or_else(|| called("tr", 0, 15).map(SourceKind::Trainer))
            .unwrap_or_else(|| SourceKind::Unknown(name.to_owned()))
    }
}

/// Writes the name as it is in a file.
impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.inverted {
            f.write_str("!")?;
        }
        self.kind.fmt(f)
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceKind::None => f.write_str("NONE"),
            SourceKind::Input(n) => write!(f, "I{n}"),
            SourceKind::Stick(stick) => f.write_str(stick.code()),
            SourceKind::Knob(knob) => f.write_str(knob.code()),
            SourceKind::Min => f.write_str("MIN"),
            SourceKind::Max => f.write_str("MAX"),
            SourceKind::Switch(letter) => letter.fmt(f),
            SourceKind::Button(n) => write!(f, "SW{n}"),
            SourceKind::ButtonGroup => f.write_str("GR1"),
            SourceKind::Trim(n) => write!(f, "T{n}"),
            SourceKind::Channel(n) => write!(f, "ch({n})"),
            SourceKind::GlobalVariable(n) => write!(f, "gv({n})"),
            SourceKind::LogicalSwitch(n) => write!(f, "ls({n})"),
            SourceKind::Trainer(n) => write!(f, "tr({n})"),
            SourceKind::Cyclic(n) => write!(f, "CYC{n}"),
            SourceKind::Unknown(name) => f.write_str(name),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Position {
    Up,
    Middle,
    Down,
}

/// One direction of a trim button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrimButton {
    /// Counted from 1, like the trim's own name.
    pub trim: u8,
    /// Up or right, and not down or left.
    pub up: bool,
}

impl TrimButton {
    fn parse(name: &str) -> Option<TrimButton> {
        (1..=MOST_TRIMS)
            .flat_map(|trim| [false, true].map(|up| TrimButton { trim, up }))
            .find(|button| button.to_string() == name)
    }

    fn label(self) -> String {
        let trim = match trimmed_stick(self.trim) {
            Some(stick) => stick.code().to_owned(),
            None => format!("T{}", self.trim),
        };
        format!("Trim {trim}{}", if self.up { '+' } else { '-' })
    }
}

/// Writes the name as it is in a file.
impl fmt::Display for TrimButton {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let stick = trimmed_stick(self.trim);
        match stick {
            Some(stick) => write!(f, "Trim{}", stick.code())?,
            None => write!(f, "TrimT{}", self.trim)?,
        }
        f.write_str(match (stick, self.up) {
            (Some(Stick::Rudder | Stick::Aileron), false) => "Left",
            (Some(Stick::Rudder | Stick::Aileron), true) => "Right",
            (_, false) => "Down",
            (_, true) => "Up",
        })
    }
}

/// The condition that turns a mix on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Switch {
    /// "Not", written as a `!` in front of the name.
    pub inverted: bool,
    pub kind: SwitchKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SwitchKind {
    /// No condition: the mix is always on.
    None,
    On,
    Position(SwitchLetter, Position),
    /// One of SW1 to SW6, counted from 1, while it is on or off.
    Button {
        number: u8,
        on: bool,
    },
    /// Counted from 1.
    Logical(u8),
    /// Counted from 0.
    FlightMode(u8),
    Trim(TrimButton),
    Unknown(String),
}

impl From<SwitchKind> for Switch {
    fn from(kind: SwitchKind) -> Self {
        Switch {
            inverted: false,
            kind,
        }
    }
}

impl Switch {
    pub const NONE: Switch = Switch {
        inverted: false,
        kind: SwitchKind::None,
    };

    /// Reads a name from a file. This never fails: see [`SwitchKind::Unknown`].
    pub fn parse(text: &str) -> Switch {
        let (inverted, name) = split_inverted(text);
        Switch {
            inverted,
            kind: SwitchKind::parse(name),
        }
    }

    pub fn is_none(&self) -> bool {
        self.kind == SwitchKind::None
    }

    pub fn support(&self, radio: &RadioType) -> Support {
        let name = match &self.kind {
            SwitchKind::Position(letter, _) if !radio.has_switch(*letter) => {
                return Support::Missing;
            }
            SwitchKind::Trim(button) if button.trim > radio.trims => return Support::Missing,
            SwitchKind::Unknown(name) => name,
            _ => return Support::Available,
        };
        let missing_button = || {
            let (number, state) = name.strip_prefix("SW")?.split_at_checked(1)?;
            Some(is_index(number) && matches!(state, "0" | "2"))
        };
        let missing_trim = || {
            let rest = name.strip_prefix("TrimT")?;
            Some(rest.starts_with(|c: char| c.is_ascii_digit()))
        };
        if missing_switch(name).is_some_and(|rest| matches!(rest, "0" | "1" | "2"))
            || missing_button().unwrap_or(false)
            || missing_trim().unwrap_or(false)
        {
            Support::Missing
        } else {
            Support::Unknown
        }
    }

    /// The name that the radio shows, such as `SA↓` or `!L03`.
    pub fn label(&self) -> String {
        let name = match &self.kind {
            SwitchKind::None => "None".to_owned(),
            SwitchKind::On => "ON".to_owned(),
            SwitchKind::Position(letter, position) => {
                let position = match position {
                    Position::Up => "↑",
                    Position::Middle => "-",
                    Position::Down => "↓",
                };
                format!("{letter}{position}")
            }
            SwitchKind::Button { number, on } => {
                format!("SW{number}{}", if *on { "↓" } else { "↑" })
            }
            SwitchKind::Trim(trim) => trim.label(),
            SwitchKind::Logical(n) => format!("L{n:02}"),
            kind => kind.to_string(),
        };
        if self.inverted {
            format!("!{name}")
        } else {
            name
        }
    }

    pub(crate) fn is_writable(&self) -> bool {
        let name = self.to_string();
        Switch::parse(&name) == *self && is_writable_name(&name)
    }
}

impl SwitchKind {
    fn parse(name: &str) -> SwitchKind {
        match name {
            "NONE" => return SwitchKind::None,
            "ON" => return SwitchKind::On,
            _ => {}
        }
        if let Some(trim) = TrimButton::parse(name) {
            return SwitchKind::Trim(trim);
        }
        if let Some((letter, position)) = switch_letter(name) {
            match position {
                "0" => return SwitchKind::Position(letter, Position::Up),
                "1" => return SwitchKind::Position(letter, Position::Middle),
                "2" => return SwitchKind::Position(letter, Position::Down),
                _ => {}
            }
        }
        if let Some((button, state)) = name.strip_prefix("SW").and_then(|n| n.split_at_checked(1))
            && let Some(number) = number(button, 1, 6)
        {
            match state {
                "0" => return SwitchKind::Button { number, on: false },
                "2" => return SwitchKind::Button { number, on: true },
                _ => {}
            }
        }
        name.strip_prefix("FM")
            .and_then(|n| number(n, 0, 8))
            .map(SwitchKind::FlightMode)
            .or_else(|| {
                name.strip_prefix('L')
                    .and_then(|n| number(n, 1, 64))
                    .map(SwitchKind::Logical)
            })
            .unwrap_or_else(|| SwitchKind::Unknown(name.to_owned()))
    }
}

/// Writes the name as it is in a file.
impl fmt::Display for Switch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.inverted {
            f.write_str("!")?;
        }
        self.kind.fmt(f)
    }
}

impl fmt::Display for SwitchKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SwitchKind::None => f.write_str("NONE"),
            SwitchKind::On => f.write_str("ON"),
            SwitchKind::Position(letter, position) => write!(f, "{letter}{}", *position as u8),
            SwitchKind::Button { number, on } => {
                write!(f, "SW{number}{}", if *on { 2 } else { 0 })
            }
            SwitchKind::Logical(n) => write!(f, "L{n}"),
            SwitchKind::FlightMode(n) => write!(f, "FM{n}"),
            SwitchKind::Trim(button) => button.fmt(f),
            SwitchKind::Unknown(name) => f.write_str(name),
        }
    }
}

fn split_inverted(text: &str) -> (bool, &str) {
    match text.strip_prefix('!') {
        Some(name) => (true, name),
        None => (false, text),
    }
}

/// Accepts only the form the radio writes, so that `I05` stays unknown and is
/// kept as it is.
fn number(text: &str, low: u8, high: u8) -> Option<u8> {
    let value: u8 = text.parse().ok()?;
    ((low..=high).contains(&value) && value.to_string() == text).then_some(value)
}

fn is_index(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) && !text.starts_with('0')
}

/// Splits `SA2` into the switch and what follows.
fn switch_letter(name: &str) -> Option<(SwitchLetter, &str)> {
    let mut rest = name.strip_prefix('S')?.chars();
    let index = match rest.next()? {
        letter @ 'A'..='J' => letter as usize - 'A' as usize,
        _ => return None,
    };
    Some((SwitchLetter::ALL[index], rest.as_str()))
}

/// Like [`switch_letter`], for switches that other radios have.
fn missing_switch(name: &str) -> Option<&str> {
    name.strip_prefix('S')?
        .strip_prefix(|c: char| ('K'..='Z').contains(&c))
}

fn is_writable_name(name: &str) -> bool {
    let bare = name.strip_prefix('!').unwrap_or(name);
    !bare.is_empty() && name.bytes().all(|b| b.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radios::Hardware;

    #[test]
    fn source_names_survive_a_round_trip() {
        for name in [
            "NONE", "I0", "!I31", "Rud", "Ele", "Thr", "!Ail", "P1", "P2", "MIN", "MAX", "SA",
            "SF", "SW1", "SW6", "GR1", "T1", "T4", "ch(0)", "!ch(31)", "gv(8)", "ls(64)", "tr(15)",
            "CYC3",
        ] {
            let source = Source::parse(name);
            assert_eq!(source.to_string(), name);
            assert_eq!(source.support(&T15), Support::Available, "{name}");
        }
        for name in [
            "tele(3)", "Tmr1", "I32", "I05", "ch(32)", "ls(0)", "", "x y",
        ] {
            let source = Source::parse(name);
            assert_eq!(source.to_string(), name);
            assert_eq!(source.support(&T15), Support::Unknown, "{name}");
        }
        for name in ["SL1", "P3", "!SG", "T5", "SW7"] {
            assert_eq!(
                Source::parse(name).support(&T15),
                Support::Missing,
                "{name}"
            );
        }
    }

    #[test]
    fn switch_names_survive_a_round_trip() {
        for switch in Hardware::new(&T15, |_| None, |_| None).switch_choices() {
            assert_eq!(Switch::parse(&switch.to_string()), switch);
            assert!(switch.is_writable());
        }
        assert_eq!(
            Switch::parse("!SA2"),
            Switch {
                inverted: true,
                kind: SwitchKind::Position(SwitchLetter::A, Position::Down)
            }
        );
        assert_eq!(
            Switch::parse("SW12").kind,
            SwitchKind::Button {
                number: 1,
                on: true
            }
        );
        for name in ["SG0", "TrimT5Down", "SW70"] {
            assert_eq!(
                Switch::parse(name).support(&T15),
                Support::Missing,
                "{name}"
            );
        }
        for name in ["SW11", "SA3", "L65", "FM9", "TELEMETRY"] {
            let switch = Switch::parse(name);
            assert_eq!(switch.support(&T15), Support::Unknown, "{name}");
            assert_eq!(switch.to_string(), name);
        }
    }

    #[test]
    fn old_global_variable_names() {
        assert_eq!(Source::parse_amount("GV1").to_string(), "gv(0)");
        assert_eq!(Source::parse_amount("-GV9").to_string(), "!gv(8)");
        assert_eq!(Source::parse_amount("!gv(2)").to_string(), "!gv(2)");
    }
}
