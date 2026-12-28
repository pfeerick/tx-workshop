// SPDX-License-Identifier: GPL-3.0-or-later

//! The two transmitter modules of a model: the built-in one and the one in the
//! bay. Each type of module has settings of its own.

use std::ops::RangeInclusive;

use crate::codes::codes;
use crate::error::Error;
use crate::item::normal_number;
use crate::module_type::ModuleType;
use crate::multi_protocol::{
    DSM, MAX_UNKNOWN_SUBTYPE, MultiProtocol, ProtocolOption, binds_on_channel, max_receiver,
};
use crate::names::{Support, Switch, SwitchKind};
use crate::radios::{Hardware, RadioType};
use crate::section::{Layout, Reader, Section, SectionKind, plain_number};
use crate::special_function::Module;
use crate::trainer::{PPM_DELAYS, PPM_FRAMES};

/// Where the custom positions for a lost signal end: 100% in either direction.
pub const MAX_FAILSAFE_POSITION: i32 = 1024;
const HOLD: i32 = 2000;
const NO_PULSES: i32 = 2001;
const CHANNELS: i32 = 32;

/// The ID that receivers were registered with.
pub(crate) const REGISTRATION_ID: SectionKind = SectionKind {
    texts: &["modelRegistrationID"],
    ..SectionKind::value("modelRegistrationID", plain_number)
};
pub(crate) const MODULE_DATA: SectionKind = SectionKind {
    key: "moduleData",
    layout: Layout::Numbered,
    values: &[
        "type",
        "antennaMode",
        "subType",
        "channelsStart",
        "channelsCount",
        "failsafeMode",
    ],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |path, text| match (path.rsplit('.').next(), text) {
        (Some("type"), "TYPE_NONE")
        | (Some("antennaMode"), "MODE_PER_MODEL")
        | (Some("failsafeMode"), "NOT_SET")
        | (Some("channelsCount"), "8")
        | (Some("crsfArmingTrigger"), "NONE") => None,
        (Some("channelsCount"), _) => Some(text.as_bytes().to_vec()),
        _ => normal_number(text),
    },
};

pub(crate) const FAILSAFE_DATA: SectionKind = SectionKind {
    key: "failsafeChannels",
    layout: Layout::Numbered,
    values: &["val"],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |_, text| normal_number(text),
};

codes! {
    /// What the receiver does when it loses the signal.
    FailsafeMode {
        /// The radio warns until something is chosen.
        NotSet = "NOT_SET",
        /// Each channel stays where it was.
        Hold = "HOLD",
        /// Each channel goes to its own position. See
        /// [`Model::failsafe_positions`](crate::Model::failsafe_positions).
        Custom = "CUSTOM",
        NoPulses = "NOPULSES",
        /// As set in the receiver.
        Receiver = "RECEIVER",
    }
}

/// Where a channel goes when the signal is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailsafePosition {
    /// From -1024 (-100%) to 1024 (100%).
    At(i32),
    Hold,
    NoPulses,
}

impl FailsafePosition {
    fn parse(text: &str) -> FailsafePosition {
        match text.parse().unwrap_or(0) {
            HOLD => FailsafePosition::Hold,
            NO_PULSES => FailsafePosition::NoPulses,
            position => FailsafePosition::At(position),
        }
    }

    fn code(self) -> i32 {
        match self {
            FailsafePosition::At(position) => position,
            FailsafePosition::Hold => HOLD,
            FailsafePosition::NoPulses => NO_PULSES,
        }
    }
}

/// What a model has in one of the two places.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleKind {
    Off,
    Known(ModuleType),
    /// A type that this library doesn't know.
    Unknown(String),
}

/// A setting that only some types of module have. All of them are numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModuleSetting {
    /// The kind of receiver, region or telemetry.
    Variant,
    /// The protocol of a multi-protocol module. See [`MultiProtocol`].
    Protocol,
    /// What the protocol calls its subtype.
    Subtype,
    /// The setting that the protocol has of its own.
    ProtocolOption,
    /// Whether servos can move their full way. For the protocol DSM, as are the
    /// next two.
    DsmFullThrow,
    /// Whether servos get a new position every 11 ms instead of 22.
    DsmFastServos,
    /// Whether it uses the number of a transmitter that it was cloned from.
    DsmCloned,
    /// Whether the module binds when a channel tells it to.
    BindOnChannel,
    LowPower,
    NoTelemetry,
    /// Whether the module leaves the order of the channels alone.
    KeepsChannelOrder,
    /// The time between two frames of PPM: 22.5 ms, plus half a millisecond
    /// times this.
    FrameLength,
    /// The length of a PPM pulse: 300 µs, plus 50 µs times this.
    PulseDelay,
    IsPulsePositive,
    /// The time between two frames of SBUS: 22.5 ms, plus half a millisecond
    /// times this.
    RefreshRate,
    IsNotInverted,
    /// The speed of the line to the module.
    Speed,
    /// Whether a switch arms the model instead of channel 5. Only for ExpressLRS
    /// 4.0 or later. The switch is [`ModuleSetup::arming_switch`].
    ArmsWithSwitch,
    HasRaw12Bits,
    Power,
    /// What the receiver sends to the servos.
    ReceiverOutput,
    /// How AFHDS3 sends, which also decides how many channels arrive.
    Transmission,
    Region,
    /// Whether the channels go out in the order aileron, elevator, throttle,
    /// rudder.
    SendsAetr,
    /// Which antenna the built-in module uses, on the few radios that can switch
    /// it. Warn before choosing the external one: transmitting without an
    /// antenna can damage the module.
    Antenna,
}

/// The names of [`ModuleSetting::Antenna`] in the file.
const ANTENNAS: [&str; 3] = ["MODE_INTERNAL", "MODE_ASK", "MODE_EXTERNAL"];

/// What a setting can be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingValues {
    /// 0 is off and 1 is on.
    OnOff,
    /// Each with the number to set and its name, in the order to show them.
    Choices(Vec<(i32, String)>),
    Range(RangeInclusive<i32>),
}

