// SPDX-License-Identifier: GPL-3.0-or-later

//! What a multi-protocol module can send, as the radio knows it from the
//! module's firmware 1.3.4.31. A module with other firmware can have more or
//! fewer.

use std::ops::RangeInclusive;

/// The setting that a protocol has of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolOption {
    FineTune,
    VideoFrequency,
    FixedId,
    /// In steps of 5 Hz from 50 Hz.
    ServoRate,
    Telemetry,
    RfChannel,
    /// One without a name.
    Other,
}

impl ProtocolOption {
    pub(crate) fn range(self) -> RangeInclusive<i32> {
        match self {
            ProtocolOption::ServoRate => 0..=70,
            ProtocolOption::Telemetry => 0..=3,
            ProtocolOption::RfChannel => -1..=84,
            _ => -128..=127,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct MultiProtocol {
    /// Counted from 1, as in the module's documents.
    pub number: u8,
    pub name: &'static str,
    /// With their numbers. Empty if there is no choice.
    pub subtypes: &'static [(u8, &'static str)],
    pub has_failsafe: bool,
    /// Whether the module changes the order of the channels.
    pub maps_channels: bool,
    pub option: Option<ProtocolOption>,
}

pub(crate) const DSM: u8 = 6;
const OPEN_LRS: u8 = 27;
const BUGS: u8 = 41;
const BUG_MINI: u8 = 42;
/// Those that turn the module into a receiver.
const RECEIVERS: [u8; 4] = [55, 56, 59, 70];

/// The highest subtype of a protocol that the radio doesn't know.
pub(crate) const MAX_UNKNOWN_SUBTYPE: i32 = 7;

impl MultiProtocol {
    /// In the order of their numbers.
    pub const ALL: &'static [MultiProtocol] = PROTOCOLS;

    pub fn find(number: u8) -> Option<&'static MultiProtocol> {
        PROTOCOLS.iter().find(|protocol| protocol.number == number)
    }
}

/// The highest receiver number of a protocol.
pub(crate) fn max_receiver(protocol: Option<u8>) -> u8 {
    match protocol {
        Some(OPEN_LRS) => 4,
        Some(BUGS | BUG_MINI) => 15,
        _ => 63,
    }
}

/// Whether the module can bind when a channel tells it to.
pub(crate) fn binds_on_channel(protocol: u8) -> bool {
    protocol != DSM && !RECEIVERS.contains(&protocol)
}

const fn protocol(
    number: u8,
    name: &'static str,
    subtypes: &'static [(u8, &'static str)],
    has_failsafe: bool,
    maps_channels: bool,
    option: Option<ProtocolOption>,
) -> MultiProtocol {
    MultiProtocol {
        number,
        name,
        subtypes,
        has_failsafe,
        maps_channels,
        option,
    }
}

use ProtocolOption::{FineTune, FixedId, Other, RfChannel, ServoRate, Telemetry, VideoFrequency};

