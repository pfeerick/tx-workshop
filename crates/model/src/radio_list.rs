// SPDX-License-Identifier: GPL-3.0-or-later

//! The radios themselves: what each one has, and what a new one is set to.
//! Those without colour are in `plain_radio_list`.
//!
//! The controls are those of <https://sim.edgetx.org/radios.json>, in its
//! order, which is how the simulator modules number them.

use crate::module_type::{Access, Bluetooth, ModuleBay, ModuleSupport, ModuleType, SpeedOrder};
use crate::names::{Knob, Stick};
use crate::radios::SwitchType::{
    None as Off, ThreePositions as Three, Toggle as Spring, TwoPositions as Two,
};
use crate::radios::{KnobPlace, KnobType, RadioType};
use crate::source_number::OtherSources;

macro_rules! simulator {
    ($board:literal) => {
        concat!("https://sim.edgetx.org/edgetx-", $board, "-simulator.wasm")
    };
}
pub(crate) use simulator;

/// What most radios have.
pub(crate) const RADIO: RadioType = RadioType {
    board: "",
    name: "",
    short_name: "",
    sticks: &Stick::ALL,
    switches: &[],
    missing_switches: &[],
    other_sources: OtherSources::TILT_AND_SPACE_MOUSE,
    buttons: 6,
    button_switches: &[],
    flex_switches: 0,
    knobs: &[],
    trims: 4,
    global_variables: 9,
    sensors: 60,
    has_lights: false,
    can_mute_amplifier: true,
    can_lock_keys: true,
    model_name_bytes: 15,
    timer_name_bytes: 8,
    channel_name_bytes: 6,
    input_name_bytes: 4,
    flight_mode_name_bytes: 10,
    has_helicopter: true,
    has_colour_screen: true,
    has_gps: false,
    bluetooth: Bluetooth::None,
    keys: &[],
    screen: (480, 272),
    modules: ONLY_CROSSFIRE,
    simulator_address: "",
};

const ONLY_CROSSFIRE: ModuleSupport = ModuleSupport {
    internal: &[ModuleType::Crossfire],
    usual_internal: Some(ModuleType::Crossfire),
    bay: ModuleBay::Standard,
    access: Access::Never,
    speeds: SpeedOrder::From115k,
    switchable_antenna: &[],
    has_ppm_trainer_in_bay: false,
    sets_internal_power: false,
    offers_no_telemetry: false,
    external_afhds3: true,
    one_at_a_time: false,
};
/// The firmware of these runs on radios with many different built-in modules.
const MANY_MODULES: ModuleSupport = ModuleSupport {
    internal: &[
        ModuleType::Crossfire,
        ModuleType::Multi,
        ModuleType::XjtPxx1,
        ModuleType::IsrmPxx2,
    ],
    usual_internal: Some(ModuleType::Multi),
    bay: ModuleBay::Standard,
    access: Access::ThroughAuxPort,
    speeds: SpeedOrder::From400k,
    has_ppm_trainer_in_bay: true,
    ..ONLY_CROSSFIRE
};
/// The built-in modules of several Flysky radios.
const FLYSKY_OR_CROSSFIRE: ModuleSupport = ModuleSupport {
    internal: &[ModuleType::FlyskyAfhds3, ModuleType::Crossfire],
    usual_internal: Some(ModuleType::FlyskyAfhds3),
    ..ONLY_CROSSFIRE
};

