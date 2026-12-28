// SPDX-License-Identifier: GPL-3.0-or-later

//! The transmitter modules and the trainer in words.

use tx_workshop_model::{
    FailsafeMode, FailsafePosition, MAX_FAILSAFE_POSITION, Module, ModuleKind, ModuleSetting,
    ModuleSetup, ModuleType, MultiProtocol, ProtocolOption, SettingValues, SourceKind, TrainerMode,
};

use crate::Described;
use crate::percent;

pub const INTERNAL: u8 = 1;
pub const EXTERNAL: u8 = 2;
pub const TRAINER: u8 = 3;

/// Where the lost signal's positions start, CH1 first.
pub const FIRST_POSITION: u8 = 10;
pub const UNKNOWN: &str = "Unknown";

pub fn place_label(place: Module) -> &'static str {
    match place {
        Module::Internal => "Internal RF",
        Module::External => "External RF",
    }
}

pub fn kind_label(kind: &ModuleKind) -> String {
    match kind {
        ModuleKind::Off => "Off".into(),
        ModuleKind::Known(module) => module.label().into(),
        ModuleKind::Unknown(name) => format!("{UNKNOWN} ({name})"),
    }
}

pub fn failsafe_label(mode: Option<FailsafeMode>) -> &'static str {
    match mode {
        Some(FailsafeMode::NotSet) => "Not set",
        Some(FailsafeMode::Hold) => "Hold",
        Some(FailsafeMode::Custom) => "Custom",
        Some(FailsafeMode::NoPulses) => "No pulses",
        Some(FailsafeMode::Receiver) => "Receiver",
        None => UNKNOWN,
    }
}

pub fn trainer_label(mode: Option<TrainerMode>) -> &'static str {
    match mode {
        Some(TrainerMode::Off) => "Off",
        Some(TrainerMode::TeacherByCable) => "Master / Jack",
        Some(TrainerMode::StudentByCable) => "Slave / Jack",
        Some(TrainerMode::TeacherBySbusInBay) => "Master / SBUS Module",
        Some(TrainerMode::TeacherByPpmInBay) => "Master / CPPM Module",
        Some(TrainerMode::TeacherBySerialPort) => "Master / Serial",
        Some(TrainerMode::TeacherByBluetooth) => "Master / Bluetooth",
        Some(TrainerMode::StudentByBluetooth) => "Slave / Bluetooth",
        Some(TrainerMode::TeacherByMulti) => "Master / Multi",
        Some(TrainerMode::TeacherByCrossfire) => "Master / CRSF",
        None => UNKNOWN,
    }
}

/// The title of a setting, and what a check box for it says.
pub fn titles(setting: ModuleSetting, setup: &ModuleSetup) -> (&'static str, &'static str) {
    use ModuleSetting as S;
    match setting {
        S::Variant => match setup.module_type() {
            Some(ModuleType::Ppm | ModuleType::Sbus) => ("Telemetry", ""),
            Some(ModuleType::R9mPxx1 | ModuleType::R9mLitePxx1) => ("Region", ""),
            _ => ("Protocol", ""),
        },
        S::Protocol => ("Protocol", ""),
        S::Subtype => ("Subtype", ""),
        S::ProtocolOption => match setup.protocol_option() {
            Some(ProtocolOption::FineTune) => ("RF fine tune", ""),
            Some(ProtocolOption::VideoFrequency) => ("Video frequency", ""),
            Some(ProtocolOption::FixedId) => ("Fixed ID", ""),
            Some(ProtocolOption::ServoRate) => ("Servo update rate", ""),
            Some(ProtocolOption::Telemetry) => ("Telemetry", ""),
            Some(ProtocolOption::RfChannel) => ("RF channel", ""),
            Some(ProtocolOption::Other) | None => ("Option value", ""),
        },
        S::DsmFullThrow => ("Full throw", "Servos can move their full way"),
        S::DsmFastServos => ("Fast servos", "A new position every 11 ms, not 22"),
        S::DsmCloned => ("Cloned", "Uses the number of a cloned transmitter"),
        S::BindOnChannel => ("Bind on channel", "Binds when a channel says so"),
        S::LowPower => ("Low power", "On"),
        S::NoTelemetry => ("Disable telemetry", "On"),
        S::KeepsChannelOrder => ("Disable channel map", "On"),
        S::FrameLength => ("PPM frame", ""),
        S::PulseDelay => ("Pulse", ""),
        S::IsPulsePositive => ("Polarity", "Positive"),
        S::RefreshRate => ("Refresh rate", ""),
        S::IsNotInverted => ("Inversion", "Not inverted"),
        S::Speed => ("Baud rate", ""),
        S::ArmsWithSwitch => ("Arming", "With a switch"),
        S::HasRaw12Bits => ("Raw 12 bits", "On"),
        S::Power => ("RF power", ""),
        S::ReceiverOutput => ("Receiver output", ""),
        S::Transmission => ("Transmission", ""),
        S::Region => ("Region", ""),
        S::SendsAetr => ("Enable AETR", "Sends Ail, Ele, Thr, Rud"),
        S::Antenna => ("Antenna", ""),
    }
}