const PROTOCOLS: &[MultiProtocol] = &[
    protocol(
        1,
        "FlySky",
        &[
            (0, "Flysky"),
            (1, "V9x9"),
            (2, "V6x6"),
            (3, "V912"),
            (4, "CX20"),
        ],
        false,
        true,
        None,
    ),
    protocol(
        2,
        "Hubsan",
        &[(0, "H107"), (1, "H301"), (2, "H501")],
        false,
        false,
        Some(VideoFrequency),
    ),
    protocol(
        3,
        "FrSky D",
        &[(0, "D8"), (1, "Cloned")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(4, "Hisky", &[(0, "Hisky"), (1, "HK310")], true, true, None),
    protocol(
        5,
        "V2x2",
        &[(0, "Std"), (1, "JXD506"), (2, "MR101")],
        false,
        false,
        None,
    ),
    protocol(
        6,
        "DSM",
        &[
            (0, "DSM2_1F"),
            (1, "DSM2_2F"),
            (2, "DSMX_1F"),
            (3, "DSMX_2F"),
            (4, "AUTO"),
            (5, "DSMR_1F"),
            (6, "DSMR"),
            (7, "DSM2_SFC"),
        ],
        false,
        true,
        None,
    ),
    protocol(
        7,
        "Devo",
        &[(0, "8ch"), (1, "10ch"), (2, "12ch"), (3, "6ch"), (4, "7ch")],
        true,
        true,
        Some(FixedId),
    ),
    protocol(
        8,
        "YD717",
        &[
            (0, "Std"),
            (1, "SkyWlkr"),
            (2, "Syma X4"),
            (3, "XINXUN"),
            (4, "NIHUI"),
        ],
        false,
        false,
        None,
    ),
    protocol(9, "KN", &[(0, "WLtoys"), (1, "FeiLun")], false, false, None),
    protocol(10, "SymaX", &[(0, "Std"), (1, "X5C")], false, false, None),
    protocol(
        11,
        "SLT",
        &[
            (0, "SLT_V1"),
            (1, "SLT_V2"),
            (2, "Q100"),
            (3, "Q200"),
            (4, "MR100"),
            (5, "V1_4CH"),
            (6, "RF_SIM"),
        ],
        false,
        true,
        Some(FineTune),
    ),
    protocol(
        12,
        "CX10",
        &[
            (0, "Green"),
            (1, "Blue"),
            (2, "DM007"),
            (4, "JC3015a"),
            (5, "JC3015b"),
            (6, "MK33041"),
        ],
        false,
        false,
        None,
    ),
    protocol(13, "CG023", &[(0, "Std"), (1, "YD829")], false, false, None),
    protocol(
        14,
        "Bayang",
        &[
            (0, "Std"),
            (1, "H8S3D"),
            (2, "X16 AH"),
            (3, "IRDrone"),
            (4, "DHD D4"),
            (5, "QX100"),
        ],
        false,
        false,
        Some(Telemetry),
    ),
    protocol(
        15,
        "FrSky X",
        &[
            (0, "CH_16"),
            (1, "CH_8"),
            (2, "EU_16"),
            (3, "EU_8"),
            (4, "Cloned"),
            (5, "Clon_8"),
        ],
        true,
        false,
        Some(FineTune),
    ),
    protocol(16, "ESky", &[(0, "Std"), (1, "ET4")], false, true, None),
    protocol(
        17,
        "MT99XX",
        &[
            (0, "MT"),
            (1, "H7"),
            (2, "YZ"),
            (3, "LS"),
            (4, "FY805"),
            (5, "A180"),
            (6, "Dragon"),
            (7, "F949G"),
        ],
        false,
        false,
        None,
    ),
    protocol(
        18,
        "MJXq",
        &[
            (0, "WLH08"),
            (1, "X600"),
            (2, "X800"),
            (3, "H26D"),
            (4, "E010"),
            (5, "H26WH"),
            (6, "PHOENIX"),
        ],
        false,
        false,
        None,
    ),
    protocol(19, "Shenqi", &[], false, false, None),
    protocol(
        20,
        "FY326",
        &[(0, "FY326"), (1, "FY319")],
        false,
        false,
        None,
    ),
    protocol(21, "Futaba", &[(0, "SFHSS")], true, true, Some(FineTune)),
    protocol(22, "J6 Pro", &[], false, true, None),
    protocol(23, "FQ777", &[], false, false, None),
    protocol(24, "Assan", &[], false, false, None),
    protocol(25, "FrSky V", &[], false, false, Some(FineTune)),
    protocol(
        26,
        "Hontai",
        &[
            (0, "HONTAI"),
            (1, "JJRCX1"),
            (2, "X5C1"),
            (3, "FQ777_951"),
            (4, "XKK170"),
        ],
        false,
        false,
        None,
    ),
    protocol(
        28,
        "FlSky2A",
        &[
            (0, "PWM_IBUS"),
            (1, "PPM_IBUS"),
            (2, "PWM_SBUS"),
            (3, "PPM_SBUS"),
            (4, "PWM_IB16"),
            (5, "PPM_IB16"),
            (6, "PWM_SB16"),
            (7, "PPM_SB16"),
        ],
        true,
        true,
        Some(ServoRate),
    ),
    protocol(
        29,
        "Q2x2",
        &[(0, "Q222"), (1, "Q242"), (2, "Q282")],
        false,
        false,
        None,
    ),
    protocol(
        30,
        "Walkera",
        &[
            (0, "WK2801"),
            (1, "WK2401"),
            (2, "W6_5_1"),
            (3, "W6_6_1"),
            (4, "W6_HEL"),
            (5, "W6_HEL_I"),
        ],
        true,
        true,
        None,
    ),
    protocol(
        31,
        "Q303",
        &[(0, "Q303"), (1, "CX35"), (2, "CX10D"), (3, "CX10WD")],
        false,
        false,
        None,
    ),
    protocol(32, "GW008", &[], false, false, None),
    protocol(33, "DM002", &[], false, false, None),
    protocol(
        34,
        "Cabell",
        &[(0, "CAB_V3"), (1, "C_TELEM"), (6, "F_SAFE"), (7, "UNBIND")],
        false,
        false,
        Some(Other),
    ),
    protocol(35, "Esky150", &[(0, "4ch"), (1, "7ch")], false, false, None),
    protocol(
        36,
        "H8 3D",
        &[(0, "H8_3D"), (1, "H20H"), (2, "H20Mini"), (3, "H30Mini")],
        false,
        false,
        None,
    ),
    protocol(
        37,
        "Corona",
        &[(0, "COR_V1"), (1, "COR_V2"), (2, "FD_V3")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(
        39,
        "Hitec",
        &[(0, "OPT_FW"), (1, "OPT_HUB"), (2, "MINIMA")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(40, "WFLY", &[(0, "WFR0x")], true, false, None),
    protocol(41, "Bugs", &[], false, false, None),
    protocol(
        42,
        "BugMini",
        &[(0, "BUGSMINI"), (1, "BUGS3H")],
        false,
        false,
        None,
    ),
    protocol(43, "Traxxas", &[(0, "TQ")], false, false, None),
    protocol(44, "NCC1701", &[], false, false, None),
    protocol(45, "E01X", &[(0, "E012"), (1, "E015")], false, false, None),
    protocol(
        46,
        "V911S",
        &[(0, "V911S"), (1, "E119")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(
        47,
        "GD00X",
        &[(0, "GD_V1"), (1, "GD_V2")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(
        48,
        "V761",
        &[(0, "3ch"), (1, "4ch"), (2, "TOPRC")],
        false,
        false,
        None,
    ),
    protocol(
        49,
        "KF606",
        &[(0, "KF606"), (1, "MIG320"), (2, "ZCZ50")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(
        50,
        "Redpine",
        &[(0, "Fast"), (1, "Slow")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(51, "Potensi", &[(0, "A20")], false, false, None),
    protocol(52, "ZSX", &[(0, "280")], false, false, None),
    protocol(53, "Height", &[(0, "5ch"), (1, "8ch")], false, false, None),
    protocol(
        55,
        "FrSkyRX",
        &[(0, "Multi"), (1, "CloneTX"), (2, "EraseTX"), (3, "CPPM")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(
        56,
        "FS2A_RX",
        &[(0, "Multi"), (1, "CPPM")],
        false,
        false,
        None,
    ),
    protocol(
        57,
        "HoTT",
        &[(0, "Sync"), (1, "No_Sync")],
        true,
        false,
        Some(FineTune),
    ),
    protocol(
        58,
        "FX",
        &[(0, "816"), (1, "620"), (2, "9630"), (3, "Q560")],
        false,
        false,
        None,
    ),
    protocol(
        59,
        "BayanRX",
        &[(0, "Multi"), (1, "CPPM")],
        false,
        false,
        None,
    ),
    protocol(
        60,
        "Pelikan",
        &[(0, "Pro"), (1, "Lite"), (2, "SCX24")],
        false,
        true,
        None,
    ),
    protocol(61, "EazyRC", &[], false, false, None),
    protocol(
        62,
        "XK",
        &[(0, "X450"), (1, "X420"), (2, "Cars")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(
        63,
        "XN297DU",
        &[(0, "250K"), (1, "1M"), (2, "2M"), (3, "AUTO")],
        false,
        false,
        Some(RfChannel),
    ),
    protocol(
        64,
        "FrSkyX2",
        &[
            (0, "CH_16"),
            (1, "CH_8"),
            (2, "EU_16"),
            (3, "EU_8"),
            (4, "Cloned"),
        ],
        true,
        false,
        Some(FineTune),
    ),
    protocol(
        65,
        "FrSkyR9",
        &[
            (0, "915MHz"),
            (1, "868MHz"),
            (2, "915_8ch"),
            (3, "868_8ch"),
            (4, "FCC"),
            (6, "FCC_8ch"),
            (7, "--_8ch"),
        ],
        true,
        false,
        None,
    ),
    protocol(66, "Propel", &[(0, "74-Z")], false, false, None),
    protocol(
        67,
        "FrSky L",
        &[(0, "LR12"), (1, "LR12_6ch")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(68, "Skyartc", &[], false, true, Some(FineTune)),
    protocol(69, "ESkyV2", &[(0, "150V2")], false, true, Some(FineTune)),
    protocol(
        70,
        "DSM_RX",
        &[(0, "Multi"), (1, "CloneTX"), (2, "EraseTX"), (3, "CPPM")],
        false,
        true,
        None,
    ),
    protocol(
        71,
        "JJRC345",
        &[(0, "JJRC345"), (1, "SkyTmblr")],
        false,
        false,
        None,
    ),
    protocol(72, "Q90C", &[], false, false, Some(FineTune)),
    protocol(73, "Kyosho", &[(0, "FHSS"), (1, "Hype")], false, true, None),
    protocol(
        74,
        "RadLink",
        &[
            (0, "Surface"),
            (1, "Air"),
            (2, "DumboRC"),
            (3, "RC4G"),
            (4, "Dumbo_P"),
        ],
        false,
        false,
        Some(FineTune),
    ),
    protocol(76, "Realacc", &[(0, "R11")], false, false, None),
    protocol(77, "OMP", &[], false, false, Some(FineTune)),
    protocol(78, "M-Link", &[], true, false, None),
    protocol(79, "WFLY2", &[(0, "RF20x")], true, false, Some(Other)),
    protocol(
        80,
        "E016Hv2",
        &[(0, "E016Hv2")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(81, "E010r5", &[], false, false, None),
    protocol(82, "LOLI", &[], true, false, None),
    protocol(83, "E129", &[(0, "STD"), (1, "C186")], false, false, None),
    protocol(84, "JOYSWAY", &[], false, false, None),
    protocol(85, "E016H", &[], false, false, None),
    protocol(89, "Losi", &[], false, false, None),
    protocol(
        90,
        "MouldKg",
        &[(0, "Analog"), (1, "Digital")],
        false,
        false,
        Some(Other),
    ),
    protocol(91, "Xerall", &[], false, false, None),
    protocol(
        92,
        "MT99XX2",
        &[(0, "PA18"), (1, "SU35")],
        false,
        false,
        None,
    ),
    protocol(93, "Kyosho2", &[(0, "KT-17")], false, false, None),
    protocol(94, "Scorpio", &[], false, true, None),
    protocol(95, "BlueFly", &[], false, false, Some(FineTune)),
    protocol(96, "BumbleB", &[], false, false, Some(FineTune)),
    protocol(
        97,
        "SGF22",
        &[(0, "F22"), (1, "F22S"), (2, "J20")],
        false,
        false,
        None,
    ),
    protocol(98, "Kyosho3", &[], false, false, None),
    protocol(
        99,
        "XK2",
        &[(0, "X4"), (1, "P10")],
        false,
        false,
        Some(FineTune),
    ),
    protocol(100, "YuXiang", &[], false, false, None),
    protocol(
        102,
        "JIABAILE",
        &[(0, "STD"), (1, "GYRO")],
        false,
        false,
        None,
    ),
    protocol(103, "H36", &[], false, false, None),
];
