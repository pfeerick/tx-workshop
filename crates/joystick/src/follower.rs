// SPDX-License-Identifier: GPL-3.0-or-later

use tx_workshop_simulator::{Analog, Position, Switch, TrimButton};

use crate::assignments::{Assignments, AxisControl, AxisUse, ButtonControl};
use crate::joystick::{Joystick, State};

/// Something to do on the simulated radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Analog(Analog, i16),
    Switch(Switch, Position),
    /// Move the switch to its next position, and from the last to the first.
    NextPosition(Switch),
    /// Press or release a button, counted from 0 for SW1.
    Button(u8, bool),
    Trim(TrimButton, bool),
}

/// How little a control may move without the radio hearing of it, so that a
/// joystick that nobody touches leaves the controls to the mouse.
const NOISE: i16 = 3;

/// Turns what a joystick does into what to do on the simulated radio.
///
/// It only returns changes. The first time, that is the place of every stick,
/// knob and switch that the joystick moves.
pub struct Follower {
    axes: Vec<(usize, AxisControl, AxisUse, Option<i16>)>,
    buttons: Vec<(usize, ButtonControl, Option<bool>)>,
}

impl Follower {
    pub fn new(joystick: &Joystick, assignments: &Assignments) -> Self {
        let axes = joystick.axes.iter().enumerate();
        let buttons = joystick.buttons.iter().enumerate();
        Self {
            axes: axes
                .filter_map(|(index, axis)| {
                    let usage = assignments.axis(*axis);
                    Some((index, usage.control?, usage, None))
                })
                .collect(),
            buttons: buttons
                .filter_map(|(index, button)| Some((index, assignments.button(*button)?, None)))
                .collect(),
        }
    }

    /// What to do, now that everything is where `state` says.
    pub fn follow(&mut self, state: &State) -> Vec<Move> {
        let mut moves = Vec::new();
        for (index, control, usage, last) in &mut self.axes {
            let Some(position) = state.axes.get(*index) else {
                continue;
            };
            let position = usage.position(*position);
            let is_special = matches!(position, -1024 | 0 | 1024);
            let has_moved = last.is_none_or(|last| {
                position != last && (is_special || position.abs_diff(last) > NOISE as u16)
            });
            if !has_moved {
                continue;
            }
            let before = last.replace(position);
            match *control {
                AxisControl::Analog(analog) => moves.push(Move::Analog(analog, position)),
                AxisControl::Switch(switch) => {
                    let now = switch_position(position);
                    if before.map(switch_position) != Some(now) {
                        moves.push(Move::Switch(switch, now));
                    }
                }
            }
        }
        for (index, control, last) in &mut self.buttons {
            let Some(is_down) = state.buttons.get(*index).copied() else {
                continue;
            };
            let before = last.replace(is_down);
            if before == Some(is_down) {
                continue;
            }
            match *control {
                ButtonControl::Hold(switch) => {
                    let position = if is_down {
                        Position::Down
                    } else {
                        Position::Up
                    };
                    moves.push(Move::Switch(switch, position));
                }
                // Whoever pressed it did so before it was for this.
                _ if before.is_none() => {}
                ButtonControl::Step(switch) => {
                    if is_down {
                        moves.push(Move::NextPosition(switch));
                    }
                }
                ButtonControl::Button(button) => moves.push(Move::Button(button, is_down)),
                ButtonControl::Trim(button) => moves.push(Move::Trim(button, is_down)),
            }
        }
        moves
    }

    /// What to do when the joystick is gone or no longer used: let go of what it
    /// still presses. What an axis moves stays where it is.
    pub fn let_go(self) -> Vec<Move> {
        let buttons = self.buttons.into_iter();
        buttons
            .filter(|(_, _, last)| *last == Some(true))
            .filter_map(|(_, control, _)| match control {
                ButtonControl::Hold(switch) => Some(Move::Switch(switch, Position::Up)),
                ButtonControl::Step(_) => None,
                ButtonControl::Button(button) => Some(Move::Button(button, false)),
                ButtonControl::Trim(button) => Some(Move::Trim(button, false)),
            })
            .collect()
    }
}