const EXIT_AND_ENTER: &[(&str, u8)] = &[("EXIT", 1), ("Enter", 2)];
const ONE_PAGE_KEY_AND_EXIT: &[(&str, u8)] = &[
    ("EXIT", 1),
    ("PAGE", 4),
    ("Enter", 2),
    ("MDL", 11),
    ("SYS", 13),
    ("TELE", 12),
];
const ONE_PAGE_KEY_AND_RTN: &[(&str, u8)] = &[
    ("RTN", 1),
    ("PAGE", 4),
    ("Enter", 2),
    ("MDL", 11),
    ("SYS", 13),
    ("TELE", 12),
];
const TWO_PAGE_KEYS_AND_EXIT: &[(&str, u8)] = &[
    ("EXIT", 1),
    ("PAGE<", 3),
    ("PAGE>", 4),
    ("Enter", 2),
    ("MDL", 11),
    ("SYS", 13),
    ("TELE", 12),
];
const TWO_PAGE_KEYS_AND_RTN: &[(&str, u8)] = &[
    ("RTN", 1),
    ("PAGE<", 3),
    ("PAGE>", 4),
    ("Enter", 2),
    ("MDL", 11),
    ("SYS", 13),
    ("TELE", 12),
];

pub(crate) const fn plain(knob: Knob, label: &'static str) -> KnobPlace {
    place(knob, label, KnobType::Knob)
}

pub(crate) const fn centred(knob: Knob, label: &'static str) -> KnobPlace {
    place(knob, label, KnobType::KnobWithCentre)
}

pub(crate) const fn slider(knob: Knob, label: &'static str) -> KnobPlace {
    place(knob, label, KnobType::Slider)
}

pub(crate) const fn six_positions(knob: Knob, label: &'static str) -> KnobPlace {
    place(knob, label, KnobType::SixPositions)
}

/// Does nothing unless the settings give it a type.
const fn extra(knob: Knob) -> KnobPlace {
    place(knob, knob.code(), KnobType::None)
}

pub(crate) const fn place(knob: Knob, label: &'static str, usual_type: KnobType) -> KnobPlace {
    KnobPlace {
        knob,
        label,
        usual_type,
    }
}

/// The knobs of several large radios.
const WITH_SIX_POSITIONS: &[KnobPlace] = &[
    centred(Knob::P1, "S1"),
    six_positions(Knob::P2, "6POS"),
    centred(Knob::P3, "S2"),
    slider(Knob::SL1, "LS"),
    slider(Knob::SL2, "RS"),
    extra(Knob::EXT1),
    extra(Knob::EXT2),
    extra(Knob::EXT3),
    extra(Knob::EXT4),
];

pub static F16: RadioType = RadioType {
    board: "f16",
    name: "Fatfish F16",
    short_name: "F16",
    switches: &[Three, Three, Three, Three, Three, Two, Three, Spring],
    buttons: 0,
    flex_switches: 2,
    knobs: WITH_SIX_POSITIONS,
    trims: 6,
    keys: TWO_PAGE_KEYS_AND_RTN,
    modules: MANY_MODULES,
    has_gps: true,
    simulator_address: simulator!("f16"),
    ..RADIO
};

pub static EL18: RadioType = RadioType {
    board: "el18",
    name: "Flysky EL18",
    short_name: "EL18",
    switches: &[Two, Three, Three, Two, Two, Three, Three, Spring],
    other_sources: OtherSources::EIGHT_TRIMS,
    buttons: 0,
    knobs: &[centred(Knob::P1, "S1"), centred(Knob::P2, "S2")],
    can_lock_keys: false,
    keys: EXIT_AND_ENTER,
    screen: (320, 480),
    modules: ModuleSupport {
        speeds: SpeedOrder::From400k,
        ..FLYSKY_OR_CROSSFIRE
    },
    simulator_address: simulator!("el18"),
    ..RADIO
};

