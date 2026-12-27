// SPDX-License-Identifier: GPL-3.0-or-later

//! What the settings pages of each radio have, where radios differ. Read off
//! the screens of the simulated radios. A setting also has to be in the radio's
//! own file, which already rules out most of what a radio doesn't have.

use crate::module_type::{Access, Bluetooth};
use crate::names::SwitchLetter;
use crate::radios::{RadioType, SwitchType};

/// The keys that can open a page, in the order of the file.
const SHORTCUT_KEYS: [&str; 3] = ["MDL", "SYS", "TELE"];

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
            "st16" | "x12s" | "x9d+2019" | "x9e" => StatusLight::None,
            "x10" | "x10express" | "x7access" => StatusLight::RedAndBlue,
            _ => StatusLight::Any,
        }
    }

    pub(crate) fn has_key_lights(&self) -> bool {
        self.board == "t18"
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

    /// Whether the settings can choose an antenna for the built-in transmitter.
    pub(crate) fn sets_antenna(&self) -> bool {
        self.board == "v12"
    }

    /// Whether the settings say how long to hold the power button.
    pub(crate) fn has_power_off_delay(&self) -> bool {
        self.board != "c14"
    }

    /// The keys whose shortcuts can be set, with their numbers in the file.
    pub(crate) fn shortcut_keys(&self) -> impl Iterator<Item = (usize, &'static str)> {
        let count = match self.board {
            "nb4p" | "pl18u" | "st16" => 0,
            "pa01" => 1,
            "c14" => 2,
            _ if !self.has_colour_screen => 0,
            _ => SHORTCUT_KEYS.len(),
        };
        SHORTCUT_KEYS.into_iter().enumerate().take(count)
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

    /// How far the screen's brightness must stay above that of the dimmed screen.
    pub(crate) fn brightness_gap(&self) -> i32 {
        (self.board == "c14").into()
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
            // These have the newer processor, which can turn the signal around.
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
