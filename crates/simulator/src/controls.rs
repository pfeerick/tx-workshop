// SPDX-License-Identifier: GPL-3.0-or-later

//! The Jumper T15's controls, with the numbers that its module uses.

/// Sticks and knobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Analog {
    LeftStickAcross = 0,
    LeftStickUp = 1,
    RightStickUp = 2,
    RightStickAcross = 3,
    S1 = 4,
    S2 = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Key {
    Exit = 1,
    Enter = 2,
    Page = 4,
    Model = 11,
    Telemetry = 12,
    System = 13,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Switch {
    SA = 0,
    SB = 1,
    SC = 2,
    SD = 3,
    SE = 4,
    SF = 5,
}

/// Where the sticks, knobs and switches are. The default has the sticks and
/// knobs in the middle and the switches up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controls {
    analogs: [i16; 6],
    switches: [Position; 6],
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            analogs: [0; 6],
            switches: [Position::Up; 6],
        }
    }
}

impl Controls {
    pub fn analog(&self, input: Analog) -> i16 {
        self.analogs[input as usize]
    }

    /// `position` goes from -1024 to 1024.
    pub fn set_analog(&mut self, input: Analog, position: i16) {
        self.analogs[input as usize] = position.clamp(-1024, 1024);
    }

    pub fn switch(&self, switch: Switch) -> Position {
        self.switches[switch as usize]
    }

    pub fn set_switch(&mut self, switch: Switch, position: Position) {
        self.switches[switch as usize] = position;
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

/// Where a switch is. SE and SF have no middle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Position {
    Up = -1,
    Middle = 0,
    Down = 1,
}
