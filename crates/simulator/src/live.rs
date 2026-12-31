// SPDX-License-Identifier: GPL-3.0-or-later

/// What the running radio works out from its model and its controls. A list is
/// empty if the module can't tell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveValues {
    /// The buttons that a model sets up, in the order of
    /// [`Simulator::buttons`](crate::Simulator::buttons).
    pub buttons: Vec<LiveButton>,
    /// The channel outputs. 1024 is 100%.
    pub channels: Vec<i16>,
    /// What the mixes give each channel, before its subtrim, limits and curve.
    /// 1024 is 100%.
    pub mixes: Vec<i16>,
    /// Which logical switches are on, from L1.
    pub logical_switches: Vec<bool>,
    /// The active flight mode, from 0.
    pub flight_mode: Option<u8>,
    /// What the global variables are in the active flight mode, from GV1.
    pub global_variables: Vec<LiveVariable>,
    /// The trims in the active flight mode, in the order of
    /// [`TrimButton::trim`](crate::TrimButton::trim). There are as many as
    /// [`Controls::with_trims`](crate::Controls::with_trims) was told. A trim
    /// that the flight mode doesn't use is 0, whatever its buttons do.
    pub trims: Vec<i16>,
    /// How far a button moves a trim to each side: 128, or 512 for a model with
    /// extended trims. The sum of two flight modes' trims can already be further.
    /// 0 if the module can't tell, and until the first update after the start.
    pub trim_range: i16,
}

/// The light of a button.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveButton {
    pub is_on: bool,
    /// What the light shows now, as `0xRRGGBB`. It can have a colour while the
    /// button is off, too. On a radio whose lights have no colours, this is white
    /// or black. `None` if the module can't tell.
    pub colour: Option<u32>,
}

/// The value of a global variable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveVariable {
    /// Without its decimal point.
    pub value: i16,
    pub decimals: u8,
    pub is_percentage: bool,
}

impl LiveVariable {
    /// Reads the module's number for it, which also has the flight mode.
    pub(crate) fn from_packed(packed: i32) -> Self {
        Self {
            value: packed as i16,
            decimals: (packed >> 24) as u8 & 3,
            is_percentage: packed >> 26 & 3 == 1,
        }
    }
}
