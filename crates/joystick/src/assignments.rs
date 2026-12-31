// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use tx_workshop_simulator::{Analog, Controls, Switch, TrimButton};

use crate::joystick::{Axis, AxisKind, Button, Direction, Joystick, JoystickKind};

/// What an axis moves on the simulated radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AxisControl {
    Analog(Analog),
    /// Up at the axis's low end, and down at its high end, unless it is reversed.
    Switch(Switch),
}

/// What a button does on the simulated radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonControl {
    /// The switch is down while the button is pressed, and otherwise up. A
    /// connected radio sends its switches like this.
    Hold(Switch),
    /// Each press moves the switch one position on.
    Step(Switch),
    /// One of the radio's buttons, counted from 0 for SW1.
    Button(u8),
    Trim(TrimButton),
}

/// The positions that an axis really reaches, and where it rests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ends {
    pub lowest: i16,
    pub centre: i16,
    pub highest: i16,
}

impl Default for Ends {
    fn default() -> Self {
        Self {
            lowest: -1024,
            centre: 0,
            highest: 1024,
        }
    }
}

impl Ends {
    /// Spreads a position between these to -1024 to 1024.
    fn spread(self, position: i16) -> i16 {
        let [lowest, centre, highest] = [self.lowest, self.centre, self.highest].map(i32::from);
        if !(lowest < centre && centre < highest) {
            return position;
        }
        let from_centre = i32::from(position) - centre;
        let side = match from_centre < 0 {
            true => centre - lowest,
            false => highest - centre,
        };
        (from_centre * 1024 / side).clamp(-1024, 1024) as i16
    }
}

/// How an axis is used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AxisUse {
    pub control: Option<AxisControl>,
    /// Its low end moves a stick to the right or up, and a switch down.
    pub is_reversed: bool,
    pub ends: Ends,
}

impl AxisUse {
    /// Where the control goes when the axis is at a position.
    pub fn position(&self, position: i16) -> i16 {
        let position = self.ends.spread(position);
        if self.is_reversed {
            -position
        } else {
            position
        }
    }
}

/// What the axes and buttons of a joystick do on the simulated radio.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Assignments {
    pub(crate) axes: BTreeMap<Axis, AxisUse>,
    pub(crate) buttons: BTreeMap<Button, ButtonControl>,
}

/// Whether a connected radio sends its channels 1 to 8 as axes, in this order, and
/// the next 24 as buttons. The eighth is a dial, or a second slider in old
/// versions.
fn is_classic(joystick: &Joystick) -> bool {
    let kinds = joystick.axes.iter().map(|axis| axis.kind);
    let first = [
        AxisKind::X,
        AxisKind::Y,
        AxisKind::Z,
        AxisKind::RotationX,
        AxisKind::RotationY,
        AxisKind::RotationZ,
        AxisKind::Slider,
    ];
    kinds.take(first.len()).eq(first) && joystick.buttons.len() == 24
}

