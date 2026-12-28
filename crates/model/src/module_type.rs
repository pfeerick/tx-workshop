// SPDX-License-Identifier: GPL-3.0-or-later

//! Which transmitter modules a radio can have. A radio says what it has, a type
//! of module says what it needs, and the choices follow from the two.
//!
//! A model can still have a type that isn't offered. Keep that one, and warn.

use crate::codes::codes;
use crate::radios::{Hardware, RadioType};

codes! {
    /// A type of transmitter module, built in or in the bay at the back.
    ModuleType {
        Ppm = "TYPE_PPM",
        /// FrSky XJT.
        XjtPxx1 = "TYPE_XJT_PXX1",
        /// The built-in module of newer FrSky radios.
        IsrmPxx2 = "TYPE_ISRM_PXX2",
        Dsm2 = "TYPE_DSM2",
        /// ExpressLRS too.
        Crossfire = "TYPE_CROSSFIRE",
        /// A multi-protocol module.
        Multi = "TYPE_MULTIMODULE",
        R9mPxx1 = "TYPE_R9M_PXX1",
        R9mPxx2 = "TYPE_R9M_PXX2",
        R9mLitePxx1 = "TYPE_R9M_LITE_PXX1",
        R9mLitePxx2 = "TYPE_R9M_LITE_PXX2",
        Ghost = "TYPE_GHOST",
        R9mLiteProPxx2 = "TYPE_R9M_LITE_PRO_PXX2",
        Sbus = "TYPE_SBUS",
        XjtLitePxx2 = "TYPE_XJT_LITE_PXX2",
        FlyskyAfhds2a = "TYPE_FLYSKY_AFHDS2A",
        FlyskyAfhds3 = "TYPE_FLYSKY_AFHDS3",
        LemonDsmp = "TYPE_LEMON_DSMP",
    }
}

/// The place at the back of a radio for another module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleBay {
    Standard,
    Small,
    /// A small one that has only a serial line.
    SmallSerial,
}

/// Whether modules in the bay can use FrSky's ACCESS, which needs the radio to
/// talk with them both ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Never,
    /// While the settings give one of its AUX ports to the module.
    ThroughAuxPort,
    Always,
}

/// What a type of radio has for transmitter modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleSupport {
    /// The types that its firmware can use as the built-in one. Which of them is
    /// really there is a setting of the radio.
    pub internal: &'static [ModuleType],
    /// The built-in one that a new radio is set to.
    pub usual_internal: Option<ModuleType>,
    pub bay: ModuleBay,
    pub access: Access,
    /// How the radio numbers the speeds of the line to a Crossfire or ExpressLRS
    /// module in the bay.
    pub speeds: SpeedOrder,
    /// The built-in modules whose antenna can be switched.
    pub switchable_antenna: &'static [ModuleType],
    /// Whether the trainer can take PPM from a receiver in the bay.
    pub has_ppm_trainer_in_bay: bool,
    /// Whether the power of a built-in AFHDS3 module can be set.
    pub sets_internal_power: bool,
    /// Whether it lets a person turn off the telemetry of a multi-protocol
    /// module.
    pub offers_no_telemetry: bool,
    /// Whether its firmware knows FlySky's AFHDS3 modules for the bay.
    pub external_afhds3: bool,
    /// Whether the built-in module has to be off for the one in the bay, and the
    /// other way around.
    pub one_at_a_time: bool,
}

/// How a radio numbers the speeds of the line to a module. Each has its own
/// usual one as 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeedOrder {
    /// 115k is 0 and 400k is 1.
    From115k,
    /// 400k is 0, and 115k comes last, as 5.
    From400k,
}

/// The speeds, from the slowest.
const SPEEDS: [&str; 6] = ["115k", "400k", "921k", "1.87M", "3.75M", "5.25M"];

impl SpeedOrder {
    /// The number of one of [`SPEEDS`].
    fn number(self, index: i32) -> i32 {
        match self {
            SpeedOrder::From115k => index,
            SpeedOrder::From400k => (index + 5) % 6,
        }
    }
}

/// Whether a radio has Bluetooth, and for what.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bluetooth {
    None,
    TrainerOrTelemetry,
    /// While it is on, the bay's SBUS line can't be used for a trainer.
    OnlyTelemetry,
}

/// What a type needs from the bay. `None` if it is only ever built in.
struct Needs {
    bay: Option<ModuleBay>,
    access: bool,
    /// Works with nothing but a serial line.
    only_serial: bool,
}