fn switch_position(position: i16) -> Position {
    match position {
        ..-512 => Position::Up,
        -512..=512 => Position::Middle,
        _ => Position::Down,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::joystick::{AxisKind, Button, JoystickKind, number_axes};

    const KNOB: Analog = Analog::Knob(1);
    const SA: Switch = Switch(0);
    const SB: Switch = Switch(1);
    const TRIM: TrimButton = TrimButton { trim: 1, up: true };

    fn follower() -> Follower {
        let joystick = Joystick {
            id: "1:2".into(),
            name: "Test".into(),
            kind: JoystickKind::Other,
            axes: number_axes([AxisKind::X, AxisKind::Y, AxisKind::Slider]),
            buttons: (1..=5).map(Button::Number).collect(),
            hidden_axes: 0,
        };
        let mut assignments = Assignments::default();
        // The second axis does nothing.
        for (axis, control) in [(0, AxisControl::Analog(KNOB)), (2, AxisControl::Switch(SA))] {
            let usage = AxisUse {
                control: Some(control),
                is_reversed: axis == 0,
                ..AxisUse::default()
            };
            assignments.set_axis(joystick.axes[axis], usage);
        }
        for (button, control) in [
            (1, ButtonControl::Hold(SB)),
            (2, ButtonControl::Step(SB)),
            (3, ButtonControl::Button(4)),
            (5, ButtonControl::Trim(TRIM)),
        ] {
            assignments.set_button(Button::Number(button), Some(control));
        }
        Follower::new(&joystick, &assignments)
    }

    fn state(axes: [i16; 3], pressed: &[usize]) -> State {
        State {
            axes: axes.into(),
            buttons: (1..=5).map(|button| pressed.contains(&button)).collect(),
        }
    }

    #[test]
    fn it_starts_with_the_place_of_everything() {
        let mut follower = follower();
        let first = follower.follow(&state([200, 700, -900], &[2, 3, 5]));
        let expected = [
            Move::Analog(KNOB, -200),
            Move::Switch(SA, Position::Up),
            Move::Switch(SB, Position::Up),
        ];
        assert_eq!(first, expected);
        assert_eq!(follower.follow(&state([200, -700, -900], &[2, 3, 5])), []);
    }

    #[test]
    fn only_real_changes_come_out() {
        let mut follower = follower();
        let mut follow = |axis, slider| follower.follow(&state([axis, 0, slider], &[]));
        follow(500, 0);
        assert_eq!(follow(502, 300), []);
        assert_eq!(follow(497, -300), []);
        assert_eq!(follow(504, 0), [Move::Analog(KNOB, -504)]);
        // The ends and the middle are always reached.
        assert_eq!(follow(1022, 0), [Move::Analog(KNOB, -1022)]);
        assert_eq!(follow(1024, 0), [Move::Analog(KNOB, -1024)]);
        assert_eq!(follow(2, 0), [Move::Analog(KNOB, -2)]);
        assert_eq!(follow(0, 0), [Move::Analog(KNOB, 0)]);
        assert_eq!(follow(-3, 0), []);

        assert_eq!(follow(0, 900), [Move::Switch(SA, Position::Down)]);
        assert_eq!(follow(0, 600), []);
        assert_eq!(follow(0, 0), [Move::Switch(SA, Position::Middle)]);
    }

    #[test]
    fn buttons_press_and_let_go() {
        let mut follower = follower();
        follower.follow(&state([0; 3], &[]));
        let mut follow = |pressed: &[usize]| follower.follow(&state([0; 3], pressed));
        assert_eq!(follow(&[1]), [Move::Switch(SB, Position::Down)]);
        assert_eq!(follow(&[]), [Move::Switch(SB, Position::Up)]);
        assert_eq!(follow(&[2]), [Move::NextPosition(SB)]);
        assert_eq!(follow(&[]), []);
        assert_eq!(follow(&[3, 4]), [Move::Button(4, true)]);
        let both = [Move::Button(4, false), Move::Trim(TRIM, true)];
        assert_eq!(follow(&[5]), both);
        assert_eq!(follow(&[1, 5]), [Move::Switch(SB, Position::Down)]);
        let all = [Move::Switch(SB, Position::Up), Move::Trim(TRIM, false)];
        assert_eq!(follower.let_go(), all);
    }

    #[test]
    fn a_state_of_another_joystick_does_no_harm() {
        assert_eq!(follower().follow(&State::default()), []);
    }
}