impl Assignments {
    /// What makes sense for a joystick that nobody has set up yet. It is empty if
    /// that isn't clear, so that the person has to say.
    ///
    /// `channels` says which controls the first channels of a connected radio
    /// move, as that sends its channels and not its sticks. In its advanced mode
    /// it doesn't say which channels these are, so then the person has to.
    pub fn usual(joystick: &Joystick, channels: &[Analog], controls: &Controls) -> Self {
        let mut assignments = Self::default();
        let mut assign = |axis, analog, is_reversed| {
            let has_control = controls.inputs().any(|input| input == analog);
            if joystick.axes.contains(&axis) && has_control {
                let mut usage = AxisUse {
                    is_reversed,
                    ..AxisUse::default()
                };
                usage.control = Some(AxisControl::Analog(analog));
                assignments.axes.insert(axis, usage);
            }
        };
        match joystick.kind {
            JoystickKind::Radio if is_classic(joystick) => {
                for (axis, analog) in joystick.axes.iter().zip(channels) {
                    assign(*axis, *analog, false);
                }
            }
            JoystickKind::Gamepad => {
                let first = |kind| Axis { kind, copy: 0 };
                let has_all = |kinds: &[AxisKind; 2]| {
                    let mut kinds = kinds.iter();
                    kinds.all(|kind| joystick.axes.contains(&first(*kind)))
                };
                // Down is the high end on gamepads.
                assign(first(AxisKind::X), Analog::LeftStickAcross, false);
                assign(first(AxisKind::Y), Analog::LeftStickUp, true);
                assign(first(AxisKind::X), Analog::Steering, false);
                assign(first(AxisKind::Y), Analog::Trigger, true);
                if let Some([across, up]) = RIGHT_STICKS.iter().find(|kinds| has_all(kinds)) {
                    assign(first(*across), Analog::RightStickAcross, false);
                    assign(first(*up), Analog::RightStickUp, true);
                }
                for direction in Direction::ALL {
                    let (trim, up) = match direction {
                        Direction::Up => (Analog::RightStickUp, true),
                        Direction::Down => (Analog::RightStickUp, false),
                        Direction::Right => (Analog::RightStickAcross, true),
                        Direction::Left => (Analog::RightStickAcross, false),
                    };
                    let trim = trim.trim().filter(|trim| *trim < controls.trims());
                    let button = Button::Hat(0, direction);
                    if let Some(trim) = trim.filter(|_| joystick.buttons.contains(&button)) {
                        let trim = ButtonControl::Trim(TrimButton { trim, up });
                        assignments.buttons.insert(button, trim);
                    }
                }
            }
            JoystickKind::Radio | JoystickKind::Other => {}
        }
        assignments
    }

    /// Whether nothing on the joystick does anything.
    pub fn is_empty(&self) -> bool {
        self.buttons.is_empty() && self.axes.values().all(|usage| usage.control.is_none())
    }

    /// Whether it moves a stick, or a car's wheel or trigger.
    pub fn moves_a_stick(&self) -> bool {
        self.axes.values().any(|usage| {
            matches!(usage.control, Some(AxisControl::Analog(control))
                if !matches!(control, Analog::Knob(_)))
        })
    }

    /// Adds what the axes do in `usual`, for those that do nothing here. What is
    /// known about their ends stays.
    pub fn with_axes_of(mut self, usual: &Assignments) -> Self {
        for (axis, other) in &usual.axes {
            let usage = self.axis(*axis);
            if usage.control.is_none() && other.control.is_some() {
                let ends = usage.ends;
                self.set_axis(*axis, AxisUse { ends, ..*other });
            }
        }
        self
    }

    pub fn axis(&self, axis: Axis) -> AxisUse {
        self.axes.get(&axis).copied().unwrap_or_default()
    }

    /// If another axis moved the same control, it doesn't any more.
    pub fn set_axis(&mut self, axis: Axis, usage: AxisUse) {
        for other in self.axes.values_mut() {
            if other.control == usage.control {
                other.control = None;
            }
        }
        self.axes.insert(axis, usage);
    }

    /// Which axis moves a control.
    pub fn axis_for(&self, control: AxisControl) -> Option<Axis> {
        let mut axes = self.axes.iter();
        axes.find_map(|(axis, usage)| (usage.control == Some(control)).then_some(*axis))
    }

    pub fn button(&self, button: Button) -> Option<ButtonControl> {
        self.buttons.get(&button).copied()
    }

    /// Several buttons can do the same.
    pub fn set_button(&mut self, button: Button, control: Option<ButtonControl>) {
        match control {
            Some(control) => self.buttons.insert(button, control),
            None => self.buttons.remove(&button),
        };
    }

    /// The same with other numbers for the switches and knobs, and without those
    /// that have none.
    pub(crate) fn with_numbers(
        mut self,
        switch_number: impl Fn(Switch) -> Option<Switch>,
        knob_number: impl Fn(u8) -> Option<u8>,
    ) -> Self {
        for usage in self.axes.values_mut() {
            usage.control = match usage.control {
                Some(AxisControl::Switch(switch)) => switch_number(switch).map(AxisControl::Switch),
                Some(AxisControl::Analog(Analog::Knob(knob))) => {
                    knob_number(knob).map(|knob| AxisControl::Analog(Analog::Knob(knob)))
                }
                other => other,
            };
        }
        self.buttons.retain(|_, control| match control {
            ButtonControl::Hold(switch) | ButtonControl::Step(switch) => {
                let new = switch_number(*switch);
                *switch = new.unwrap_or(*switch);
                new.is_some()
            }
            ButtonControl::Button(_) | ButtonControl::Trim(_) => true,
        });
        self
    }

