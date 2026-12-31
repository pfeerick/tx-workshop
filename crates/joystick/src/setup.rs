// SPDX-License-Identifier: GPL-3.0-or-later

//! What a person does with a joystick while setting it up.

use std::time::{Duration, Instant};

use crate::assignments::{Assignments, Ends};
use crate::joystick::{Axis, Button, Joystick, State};

/// How far an axis has to go to count as moved on purpose.
const MOVED: i16 = 400;
/// How far it may wander while nobody touches it.
const AT_REST: i16 = 40;
/// How long nothing may move before something counts as moved.
const REST: Duration = Duration::from_millis(300);
/// How much of each end an axis doesn't have to reach, because a stick rarely
/// comes back to exactly the same place.
const MARGIN: i16 = 8;

/// What a person just moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// `up` means towards its high end.
    Axis {
        axis: Axis,
        up: bool,
    },
    Button(Button),
}

/// Finds out what a person moves after a question such as "Move the left stick to
/// the right".
///
/// Use a new one for each question. It starts to listen when nothing has moved
/// for a moment.
pub struct Listener {
    /// `None` for one that is ignored.
    axes: Vec<Option<Axis>>,
    buttons: Vec<Button>,
    /// Where everything was, and since when.
    rest: Option<(State, Instant)>,
    is_listening: bool,
}

impl Listener {
    /// `ignored` has the axes that already have an answer. A stick that goes back
    /// to its middle after one question would otherwise answer the next.
    pub fn new(joystick: &Joystick, ignored: &[Axis]) -> Self {
        let axes = joystick.axes.iter();
        Self {
            axes: (axes.map(|axis| (!ignored.contains(axis)).then_some(*axis))).collect(),
            buttons: joystick.buttons.clone(),
            rest: None,
            is_listening: false,
        }
    }

    /// Whether it is ready for the person to move something.
    pub fn is_listening(&self) -> bool {
        self.is_listening
    }

    /// Call this often, with where everything is now, until it returns something.
    pub fn listen(&mut self, state: &State, now: Instant) -> Option<Moved> {
        let Some((rest, since)) = &mut self.rest else {
            self.rest = Some((state.clone(), now));
            return None;
        };
        // A button that is let go can be pressed again.
        let buttons = state.buttons.iter().zip(&mut rest.buttons);
        let mut pressed = None;
        for (index, (is_down, was_down)) in buttons.enumerate() {
            if *is_down && !*was_down {
                pressed = pressed.or(self.buttons.get(index));
            }
            *was_down &= *is_down;
        }
        let (axis, distance) = (self.axes.iter().zip(&state.axes).zip(&rest.axes))
            .filter_map(|((axis, position), rest)| Some(((*axis)?, position - rest)))
            .max_by_key(|(_, distance)| distance.abs())
            .map_or((None, 0), |(axis, distance)| (Some(axis), distance));

        if !self.is_listening {
            if distance.abs() > AT_REST || pressed.is_some() {
                self.rest = Some((state.clone(), now));
            } else if now.duration_since(*since) >= REST {
                self.is_listening = true;
            }
            return None;
        }
        if let Some(button) = pressed {
            return Some(Moved::Button(*button));
        }
        axis.filter(|_| distance.abs() >= MOVED)
            .map(|axis| Moved::Axis {
                axis,
                up: distance > 0,
            })
    }
}

/// Finds the ends of the axes while a person moves everything as far as it goes.
pub struct Calibration {
    lowest: Vec<i16>,
    highest: Vec<i16>,
}

impl Calibration {
    pub fn new(state: &State) -> Self {
        Self {
            lowest: state.axes.clone(),
            highest: state.axes.clone(),
        }
    }

    /// Call this often, with where everything is now.
    pub fn follow(&mut self, state: &State) {
        let ends = self.lowest.iter_mut().zip(&mut self.highest);
        for ((lowest, highest), position) in ends.zip(&state.axes) {
            *lowest = *position.min(lowest);
            *highest = *position.max(highest);
        }
    }

    /// The ends of each axis, in the joystick's order. `None` for those that
    /// nobody moved. Call this when the person has let go of everything, and
    /// says so. The middle of an axis that doesn't rest there, such as a throttle,
    /// is halfway between its ends.
    pub fn ends(&self, at_rest: &State) -> Vec<Option<Ends>> {
        let ends = self.lowest.iter().zip(&self.highest).zip(&at_rest.axes);
        ends.map(|((lowest, highest), centre)| {
            let span = highest - lowest;
            if span < MOVED {
                return None;
            }
            let (lowest, highest) = (lowest + MARGIN, highest - MARGIN);
            let quarter = span / 4;
            let is_central = (lowest + quarter..=highest - quarter).contains(centre);
            Some(Ends {
                lowest,
                centre: if is_central {
                    *centre
                } else {
                    lowest + (highest - lowest) / 2
                },
                highest,
            })
        })
        .collect()
    }

