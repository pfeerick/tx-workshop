// SPDX-License-Identifier: GPL-3.0-or-later

//! Flying with a second radio, one of which belongs to a student.

use crate::codes::codes;
use crate::error::Error;
use crate::item::normal_number;
use crate::module_setup::{ModuleKind, frame_for};
use crate::module_type::ModuleType;
use crate::radios::Hardware;
use crate::section::{Layout, Section, SectionKind};

/// The settings of the PPM signal, for the trainer and for a module.
pub const PPM_FRAMES: std::ops::RangeInclusive<i32> = -20..=35;
pub const PPM_DELAYS: std::ops::RangeInclusive<i32> = -4..=10;

pub(crate) const TRAINER_DATA: SectionKind = SectionKind {
    key: "trainerData",
    layout: Layout::Settings,
    values: &[
        "mode",
        "channelsStart",
        "channelsCount",
        "frameLength",
        "delay",
        "pulsePol",
    ],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |_, text| match text {
        "OFF" => None,
        // The name in older files.
        "MASTER_BATT_COMP" => Some(b"MASTER_SERIAL".to_vec()),
        _ => normal_number(text),
    },
};

codes! {
    /// What the radio does for the trainer.
    TrainerMode {
        Off = "OFF",
        /// It is the teacher's, with a cable in the trainer socket.
        TeacherByCable = "MASTER_TRAINER_JACK",
        /// It is the student's, with a cable.
        StudentByCable = "SLAVE",
        /// It is the teacher's, with an SBUS receiver in the module bay.
        TeacherBySbusInBay = "MASTER_SBUS_EXT",
        /// It is the teacher's, with a PPM receiver in the module bay.
        TeacherByPpmInBay = "MASTER_CPPM_EXT",
        /// It is the teacher's, with SBUS on one of its AUX ports.
        TeacherBySerialPort = "MASTER_SERIAL",
        TeacherByBluetooth = "MASTER_BT",
        StudentByBluetooth = "SLAVE_BT",
        /// It is the teacher's, with a multi-protocol module as receiver.
        TeacherByMulti = "MASTER_MULTI",
        /// It is the teacher's, with an ExpressLRS module. That has to have
        /// version 4.0 or later, which only the radio can see.
        TeacherByCrossfire = "MASTER_CRSF",
    }
}

impl TrainerMode {
    /// Whether it needs the module bay, so that no module can be on there.
    pub fn uses_bay(self) -> bool {
        matches!(
            self,
            TrainerMode::TeacherBySbusInBay | TrainerMode::TeacherByPpmInBay
        )
    }

    /// Whether to offer this. It leaves out only what the radio would leave out
    /// as well, except that nothing here can tell the version of a module.
    pub(crate) fn is_offered(self, hardware: &Hardware, modules: [&ModuleKind; 2]) -> bool {
        let has = |kind| {
            modules
                .iter()
                .any(|module| **module == ModuleKind::Known(kind))
        };
        let [_, external] = modules;
        match self {
            TrainerMode::Off | TrainerMode::TeacherByCable | TrainerMode::StudentByCable => true,
            TrainerMode::TeacherBySbusInBay => {
                *external == ModuleKind::Off && hardware.offers_sbus_trainer_in_bay()
            }
            TrainerMode::TeacherByPpmInBay => {
                *external == ModuleKind::Off && hardware.radio.modules.has_ppm_trainer_in_bay
            }
            TrainerMode::TeacherBySerialPort => hardware.has_trainer_on_aux_port,
            TrainerMode::TeacherByMulti => has(ModuleType::Multi),
            TrainerMode::TeacherByBluetooth | TrainerMode::StudentByBluetooth => {
                hardware.offers_bluetooth_trainer()
            }
            TrainerMode::TeacherByCrossfire => has(ModuleType::Crossfire),
        }
    }
}

