// SPDX-License-Identifier: GPL-3.0-or-later

//! Moves the simulated radio with a joystick, a gamepad or a connected radio, and
//! sets up what each of their axes and buttons does.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, PromptButton, PromptLevel, SharedString, Task, Window};
use tx_workshop_joystick::{
    Assignments, Axis, AxisControl, AxisUse, Button, ButtonControl, Calibration, Follower,
    Joystick, Joysticks, Listener, Move, Moved, Refused, SavedAssignments, State,
};
use tx_workshop_model::{RadioSettings, RadioType, SwitchLetter};
use tx_workshop_simulator::{Analog, Position, Switch};

use crate::simulator_panel::{Holder, Press, SimulatorPanel};

/// How often to look where a joystick is, and otherwise for ones to choose.
const FOLLOW: Duration = Duration::from_millis(10);
const LOOK: Duration = Duration::from_millis(500);
/// How far an axis can move without a difference on the screen.
const INVISIBLE: u16 = 8;
/// How far an axis can move while nobody touches it.
const AT_REST: u16 = 40;

/// Where the joysticks come from. Tests have their own.
pub trait Source {
    fn connected(&self) -> Vec<Arc<Joystick>>;
    fn refused(&self) -> Vec<Refused>;
    fn state(&self, id: &str) -> Option<State>;
}

pub type Watch = Rc<dyn Fn() -> Box<dyn Source>>;

impl Source for Joysticks {
    fn connected(&self) -> Vec<Arc<Joystick>> {
        self.connected()
    }

    fn refused(&self) -> Vec<Refused> {
        self.refused()
    }

    fn state(&self, id: &str) -> Option<State> {
        self.state(id)
    }
}

/// What a person sees while setting up a joystick.
pub enum SetUp {
    /// Everything that it has, with what that does.
    All {
        /// The buttons that were pressed, last one last. A joystick can have too
        /// many to list them all.
        pressed: Vec<Button>,
    },
    /// Asks for one stick after the other.
    Sticks {
        /// Which one, in the order of [`SimulatorPanel::asked_sticks`].
        at: usize,
        listener: Listener,
        answers: Vec<Axis>,
        /// Where everything was before the first question.
        rest: Option<State>,
        before: Assignments,
    },
    /// Asks for everything to be moved as far as it goes.
    Ends {
        /// Only for where everything rests, if no question came that far.
        listener: Listener,
        calibration: Option<Calibration>,
        before: Assignments,
    },
}

/// The joysticks, and the one that moves the simulated radio.
pub struct JoystickInput {
    /// Starts to look for joysticks. Tests have none, because they don't use what
    /// is connected to the computer.
    pub watch: Option<Watch>,
    source: Option<Box<dyn Source>>,
    file: PathBuf,
    saved: SavedAssignments,
    pub connected: Vec<Arc<Joystick>>,
    pub refused: Vec<Refused>,
    /// It stays chosen while it is unplugged.
    pub chosen: Option<Arc<Joystick>>,
    pub assignments: Assignments,
    /// Whether the person has to say what it does before it is of any use.
    pub needs_set_up: bool,
    follower: Option<Follower>,
    /// Where it is now, unless it is gone or hasn't said so yet.
    pub state: Option<State>,
    /// Where it was when that was last drawn.
    shown: Option<State>,
    /// What the person moved with the mouse and holds there, with where the
    /// joystick was. It takes this back when it is moved.
    taken: Vec<(Analog, i16)>,
    pub set_up: Option<SetUp>,
    /// Why what was set up is only for now.
    pub not_saved: Option<SharedString>,
    /// The type of the simulated radio.
    board: &'static str,
    /// Which sticks the first channels of a connected radio move.
    channels: Vec<Analog>,
    _follow: Option<Task<()>>,
}

impl JoystickInput {
    pub fn new(file: PathBuf) -> Self {
        let watch: Watch = Rc::new(|| Box::new(Joysticks::watch()));
        Self {
            watch: cfg!(not(test)).then_some(watch),
            source: None,
            saved: SavedAssignments::load(&file),
            file,
            connected: Vec::new(),
            refused: Vec::new(),
            chosen: None,
            assignments: Assignments::default(),
            needs_set_up: false,
            follower: None,
            state: None,
            shown: None,
            taken: Vec::new(),
            set_up: None,
            not_saved: None,
            board: "",
            channels: Vec::new(),
            _follow: None,
        }
    }

    /// Whether it asks what the joystick does, instead of moving the radio.
    pub fn is_asking(&self) -> bool {
        let set_up = self.set_up.as_ref();
        set_up.is_some_and(|set_up| !matches!(set_up, SetUp::All { .. }))
    }

    pub fn is_connected(&self) -> bool {
        let chosen = self.chosen.as_ref();
        chosen.is_some_and(|chosen| self.connected.iter().any(|it| it.id == chosen.id))
    }

    /// Where an axis is, from -1024 to 1024 as the joystick says it.
    pub fn axis(&self, axis: Axis) -> Option<i16> {
        let axes = &self.chosen.as_ref()?.axes;
        let index = axes.iter().position(|other| *other == axis)?;
        self.state.as_ref()?.axes.get(index).copied()
    }

    pub fn is_pressed(&self, button: Button) -> bool {
        let place = |joystick: &Arc<Joystick>| joystick.buttons.iter().position(|b| *b == button);
        let index = self.chosen.as_ref().and_then(place);
        let state = self.state.as_ref();
        index.is_some_and(|index| state.is_some_and(|it| it.buttons.get(index) == Some(&true)))
    }

    /// Where it holds a control of the radio, if it does.
    pub fn position(&self, input: Analog) -> Option<i16> {
        self.follower.as_ref()?;
        let axis = self.assignments.axis_for(AxisControl::Analog(input))?;
        Some(self.assignments.axis(axis).position(self.axis(axis)?))
    }

    /// Whether it holds a switch down now.
    pub fn holds_down(&self, switch: Switch) -> bool {
        let (Some(_), Some(joystick)) = (&self.follower, &self.chosen) else {
            return false;
        };
        let axis = self.assignments.axis_for(AxisControl::Switch(switch));
        let position = axis.and_then(|axis| {
            let position = self.axis(axis)?;
            Some(self.assignments.axis(axis).position(position))
        });
        let mut buttons = joystick.buttons.iter();
        position.is_some_and(|position| position > 512)
            || buttons.any(|button| {
                self.assignments.button(*button) == Some(ButtonControl::Hold(switch))
                    && self.is_pressed(*button)
            })
    }

    /// Whether it moved enough to draw it again. A joystick is never quite still.
    fn has_moved(&self, state: &State) -> bool {
        self.shown.as_ref().is_none_or(|shown| {
            let mut axes = shown.axes.iter().zip(&state.axes);
            shown.buttons != state.buttons || axes.any(|(a, b)| a.abs_diff(*b) > INVISIBLE)
        })
    }

    /// Whether the mouse has this control, which it keeps until the joystick is
    /// moved on purpose.
    fn is_taken(&mut self, input: Analog, position: i16) -> bool {
        let mut taken = self.taken.iter();
        let Some(at) = taken.position(|(other, _)| *other == input) else {
            return false;
        };
        let is_still = self.taken[at].1.abs_diff(position) <= AT_REST;
        if !is_still {
            self.taken.swap_remove(at);
        }
        is_still
    }
}

impl SimulatorPanel {
    /// Starts looking for joysticks, once someone wants to see the simulator.
    pub fn look_for_joysticks(&mut self, cx: &mut Context<Self>) {
        if self.joystick.source.is_none()
            && let Some(watch) = self.joystick.watch.clone()
        {
            self.joystick.source = Some(watch());
            self.keep_following(cx);
        }
    }