pub static NB4_PLUS: RadioType = RadioType {
    board: "nb4p",
    name: "Flysky NB4+",
    short_name: "NB4+",
    sticks: &Stick::CAR,
    switches: &[Spring, Spring],
    other_sources: OtherSources::EIGHT_TRIMS,
    buttons: 0,
    knobs: &[plain(Knob::P1, "VR1L"), plain(Knob::P2, "VR1R")],
    trims: 2,
    has_lights: true,
    can_lock_keys: false,
    keys: EXIT_AND_ENTER,
    screen: (320, 480),
    modules: ModuleSupport {
        internal: &[
            ModuleType::FlyskyAfhds3,
            ModuleType::Crossfire,
            ModuleType::Multi,
        ],
        usual_internal: Some(ModuleType::Multi),
        speeds: SpeedOrder::From400k,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("nb4p"),
    ..RADIO
};

pub static NV14: RadioType = RadioType {
    board: "nv14",
    name: "Flysky NV14",
    short_name: "NV14",
    switches: &[Two, Three, Spring, Two, Spring, Three, Three, Spring],
    other_sources: OtherSources::EIGHT_TRIMS,
    buttons: 0,
    knobs: &[centred(Knob::P1, "S1"), centred(Knob::P2, "S2")],
    can_lock_keys: false,
    keys: EXIT_AND_ENTER,
    screen: (320, 480),
    modules: ModuleSupport {
        internal: &[ModuleType::FlyskyAfhds2a],
        usual_internal: Some(ModuleType::FlyskyAfhds2a),
        speeds: SpeedOrder::From400k,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("nv14"),
    ..RADIO
};

pub static PA01: RadioType = RadioType {
    board: "pa01",
    name: "Flysky PA01",
    short_name: "PA01",
    switches: &[Two, Three, Three, Spring, Spring, Spring],
    buttons: 4,
    knobs: &[slider(Knob::SL1, "LS"), slider(Knob::SL2, "RS")],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    can_lock_keys: false,
    keys: &[
        ("EXIT", 1),
        ("PAGE<", 3),
        ("PAGE>", 4),
        ("Enter", 2),
        ("MDL", 11),
    ],
    screen: (320, 240),
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::Crossfire),
        bay: ModuleBay::Small,
        access: Access::Always,
        sets_internal_power: true,
        ..FLYSKY_OR_CROSSFIRE
    },
    simulator_address: simulator!("pa01"),
    ..RADIO
};