/// 22.5 ms, and half a millisecond for each step.
pub fn frame(steps: i32) -> String {
    format!("{} ms", percent::from_tenths(225 + 5 * steps))
}

pub fn pulse(steps: i32) -> String {
    format!("{} µs", 300 + 50 * steps)
}

/// The number of a setting that isn't a check box, as people read it.
pub fn number(setting: ModuleSetting, value: i32, setup: &ModuleSetup) -> String {
    match setting {
        ModuleSetting::FrameLength | ModuleSetting::RefreshRate => frame(value),
        ModuleSetting::PulseDelay => pulse(value),
        ModuleSetting::Protocol => {
            let known = u8::try_from(value).ok().and_then(MultiProtocol::find);
            known.map_or(format!("{UNKNOWN} ({value})"), |known| known.name.into())
        }
        ModuleSetting::ProtocolOption
            if setup.protocol_option() == Some(ProtocolOption::ServoRate) =>
        {
            format!("{} Hz", 50 + 5 * value)
        }
        _ => value.to_string(),
    }
}

pub fn channel(index: i32, model: &Described) -> String {
    let channel = u32::try_from(index).ok();
    let name = channel.and_then(|channel| {
        let kind = SourceKind::Channel(channel.try_into().ok()?);
        model.names.get(&kind).map(str::to_owned)
    });
    let own = crate::channel(channel);
    match name {
        Some(name) => format!("{own} {name}"),
        None => own,
    }
}

pub fn channel_range(first: i32, count: i32) -> String {
    format!("CH{} to CH{}", first + 1, first + count)
}

/// What a setting of a module is.
pub fn value_text(setting: ModuleSetting, values: &SettingValues, setup: &ModuleSetup) -> String {
    match (values, setup.value(setting)) {
        (SettingValues::OnOff, Some(0)) => "No".into(),
        (SettingValues::OnOff, Some(_)) => "Yes".into(),
        (SettingValues::Choices(choices), Some(value)) => (choices.iter())
            .find(|(choice, _)| *choice == value)
            .map_or(UNKNOWN.into(), |(_, name)| name.clone()),
        (SettingValues::Range(_), Some(value)) => number(setting, value, setup),
        (_, None) => UNKNOWN.into(),
    }
}

