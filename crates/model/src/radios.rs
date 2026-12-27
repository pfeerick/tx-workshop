// SPDX-License-Identifier: GPL-3.0-or-later

//! The radios that the app knows. Everything that differs from one type of
//! radio to another is described here, once.

use crate::module_type::{ModuleSupport, ModuleType};
use crate::names::{
    KNOB_POSITIONS, Knob, Position, Stick, Switch, SwitchKind, SwitchLetter, TrimButton,
};
use crate::radio_list;
pub use crate::radio_list::{T15, TX16S_MK3};
use crate::special_function::{Action, PlainAction};

/// How a switch is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchType {
    /// There is none, or it is turned off in the settings.
    None,
    /// Two positions, and it goes back up when it is let go.
    Toggle,
    TwoPositions,
    ThreePositions,
}

impl SwitchType {
    /// Reads a `type` from `switchConfig`.
    fn parse(text: &str) -> Option<SwitchType> {
        match text {
            "NONE" => Some(SwitchType::None),
            "TOGGLE" => Some(SwitchType::Toggle),
            "2POS" => Some(SwitchType::TwoPositions),
            "3POS" => Some(SwitchType::ThreePositions),
            _ => None,
        }
    }

    /// The positions from the top down.
    pub fn positions(self) -> &'static [Position] {
        match self {
            SwitchType::None => &[],
            SwitchType::Toggle | SwitchType::TwoPositions => &[Position::Up, Position::Down],
            SwitchType::ThreePositions => &[Position::Up, Position::Middle, Position::Down],
        }
    }
}

/// What a knob or slider is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnobType {
    /// There is none, or it is turned off in the settings.
    None,
    Knob,
    /// A knob that clicks in the middle.
    KnobWithCentre,
    Slider,
    /// A knob with six fixed positions, which also work as switches. See
    /// [`SwitchKind::KnobPosition`].
    SixPositions,
    /// One direction of a small joystick.
    JoystickAcross,
    JoystickUp,
    /// It is set up as a switch. See [`SwitchKind::FlexPosition`].
    Switch,
}

impl KnobType {
    /// Reads a `type` from `potsConfig`.
    fn parse(text: &str) -> Option<KnobType> {
        match text {
            "without_detent" => Some(KnobType::Knob),
            "with_detent" => Some(KnobType::KnobWithCentre),
            "slider" => Some(KnobType::Slider),
            "multipos_switch" => Some(KnobType::SixPositions),
            "axis_x" => Some(KnobType::JoystickAcross),
            "axis_y" => Some(KnobType::JoystickUp),
            "switch" => Some(KnobType::Switch),
            _ if text.eq_ignore_ascii_case("none") => Some(KnobType::None),
            _ => None,
        }
    }
}

/// A knob or slider that a type of radio has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnobPlace {
    pub knob: Knob,
    /// The name on the radio.
    pub label: &'static str,
    /// What it is on a new radio. It does nothing if this is
    /// [`KnobType::None`], unless the settings turn it on.
    pub usual_type: KnobType,
}

/// A type of radio.
#[derive(Debug, PartialEq, Eq)]
pub struct RadioType {
    /// The name in `board` in `radio.yml`.
    pub board: &'static str,
    pub name: &'static str,
    /// The name without its maker.
    pub short_name: &'static str,
    /// [`Stick::ALL`], or [`Stick::CAR`] for a radio with a wheel and a trigger.
    /// Their places here are the numbers of the trims that belong to them.
    pub sticks: &'static [Stick],
    /// From SA on, as they are on a new radio. Their places here are their
    /// numbers in the simulator module.
    pub(crate) switches: &'static [SwitchType],
    /// How many buttons the model can set up, from SW1 on. Some radios have none.
    pub buttons: u8,
    /// How many switches can be made from a knob or slider, from FL1 on.
    pub flex_switches: u8,
    /// Their places here are their numbers in the simulator module, after the
    /// sticks.
    pub knobs: &'static [KnobPlace],
    pub trims: u8,
    pub global_variables: u8,
    /// How many telemetry sensors a model can have.
    pub sensors: u8,
    /// Whether special functions can run its lights.
    pub has_lights: bool,
    /// Whether special functions can turn off the speaker's amplifier.
    pub can_mute_amplifier: bool,
    /// Whether special functions can turn off its keys, once the settings let
    /// the radio lock them.
    pub can_lock_keys: bool,
    /// Longest name of a model.
    pub model_name_bytes: usize,
    /// Longest name of a timer.
    pub timer_name_bytes: usize,
    /// The keys next to the screen, with their numbers in the simulator module.
    pub keys: &'static [(&'static str, u8)],
    /// The width and height of the screen.
    pub screen: (u16, u16),
    /// What it has for transmitter modules.
    pub modules: ModuleSupport,
    /// Where its simulator module can be downloaded.
    pub simulator_address: &'static str,
}

