// SPDX-License-Identifier: GPL-3.0-or-later

//! The radios that the app knows. Everything that differs from one type of
//! radio to another is described here, once.

use std::sync::Arc;

use crate::module_type::{Bluetooth, ModuleSupport, ModuleType};
use crate::names::{
    KNOB_POSITIONS, Knob, Position, Stick, Switch, SwitchKind, SwitchLetter, TrimButton,
};
use crate::plain_radio_list;
pub use crate::plain_radio_list::GX12;
use crate::radio_list;
pub use crate::radio_list::{T15, TX16S_MK3};
use crate::script_file::ScriptFile;
use crate::source_number::OtherSources;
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

    /// The `type` in `switchConfig`.
    pub(crate) fn code(self) -> &'static str {
        match self {
            SwitchType::None => "NONE",
            SwitchType::Toggle => "TOGGLE",
            SwitchType::TwoPositions => "2POS",
            SwitchType::ThreePositions => "3POS",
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

    /// The `type` in `potsConfig`.
    pub(crate) fn code(self) -> &'static str {
        match self {
            KnobType::None => "NONE",
            KnobType::Knob => "without_detent",
            KnobType::KnobWithCentre => "with_detent",
            KnobType::Slider => "slider",
            KnobType::SixPositions => "multipos_switch",
            KnobType::JoystickAcross => "axis_x",
            KnobType::JoystickUp => "axis_y",
            KnobType::Switch => "switch",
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
    /// From SA on, as they are on a new radio.
    pub(crate) switches: &'static [SwitchType],
    /// Letters that it leaves out. The simulator module doesn't number them.
    pub(crate) missing_switches: &'static [SwitchLetter],
    /// Sources that it knows and this library doesn't offer.
    pub(crate) other_sources: OtherSources,
    /// How many buttons the model can set up, from SW1 on. Some radios have none.
    pub buttons: u8,
    /// Switches that the model can set up as buttons too. They come after the
    /// others: here and in the simulator module, the first is the button after
    /// the last SW.
    pub button_switches: &'static [SwitchLetter],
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
    /// Longest name of an output channel.
    pub channel_name_bytes: usize,
    /// Longest name of an input. Its lines can have longer ones.
    pub input_name_bytes: usize,
    /// Longest name of a flight mode.
    pub flight_mode_name_bytes: usize,
    /// Whether it can mix for a helicopter's swash plate.
    pub has_helicopter: bool,
    /// Without one, it has no touch screen, themes or labels either.
    pub has_colour_screen: bool,
    /// Whether it can have a GPS receiver of its own, and so a widget for that.
    pub has_gps: bool,
    pub bluetooth: Bluetooth,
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
    /// Every radio with a simulator module: the ones with colour by name, and
    /// then the others.
    pub const ALL: &'static [&'static RadioType] = &{
        const COLOUR: &[&RadioType] = radio_list::ALL;
        const PLAIN: &[&RadioType] = plain_radio_list::ALL;
        let mut all = [COLOUR[0]; COLOUR.len() + PLAIN.len()];
        let mut index = 0;
        while index < all.len() {
            all[index] = match index < COLOUR.len() {
                true => COLOUR[index],
                false => PLAIN[index - COLOUR.len()],
            };
            index += 1;
        }
        all
    };

    pub fn for_board(board: &str) -> Option<&'static RadioType> {
        (Self::ALL.iter().copied()).find(|radio| radio.board == board)
    }

    /// How many switches the simulator module numbers.
    pub fn switch_count(&self) -> usize {
        self.switches.len() - self.missing_switches.len()
    }

    /// The switch's number in the simulator module.
    pub fn switch_number(&self, switch: SwitchLetter) -> Option<u8> {
        let missing = self.missing_switches.iter();
        let before = missing.filter(|other| **other < switch).count() as u8;
        self.has_switch(switch).then(|| switch as u8 - before)
    }

    pub fn has_switch(&self, switch: SwitchLetter) -> bool {
        (switch as usize) < self.switches.len() && !self.missing_switches.contains(&switch)
    }

    /// How many buttons the model can set up, with the switches among them.
    pub fn button_count(&self) -> u8 {
        self.buttons + self.button_switches.len() as u8
    }

    /// The switch that is this button, counted from 1. `None` for SW1 and so on.
    pub fn button_switch(&self, button: u8) -> Option<SwitchLetter> {
        let index = button.checked_sub(self.buttons + 1)?;
        self.button_switches.get(usize::from(index)).copied()
    }

    /// Whether models can have labels. Others leave them out of the files that
    /// they save.
    pub fn has_labels(&self) -> bool {
        self.has_colour_screen
    }

    /// Whether models can have a picture.
    pub fn has_model_pictures(&self) -> bool {
        self.picture_name_bytes() > 0
    }

    /// Longest name of a model's picture. Radios with colour also count its
    /// extension.
    pub(crate) fn picture_name_bytes(&self) -> usize {
        match self.screen.0 {
            _ if self.has_colour_screen => 14,
            212 => 10,
            _ => 0,
        }
    }

    /// How many mixer scripts a model can run.
    pub fn mixer_scripts(&self) -> u8 {
        if self.has_colour_screen { 9 } else { 7 }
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

    /// What the stick at a place controls. The simulator module counts the places
    /// from 0: across and up on the left, then up and across on the right, or the
    /// wheel and the trigger. `stick_mode` is the number in the settings, 0 for
    /// mode 1, and says nothing on a radio for cars.
    pub fn stick_at(&self, place: u8, stick_mode: u8) -> Option<Stick> {
        let across_change = !self.is_for_cars() && matches!(stick_mode, 2 | 3);
        let up_change = !self.is_for_cars() && matches!(stick_mode, 1 | 3);
        let stick = match place {
            0 | 3 if across_change => 3 - place,
            1 | 2 if up_change => 3 - place,
            _ => place,
        };
        self.sticks.get(usize::from(stick)).copied()
    }

    /// The place in [`FlightMode::trims`](crate::FlightMode::trims) of the trim
    /// that the simulator module gives a number. It counts the trims of the sticks
    /// by their places, see [`stick_at`](Self::stick_at), and a model by what the
    /// sticks control.
    pub fn trim_in_model(&self, trim: u8, stick_mode: u8) -> Option<usize> {
        let stick = self.stick_at(trim, stick_mode);
        let of_stick = stick.and_then(|stick| self.sticks.iter().position(|own| *own == stick));
        (trim < self.trims).then(|| of_stick.unwrap_or(usize::from(trim)))
    }

    pub fn knob(&self, knob: Knob) -> Option<&'static KnobPlace> {
        self.knobs.iter().find(|place| place.knob == knob)
    }
}