    /// Stops looking while nobody can see the simulator. The chosen joystick goes
    /// on when it is shown again.
    pub fn leave_joysticks(&mut self, cx: &mut Context<Self>) {
        if self.joystick.source.take().is_none() {
            return;
        }
        self.joystick._follow = None;
        if self.joystick.is_asking() {
            self.cancel_set_up(cx);
        }
        self.let_joystick_go(cx);
        self.joystick.state = None;
        cx.notify();
    }

    fn keep_following(&mut self, cx: &mut Context<Self>) {
        self.joystick._follow = Some(cx.spawn(async move |this, cx| {
            loop {
                let step = this.update(cx, |this, cx| {
                    this.follow_joystick(cx);
                    match this.joystick.is_connected() {
                        true => FOLLOW,
                        false => LOOK,
                    }
                });
                let Ok(step) = step else { break };
                cx.background_executor().timer(step).await;
            }
        }));
    }

    /// Follows the type of radio, and the settings that decide what the channels
    /// of a connected radio move.
    pub(crate) fn show_channels(&mut self, settings: &RadioSettings, cx: &mut Context<Self>) {
        let radio = self.hardware.radio;
        let sticks = radio.sticks_on_channels(settings.channel_order().unwrap_or(0));
        let inputs: Vec<_> = self.controls.inputs().collect();
        let channels = sticks.into_iter().filter_map(|stick| {
            let mut inputs = inputs.iter().copied();
            inputs.find(|input| self.stick_of(*input) == Some(stick))
        });
        let channels: Vec<_> = channels.collect();
        if (radio.board, &channels) != (self.joystick.board, &self.joystick.channels) {
            self.joystick.board = radio.board;
            self.joystick.channels = channels;
            self.joystick_for_radio(cx);
        }
    }

    /// What a stick controls in the active stick mode.
    pub(crate) fn stick_of(&self, input: Analog) -> Option<tx_workshop_model::Stick> {
        let radio = self.hardware.radio;
        radio.stick_at(input.trim()?, self.stick_mode)
    }

    /// Goes on with another radio or model, whose controls are in their middle.
    pub(crate) fn joystick_for_radio(&mut self, cx: &mut Context<Self>) {
        self.joystick.set_up = None;
        self.let_joystick_go(cx);
        self.assign_as_saved();
        cx.notify();
    }

    fn assign_as_saved(&mut self) {
        let Some(joystick) = &self.joystick.chosen else {
            return;
        };
        let radio = self.hardware.radio;
        let (board, buttons) = (radio.board, radio.button_count());
        let (saved, controls) = (&self.joystick.saved, &self.controls);
        let usual = Assignments::usual(joystick, &self.joystick.channels, controls);
        let own = saved.get(joystick, board, controls, buttons);
        // Other types of radio have their switches and knobs in another order.
        let switch = |board: &str, Switch(number)| {
            let other = RadioType::for_board(board)?;
            let mut letters = SwitchLetter::ALL.iter();
            let letter = letters.find(|it| other.switch_number(**it) == Some(number))?;
            radio.switch_number(*letter).map(Switch)
        };
        let knob = |board: &str, number: u8| {
            let other = RadioType::for_board(board)?;
            let label = other.knobs.get(usize::from(number))?.label;
            let place = radio.knobs.iter().position(|knob| knob.label == label)?;
            u8::try_from(place).ok()
        };
        let other = saved.from_another_radio(joystick, board, controls, buttons, switch, knob);
        let (assignments, has_lost_sticks) = match (own, other) {
            (Some(own), _) if !own.is_empty() => (own, false),
            (None, Some(other)) if other.has_lost_sticks => {
                (other.assignments.with_axes_of(&usual), true)
            }
            (None, Some(other)) if !other.assignments.is_empty() => (other.assignments, false),
            // Nobody has set it up, or the person has reset it.
            _ => (usual, false),
        };
        self.joystick.needs_set_up =
            assignments.is_empty() || has_lost_sticks && !assignments.moves_a_stick();
        self.joystick.assignments = assignments;
    }

    /// Moves the radio with a joystick, or with none but the mouse.
    pub(crate) fn choose_joystick(
        &mut self,
        joystick: Option<Arc<Joystick>>,
        cx: &mut Context<Self>,
    ) {
        self.let_joystick_go(cx);
        self.joystick.taken.clear();
        // The other one, or the mouse, starts with sticks that nobody holds.
        if !self.hold_sticks {
            self.let_go(self.controls.inputs().collect());
        }
        self.joystick.state = None;
        self.joystick.set_up = None;
        self.joystick.not_saved = None;
        self.joystick.chosen = joystick;
        self.assign_as_saved();
        if let Some(joystick) = &self.joystick.chosen
            && self.joystick.needs_set_up
        {
            match joystick.axes.is_empty() {
                true => self.show_set_up(cx),
                false => self.ask_for_sticks(cx),
            }
        }
        // It may be waiting to look for joysticks again.
        if self.joystick.source.is_some() {
            self.keep_following(cx);
        }
        cx.notify();
    }

    /// Releases the buttons and switches that the joystick holds down.
    fn let_joystick_go(&mut self, cx: &mut Context<Self>) {
        if let Some(follower) = self.joystick.follower.take() {
            self.make_moves(follower.let_go(), cx);
            self.release_all(Holder::Joystick, cx);
        }
    }

    /// Leaves what the person moved with the mouse where it is.
    pub(crate) fn take_from_joystick(&mut self, inputs: &[Analog]) {
        for input in inputs {
            if let Some(position) = self.joystick.position(*input) {
                self.joystick.taken.retain(|(other, _)| other != input);
                self.joystick.taken.push((*input, position));
            }
        }
    }

    pub(crate) fn give_back_to_joystick(&mut self) {
        self.joystick.taken.clear();
    }

    fn follow_joystick(&mut self, cx: &mut Context<Self>) {
        let input = &mut self.joystick;
        let Some(source) = &input.source else { return };
        let (connected, refused) = (source.connected(), source.refused());
        if (&connected, &refused) != (&input.connected, &input.refused) {
            input.connected = connected;
            input.refused = refused;
            cx.notify();
        }
        let Some(chosen) = &input.chosen else { return };
        let mut connected = input.connected.iter();
        let Some(now) = connected.find(|it| it.id == chosen.id).cloned() else {
            let is_asking = input.is_asking();
            if input.state.take().is_some() || is_asking {
                self.let_joystick_go(cx);
                cx.notify();
            }
            if is_asking {
                self.cancel_set_up(cx);
            }
            return;
        };
        let state = source.state(&now.id);
        // A radio can come back with other axes and buttons.
        if now != *chosen {
            self.choose_joystick(Some(now), cx);
            return;
        }
        let Some(state) = state else { return };
        if input.state.is_none() || input.set_up.is_some() && input.has_moved(&state) {
            input.shown = Some(state.clone());
            cx.notify();
        }
        input.state = Some(state.clone());
        match &mut input.set_up {
            Some(SetUp::Sticks { listener, rest, .. }) => {
                let was_listening = listener.is_listening();
                let moved = listener.listen(&state, Instant::now());
                if was_listening != listener.is_listening() {
                    if rest.is_none() {
                        *rest = listener.at_rest().cloned();
                    }
                    cx.notify();
                }
                if let Some(moved) = moved {
                    self.take_answer(moved, cx);
                }
                return;
            }
            Some(SetUp::Ends {
                listener,
                calibration,
                ..
            }) => {
                if let Some(calibration) = calibration {
                    calibration.follow(&state);
                } else {
                    listener.listen(&state, Instant::now());
                    let rest = listener.at_rest();
                    *calibration = rest.map(|rest| Calibration::new(rest, &state));
                    if calibration.is_some() {
                        cx.notify();
                    }
                }
                return;
            }
            Some(SetUp::All { pressed }) => {
                let buttons = now.buttons.iter().zip(&state.buttons);
                for (button, _) in buttons.filter(|(_, is_down)| **is_down) {
                    if !pressed.contains(button) {
                        pressed.push(*button);
                    }
                }
            }
            None => {}
        }
        let assignments = &input.assignments;
        let follower = (input.follower).get_or_insert_with(|| Follower::new(&now, assignments));
        let moves = follower.follow(&state);
        self.make_moves(moves, cx);
    }