impl RadioType {
    /// Every radio that the app offers.
    pub const ALL: &'static [&'static RadioType] = &[&T15, &TX16S_MK3];

    /// Every radio that this library describes. The ones that aren't in
    /// [`ALL`](Self::ALL) wait for the app's screens to show their controls.
    pub const DESCRIBED: &'static [&'static RadioType] = radio_list::ALL;

    pub fn for_board(board: &str) -> Option<&'static RadioType> {
        (Self::ALL.iter().copied()).find(|radio| radio.board == board)
    }

    /// How many switches the simulator module numbers.
    pub fn switch_count(&self) -> usize {
        self.switches.len()
    }

    pub fn has_switch(&self, switch: SwitchLetter) -> bool {
        (switch as usize) < self.switches.len()
    }

    /// Whether it has a wheel and a trigger instead of sticks.
    pub fn is_for_cars(&self) -> bool {
        self.sticks == Stick::CAR
    }

    /// What it calls its throttle.
    pub fn throttle(&self) -> Stick {
        if self.is_for_cars() {
            Stick::Trigger
        } else {
            Stick::Throttle
        }
    }

    pub fn knob(&self, knob: Knob) -> Option<&'static KnobPlace> {
        self.knobs.iter().find(|place| place.knob == knob)
    }
}

/// The controls of one radio: what its type has, as its settings say it is set
/// up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hardware {
    pub radio: &'static RadioType,
    /// Whether the settings let the radio lock its keys.
    pub has_key_lock: bool,
    /// The built-in transmitter module that the settings say there is. `None`
    /// for one that this library doesn't know.
    /// [`Hardware::internal_module`] says whether a model can turn it on.
    pub built_in_module: Option<ModuleType>,
    /// Whether the settings give an AUX port to the module in the bay.
    pub(crate) has_module_on_aux_port: bool,
    /// Whether they give one to a trainer that sends SBUS.
    pub(crate) has_trainer_on_aux_port: bool,
    switches: Vec<SwitchType>,
    /// In the order of the radio's knobs.
    knobs: Vec<KnobType>,
    /// From FL1 on. `None` for one that no knob or slider works.
    flex_switches: Vec<SwitchType>,
}

/// The settings for [`Hardware`] that don't belong to a control.
#[derive(Default)]
pub(crate) struct OtherSettings {
    pub has_key_lock: bool,
    /// `internalModule`, if the file has it.
    pub internal_module: Option<String>,
    pub has_module_on_aux_port: bool,
    pub has_trainer_on_aux_port: bool,
}

impl Hardware {
    /// `setting` gives a setting of a control, by the name of the list, that
    /// of the control and that of the setting, if the file has it.
    pub(crate) fn new(
        radio: &'static RadioType,
        setting: impl Fn(&str, &str, &str) -> Option<String>,
        others: OtherSettings,
    ) -> Hardware {
        let switch_type = |name: &str| SwitchType::parse(&setting("switchConfig", name, "type")?);
        let switches = (SwitchLetter::ALL.iter().zip(radio.switches))
            .map(|(letter, usual)| switch_type(&letter.to_string()).unwrap_or(*usual))
            .collect();
        let knobs = (radio.knobs.iter())
            .map(|place| {
                let set = setting("potsConfig", place.knob.code(), "type");
                match set.as_deref() {
                    None | Some("") => place.usual_type,
                    // It is something, even if this library doesn't know what.
                    Some(kind) => KnobType::parse(kind).unwrap_or(KnobType::Knob),
                }
            })
            .collect();
        let flex_switches = (1..=radio.flex_switches)
            .map(|number| {
                let name = format!("FL{number}");
                setting("flexSwitches", &name, "channel")
                    .filter(|input| !input.is_empty() && !input.eq_ignore_ascii_case("none"))
                    .and_then(|_| switch_type(&name))
                    .unwrap_or(SwitchType::None)
            })
            .collect();
        Hardware {
            radio,
            has_key_lock: others.has_key_lock,
            built_in_module: match others.internal_module {
                Some(name) => ModuleType::read(&name, ""),
                None => radio.modules.usual_internal,
            },
            has_module_on_aux_port: others.has_module_on_aux_port,
            has_trainer_on_aux_port: others.has_trainer_on_aux_port,
            switches,
            knobs,
            flex_switches,
        }
    }

    pub fn switch(&self, switch: SwitchLetter) -> SwitchType {
        (self.switches.get(switch as usize).copied()).unwrap_or(SwitchType::None)
    }

    /// The switches that there are, from SA on.
    pub fn switches(&self) -> impl Iterator<Item = SwitchLetter> {
        (SwitchLetter::ALL.into_iter()).filter(|letter| self.switch(*letter) != SwitchType::None)
    }