impl SettingValues {
    fn choices<const N: usize>(names: [&str; N]) -> SettingValues {
        let names = names.into_iter().map(str::to_owned);
        SettingValues::Choices((0..).zip(names).collect())
    }

    pub fn contains(&self, value: i32) -> bool {
        match self {
            SettingValues::OnOff => (0..=1).contains(&value),
            SettingValues::Choices(choices) => choices.iter().any(|(choice, _)| *choice == value),
            SettingValues::Range(range) => range.contains(&value),
        }
    }
}

/// The names of the variants of a type in the file, and those to show.
fn variants(module: ModuleType) -> &'static [(&'static str, &'static str)] {
    match module {
        ModuleType::Ppm => &[("NOTLM", "No telemetry"), ("MLINK", "M-Link")],
        ModuleType::XjtPxx1 | ModuleType::XjtLitePxx2 => {
            &[("D16", "D16"), ("D8", "D8"), ("LR12", "LR12")]
        }
        ModuleType::IsrmPxx2 => &[("ACCESS", "ACCESS"), ("D16", "D16")],
        ModuleType::R9mPxx1 | ModuleType::R9mLitePxx1 => &[
            ("FCC", "FCC"),
            ("EU", "EU"),
            ("EUPLUS", "EU+"),
            ("AUPLUS", "AU+"),
        ],
        ModuleType::Dsm2 => &[("LP45", "LP45"), ("DSM2", "DSM2"), ("DSMX", "DSMX")],
        ModuleType::Sbus => &[("0", "No telemetry"), ("1", "S.Port")],
        ModuleType::FlyskyAfhds2a => &[("AFHDS2A", "AFHDS2A")],
        ModuleType::FlyskyAfhds3 => &[("AFHDS3", "AFHDS3")],
        _ => &[("0", "")],
    }
}

/// The settings below `mod` that the radio gives to a type when a person
/// chooses it, in its order.
fn new_settings(module: ModuleType) -> (&'static str, &'static [(&'static str, &'static str)]) {
    match module {
        ModuleType::Ppm | ModuleType::Dsm2 => (
            "ppm",
            &[
                ("delay", "0"),
                ("pulsePol", "0"),
                ("outputType", "0"),
                ("frameLength", "0"),
            ],
        ),
        ModuleType::XjtPxx1 | ModuleType::R9mPxx1 | ModuleType::R9mLitePxx1 => (
            "pxx",
            &[
                ("power", "0"),
                ("receiverTelemetryOff", "0"),
                ("receiverHigherChannels", "0"),
            ],
        ),
        ModuleType::IsrmPxx2
        | ModuleType::XjtLitePxx2
        | ModuleType::R9mPxx2
        | ModuleType::R9mLitePxx2
        | ModuleType::R9mLiteProPxx2 => ("pxx2", &[("receivers", "0"), ("racingMode", "0")]),
        ModuleType::Crossfire => (
            "crsf",
            &[
                ("telemetryBaudrate", "0"),
                ("crsfArmingMode", "0"),
                ("crsfArmingTrigger", "NONE"),
                ("spare3", "0"),
            ],
        ),
        ModuleType::Multi => (
            "multi",
            &[
                ("disableTelemetry", "0"),
                ("disableMapping", "0"),
                ("autoBindMode", "0"),
                ("lowPowerMode", "0"),
                ("receiverTelemetryOff", "0"),
                ("receiverHigherChannels", "0"),
                ("optionValue", "0"),
            ],
        ),
        ModuleType::Ghost => ("ghost", &[("raw12bits", "0"), ("telemetryBaudrate", "0")]),
        ModuleType::Sbus => ("sbus", &[("noninverted", "0"), ("refreshRate", "-31")]),
        ModuleType::FlyskyAfhds2a => (
            "flysky",
            &[("mode", "0"), ("rfPower", "0"), ("reserved", "0")],
        ),
        ModuleType::FlyskyAfhds3 => (
            "afhds3",
            &[
                ("emi", "2"),
                ("telemetry", "1"),
                ("phyMode", "0"),
                ("reserved", "0"),
                ("rfPower", "0"),
            ],
        ),
        ModuleType::LemonDsmp => ("dsmp", &[("flags", "0"), ("enableAETR", "0")]),
    }
}

/// The frame length of PPM that suits a number of channels.
pub(crate) fn frame_for(channels: i32) -> i32 {
    (4 * (channels - 8)).clamp(0, *PPM_FRAMES.end())
}

/// Change it with [`Model::edit_module`](crate::Model::edit_module).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModuleSetup {
    pub place: Module,
    pub kind: ModuleKind,
    /// The first channel that it sends, counted from 0.
    pub first_channel: i32,
    pub channels: i32,
    /// `None` if the file has one that this library doesn't know.
    pub failsafe: Option<FailsafeMode>,
    /// The receiver's number, which should be different for each model. It says
    /// which model a receiver belongs to.
    pub receiver: i32,
    /// For [`ModuleSetting::ArmsWithSwitch`].
    pub arming_switch: Switch,
    /// The receivers that have been registered with ACCESS.
    pub registered_receivers: Vec<String>,
    /// Everything that its type has a setting for, with `None` for what this
    /// library doesn't know.
    values: Vec<(ModuleSetting, Option<i32>)>,
}

fn entry(place: Module) -> &'static str {
    match place {
        Module::Internal => "0",
        Module::External => "1",
    }
}

/// Where the receiver's number is in the model's header.
pub(crate) fn receiver_path(place: Module) -> [&'static str; 3] {
    ["modelId", entry(place), "val"]
}

