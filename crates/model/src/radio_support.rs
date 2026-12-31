// SPDX-License-Identifier: GPL-3.0-or-later

//! What the settings pages of each radio have, where radios differ. Read off
//! the screens of the simulated radios. A setting also has to be in the radio's
//! own file, which already rules out most of what a radio doesn't have.

use crate::module_type::{Access, Bluetooth};
use crate::names::SwitchLetter;
use crate::radios::{RadioType, SwitchType};

/// The keys that can open a page, in the order of the file.
/// The numbers of the key shortcuts in the file, and what opens each.
const SHORTCUTS: [(&str, &str); 6] = [
    ("0", "MDL, short press"),
    ("1", "SYS, short press"),
    ("2", "TELE, short press"),
    ("3", "MDL, long press"),
    ("4", "SYS, long press"),
    ("5", "TELE, long press"),
];

/// What the brightness of a radio's screen depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    /// The lowest and highest brightness in percent.
    Colour(i32, i32),
    /// It has a backlight, and the lowest and highest contrast.
    Lcd(i32, i32),
    /// Its pixels light up themselves, so the contrast is the brightness.
    Oled(i32, i32),
}

/// The colours that a radio's status light can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusLight {
    None,
    RedAndBlue,
    Any,
}

impl RadioType {
    fn is_one_of(&self, boards: &[&str]) -> bool {
        boards.contains(&self.board)
    }

    /// Whether each of its buttons has a light with colours to choose. On another
    /// radio with buttons, a light is only on or off. A file can say so for others.
    pub fn has_button_colours(&self) -> bool {
        self.is_one_of(&[
            "gx10", "gx12", "gx15", "pa01", "st16", "t15h7", "t15pro", "t18h7", "t22", "tx15",
            "tx16smk3", "v12", "v15",
        ])
    }

    pub(crate) fn screen_brightness(&self) -> Screen {
        const OLED: [&str; 9] = [
            "bumblebee",
            "gx12",
            "n14",
            "t14",
            "t20",
            "t20v2",
            "tpros",
            "tprov2",
            "v14",
        ];
        match self.board {
            "c14" => Screen::Colour(1, 99),
            "h17" => Screen::Colour(35, 100),
            "x10" => Screen::Colour(46, 100),
            "x12s" => Screen::Colour(5, 100),
            _ if self.has_colour_screen => Screen::Colour(1, 100),
            _ if self.is_one_of(&OLED) => Screen::Oled(2, 254),
            _ if self.screen.0 > 128 => Screen::Lcd(0, 45),
            _ => Screen::Lcd(10, 30),
        }
    }

    pub(crate) fn status_light(&self) -> StatusLight {
        match self.board {
            "el18" | "nv14" | "st16" | "x12s" | "x9d+2019" | "x9e" => StatusLight::None,
            "x10" | "x10express" | "x7access" => StatusLight::RedAndBlue,
            _ => StatusLight::Any,
        }
    }

    pub(crate) fn has_key_lights(&self) -> bool {
        self.board == "t18"
    }

    /// Whether the backlight can have another colour. Others have the setting in
    /// their file too.
    pub(crate) fn has_backlight_colours(&self) -> bool {
        self.is_one_of(&["x9d+2019", "x9e"])
    }

    /// How many steps of the battery calibration are 100% of the voltage. `None` if
    /// they change nothing, because the radio has a separate sensor for it.
    pub(crate) fn calibration_steps(&self) -> Option<i32> {
        match self.board {
            "v14" | "v14lcd" | "v16" => None,
            "commando8" | "x7access" | "x9d+2019" | "x9e" => Some(128),
            _ => Some(1000),
        }
    }

    /// Whether the settings have the ID that receivers are registered with. Such
    /// a radio fills in one of its own if there is none.
    pub(crate) fn has_owner_id(&self) -> bool {
        self.is_one_of(&[
            "boxer",
            "f16",
            "gx10",
            "gx12",
            "h17",
            "mt12",
            "pa01",
            "pocket",
            "t14",
            "t15",
            "t16",
            "t18",
            "t20v2",
            "tx12mk2",
            "tx15",
            "tx16s",
            "tx16smk3",
            "v14",
            "v14lcd",
            "v16",
            "x10",
            "x10express",
            "x12s",
            "x7access",
            "x9d+2019",
            "zorro",
        ])
    }

    pub(crate) fn has_light_sensor(&self) -> bool {
        self.board == "tx16smk3"
    }

    pub(crate) fn highest_volume(&self) -> i32 {
        match self.is_one_of(&["gx15", "tx15", "tx16smk3"]) {
            true => 20,
            false => 23,
        }
    }

    /// In tenths of a volt.
    pub(crate) fn lowest_battery_warning(&self) -> i32 {
        match self.is_one_of(&["x9d+2019", "x9e"]) {
            true => 40,
            false => 30,
        }
    }

    /// Whether the trainer socket can swap its wires.
    pub(crate) fn has_trainer_lead(&self) -> bool {
        self.is_one_of(&[
            "el18", "nb4p", "nv14", "pa01", "pl18", "pl18ev", "pl18u", "st16",
        ])
    }

