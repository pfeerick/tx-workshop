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
    /// The wheel of a radio for cars, which has no sticks.
    Steering,
    /// The trigger of a radio for cars.
    Trigger,
    /// A knob or slider, counted from 0.
    Knob(u8),
}

impl Analog {
    const STICKS: &[Analog] = &[
        Analog::LeftStickAcross,
        Analog::LeftStickUp,
        Analog::RightStickUp,
        Analog::RightStickAcross,
    ];
    const CAR: &[Analog] = &[Analog::Steering, Analog::Trigger];

    /// The number of the trim next to this control, counted from 0. Knobs have
    /// none, and some radios have more trims that belong to no control.
    pub fn trim(self) -> Option<u8> {
        let place = |all: &[Analog]| all.iter().position(|input| *input == self);
        let trim = place(Self::STICKS).or_else(|| place(Self::CAR))?;
        Some(trim as u8)
    }
}

/// How far to turn a knob that has six fixed positions, for one of them counted
/// from 0. This is the middle of what the radio takes for that position.
pub fn fixed_position(position: u8) -> i16 {
    let position = i16::from(position.min(5));
    (2 * position + 1) * 1024 / 6 - 1024
}

/// Which of its six positions such a knob is at.
pub fn position_of(turned: i16) -> u8 {
    ((i32::from(turned.clamp(-1024, 1024)) + 1024) * 6 / 2048).min(5) as u8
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

/// One of the two buttons of a trim. Trims are counted from 0 for T1. The first
/// ones belong to the sticks, or to a car's wheel and trigger, see
/// [`Analog::trim`]. The others belong to no control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrimButton {
    pub trim: u8,
    /// The button that raises the trim: up, or right.
    pub up: bool,
}

impl TrimButton {
    /// The module's number for it.
    pub(crate) fn number(self) -> i32 {
        i32::from(self.trim) * 2 + i32::from(self.up)
    }
}

/// Where the sticks, knobs and switches are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controls {
    /// The sticks, or what a radio for cars has instead.
    sticks: &'static [Analog],
    /// The sticks and then the knobs.
    analogs: Vec<i16>,
    switches: Vec<Position>,
    trims: u8,
}

impl Controls {
    /// The sticks and knobs in the middle and the switches up. The numbers of
    /// knobs and switches are those of the radio. Moving one that it doesn't
    /// have does nothing.
    pub fn new(knobs: usize, switches: usize) -> Self {
        Self::with_sticks(Analog::STICKS, knobs, switches)
    }

    /// The same for a radio with a wheel and a trigger instead of sticks.
    pub fn for_car(knobs: usize, switches: usize) -> Self {
        Self::with_sticks(Analog::CAR, knobs, switches)
    }

    fn with_sticks(sticks: &'static [Analog], knobs: usize, switches: usize) -> Self {
        Self {
            sticks,
            analogs: vec![0; sticks.len() + knobs],
            switches: vec![Position::Up; switches],
            trims: 0,
        }
    }

    /// The same with this many trims. Without this, the radio has none to press
    /// or read. The number has to be right: a module doesn't check it, and
    /// setting a trim that the radio lacks changes something else in its model.
    pub fn with_trims(self, trims: u8) -> Self {
        Self { trims, ..self }
    }

    pub fn trims(&self) -> u8 {
        self.trims
    }

    pub fn switch_count(&self) -> usize {
        self.switches.len()
    }

    /// The sticks and then the knobs.
    pub fn inputs(&self) -> impl Iterator<Item = Analog> + use<> {
        let knobs = self.analogs.len() - self.sticks.len();
        let knobs = (0..knobs).map(|number| Analog::Knob(number as u8));
        self.sticks.iter().copied().chain(knobs)
    }

    fn index(&self, input: Analog) -> Option<usize> {
        match input {
            Analog::Knob(number) => Some(self.sticks.len() + usize::from(number)),
            _ => self.sticks.iter().position(|stick| *stick == input),
        }
    }

    pub fn analog(&self, input: Analog) -> i16 {
        let analog = self.index(input).and_then(|index| self.analogs.get(index));
        analog.copied().unwrap_or(0)
    }

    /// `position` goes from -1024 to 1024.
    pub fn set_analog(&mut self, input: Analog, position: i16) {
        let index = self.index(input);
        if let Some(analog) = index.and_then(|index| self.analogs.get_mut(index)) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knobs_come_after_the_sticks() {
        let raw = |mut controls: Controls| {
            controls.set_analog(Analog::Knob(0), 1024);
            controls.set_analog(Analog::Trigger, -1024);
            controls.set_analog(Analog::LeftStickUp, -512);
            controls.raw_analogs().collect::<Vec<_>>()
        };
        assert_eq!(raw(Controls::new(1, 0)), [2048, 1024, 2048, 2048, 4096]);
        assert_eq!(raw(Controls::for_car(1, 0)), [2048, 0, 4096]);
    }

    #[test]
    fn fixed_positions_are_well_inside_their_ranges() {
        let mut controls = Controls::new(1, 0);
        let raw = (0..6).map(|position| {
            controls.set_analog(Analog::Knob(0), fixed_position(position));
            controls.raw_analogs().last().unwrap()
        });
        // The ranges are 683 wide.
        for (position, raw) in (0..).zip(raw) {
            assert_eq!(raw / 683, position);
            assert!((300..=383).contains(&(raw % 683)), "{raw}");
            assert_eq!(position_of(fixed_position(position as u8)), position as u8);
        }
    }
}