impl ModuleSetup {
    pub(crate) fn read(modules: &Reader, receiver: &str, place: Module) -> ModuleSetup {
        let entry = entry(place);
        let text = |key| modules.get(&[entry, key]);
        let name = text("type");
        let kind = match ModuleType::read(&name, &text("subType")) {
            Some(module) => ModuleKind::Known(module),
            None if name.is_empty() || name == "TYPE_NONE" => ModuleKind::Off,
            None => ModuleKind::Unknown(name),
        };
        let mut setup = ModuleSetup {
            place,
            kind,
            first_channel: text("channelsStart").parse().unwrap_or(0),
            channels: text("channelsCount").parse().unwrap_or(8),
            failsafe: match text("failsafeMode").as_str() {
                "" => Some(FailsafeMode::NotSet),
                mode => FailsafeMode::parse(mode),
            },
            receiver: receiver.parse().unwrap_or(0),
            arming_switch: match modules.get(&[entry, "mod", "crsf", "crsfArmingTrigger"]) {
                name if name.is_empty() => SwitchKind::None.into(),
                name => Switch::parse(&name),
            },
            registered_receivers: ["0", "1", "2"]
                .map(|n| modules.get(&[entry, "mod", "pxx2", "receiverName", n, "val"]))
                .into_iter()
                .filter(|name| !name.is_empty())
                .collect(),
            values: Vec::new(),
        };
        setup.values = (setup.settings_of_type().into_iter())
            .map(|setting| (setting, setup.read_value(modules, setting)))
            .collect();
        if let Some(fixed) = setup.fixed_channels() {
            setup.channels = fixed;
        }
        setup
    }

    pub fn module_type(&self) -> Option<ModuleType> {
        match self.kind {
            ModuleKind::Known(module) => Some(module),
            _ => None,
        }
    }

    /// What one of its settings is. `None` if this type doesn't have it, or if
    /// the file has something that this library doesn't know.
    pub fn value(&self, setting: ModuleSetting) -> Option<i32> {
        let mut values = self.values.iter();
        values.find(|(own, _)| *own == setting)?.1
    }