    /// The same without what a radio doesn't have. `buttons` is how many buttons
    /// a model can set up on it.
    pub(crate) fn for_radio(mut self, controls: &Controls, buttons: u8) -> Self {
        let has_switch = |switch: Switch| usize::from(switch.0) < controls.switch_count();
        for usage in self.axes.values_mut() {
            usage.control = usage.control.filter(|control| match control {
                AxisControl::Analog(analog) => controls.inputs().any(|input| input == *analog),
                AxisControl::Switch(switch) => has_switch(*switch),
            });
        }
        self.buttons.retain(|_, control| match control {
            ButtonControl::Hold(switch) | ButtonControl::Step(switch) => has_switch(*switch),
            ButtonControl::Button(button) => *button < buttons,
            ButtonControl::Trim(button) => button.trim < controls.trims(),
        });
        self
    }
}

/// Which axes the right stick of a gamepad has, across and up, best guess first.
/// The other pair is then the triggers. Linux gives every gamepad that it knows
/// the first pair, while the gamepads themselves differ.
const RIGHT_STICKS: [[AxisKind; 2]; 2] = {
    const ROTATIONS: [AxisKind; 2] = [AxisKind::RotationX, AxisKind::RotationY];
    const DEPTHS: [AxisKind; 2] = [AxisKind::Z, AxisKind::RotationZ];
    if cfg!(target_os = "linux") {
        [ROTATIONS, DEPTHS]
    } else {
        [DEPTHS, ROTATIONS]
    }
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::joystick::number_axes;

    fn joystick(kind: JoystickKind, axes: &[AxisKind], buttons: Vec<Button>) -> Joystick {
        Joystick {
            id: "1:2".into(),
            name: "Test".into(),
            kind,
            axes: number_axes(axes.iter().copied()),
            buttons,
            hidden_axes: 0,
        }
    }

    fn controls() -> Controls {
        Controls::new(2, 6).with_trims(4)
    }

    const SLIDER: AxisKind = AxisKind::Slider;
    const STICKS: [Analog; 4] = [
        Analog::RightStickAcross,
        Analog::RightStickUp,
        Analog::LeftStickUp,
        Analog::LeftStickAcross,
    ];

    fn moved(assignments: &Assignments) -> Vec<(String, Analog, bool)> {
        let axes = assignments.axes.iter();
        axes.map(|(axis, usage)| match usage.control {
            Some(AxisControl::Analog(analog)) => (axis.to_string(), analog, usage.is_reversed),
            other => panic!("{other:?}"),
        })
        .collect()
    }

    #[test]
    fn the_channels_of_a_radio_move_the_sticks_they_are_for() {
        use AxisKind::*;
        let buttons: Vec<_> = (1..=24).map(Button::Number).collect();
        let mut axes = [X, Y, Z, RotationX, RotationY, RotationZ, Slider, Dial];
        let radio = joystick(JoystickKind::Radio, &axes, buttons.clone());
        let assignments = Assignments::usual(&radio, &STICKS, &controls());
        let expected = [
            ("X".into(), Analog::RightStickAcross, false),
            ("Y".into(), Analog::RightStickUp, false),
            ("Z".into(), Analog::LeftStickUp, false),
            ("X rotation".into(), Analog::LeftStickAcross, false),
        ];
        assert_eq!(moved(&assignments), expected);
        // In its advanced mode, any channel can be any axis.
        axes.swap(0, 1);
        let advanced = joystick(JoystickKind::Radio, &axes, buttons);
        assert!(Assignments::usual(&advanced, &STICKS, &controls()).is_empty());
        // Nothing that the simulated radio lacks.
        let car = Controls::for_car(1, 2);
        assert!(Assignments::usual(&radio, &STICKS, &car).is_empty());
        let two = [Analog::Steering, Analog::Trigger];
        assert_eq!(Assignments::usual(&radio, &two, &car).axes.len(), 2);
    }

    #[test]
    fn a_gamepad_works_at_once_and_other_joysticks_ask() {
        use AxisKind::*;
        let hat = Direction::ALL.map(|direction| Button::Hat(0, direction));
        for (axes, across, up) in [
            (&[X, Y, Z, RotationZ][..], "Z", "Z rotation"),
            (&[X, Y, RotationX, RotationY], "X rotation", "Y rotation"),
        ] {
            let pad = joystick(JoystickKind::Gamepad, axes, hat.to_vec());
            let assignments = Assignments::usual(&pad, &[], &controls());
            let expected = [
                ("X".into(), Analog::LeftStickAcross, false),
                ("Y".into(), Analog::LeftStickUp, true),
                (across.into(), Analog::RightStickAcross, false),
                (up.into(), Analog::RightStickUp, true),
            ];
            assert_eq!(moved(&assignments), expected);
            let button = assignments.button(Button::Hat(0, Direction::Down));
            let trim = TrimButton { trim: 2, up: false };
            assert_eq!(button, Some(ButtonControl::Trim(trim)));
        }
        let pad = joystick(JoystickKind::Gamepad, &[X, Y, Z], Vec::new());
        let car = Assignments::usual(&pad, &[], &Controls::for_car(0, 1));
        let expected = [
            ("X".into(), Analog::Steering, false),
            ("Y".into(), Analog::Trigger, true),
        ];
        assert_eq!(moved(&car), expected);
        assert!(car.buttons.is_empty());

        let other = joystick(JoystickKind::Other, &[X, Y, Z], hat.to_vec());
        assert!(Assignments::usual(&other, &STICKS, &controls()).is_empty());
    }

    #[test]
    fn a_control_follows_one_axis() {
        let [first, second] = [0, 1].map(|copy| Axis { kind: SLIDER, copy });
        let mut assignments = Assignments::default();
        let control = AxisControl::Analog(Analog::Knob(0));
        let ends = Ends {
            lowest: -900,
            ..Ends::default()
        };
        let usage = AxisUse {
            control: Some(control),
            is_reversed: true,
            ends,
        };
        assignments.set_axis(first, usage);
        assert_eq!(assignments.axis_for(control), Some(first));
        assignments.set_axis(second, usage);
        assert_eq!(assignments.axis_for(control), Some(second));
        // What is known about the axis itself stays.
        let left = AxisUse {
            control: None,
            ..usage
        };
        assert_eq!(assignments.axis(first), left);
        assignments.set_axis(second, left);
        assert!(assignments.is_empty());
    }

    #[test]
    fn it_takes_what_an_axis_usually_does() {
        let axes = number_axes([AxisKind::X, AxisKind::Y]);
        let ends = Ends {
            lowest: -900,
            ..Ends::default()
        };
        let usage = |control, ends| AxisUse {
            control: Some(AxisControl::Analog(control)),
            is_reversed: true,
            ends,
        };
        let mut now = Assignments::default();
        let measured = AxisUse {
            ends,
            ..AxisUse::default()
        };
        now.set_axis(axes[0], measured);
        now.set_axis(axes[1], usage(Analog::Knob(0), ends));
        assert!(!now.moves_a_stick());
        let mut usual = Assignments::default();
        usual.set_axis(axes[0], usage(Analog::Steering, Ends::default()));
        usual.set_axis(axes[1], usage(Analog::Trigger, Ends::default()));
        let both = now.with_axes_of(&usual);
        assert!(both.moves_a_stick());
        assert_eq!(both.axis(axes[0]), usage(Analog::Steering, ends));
        assert_eq!(both.axis(axes[1]), usage(Analog::Knob(0), ends));
    }

    #[test]
    fn positions_are_spread_between_the_ends() {
        let ends = Ends {
            lowest: -800,
            centre: 100,
            highest: 900,
        };
        let mut usage = AxisUse {
            ends,
            ..AxisUse::default()
        };
        let positions = [-1024, -800, -350, 100, 500, 900, 1024];
        let expected = [-1024, -1024, -512, 0, 512, 1024, 1024];
        assert_eq!(positions.map(|now| usage.position(now)), expected);
        usage.is_reversed = true;
        assert_eq!(usage.position(500), -512);
        // Ends that make no sense, for example from a damaged file.
        usage = AxisUse::default();
        usage.ends.centre = usage.ends.highest;
        assert_eq!(usage.position(300), 300);
    }
}
