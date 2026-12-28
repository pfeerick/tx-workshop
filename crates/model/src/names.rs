// SPDX-License-Identifier: GPL-3.0-or-later

//! The names that model files use for sources and switches.
//!
//! A name this library doesn't know is kept exactly as it is written.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::mixer_script::MOST_SCRIPTS;
use crate::radios::{RadioType, T15};
use crate::script_file::{SCRIPT_OUTPUTS, ScriptFile};

/// What is known about a name on one type of radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Available,
    /// Belongs to something that the radio doesn't have. The radio replaces it
    /// when it next saves the model, so warn about it. A control becomes
    /// `NONE`, but a global variable or a script's output becomes some other
    /// source.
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
    /// The wheel of a radio for cars.
    Steering,
    /// The trigger of a radio for cars.
    Trigger,
}

impl Stick {
    /// Those of a radio for aircraft.
    pub const ALL: [Stick; 4] = [
        Stick::Rudder,
        Stick::Elevator,
        Stick::Throttle,
        Stick::Aileron,
    ];

    /// Those of a radio for cars.
    pub const CAR: [Stick; 2] = [Stick::Steering, Stick::Trigger];

    fn code(self) -> &'static str {
        match self {
            Stick::Rudder => "Rud",
            Stick::Elevator => "Ele",
            Stick::Throttle => "Thr",
            Stick::Aileron => "Ail",
            Stick::Steering => "ST",
            Stick::Trigger => "TH",
        }
    }

    /// The whole word. The radio writes sources with the short one.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Stick::Rudder => "Rudder",
            Stick::Elevator => "Elevator",
            Stick::Throttle => "Throttle",
            Stick::Aileron => "Aileron",
            Stick::Steering => "Steering",
            Stick::Trigger => "Throttle",
        }
    }
}

/// SA to SR. No radio but the largest has them all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
}

impl SwitchLetter {
    pub const ALL: [SwitchLetter; 18] = [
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
        SwitchLetter::K,
        SwitchLetter::L,
        SwitchLetter::M,
        SwitchLetter::N,
        SwitchLetter::O,
        SwitchLetter::P,
        SwitchLetter::Q,
        SwitchLetter::R,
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
#[allow(non_camel_case_types)]
pub enum Knob {
    P1,
    P2,
    P3,
    P4,
    SL1,
    SL2,
    SL3,
    SL4,
    EXT1,
    EXT2,
    EXT3,
    EXT4,
    /// One direction of a small joystick.
    JSx,
    JSy,
}

impl Knob {
    const ALL: [Knob; 14] = [
        Knob::P1,
        Knob::P2,
        Knob::P3,
        Knob::P4,
        Knob::SL1,
        Knob::SL2,
        Knob::SL3,
        Knob::SL4,
        Knob::EXT1,
        Knob::EXT2,
        Knob::EXT3,
        Knob::EXT4,
        Knob::JSx,
        Knob::JSy,
    ];

    pub(crate) const fn code(self) -> &'static str {
        match self {
            Knob::P1 => "P1",
            Knob::P2 => "P2",
            Knob::P3 => "P3",
            Knob::P4 => "P4",
            Knob::SL1 => "SL1",
            Knob::SL2 => "SL2",
            Knob::SL3 => "SL3",
            Knob::SL4 => "SL4",
            Knob::EXT1 => "EXT1",
            Knob::EXT2 => "EXT2",
            Knob::EXT3 => "EXT3",
            Knob::EXT4 => "EXT4",
            Knob::JSx => "JSx",
            Knob::JSy => "JSy",
        }
    }
}

/// The most trims and global variables that any radio has.
pub(crate) const MOST_TRIMS: u8 = 8;
pub(crate) const MOST_GLOBAL_VARIABLES: u8 = 15;
/// The most buttons that any radio has.
const MOST_BUTTONS: u8 = 6;
/// The most switches that a radio can make from knobs and sliders.
const MOST_FLEX_SWITCHES: u8 = 2;
/// The positions of a knob that has fixed ones.
pub(crate) const KNOB_POSITIONS: u8 = 6;

/// What a mix, a weight or an offset takes its value from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Source {
    /// Written as a `!` in front of the name.
    pub inverted: bool,
    pub kind: SourceKind,
}