    /// The protocol of a multi-protocol module, if it is a known one.
    pub fn protocol(&self) -> Option<&'static MultiProtocol> {
        MultiProtocol::find(self.protocol_number()?)
    }

    fn protocol_number(&self) -> Option<u8> {
        self.value(ModuleSetting::Protocol)?.try_into().ok()
    }

    /// The setting that its protocol has of its own, for
    /// [`ModuleSetting::ProtocolOption`].
    pub fn protocol_option(&self) -> Option<ProtocolOption> {
        match (self.protocol_number()?, self.protocol()) {
            (DSM, _) => None,
            (_, Some(protocol)) => protocol.option,
            (_, None) => Some(ProtocolOption::Other),
        }
    }

    fn settings_of_type(&self) -> Vec<ModuleSetting> {
        use ModuleSetting as S;
        let Some(module) = self.module_type() else {
            return Vec::new();
        };
        let own: &[S] = match module {
            ModuleType::Ppm => &[S::FrameLength, S::PulseDelay, S::IsPulsePositive],
            ModuleType::R9mPxx1 | ModuleType::R9mLitePxx1 => &[S::Power],
            ModuleType::Crossfire => &[S::Speed, S::ArmsWithSwitch],
            ModuleType::Multi => &[
                S::Protocol,
                S::Subtype,
                S::ProtocolOption,
                S::DsmCloned,
                S::DsmFullThrow,
                S::DsmFastServos,
                S::BindOnChannel,
                S::LowPower,
                S::NoTelemetry,
                S::KeepsChannelOrder,
            ],
            ModuleType::Ghost => &[S::HasRaw12Bits],
            ModuleType::Sbus => &[S::RefreshRate, S::IsNotInverted],
            ModuleType::FlyskyAfhds2a => &[S::ReceiverOutput, S::Power],
            ModuleType::FlyskyAfhds3 => &[S::Transmission, S::Region, S::Power],
            ModuleType::LemonDsmp => &[S::SendsAetr],
            _ => &[],
        };
        let variant = (variants(module).len() > 1).then_some(S::Variant);
        let antenna = (self.place == Module::Internal).then_some(S::Antenna);
        (variant.into_iter())
            .chain(own.iter().copied())
            .chain(antenna)
            .collect()
    }

    fn read_value(&self, modules: &Reader, setting: ModuleSetting) -> Option<i32> {
        let module = self.module_type()?;
        let entry = entry(self.place);
        match setting {
            ModuleSetting::Variant => {
                let name = modules.get(&[entry, "subType"]);
                if name.is_empty() {
                    return Some(0);
                }
                let mut names = variants(module).iter();
                let index = names.position(|(code, _)| *code == name)?;
                index.try_into().ok()
            }
            ModuleSetting::Antenna => match modules.get(&[entry, "antennaMode"]).as_str() {
                // The radio treats this as the internal one.
                "" | "MODE_PER_MODEL" => Some(0),
                name => (0..)
                    .zip(ANTENNAS)
                    .find(|(_, own)| *own == name)
                    .map(|(n, _)| n),
            },
            ModuleSetting::Protocol | ModuleSetting::Subtype => {
                let (protocol, subtype) = read_protocol(&modules.get(&[entry, "subType"]))?;
                Some(if setting == ModuleSetting::Protocol {
                    protocol
                } else {
                    subtype
                })
            }
            _ => {
                let [section, key] = path(module, setting)?;
                let text = modules.get(&[entry, "mod", section, key]);
                let number = if text.is_empty() {
                    0
                } else {
                    text.parse().ok()?
                };
                Some(match dsm_bit(setting) {
                    Some(bit) => (number & bit != 0).into(),
                    None => number,
                })
            }
        }
    }

    /// The settings to show for it, with what each can be. What they are is in
    /// [`value`](Self::value), which can also be something else than what is
    /// offered.
    pub fn settings(&self, hardware: &Hardware) -> Vec<(ModuleSetting, SettingValues)> {
        let settings = self.values.iter();
        settings
            .filter_map(|(setting, _)| Some((*setting, self.offered(*setting, hardware)?)))
            .collect()
    }

    /// `None` if the setting does nothing at present.
    fn offered(&self, setting: ModuleSetting, hardware: &Hardware) -> Option<SettingValues> {
        use ModuleSetting as S;
        let module = self.module_type()?;
        let is_dsm = self.protocol_number() == Some(DSM);
        let on_off = |is_offered: bool| is_offered.then_some(SettingValues::OnOff);
        match setting {
            S::Variant => {
                let names = variants(module).iter().map(|(_, name)| (*name).to_owned());
                Some(SettingValues::Choices((0..).zip(names).collect()))
            }
            S::Protocol => Some(SettingValues::Range(1..=i32::from(u8::MAX))),
            S::Subtype => match self.protocol() {
                Some(protocol) if protocol.subtypes.is_empty() => None,
                Some(protocol) => {
                    let subtypes = protocol.subtypes.iter();
                    let subtypes =
                        subtypes.map(|(number, name)| (i32::from(*number), (*name).into()));
                    Some(SettingValues::Choices(subtypes.collect()))
                }
                None => Some(SettingValues::Range(0..=MAX_UNKNOWN_SUBTYPE)),
            },
            S::ProtocolOption => match self.protocol_option()? {
                ProtocolOption::Telemetry => Some(SettingValues::choices([
                    "Off",
                    "On",
                    "Off, extra channels",
                    "On, extra channels",
                ])),
                option => Some(SettingValues::Range(option.range())),
            },
            S::DsmFullThrow | S::DsmFastServos | S::DsmCloned => on_off(is_dsm),
            S::BindOnChannel => on_off(self.protocol_number().is_some_and(binds_on_channel)),
            S::NoTelemetry => {
                on_off(hardware.radio.modules.offers_no_telemetry || self.value(setting) != Some(0))
            }
            S::KeepsChannelOrder => on_off(self.protocol().is_none_or(|p| p.maps_channels)),
            S::FrameLength => Some(SettingValues::Range(PPM_FRAMES)),
            S::PulseDelay => Some(SettingValues::Range(PPM_DELAYS)),
            S::RefreshRate => Some(SettingValues::Range(-33..=20)),
            S::Speed if self.place == Module::Internal => None,
            S::Speed => {
                let speeds = hardware.radio.external_speeds().into_iter();
                let choices = speeds.map(|(number, name)| (number, name.to_owned()));
                Some(SettingValues::Choices(choices.collect()))
            }
            S::LowPower
            | S::IsPulsePositive
            | S::IsNotInverted
            | S::ArmsWithSwitch
            | S::HasRaw12Bits
            | S::SendsAetr => Some(SettingValues::OnOff),
            S::Power => self.powers(module, hardware),
            S::ReceiverOutput => Some(SettingValues::choices([
                "PWM, iBUS",
                "PWM, SBUS",
                "PPM, iBUS",
                "PPM, SBUS",
            ])),
            S::Transmission => Some(SettingValues::choices([
                "Classic, 18 channels",
                "C-Fast, 10 channels",
                "Routine, 18 channels",
                "Fast, 8 channels",
                "Lora, 12 channels",
            ])),
            S::Antenna if !hardware.offers_antenna(module) => None,
            S::Antenna => {
                let external = hardware.radio.external_antenna();
                Some(SettingValues::choices(["Internal", "Ask", external]))
            }
            S::Region => Some(SettingValues::Choices(vec![
                (1, "CE".to_owned()),
                (2, "FCC".to_owned()),
            ])),
        }
    }

    fn powers(&self, module: ModuleType, hardware: &Hardware) -> Option<SettingValues> {
        let variant = self.variant_name();
        match module {
            ModuleType::R9mPxx1 if variant == "EU" => Some(SettingValues::choices([
                "25 mW, 8 channels",
                "25 mW, 16 channels",
                "200 mW, no telemetry",
                "500 mW, no telemetry",
            ])),
            ModuleType::R9mLitePxx1 if variant == "EU" => Some(SettingValues::choices([
                "25 mW, 8 channels",
                "25 mW, 16 channels",
                "100 mW, no telemetry",
            ])),
            ModuleType::R9mLitePxx1 if hardware.radio.has_fixed_r9m_lite_power() => None,
            // The radios that let a person choose offer the powers of the bigger
            // R9M, but this one doesn't reach them.
            ModuleType::R9mLitePxx1 => Some(SettingValues::choices(["10 mW", "100 mW"])),
            ModuleType::R9mPxx1 => {
                Some(SettingValues::choices(["10 mW", "100 mW", "500 mW", "1 W"]))
            }
            ModuleType::FlyskyAfhds2a => Some(SettingValues::choices(["Normal", "High"])),
            ModuleType::FlyskyAfhds3 if self.place == Module::External => {
                Some(SettingValues::choices([
                    "25 mW", "50 mW", "100 mW", "250 mW", "500 mW", "1 W", "2 W",
                ]))
            }
            ModuleType::FlyskyAfhds3 if hardware.radio.modules.sets_internal_power => {
                Some(SettingValues::choices([
                    "25 mW", "50 mW", "100 mW", "250 mW", "500 mW",
                ]))
            }
            _ => None,
        }
    }

    fn variant_name(&self) -> &'static str {
        let variant = self.value(ModuleSetting::Variant);
        self.module_type()
            .and_then(|module| {
                let index = usize::try_from(variant?).ok()?;
                variants(module).get(index)
            })
            .map_or("", |(code, _)| code)
    }

    /// Whether its receivers are registered with an ID, as FrSky's ACCESS does. See
    /// [`Model::registration_id`](crate::Model::registration_id).
    pub fn registers_receivers(&self) -> bool {
        match self.module_type() {
            Some(ModuleType::IsrmPxx2) => self.variant_name() != "D16",
            Some(ModuleType::R9mPxx2 | ModuleType::R9mLitePxx2 | ModuleType::R9mLiteProPxx2) => {
                true
            }
            _ => false,
        }
    }

    /// The number of channels, for a type that always sends the same number.
    fn fixed_channels(&self) -> Option<i32> {
        match self.module_type()? {
            ModuleType::Crossfire | ModuleType::Ghost | ModuleType::Sbus => Some(16),
            _ => None,
        }
    }

    /// How many channels it can send. Its last one can't be past CH32 either.
    pub fn channel_counts(&self) -> RangeInclusive<i32> {
        if let Some(fixed) = self.fixed_channels() {
            return fixed..=fixed;
        }
        let most = match (self.module_type(), self.variant_name()) {
            (Some(ModuleType::XjtPxx1 | ModuleType::XjtLitePxx2), "D8") => 8,
            (Some(ModuleType::XjtPxx1 | ModuleType::XjtLitePxx2), "LR12") => 12,
            (Some(ModuleType::R9mPxx1 | ModuleType::R9mLitePxx1), "EU")
                if self.value(ModuleSetting::Power) == Some(0) =>
            {
                8
            }
            (Some(ModuleType::IsrmPxx2), "ACCESS") => 24,
            (Some(ModuleType::Dsm2), _) => 6,
            (Some(ModuleType::FlyskyAfhds2a), _) => 14,
            (Some(ModuleType::FlyskyAfhds3), _) => 18,
            _ => 16,
        };
        1..=most
    }

    /// The channels that it can start with.
    pub fn first_channels(&self) -> RangeInclusive<i32> {
        match self.module_type() {
            Some(ModuleType::LemonDsmp) => 0..=0,
            _ => 0..=(CHANNELS - self.channels).max(0),
        }
    }

    /// Whether the radio has a setting for what happens when the signal is lost.
    /// Otherwise the receiver has one of its own, or none.
    pub fn has_failsafe(&self) -> bool {
        match self.module_type() {
            Some(ModuleType::XjtPxx1 | ModuleType::XjtLitePxx2) => self.variant_name() == "D16",
            Some(ModuleType::Multi) => self.protocol().is_none_or(|p| p.has_failsafe),
            Some(
                ModuleType::IsrmPxx2
                | ModuleType::R9mPxx1
                | ModuleType::R9mPxx2
                | ModuleType::R9mLitePxx1
                | ModuleType::R9mLitePxx2
                | ModuleType::R9mLiteProPxx2
                | ModuleType::FlyskyAfhds2a
                | ModuleType::FlyskyAfhds3,
            ) => true,
            _ => false,
        }
    }

    /// Whether receivers of the one can also belong to the other, if they have the
    /// same number.
    pub(crate) fn shares_receivers_with(&self, other: &ModuleSetup) -> bool {
        self.receivers().is_some()
            && self.kind == other.kind
            && self.protocol_number() == other.protocol_number()
    }

    /// The numbers that its receiver can have. `None` if it has none.
    pub fn receivers(&self) -> Option<RangeInclusive<i32>> {
        let highest = match self.module_type()? {
            ModuleType::Ppm | ModuleType::Ghost | ModuleType::Sbus | ModuleType::FlyskyAfhds2a => {
                return None;
            }
            ModuleType::XjtPxx1 | ModuleType::XjtLitePxx2 if self.variant_name() == "D8" => {
                return None;
            }
            ModuleType::Dsm2 => 20,
            ModuleType::FlyskyAfhds3 => 19,
            ModuleType::Multi => max_receiver(self.protocol_number()),
            _ => 63,
        };
        Some(0..=highest.into())
    }
}