pub static PL18: RadioType = RadioType {
    board: "pl18",
    name: "Flysky PL18",
    short_name: "PL18",
    switches: &[Two, Three, Two, Three, Three, Two, Three, Spring],
    other_sources: OtherSources::EIGHT_TRIMS,
    buttons: 0,
    knobs: &[
        plain(Knob::P1, "S1"),
        plain(Knob::P2, "S2"),
        plain(Knob::P3, "S3"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
    ],
    trims: 8,
    has_lights: true,
    can_mute_amplifier: false,
    can_lock_keys: false,
    screen: (480, 320),
    modules: ModuleSupport {
        internal: &[ModuleType::Multi],
        usual_internal: Some(ModuleType::Multi),
        speeds: SpeedOrder::From400k,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("pl18"),
    ..RADIO
};

pub static PL18EV: RadioType = RadioType {
    board: "pl18ev",
    name: "Flysky PL18EV",
    short_name: "PL18EV",
    switches: &[Two, Three, Two, Three, Three, Two, Three, Three],
    other_sources: OtherSources::EIGHT_TRIMS,
    buttons: 0,
    knobs: &[
        centred(Knob::P1, "S1"),
        plain(Knob::P2, "S2"),
        centred(Knob::P3, "S3"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
        centred(Knob::EXT1, "EXT1"),
        centred(Knob::EXT2, "EXT2"),
        six_positions(Knob::EXT3, "EXT3"),
        six_positions(Knob::EXT4, "EXT4"),
    ],
    trims: 8,
    has_lights: true,
    can_mute_amplifier: false,
    can_lock_keys: false,
    screen: (480, 320),
    modules: ModuleSupport {
        internal: &[],
        usual_internal: None,
        speeds: SpeedOrder::From400k,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("pl18ev"),
    ..RADIO
};

pub static PL18U: RadioType = RadioType {
    board: "pl18u",
    name: "Flysky PL18U",
    short_name: "PL18U",
    switches: &[Three, Three, Three, Three, Three, Three, Three, Spring],
    other_sources: OtherSources::EIGHT_TRIMS,
    buttons: 0,
    knobs: &[
        plain(Knob::P1, "S1"),
        plain(Knob::P2, "S2"),
        centred(Knob::P3, "S3"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
    ],
    trims: 6,
    has_lights: true,
    can_lock_keys: false,
    keys: EXIT_AND_ENTER,
    screen: (480, 320),
    modules: ModuleSupport {
        speeds: SpeedOrder::From400k,
        sets_internal_power: true,
        ..FLYSKY_OR_CROSSFIRE
    },
    simulator_address: simulator!("pl18u"),
    ..RADIO
};

pub static ST16: RadioType = RadioType {
    board: "st16",
    name: "Flysky ST16",
    short_name: "ST16",
    switches: &[
        Two, Three, Three, Two, Two, Two, Spring, Spring, Spring, Spring,
    ],
    other_sources: OtherSources::NEWER,
    knobs: &[
        plain(Knob::P1, "S1"),
        plain(Knob::P2, "S2"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
    ],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    keys: &[("EXIT", 1), ("PAGE", 4), ("Enter", 2)],
    screen: (480, 320),
    modules: ModuleSupport {
        internal: &[ModuleType::FlyskyAfhds3],
        usual_internal: None,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("st16"),
    ..RADIO
};

pub static X10: RadioType = RadioType {
    board: "x10",
    name: "FrSky Horus X10",
    short_name: "X10",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Off, Off,
    ],
    buttons: 0,
    knobs: &[
        plain(Knob::P1, "S1"),
        six_positions(Knob::P2, "6POS"),
        centred(Knob::P3, "S2"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
        extra(Knob::EXT1),
        extra(Knob::EXT2),
        extra(Knob::EXT3),
        extra(Knob::EXT4),
    ],
    trims: 6,
    keys: ONE_PAGE_KEY_AND_RTN,
    bluetooth: Bluetooth::TrainerOrTelemetry,
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::XjtPxx1),
        speeds: SpeedOrder::From115k,
        switchable_antenna: &[ModuleType::XjtPxx1],
        offers_no_telemetry: true,
        ..MANY_MODULES
    },
    has_gps: true,
    simulator_address: simulator!("x10"),
    ..RADIO
};

pub static X10_EXPRESS: RadioType = RadioType {
    board: "x10express",
    name: "FrSky Horus X10 Express",
    short_name: "X10 Express",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Off, Off,
    ],
    buttons: 0,
    knobs: &[
        plain(Knob::P1, "S1"),
        six_positions(Knob::P2, "6POS"),
        centred(Knob::P3, "S2"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
        extra(Knob::EXT1),
        extra(Knob::EXT2),
        extra(Knob::EXT3),
        extra(Knob::EXT4),
    ],
    trims: 6,
    keys: ONE_PAGE_KEY_AND_RTN,
    bluetooth: Bluetooth::TrainerOrTelemetry,
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::IsrmPxx2),
        access: Access::Always,
        speeds: SpeedOrder::From115k,
        switchable_antenna: &[ModuleType::XjtPxx1],
        offers_no_telemetry: true,
        ..MANY_MODULES
    },
    simulator_address: simulator!("x10express"),
    ..RADIO
};

pub static X12S: RadioType = RadioType {
    board: "x12s",
    name: "FrSky Horus X12S",
    short_name: "X12S",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Off, Off,
    ],
    buttons: 0,
    knobs: &[
        plain(Knob::P1, "S1"),
        six_positions(Knob::P2, "6POS"),
        centred(Knob::P3, "S2"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
        slider(Knob::SL3, "L1"),
        slider(Knob::SL4, "L2"),
        place(Knob::JSx, "JSx", KnobType::JoystickAcross),
        place(Knob::JSy, "JSy", KnobType::JoystickUp),
    ],
    trims: 6,
    can_mute_amplifier: false,
    keys: TWO_PAGE_KEYS_AND_RTN,
    bluetooth: Bluetooth::TrainerOrTelemetry,
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::XjtPxx1),
        speeds: SpeedOrder::From115k,
        switchable_antenna: &[ModuleType::XjtPxx1],
        offers_no_telemetry: true,
        ..MANY_MODULES
    },
    has_gps: true,
    simulator_address: simulator!("x12s"),
    ..RADIO
};

pub static V12: RadioType = RadioType {
    board: "v12",
    name: "HelloRadioSky V12",
    short_name: "V12",
    switches: &[Two, Three, Three, Spring],
    other_sources: OtherSources::SPACE_MOUSE,
    knobs: &[centred(Knob::P1, "S1"), centred(Knob::P2, "S2")],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    can_lock_keys: false,
    keys: TWO_PAGE_KEYS_AND_EXIT,
    screen: (320, 240),
    modules: ModuleSupport {
        switchable_antenna: ONLY_CROSSFIRE.internal,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("v12"),
    ..RADIO
};

pub static V15: RadioType = RadioType {
    board: "v15",
    name: "HelloRadioSky V15",
    short_name: "V15",
    switches: &[Three, Three, Three, Three, Two, Spring],
    other_sources: OtherSources {
        after_battery: &["TX_BAT_CURRENT", "TX_BAT_POWER"],
        ..OtherSources::NEWER
    },
    knobs: &[centred(Knob::P1, "S1"), centred(Knob::P2, "S2")],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    keys: TWO_PAGE_KEYS_AND_EXIT,
    modules: ModuleSupport {
        speeds: SpeedOrder::From400k,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("v15"),
    ..RADIO
};

pub static V16: RadioType = RadioType {
    board: "v16",
    name: "HelloRadioSky V16",
    short_name: "V16",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Off, Off,
    ],
    other_sources: OtherSources {
        after_max: &["VGR", "VFL"],
        after_switches: &["VGR", "VFL"],
        ..OtherSources::TILT_AND_SPACE_MOUSE
    },
    buttons: 0,
    flex_switches: 2,
    knobs: WITH_SIX_POSITIONS,
    trims: 6,
    has_lights: true,
    keys: TWO_PAGE_KEYS_AND_RTN,
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::Crossfire),
        access: Access::Always,
        has_ppm_trainer_in_bay: false,
        ..MANY_MODULES
    },
    has_gps: true,
    simulator_address: simulator!("v16"),
    ..RADIO
};