    fn make_moves(&mut self, moves: Vec<Move>, cx: &mut Context<Self>) {
        for each in moves {
            match each {
                Move::Analog(input, position) => {
                    if !self.is_dragged(input) && !self.joystick.is_taken(input, position) {
                        self.set_analog(input, position);
                        cx.notify();
                    }
                }
                Move::Switch(switch, position) => {
                    if let Some(switch) = self.switch_named(switch) {
                        self.move_switch(switch, position, cx);
                    }
                }
                Move::NextPosition(switch) => {
                    if let Some(switch) = self.switch_named(switch) {
                        let (all, now) = (self.positions(switch), self.switch_position(switch));
                        let at = all.iter().position(|position| *position == now);
                        let next = at.map_or(0, |at| (at + 1) % all.len());
                        self.set_switch(switch, all[next], cx);
                    }
                }
                Move::Button(button, is_down) => self.hold(Press::Button(button), is_down, cx),
                Move::Trim(button, is_down) => self.hold(Press::Trim(button), is_down, cx),
            }
        }
    }

    /// Holds a switch that springs back for as long as the joystick does.
    fn move_switch(&mut self, switch: SwitchLetter, position: Position, cx: &mut Context<Self>) {
        let springs_back = self.hardware.springs_back(switch) && !self.is_held(switch);
        if springs_back && position == Position::Down {
            self.press_switch(switch, position, Holder::Joystick, cx);
            return;
        }
        // An axis passes the middle, which not every switch has.
        if !springs_back && !self.positions(switch).contains(&position) {
            return;
        }
        // Its type can have changed since then.
        self.release_switch(switch, Holder::Joystick, cx);
        if !springs_back {
            self.set_switch(switch, position, cx);
        }
    }

    fn hold(&mut self, press: Press, is_down: bool, cx: &mut Context<Self>) {
        if is_down {
            self.press(press, Holder::Joystick, cx);
        } else {
            self.release(press, Holder::Joystick, cx);
        }
    }

    /// The switch with the simulator's number, if the radio is set to have it.
    fn switch_named(&self, number: Switch) -> Option<SwitchLetter> {
        let mut switches = self.hardware.switches();
        switches.find(|switch| self.numbered(*switch) == Some(number))
    }

    fn positions(&self, switch: SwitchLetter) -> Vec<Position> {
        let positions = self.hardware.switch(switch).positions().iter();
        positions.map(|position| from_model(*position)).collect()
    }

    // Setting it up

    /// The sticks to ask for, with where to move them.
    pub(crate) fn asked_sticks(&self) -> &'static [(Analog, &'static str)] {
        if self.hardware.radio.is_for_cars() {
            return &[
                (Analog::Steering, "Wheel to the right"),
                (Analog::Trigger, "Trigger pulled"),
            ];
        }
        &[
            (Analog::LeftStickAcross, "Left stick to the right"),
            (Analog::LeftStickUp, "Left stick up"),
            (Analog::RightStickUp, "Right stick up"),
            (Analog::RightStickAcross, "Right stick to the right"),
        ]
    }

    pub(crate) fn show_set_up(&mut self, cx: &mut Context<Self>) {
        let pressed = Vec::new();
        self.joystick.set_up = Some(SetUp::All { pressed });
        cx.notify();
    }

    pub(crate) fn ask_for_sticks(&mut self, cx: &mut Context<Self>) {
        let before = self.joystick.assignments.clone();
        self.let_joystick_go(cx);
        self.ask_for_stick(0, Vec::new(), None, before, cx);
    }

    fn ask_for_stick(
        &mut self,
        at: usize,
        answers: Vec<Axis>,
        rest: Option<State>,
        before: Assignments,
        cx: &mut Context<Self>,
    ) {
        let Some(joystick) = &self.joystick.chosen else {
            return;
        };
        self.joystick.set_up = Some(match at < self.asked_sticks().len() {
            true => SetUp::Sticks {
                at,
                listener: Listener::new(joystick, &answers),
                answers,
                rest,
                before,
            },
            false => SetUp::Ends {
                listener: Listener::new(joystick, &[]),
                calibration: (rest.as_ref().zip(self.joystick.state.as_ref()))
                    .map(|(rest, now)| Calibration::new(rest, now)),
                before,
            },
        });
        cx.notify();
    }

    fn take_answer(&mut self, moved: Moved, cx: &mut Context<Self>) {
        let Some(SetUp::Sticks {
            at,
            mut answers,
            rest,
            before,
            ..
        }) = self.joystick.set_up.take()
        else {
            return;
        };
        let Moved::Axis { axis, up } = moved else {
            // Only an axis can be a stick, so ask again.
            return self.ask_for_stick(at, answers, rest, before, cx);
        };
        let input = self.asked_sticks()[at].0;
        let assignments = &mut self.joystick.assignments;
        let usage = AxisUse {
            control: Some(AxisControl::Analog(input)),
            is_reversed: !up,
            ends: assignments.axis(axis).ends,
        };
        assignments.set_axis(axis, usage);
        answers.push(axis);
        self.ask_for_stick(at + 1, answers, rest, before, cx);
    }

    /// Goes to the next question, and leaves this stick as it was.
    pub(crate) fn skip_question(&mut self, cx: &mut Context<Self>) {
        match self.joystick.set_up.take() {
            Some(SetUp::Sticks {
                at,
                answers,
                rest,
                before,
                ..
            }) => self.ask_for_stick(at + 1, answers, rest, before, cx),
            Some(SetUp::Ends { .. }) => self.keep_assignments(cx),
            other => self.joystick.set_up = other,
        }
    }

    /// The person moved everything as far as it goes, and let go.
    pub(crate) fn take_ends(&mut self, cx: &mut Context<Self>) {
        let input = &mut self.joystick;
        if let (Some(SetUp::Ends { calibration, .. }), Some(joystick), Some(state)) =
            (&input.set_up, &input.chosen, &input.state)
            && let Some(calibration) = calibration
        {
            calibration.apply(joystick, state, &mut input.assignments);
        }
        self.keep_assignments(cx);
    }

    /// Goes back to how it was before the questions.
    pub(crate) fn cancel_set_up(&mut self, cx: &mut Context<Self>) {
        match self.joystick.set_up.take() {
            Some(SetUp::Sticks { before, .. } | SetUp::Ends { before, .. }) => {
                self.joystick.assignments = before;
                self.show_set_up(cx);
            }
            _ => cx.notify(),
        }
    }

    pub(crate) fn close_set_up(&mut self, cx: &mut Context<Self>) {
        self.joystick.set_up = None;
        cx.notify();
    }

    /// Uses and saves what is set up now, and shows all of it.
    fn keep_assignments(&mut self, cx: &mut Context<Self>) {
        self.save_assignments(self.joystick.assignments.clone(), cx);
    }

    fn save_assignments(&mut self, assignments: Assignments, cx: &mut Context<Self>) {
        let input = &mut self.joystick;
        input.needs_set_up = input.assignments.is_empty();
        if let Some(joystick) = &input.chosen {
            let board = self.hardware.radio.board;
            input.saved.set(joystick, board, assignments);
        }
        let result = input.saved.save(&input.file);
        input.not_saved = result
            .err()
            .map(|error| format!("This couldn't be saved, so it's only for now: {error}").into());
        // The next look at the joystick starts with what is set up now.
        self.let_joystick_go(cx);
        if !self.hold_sticks {
            // Nothing else moves what the joystick no longer does.
            let input = &self.joystick;
            let is_free = |stick: &Analog| {
                let control = AxisControl::Analog(*stick);
                input.assignments.axis_for(control).is_none()
            };
            let free = self.controls.inputs().filter(is_free).collect();
            self.let_go(free);
        }
        if !matches!(self.joystick.set_up, Some(SetUp::All { .. })) {
            self.show_set_up(cx);
        }
        cx.notify();
    }

    pub(crate) fn assign_axis(&mut self, axis: Axis, usage: AxisUse, cx: &mut Context<Self>) {
        self.joystick.assignments.set_axis(axis, usage);
        self.keep_assignments(cx);
    }

    pub(crate) fn assign_button(
        &mut self,
        button: Button,
        control: Option<ButtonControl>,
        cx: &mut Context<Self>,
    ) {
        self.joystick.assignments.set_button(button, control);
        self.keep_assignments(cx);
    }

    /// What makes sense for the joystick if nobody has set it up.
    pub(crate) fn usual_assignments(&self) -> Assignments {
        let input = &self.joystick;
        let usual = |joystick| Assignments::usual(joystick, &input.channels, &self.controls);
        input.chosen.as_deref().map(usual).unwrap_or_default()
    }

    /// Goes back to that. Asks first if nothing would be left.
    pub(crate) fn ask_to_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.usual_assignments().is_empty() {
            return self.reset_assignments(cx);
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Reset this joystick?",
            Some(
                "The app can't guess what it does, so you would have to set it up again for this \
                 type of radio.",
            ),
            &[PromptButton::new("Reset"), PromptButton::cancel("Cancel")],
            cx,
        );
        // Another card can be opened in the main window meanwhile.
        let asked_about = (self.joystick.chosen.clone(), self.hardware.radio.board);
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| {
                    let now = (this.joystick.chosen.clone(), this.hardware.radio.board);
                    if now == asked_about {
                        this.reset_assignments(cx);
                    }
                });
            }
        })
        .detach();
    }

    fn reset_assignments(&mut self, cx: &mut Context<Self>) {
        self.joystick.assignments = self.usual_assignments();
        // They aren't what the person set up, so they go on following the radio's
        // settings.
        self.save_assignments(Assignments::default(), cx);
    }
}