    /// What the radio calls the external antenna of the built-in transmitter.
    pub(crate) fn external_antenna(&self) -> &'static str {
        match self.board {
            "x12s" => "Internal + External",
            _ => "External",
        }
    }

    /// Whether the settings say how long to hold the power button.
    pub(crate) fn has_power_off_delay(&self) -> bool {
        self.board != "c14"
    }

    /// The key shortcuts that can be set, with their numbers in the file.
    pub(crate) fn shortcuts(&self) -> &'static [(&'static str, &'static str)] {
        const TWO_KEYS: [(&str, &str); 4] =
            [SHORTCUTS[0], SHORTCUTS[1], SHORTCUTS[3], SHORTCUTS[4]];
        match self.board {
            "nb4p" | "pl18u" | "st16" => &[],
            // Its only key has the number of another one.
            "pa01" => &[("1", "MDL, short press"), ("3", "MDL, long press")],
            "c14" => &TWO_KEYS,
            _ if !self.has_colour_screen => &[],
            _ => &SHORTCUTS,
        }
    }

    /// Whether hiding the global variables lasts. The small screens show them
    /// again after a restart.
    pub(crate) fn can_hide_variables(&self) -> bool {
        self.screen.0 > 128
    }

    pub(crate) fn has_bluetooth(&self) -> bool {
        self.bluetooth != Bluetooth::None
    }

    /// The names of the serial ports in the file. The last one is the USB
    /// socket.
    pub(crate) fn serial_ports(&self) -> &'static [&'static str] {
        const TWO: [&str; 9] = [
            "gx15", "h17", "t16", "t18", "tx15", "tx16s", "tx16smk3", "v15", "x12s",
        ];
        const ONE: [&str; 17] = [
            "boxer",
            "bumblebee",
            "f16",
            "gx10",
            "gx12",
            "mt12",
            "pocket",
            "t15",
            "t15h7",
            "tx12mk2",
            "v12",
            "v14",
            "v14lcd",
            "v16",
            "x10",
            "x9e",
            "zorro",
        ];
        match self.board {
            _ if self.is_one_of(&TWO) => &["AUX1", "AUX2", "VCP"],
            _ if self.is_one_of(&ONE) => &["AUX1", "VCP"],
            _ => &["VCP"],
        }
    }

    /// Whether the radio itself uses this port, for the GPS inside it. It
    /// offers other uses too, but forgets them when it restarts.
    pub(crate) fn port_is_fixed(&self, port: &str) -> bool {
        self.board == "x12s" && port == "AUX2"
    }

    /// Whether the power of its AUX ports can be switched.
    pub(crate) fn switches_port_power(&self) -> bool {
        self.is_one_of(&[
            "f16", "gx10", "gx15", "h17", "t15h7", "tx15", "tx16s", "tx16smk3", "v15", "v16",
        ])
    }

    /// Whether the settings can turn the serial port in the USB socket off.
    pub(crate) fn can_close_usb_port(&self) -> bool {
        self.is_one_of(&[
            "el18",
            "f16",
            "nb4p",
            "nv14",
            "pl18",
            "pl18ev",
            "pl18u",
            "st16",
            "t16",
            "t18",
            "tx16s",
            "x10",
            "x10express",
            "x12s",
        ])
    }

    /// What a serial port can be used for, as in the file.
    pub(crate) fn offers_port_mode(&self, port: &str, mode: &str) -> bool {
        let is_usb = port == "VCP";
        match mode {
            _ if self.port_is_fixed(port) => mode == "GPS",
            "NONE" => !is_usb || self.can_close_usb_port(),
            "TELEMETRY_MIRROR" | "LUA" => true,
            "CLI" => is_usb,
            "TELEMETRY_IN" | "SBUS_TRAINER" => !is_usb,
            // Only the newer processor can turn a receiver's signal round.
            "SBUS_TRAINER_INV" => !is_usb && self.global_variables > 9,
            "GPS" => !is_usb && !self.is_one_of(&["gx10", "t15h7", "v12", "v15"]),
            "EXT_MODULE" => port == "AUX1" && self.modules.access == Access::ThroughAuxPort,
            _ => false,
        }
    }

    /// Whether a switch is built with three positions, though a new radio can
    /// be set to use fewer.
    pub(crate) fn has_three_positions(&self, switch: SwitchLetter) -> bool {
        use SwitchLetter::{A, C, D, E, F, G, H};
        let more: &[SwitchLetter] = match self.board {
            "el18" => &[A, D, E, H],
            "nv14" => &[A, C, D, E, H],
            "pl18" => &[F, H],
            "pl18ev" => &[F],
            "pl18u" => &[H],
            "st16" => &[A, D, E, F],
            "v14" | "v14lcd" | "tx15" => &[E, F],
            "h17" => &[A, D],
            "x9e" if switch > H => return true,
            "x9e" => &[G],
            _ => &[],
        };
        self.switches.get(switch as usize) == Some(&SwitchType::ThreePositions)
            || more.contains(&switch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A radio with another name in a list would silently lose the setting.
    #[test]
    fn the_lists_have_only_known_radios() {
        let count = |has: fn(&RadioType) -> bool| {
            let radios = RadioType::ALL.iter();
            radios.filter(|radio| has(radio)).count()
        };
        assert_eq!(RadioType::ALL.len(), 49);
        assert_eq!(count(RadioType::has_owner_id), 26);
        assert_eq!(count(RadioType::has_button_colours), 13);
        assert_eq!(count(RadioType::has_backlight_colours), 2);
        assert_eq!(count(|radio| radio.calibration_steps().is_none()), 3);
        assert_eq!(count(|radio| radio.calibration_steps() == Some(128)), 4);
    }
}