pub static C14: RadioType = RadioType {
    board: "c14",
    name: "iFlight Commando 14",
    short_name: "Commando 14",
    switches: &[Three, Three, Three, Three, Two, Two],
    other_sources: OtherSources::NEWER,
    buttons: 0,
    knobs: &[
        plain(Knob::P1, "S1"),
        plain(Knob::P2, "S2"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
    ],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    keys: &[
        ("EXIT", 1),
        ("PAGE<", 3),
        ("PAGE>", 4),
        ("Up", 5),
        ("Down", 6),
        ("Enter", 2),
        ("MDL", 11),
        ("SYS", 13),
    ],
    modules: ModuleSupport {
        bay: ModuleBay::SmallSerial,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("c14"),
    ..RADIO
};

pub static T15: RadioType = RadioType {
    board: "t15",
    name: "Jumper T15",
    short_name: "T15",
    switches: &[Three, Three, Three, Three, Two, Spring],
    knobs: &[centred(Knob::P1, "S1"), centred(Knob::P2, "S2")],
    keys: ONE_PAGE_KEY_AND_EXIT,
    screen: (480, 320),
    modules: ModuleSupport {
        usual_internal: Some(ModuleType::Crossfire),
        ..MANY_MODULES
    },
    has_gps: true,
    simulator_address: simulator!("t15"),
    ..RADIO
};

pub static T15_H7: RadioType = RadioType {
    board: "t15h7",
    name: "Jumper T15 H7",
    short_name: "T15 H7",
    switches: &[Three, Three, Three, Three, Two, Spring],
    other_sources: OtherSources::NEWER,
    knobs: &[centred(Knob::P1, "S1"), centred(Knob::P2, "S2")],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    keys: ONE_PAGE_KEY_AND_EXIT,
    screen: (480, 320),
    simulator_address: simulator!("t15h7"),
    ..RADIO
};

pub static T15_PRO: RadioType = RadioType {
    board: "t15pro",
    name: "Jumper T15 Pro",
    short_name: "T15 Pro",
    switches: &[Three, Three, Three, Three, Two, Spring],
    other_sources: OtherSources::NEWER,
    knobs: &[centred(Knob::P1, "S1"), centred(Knob::P2, "S2")],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    keys: ONE_PAGE_KEY_AND_EXIT,
    screen: (480, 320),
    simulator_address: simulator!("t15pro"),
    ..RADIO
};

pub static T16: RadioType = RadioType {
    board: "t16",
    name: "Jumper T16",
    short_name: "T16",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Off, Off,
    ],
    buttons: 0,
    knobs: WITH_SIX_POSITIONS,
    trims: 6,
    keys: ONE_PAGE_KEY_AND_RTN,
    modules: MANY_MODULES,
    has_gps: true,
    simulator_address: simulator!("t16"),
    ..RADIO
};

pub static T18: RadioType = RadioType {
    board: "t18",
    name: "Jumper T18",
    short_name: "T18",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Off, Off,
    ],
    buttons: 0,
    knobs: WITH_SIX_POSITIONS,
    trims: 6,
    keys: ONE_PAGE_KEY_AND_RTN,
    modules: MANY_MODULES,
    has_gps: true,
    simulator_address: simulator!("t18"),
    ..RADIO
};

