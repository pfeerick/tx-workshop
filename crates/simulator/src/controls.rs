// SPDX-License-Identifier: GPL-3.0-or-later

//! A radio's controls. The numbers are the module's own, and the ones after the
//! sticks and the first keys differ from one type of radio to another.

/// Sticks, knobs and sliders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Analog {
    LeftStickAcross,
    LeftStickUp,
    RightStickUp,
    RightStickAcross,
    /// A knob or slider, counted from 0.
    Knob(u8),
}

impl Analog {
    const STICKS: usize = 4;

    fn index(self) -> usize {
        match self {
            Analog::LeftStickAcross => 0,
            Analog::LeftStickUp => 1,
            Analog::RightStickUp => 2,
            Analog::RightStickAcross => 3,
            Analog::Knob(number) => Self::STICKS + usize::from(number),
        }
    }
}

/// A key next to the screen, by the module's number for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(pub u8);

impl Key {
    /// Goes back. It is called EXIT or RTN.
    pub const EXIT: Key = Key(1);
    pub const ENTER: Key = Key(2);
    pub const PREVIOUS_PAGE: Key = Key(3);
    pub const NEXT_PAGE: Key = Key(4);
    pub const SYSTEM: Key = Key(13);
}

/// A switch, counted from 0 for SA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Switch(pub u8);

/// Where the sticks, knobs and switches are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controls {
    analogs: Vec<i16>,
    switches: Vec<Position>,
}

impl Controls {
    /// The sticks and knobs in the middle and the switches up. The numbers of
    /// knobs and switches are those of the radio. Moving one that it doesn't
    /// have does nothing.
    pub fn new(knobs: usize, switches: usize) -> Self {
        Self {
            analogs: vec![0; Analog::STICKS + knobs],
            switches: vec![Position::Up; switches],
        }
    }

    pub fn analog(&self, input: Analog) -> i16 {
        self.analogs.get(input.index()).copied().unwrap_or(0)
    }

    /// `position` goes from -1024 to 1024.
    pub fn set_analog(&mut self, input: Analog, position: i16) {
        if let Some(analog) = self.analogs.get_mut(input.index()) {
            *analog = position.clamp(-1024, 1024);
        }
    }

    pub fn switch(&self, switch: Switch) -> Position {
        let position = self.switches.get(usize::from(switch.0)).copied();
        position.unwrap_or(Position::Up)
    }

    pub fn set_switch(&mut self, switch: Switch, position: Position) {
        if let Some(now) = self.switches.get_mut(usize::from(switch.0)) {
            *now = position;
        }
    }

    /// The positions as the module wants them, from 0 to 4096.
    pub(crate) fn raw_analogs(&self) -> impl Iterator<Item = u16> {
        self.analogs
            .iter()
            .map(|position| (2048 + 2 * i32::from(*position)) as u16)
    }

    pub(crate) fn raw_switches(&self) -> impl Iterator<Item = (i32, i32)> {
        (0..).zip(self.switches.iter().map(|position| *position as i32))
    }
}

/// Where a switch is. Some have no middle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Position {
    Up = -1,
    Middle = 0,
    Down = 1,
}