    /// Gives the axes that were moved their [`ends`](Self::ends).
    pub fn apply(&self, joystick: &Joystick, at_rest: &State, assignments: &mut Assignments) {
        for (axis, ends) in joystick.axes.iter().zip(self.ends(at_rest)) {
            if let Some(ends) = ends {
                let mut usage = assignments.axis(*axis);
                usage.ends = ends;
                assignments.set_axis(*axis, usage);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignments::{AxisControl, AxisUse};
    use crate::joystick::{AxisKind, JoystickKind, number_axes};
    use tx_workshop_simulator::Analog;

    fn joystick() -> Joystick {
        Joystick {
            id: "1:2".into(),
            name: "Test".into(),
            kind: JoystickKind::Other,
            axes: number_axes([AxisKind::X, AxisKind::Y, AxisKind::Slider]),
            buttons: vec![Button::Number(1), Button::Number(2)],
            hidden_axes: 0,
        }
    }

    fn state(axes: [i16; 3], buttons: [bool; 2]) -> State {
        State {
            axes: axes.into(),
            buttons: buttons.into(),
        }
    }

    /// Shows a listener the same for half a second.
    fn hold(listener: &mut Listener, now: &mut Instant, state: &State) -> Option<Moved> {
        (0..10).find_map(|_| {
            *now += Duration::from_millis(50);
            listener.listen(state, *now)
        })
    }

    #[test]
    fn it_tells_what_was_moved_and_which_way() {
        let joystick = joystick();
        let [x, y, slider] = joystick.axes[..] else {
            unreachable!()
        };
        let mut now = Instant::now();
        let off = [false; 2];
        // The slider rests at its low end.
        let rest = state([3, -5, -1024], off);
        let mut listener = Listener::new(&joystick, &[]);
        assert_eq!(hold(&mut listener, &mut now, &rest), None);
        assert!(listener.is_listening());
        // Small movements are nothing, and the largest one counts.
        let small = state([120, 200, -1000], off);
        assert_eq!(hold(&mut listener, &mut now, &small), None);
        let moved = hold(&mut listener, &mut now, &state([500, -900, -1024], off));
        assert_eq!(moved, Some(Moved::Axis { axis: y, up: false }));

        // The stick goes back to its middle after the next question came.
        let mut listener = Listener::new(&joystick, &[y]);
        let held = state([3, -900, -1024], off);
        assert_eq!(hold(&mut listener, &mut now, &held), None);
        assert_eq!(hold(&mut listener, &mut now, &rest), None);
        let moved = hold(&mut listener, &mut now, &state([3, -5, 0], off));
        let up = true;
        assert_eq!(moved, Some(Moved::Axis { axis: slider, up }));

        // Nothing counts before everything has been still.
        let mut listener = Listener::new(&joystick, &[]);
        for step in 0..20 {
            now += Duration::from_millis(50);
            let moving = state([step * 50, 0, 0], off);
            assert_eq!(listener.listen(&moving, now), None);
            assert!(!listener.is_listening());
        }
        let far = state([950, 0, 0], off);
        assert_eq!(hold(&mut listener, &mut now, &far), None);
        let moved = hold(&mut listener, &mut now, &state([0; 3], off));
        assert_eq!(moved, Some(Moved::Axis { axis: x, up: false }));
    }

    #[test]
    fn it_tells_which_button_was_pressed() {
        let joystick = joystick();
        let mut now = Instant::now();
        let at = |buttons| state([0; 3], buttons);
        // The first one is still down from the last question.
        let mut listener = Listener::new(&joystick, &[]);
        assert_eq!(hold(&mut listener, &mut now, &at([true, false])), None);
        assert_eq!(hold(&mut listener, &mut now, &at([false, false])), None);
        let moved = hold(&mut listener, &mut now, &at([true, false]));
        assert_eq!(moved, Some(Moved::Button(Button::Number(1))));
        let mut listener = Listener::new(&joystick, &[]);
        assert_eq!(hold(&mut listener, &mut now, &at([true, false])), None);
        let moved = hold(&mut listener, &mut now, &at([true, true]));
        assert_eq!(moved, Some(Moved::Button(Button::Number(2))));
    }

    #[test]
    fn it_finds_the_ends_and_the_middle() {
        let joystick = joystick();
        let off = [false; 2];
        let mut calibration = Calibration::new(&state([10, 0, -900], off));
        for axes in [[-700, 30, 850], [800, -50, -950], [10, 0, 0]] {
            calibration.follow(&state(axes, off));
        }
        let mut assignments = Assignments::default();
        let control = Some(AxisControl::Analog(Analog::LeftStickUp));
        let usage = AxisUse {
            control,
            is_reversed: true,
            ends: Ends::default(),
        };
        assignments.set_axis(joystick.axes[0], usage);
        // The slider doesn't return to the middle.
        let at_rest = state([12, 0, -940], off);
        calibration.apply(&joystick, &at_rest, &mut assignments);
        let ends = |lowest, centre, highest| Ends {
            lowest,
            centre,
            highest,
        };
        let expected = AxisUse {
            ends: ends(-692, 12, 792),
            ..usage
        };
        assert_eq!(assignments.axis(joystick.axes[0]), expected);
        assert_eq!(expected.position(12), 0);
        // Nobody moved the second one.
        assert_eq!(assignments.axis(joystick.axes[1]), AxisUse::default());
        let slider = assignments.axis(joystick.axes[2]).ends;
        assert_eq!(slider, ends(-942, -50, 842));
    }
}