impl ModuleType {
    /// Reads the `type` of a module, with its `subType`, which one old name
    /// depends on.
    pub(crate) fn read(name: &str, sub_type: &str) -> Option<ModuleType> {
        match (name, sub_type) {
            ("TYPE_FLYSKY", "AFHDS3") => Some(ModuleType::FlyskyAfhds3),
            ("TYPE_FLYSKY", _) => Some(ModuleType::FlyskyAfhds2a),
            _ => ModuleType::parse(name),
        }
    }

    /// The name in the file.
    pub fn name_in_file(self) -> &'static str {
        self.code()
    }

    /// The name on a colour radio's screen.
    pub fn label(self) -> &'static str {
        match self {
            ModuleType::Ppm => "PPM",
            ModuleType::XjtPxx1 => "XJT",
            ModuleType::IsrmPxx2 => "ISRM",
            ModuleType::Dsm2 => "DSM2",
            ModuleType::Crossfire => "CRSF",
            ModuleType::Multi => "MULTI",
            ModuleType::R9mPxx1 => "R9M",
            ModuleType::R9mPxx2 => "R9M ACCESS",
            ModuleType::R9mLitePxx1 => "R9MLite",
            ModuleType::R9mLitePxx2 => "R9ML ACCESS",
            ModuleType::Ghost => "GHST",
            ModuleType::R9mLiteProPxx2 => "R9MLP ACCESS",
            ModuleType::Sbus => "SBUS",
            ModuleType::XjtLitePxx2 => "XJT Lite",
            ModuleType::FlyskyAfhds2a => "AFHDS2A",
            ModuleType::FlyskyAfhds3 => "AFHDS3",
            ModuleType::LemonDsmp => "LemonRx DSMP",
        }
    }

    /// Whether its receivers can be registered with the owner's ID, for FrSky's
    /// ACCESS.
    pub(crate) fn has_owner_id(self) -> bool {
        matches!(
            self,
            ModuleType::IsrmPxx2
                | ModuleType::XjtLitePxx2
                | ModuleType::R9mPxx2
                | ModuleType::R9mLitePxx2
                | ModuleType::R9mLiteProPxx2
        )
    }

    fn needs(self) -> Option<Needs> {
        use ModuleBay::{Small, Standard};
        let (bay, access) = match self {
            ModuleType::IsrmPxx2 | ModuleType::FlyskyAfhds2a => return None,
            ModuleType::Ppm
            | ModuleType::Crossfire
            | ModuleType::Ghost
            | ModuleType::Multi
            | ModuleType::Sbus
            | ModuleType::LemonDsmp
            | ModuleType::FlyskyAfhds3 => (None, false),
            ModuleType::XjtPxx1 | ModuleType::R9mPxx1 | ModuleType::Dsm2 => (Some(Standard), false),
            ModuleType::R9mLitePxx1 => (Some(Small), false),
            ModuleType::R9mPxx2 => (Some(Standard), true),
            ModuleType::XjtLitePxx2 | ModuleType::R9mLitePxx2 | ModuleType::R9mLiteProPxx2 => {
                (Some(Small), true)
            }
        };
        let only_serial = matches!(self, ModuleType::Crossfire | ModuleType::Ghost);
        Some(Needs {
            bay,
            access,
            only_serial,
        })
    }
}

impl RadioType {
    /// The types to offer as the built-in module in the radio's settings. Say
    /// that it has to be the one that is really there. The radio may also have
    /// none.
    pub fn internal_modules(&self) -> &'static [ModuleType] {
        self.modules.internal
    }

    /// The speed that a number stands for in `telemetryBaudrate` of a model and
    /// `internalModuleBaudrate` of the settings, such as `921k`. It differs
    /// between radios, so a model that goes to another one needs another number.
    pub fn module_speed(&self, number: i32) -> Option<&'static str> {
        let mut speeds = (0..).zip(SPEEDS);
        let speed = speeds.find(|(index, _)| self.modules.speeds.number(*index) == number)?;
        Some(speed.1)
    }

    /// Whether it changes number 4 to 3 for a module in the bay, whichever speed
    /// that is. These are the radios with the older processor.
    pub(crate) fn drops_speed_4(&self) -> bool {
        self.global_variables <= 9
    }

    /// The speeds that it offers for a module in the bay, with their numbers.
    pub fn external_speeds(&self) -> Vec<(i32, &'static str)> {
        let speeds = (0..).zip(SPEEDS).filter_map(|(index, name)| {
            let number = self.modules.speeds.number(index);
            let is_offered = !self.drops_speed_4() || (index < 5 && number != 4);
            is_offered.then_some((number, name))
        });
        speeds.collect()
    }

    /// The speeds that its settings offer for the built-in module, with their
    /// numbers.
    pub(crate) fn internal_speeds(&self) -> Vec<(i32, &'static str)> {
        let count = match self.board {
            "t20" | "tprov2" => 4,
            _ => SPEEDS.len(),
        };
        let speeds = (0..).zip(SPEEDS).take(count);
        speeds
            .map(|(index, name)| (self.modules.speeds.number(index), name))
            .collect()
    }

    /// Whether an R9M Lite with a region other than `EU` has a power of 100 mW
    /// that can't be changed. Keep the number that is in the file.
    pub fn has_fixed_r9m_lite_power(&self) -> bool {
        self.screen == (128, 64)
    }
}