pub static T18_H7: RadioType = RadioType {
    board: "t18h7",
    name: "Jumper T18 H7",
    short_name: "T18 H7",
    switches: &[Three, Three, Three, Three, Three, Two, Three, Spring],
    other_sources: OtherSources::SPACE_MOUSE,
    knobs: &[
        plain(Knob::P1, "S1"),
        plain(Knob::P2, "S2"),
        plain(Knob::P3, "S3"),
        plain(Knob::P4, "S4"),
    ],
    trims: 6,
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    keys: ONE_PAGE_KEY_AND_EXIT,
    modules: ModuleSupport {
        speeds: SpeedOrder::From400k,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("t18h7"),
    ..RADIO
};

pub static T22: RadioType = RadioType {
    board: "t22",
    name: "Jumper T22",
    short_name: "T22",
    switches: &[
        Two, Two, Three, Three, Two, Two, Spring, Spring, Spring, Spring, Spring, Spring,
    ],
    other_sources: OtherSources::NEWER,
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        slider(Knob::SL1, "S3"),
        slider(Knob::SL2, "S4"),
        slider(Knob::SL3, "SL"),
        slider(Knob::SL4, "SR"),
    ],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    keys: ONE_PAGE_KEY_AND_EXIT,
    screen: (480, 320),
    simulator_address: simulator!("t22"),
    ..RADIO
};

pub static GX10: RadioType = RadioType {
    board: "gx10",
    name: "RadioMaster GX10",
    short_name: "GX10",
    switches: &[Spring, Three, Three, Spring, Three, Three, Spring, Spring],
    other_sources: OtherSources::NEWER,
    knobs: &[slider(Knob::SL1, "S1"), slider(Knob::SL2, "S2")],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    can_mute_amplifier: false,
    keys: TWO_PAGE_KEYS_AND_EXIT,
    screen: (320, 240),
    modules: ModuleSupport {
        bay: ModuleBay::Small,
        access: Access::Always,
        ..ONLY_CROSSFIRE
    },
    simulator_address: simulator!("gx10"),
    ..RADIO
};

pub static GX15: RadioType = RadioType {
    board: "gx15",
    name: "RadioMaster GX15",
    short_name: "GX15",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Off, Off,
    ],
    other_sources: OtherSources::NEWER,
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
        extra(Knob::EXT1),
        extra(Knob::EXT2),
    ],
    trims: 6,
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    can_mute_amplifier: false,
    keys: TWO_PAGE_KEYS_AND_RTN,
    screen: (480, 320),
    has_gps: true,
    simulator_address: simulator!("gx15"),
    ..RADIO
};