/// The two numbers of `subType` for a multi-protocol module.
fn read_protocol(text: &str) -> Option<(i32, i32)> {
    if text.is_empty() {
        return Some((1, 0));
    }
    let (protocol, subtype) = text.split_once(',')?;
    let number = |text: &str| text.trim().parse().ok();
    Some((number(protocol)?, number(subtype)?))
}

/// Where a setting is, below `mod`.
fn path(module: ModuleType, setting: ModuleSetting) -> Option<[&'static str; 2]> {
    use ModuleSetting as S;
    Some(match (setting, module) {
        (S::Variant | S::Protocol | S::Subtype | S::Antenna, _) => return None,
        (S::ProtocolOption | S::DsmFullThrow | S::DsmFastServos | S::DsmCloned, _) => {
            ["multi", "optionValue"]
        }
        (S::BindOnChannel, _) => ["multi", "autoBindMode"],
        (S::LowPower, _) => ["multi", "lowPowerMode"],
        (S::NoTelemetry, _) => ["multi", "disableTelemetry"],
        (S::KeepsChannelOrder, _) => ["multi", "disableMapping"],
        (S::FrameLength, _) => ["ppm", "frameLength"],
        (S::PulseDelay, _) => ["ppm", "delay"],
        (S::IsPulsePositive, _) => ["ppm", "pulsePol"],
        (S::RefreshRate, _) => ["sbus", "refreshRate"],
        (S::IsNotInverted, _) => ["sbus", "noninverted"],
        (S::Speed, _) => ["crsf", "telemetryBaudrate"],
        (S::ArmsWithSwitch, _) => ["crsf", "crsfArmingMode"],
        (S::HasRaw12Bits, _) => ["ghost", "raw12bits"],
        (S::Power, ModuleType::FlyskyAfhds2a) => ["flysky", "rfPower"],
        (S::Power, ModuleType::FlyskyAfhds3) => ["afhds3", "rfPower"],
        (S::Power, _) => ["pxx", "power"],
        (S::ReceiverOutput, _) => ["flysky", "mode"],
        (S::Transmission, _) => ["afhds3", "phyMode"],
        (S::Region, _) => ["afhds3", "emi"],
        (S::SendsAetr, _) => ["dsmp", "enableAETR"],
    })
}

/// DSM keeps three settings in the option's number.
fn dsm_bit(setting: ModuleSetting) -> Option<i32> {
    match setting {
        ModuleSetting::DsmFullThrow => Some(1),
        ModuleSetting::DsmFastServos => Some(2),
        ModuleSetting::DsmCloned => Some(4),
        _ => None,
    }
}

/// One change to a transmitter module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleEdit {
    /// Turns it on, or off with `None`. Everything but the receiver's number
    /// starts anew. One of
    /// [`Model::module_type_choices`](crate::Model::module_type_choices).
    Type(Option<ModuleType>),
    /// Counted from 0. In [`ModuleSetup::first_channels`].
    FirstChannel(i32),
    /// In [`ModuleSetup::channel_counts`].
    Channels(i32),
    /// If [`ModuleSetup::has_failsafe`].
    Failsafe(FailsafeMode),
    /// In [`ModuleSetup::receivers`]. Changes [`Part::Setup`](crate::Part::Setup),
    /// where the radio keeps it.
    Receiver(i32),
    /// One of
    /// [`Model::arming_switch_choices`](crate::Model::arming_switch_choices).
    ArmingSwitch(Switch),
    /// One of [`ModuleSetup::settings`]. Some change others too, as on the
    /// radio: a new protocol, for example, starts with its usual settings.
    Setting(ModuleSetting, i32),
}