impl Hardware {
    /// The built-in module that a model can turn on, if there is one. `external`
    /// is the type in the bay, if that is on.
    pub fn internal_module(&self, external: Option<ModuleType>) -> Option<ModuleType> {
        let internal = self.built_in_module?;
        if self.radio.modules.one_at_a_time && external.is_some() {
            return None;
        }
        let blocked = matches!(
            (internal, external),
            (ModuleType::IsrmPxx2, Some(ModuleType::Ghost))
                | (
                    ModuleType::XjtPxx1,
                    Some(
                        ModuleType::Crossfire
                            | ModuleType::Ghost
                            | ModuleType::R9mPxx2
                            | ModuleType::LemonDsmp,
                    ),
                )
        );
        (!blocked).then_some(internal)
    }

    /// Whether to offer a model's choice of antenna for this built-in module. The
    /// settings can also decide it for all models.
    ///
    /// Warn before choosing the external one: transmitting without an antenna
    /// can damage the module.
    pub fn offers_antenna(&self, internal: ModuleType) -> bool {
        let modules = &self.radio.modules;
        self.has_antenna_per_model && modules.switchable_antenna.contains(&internal)
    }

    /// Whether a trainer can be connected over Bluetooth, as teacher or student.
    /// The settings have to give Bluetooth to the trainer.
    pub fn offers_bluetooth_trainer(&self) -> bool {
        self.radio.bluetooth == Bluetooth::TrainerOrTelemetry
            && self.bluetooth_mode.as_deref() == Some("TRAINER")
    }

    /// Whether the bay's SBUS line is free for a trainer. A module there still
    /// has to be off.
    pub fn offers_sbus_trainer_in_bay(&self) -> bool {
        let is_off = matches!(self.bluetooth_mode.as_deref(), None | Some("OFF"));
        self.radio.bluetooth != Bluetooth::OnlyTelemetry || is_off
    }