/// The controls of one radio: what its type has, as its settings say it is set
/// up. It also knows the mixer scripts on the card.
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
    /// Whether they leave the choice of antenna to each model.
    pub(crate) has_antenna_per_model: bool,
    /// What they use Bluetooth for, as in the file.
    pub(crate) bluetooth_mode: Option<String>,
    /// The mixer scripts on the card. `None` if they aren't known.
    pub(crate) script_files: Option<Arc<[ScriptFile]>>,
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
    /// `antennaMode`, if the file has it.
    pub antenna_mode: Option<String>,
    /// `bluetoothMode`, if the file has it.
    pub bluetooth_mode: Option<String>,
}

/// Conditions that are no control, and don't belong to a model either.
pub(crate) const AWAY_FROM_CONTROLS: [SwitchKind; 3] = [
    SwitchKind::Telemetry,
    SwitchKind::Activity,
    SwitchKind::Trainer,
];

/// Adds what only functions can use, after "ON" as the radio does.
pub(crate) fn with_once(mut choices: Vec<Switch>) -> Vec<Switch> {
    let on = (choices.iter()).position(|switch| switch.kind == SwitchKind::On);
    let place = on.map_or(choices.len(), |on| on + 1);
    choices.insert(place, SwitchKind::Once.into());
    choices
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
            .map(|(letter, usual)| match radio.has_switch(*letter) {
                true => switch_type(&letter.to_string()).unwrap_or(*usual),
                false => SwitchType::None,
            })
            .collect();
        // The radio writes down every switch, but leaves out a knob that is
        // turned off.
        let is_complete =
            (SwitchLetter::ALL.iter()).any(|letter| switch_type(&letter.to_string()).is_some());
        let knobs = (radio.knobs.iter())
            .map(|place| {
                let set = setting("potsConfig", place.knob.code(), "type");
                match set.as_deref() {
                    None | Some("") if is_complete => KnobType::None,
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
            has_antenna_per_model: matches!(
                others.antenna_mode.as_deref(),
                None | Some("MODE_PER_MODEL")
            ),
            bluetooth_mode: others.bluetooth_mode,
            script_files: None,
            switches,
            knobs,
            flex_switches,
        }
    }

    /// The mixer scripts on the card, by name. `None` if they aren't known,
    /// because the settings didn't come from a [`Card`](crate::Card) or its
    /// folder can't be read.
    pub fn script_files(&self) -> Option<&[ScriptFile]> {
        self.script_files.as_deref()
    }

    /// Also knows the scripts on another card, unless this one has a script of
    /// that name that it can read. To compare models of two cards, so that a
    /// script that both use has the same inputs in both.
    pub fn with_scripts_of(mut self, other: &Hardware) -> Hardware {
        let Some(others) = &other.script_files else {
            return self;
        };
        let mut files = self.script_files.as_deref().unwrap_or_default().to_vec();
        for file in others.iter() {
            match files.iter_mut().find(|own| own.is_called(&file.name)) {
                Some(own) if own.form.is_none() && file.form.is_some() => *own = file.clone(),
                Some(_) => {}
                None => files.push(file.clone()),
            }
        }
        self.script_files = Some(files.into());
        self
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
            Action::Plain(PlainAction::DisableTouch) => self.radio.has_colour_screen,
            Action::RunLights { .. } => self.radio.has_lights,
            Action::PressButton { .. } => self.radio.button_count() > 0,
            _ => true,
        }
    }

    /// Whether the radio has this function in its list of global functions. They
    /// can't have those that need something of a model.
    pub fn offers_globally(&self, action: &Action) -> bool {
        let is_for_models = matches!(
            action,
            Action::OverrideChannel { .. }
                | Action::AdjustVariable { .. }
                | Action::PressButton { .. }
        );
        !is_for_models && self.offers(action)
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

    /// The conditions that the radio offers for its global functions: those that
    /// don't belong to a model.
    pub fn global_switch_choices(&self) -> Vec<Switch> {
        let mut choices = with_once(self.switch_choices());
        choices.extend(AWAY_FROM_CONTROLS.map(Switch::from));
        choices.retain(|switch| !switch.kind.is_of_a_model());
        choices
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn describes_every_radio_once() {
        assert_eq!(RadioType::ALL.len(), 49);
        let boards: HashSet<_> = RadioType::ALL.iter().map(|r| r.board).collect();
        assert_eq!(boards.len(), 49);
        for radio in RadioType::ALL {
            let board = radio.board.replace('+', "%2B");
            assert!(radio.simulator_address.contains(&board));
            assert!(radio.name.ends_with(radio.short_name), "{}", radio.name);
            let has_most = radio.board == "n14" || radio.sensors == 99;
            assert_eq!(has_most, radio.global_variables == 15);
            assert_eq!(radio.has_colour_screen, radio.screen.1 > 64);
        }
    }

    #[test]
    fn some_letters_and_buttons_are_special() {
        let find = |board| {
            let mut all = RadioType::ALL.iter();
            *all.find(|radio| radio.board == board).unwrap()
        };
        let access = find("x7access");
        let number = |letter| access.switch_number(letter);
        assert_eq!(number(SwitchLetter::D), Some(3));
        assert_eq!(number(SwitchLetter::E), None);
        assert_eq!(number(SwitchLetter::F), Some(4));
        assert_eq!(number(SwitchLetter::I), Some(6));
        assert_eq!(access.switch_count(), 7);
        let set = |_: &str, _: &str, _: &str| Some("3POS".to_owned());
        let hardware = Hardware::new(access, set, OtherSettings::default());
        assert_eq!(hardware.switch(SwitchLetter::E), SwitchType::None);
        assert_eq!(hardware.switches().count(), 7);

        assert_eq!(GX12.button_count(), 8);
        assert_eq!(GX12.button_switch(6), None);
        assert_eq!(GX12.button_switch(7), Some(SwitchLetter::D));
        assert_eq!(GX12.button_switch(8), Some(SwitchLetter::A));
        assert_eq!(GX12.button_switch(9), None);
        assert_eq!(T15.button_count(), T15.buttons);
        assert_eq!(GX12.switch_number(SwitchLetter::D), Some(3));
    }

    #[test]
    fn the_stick_mode_says_what_sticks_and_their_trims_do() {
        use Stick::*;
        for (stick_mode, sticks) in [
            [Rudder, Elevator, Throttle, Aileron],
            [Rudder, Throttle, Elevator, Aileron],
            [Aileron, Elevator, Throttle, Rudder],
            [Aileron, Throttle, Elevator, Rudder],
        ]
        .into_iter()
        .enumerate()
        {
            for (place, stick) in sticks.into_iter().enumerate() {
                let (place, stick_mode) = (place as u8, stick_mode as u8);
                assert_eq!(T15.stick_at(place, stick_mode), Some(stick));
                let trim = T15.trim_in_model(place, stick_mode).unwrap();
                assert_eq!(T15.sticks[trim], stick);
                assert_eq!(TX16S_MK3.trim_in_model(place, stick_mode), Some(trim));
            }
        }
        assert_eq!(T15.stick_at(4, 3), None);
        assert_eq!(T15.trim_in_model(4, 3), None);
        assert_eq!(TX16S_MK3.trim_in_model(5, 3), Some(5));
        assert_eq!(TX16S_MK3.trim_in_model(6, 3), None);

        let car = RadioType::for_board("mt12").unwrap();
        for stick_mode in 0..4 {
            assert_eq!(car.stick_at(1, stick_mode), Some(Trigger));
            assert_eq!(car.stick_at(2, stick_mode), None);
            for trim in 0..5 {
                assert_eq!(car.trim_in_model(trim, stick_mode), Some(trim.into()));
            }
        }
    }

    #[test]
    fn functions_follow_the_radio() {
        let offers = |radio, action| {
            let set = |_: &str, _: &str, _: &str| None;
            let settings = OtherSettings {
                has_key_lock: true,
                ..OtherSettings::default()
            };
            Hardware::new(radio, set, settings).offers(&Action::Plain(action))
        };
        assert!(offers(&T15, PlainAction::DisableTouch));
        assert!(!offers(&GX12, PlainAction::DisableTouch));
        assert!(offers(&GX12, PlainAction::DisableKeys));
        assert!(offers(&GX12, PlainAction::DisableAmplifier));
        let x9e = RadioType::ALL.iter().find(|r| r.board == "x9e");
        assert!(!offers(x9e.unwrap(), PlainAction::DisableAmplifier));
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