/// Changes a module. `setup` is what it is now, and `types` are those that can
/// be chosen. Returns whether the receiver's number becomes 0.
pub(crate) fn edit(
    modules: &mut Section,
    setup: &ModuleSetup,
    edit: &ModuleEdit,
    types: &[ModuleType],
    hardware: &Hardware,
) -> Result<bool, Error> {
    let entry = entry(setup.place);
    let check = |is_good, error| {
        if is_good {
            Ok(())
        } else {
            Err(Error::BadValue(error))
        }
    };
    if !matches!(edit, ModuleEdit::Type(_)) {
        let is_known = setup.module_type().is_some();
        check(is_known, "this transmitter module isn't on, or isn't known")?;
    }
    match edit {
        ModuleEdit::Type(None) => {
            if setup.kind != ModuleKind::Off {
                modules.remove_entry(entry);
            }
        }
        ModuleEdit::Type(Some(module)) => {
            if setup.module_type() != Some(*module) {
                check(
                    types.contains(module),
                    "the radio can't use this type of module with its present settings",
                )?;
                create(modules, entry, *module);
            }
        }
        ModuleEdit::FirstChannel(first) => {
            if setup.first_channel != *first {
                check(
                    setup.first_channels().contains(first),
                    "the module's last channel can't be past CH32",
                )?;
                modules.set(&[entry, "channelsStart"], &first.to_string());
                if setup.fixed_channels().is_some() {
                    modules.set(&[entry, "channelsCount"], &setup.channels.to_string());
                }
            }
        }
        ModuleEdit::Channels(channels) => {
            if setup.channels != *channels {
                check(
                    setup.channel_counts().contains(channels)
                        && setup.first_channel.saturating_add(*channels) <= CHANNELS,
                    "the module can't send this many channels",
                )?;
                modules.set(&[entry, "channelsCount"], &channels.to_string());
                if setup.module_type() == Some(ModuleType::Ppm) {
                    let length = frame_for(*channels).to_string();
                    modules.set(&[entry, "mod", "ppm", "frameLength"], &length);
                }
            }
        }
        ModuleEdit::Failsafe(mode) => {
            if setup.failsafe != Some(*mode) {
                check(
                    setup.has_failsafe(),
                    "this has no setting for a lost signal",
                )?;
                modules.set(&[entry, "failsafeMode"], mode.code());
            }
        }
        // This is in the header, not here.
        ModuleEdit::Receiver(number) => check(
            setup.receiver == *number || setup.receivers().is_some_and(|all| all.contains(number)),
            "the receiver can't have this number",
        )?,
        ModuleEdit::ArmingSwitch(switch) => {
            if setup.arming_switch != *switch {
                check(
                    setup.module_type() == Some(ModuleType::Crossfire)
                        && is_arming_switch(switch, hardware.radio),
                    "this can't arm the model",
                )?;
                let path = [entry, "mod", "crsf", "crsfArmingTrigger"];
                modules.set(&path, &switch.to_string());
            }
        }
        ModuleEdit::Setting(setting, value) => {
            if setup.value(*setting) != Some(*value) {
                let offered = setup.offered(*setting, hardware);
                check(
                    offered.is_some_and(|values| values.contains(*value)),
                    "the module can't have this setting",
                )?;
                return Ok(set(modules, setup, *setting, *value, hardware));
            }
        }
    }
    Ok(false)
}

/// The ones left out come on by themselves, and would arm the model at once.
pub(crate) fn is_arming_switch(switch: &Switch, radio: &RadioType) -> bool {
    let comes_on_alone = matches!(
        switch.kind,
        SwitchKind::On
            | SwitchKind::Once
            | SwitchKind::Telemetry
            | SwitchKind::Activity
            | SwitchKind::Trainer
    );
    !comes_on_alone && switch.support(radio) == Support::Available && switch.is_writable()
}

fn create(modules: &mut Section, entry: &str, module: ModuleType) {
    modules.remove(&[entry]);
    let mut set = |path: &[&str], value: &str| {
        let path = [&[entry], path].concat();
        modules.set(&path, value);
    };
    set(&["type"], module.name_in_file());
    set(&["antennaMode"], "MODE_PER_MODEL");
    let subtype = match module {
        ModuleType::Multi => "1,0",
        _ => variants(module)[0].0,
    };
    set(&["subType"], subtype);
    set(&["channelsStart"], "0");
    let channels = match module {
        ModuleType::Ppm => 8,
        ModuleType::IsrmPxx2 => 24,
        ModuleType::Dsm2 => 6,
        ModuleType::FlyskyAfhds2a => 14,
        ModuleType::FlyskyAfhds3 => 18,
        ModuleType::LemonDsmp => 12,
        _ => 16,
    };
    set(&["channelsCount"], &channels.to_string());
    set(&["failsafeMode"], FailsafeMode::NotSet.code());
    let (own, settings) = new_settings(module);
    for (key, value) in settings {
        set(&["mod", own, key], value);
    }
}