    /// Whether the radio has this function in its list. Keep one that it hasn't
    /// if a model has it already.
    pub fn offers(&self, action: &Action) -> bool {
        match action {
            Action::Plain(PlainAction::Test | PlainAction::RangeCheck | PlainAction::Bind)
            | Action::Unknown { .. } => false,
            Action::Plain(PlainAction::DisableAmplifier) => self.radio.can_mute_amplifier,
            Action::Plain(PlainAction::DisableKeys) => {
                self.has_key_lock && self.radio.can_lock_keys
            }
            Action::RunLights { .. } => self.radio.has_lights,
            Action::PressButton { .. } => self.radio.buttons > 0,
            _ => true,
        }
    }

    /// Whether a switch goes back up when it is let go.
    pub fn springs_back(&self, switch: SwitchLetter) -> bool {
        self.switch(switch) == SwitchType::Toggle
    }

    /// The knobs and sliders that there are, with their numbers.
    pub fn knobs(&self) -> impl Iterator<Item = (usize, &'static KnobPlace)> {
        let places = self.radio.knobs.iter().enumerate();
        places.filter(|(number, _)| self.knob_type(*number) != KnobType::None)
    }

    /// What the knob with this number is.
    pub fn knob_type(&self, number: usize) -> KnobType {
        (self.knobs.get(number).copied()).unwrap_or(KnobType::None)
    }

    /// The switches that a knob or slider works, by their numbers from 1. Move
    /// that knob or slider to work one in the simulator.
    pub fn flex_switches(&self) -> impl Iterator<Item = (u8, SwitchType)> {
        ((1..).zip(self.flex_switches.iter().copied()))
            .filter(|(_, kind)| *kind != SwitchType::None)
    }

    /// Every condition that this radio can offer, starting with none.
    pub fn switch_choices(&self) -> Vec<Switch> {
        let mut kinds = vec![SwitchKind::None];
        for letter in self.switches() {
            let positions = self.switch(letter).positions();
            kinds.extend((positions.iter()).map(|at| SwitchKind::Position(letter, *at)));
        }
        for (number, kind) in self.flex_switches() {
            kinds.extend(
                (kind.positions().iter()).map(|position| SwitchKind::FlexPosition {
                    number,
                    position: *position,
                }),
            );
        }
        for (knob, _) in self.knobs() {
            if self.knob_type(knob) == KnobType::SixPositions {
                let knob = knob as u8;
                let positions = 0..KNOB_POSITIONS;
                kinds.extend(positions.map(|at| SwitchKind::KnobPosition { knob, position: at }));
            }
        }
        for number in 1..=self.radio.buttons {
            kinds.push(SwitchKind::Button { number, on: false });
            kinds.push(SwitchKind::Button { number, on: true });
        }
        for trim in 1..=self.radio.trims {
            kinds.extend([false, true].map(|up| SwitchKind::Trim(TrimButton { trim, up })));
        }
        kinds.extend((1..=64).map(SwitchKind::Logical));
        kinds.extend((0..=8).map(SwitchKind::FlightMode));
        kinds.push(SwitchKind::On);
        kinds.into_iter().map(Switch::from).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn describes_every_colour_radio_once() {
        assert_eq!(RadioType::DESCRIBED.len(), 29);
        let boards: HashSet<_> = RadioType::DESCRIBED.iter().map(|r| r.board).collect();
        assert_eq!(boards.len(), 29);
        for radio in RadioType::DESCRIBED {
            assert!(radio.simulator_address.contains(radio.board));
            assert!(radio.name.ends_with(radio.short_name), "{}", radio.name);
            assert_eq!(radio.sensors == 99, radio.global_variables == 15);
        }
        for radio in RadioType::ALL {
            assert!(RadioType::DESCRIBED.contains(radio));
        }
    }

    #[test]
    fn a_switch_can_be_made_from_a_slider() {
        let settings = |channel: &'static str| {
            move |list: &str, name: &str, _: &str| match (list, name) {
                ("potsConfig", "SL1") => Some("switch".to_owned()),
                ("switchConfig", "FL1" | "FL2") => Some("2POS".to_owned()),
                ("flexSwitches", "FL1") => Some(channel.to_owned()),
                _ => None,
            }
        };
        let hardware = Hardware::new(&TX16S_MK3, settings("SL1"), OtherSettings::default());
        let flex: Vec<_> = hardware.flex_switches().collect();
        assert_eq!(flex, [(1, SwitchType::TwoPositions)]);
        assert_eq!(hardware.knob_type(2), KnobType::Switch);
        let choices = hardware.switch_choices();
        let count = |text: &str| {
            let names = choices.iter().map(Switch::to_string);
            names.filter(|name| name.starts_with(text)).count()
        };
        assert_eq!((count("FL1"), count("FL2")), (2, 0));

        let hardware = Hardware::new(&TX16S_MK3, settings(""), OtherSettings::default());
        assert_eq!(hardware.flex_switches().count(), 0);
        // A T15 has none.
        let hardware = Hardware::new(&T15, settings("SL1"), OtherSettings::default());
        assert_eq!(hardware.flex_switches().count(), 0);
    }
}