pub static TX15: RadioType = RadioType {
    board: "tx15",
    name: "RadioMaster TX15",
    short_name: "TX15",
    switches: &[Three, Three, Three, Three, Two, Spring],
    other_sources: OtherSources::NEWER,
    knobs: &[plain(Knob::P1, "S1"), plain(Knob::P2, "S2")],
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    can_mute_amplifier: false,
    keys: TWO_PAGE_KEYS_AND_EXIT,
    screen: (480, 320),
    modules: ModuleSupport {
        access: Access::Always,
        ..ONLY_CROSSFIRE
    },
    has_gps: true,
    simulator_address: simulator!("tx15"),
    ..RADIO
};

pub static TX16S: RadioType = RadioType {
    board: "tx16s",
    name: "RadioMaster TX16S",
    short_name: "TX16S",
    switches: &[
        Three, Three, Three, Three, Three, Two, Three, Spring, Off, Off,
    ],
    buttons: 0,
    flex_switches: 2,
    knobs: WITH_SIX_POSITIONS,
    trims: 6,
    keys: TWO_PAGE_KEYS_AND_RTN,
    modules: MANY_MODULES,
    has_gps: true,
    simulator_address: simulator!("tx16s"),
    ..RADIO
};

pub static TX16S_MK3: RadioType = RadioType {
    board: "tx16smk3",
    name: "RadioMaster TX16S MK3",
    short_name: "TX16S MK3",
    switches: &[Three, Three, Three, Three, Three, Two, Three, Two, Off, Off],
    other_sources: OtherSources {
        after_max: &["LIGHT"],
        ..OtherSources::NEWER
    },
    flex_switches: 2,
    knobs: &[
        centred(Knob::P1, "S1"),
        centred(Knob::P2, "S2"),
        slider(Knob::SL1, "LS"),
        slider(Knob::SL2, "RS"),
        extra(Knob::EXT1),
        extra(Knob::EXT2),
    ],
    trims: 6,
    global_variables: 15,
    sensors: 99,
    has_lights: true,
    can_mute_amplifier: false,
    keys: TWO_PAGE_KEYS_AND_RTN,
    screen: (800, 480),
    modules: ModuleSupport {
        access: Access::Always,
        ..ONLY_CROSSFIRE
    },
    has_gps: true,
    simulator_address: simulator!("tx16smk3"),
    ..RADIO
};

pub static H17: RadioType = RadioType {
    board: "h17",
    name: "Senduwing H17",
    short_name: "H17",
    switches: &[Two, Three, Three, Two, Three, Two, Spring, Spring, Two, Two],
    other_sources: OtherSources::SPACE_MOUSE,
    buttons: 0,
    knobs: &[
        plain(Knob::P1, "S1"),
        plain(Knob::SL1, "S2"),
        plain(Knob::SL2, "S3"),
        plain(Knob::P3, "S4"),
        six_positions(Knob::P2, "6POS"),
        extra(Knob::EXT1),
        extra(Knob::EXT2),
    ],
    global_variables: 15,
    sensors: 99,
    keys: TWO_PAGE_KEYS_AND_RTN,
    modules: ModuleSupport {
        access: Access::Always,
        speeds: SpeedOrder::From400k,
        ..ONLY_CROSSFIRE
    },
    has_gps: true,
    simulator_address: simulator!("h17"),
    ..RADIO
};

/// Every colour radio with a simulator module.
pub(crate) const ALL: &[&RadioType] = &[
    &F16,
    &EL18,
    &NB4_PLUS,
    &NV14,
    &PA01,
    &PL18,
    &PL18EV,
    &PL18U,
    &ST16,
    &X10,
    &X10_EXPRESS,
    &X12S,
    &V12,
    &V15,
    &V16,
    &C14,
    &T15,
    &T15_H7,
    &T15_PRO,
    &T16,
    &T18,
    &T18_H7,
    &T22,
    &GX10,
    &GX15,
    &TX15,
    &TX16S,
    &TX16S_MK3,
    &H17,
];
