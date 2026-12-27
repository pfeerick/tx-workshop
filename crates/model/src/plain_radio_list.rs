// SPDX-License-Identifier: GPL-3.0-or-later

//! The radios without colour. The rest are in [`radio_list`](crate::radio_list).

use crate::module_type::{Access, Bluetooth, ModuleBay, ModuleSupport, ModuleType, SpeedOrder};
use crate::names::{Knob, Stick, SwitchLetter};
use crate::radio_list::{RADIO, centred, place, plain, simulator, six_positions, slider};
use crate::radios::SwitchType::{
    None as Off, ThreePositions as Three, Toggle as Spring, TwoPositions as Two,
};
use crate::radios::{KnobPlace, KnobType, RadioType};
use crate::source_number::OtherSources;

/// What most of those with a screen of 128 by 64 have.
const NARROW: RadioType = RadioType {
    other_sources: OtherSources::NONE,
    buttons: 0,
    sensors: 40,
    model_name_bytes: 10,
    timer_name_bytes: 3,
    channel_name_bytes: 4,
    input_name_bytes: 3,
    flight_mode_name_bytes: 6,
    has_colour_screen: false,
    screen: (128, 64),
    modules: CROSSFIRE_OR_MULTI,
    ..RADIO
};
/// The same for a screen of 212 by 64.
const WIDE: RadioType = RadioType {
    sensors: 60,
    model_name_bytes: 12,
    timer_name_bytes: 8,
    channel_name_bytes: 6,
    input_name_bytes: 4,
    flight_mode_name_bytes: 10,
    screen: (212, 64),
    ..NARROW
};

const CROSSFIRE_OR_MULTI: ModuleSupport = ModuleSupport {
    internal: &[ModuleType::Crossfire, ModuleType::Multi],
    usual_internal: Some(ModuleType::Crossfire),
    bay: ModuleBay::Standard,
    access: Access::Never,
    speeds: SpeedOrder::From400k,
    switchable_antenna: &[],
    has_ppm_trainer_in_bay: true,
    sets_internal_power: false,
    offers_no_telemetry: false,
    external_afhds3: false,
    one_at_a_time: false,
};

const TWO_CENTRED_KNOBS: &[KnobPlace] = &[centred(Knob::P1, "S1"), centred(Knob::P2, "S2")];

const MENU_KEY: &[(&str, u8)] = &[("PAGE>", 4), ("MENU", 0), ("EXIT", 1), ("Enter", 2)];
const MODEL_KEYS_AND_EXIT: &[(&str, u8)] = &[
    ("MDL", 11),
    ("SYS", 13),
    ("PAGE<", 3),
    ("PAGE>", 4),
    ("TELE", 12),
    ("EXIT", 1),
    ("Enter", 2),
];
const MODEL_KEYS_AND_RTN: &[(&str, u8)] = &[
    ("MDL", 11),
    ("SYS", 13),
    ("PAGE<", 3),
    ("PAGE>", 4),
    ("TELE", 12),
    ("RTN", 1),
    ("Enter", 2),
];

