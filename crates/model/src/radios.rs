// SPDX-License-Identifier: GPL-3.0-or-later

//! The radios that the app knows. Everything that differs from one type of
//! radio to another is described here, once.

use crate::names::{Knob, Position, Switch, SwitchKind, SwitchLetter, TrimButton};
use crate::special_function::{Action, PlainAction};

/// How a switch is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchType {
    /// There is none, or it is turned off in the settings.
    None,
    /// Two positions, and it goes back up when it is let go.
    Toggle,
    TwoPositions,
    ThreePositions,
}

impl SwitchType {
    /// Reads a `type` from `switchConfig`.
    fn parse(text: &str) -> Option<SwitchType> {
        match text {
            "NONE" => Some(SwitchType::None),
            "TOGGLE" => Some(SwitchType::Toggle),
            "2POS" => Some(SwitchType::TwoPositions),
            "3POS" => Some(SwitchType::ThreePositions),
            _ => None,
        }
    }

    /// The positions from the top down.
    pub fn positions(self) -> &'static [Position] {
        match self {
            SwitchType::None => &[],
            SwitchType::Toggle | SwitchType::TwoPositions => &[Position::Up, Position::Down],
            SwitchType::ThreePositions => &[Position::Up, Position::Middle, Position::Down],
        }
    }
}

/// A knob or slider that a type of radio has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnobPlace {
    pub knob: Knob,
    /// The name on the radio.
    pub label: &'static str,
    /// It is there only if the settings turn it on.
    pub optional: bool,
}

const fn knob(knob: Knob, label: &'static str) -> KnobPlace {
    KnobPlace {
        knob,
        label,
        optional: false,
    }
}

/// A type of radio.
#[derive(Debug, PartialEq, Eq)]
pub struct RadioType {
    /// The name in `board` in `radio.yml`.
    pub board: &'static str,
    pub name: &'static str,
    /// The name without its maker.
    pub short_name: &'static str,
    /// From SA on. Their places here are their numbers in the simulator module.
    switches: &'static [SwitchType],
    /// Their places here are their numbers in the simulator module, after the
    /// four sticks.
    pub knobs: &'static [KnobPlace],
    pub trims: u8,
    /// How many buttons the model can set up, from SW1 on.
    pub buttons: u8,
    pub global_variables: u8,
    /// Whether special functions can run its lights.
    pub has_lights: bool,
    /// Whether special functions can turn off the speaker's amplifier.
    pub can_mute_amplifier: bool,
    /// Longest name of a model.
    pub model_name_bytes: usize,
    /// Longest name of a timer.
    pub timer_name_bytes: usize,
    /// The keys next to the screen, with their numbers in the simulator module.
    pub keys: &'static [(&'static str, u8)],
    /// The width and height of the screen.
    pub screen: (u16, u16),
    /// Where its simulator module can be downloaded.
    pub simulator_address: &'static str,
}

pub static T15: RadioType = RadioType {
    board: "t15",
    name: "Jumper T15",
    short_name: "T15",
    switches: &[
        SwitchType::ThreePositions,
        SwitchType::ThreePositions,
        SwitchType::ThreePositions,
        SwitchType::ThreePositions,
        SwitchType::TwoPositions,
        SwitchType::Toggle,
    ],
    knobs: &[knob(Knob::P1, "S1"), knob(Knob::P2, "S2")],
    trims: 4,
    buttons: 6,
    global_variables: 9,
    has_lights: false,
    can_mute_amplifier: true,
    model_name_bytes: 15,
    timer_name_bytes: 8,
    keys: &[
        ("EXIT", 1),
        ("PAGE", 4),
        ("Enter", 2),
        ("MDL", 11),
        ("SYS", 13),
        ("TELE", 12),
    ],
    screen: (480, 320),
    simulator_address: "https://sim.edgetx.org/edgetx-t15-simulator.wasm",
};

pub static TX16S_MK3: RadioType = RadioType {
    board: "tx16smk3",
    name: "RadioMaster TX16S MK3",
    short_name: "TX16S MK3",
    switches: &[
        SwitchType::ThreePositions,
        SwitchType::ThreePositions,
        SwitchType::ThreePositions,
        SwitchType::ThreePositions,
        SwitchType::ThreePositions,
        SwitchType::TwoPositions,
        SwitchType::ThreePositions,
        SwitchType::TwoPositions,
        // SI and SJ do nothing unless the settings turn them on.
        SwitchType::None,
        SwitchType::None,
    ],
    knobs: &[
        knob(Knob::P1, "S1"),
        knob(Knob::P2, "S2"),
        knob(Knob::SL1, "LS"),
        knob(Knob::SL2, "RS"),
        KnobPlace {
            knob: Knob::EXT1,
            label: "EXT1",
            optional: true,
        },
        KnobPlace {
            knob: Knob::EXT2,
            label: "EXT2",
            optional: true,
        },
    ],
    trims: 6,
    buttons: 6,
    global_variables: 15,
    has_lights: true,
    can_mute_amplifier: false,
    model_name_bytes: 15,
    timer_name_bytes: 8,
    keys: &[
        ("RTN", 1),
        ("PAGE<", 3),
        ("PAGE>", 4),
        ("Enter", 2),
        ("MDL", 11),
        ("SYS", 13),
        ("TELE", 12),
    ],
    screen: (800, 480),
    simulator_address: "https://sim.edgetx.org/edgetx-tx16smk3-simulator.wasm",
};