    /// The types to offer for the bay. `internal` is the built-in module, if the
    /// model has it on. There are none while the trainer uses the bay.
    pub fn external_modules(
        &self,
        internal: Option<ModuleType>,
        trainer_uses_bay: bool,
    ) -> Vec<ModuleType> {
        let has = &self.radio.modules;
        let is_offered = |module: &ModuleType| {
            let Some(needs) = module.needs() else {
                return false;
            };
            let fits = match (needs.bay, has.bay) {
                (_, ModuleBay::SmallSerial) => needs.only_serial,
                (None, _) => true,
                (Some(needed), bay) => needed == bay,
            };
            let access = match has.access {
                Access::Never => false,
                Access::ThroughAuxPort => self.has_module_on_aux_port,
                Access::Always => true,
            };
            let clashes = *module == ModuleType::Ghost && internal == Some(ModuleType::IsrmPxx2);
            let is_known = *module != ModuleType::FlyskyAfhds3 || has.external_afhds3;
            is_known && fits && (access || !needs.access) && !clashes
        };
        if trainer_uses_bay || (has.one_at_a_time && internal.is_some()) {
            return Vec::new();
        }
        ModuleType::ALL.iter().copied().filter(is_offered).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radios::OtherSettings;

    fn hardware(board: &str, internal: Option<&str>, on_aux_port: bool) -> Hardware {
        let mut radios = RadioType::ALL.iter();
        let radio = radios.find(|radio| radio.board == board).unwrap();
        let others = OtherSettings {
            internal_module: internal.map(str::to_owned),
            has_module_on_aux_port: on_aux_port,
            ..OtherSettings::default()
        };
        Hardware::new(radio, |_, _, _| None, others)
    }

    fn external(hardware: &Hardware) -> String {
        let types = hardware.external_modules(None, false);
        let names: Vec<_> = types.iter().map(|kind| kind.label()).collect();
        names.join(", ")
    }

    /// What the simulated radios wrote as `internalModule` in a new `radio.yml`
    /// (2026-12-27).
    #[test]
    fn a_new_radio_has_its_usual_module() {
        for (module, boards) in [
            (
                "CROSSFIRE",
                "pa01 v12 v15 v16 c14 t15 t15h7 t15pro t18h7 t22 gx10 gx15 tx15 tx16smk3 h17 \
                 n14 v14 v14lcd bumblebee t12max t14 t20 tpros boxer gx12 mt12 pocket tx12mk2 \
                 zorro",
            ),
            (
                "MULTIMODULE",
                "f16 nb4p pl18 t16 t18 tx16s commando8 t20v2 tprov2",
            ),
            ("FLYSKY_AFHDS3", "el18 pl18u"),
            ("FLYSKY_AFHDS2A", "nv14"),
            ("XJT_PXX1", "x10 x12s x9e"),
            ("ISRM_PXX2", "x10express x7access x9d+2019"),
            ("NONE", "pl18ev st16"),
        ] {
            for board in boards.split(' ') {
                let hardware = hardware(board, None, false);
                let expected = ModuleType::parse(&format!("TYPE_{module}"));
                assert_eq!(hardware.built_in_module, expected, "{board}");
                let offered = hardware.radio.internal_modules();
                assert!(
                    expected.is_none_or(|kind| offered.contains(&kind)),
                    "{board}"
                );
            }
        }
    }

    /// What the simulated radios offered on their own screens (2026-12-27).
    #[test]
    fn offers_what_the_radio_offers() {
        let standard = "PPM, XJT, DSM2, CRSF, MULTI, R9M, GHST, SBUS, AFHDS3, LemonRx DSMP";
        let access = standard.replace("R9M,", "R9M, R9M ACCESS,");
        let small = "PPM, CRSF, MULTI, R9MLite, R9ML ACCESS, GHST, R9MLP ACCESS, SBUS, XJT Lite, \
                     AFHDS3, LemonRx DSMP";
        assert_eq!(external(&hardware("t15", None, false)), standard);
        assert_eq!(external(&hardware("t15", None, true)), access);
        assert_eq!(external(&hardware("tx15", None, false)), access);
        assert_eq!(external(&hardware("x10express", None, false)), access);
        assert_eq!(external(&hardware("gx10", None, false)), small);
        assert_eq!(external(&hardware("c14", None, false)), "CRSF, GHST");

        // Without colour. The narrow screens show the last one as "Lemon DSMP".
        let plain = |list: &str| list.replace("AFHDS3, ", "");
        let without_access = |list: &str| {
            let names = list.split(", ").filter(|name| !name.ends_with("ACCESS"));
            names
                .collect::<Vec<_>>()
                .join(", ")
                .replace("XJT Lite, ", "")
        };
        for (boards, list) in [
            ("t12max x9e", plain(standard)),
            ("boxer x9d+2019 x7access", plain(&access)),
            ("gx12", plain(small)),
            ("tprov2 commando8", without_access(&plain(small))),
            ("n14", without_access(small)),
        ] {
            for board in boards.split(' ') {
                assert_eq!(external(&hardware(board, None, false)), list, "{board}");
            }
        }
    }

    #[test]
    fn one_radio_has_one_module_on_at_a_time() {
        let commando = hardware("commando8", None, false);
        let multi = Some(ModuleType::Multi);
        assert_eq!(commando.internal_module(None), multi);
        assert_eq!(commando.internal_module(Some(ModuleType::Crossfire)), None);
        assert_eq!(commando.external_modules(multi, false), []);
        assert!(!commando.external_modules(None, false).is_empty());
    }

    #[test]
    fn speeds_have_other_numbers_on_other_radios() {
        let find = |board| hardware(board, None, false).radio;
        // What a new radio of each type starts with, which is 921k (2026-12-27).
        for (number, boards) in [
            (1, "t15 v15 t18h7 h17 boxer gx12 mt12 zorro"),
            (2, "tx16smk3 v12 c14 n14 pa01 t22"),
        ] {
            for board in boards.split(' ') {
                assert_eq!(find(board).module_speed(number), Some("921k"), "{board}");
            }
        }
        let second_group = "c14 gx10 gx15 n14 pa01 st16 t15h7 t15pro t22 tx15 tx16smk3 v12 x10 \
                            x10express x12s";
        for radio in RadioType::ALL {
            let is_in_group = second_group.split(' ').any(|board| board == radio.board);
            let first = if is_in_group { "115k" } else { "400k" };
            assert_eq!(radio.module_speed(0), Some(first), "{}", radio.board);
            assert_eq!(radio.module_speed(6), None);
            let speeds = radio.external_speeds();
            assert!(!radio.drops_speed_4() || speeds.iter().all(|(number, _)| *number != 4));
        }
        assert_eq!(find("n14").external_speeds().last(), Some(&(5, "5.25M")));
        assert_eq!(find("gx12").external_speeds().last(), Some(&(3, "3.75M")));
        assert_eq!(find("x10").external_speeds().last(), Some(&(3, "1.87M")));
    }

    #[test]
    fn settings_decide_about_antennas_and_bluetooth() {
        let with = |board: &str, setting: &str| {
            let settings = format!("board: t15\n{setting}\n");
            let settings = crate::RadioSettings::from_bytes(settings.as_bytes());
            let mut hardware = hardware(board, None, false);
            hardware.has_antenna_per_model = settings.hardware().has_antenna_per_model;
            hardware.bluetooth_mode = settings.hardware().bluetooth_mode.clone();
            hardware
        };
        let per_model = "antennaMode: MODE_PER_MODEL";
        let crossfire = ModuleType::Crossfire;
        assert!(with("v12", per_model).offers_antenna(crossfire));
        assert!(with("v12", "").offers_antenna(crossfire));
        assert!(!with("v12", "antennaMode: MODE_ASK").offers_antenna(crossfire));
        assert!(with("x12s", per_model).offers_antenna(ModuleType::XjtPxx1));
        assert!(!with("x12s", per_model).offers_antenna(ModuleType::Multi));
        assert!(!with("t15", per_model).offers_antenna(crossfire));

        // As on their own screens (2026-12-27).
        for (board, mode, by_bluetooth, by_sbus) in [
            ("x7access", "TRAINER", true, true),
            ("x9d+2019", "TRAINER", true, true),
            ("x9d+2019", "TELEMETRY", false, true),
            ("x9e", "OFF", false, true),
            ("x9e", "TRAINER", false, false),
            ("x9e", "TELEMETRY", false, false),
            ("gx12", "TRAINER", false, true),
        ] {
            let hardware = with(board, &format!("bluetoothMode: {mode}"));
            assert_eq!(hardware.offers_bluetooth_trainer(), by_bluetooth, "{board}");
            assert_eq!(hardware.offers_sbus_trainer_in_bay(), by_sbus, "{board}");
        }
    }

    #[test]
    fn an_aux_port_can_give_access() {
        let has_access = |board, on_aux_port| {
            let types = hardware(board, None, on_aux_port).external_modules(None, false);
            types.contains(&ModuleType::R9mPxx2)
        };
        assert!(has_access("tx16smk3", false));
        assert!(!has_access("t15", false));
        assert!(has_access("t15", true));
        assert!(!has_access("t22", true));
    }

    #[test]
    fn some_modules_exclude_others() {
        let express = hardware("x10express", None, false);
        let ghost = Some(ModuleType::Ghost);
        assert_eq!(express.internal_module(ghost), None);
        assert_eq!(express.internal_module(None), Some(ModuleType::IsrmPxx2));
        let beside_isrm = express.external_modules(Some(ModuleType::IsrmPxx2), false);
        assert!(!beside_isrm.contains(&ModuleType::Ghost));
        assert!(beside_isrm.contains(&ModuleType::Crossfire));
        assert_eq!(express.external_modules(None, true), []);

        let x10 = hardware("x10", None, false);
        assert_eq!(x10.internal_module(Some(ModuleType::Crossfire)), None);
        assert!(x10.internal_module(Some(ModuleType::Multi)).is_some());
        let refitted = hardware("x10", Some("TYPE_CROSSFIRE"), false);
        assert!(
            refitted
                .internal_module(Some(ModuleType::Crossfire))
                .is_some()
        );
        let without = hardware("x10", Some("TYPE_NONE"), false);
        assert_eq!(without.internal_module(None), None);
    }

    #[test]
    fn reads_old_names() {
        let read = ModuleType::read;
        assert_eq!(
            read("TYPE_FLYSKY", "AFHDS3"),
            Some(ModuleType::FlyskyAfhds3)
        );
        assert_eq!(
            read("TYPE_FLYSKY", "AFHDS2A"),
            Some(ModuleType::FlyskyAfhds2a)
        );
        assert_eq!(read("TYPE_CROSSFIRE", "0"), Some(ModuleType::Crossfire));
        assert_eq!(read("TYPE_OTHER", "0"), None);
    }
}