/// Everything about a module that is on, the most important first.
pub fn details(setup: &ModuleSetup, model: &Described) -> Vec<String> {
    let mut parts = Vec::new();
    let mut others = Vec::new();
    for (setting, values) in setup.settings(&model.hardware) {
        let (title, _) = titles(setting, setup);
        let value = setup.value(setting);
        let text = match (&values, value) {
            (SettingValues::OnOff, Some(0)) => continue,
            (SettingValues::OnOff, Some(_)) => title.to_owned(),
            _ => value_text(setting, &values, setup),
        };
        match setting {
            ModuleSetting::Variant | ModuleSetting::Protocol | ModuleSetting::Subtype => {
                parts.push(match text.as_str() {
                    UNKNOWN => format!("{title} {UNKNOWN}"),
                    _ => text,
                });
            }
            ModuleSetting::ArmsWithSwitch => {
                let switch = model.names.switch_label(&setup.arming_switch);
                others.push(format!("Arming {switch}"));
            }
            _ if values == SettingValues::OnOff => others.push(text),
            _ => others.push(format!("{title} {text}")),
        }
    }
    parts.push(channel_range(setup.first_channel, setup.channels));
    if setup.receivers().is_some() {
        parts.push(format!("receiver {}", setup.receiver));
    }
    if setup.has_failsafe() {
        parts.push(format!("failsafe {}", failsafe_label(setup.failsafe)));
    }
    parts.extend(others);
    parts
}

pub fn position_text(position: FailsafePosition) -> String {
    match position {
        FailsafePosition::At(steps) => format!("{}%", percent::from_tenths(tenths(steps))),
        FailsafePosition::Hold => "Hold".into(),
        FailsafePosition::NoPulses => "No pulses".into(),
    }
}

/// Of a percent.
pub fn tenths(steps: i32) -> i32 {
    (f64::from(steps) * 1000. / f64::from(MAX_FAILSAFE_POSITION)).round() as i32
}

/// The channels whose own position for a lost signal counts, from 0.
pub fn custom_channels(model: &Described) -> Vec<i32> {
    let is_sent = |channel: i32| {
        model.modules.iter().any(|setup| {
            let sent = setup.first_channel..setup.first_channel.saturating_add(setup.channels);
            setup.has_failsafe()
                && setup.failsafe == Some(FailsafeMode::Custom)
                && sent.contains(&channel)
        })
    };
    let count = i32::try_from(model.failsafe_positions.len()).unwrap_or(0);
    (0..count).filter(|channel| is_sent(*channel)).collect()
}

/// Each part's number, label, mode and settings.
pub fn parts(model: &Described) -> Vec<(u8, String, String, String)> {
    let mut parts = Vec::new();
    for (number, setup) in [INTERNAL, EXTERNAL].into_iter().zip(&model.modules) {
        let is_there = setup.place == Module::External
            || setup.kind != ModuleKind::Off
            || !model.hardware.radio.internal_modules().is_empty();
        if is_there {
            let details = match setup.module_type() {
                Some(_) => details(setup, model).join(", "),
                None => String::new(),
            };
            let label = place_label(setup.place).into();
            parts.push((number, label, kind_label(&setup.kind), details));
        }
    }
    for channel_number in custom_channels(model) {
        let index = usize::try_from(channel_number).unwrap_or(0);
        let position = model.failsafe_positions[index];
        parts.push((
            FIRST_POSITION + index as u8,
            format!("Failsafe {}", channel(channel_number, model)),
            position_text(position),
            String::new(),
        ));
    }
    let trainer = &model.trainer;
    let details = match trainer.mode {
        Some(TrainerMode::StudentByCable) => format!(
            "{}, {}, {}{}",
            channel_range(trainer.first_channel, trainer.channels),
            frame(trainer.frame_length),
            pulse(trainer.delay),
            if trainer.is_positive {
                ", positive"
            } else {
                ""
            }
        ),
        _ => String::new(),
    };
    let mode = trainer_label(trainer.mode).into();
    parts.push((TRAINER, "Trainer".into(), mode, details));
    parts
}

pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let parts = parts(model).into_iter();
    parts
        .map(|(number, label, mode, details)| {
            let text = match details.is_empty() {
                true => mode,
                false => format!("{mode}: {details}"),
            };
            (number, label, text)
        })
        .collect()
}