pub static N14: RadioType = RadioType {
    board: "n14",
    name: "BETAFPV NexRadio 14",
    short_name: "NexRadio 14",
    switches: &[Three, Three, Three, Three, Two, Two],
    knobs: &[
        plain(Knob::P1, "P1"),
        plain(Knob::P2, "P2"),
        slider(Knob::SL1, "S1"),
        slider(Knob::SL2, "S2"),
    ],
    global_variables: 15,
    has_lights: true,
    can_mute_amplifier: false,
    keys: &[
        ("MDL", 11),
        ("SYS", 13),
        ("PAGE<", 3),
        ("PAGE>", 4),
        ("EXIT", 1),
        ("Enter", 2),
    ],
    modules: ModuleSupport {
        internal: &[ModuleType::Crossfire],
        usual_internal: Some(ModuleType::Crossfire),
        bay: ModuleBay::Small,
        external_afhds3: true,
        has_ppm_trainer_in_bay: false,
        speeds: SpeedOrder::From115k,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("n14"),
    ..NARROW
};

pub static X7_ACCESS: RadioType = RadioType {
    board: "x7access",
    name: "FrSky QX7 Access",
    short_name: "QX7 Access",
    switches: &[Three, Three, Three, Three, Off, Two, Off, Spring, Off],
    missing_switches: &[SwitchLetter::E, SwitchLetter::G],
    knobs: &[plain(Knob::P1, "S1"), centred(Knob::P2, "S2")],
    can_mute_amplifier: false,
    keys: MENU_KEY,
    bluetooth: Bluetooth::TrainerOrTelemetry,
    modules: ModuleSupport {
        internal: &[ModuleType::IsrmPxx2],
        usual_internal: Some(ModuleType::IsrmPxx2),
        access: Access::Always,
        offers_no_telemetry: true,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("x7access"),
    ..NARROW
};

pub static X9D_PLUS_2019: RadioType = RadioType {
    board: "x9d+2019",
    name: "FrSky X9D Plus 2019",
    short_name: "X9D Plus 2019",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Spring,
    ],
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
    ],
    can_mute_amplifier: false,
    keys: MENU_KEY,
    bluetooth: Bluetooth::TrainerOrTelemetry,
    modules: ModuleSupport {
        internal: &[ModuleType::IsrmPxx2],
        usual_internal: Some(ModuleType::IsrmPxx2),
        access: Access::Always,
        offers_no_telemetry: true,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("x9d%2B2019"),
    ..WIDE
};

pub static X9E: RadioType = RadioType {
    board: "x9e",
    name: "FrSky X9E",
    short_name: "X9E",
    switches: &[
        Three, Three, Three, Three, Three, Two, Spring, Three, Off, Off, Off, Off, Off, Off, Off,
        Off, Off, Off,
    ],
    knobs: &[
        centred(Knob::P1, "F1"),
        centred(Knob::P2, "F2"),
        place(Knob::P3, "F3", KnobType::None),
        place(Knob::P4, "F4", KnobType::None),
        slider(Knob::SL1, "S1"),
        slider(Knob::SL2, "S2"),
        slider(Knob::SL3, "LS"),
        slider(Knob::SL4, "RS"),
    ],
    can_mute_amplifier: false,
    keys: MENU_KEY,
    bluetooth: Bluetooth::OnlyTelemetry,
    modules: ModuleSupport {
        internal: &[ModuleType::XjtPxx1],
        usual_internal: Some(ModuleType::XjtPxx1),
        offers_no_telemetry: true,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("x9e"),
    ..WIDE
};

pub static V14: RadioType = RadioType {
    board: "v14",
    name: "HelloRadioSky V14",
    short_name: "V14",
    switches: &[Spring, Three, Three, Spring, Two, Spring],
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        six_positions(Knob::P3, "S3"),
    ],
    has_lights: true,
    keys: MODEL_KEYS_AND_EXIT,
    modules: ModuleSupport {
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("v14"),
    ..NARROW
};

pub static V14_LCD: RadioType = RadioType {
    board: "v14lcd",
    name: "HelloRadioSky V14LCD",
    short_name: "V14LCD",
    switches: &[Spring, Three, Three, Spring, Two, Spring],
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        six_positions(Knob::P3, "S3"),
    ],
    has_lights: true,
    keys: MODEL_KEYS_AND_EXIT,
    modules: ModuleSupport {
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("v14lcd"),
    ..NARROW
};

pub static COMMANDO_8: RadioType = RadioType {
    board: "commando8",
    name: "iFlight Commando 8",
    short_name: "Commando 8",
    switches: &[Two, Three, Three, Two],
    keys: &[
        ("MDL", 11),
        ("SYS", 13),
        ("PAGE<", 3),
        ("PAGE>", 4),
        ("Up", 9),
        ("Down", 10),
        ("BCK", 1),
        ("Enter", 2),
    ],
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::Multi),
        bay: ModuleBay::Small,
        one_at_a_time: true,
        has_ppm_trainer_in_bay: false,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("commando8"),
    ..NARROW
};

pub static BUMBLEBEE: RadioType = RadioType {
    board: "bumblebee",
    name: "Jumper Bumblebee",
    short_name: "Bumblebee",
    switches: &[Three, Three, Spring, Spring, Two, Two, Spring, Spring],
    buttons: 6,
    knobs: TWO_CENTRED_KNOBS,
    keys: MENU_KEY,
    modules: ModuleSupport {
        bay: ModuleBay::Small,
        has_ppm_trainer_in_bay: false,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("bumblebee"),
    ..NARROW
};

pub static T12_MAX: RadioType = RadioType {
    board: "t12max",
    name: "Jumper T12 MAX",
    short_name: "T12 MAX",
    switches: &[Two, Two, Three, Three, Two, Two],
    knobs: TWO_CENTRED_KNOBS,
    keys: MENU_KEY,
    simulator_address: simulator!("t12max"),
    ..NARROW
};

pub static T14: RadioType = RadioType {
    board: "t14",
    name: "Jumper T14",
    short_name: "T14",
    switches: &[Two, Two, Three, Three, Two, Spring],
    knobs: TWO_CENTRED_KNOBS,
    has_lights: true,
    keys: MENU_KEY,
    modules: ModuleSupport {
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("t14"),
    ..NARROW
};

pub static T20: RadioType = RadioType {
    board: "t20",
    name: "Jumper T20",
    short_name: "T20",
    switches: &[
        Two, Two, Three, Three, Two, Two, Spring, Spring, Spring, Spring,
    ],
    other_sources: OtherSources::EIGHT_TRIMS,
    buttons: 6,
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        slider(Knob::SL1, "S3"),
        slider(Knob::SL2, "S4"),
        slider(Knob::SL3, "SL"),
        slider(Knob::SL4, "SR"),
    ],
    trims: 8,
    keys: MENU_KEY,
    modules: ModuleSupport {
        bay: ModuleBay::Small,
        has_ppm_trainer_in_bay: false,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("t20"),
    ..NARROW
};

pub static T20_V2: RadioType = RadioType {
    board: "t20v2",
    name: "Jumper T20 V2",
    short_name: "T20 V2",
    switches: &[
        Two, Two, Three, Three, Two, Two, Spring, Spring, Spring, Spring,
    ],
    other_sources: OtherSources::EIGHT_TRIMS,
    buttons: 6,
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        slider(Knob::SL1, "S3"),
        slider(Knob::SL2, "S4"),
        slider(Knob::SL3, "SL"),
        slider(Knob::SL4, "SR"),
    ],
    trims: 8,
    keys: MENU_KEY,
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::Multi),
        bay: ModuleBay::Small,
        has_ppm_trainer_in_bay: false,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("t20v2"),
    ..NARROW
};

pub static T_PRO_S: RadioType = RadioType {
    board: "tpros",
    name: "Jumper T-Pro S",
    short_name: "T-Pro S",
    switches: &[Three, Three, Spring, Spring, Two, Two],
    knobs: TWO_CENTRED_KNOBS,
    keys: MENU_KEY,
    modules: ModuleSupport {
        bay: ModuleBay::Small,
        has_ppm_trainer_in_bay: false,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("tpros"),
    ..NARROW
};

pub static T_PRO_V2: RadioType = RadioType {
    board: "tprov2",
    name: "Jumper T-Pro V2",
    short_name: "T-Pro V2",
    switches: &[Three, Three, Spring, Spring, Two, Two, Off, Off],
    buttons: 6,
    knobs: TWO_CENTRED_KNOBS,
    keys: MENU_KEY,
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::Multi),
        bay: ModuleBay::Small,
        has_ppm_trainer_in_bay: false,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("tprov2"),
    ..NARROW
};

pub static BOXER: RadioType = RadioType {
    board: "boxer",
    name: "RadioMaster Boxer",
    short_name: "Boxer",
    switches: &[Two, Three, Three, Two, Two, Spring],
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        six_positions(Knob::P3, "6P"),
    ],
    keys: MODEL_KEYS_AND_RTN,
    modules: ModuleSupport {
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("boxer"),
    ..NARROW
};

pub static GX12: RadioType = RadioType {
    board: "gx12",
    name: "RadioMaster GX12",
    short_name: "GX12",
    switches: &[Spring, Three, Three, Spring, Three, Three, Spring, Spring],
    buttons: 6,
    button_switches: &[SwitchLetter::D, SwitchLetter::A],
    knobs: &[
        centred(Knob::P1, "P1"),
        centred(Knob::P2, "P2"),
        slider(Knob::SL1, "S1"),
        slider(Knob::SL2, "S2"),
    ],
    has_lights: true,
    keys: MODEL_KEYS_AND_RTN,
    modules: ModuleSupport {
        bay: ModuleBay::Small,
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("gx12"),
    ..NARROW
};

pub static MT12: RadioType = RadioType {
    board: "mt12",
    name: "RadioMaster MT12",
    short_name: "MT12",
    sticks: &Stick::CAR,
    switches: &[Three, Spring, Spring, Spring],
    flex_switches: 2,
    knobs: &[
        plain(Knob::P1, "S1"),
        plain(Knob::P2, "S2"),
        place(Knob::P3, "S3", KnobType::None),
        place(Knob::P4, "S4", KnobType::None),
    ],
    trims: 5,
    has_lights: true,
    has_helicopter: false,
    keys: MODEL_KEYS_AND_RTN,
    modules: ModuleSupport {
        bay: ModuleBay::Small,
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("mt12"),
    ..NARROW
};

pub static POCKET: RadioType = RadioType {
    board: "pocket",
    name: "RadioMaster Pocket",
    short_name: "Pocket",
    switches: &[Two, Three, Three, Two, Spring],
    knobs: &[plain(Knob::P1, "S1")],
    keys: MODEL_KEYS_AND_RTN,
    modules: ModuleSupport {
        bay: ModuleBay::Small,
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("pocket"),
    ..NARROW
};

pub static TX12_MK2: RadioType = RadioType {
    board: "tx12mk2",
    name: "RadioMaster TX12MK2",
    short_name: "TX12MK2",
    switches: &[Spring, Three, Three, Spring, Three, Three],
    knobs: TWO_CENTRED_KNOBS,
    keys: MODEL_KEYS_AND_RTN,
    modules: ModuleSupport {
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("tx12mk2"),
    ..NARROW
};

pub static ZORRO: RadioType = RadioType {
    board: "zorro",
    name: "RadioMaster Zorro",
    short_name: "Zorro",
    switches: &[Spring, Three, Three, Spring, Two, Two, Spring, Spring],
    knobs: &[plain(Knob::P1, "S1"), plain(Knob::P2, "S2")],
    keys: MODEL_KEYS_AND_RTN,
    modules: ModuleSupport {
        bay: ModuleBay::Small,
        access: Access::Always,
        ..CROSSFIRE_OR_MULTI
    },
    simulator_address: simulator!("zorro"),
    ..NARROW
};

/// Every radio without colour that has a simulator module.
pub(crate) const ALL: &[&RadioType] = &[
    &N14,
    &X7_ACCESS,
    &X9D_PLUS_2019,
    &X9E,
    &V14,
    &V14_LCD,
    &COMMANDO_8,
    &BUMBLEBEE,
    &T12_MAX,
    &T14,
    &T20,
    &T20_V2,
    &T_PRO_S,
    &T_PRO_V2,
    &BOXER,
    &GX12,
    &MT12,
    &POCKET,
    &TX12_MK2,
    &ZORRO,
];