/// Returns whether the receiver's number becomes 0.
fn set(
    modules: &mut Section,
    before: &ModuleSetup,
    setting: ModuleSetting,
    value: i32,
    hardware: &Hardware,
) -> bool {
    let entry = entry(before.place);
    let Some(module) = before.module_type() else {
        return false;
    };
    match setting {
        ModuleSetting::Variant => {
            let name = usize::try_from(value).ok();
            let name = name.and_then(|index| variants(module).get(index));
            modules.set(&[entry, "subType"], name.map_or("0", |(code, _)| code));
        }
        ModuleSetting::Protocol => {
            let protocol = u8::try_from(value).ok().and_then(MultiProtocol::find);
            let subtype = protocol.and_then(|p| p.subtypes.first());
            let subtype = subtype.map_or(0, |(number, _)| *number);
            modules.set(&[entry, "subType"], &format!("{value},{subtype}"));
            modules.set(&[entry, "failsafeMode"], FailsafeMode::NotSet.code());
            let (own, settings) = new_settings(module);
            for (key, usual) in settings {
                if !modules.get(&[entry, "mod", own, key]).is_empty() {
                    modules.set(&[entry, "mod", own, key], usual);
                }
            }
        }
        ModuleSetting::Antenna => {
            let name = usize::try_from(value).ok().and_then(|n| ANTENNAS.get(n));
            modules.set(&[entry, "antennaMode"], name.unwrap_or(&ANTENNAS[0]));
        }
        ModuleSetting::Subtype => {
            let protocol = before.value(ModuleSetting::Protocol).unwrap_or(1);
            modules.set(&[entry, "subType"], &format!("{protocol},{value}"));
        }
        _ => {
            let Some([own, key]) = path(module, setting) else {
                return false;
            };
            let path = [entry, "mod", own, key];
            let number = match dsm_bit(setting) {
                Some(bit) => {
                    let bits: i32 = modules.get(&path).parse().unwrap_or(0);
                    if value == 1 { bits | bit } else { bits & !bit }
                }
                None => value,
            };
            modules.set(&path, &number.to_string());
            if setting == ModuleSetting::Transmission {
                modules.set(&[entry, "mod", "afhds3", "rfPower"], "0");
            }
        }
    }
    let read = |modules: &Section| ModuleSetup::read(&modules.reader(), "", before.place);
    let after = read(modules);
    let most = *after.channel_counts().end();
    let is_xjt = matches!(module, ModuleType::XjtPxx1 | ModuleType::XjtLitePxx2);
    if setting == ModuleSetting::Variant && is_xjt {
        modules.set(&[entry, "channelsStart"], "0");
        modules.set(&[entry, "channelsCount"], &most.to_string());
    } else if after.channels > most {
        modules.set(&[entry, "channelsCount"], &most.to_string());
    }
    // A power that the new variant doesn't have.
    if setting == ModuleSetting::Variant
        && let Some(power) = after.value(ModuleSetting::Power)
        && power != 0
        && !(after.offered(ModuleSetting::Power, hardware))
            .is_some_and(|powers| powers.contains(power))
    {
        modules.set(&[entry, "mod", "pxx", "power"], "0");
        let most = *read(modules).channel_counts().end();
        if after.channels > most {
            modules.set(&[entry, "channelsCount"], &most.to_string());
        }
    }
    setting == ModuleSetting::Protocol
}

/// Where each channel goes when the signal is lost, CH1 first.
pub(crate) fn read_failsafe(positions: &Section) -> Vec<FailsafePosition> {
    let reader = positions.reader();
    (0..CHANNELS)
        .map(|channel| FailsafePosition::parse(&reader.get(&[&channel.to_string(), "val"])))
        .collect()
}

pub(crate) fn set_failsafe(
    positions: &mut Section,
    channel: u32,
    position: FailsafePosition,
) -> Result<(), Error> {
    let entry = channel.to_string();
    if FailsafePosition::parse(&positions.get(&[&entry, "val"])) == position {
        return Ok(());
    }
    if let FailsafePosition::At(at) = position
        && at.unsigned_abs() > MAX_FAILSAFE_POSITION.unsigned_abs()
    {
        return Err(Error::BadValue(
            "a channel must go to a position from -100% to 100%",
        ));
    }
    positions.set(&[&entry, "val"], &position.code().to_string());
    Ok(())
}