/// Numbers are as in the file: inputs, channels, global variables, trainer
/// channels, sensors and scripts count from 0, everything else from 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SourceKind {
    None,
    Input(u8),
    Stick(Stick),
    Knob(Knob),
    Min,
    Max,
    Switch(SwitchLetter),
    /// FL1 or FL2, a switch made from a knob or slider.
    FlexSwitch(u8),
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
    /// Tmr1 to Tmr3.
    Timer(u8),
    /// The radio's own battery.
    Battery,
    /// The time of day.
    Clock,
    Telemetry {
        sensor: u8,
        reading: Reading,
    },
    /// What a mixer script gives. Both count from 0. See
    /// [`MixerScript::sources`](crate::MixerScript::sources).
    ScriptOutput {
        script: u8,
        output: u8,
    },
    Unknown(String),
}

/// Which value of a telemetry sensor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reading {
    Now,
    Lowest,
    Highest,
}

impl Reading {
    fn sign(self) -> &'static str {
        match self {
            Reading::Now => "",
            Reading::Lowest => "-",
            Reading::Highest => "+",
        }
    }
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
        match name
            .strip_prefix("GV")
            .and_then(|n| number(n, 1, MOST_GLOBAL_VARIABLES))
        {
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
            SourceKind::Stick(stick) => radio.sticks.contains(stick),
            SourceKind::Knob(knob) => radio.knob(*knob).is_some(),
            SourceKind::FlexSwitch(number) => *number <= radio.flex_switches,
            SourceKind::Button(number) => *number <= radio.buttons,
            SourceKind::ButtonGroup => radio.buttons > 0,
            // Radios keep the names of trims that they don't have.
            SourceKind::Trim(number) if *number > radio.trims => return Support::Unknown,
            SourceKind::GlobalVariable(number) => *number < radio.global_variables,
            SourceKind::Telemetry { sensor, .. } => *sensor < radio.sensors,
            SourceKind::ScriptOutput { script, .. } => *script < radio.mixer_scripts(),
            SourceKind::Unknown(name) => {
                let missing = missing_switch(name).is_some_and(str::is_empty)
                    || ["SL", "P", "SW"]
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
        self.label_with(radio, |_, number| number)
    }

    fn label_with(&self, radio: &RadioType, renumber: impl Fn(Numbered, u32) -> u32) -> String {
        // Damaged files can have the highest number that there is.
        let after = |number: &u8| u32::from(*number) + 1;
        let name = match &self.kind {
            SourceKind::None => "---".to_owned(),
            SourceKind::Input(n) => format!("I{:02}", renumber(Numbered::Input, after(n))),
            SourceKind::Stick(stick) => stick.code().to_owned(),
            SourceKind::Knob(knob) => {
                let label = (radio.knob(*knob)).map_or(knob.code(), |place| place.label);
                // The radio tells them apart by a small picture.
                let is_a_switch_too = (SwitchLetter::ALL.into_iter())
                    .any(|letter| radio.has_switch(letter) && letter.to_string() == label);
                match is_a_switch_too {
                    true => format!("{label} (slider)"),
                    false => label.to_owned(),
                }
            }
            SourceKind::Trainer(n) => format!("TR{}", after(n)),
            SourceKind::ButtonGroup => "GR1".to_owned(),
            SourceKind::Trim(n) => match trimmed_stick(radio.sticks, *n) {
                Some(stick) => format!("Trim {}", stick.code()),
                None => format!("Trim T{n}"),
            },
            SourceKind::Channel(n) => format!("CH{}", after(n)),
            SourceKind::GlobalVariable(n) => {
                format!("GV{}", renumber(Numbered::GlobalVariable, after(n)))
            }
            SourceKind::LogicalSwitch(n) => {
                format!("L{:02}", renumber(Numbered::LogicalSwitch, (*n).into()))
            }
            SourceKind::Timer(n) => format!("Tmr{}", renumber(Numbered::Timer, (*n).into())),
            SourceKind::Battery => "Batt".to_owned(),
            SourceKind::Clock => "Time".to_owned(),
            SourceKind::Telemetry { sensor, reading } => {
                let sensor = renumber(Numbered::Sensor, after(sensor));
                format!("Sensor {sensor}{}", reading.sign())
            }
            // As on radios without colour, for a script that isn't there.
            SourceKind::ScriptOutput { script, output } => {
                let script = renumber(Numbered::Script, after(script));
                format!("LUA{script}{}", char::from(b'a' + output))
            }
            SourceKind::Min
            | SourceKind::Max
            | SourceKind::Switch(_)
            | SourceKind::FlexSwitch(_)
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

    /// What the radio leaves of a sensor that it doesn't have.
    pub(crate) fn is_empty(&self) -> bool {
        matches!(&self.kind, SourceKind::Unknown(name) if name.is_empty())
    }

    pub(crate) fn is_writable(&self) -> bool {
        let name = self.to_string();
        Source::parse(&name) == *self && is_writable_name(&name)
    }
}

/// The most telemetry sensors that a model can have on any radio.
pub(crate) const MOST_SENSORS: u8 = 99;

/// What a model has several of, so that other settings refer to one by its
/// number. The numbers here are as in the radio's own names, so I01 has 1 and
/// FM0 has 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Numbered {
    Input,
    Curve,
    FlightMode,
    GlobalVariable,
    LogicalSwitch,
    Timer,
    Sensor,
    Script,
}

impl Numbered {
    const ALL: [Numbered; 8] = [
        Numbered::Input,
        Numbered::Curve,
        Numbered::FlightMode,
        Numbered::GlobalVariable,
        Numbered::LogicalSwitch,
        Numbered::Timer,
        Numbered::Sensor,
        Numbered::Script,
    ];
}

/// The names that a person gave to sources, such as `Roll` for an input.
/// The radio's settings have those of switches, knobs and sticks. A model has
/// the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceNames {
    /// It decides what the radio's own names are.
    pub(crate) radio: &'static RadioType,
    given: HashMap<SourceKind, String>,
    /// The numbers that [`SourceNames::renumber`] changed.
    numbers: HashMap<(Numbered, u32), u32>,
    /// Those on the card, for the names of their outputs. `None` if they aren't
    /// known.
    pub(crate) script_files: Option<Arc<[ScriptFile]>>,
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
            numbers: HashMap::new(),
            script_files: None,
        };
        all.extend(names);
        all
    }

    /// Only the radio's own names.
    pub fn own(radio: &'static RadioType) -> SourceNames {
        SourceNames::new(radio, [])
    }

    /// Puts other numbers in the radio's own names. To compare two models in
    /// which a thing has different numbers, give it the same one in both.
    pub fn renumber(&mut self, number: impl Fn(Numbered, u32) -> u32) {
        let all = (Numbered::ALL.into_iter())
            .flat_map(|what| (0..=u32::from(u8::MAX)).map(move |old| (what, old)));
        let changed = all.filter_map(|(what, old)| {
            let new = number(what, old);
            (new != old).then_some(((what, old), new))
        });
        self.numbers = changed.collect();
    }

    /// The number to show for one of these.
    pub fn number(&self, what: Numbered, number: u32) -> u32 {
        let changed = self.numbers.get(&(what, number));
        changed.copied().unwrap_or(number)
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
        let named_as = match source {
            SourceKind::Trim(number) => {
                trimmed_stick(self.radio.sticks, *number).map(SourceKind::Stick)
            }
            SourceKind::Telemetry { sensor, .. } => Some(SourceKind::Telemetry {
                sensor: *sensor,
                reading: Reading::Now,
            }),
            _ => None,
        };
        let source = named_as.as_ref().unwrap_or(source);
        self.given.get(source).map(String::as_str)
    }

    /// The source's own name, such as `-SA`.
    pub fn own_label(&self, source: &Source) -> String {
        source.label_with(self.radio, |what, number| self.number(what, number))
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
            SwitchKind::FlexPosition { number, .. } => Some(SourceKind::FlexSwitch(*number)),
            SwitchKind::KnobPosition { knob, .. } => (self.radio.knobs)
                .get(usize::from(*knob))
                .map(|place| SourceKind::Knob(place.knob)),
            SwitchKind::Trim(button) => Some(SourceKind::Trim(button.trim)),
            SwitchKind::Sensor(number) => Some(SourceKind::Telemetry {
                sensor: number.wrapping_sub(1),
                reading: Reading::Now,
            }),
            _ => None,
        };
        let own = switch.label_with(self.radio, |what, number| self.number(what, number));
        match source.and_then(|source| self.get(&source).map(str::to_owned)) {
            Some(name) => format!("{own} {name}"),
            None => own,
        }
    }
}

