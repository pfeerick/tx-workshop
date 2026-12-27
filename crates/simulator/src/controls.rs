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

/// Where a switch is. SE and SF have no middle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Position {
    Up = -1,
    Middle = 0,
    Down = 1,
}