fn from_model(position: tx_workshop_model::Position) -> Position {
    match position {
        tx_workshop_model::Position::Up => Position::Up,
        tx_workshop_model::Position::Middle => Position::Middle,
        tx_workshop_model::Position::Down => Position::Down,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::thread::sleep;

    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
    use tx_workshop_joystick::{AxisKind, Direction, Ends, JoystickKind};
    use tx_workshop_model::RadioValue;
    use tx_workshop_simulator::TrimButton;

    use super::*;
    use crate::simulator_panel::PanelEvent;
    use crate::simulator_panel::tests::{open, radio_of, switch_on, wait_until};
    use crate::test_card::TestCard;
    use crate::workspace::tests as main_window;

    /// Joysticks that a test plugs in and moves.
    #[derive(Clone, Default)]
    struct MadeUp(Rc<RefCell<Vec<Connected>>>, Rc<RefCell<Vec<Refused>>>);

    /// Some say nothing before they are moved.
    type Connected = (Arc<Joystick>, Option<State>);

    impl Source for MadeUp {
        fn connected(&self) -> Vec<Arc<Joystick>> {
            let all = self.0.borrow();
            all.iter().map(|(joystick, _)| joystick.clone()).collect()
        }

        fn refused(&self) -> Vec<Refused> {
            self.1.borrow().clone()
        }

        fn state(&self, id: &str) -> Option<State> {
            let all = self.0.borrow();
            let mut states = all.iter();
            states.find_map(|(joystick, state)| state.clone().filter(|_| joystick.id == id))
        }
    }

    impl MadeUp {
        fn plug_in(&self, joystick: &Arc<Joystick>) {
            self.0.borrow_mut().push((joystick.clone(), None));
            self.wake();
        }

        fn wake(&self) {
            for (joystick, state) in &mut *self.0.borrow_mut() {
                *state = Some(State {
                    axes: vec![0; joystick.axes.len()],
                    buttons: vec![false; joystick.buttons.len()],
                });
            }
        }

        fn is_silent(&self) {
            for (_, state) in &mut *self.0.borrow_mut() {
                *state = None;
            }
        }

        fn change(&self, change: impl FnOnce(&mut State)) {
            change(self.0.borrow_mut()[0].1.as_mut().unwrap());
        }

        fn unplug(&self) {
            self.0.borrow_mut().clear();
        }

        fn axis(&self, index: usize, position: i16) {
            self.change(|state| state.axes[index] = position);
        }

        fn button(&self, index: usize, is_down: bool) {
            self.change(|state| state.buttons[index] = is_down);
        }
    }

    fn joystick(kind: JoystickKind) -> Arc<Joystick> {
        let kinds = [
            AxisKind::X,
            AxisKind::Y,
            AxisKind::RotationX,
            AxisKind::RotationY,
            AxisKind::Slider,
        ];
        let mut buttons: Vec<_> = (1..=12).map(Button::Number).collect();
        buttons.push(Button::Hat(0, Direction::Up));
        Arc::new(Joystick {
            id: "1234:5678".into(),
            name: "A radio with a very long name Joystick".into(),
            kind,
            axes: kinds.map(|kind| Axis { kind, copy: 0 }).to_vec(),
            buttons,
            hidden_axes: 0,
        })
    }

    fn use_joysticks(
        panel: &Entity<SimulatorPanel>,
        joysticks: &MadeUp,
        cx: &mut VisualTestContext,
    ) {
        let joysticks = joysticks.clone();
        panel.update(cx, |panel, cx| {
            panel.joystick.watch = Some(Rc::new(move || Box::new(joysticks.clone())));
            panel.look_for_joysticks(cx);
        });
        look(cx);
    }

    fn look(cx: &mut VisualTestContext) {
        cx.executor().advance_clock(LOOK);
        cx.run_until_parked();
    }

    fn choose(
        panel: &Entity<SimulatorPanel>,
        joysticks: &MadeUp,
        joystick: &Arc<Joystick>,
        cx: &mut VisualTestContext,
    ) {
        joysticks.plug_in(joystick);
        use_joysticks(panel, joysticks, cx);
        panel.update(cx, |panel, cx| {
            assert_eq!(*panel.joystick.connected[0], **joystick);
            panel.choose_joystick(Some(joystick.clone()), cx);
        });
        look(cx);
    }

    fn click(name: &'static str, cx: &mut VisualTestContext) {
        let place = cx.debug_bounds(name).expect(name).center();
        cx.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn a_gamepad_moves_the_radio(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_trims();
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(size(px(1400.), px(2000.)));
        let joysticks = MadeUp::default();
        let gamepad = joystick(JoystickKind::Gamepad);
        choose(&panel, &joysticks, &gamepad, cx);
        switch_on(&panel, cx);
        // Its sticks rest in the middle, the throttle as well.
        wait_until("the middle", &panel, cx, |panel| {
            panel.controls.analog(Analog::LeftStickUp) == 0
        });
        joysticks.axis(0, 512);
        joysticks.axis(1, -1024);
        wait_until("the left stick", &panel, cx, |panel| {
            panel.live.channels.get(..2) == Some(&[512, 1024])
        });
        joysticks.button(12, true);
        wait_until("the hat", &panel, cx, |panel| {
            panel.is_pressed(Press::Trim(TrimButton { trim: 2, up: true }))
        });
        joysticks.button(12, false);

        panel.update(cx, |panel, cx| {
            let mut set = |button, control| {
                panel.assign_button(Button::Number(button), Some(control), cx);
            };
            set(1, ButtonControl::Button(1));
            set(2, ButtonControl::Step(Switch(0)));
            set(3, ButtonControl::Hold(Switch(1)));
        });
        look(cx);
        for (index, after) in [
            (1, Position::Middle),
            (1, Position::Down),
            (1, Position::Up),
        ] {
            joysticks.button(index, true);
            look(cx);
            joysticks.button(index, false);
            look(cx);
            let position = |panel: &SimulatorPanel| panel.switch_position(SwitchLetter::A);
            assert_eq!(panel.read_with(cx, |panel, _| position(panel)), after);
        }
        joysticks.button(2, true);
        look(cx);
        let held = |panel: &SimulatorPanel| panel.switch_position(SwitchLetter::B);
        assert_eq!(panel.read_with(cx, |panel, _| held(panel)), Position::Down);

        // It lets go when it is unplugged, and goes on afterwards.
        joysticks.button(0, true);
        look(cx);
        let sw2 = Press::Button(1);
        assert!(panel.read_with(cx, |panel, _| panel.is_pressed(sw2)));
        joysticks.unplug();
        look(cx);
        panel.read_with(cx, |panel, _| {
            assert!(!panel.is_pressed(sw2));
            assert_eq!(held(panel), Position::Up);
            assert_eq!(panel.controls.analog(Analog::LeftStickAcross), 512);
        });
        assert!(cx.debug_bounds("joystick-note").is_some());
        joysticks.plug_in(&gamepad);
        look(cx);
        assert!(cx.debug_bounds("joystick-note").is_none());
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.controls.analog(Analog::LeftStickAcross), 0);
        });
    }

    #[gpui::test]
    async fn a_hidden_simulator_leaves_the_joysticks_alone(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(size(px(1400.), px(2000.)));
        let joysticks = MadeUp::default();
        let gamepad = joystick(JoystickKind::Gamepad);
        choose(&panel, &joysticks, &gamepad, cx);
        switch_on(&panel, cx);
        panel.update(cx, |panel, cx| {
            panel.assign_button(Button::Number(1), Some(ButtonControl::Button(1)), cx);
        });
        look(cx);
        joysticks.button(0, true);
        look(cx);
        let sw2 = Press::Button(1);
        assert!(panel.read_with(cx, |panel, _| panel.is_pressed(sw2)));
        // One is here, and one is what starts to look for them.
        assert_eq!(Rc::strong_count(&joysticks.0), 3);

        click("simulator", cx);
        assert_eq!(Rc::strong_count(&joysticks.0), 2);
        assert!(!panel.read_with(cx, |panel, _| panel.is_pressed(sw2)));
        look(cx);

        // It is still chosen when the simulator is shown again.
        click("simulator", cx);
        assert_eq!(Rc::strong_count(&joysticks.0), 3);
        joysticks.axis(0, 512);
        look(cx);
        let across = |panel: &SimulatorPanel| panel.controls.analog(Analog::LeftStickAcross);
        assert_eq!(panel.read_with(cx, |panel, _| across(panel)), 512);
    }

    #[gpui::test]
    async fn a_simulator_with_its_own_window_keeps_the_joystick(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        choose(&panel, &joysticks, &joystick(JoystickKind::Gamepad), cx);
        switch_on(&panel, cx);
        panel.update(cx, |panel, cx| {
            panel.assign_button(Button::Number(1), Some(ButtonControl::Button(1)), cx);
        });
        look(cx);
        panel.update(cx, |_, cx| cx.emit(PanelEvent::PopOut));
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 2);
        joysticks.button(0, true);
        look(cx);
        main.update(cx, |_, cx| cx.notify());
        look(cx);
        assert_eq!(Rc::strong_count(&joysticks.0), 3);
        assert!(panel.read_with(cx, |panel, _| panel.is_pressed(Press::Button(1))));
    }

    #[gpui::test]
    async fn holds_a_switch_that_springs_back(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        let gamepad = joystick(JoystickKind::Gamepad);
        choose(&panel, &joysticks, &gamepad, cx);
        let radio = radio_of(&panel, cx);
        let position = |cx: &mut VisualTestContext| {
            sleep(Duration::from_millis(110));
            look(cx);
            panel.read_with(cx, |panel, _| panel.switch_position(SwitchLetter::E))
        };
        let wait = |cx: &mut VisualTestContext| {
            radio.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            position(cx)
        };
        // With a button, and with an axis.
        panel.update(cx, |panel, cx| {
            assert!(panel.hardware.springs_back(SwitchLetter::E));
            let se = panel.numbered(SwitchLetter::E).unwrap();
            panel.assign_button(Button::Number(1), Some(ButtonControl::Hold(se)), cx);
            let usage = AxisUse {
                control: Some(AxisControl::Switch(se)),
                ..AxisUse::default()
            };
            panel.assign_axis(gamepad.axes[4], usage, cx);
        });
        look(cx);
        joysticks.button(0, true);
        assert_eq!(position(cx), Position::Down);
        assert_eq!(wait(cx), Position::Down);
        joysticks.button(0, false);
        assert_eq!(position(cx), Position::Up);
        joysticks.axis(4, 1000);
        assert_eq!(position(cx), Position::Down);
        assert_eq!(wait(cx), Position::Down);
        // Many axes go back to their middle.
        joysticks.axis(4, 0);
        assert_eq!(position(cx), Position::Up);

        // Something else can have held it when the axis moved it down.
        let hold = |held, cx: &mut VisualTestContext| {
            panel.update(cx, |panel, cx| panel.set_held(SwitchLetter::E, held, cx));
        };
        hold(true, cx);
        joysticks.axis(4, 1000);
        assert_eq!(position(cx), Position::Down);
        hold(false, cx);
        assert_eq!(position(cx), Position::Down);
        joysticks.axis(4, 0);
        assert_eq!(position(cx), Position::Up);
        panel.update(cx, |panel, cx| {
            panel.press_switch(SwitchLetter::E, Position::Down, Holder::Mouse, cx);
        });
        joysticks.axis(4, 1000);
        look(cx);
        panel.update(cx, |panel, cx| {
            panel.release_switch(SwitchLetter::E, Holder::Mouse, cx);
        });
        assert_eq!(position(cx), Position::Down);

        // It lets go of it when it is unplugged, and when the mouse takes over.
        joysticks.unplug();
        assert_eq!(position(cx), Position::Up);
        joysticks.plug_in(&gamepad);
        joysticks.button(0, true);
        assert_eq!(position(cx), Position::Down);
        panel.update(cx, |panel, cx| panel.choose_joystick(None, cx));
        assert_eq!(position(cx), Position::Up);
    }

    #[gpui::test]
    async fn the_mouse_starts_with_sticks_that_nobody_holds(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        let gamepad = joystick(JoystickKind::Gamepad);
        choose(&panel, &joysticks, &gamepad, cx);
        let across = |panel: &SimulatorPanel| panel.controls.analog(Analog::LeftStickAcross);
        for (is_held, after) in [(false, 0), (true, 700)] {
            joysticks.axis(0, 700);
            look(cx);
            panel.update(cx, |panel, cx| {
                panel.set_hold_sticks(is_held, cx);
                assert_eq!(across(panel), 700);
                panel.choose_joystick(None, cx);
                assert_eq!(across(panel), after);
                panel.choose_joystick(Some(gamepad.clone()), cx);
            });
            // It follows at once, and not only after it looked for others.
            cx.executor().advance_clock(FOLLOW);
            cx.run_until_parked();
            assert_eq!(panel.read_with(cx, |panel, _| across(panel)), 700);
        }
    }

    #[gpui::test]
    async fn the_mouse_gives_a_stick_back_to_the_joystick(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        choose(&panel, &joysticks, &joystick(JoystickKind::Gamepad), cx);
        joysticks.axis(1, 300);
        look(cx);
        let throttle = |panel: &SimulatorPanel| panel.controls.analog(Analog::LeftStickUp);
        assert_eq!(panel.read_with(cx, |panel, _| throttle(panel)), -300);
        let stick = crate::simulator_panel::Drag::LeftStick;
        panel.update(cx, |panel, cx| {
            panel.drag_to(stick, 1., 0., cx);
            assert_eq!(throttle(panel), 1024);
            panel.end_drag(cx);
            assert_eq!(throttle(panel), -300);
        });

        // The joystick moves nothing that the mouse has.
        panel.update(cx, |panel, cx| panel.drag_to(stick, 1., 0., cx));
        joysticks.axis(1, 500);
        look(cx);
        assert_eq!(panel.read_with(cx, |panel, _| throttle(panel)), 1024);
        // What the mouse left somewhere stays there while the joystick only trembles.
        panel.update(cx, |panel, cx| {
            panel.set_hold_sticks(true, cx);
            panel.end_drag(cx);
        });
        joysticks.axis(1, 480);
        look(cx);
        assert_eq!(panel.read_with(cx, |panel, _| throttle(panel)), 1024);
        joysticks.axis(1, 440);
        look(cx);
        assert_eq!(panel.read_with(cx, |panel, _| throttle(panel)), -440);
        joysticks.axis(1, 430);
        look(cx);
        assert_eq!(panel.read_with(cx, |panel, _| throttle(panel)), -430);

        // With another model, everything starts where the joystick is.
        panel.update(cx, |panel, cx| {
            panel.drag_to(stick, 1., 0., cx);
            panel.end_drag(cx);
            assert_eq!(throttle(panel), 1024);
        });
        let radio = radio_of(&panel, cx);
        panel.update(cx, |panel, cx| {
            panel.show_model(None, None, &radio, cx);
            assert_eq!(throttle(panel), -1024);
        });
        look(cx);
        assert_eq!(panel.read_with(cx, |panel, _| throttle(panel)), -430);
    }

    #[gpui::test]
    async fn a_stick_that_no_axis_moves_goes_back(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        let gamepad = joystick(JoystickKind::Gamepad);
        choose(&panel, &joysticks, &gamepad, cx);
        joysticks.axis(0, 700);
        look(cx);
        let across = |panel: &SimulatorPanel| panel.controls.analog(Analog::LeftStickAcross);
        assert_eq!(panel.read_with(cx, |panel, _| across(panel)), 700);
        panel.update(cx, |panel, cx| {
            panel.assign_axis(gamepad.axes[0], AxisUse::default(), cx);
            assert_eq!(across(panel), 0);
            panel.reset_assignments(cx);
        });
        look(cx);
        assert_eq!(panel.read_with(cx, |panel, _| across(panel)), 700);
    }

    #[gpui::test]
    async fn says_why_a_joystick_does_nothing(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(size(px(1000.), px(2400.)));
        let joysticks = MadeUp::default();
        joysticks.1.borrow_mut().push(Refused {
            name: "Another radio".into(),
            reason: "hid_open_path: failed: (0xE00002E2) (iokit/common) not permitted".into(),
        });
        // Buttons alone need no questions.
        let buttons = Arc::new(Joystick {
            axes: Vec::new(),
            ..Joystick::clone(&joystick(JoystickKind::Other))
        });
        choose(&panel, &joysticks, &buttons, cx);
        let frame = cx.debug_bounds("set-up").unwrap();
        let refused = cx.debug_bounds("refused-joystick").unwrap();
        assert!(refused.left() >= frame.left() && refused.right() <= frame.right());
        panel.read_with(cx, |panel, _| {
            let set_up = &panel.joystick.set_up;
            assert!(matches!(set_up, Some(SetUp::All { .. })));
        });
        assert!(cx.debug_bounds("joystick-note").is_none());
        click("close-set-up", cx);
        assert!(cx.debug_bounds("joystick-note").is_some());

        // The one that was chosen can't be read any more, which one note says.
        joysticks.unplug();
        let reason = "Access is denied.".into();
        let name = buttons.name.clone();
        *joysticks.1.borrow_mut() = vec![Refused { name, reason }];
        look(cx);
        assert!(cx.debug_bounds("refused-joystick").is_some());
        assert!(cx.debug_bounds("joystick-note").is_none());
        joysticks.1.borrow_mut().clear();
        look(cx);
        assert!(cx.debug_bounds("joystick-note").is_some());

        // One that says nothing yet, and that Linux hides something of.
        joysticks.unplug();
        joysticks.1.borrow_mut().clear();
        let hidden = Arc::new(Joystick {
            id: "0abc:0def:serial:number".into(),
            hidden_axes: 2,
            ..Joystick::clone(&joystick(JoystickKind::Other))
        });
        joysticks.plug_in(&hidden);
        joysticks.is_silent();
        look(cx);
        panel.update(cx, |panel, cx| {
            panel.choose_joystick(Some(hidden.clone()), cx)
        });
        look(cx);
        assert!(cx.debug_bounds("refused-joystick").is_none());
        // The question says it.
        assert!(cx.debug_bounds("skip-question").is_some());
        assert!(cx.debug_bounds("joystick-note").is_none());
        assert!(cx.debug_bounds("hidden-axes").is_some());
        click("cancel-set-up", cx);
        panel.update(cx, |panel, cx| panel.close_set_up(cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("joystick-note").is_some());
        joysticks.wake();
        look(cx);
        // It still has to be set up.
        assert!(cx.debug_bounds("joystick-note").is_some());
    }

    #[gpui::test]
    async fn is_only_drawn_again_when_it_moves(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        choose(&panel, &joysticks, &joystick(JoystickKind::Other), cx);
        let count = Rc::new(Cell::new(0));
        let _watch = cx.update(|_, cx| {
            let count = count.clone();
            cx.observe(&panel, move |_, _| count.set(count.get() + 1))
        });
        let drawn_after = |index, to, cx: &mut VisualTestContext| {
            joysticks.axis(index, to);
            look(cx);
            count.take() > 0
        };
        // The bars move while it asks for a stick, and in the list of everything.
        for step in 0..2 {
            assert!(drawn_after(4, 300 + step, cx));
            assert!(!drawn_after(4, 305, cx), "step {step}");
            assert!(!drawn_after(4, 298, cx));
            assert!(drawn_after(4, 320, cx));
            assert!(drawn_after(4, 0, cx));
            panel.update(cx, |panel, cx| {
                panel.cancel_set_up(cx);
                panel.show_set_up(cx);
            });
            look(cx);
            count.take();
        }
    }

    #[gpui::test]
    async fn a_joystick_that_was_set_up_for_another_radio(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        let gamepad = joystick(JoystickKind::Gamepad);
        let set = |axis: Option<AxisControl>, button| {
            let mut assignments = Assignments::default();
            let ends = Ends {
                lowest: -900,
                centre: 0,
                highest: 900,
            };
            let usage = AxisUse {
                control: axis,
                is_reversed: false,
                ends,
            };
            assignments.set_axis(gamepad.axes[0], usage);
            assignments.set_button(Button::Number(1), Some(button));
            assignments
        };
        // The second knob of a TX16S turns to six positions, and the third one is S2.
        let knob = |number| Some(AxisControl::Analog(Analog::Knob(number)));
        panel.update(cx, |panel, _| {
            let assignments = set(knob(2), ButtonControl::Button(1));
            panel.joystick.saved.set(&gamepad, "tx16s", assignments);
        });
        choose(&panel, &joysticks, &gamepad, cx);
        panel.update(cx, |panel, cx| {
            let usage = panel.joystick.assignments.axis(gamepad.axes[0]);
            assert_eq!(usage.control, knob(1));
            panel.joystick.saved.forget(&gamepad, "tx16s");
            panel.choose_joystick(None, cx);
        });
        joysticks.unplug();

        // The X7 ACCESS has no SE, so its fifth switch is SF.
        let wheel = Some(AxisControl::Analog(Analog::Steering));
        panel.update(cx, |panel, _| {
            let assignments = set(wheel, ButtonControl::Hold(Switch(4)));
            panel.joystick.saved.set(&gamepad, "x7access", assignments);
        });
        choose(&panel, &joysticks, &gamepad, cx);
        let left = Some(AxisControl::Analog(Analog::LeftStickAcross));
        panel.read_with(cx, |panel, _| {
            let input = &panel.joystick;
            let sf = panel.numbered(SwitchLetter::F).unwrap();
            assert_ne!(sf, Switch(4));
            let button = input.assignments.button(Button::Number(1));
            assert_eq!(button, Some(ButtonControl::Hold(sf)));
            // A car's wheel is no stick, so it does what such a joystick usually does.
            let usage = input.assignments.axis(gamepad.axes[0]);
            assert_eq!((usage.control, usage.ends.lowest), (left, -900));
            assert!(input.set_up.is_none() && !input.needs_set_up);
        });

        // Nobody can guess that of an unknown one.
        joysticks.unplug();
        let unknown = Arc::new(Joystick {
            id: "other".into(),
            ..Joystick::clone(&joystick(JoystickKind::Other))
        });
        joysticks.plug_in(&unknown);
        look(cx);
        panel.update(cx, |panel, cx| {
            let assignments = set(wheel, ButtonControl::Button(1));
            panel.joystick.saved.set(&unknown, "mt12", assignments);
            panel.choose_joystick(Some(unknown.clone()), cx);
            let input = &panel.joystick;
            assert!(matches!(input.set_up, Some(SetUp::Sticks { .. })));
            let button = input.assignments.button(Button::Number(1));
            assert_eq!(button, Some(ButtonControl::Button(1)));
        });
    }

    #[gpui::test]
    async fn asks_before_a_reset_that_leaves_nothing(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(size(px(1000.), px(2400.)));
        let joysticks = MadeUp::default();
        let unknown = joystick(JoystickKind::Other);
        choose(&panel, &joysticks, &unknown, cx);
        panel.update(cx, |panel, cx| {
            panel.cancel_set_up(cx);
            panel.show_set_up(cx);
        });
        look(cx);
        // There is nothing to forget yet.
        click("reset-joystick", cx);
        assert!(!cx.has_pending_prompt());
        let control = Some(AxisControl::Analog(Analog::LeftStickUp));
        let usage = AxisUse {
            control,
            ..AxisUse::default()
        };
        panel.update(cx, |panel, cx| {
            panel.assign_axis(unknown.axes[1], usage, cx)
        });
        cx.run_until_parked();
        // The question was about another type of radio.
        click("reset-joystick", cx);
        card.change_radio("board: t15", "board: tx16smk3");
        main_window::look_for_changes(&main, cx);
        look(cx);
        cx.simulate_prompt_answer("Reset");
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.hardware.radio.board, "tx16smk3");
            assert!(!panel.joystick.assignments.is_empty());
        });
        card.change_radio("board: tx16smk3", "board: t15");
        main_window::look_for_changes(&main, cx);
        panel.update(cx, |panel, cx| panel.show_set_up(cx));
        look(cx);
        for (answer, is_empty) in [("Cancel", false), ("Reset", true)] {
            click("reset-joystick", cx);
            cx.simulate_prompt_answer(answer);
            cx.run_until_parked();
            panel.read_with(cx, |panel, _| {
                assert_eq!(panel.joystick.assignments.is_empty(), is_empty, "{answer}");
            });
        }
    }

    #[gpui::test]
    async fn asks_what_an_unknown_joystick_does(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(size(px(1000.), px(2400.)));
        let joysticks = MadeUp::default();
        let unknown = joystick(JoystickKind::Other);
        choose(&panel, &joysticks, &unknown, cx);
        let question = |panel: &SimulatorPanel| match panel.joystick.set_up {
            Some(SetUp::Sticks { at, .. }) => at,
            Some(SetUp::Ends { .. }) => 4,
            Some(SetUp::All { .. }) => 5,
            None => 6,
        };
        // It listens once nothing has moved for a moment.
        let rest = |cx: &mut VisualTestContext| {
            for _ in 0..4 {
                sleep(Duration::from_millis(110));
                look(cx);
            }
        };
        let answer = |index: usize, to: i16, next: usize, cx: &mut VisualTestContext| {
            rest(cx);
            joysticks.axis(index, to);
            look(cx);
            assert_eq!(panel.read_with(cx, |panel, _| question(panel)), next);
            joysticks.axis(index, 0);
            look(cx);
        };
        assert_eq!(panel.read_with(cx, |panel, _| question(panel)), 0);
        answer(3, 900, 1, cx);
        answer(1, -900, 2, cx);
        click("skip-question", cx);
        answer(0, 900, 4, cx);
        // Letting go of the last stick isn't an end.
        rest(cx);
        for to in [-808, 808, 0] {
            joysticks.axis(3, to);
            look(cx);
        }
        click("take-ends", cx);
        let check = |assignments: &Assignments| {
            let stick = |input| {
                let axis = assignments.axis_for(AxisControl::Analog(input))?;
                Some((axis.kind, assignments.axis(axis).is_reversed))
            };
            assert_eq!(
                [
                    Analog::LeftStickAcross,
                    Analog::LeftStickUp,
                    Analog::RightStickUp,
                    Analog::RightStickAcross,
                ]
                .map(stick),
                [
                    Some((AxisKind::RotationY, false)),
                    Some((AxisKind::Y, true)),
                    None,
                    Some((AxisKind::X, false)),
                ]
            );
            let ends = assignments.axis(unknown.axes[3]).ends;
            assert_eq!((ends.lowest, ends.centre, ends.highest), (-800, 0, 800));
            assert_eq!(assignments.axis(unknown.axes[0]).ends, Ends::default());
        };
        panel.update(cx, |panel, cx| {
            assert_eq!(question(panel), 5);
            check(&panel.joystick.assignments);
            // Questions that are cancelled change nothing.
            panel.ask_for_sticks(cx);
            panel.skip_question(cx);
            panel.cancel_set_up(cx);
            check(&panel.joystick.assignments);
            check(&{
                let saved = SavedAssignments::load(&panel.joystick.file);
                saved.get(&unknown, "t15", &panel.controls, 6).unwrap()
            });
        });
        cx.run_until_parked();

        // All of it has room, and only the buttons that were pressed are there.
        joysticks.button(11, true);
        look(cx);
        assert!(cx.debug_bounds("button-0").is_none());
        for width in [1000., 1400.] {
            cx.simulate_resize(size(px(width), px(2400.)));
            cx.run_until_parked();
            let frame = cx.debug_bounds("set-up").unwrap();
            for name in [
                "axis-0",
                "axis-4",
                "button-11",
                "ask-for-sticks",
                "close-set-up",
            ] {
                let place = cx.debug_bounds(name).expect(name);
                assert!(frame.contains(&place.origin), "{name}");
                assert!(frame.contains(&place.bottom_right()), "{name}");
            }
            let [menu, reverse] =
                ["axis-0", "reverse-0"].map(|name| cx.debug_bounds(name).unwrap());
            assert!(menu.right() < reverse.left() && reverse.right() <= frame.right());
            let [chosen, open] =
                ["control-with", "set-up-joystick"].map(|name| cx.debug_bounds(name).unwrap());
            assert!(
                chosen.right() < open.left() && open.right() <= frame.right(),
                "{chosen:?} {open:?} {frame:?}"
            );
        }
        click("reverse-3", cx);
        panel.read_with(cx, |panel, _| {
            assert!(panel.joystick.assignments.axis(unknown.axes[3]).is_reversed);
        });
        click("close-set-up", cx);
        assert!(cx.debug_bounds("set-up").is_none());
    }

    #[gpui::test]
    async fn a_connected_radio_sends_its_channels(cx: &mut TestAppContext) {
        for order in ["", "\ntemplateSetup: 0"] {
            let card = TestCard::new();
            card.change_radio("stickMode: 1", &format!("stickMode: 1{order}"));
            let (_main, panel, cx) = open(&card, true, cx);
            let kinds = [
                AxisKind::X,
                AxisKind::Y,
                AxisKind::Z,
                AxisKind::RotationX,
                AxisKind::RotationY,
                AxisKind::RotationZ,
                AxisKind::Slider,
                AxisKind::Dial,
            ];
            let radio = Arc::new(Joystick {
                axes: kinds.map(|kind| Axis { kind, copy: 0 }).to_vec(),
                buttons: (1..=24).map(Button::Number).collect(),
                ..Joystick::clone(&joystick(JoystickKind::Radio))
            });
            let joysticks = MadeUp::default();
            choose(&panel, &joysticks, &radio, cx);
            assert!(panel.read_with(cx, |panel, _| panel.joystick.set_up.is_none()));
            use Analog::{LeftStickAcross, LeftStickUp, RightStickAcross, RightStickUp};
            let sent = |cx: &mut VisualTestContext| {
                panel.read_with(cx, |panel, _| {
                    let axes = radio.axes[..4].iter();
                    let control = |axis: &Axis| match panel.joystick.assignments.axis(*axis).control
                    {
                        Some(AxisControl::Analog(stick)) => stick,
                        other => panic!("{other:?}"),
                    };
                    axes.map(control).collect::<Vec<_>>()
                })
            };
            let set = |field: &str, choice: &str, cx: &mut VisualTestContext| {
                let value = RadioValue::Choice(choice.into());
                radio_of(&panel, cx).update(cx, |radio, cx| {
                    radio.set(&[field.into()], &value).unwrap();
                    cx.notify();
                });
                look(cx);
            };
            // The rudder first, then the elevator, the throttle and the aileron. The
            // throttle is on the left in mode 2, and on the right in mode 1.
            let mode_2 = [LeftStickAcross, RightStickUp, LeftStickUp, RightStickAcross];
            let mode_1 = [LeftStickAcross, LeftStickUp, RightStickUp, RightStickAcross];
            assert_eq!(sent(cx), mode_2);
            // It follows the radio's settings, also after a reset.
            let reverse = |panel: &mut SimulatorPanel, cx: &mut Context<SimulatorPanel>| {
                let now = panel.joystick.assignments.axis(radio.axes[0]);
                let is_reversed = true;
                panel.assign_axis(radio.axes[0], AxisUse { is_reversed, ..now }, cx);
            };
            panel.update(cx, |panel, cx| {
                reverse(panel, cx);
                panel.reset_assignments(cx);
                assert!(!panel.joystick.assignments.axis(radio.axes[0]).is_reversed);
            });
            set("stickMode", "0", cx);
            assert_eq!(sent(cx), mode_1);
            set("stickMode", "1", cx);
            if order.is_empty() {
                continue;
            }
            // The throttle first, then the aileron, the elevator and the rudder.
            set("templateSetup", "17", cx);
            let throttle_first = [LeftStickUp, RightStickAcross, RightStickUp, LeftStickAcross];
            assert_eq!(sent(cx), throttle_first);

            // What the person set up stays as it is.
            panel.update(cx, reverse);
            set("stickMode", "0", cx);
            assert_eq!(sent(cx), throttle_first);
        }
    }

    #[gpui::test]
    async fn a_question_that_is_left_open_changes_nothing(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        let gamepad = joystick(JoystickKind::Gamepad);
        choose(&panel, &joysticks, &gamepad, cx);
        let before = panel.read_with(cx, |panel, _| panel.joystick.assignments.clone());
        for is_unplugged in [false, true] {
            panel.update(cx, |panel, cx| panel.ask_for_sticks(cx));
            for _ in 0..5 {
                sleep(Duration::from_millis(110));
                look(cx);
            }
            // An axis that did something else.
            joysticks.axis(4, 900);
            look(cx);
            panel.read_with(cx, |panel, _| {
                let set_up = &panel.joystick.set_up;
                assert!(matches!(set_up, Some(SetUp::Sticks { at: 1, .. })));
                assert_ne!(panel.joystick.assignments, before);
            });
            if is_unplugged {
                joysticks.unplug();
                look(cx);
            } else {
                panel.update(cx, |panel, cx| panel.cancel_set_up(cx));
            }
            if !is_unplugged {
                joysticks.axis(4, 0);
            }
            panel.read_with(cx, |panel, _| {
                assert_eq!(panel.joystick.assignments, before);
                assert!(!panel.joystick.is_asking());
            });
            look(cx);
        }
    }

    #[gpui::test]
    async fn a_stick_that_is_still_held_has_the_right_middle(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let joysticks = MadeUp::default();
        let unknown = joystick(JoystickKind::Other);
        choose(&panel, &joysticks, &unknown, cx);
        for index in 0..4 {
            for _ in 0..5 {
                sleep(Duration::from_millis(110));
                look(cx);
            }
            // The last one stays where it is.
            joysticks.axis(index, 1000);
            look(cx);
            if index < 3 {
                joysticks.axis(index, 0);
                look(cx);
            }
        }
        for to in [-1000, 1000, 10] {
            joysticks.axis(3, to);
            look(cx);
        }
        panel.update(cx, |panel, cx| {
            panel.take_ends(cx);
            let ends = panel.joystick.assignments.axis(unknown.axes[3]).ends;
            assert_eq!((ends.lowest, ends.centre, ends.highest), (-992, 10, 992));
        });
    }
}