/// Which of a radio's sticks a trim, counted from 1, belongs to.
fn trimmed_stick(sticks: &[Stick], number: u8) -> Option<Stick> {
    sticks.get(usize::from(number).checked_sub(1)?).copied()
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
            "TX_VOLTAGE" => return SourceKind::Battery,
            "TX_TIME" => return SourceKind::Clock,
            _ => {}
        }
        let mut sticks = Stick::ALL.into_iter().chain(Stick::CAR);
        if let Some(stick) = sticks.find(|stick| stick.code() == name) {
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
            .or_else(|| numbered("SW", 1, MOST_BUTTONS).map(SourceKind::Button))
            .or_else(|| numbered("FL", 1, MOST_FLEX_SWITCHES).map(SourceKind::FlexSwitch))
            .or_else(|| numbered("T", 1, MOST_TRIMS).map(SourceKind::Trim))
            .or_else(|| numbered("CYC", 1, 3).map(SourceKind::Cyclic))
            .or_else(|| called("ch", 0, 31).map(SourceKind::Channel))
            .or_else(|| called("gv", 0, MOST_GLOBAL_VARIABLES - 1).map(SourceKind::GlobalVariable))
            .or_else(|| called("ls", 1, 64).map(SourceKind::LogicalSwitch))
            .or_else(|| called("tr", 0, 15).map(SourceKind::Trainer))
            .or_else(|| numbered("Tmr", 1, 3).map(SourceKind::Timer))
            .or_else(|| {
                let readings = [Reading::Now, Reading::Lowest, Reading::Highest];
                readings.into_iter().find_map(|reading| {
                    let sensor = name.strip_prefix("tele(")?.strip_prefix(reading.sign())?;
                    let sensor = number(sensor.strip_suffix(')')?, 0, MOST_SENSORS - 1)?;
                    Some(SourceKind::Telemetry { sensor, reading })
                })
            })
            .or_else(|| {
                let (script, output) = name.strip_prefix("lua(")?.split_once(',')?;
                Some(SourceKind::ScriptOutput {
                    script: number(script, 0, MOST_SCRIPTS - 1)?,
                    output: number(output.strip_suffix(')')?, 0, SCRIPT_OUTPUTS - 1)?,
                })
            })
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
            SourceKind::FlexSwitch(n) => write!(f, "FL{n}"),
            SourceKind::Button(n) => write!(f, "SW{n}"),
            SourceKind::ButtonGroup => f.write_str("GR1"),
            SourceKind::Trim(n) => write!(f, "T{n}"),
            SourceKind::Channel(n) => write!(f, "ch({n})"),
            SourceKind::GlobalVariable(n) => write!(f, "gv({n})"),
            SourceKind::LogicalSwitch(n) => write!(f, "ls({n})"),
            SourceKind::Trainer(n) => write!(f, "tr({n})"),
            SourceKind::Cyclic(n) => write!(f, "CYC{n}"),
            SourceKind::Timer(n) => write!(f, "Tmr{n}"),
            SourceKind::Battery => f.write_str("TX_VOLTAGE"),
            SourceKind::Clock => f.write_str("TX_TIME"),
            SourceKind::Telemetry { sensor, reading } => {
                write!(f, "tele({}{sensor})", reading.sign())
            }
            SourceKind::ScriptOutput { script, output } => write!(f, "lua({script},{output})"),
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

impl Position {
    fn parse(text: &str) -> Option<Position> {
        match text {
            "0" => Some(Position::Up),
            "1" => Some(Position::Middle),
            "2" => Some(Position::Down),
            _ => None,
        }
    }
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

    fn label(self, sticks: &[Stick]) -> String {
        let trim = match trimmed_stick(sticks, self.trim) {
            Some(stick) => stick.code().to_owned(),
            None => format!("T{}", self.trim),
        };
        format!("Trim {trim}{}", if self.up { '+' } else { '-' })
    }
}

/// Writes the name as it is in a file.
impl fmt::Display for TrimButton {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Radios for cars use these names too.
        let stick = trimmed_stick(&Stick::ALL, self.trim);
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
    /// A position of FL1 or FL2, a switch made from a knob or slider.
    FlexPosition {
        number: u8,
        position: Position,
    },
    /// One of the six positions of a knob that has fixed ones. The knob's
    /// number is its place in [`RadioType::knobs`], and both count from 0.
    KnobPosition {
        knob: u8,
        position: u8,
    },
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
    /// For a moment, each time a model starts and after a flight reset. The radio
    /// offers it only for special and global functions.
    Once,
    /// While telemetry comes in.
    Telemetry,
    /// While the radio is in use: until a second or two after the last key, stick,
    /// switch or touch.
    Activity,
    /// While a trainer signal comes in.
    Trainer,
    /// Until a telemetry sensor, counted from 1, is lost. It is also on before
    /// any value has come in.
    Sensor(u8),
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
            SwitchKind::FlexPosition { number, .. } if *number > radio.flex_switches => {
                return Support::Missing;
            }
            // Radios keep these names whatever knobs they have.
            SwitchKind::KnobPosition { knob, .. } if usize::from(*knob) >= radio.knobs.len() => {
                return Support::Unknown;
            }
            SwitchKind::Button { number, .. } if *number > radio.buttons => {
                return Support::Missing;
            }
            SwitchKind::Trim(button) if button.trim > radio.trims => return Support::Unknown,
            SwitchKind::Sensor(number) if *number > radio.sensors => return Support::Missing,
            SwitchKind::Unknown(name) => name,
            _ => return Support::Available,
        };
        let missing_button = || {
            let (number, state) = name.strip_prefix("SW")?.split_at_checked(1)?;
            Some(is_index(number) && matches!(state, "0" | "2"))
        };
        if missing_switch(name).is_some_and(|rest| matches!(rest, "0" | "1" | "2"))
            || missing_button().unwrap_or(false)
        {
            Support::Missing
        } else {
            Support::Unknown
        }
    }

    /// The name that the radio shows, such as `SA↓` or `!L03`. This is for a T15.
    /// Use [`SourceNames::switch_label`] for other radios.
    pub fn label(&self) -> String {
        self.label_with(&T15, |_, number| number)
    }

    fn label_with(&self, radio: &RadioType, renumber: impl Fn(Numbered, u32) -> u32) -> String {
        let place = |what, number: u8| renumber(what, u32::from(number));
        let arrow = |position: &Position| match position {
            Position::Up => "↑",
            Position::Middle => "-",
            Position::Down => "↓",
        };
        let name = match &self.kind {
            SwitchKind::None => "None".to_owned(),
            SwitchKind::On => "ON".to_owned(),
            SwitchKind::Position(letter, position) => {
                format!("{letter}{}", arrow(position))
            }
            SwitchKind::FlexPosition { number, position } => {
                format!("FL{number}{}", arrow(position))
            }
            SwitchKind::KnobPosition { knob, position } => {
                match radio.knobs.get(usize::from(*knob)) {
                    Some(place) => format!("{} {}", place.label, position + 1),
                    None => self.kind.to_string(),
                }
            }
            SwitchKind::Button { number, on } => {
                format!("SW{number}{}", if *on { "↓" } else { "↑" })
            }
            SwitchKind::Trim(trim) => trim.label(radio.sticks),
            SwitchKind::Logical(n) => format!("L{:02}", place(Numbered::LogicalSwitch, *n)),
            SwitchKind::FlightMode(n) => format!("FM{}", place(Numbered::FlightMode, *n)),
            // The radio's own words, with what they mean.
            SwitchKind::Once => "One (at start)".to_owned(),
            SwitchKind::Telemetry => "Telemetry".to_owned(),
            SwitchKind::Activity => "Act (radio in use)".to_owned(),
            SwitchKind::Trainer => "Trn (trainer signal)".to_owned(),
            SwitchKind::Sensor(n) => format!("Sensor {}", place(Numbered::Sensor, *n)),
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

    /// Whether a global function can have it.
    pub(crate) fn can_be_global(&self) -> bool {
        !matches!(self.kind, SwitchKind::Unknown(_))
            && !self.kind.is_of_a_model()
            && (!self.inverted || self.kind.has_opposite())
    }
}

impl SwitchKind {
    /// Whether the radio offers the opposite of it. If not, turn "not" off when a
    /// person chooses this.
    pub fn has_opposite(&self) -> bool {
        !matches!(self, SwitchKind::None | SwitchKind::On | SwitchKind::Once)
    }

    /// Whether it follows whichever model is selected.
    pub(crate) fn is_of_a_model(&self) -> bool {
        matches!(
            self,
            SwitchKind::Button { .. }
                | SwitchKind::Logical(_)
                | SwitchKind::FlightMode(_)
                | SwitchKind::Sensor(_)
        )
    }

    fn parse(name: &str) -> SwitchKind {
        match name {
            "NONE" => return SwitchKind::None,
            "ON" => return SwitchKind::On,
            "ONE" => return SwitchKind::Once,
            "TELEMETRY_STREAMING" => return SwitchKind::Telemetry,
            "RADIO_ACTIVITY" => return SwitchKind::Activity,
            "TRAINER_CONNECTED" => return SwitchKind::Trainer,
            _ => {}
        }
        if let Some(trim) = TrimButton::parse(name) {
            return SwitchKind::Trim(trim);
        }
        if let Some((letter, position)) = switch_letter(name)
            && let Some(position) = Position::parse(position)
        {
            return SwitchKind::Position(letter, position);
        }
        // Such as SW12, FL12 and 6P12.
        let numbered = |prefix, low, high| {
            let (index, state) = name.strip_prefix(prefix)?.split_at_checked(1)?;
            Some((number(index, low, high)?, state))
        };
        match numbered("SW", 1, MOST_BUTTONS) {
            Some((number, "0")) => return SwitchKind::Button { number, on: false },
            Some((number, "2")) => return SwitchKind::Button { number, on: true },
            _ => {}
        }
        if let Some((number, state)) = numbered("FL", 1, MOST_FLEX_SWITCHES)
            && let Some(position) = Position::parse(state)
        {
            return SwitchKind::FlexPosition { number, position };
        }
        if let Some((knob, state)) = numbered("6P", 0, 9)
            && let Some(position) = number(state, 0, KNOB_POSITIONS - 1)
        {
            return SwitchKind::KnobPosition { knob, position };
        }
        name.strip_prefix("FM")
            .and_then(|n| number(n, 0, 8))
            .map(SwitchKind::FlightMode)
            .or_else(|| {
                name.strip_prefix('L')
                    .and_then(|n| number(n, 1, 64))
                    .map(SwitchKind::Logical)
            })
            .or_else(|| {
                name.strip_prefix('T')
                    .and_then(|n| number(n, 1, MOST_SENSORS))
                    .map(SwitchKind::Sensor)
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
            SwitchKind::FlexPosition { number, position } => {
                write!(f, "FL{number}{}", *position as u8)
            }
            SwitchKind::KnobPosition { knob, position } => write!(f, "6P{knob}{position}"),
            SwitchKind::Button { number, on } => {
                write!(f, "SW{number}{}", if *on { 2 } else { 0 })
            }
            SwitchKind::Logical(n) => write!(f, "L{n}"),
            SwitchKind::FlightMode(n) => write!(f, "FM{n}"),
            SwitchKind::Trim(button) => button.fmt(f),
            SwitchKind::Once => f.write_str("ONE"),
            SwitchKind::Telemetry => f.write_str("TELEMETRY_STREAMING"),
            SwitchKind::Activity => f.write_str("RADIO_ACTIVITY"),
            SwitchKind::Trainer => f.write_str("TRAINER_CONNECTED"),
            SwitchKind::Sensor(n) => write!(f, "T{n}"),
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
        letter @ 'A'..='R' => letter as usize - 'A' as usize,
        _ => return None,
    };
    Some((SwitchLetter::ALL[index], rest.as_str()))
}

/// Like [`switch_letter`], for switches that other radios have.
fn missing_switch(name: &str) -> Option<&str> {
    name.strip_prefix('S')?
        .strip_prefix(|c: char| ('S'..='Z').contains(&c))
}

fn is_writable_name(name: &str) -> bool {
    let bare = name.strip_prefix('!').unwrap_or(name);
    !bare.is_empty() && name.bytes().all(|b| b.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radios::{Hardware, OtherSettings};

    #[test]
    fn numbers_of_damaged_files_have_a_label() {
        let radio = RadioType::for_board("tx16smk3").unwrap();
        let sensor = SourceKind::Telemetry {
            sensor: u8::MAX,
            reading: Reading::Now,
        };
        let label = |kind: SourceKind| {
            let inverted = false;
            Source { kind, inverted }.label(radio)
        };
        assert_eq!(label(SourceKind::Input(u8::MAX)), "I256");
        assert_eq!(label(SourceKind::Channel(u8::MAX)), "CH256");
        assert_eq!(label(sensor), "Sensor 256");
    }

    #[test]
    fn source_names_survive_a_round_trip() {
        for name in [
            "Tmr1",
            "!Tmr3",
            "TX_VOLTAGE",
            "TX_TIME",
            "tele(0)",
            "tele(-7)",
            "!tele(+59)",
            "NONE",
            "I0",
            "!I31",
            "Rud",
            "Ele",
            "Thr",
            "!Ail",
            "P1",
            "P2",
            "MIN",
            "MAX",
            "SA",
            "SF",
            "SW1",
            "SW6",
            "GR1",
            "T1",
            "T4",
            "ch(0)",
            "!ch(31)",
            "gv(8)",
            "ls(64)",
            "tr(15)",
            "CYC3",
        ] {
            let source = Source::parse(name);
            assert_eq!(source.to_string(), name);
            assert_eq!(source.support(&T15), Support::Available, "{name}");
        }
        for name in [
            "tele(99)", "tele(*1)", "Tmr4", "I32", "I05", "ch(32)", "ls(0)", "", "x y",
        ] {
            let source = Source::parse(name);
            assert_eq!(source.to_string(), name);
            assert_eq!(source.support(&T15), Support::Unknown, "{name}");
        }
        for name in ["SL1", "P3", "!SG", "SW7", "EXT1", "gv(9)"] {
            assert_eq!(
                Source::parse(name).support(&T15),
                Support::Missing,
                "{name}"
            );
        }
    }

    #[test]
    fn switch_names_survive_a_round_trip() {
        for switch in Hardware::new(&T15, |_, _, _| None, OtherSettings::default()).switch_choices()
        {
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
        for name in ["SG0", "SI2", "SW70"] {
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
    fn every_radio_has_its_own_controls() {
        for radio in RadioType::ALL {
            // With everything turned on that a radio can have.
            let set = |list: &str, name: &str, _: &str| {
                let value = match (list, name) {
                    ("switchConfig", _) => "3POS",
                    ("potsConfig", _) => "multipos_switch",
                    _ => "EXT1",
                };
                Some(value.to_owned())
            };
            let hardware = Hardware::new(radio, set, OtherSettings::default());
            for switch in hardware.switch_choices() {
                let name = switch.to_string();
                assert_eq!(Switch::parse(&name), switch);
                assert_eq!(switch.support(radio), Support::Available, "{name}");
                assert!(switch.is_writable());
            }
            let model = crate::Model::from_bytes("model1.yml", Vec::new());
            for source in model.source_choices(&hardware) {
                let name = source.to_string();
                assert_eq!(Source::parse(&name), source);
                assert_eq!(source.support(radio), Support::Available, "{name}");
                assert!(source.is_writable());
            }
        }
    }

    /// What the simulated radios made of these names when they saved a model
    /// (2026-12-27).
    #[test]
    fn names_of_other_radios() {
        let find = |board| {
            let mut all = RadioType::ALL.iter();
            *all.find(|radio| radio.board == board).unwrap()
        };
        for (board, missing) in [
            ("nb4p", "Rud P3 SF SW1 GR1 gv(12)"),
            ("c14", "ST P3 SK FL1 SW1 GR1"),
            ("pa01", "ST P1 SW5 FL1"),
            ("pl18", "SL3 EXT3 SW1 GR1"),
            ("t22", "P3 EXT3 JSx SR FL1"),
            ("tx16s", "SL3 SK SW1 GR1 gv(12)"),
            ("tx16smk3", "P3 EXT3 JSx SK"),
            ("gx12", "SW7 P3 FL1 gv(9) gv(14) tele(40)"),
            ("n14", "P3 SW1 FL1 tele(40)"),
            ("x7access", "SE SG gv(9)"),
            ("x9d+2019", "P3 SW1 gv(9)"),
            ("commando8", "P1 SE SL1 tele(59)"),
            ("mt12", "Rud SE gv(9)"),
        ] {
            for name in missing.split(' ') {
                let support = Source::parse(name).support(find(board));
                assert_eq!(support, Support::Missing, "{name} on {board}");
            }
        }
        for (board, kept) in [
            ("nb4p", "ST TH P2 T2"),
            ("pl18", "T8 SL2 P3"),
            ("t22", "SK SL SL3 SL4 tele(70)"),
            ("tx16s", "FL1 EXT4"),
            ("gx12", "SA SD SH SW6 SL2 gv(8) tele(39)"),
            ("n14", "gv(14) SL1 SF"),
            ("x7access", "SD SF SH"),
            ("x9d+2019", "tele(59) SL1 SI"),
            ("x9e", "P3 SL4 SR"),
            ("mt12", "FL1 P3 T5 ST"),
        ] {
            for name in kept.split(' ') {
                let support = Source::parse(name).support(find(board));
                assert_eq!(support, Support::Available, "{name} on {board}");
            }
        }
        let support = |name, board| Switch::parse(name).support(find(board));
        assert_eq!(support("TrimT7Up", "pl18"), Support::Available);
        assert_eq!(support("TrimT7Up", "t22"), Support::Unknown);
        assert_eq!(support("FL10", "t22"), Support::Missing);
        assert_eq!(support("SW52", "pa01"), Support::Missing);
        assert_eq!(support("6P15", "tx16s"), Support::Available);
        assert_eq!(support("6P16", "tx16s"), Support::Unknown);
        assert_eq!(support("6P80", "t15"), Support::Unknown);
    }

    #[test]
    fn labels_can_have_other_numbers() {
        let mut names = SourceNames::new(&T15, [(SourceKind::Input(2), "Roll".into())]);
        names.renumber(|what, number| match (what, number) {
            (Numbered::Input, 3) => 1000,
            (Numbered::LogicalSwitch, 1) => 5,
            (Numbered::FlightMode, 0) => 8,
            (Numbered::Sensor, 2) => 1,
            (Numbered::Script, 1) => 2,
            (_, number) => number,
        });
        for (source, label) in [
            ("!I2", "-I1000 Roll"),
            ("I3", "I04"),
            ("ls(1)", "L05"),
            ("tele(+1)", "Sensor 1+"),
            ("lua(0,1)", "LUA2b"),
            ("Tmr1", "Tmr1"),
        ] {
            assert_eq!(names.label(&Source::parse(source)), label);
        }
        for (switch, label) in [("!L1", "!L05"), ("FM0", "FM8"), ("T2", "Sensor 1")] {
            assert_eq!(names.switch_label(&Switch::parse(switch)), label);
        }
        assert_eq!(names.number(Numbered::Input, 3), 1000);
        assert_eq!(names.number(Numbered::Curve, 3), 3);
    }

    #[test]
    fn labels_follow_the_radio() {
        let find = |board| {
            let mut all = RadioType::ALL.iter();
            SourceNames::new(all.find(|radio| radio.board == board).unwrap(), [])
        };
        let car = find("nb4p");
        assert_eq!(car.label(&Source::parse("T2")), "Trim TH");
        assert_eq!(car.switch_label(&Switch::parse("TrimRudLeft")), "Trim ST-");
        assert_eq!(car.label(&Source::parse("P1")), "VR1L");
        let large = find("tx16s");
        assert_eq!(large.label(&Source::parse("P3")), "S2");
        assert_eq!(large.switch_label(&Switch::parse("!6P15")), "!6POS 6");
        assert_eq!(large.switch_label(&Switch::parse("FL12")), "FL1↓");
    }

    #[test]
    fn old_global_variable_names() {
        assert_eq!(Source::parse_amount("GV1").to_string(), "gv(0)");
        assert_eq!(Source::parse_amount("-GV9").to_string(), "!gv(8)");
        assert_eq!(Source::parse_amount("!gv(2)").to_string(), "!gv(2)");
    }
}
