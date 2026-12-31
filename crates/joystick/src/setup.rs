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
/// How close a stick comes to its middle when it is let go.
const BACK: u16 = 80;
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

    /// Where everything was before the person moved something, once it listens.
    pub fn at_rest(&self) -> Option<&State> {
        let (rest, _) = self.rest.as_ref().filter(|_| self.is_listening)?;
        Some(rest)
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
    start: Vec<i16>,
    lowest: Vec<i16>,
    highest: Vec<i16>,
}

impl Calibration {
    /// `at_rest` is from before the person touched anything, because a stick that
    /// is still held to one side would otherwise seem to rest there. `now` is where
    /// everything is now.
    pub fn new(at_rest: &State, now: &State) -> Self {
        Self {
            start: at_rest.axes.clone(),
            lowest: now.axes.clone(),
            highest: now.axes.clone(),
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
    /// nobody moved, or only from the middle to one side. Call this when the person
    /// has let go of everything, and says so. The middle of an axis that doesn't
    /// spring back to where it was, such as a throttle, is halfway between its ends.
    pub fn ends(&self, at_rest: &State) -> Vec<Option<Ends>> {
        let ends = self.lowest.iter().zip(&self.highest);
        let places = self.start.iter().zip(&at_rest.axes);
        ends.zip(places)
            .map(|((lowest, highest), (start, centre))| {
                if highest - lowest < MOVED {
                    return None;
                }
                let (lowest, highest) = (*lowest.min(start), *highest.max(start));
                let quarter = (highest - lowest) / 4;
                let (lowest, highest) = (lowest + MARGIN, highest - MARGIN);
                let halfway = lowest + (highest - lowest) / 2;
                let is_central = (lowest + quarter..=highest - quarter).contains(start);
                // A stick that only went to one side. A lever starts at an end too,
                // but its other end is on the other side of the middle.
                if !is_central && start.abs() < halfway.abs() {
                    return None;
                }
                let is_back = centre.abs_diff(*start) <= BACK;
                Some(Ends {
                    lowest,
                    centre: if is_central && is_back {
                        *centre
                    } else {
                        halfway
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
        let rest = state([10, 0, -900], off);
        let mut calibration = Calibration::new(&rest, &rest);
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

    #[test]
    fn a_stick_that_is_still_held_and_a_lever_have_the_right_middle() {
        let off = [false; 2];
        let mut listener = Listener::new(&joystick(), &[]);
        let mut now = Instant::now();
        let rest = state([10, -900, 200], off);
        assert_eq!(listener.at_rest(), None);
        assert_eq!(hold(&mut listener, &mut now, &rest), None);
        // The first one is held to the right, and only goes back to its middle.
        // The other two stay where they are left.
        let held = state([1024, -900, 200], off);
        let mut calibration = Calibration::new(listener.at_rest().unwrap(), &held);
        for axes in [[1024, -1024, 200], [1000, 1024, 1024], [5, 300, -1024]] {
            calibration.follow(&state(axes, off));
        }
        let found = calibration.ends(&state([5, 300, -200], off));
        let ends = Ends {
            lowest: -1016,
            centre: 0,
            highest: 1016,
        };
        assert_eq!(found, [None, Some(ends), Some(ends)]);
    }

    #[test]
    fn only_what_was_really_moved_gets_ends() {
        /// The ends of an axis that starts at the first place, is at the second one
        /// when the questions are over, and stays at the last one.
        fn ends(places: &[i16]) -> Option<(i16, i16, i16)> {
            let all: Vec<_> = (places.iter())
                .map(|place| state([*place, 0, 0], [false; 2]))
                .collect();
            let mut calibration = Calibration::new(&all[0], &all[1]);
            for state in &all[1..] {
                calibration.follow(state);
            }
            let found = calibration.ends(all.last().unwrap())[0];
            found.map(|ends| (ends.lowest, ends.centre, ends.highest))
        }
        // A stick that swings past its middle when it is let go, or is moved a
        // little to the other side.
        for other_side in [0, -100, -200, -350, -500] {
            let found = ends(&[0, 1024, other_side, 0]);
            assert!(
                found.is_none_or(|(_, centre, _)| centre == 0),
                "{other_side}: {found:?}"
            );
        }
        assert_eq!(ends(&[0, 1024, -200, 0]), None);
        assert_eq!(ends(&[0, 1024, -1024, 0]), Some((-1016, 0, 1016)));
        // A throttle that is left halfway after its question.
        assert_eq!(ends(&[-1024, -200, -200]), None);
        assert_eq!(ends(&[-1024, -200, 1024, 300]), Some((-1016, 0, 1016)));
        // A lever that doesn't go far, and rests at its lower end.
        assert_eq!(ends(&[-424, -424, 376, -424]), Some((-416, -24, 368)));
    }
}