/// Whether `saved` has what the radio makes of a module of `sent` when it saves
/// it without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    let place = if entry == "0" {
        Module::Internal
    } else {
        Module::External
    };
    let read = |section: &Section| ModuleSetup::read(&section.reader(), "", place).kind;
    let (before, after) = (read(sent), read(saved));
    if matches!(before, ModuleKind::Unknown(_)) || !["0", "1"].contains(&entry) {
        return after == ModuleKind::Off || !saved.entries().iter().any(|other| other == entry);
    }
    let ModuleKind::Known(module) = before else {
        return false;
    };
    if after != before {
        return false;
    }
    let (given, view) = (sent.entry_meaning(entry), saved.entry_meaning(entry));
    let is_known = |key: &str| {
        let (own, settings) = new_settings(module);
        let own = key
            .strip_prefix("mod.")
            .and_then(|key| key.strip_prefix(own));
        let own = own.and_then(|key| key.strip_prefix('.'));
        MODULE_DATA.values.contains(&key)
            || own.is_some_and(|key| settings.iter().any(|(setting, _)| *setting == key))
    };
    let mut keys = given.keys().chain(view.keys());
    keys.all(|key| {
        if given.get(key) == view.get(key) {
            return true;
        }
        let text = sent.get(&[&[entry], key.split('.').collect::<Vec<_>>().as_slice()].concat());
        let is_gone = !view.contains_key(key);
        match key.as_str() {
            // The two names of the same module.
            "type" => true,
            "subType" => {
                let usual = match module {
                    ModuleType::Multi => "1,0",
                    _ => variants(module)[0].0,
                };
                let is_unknown = match module {
                    ModuleType::Multi => read_protocol(&text).is_none(),
                    _ => !variants(module).iter().any(|(code, _)| *code == text),
                };
                (text.is_empty() || is_unknown) && saved.get(&[entry, "subType"]) == usual
            }
            "failsafeMode" => is_gone && FailsafeMode::parse(&text).is_none(),
            "antennaMode" => {
                let known = ["MODE_INTERNAL", "MODE_ASK", "MODE_EXTERNAL"];
                is_gone && !known.contains(&text.as_str())
            }
            "mod.crsf.crsfArmingTrigger" => {
                is_gone && Switch::parse(&text).support(radio) != Support::Available
            }
            "mod.crsf.telemetryBaudrate" => {
                radio.drops_speed_4()
                    && text == "4"
                    && saved.get(&[entry, "mod", "crsf", "telemetryBaudrate"]) == "3"
            }
            key => is_gone && !is_known(key),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Model;
    use crate::radios::OtherSettings;
    use crate::trainer::TrainerMode;

    fn names(board: &str) -> Vec<(i32, String)> {
        let mut radios = RadioType::ALL.iter();
        let radio = radios.find(|radio| radio.board == board).unwrap();
        let speeds = radio.external_speeds().into_iter();
        speeds
            .map(|(number, name)| (number, name.to_owned()))
            .collect()
    }

    /// What the simulated radios showed for number 0 in the file (2026-12-27).
    #[test]
    fn radios_number_the_speeds_differently() {
        for (name, boards) in [
            (
                "400k",
                "el18 f16 h17 nb4p nv14 pl18 pl18ev pl18u t15 t16 t18 t18h7 tx16s v15 v16",
            ),
            (
                "115k",
                "c14 gx10 gx15 pa01 st16 t15h7 t15pro t22 tx15 tx16smk3 v12 x10 x10express x12s",
            ),
        ] {
            for board in boards.split(' ') {
                assert!(names(board).contains(&(0, name.to_owned())), "{board}");
            }
        }
        let list = |board| {
            names(board)
                .iter()
                .map(|(n, s)| format!("{n} {s}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            list("t15"),
            ["5 115k", "0 400k", "1 921k", "2 1.87M", "3 3.75M"]
        );
        assert_eq!(list("tx16smk3").last().unwrap(), "5 5.25M");
        assert_eq!(list("v15").last().unwrap(), "4 5.25M");
        assert_eq!(list("x10").last().unwrap(), "3 1.87M");
    }

    /// What the simulated radios offered for the trainer (2026-12-27).
    #[test]
    fn some_radios_take_ppm_in_the_bay() {
        let radios = RadioType::ALL.iter();
        let radios = radios.filter(|radio| radio.modules.has_ppm_trainer_in_bay);
        let mut boards: Vec<_> = radios.map(|radio| radio.board).collect();
        boards.sort_unstable();
        let expected = "boxer f16 gx12 mt12 pocket t12max t14 t15 t16 t18 tx12mk2 tx16s v14 \
                        v14lcd x10 x10express x12s x7access x9d+2019 x9e zorro";
        assert_eq!(boards.join(" "), expected);
    }

    fn hardware(board: &str) -> Hardware {
        let mut radios = RadioType::ALL.iter();
        let radio = radios.find(|radio| radio.board == board).unwrap();
        let mut hardware = Hardware::new(radio, |_, _, _| None, OtherSettings::default());
        hardware.has_antenna_per_model = true;
        hardware.bluetooth_mode = Some("TRAINER".to_owned());
        hardware
    }

    fn model(text: &str) -> Model {
        let text = format!("semver: 3.1.0\nmoduleData:\n{text}");
        Model::from_bytes("model1.yml", text.into_bytes())
    }

    fn offered(model: &Model, place: Module, setting: ModuleSetting, board: &str) -> Vec<String> {
        let settings = model.module(place).settings(&hardware(board));
        let names = settings.into_iter().find(|(own, _)| *own == setting);
        match names {
            Some((_, SettingValues::Choices(choices))) => {
                choices.into_iter().map(|(_, name)| name).collect()
            }
            _ => Vec::new(),
        }
    }

    #[test]
    fn few_radios_can_switch_the_antenna() {
        let (inside, outside) = (Module::Internal, Module::External);
        let antenna = ModuleSetting::Antenna;
        let entry = "      type: TYPE_CROSSFIRE\n      antennaMode: MODE_PER_MODEL\n";
        let mut model = model(&format!("   0:\n{entry}   1:\n{entry}"));
        let names = ["Internal", "Ask", "External"];
        assert_eq!(offered(&model, inside, antenna, "v12"), names);
        assert!(offered(&model, outside, antenna, "v12").is_empty());
        assert!(offered(&model, inside, antenna, "t15").is_empty());
        // The older radios have it only for their own XJT.
        assert!(offered(&model, inside, antenna, "x12s").is_empty());
        let xjt = "   0:\n      type: TYPE_XJT_PXX1\n      antennaMode: MODE_PER_MODEL\n";
        let xjt = Model::from_bytes("", format!("moduleData:\n{xjt}").into_bytes());
        assert_eq!(offered(&xjt, inside, antenna, "x10"), names);
        let names = ["Internal", "Ask", "Internal + External"];
        assert_eq!(offered(&xjt, inside, antenna, "x12s"), names);

        assert_eq!(model.module(inside).value(antenna), Some(0));
        let edit = ModuleEdit::Setting(antenna, 2);
        assert!(
            model
                .edit_module(inside, edit.clone(), &hardware("t15"))
                .is_err()
        );
        model.edit_module(inside, edit, &hardware("v12")).unwrap();
        assert_eq!(model.module(inside).value(antenna), Some(2));
        let text = String::from_utf8(model.to_bytes()).unwrap();
        assert_eq!(text.matches("antennaMode: MODE_EXTERNAL").count(), 1);
    }

    #[test]
    fn a_small_r9m_has_little_power() {
        let powers = |region: &str, board| {
            let entry = "   1:\n      type: TYPE_R9M_LITE_PXX1\n      subType: ";
            let model = model(&format!("{entry}{region}\n"));
            offered(&model, Module::External, ModuleSetting::Power, board).join(", ")
        };
        assert_eq!(powers("EUPLUS", "zorro"), "");
        assert_eq!(powers("FCC", "gx10"), "10 mW, 100 mW");
        assert!(powers("EU", "zorro").ends_with("100 mW, no telemetry"));
    }

    #[test]
    fn some_radios_have_a_trainer_over_bluetooth() {
        let model = model("   1:\n      type: TYPE_GHOST\n");
        let has = |board| {
            let modes = model.trainer_mode_choices(&hardware(board));
            let bluetooth = [
                TrainerMode::TeacherByBluetooth,
                TrainerMode::StudentByBluetooth,
            ];
            bluetooth.iter().all(|mode| modes.contains(mode))
        };
        assert!(has("x12s"));
        assert!(!has("t15") && !has("x9e"));
    }
}