impl RadioType {
    /// Every radio that the app knows.
    pub const ALL: &'static [&'static RadioType] = &[&T15, &TX16S_MK3];

    pub fn for_board(board: &str) -> Option<&'static RadioType> {
        (Self::ALL.iter().copied()).find(|radio| radio.board == board)
    }

    /// How many switches the simulator module numbers.
    pub fn switch_count(&self) -> usize {
        self.switches.len()
    }

    pub fn has_switch(&self, switch: SwitchLetter) -> bool {
        (switch as usize) < self.switches.len()
    }

    pub fn knob(&self, knob: Knob) -> Option<&'static KnobPlace> {
        self.knobs.iter().find(|place| place.knob == knob)
    }
}

/// The controls of one radio: what its type has, as its settings say it is set
/// up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hardware {
    pub radio: &'static RadioType,
    /// Whether the settings let the radio lock its keys.
    pub has_key_lock: bool,
    switches: Vec<SwitchType>,
    knobs: Vec<Knob>,
}

impl Hardware {
    /// `switch_type` and `knob_type` give the `type` in the settings by the
    /// name in the file, if there is one.
    pub(crate) fn new(
        radio: &'static RadioType,
        switch_type: impl Fn(&str) -> Option<String>,
        knob_type: impl Fn(&str) -> Option<String>,
        has_key_lock: bool,
    ) -> Hardware {
        let switches = (SwitchLetter::ALL.iter().zip(radio.switches))
            .map(|(letter, built)| {
                let set = switch_type(&letter.to_string());
                set.and_then(|text| SwitchType::parse(&text))
                    .unwrap_or(*built)
            })
            .collect();
        let knobs = (radio.knobs.iter())
            .filter(|place| match knob_type(place.knob.code()).as_deref() {
                None | Some("") => !place.optional,
                Some(kind) => !kind.eq_ignore_ascii_case("none"),
            })
            .map(|place| place.knob)
            .collect();
        Hardware {
            radio,
            has_key_lock,
            switches,
            knobs,
        }
    }

    pub fn switch(&self, switch: SwitchLetter) -> SwitchType {
        (self.switches.get(switch as usize).copied()).unwrap_or(SwitchType::None)
    }

    /// The switches that there are, from SA on.
    pub fn switches(&self) -> impl Iterator<Item = SwitchLetter> {
        (SwitchLetter::ALL.into_iter()).filter(|letter| self.switch(*letter) != SwitchType::None)
    }

    /// Whether the radio has this function in its list. Keep one that it hasn't
    /// if a model has it already.
    pub fn offers(&self, action: &Action) -> bool {
        match action {
            Action::Plain(PlainAction::Test | PlainAction::RangeCheck | PlainAction::Bind)
            | Action::Unknown { .. } => false,
            Action::Plain(PlainAction::DisableAmplifier) => self.radio.can_mute_amplifier,
            Action::Plain(PlainAction::DisableKeys) => self.has_key_lock,
            Action::RunLights { .. } => self.radio.has_lights,
            Action::PressButton { .. } => self.radio.buttons > 0,
            _ => true,
        }
    }

    /// Whether a switch goes back up when it is let go.
    pub fn springs_back(&self, switch: SwitchLetter) -> bool {
        self.switch(switch) == SwitchType::Toggle
    }

    /// The knobs and sliders that there are, with their numbers.
    pub fn knobs(&self) -> impl Iterator<Item = (usize, &'static KnobPlace)> {
        (self.radio.knobs.iter().enumerate()).filter(|(_, place)| self.knobs.contains(&place.knob))
    }

    /// Every condition that this radio can offer, starting with none.
    pub fn switch_choices(&self) -> Vec<Switch> {
        let mut kinds = vec![SwitchKind::None];
        for letter in self.switches() {
            let positions = self.switch(letter).positions();
            kinds.extend((positions.iter()).map(|at| SwitchKind::Position(letter, *at)));
        }
        for number in 1..=self.radio.buttons {
            kinds.push(SwitchKind::Button { number, on: false });
            kinds.push(SwitchKind::Button { number, on: true });
        }
        for trim in 1..=self.radio.trims {
            kinds.extend([false, true].map(|up| SwitchKind::Trim(TrimButton { trim, up })));
        }
        kinds.extend((1..=64).map(SwitchKind::Logical));
        kinds.extend((0..=8).map(SwitchKind::FlightMode));
        kinds.push(SwitchKind::On);
        kinds.into_iter().map(Switch::from).collect()
    }
}