/// Change it with [`Model::edit_trainer`](crate::Model::edit_trainer).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Trainer {
    /// `None` if the file has one that this library doesn't know.
    pub mode: Option<TrainerMode>,
    /// Everything below is only for [`TrainerMode::StudentByCable`]: the channels
    /// that the radio sends down the cable. This is the first, counted from 0.
    pub first_channel: i32,
    /// How many channels, 4 to 16.
    pub channels: i32,
    /// The time between two frames: 22.5 ms, plus half a millisecond times this.
    pub frame_length: i32,
    /// The length of a pulse: 300 µs, plus 50 µs times this.
    pub delay: i32,
    pub is_positive: bool,
}

impl Trainer {
    pub(crate) fn read(section: &Section) -> Trainer {
        let reader = section.reader();
        let number = |key| reader.get(&[key]).parse().unwrap_or(0);
        Trainer {
            mode: match reader.get(&["mode"]).as_str() {
                "" => Some(TrainerMode::Off),
                "MASTER_BATT_COMP" => Some(TrainerMode::TeacherBySerialPort),
                mode => TrainerMode::parse(mode),
            },
            first_channel: number("channelsStart"),
            channels: number("channelsCount").saturating_add(8),
            frame_length: number("frameLength"),
            delay: number("delay"),
            is_positive: number("pulsePol") == 1,
        }
    }
}

/// One change to the trainer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrainerEdit {
    /// One of [`Model::trainer_mode_choices`](crate::Model::trainer_mode_choices).
    Mode(TrainerMode),
    /// Counted from 0.
    FirstChannel(i32),
    /// Also sets the frame length that suits them, as on the radio.
    Channels(i32),
    /// In [`PPM_FRAMES`].
    FrameLength(i32),
    /// In [`PPM_DELAYS`].
    Delay(i32),
    IsPositive(bool),
}

impl TrainerEdit {
    /// `choices` are the modes to offer.
    pub(crate) fn apply(self, section: &mut Section, choices: &[TrainerMode]) -> Result<(), Error> {
        let now = Trainer::read(section);
        let check = |is_good, error| {
            if is_good {
                Ok(())
            } else {
                Err(Error::BadValue(error))
            }
        };
        let (key, value) = match self {
            TrainerEdit::Mode(mode) => {
                if now.mode == Some(mode) {
                    return Ok(());
                }
                check(
                    choices.contains(&mode),
                    "the radio can't use this kind of trainer with its present settings",
                )?;
                ("mode", mode.code().to_owned())
            }
            TrainerEdit::FirstChannel(first) => {
                if now.first_channel == first {
                    return Ok(());
                }
                check(
                    first >= 0 && first.saturating_add(now.channels) <= 32,
                    "the trainer's last channel can't be past CH32",
                )?;
                ("channelsStart", first.to_string())
            }
            TrainerEdit::Channels(channels) => {
                if now.channels == channels {
                    return Ok(());
                }
                check(
                    (4..=16).contains(&channels),
                    "the trainer needs 4 to 16 channels",
                )?;
                check(
                    now.first_channel.saturating_add(channels) <= 32,
                    "the trainer's last channel can't be past CH32",
                )?;
                section.set(&["frameLength"], &frame_for(channels).to_string());
                ("channelsCount", (channels - 8).to_string())
            }
            TrainerEdit::FrameLength(length) => {
                if now.frame_length == length {
                    return Ok(());
                }
                check(
                    PPM_FRAMES.contains(&length),
                    "a frame must take 12.5 to 40 ms",
                )?;
                ("frameLength", length.to_string())
            }
            TrainerEdit::Delay(delay) => {
                if now.delay == delay {
                    return Ok(());
                }
                check(
                    PPM_DELAYS.contains(&delay),
                    "a pulse must take 100 to 800 µs",
                )?;
                ("delay", delay.to_string())
            }
            TrainerEdit::IsPositive(on) => {
                if now.is_positive == on {
                    return Ok(());
                }
                ("pulsePol", u8::from(on).to_string())
            }
        };
        section.set(&[key], &value);
        Ok(())
    }
}

/// Whether `saved` has what the radio makes of a setting of the trainer when it
/// saves it without anyone having changed it.
pub(crate) fn is_after_saving(sent: &Section, saved: &Section, setting: &str) -> bool {
    let off = Some(TrainerMode::Off);
    setting == "mode" && Trainer::read(sent).mode.is_none() && Trainer::read(saved).mode == off
}
