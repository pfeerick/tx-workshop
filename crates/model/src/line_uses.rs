// SPDX-License-Identifier: GPL-3.0-or-later

//! What the lines of a model use by a number, such as a curve or a logical
//! switch, and whether that is something else in another model or on another
//! radio.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::amount::Amount;
use crate::curve::Curve;
use crate::custom_curve::CustomCurve;
use crate::global_variable::{GlobalValue, GlobalVariable};
use crate::helicopter::Swashplate;
use crate::input::{INPUT_LINES, InputLine, InputTrim};
use crate::item::ListKind;
use crate::logical_switch::{Condition, LogicalSwitch, number_range};
use crate::mix::{MIXES, Mix};
use crate::model::Model;
use crate::names::{Reading, Source, SourceKind, SourceNames, Support, Switch, SwitchKind};
use crate::page::{Page, PageChoice};
use crate::part::Part;
use crate::radios::{Hardware, RadioType, SwitchType};
use crate::special_function::{Action, Adjustment, ResetTarget, SpecialFunction, TrainerControl};
use crate::telemetry::{Calculation, Sensor, SensorKind, SensorSource};
use crate::telemetry_screen::{TELEMETRY_SCREENS, TelemetryScreen};
use crate::text::Meaning;
use crate::timer::TimerMode;
use crate::trainer::TrainerMode;

/// Something that a line can use. The numbers are as in the radio's names, so
/// I01 has 1 and FM0 has 0.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Thing {
    Input(u8),
    Channel(u8),
    Curve(u8),
    FlightMode(u8),
    Variable(u8),
    LogicalSwitch(u8),
    Sensor(u8),
    Timer(u8),
    Script(u8),
    Button(u8),
    ButtonGroup,
    Trainer,
    SwashMix,
    Screen(u8),
    /// A control of the radio, or a name that this library doesn't know.
    Control(SourceKind),
    /// The same as a condition.
    ControlPosition(SwitchKind),
}

/// Everything that one or more lines use, each once.
#[derive(Default)]
pub(crate) struct Uses(pub Vec<Thing>);

impl Uses {
    fn add(&mut self, thing: Thing) {
        if !self.0.contains(&thing) {
            self.0.push(thing);
        }
    }

    fn source(&mut self, source: &Source) {
        let thing = match &source.kind {
            SourceKind::Input(number) => Thing::Input(number + 1),
            SourceKind::Channel(number) => Thing::Channel(number + 1),
            SourceKind::GlobalVariable(number) => Thing::Variable(number + 1),
            SourceKind::LogicalSwitch(number) => Thing::LogicalSwitch(*number),
            SourceKind::Telemetry { sensor, .. } => Thing::Sensor(sensor + 1),
            SourceKind::Timer(number) => Thing::Timer(*number),
            SourceKind::ScriptOutput { script, .. } => Thing::Script(script + 1),
            SourceKind::Button(number) => Thing::Button(*number),
            SourceKind::ButtonGroup => Thing::ButtonGroup,
            SourceKind::Trainer(_) => Thing::Trainer,
            SourceKind::Cyclic(_) => Thing::SwashMix,
            SourceKind::None
            | SourceKind::Min
            | SourceKind::Max
            | SourceKind::Battery
            | SourceKind::Clock => return,
            SourceKind::Stick(_)
            | SourceKind::Knob(_)
            | SourceKind::Switch(_)
            | SourceKind::FlexSwitch(_)
            | SourceKind::Trim(_)
            | SourceKind::Unknown(_) => Thing::Control(source.kind.clone()),
        };
        self.add(thing);
    }

    fn switch(&mut self, switch: &Switch) {
        let thing = match &switch.kind {
            SwitchKind::Logical(number) => Thing::LogicalSwitch(*number),
            SwitchKind::FlightMode(number) => Thing::FlightMode(*number),
            SwitchKind::Sensor(number) => Thing::Sensor(*number),
            SwitchKind::Button { number, .. } => Thing::Button(*number),
            SwitchKind::Trainer => Thing::Trainer,
            SwitchKind::None
            | SwitchKind::On
            | SwitchKind::Once
            | SwitchKind::Telemetry
            | SwitchKind::Activity => return,
            SwitchKind::Position(..)
            | SwitchKind::FlexPosition { .. }
            | SwitchKind::KnobPosition { .. }
            | SwitchKind::Trim(_)
            | SwitchKind::Unknown(_) => Thing::ControlPosition(switch.kind.clone()),
        };
        self.add(thing);
    }

    fn amount(&mut self, amount: &Amount) {
        if let Amount::Source(source) = amount {
            self.source(source);
        }
    }

    fn custom_curve(&mut self, number: i32) {
        if let Ok(number @ 1..) = u8::try_from(number.unsigned_abs()) {
            self.add(Thing::Curve(number));
        }
    }

    fn curve(&mut self, curve: &Curve) {
        if let Curve::Custom(number) = curve {
            self.custom_curve(*number);
        }
        if let Some(amount) = curve.amount() {
            self.amount(amount);
        }
    }

    /// The flight modes that a line works in, or those that it doesn't work in
    /// if that is shorter.
    fn flight_modes(&mut self, modes: &[bool]) {
        let on = modes.iter().filter(|on| **on).count();
        let shorter = on <= modes.len() - on;
        for (number, _) in (0..).zip(modes).filter(|(_, on)| **on == shorter) {
            self.add(Thing::FlightMode(number));
        }
    }

    pub fn mix(&mut self, mix: &Mix) {
        self.source(&mix.source);
        self.amount(&mix.weight);
        self.amount(&mix.offset);
        self.curve(&mix.curve);
        self.switch(&mix.switch);
        self.flight_modes(&mix.flight_modes);
    }

    pub fn input_line(&mut self, line: &InputLine) {
        self.source(&line.source);
        self.amount(&line.weight);
        self.amount(&line.offset);
        self.curve(&line.curve);
        self.switch(&line.switch);
        self.flight_modes(&line.flight_modes);
        if let InputTrim::Trim(number) = line.trim {
            self.add(Thing::Control(SourceKind::Trim(number)));
        }
    }

    pub fn logical_switch(&mut self, switch: &LogicalSwitch) {
        let sources = switch.condition.sources();
        sources.iter().for_each(|source| self.source(source));
        let switches = switch.condition.switches();
        switches.iter().for_each(|switch| self.switch(switch));
        self.switch(&switch.and_switch);
    }

    pub fn special_function(&mut self, function: &SpecialFunction) {
        self.switch(&function.switch);
        let mut action = function.action.clone();
        if let Some(source) = action.source_mut() {
            self.source(source);
        }
        match action {
            Action::OverrideChannel { channel, .. } => {
                self.add(Thing::Channel(channel.saturating_add(1)));
            }
            Action::Trainer(control) => {
                if let TrainerControl::Stick(stick) = control {
                    self.add(Thing::Control(SourceKind::Stick(stick)));
                }
                self.add(Thing::Trainer);
            }
            Action::Reset(ResetTarget::Timer(timer)) | Action::SetTimer { timer, .. } => {
                self.add(Thing::Timer(timer));
            }
            Action::Reset(ResetTarget::Sensor(sensor)) => {
                self.add(Thing::Sensor(sensor.saturating_add(1)));
            }
            Action::AdjustVariable {
                variable,
                adjustment,
            } => {
                self.add(Thing::Variable(variable.saturating_add(1)));
                if let Adjustment::Variable { number, .. } = adjustment {
                    self.add(Thing::Variable(number + 1));
                }
            }
            Action::ShowScreen { screen, .. } => self.add(Thing::Screen(screen)),
            Action::PressButton { button, .. } => self.add(Thing::Button(button)),
            _ => {}
        }
    }

    pub fn sensor(&mut self, sensor: &Sensor) {
        let SensorKind::Calculated(calculation) = &sensor.kind else {
            return;
        };
        if let Calculation::Combine { sources, .. } = calculation {
            for source in sources {
                if let SensorSource::Variable { number, .. } = source {
                    self.add(Thing::Variable(*number));
                }
            }
        }
        let sensors = calculation.sensors().into_iter();
        sensors.for_each(|number| self.add(Thing::Sensor(number)));
    }
}

/// Everything that the model uses, with the parts that use it. This doesn't look
/// at the numbers that mixer scripts get.
pub(crate) fn used_in(model: &Model) -> HashMap<Thing, Vec<Part>> {
    let mut all: HashMap<Thing, Vec<Part>> = HashMap::new();
    for part in Part::ALL {
        let mut uses = Uses::default();
        match part {
            Part::Mixes => model.mixes().iter().for_each(|mix| uses.mix(mix)),
            Part::Inputs => (model.input_lines().iter()).for_each(|line| uses.input_line(line)),
            Part::LogicalSwitches => {
                (model.logical_switches().iter()).for_each(|switch| uses.logical_switch(switch));
            }
            Part::SpecialFunctions => {
                let functions = model.special_functions();
                (functions.iter()).for_each(|function| uses.special_function(function));
            }
            _ => {
                let (sources, switches) = model.names_in(part);
                sources.iter().for_each(|source| uses.source(source));
                switches.iter().for_each(|switch| uses.switch(switch));
            }
        }
        if part == Part::Outputs {
            (model.outputs().iter()).for_each(|output| uses.custom_curve(output.curve));
        }
        if part == Part::Telemetry {
            model
                .sensors()
                .iter()
                .for_each(|sensor| uses.sensor(sensor));
            if let Some(sensor) = model.telemetry().climb_tones.sensor {
                uses.add(Thing::Sensor(sensor));
            }
        }
        for thing in uses.0 {
            all.entry(thing).or_default().push(part);
        }
    }
    all
}

/// What a note about pasted lines says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoteKind {
    /// Something that the lines use isn't set up here, and was where they came
    /// from.
    NotSetUp,
    /// It is set up here, and wasn't where they came from.
    NowSetUp,
    /// It has another name here, so it is probably something else.
    OtherName,
    /// It is set up in another way here.
    SetUpDifferently,
    /// The part of the model that has it can't be read, here or where the lines
    /// came from.
    Unclear,
    /// This type of radio doesn't have it.
    NotOnRadio,
    /// This type of radio has it, but it isn't there with this radio's settings.
    TurnedOff,
    /// It is something else on this type of radio, such as another knob.
    OtherControl,
    /// This radio doesn't have the special function.
    NotOffered,
    /// A number is outside what this model allows, and wasn't where the lines
    /// came from.
    OutsideLimits,
    /// The lines are global functions now, so they use what whichever model is
    /// selected has there.
    OfAnyModel,
    /// The channel or input already had other lines, which can be about
    /// something else.
    JoinsOthers,
    /// Other settings here already used the number of a pasted line, so they use
    /// the pasted one now.
    AlreadyUsed,
    /// The radio stops at a pasted mix without a source that it can use, so
    /// others that worked before do nothing now.
    StopsMixes,
    /// Another sensor here gets the same value from the receiver.
    SameSensor,
    /// The lines use each other, and still do with their new numbers. This is as
    /// it should be.
    FollowsCopy,
}

impl NoteKind {
    /// Whether to warn about it.
    pub fn is_warning(self) -> bool {
        self != NoteKind::FollowsCopy
    }
}

pub(crate) type Finding = (NoteKind, String);

/// A model on a radio.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub model: &'a Model,
    pub hardware: &'a Hardware,
}

impl Place<'_> {
    fn radio(&self) -> &'static RadioType {
        self.hardware.radio
    }

    /// Whether this type of radio has it.
    fn has(&self, thing: &Thing) -> bool {
        let radio = self.radio();
        match thing {
            Thing::Variable(number) => *number <= radio.global_variables,
            Thing::Sensor(number) => *number <= radio.sensors,
            Thing::Script(number) => *number <= radio.mixer_scripts(),
            Thing::Button(number) => *number <= radio.button_count(),
            Thing::ButtonGroup => radio.buttons > 0,
            Thing::SwashMix => radio.has_helicopter,
            Thing::Screen(number) => {
                radio.has_colour_screen || usize::from(*number) <= TELEMETRY_SCREENS
            }
            Thing::Control(source) => {
                Source::from(source.clone()).support(radio) == Support::Available
            }
            Thing::ControlPosition(switch) => {
                Switch::from(switch.clone()).support(radio) == Support::Available
            }
            _ => true,
        }
    }

    /// Whether a control is there with the radio's settings.
    fn is_on(&self, thing: &Thing) -> bool {
        match thing {
            Thing::Control(SourceKind::Knob(knob)) => {
                self.hardware.knobs().any(|(_, place)| place.knob == *knob)
            }
            Thing::Control(SourceKind::Switch(letter)) => {
                self.hardware.switch(*letter) != SwitchType::None
            }
            Thing::Control(SourceKind::FlexSwitch(number)) => {
                (self.hardware.flex_switches()).any(|(other, _)| other == *number)
            }
            Thing::ControlPosition(switch) => {
                let switch = Switch::from(switch.clone());
                self.hardware.switch_choices().contains(&switch)
            }
            _ => true,
        }
    }

    /// The button that is also this switch, if the model can set it up.
    fn button_of(&self, thing: &Thing) -> Option<Thing> {
        let (Thing::Control(SourceKind::Switch(letter))
        | Thing::ControlPosition(SwitchKind::Position(letter, _))) = thing
        else {
            return None;
        };
        let mut buttons = 1..=self.radio().button_count();
        let button = buttons.find(|button| self.radio().button_switch(*button) == Some(*letter));
        button.map(Thing::Button)
    }

    /// The radio's own name for it.
    fn label(&self, thing: &Thing) -> String {
        let names = SourceNames::own(self.radio());
        let source = |kind: SourceKind| names.own_label(&kind.into());
        match thing {
            Thing::Input(number) => source(SourceKind::Input(number - 1)),
            Thing::Channel(number) => source(SourceKind::Channel(number - 1)),
            Thing::Curve(number) => format!("CV{number}"),
            Thing::FlightMode(number) => format!("FM{number}"),
            Thing::Variable(number) => source(SourceKind::GlobalVariable(number - 1)),
            Thing::LogicalSwitch(number) => source(SourceKind::LogicalSwitch(*number)),
            Thing::Sensor(number) => source(SourceKind::Telemetry {
                sensor: number - 1,
                reading: Reading::Now,
            }),
            Thing::Timer(number) => source(SourceKind::Timer(*number)),
            Thing::Script(number) => format!("LUA{number}"),
            Thing::Button(number) => match self.radio().button_switch(*number) {
                Some(letter) => letter.to_string(),
                None => format!("SW{number}"),
            },
            Thing::ButtonGroup => source(SourceKind::ButtonGroup),
            Thing::Trainer => "The trainer".to_owned(),
            Thing::SwashMix => "The helicopter mix".to_owned(),
            Thing::Screen(number) => format!("Screen {number}"),
            Thing::Control(kind) => source(kind.clone()),
            Thing::ControlPosition(kind) => names.switch_label(&kind.clone().into()),
        }
    }

    fn curve(&self, number: u8) -> Option<CustomCurve> {
        let mut curves = self.model.custom_curves().into_iter();
        curves.find(|curve| curve.number == number)
    }

    fn logical_switch(&self, number: u8) -> Option<LogicalSwitch> {
        let mut switches = self.model.logical_switches().into_iter();
        switches.find(|switch| switch.number == number)
    }

    fn sensor(&self, number: u8) -> Option<Sensor> {
        let mut sensors = self.model.sensors().into_iter();
        sensors.find(|sensor| sensor.number == number)
    }

    fn variable(&self, number: u8) -> Option<GlobalVariable> {
        let mut variables = self.model.global_variables(self.radio()).into_iter();
        variables.find(|variable| variable.number + 1 == number)
    }

    /// What the lines of a channel or an input mean, apart from their writing.
    fn group(&self, kind: &'static ListKind, number: u8) -> Vec<Meaning> {
        let items = self.model.list(kind).items.iter();
        let own = items.filter(|item| item.group(kind) == Some(u32::from(number) - 1));
        own.map(|item| item.meaning()).collect()
    }

    /// The name that a person gave to it. Empty if it has none.
    fn name(&self, thing: &Thing) -> String {
        let model = self.model;
        let name = match thing {
            Thing::Input(number) => Some(model.input_name(u32::from(*number) - 1)),
            Thing::Channel(number) => (model.outputs().into_iter())
                .find(|output| output.channel + 1 == u32::from(*number))
                .map(|output| output.name),
            Thing::Curve(number) => self.curve(*number).map(|curve| curve.name),
            Thing::FlightMode(number) => (model.flight_modes().into_iter())
                .find(|mode| mode.number == *number)
                .map(|mode| mode.name),
            Thing::Variable(number) => self.variable(*number).map(|variable| variable.name),
            Thing::Sensor(number) => self.sensor(*number).map(|sensor| sensor.name),
            Thing::Timer(number) => (model.timers().into_iter())
                .find(|timer| timer.number == *number)
                .map(|timer| timer.name),
            Thing::Script(number) => (model.mixer_scripts(self.hardware).into_iter())
                .find(|script| script.number + 1 == *number)
                .map(|script| script.name),
            Thing::Button(number) => (model.buttons(self.radio()).into_iter())
                .find(|button| button.number == *number)
                .map(|button| button.name),
            _ => None,
        };
        name.unwrap_or_default().trim().to_owned()
    }

    /// Whether anyone has done something with it.
    fn is_set_up(&self, thing: &Thing) -> bool {
        let model = self.model;
        match thing {
            Thing::Input(number) => model.inputs_in_use().contains(&(number - 1)),
            Thing::Channel(number) => {
                !self.group(&MIXES, *number).is_empty() || !self.name(thing).is_empty()
            }
            Thing::Curve(number) => self.curve(*number).is_some_and(|curve| curve.is_used()),
            Thing::FlightMode(number) => {
                let mut modes = model.flight_modes().into_iter();
                *number == 0 || modes.any(|mode| mode.number == *number && !mode.switch.is_none())
            }
            Thing::Variable(number) => self.variable(*number).is_some_and(|variable| {
                let is_usual = |value| matches!(value, GlobalValue::Own(0) | GlobalValue::Of(0));
                !variable.name.trim().is_empty() || !variable.values.into_iter().all(is_usual)
            }),
            Thing::LogicalSwitch(number) => {
                (self.logical_switch(*number)).is_some_and(|switch| switch.is_used())
            }
            Thing::Sensor(number) => self.sensor(*number).is_some(),
            Thing::Timer(number) => (model.timers().iter()).any(|timer| {
                let is_off = timer.mode == Some(TimerMode::Off) && timer.start == 0;
                timer.number == *number && !(is_off && timer.name.trim().is_empty())
            }),
            Thing::Script(number) => (model.mixer_scripts(self.hardware).iter())
                .any(|script| script.number + 1 == *number && !script.file.is_empty()),
            Thing::Trainer => !matches!(
                model.trainer().mode,
                None | Some(
                    TrainerMode::Off
                        | TrainerMode::StudentByCable
                        | TrainerMode::StudentByBluetooth
                )
            ),
            Thing::SwashMix => {
                !matches!(model.helicopter().swashplate, None | Some(Swashplate::Off))
                    && model.page(Page::Helicopter) != PageChoice::Hide
            }
            Thing::Screen(number) if self.radio().has_colour_screen => {
                (1..=model.screens()).contains(number)
            }
            Thing::Screen(number) => {
                let screens = model.telemetry_screens(self.radio());
                let screen = number
                    .checked_sub(1)
                    .and_then(|at| screens.get(usize::from(at)));
                screen.is_some_and(|screen| *screen != TelemetryScreen::None)
            }
            Thing::Button(_)
            | Thing::ButtonGroup
            | Thing::Control(_)
            | Thing::ControlPosition(_) => true,
        }
    }

    /// Whether it does the same as in another model, as far as that shows in its
    /// own settings, whatever its name is.
    fn is_same(&self, thing: &Thing, other: &Place) -> bool {
        match thing {
            Thing::Input(number) => {
                self.group(&INPUT_LINES, *number) == other.group(&INPUT_LINES, *number)
            }
            Thing::Channel(number) => self.group(&MIXES, *number) == other.group(&MIXES, *number),
            Thing::Curve(number) => {
                let shape = |place: &Place| {
                    let curve = place.curve(*number)?;
                    Some((curve.heights, curve.positions, curve.smooth))
                };
                shape(self) == shape(other)
            }
            Thing::FlightMode(number) => {
                // Nothing selects FM0.
                let mode = |place: &Place| {
                    let mut modes = place.model.flight_modes().into_iter();
                    modes.find(|mode| mode.number == *number && *number != 0)
                };
                mode(self).map(|mode| mode.switch) == mode(other).map(|mode| mode.switch)
            }
            Thing::Variable(number) => {
                let unnamed = |place: &Place| {
                    let name = String::new();
                    let variable = place.variable(*number)?;
                    Some(GlobalVariable { name, ..variable })
                };
                unnamed(self) == unnamed(other)
            }
            Thing::LogicalSwitch(number) => {
                self.logical_switch(*number) == other.logical_switch(*number)
            }
            Thing::Sensor(number) => {
                let kind = |place: &Place| place.sensor(*number).map(|sensor| sensor.kind);
                kind(self) == kind(other)
            }
            Thing::Timer(number) => {
                let timer = |place: &Place| {
                    let mut timers = place.model.timers().into_iter();
                    let timer = timers.find(|timer| timer.number == *number);
                    timer.map(|timer| (timer.mode, timer.switch, timer.start))
                };
                timer(self) == timer(other)
            }
            Thing::Script(number) => {
                let file = |place: &Place| {
                    let mut scripts = place.model.mixer_scripts(place.hardware).into_iter();
                    let script = scripts.find(|script| script.number + 1 == *number);
                    script.map(|script| script.file)
                };
                file(self) == file(other)
            }
            Thing::Button(number) => {
                let button = |place: &Place| {
                    let mut buttons = place.model.buttons(place.radio()).into_iter();
                    let button = buttons.find(|button| button.number == *number);
                    button.map(|button| (button.kind, button.group))
                };
                button(self) == button(other)
            }
            Thing::ButtonGroup => {
                let first = |place: &Place| -> Vec<u8> {
                    let buttons = place.model.buttons(place.radio()).into_iter();
                    let first = buttons.filter(|button| button.group == Some(1));
                    first.map(|button| button.number).collect()
                };
                first(self) == first(other)
            }
            Thing::SwashMix => self.model.helicopter() == other.model.helicopter(),
            Thing::Trainer | Thing::Screen(_) | Thing::Control(_) | Thing::ControlPosition(_) => {
                true
            }
        }
    }

    /// The longest name that the radio keeps for it. Others have the same limit
    /// on every radio.
    fn name_bytes(&self, thing: &Thing) -> usize {
        let radio = self.radio();
        match thing {
            Thing::Input(_) => radio.input_name_bytes,
            Thing::Channel(_) => radio.channel_name_bytes,
            Thing::FlightMode(_) => radio.flight_mode_name_bytes,
            Thing::Timer(_) => radio.timer_name_bytes,
            _ => usize::MAX,
        }
    }

    /// What decides what its numbers mean.
    fn unit(&self, thing: &Thing) -> Option<String> {
        match thing {
            Thing::Sensor(number) => (self.sensor(*number))
                .map(|sensor| format!("{:?} {}", sensor.unit, sensor.precision)),
            Thing::Variable(number) => {
                (self.variable(*number)).map(|variable| variable.one_decimal.to_string())
            }
            _ => None,
        }
    }

    /// The parts of a model that say how it is set up.
    fn parts_of(thing: &Thing) -> &'static [Part] {
        match thing {
            Thing::Input(_) => &[Part::Inputs],
            Thing::Channel(_) => &[Part::Mixes, Part::Outputs],
            Thing::Curve(_) => &[Part::Curves],
            Thing::FlightMode(_) => &[Part::FlightModes],
            Thing::Variable(_) => &[Part::GlobalVariables, Part::FlightModes],
            Thing::LogicalSwitch(_) => &[Part::LogicalSwitches],
            Thing::Sensor(_) => &[Part::Telemetry],
            Thing::Timer(_) => &[Part::Timers],
            Thing::Script(_) => &[Part::Scripts],
            Thing::Button(_) | Thing::ButtonGroup => &[Part::Buttons],
            Thing::Trainer => &[Part::Transmitter],
            Thing::SwashMix => &[Part::Helicopter],
            Thing::Screen(_) => &[Part::MainScreens],
            Thing::Control(_) | Thing::ControlPosition(_) => &[],
        }
    }
}

/// Compares what lines use in the model that they came from with what that is in
/// the one that they are in now.
pub(crate) struct Comparison<'a> {
    pub there: Place<'a>,
    pub here: Place<'a>,
}

impl Comparison<'_> {
    /// What is different about these things, and about those that the logical
    /// switches among them use.
    pub fn things(&self, uses: Uses) -> Vec<Finding> {
        let mut findings = Vec::new();
        let mut seen: HashSet<Thing> = uses.0.iter().cloned().collect();
        let mut left: VecDeque<_> = uses.0.into_iter().map(|thing| (thing, None)).collect();
        while let Some((thing, through)) = left.pop_front() {
            let found = self.thing(&thing, through.as_deref());
            let is_same = found.is_none();
            findings.extend(found);
            let Thing::LogicalSwitch(number) = thing else {
                continue;
            };
            if !is_same || !self.compares_models() {
                continue;
            }
            // It looks the same, but what it uses may not be.
            if let Some(switch) = self.here.logical_switch(number) {
                let mut uses = Uses::default();
                uses.logical_switch(&switch);
                let through = Some(self.here.label(&Thing::LogicalSwitch(number)));
                let new = (uses.0.into_iter()).filter(|thing| seen.insert(thing.clone()));
                left.extend(new.map(|thing| (thing, through.clone())));
            }
        }
        findings
    }

    /// Whether both are models, and not the same one.
    fn compares_models(&self) -> bool {
        let (there, here) = (self.there.model, self.here.model);
        !here.is_copy_of(there) && !here.is_global && !there.is_global
    }

    /// `through` is what the line itself uses, if that uses this in turn.
    fn thing(&self, thing: &Thing, through: Option<&str>) -> Option<Finding> {
        let (there, here) = (&self.there, &self.here);
        let subject = |label: String| match through {
            Some(through) => format!("{label}, which {through} uses,"),
            None => label,
        };
        let radio = here.radio().short_name;
        if !here.has(thing) {
            let subject = subject(there.label(thing));
            let text = format!("{subject} isn't on the {radio}.");
            return there.has(thing).then_some((NoteKind::NotOnRadio, text));
        }
        if !here.is_on(thing) {
            let subject = subject(here.label(thing));
            let text = format!("{subject} isn't there with this radio's settings.");
            let was_there = there.has(thing) && there.is_on(thing);
            return was_there.then_some((NoteKind::TurnedOff, text));
        }
        if let Thing::Control(_) | Thing::ControlPosition(_) = thing {
            let (now, before) = (here.label(thing), there.label(thing));
            if there.has(thing) && now != before {
                let subject = subject(now);
                let text = format!("{subject} takes the place of {before} on the {radio}.");
                return Some((NoteKind::OtherControl, text));
            }
            let button = here.button_of(thing)?;
            return match there.button_of(thing) == Some(button.clone()) {
                true => self.set_up(&button, subject(here.label(&button))),
                false => None,
            };
        }
        let is_colour = |place: &Place| place.radio().has_colour_screen;
        if matches!(thing, Thing::Screen(_)) && is_colour(here) != is_colour(there) {
            let (now, before) = match is_colour(here) {
                true => ("main", "telemetry"),
                false => ("telemetry", "main"),
            };
            let subject = subject(here.label(thing));
            let text =
                format!("{subject} is a {now} screen on the {radio}, and not a {before} screen.");
            return Some((NoteKind::OtherControl, text));
        }
        self.set_up(thing, subject(here.label(thing)))
    }

    /// Whether two names are the same, apart from what the radio with the shorter
    /// names cuts off.
    fn is_same_name(&self, thing: &Thing, name: &str, old_name: &str) -> bool {
        let longest = (self.here.name_bytes(thing)).min(self.there.name_bytes(thing));
        let cut = |name: &str| {
            let bytes = name.bytes().take(longest).collect::<Vec<_>>();
            bytes.trim_ascii_end().to_vec()
        };
        cut(name) == cut(old_name)
    }

    /// The same for something that each model sets up for itself.
    fn set_up(&self, thing: &Thing, subject: String) -> Option<Finding> {
        let (there, here) = (&self.there, &self.here);
        if here.model.is_global && !there.model.is_global {
            let text = format!("{subject} is that of whichever model is selected.");
            return Some((NoteKind::OfAnyModel, text));
        }
        if !self.compares_models() {
            return None;
        }
        let is_unclear = |place: &Place| {
            let mut parts = Place::parts_of(thing).iter();
            parts.any(|part| place.model.problem(*part).is_some())
        };
        if is_unclear(here) || is_unclear(there) {
            let text = format!("{subject} can't be compared, so check it.");
            return Some((NoteKind::Unclear, text));
        }
        let (name, old_name) = (here.name(thing), there.name(thing));
        match (there.is_set_up(thing), here.is_set_up(thing)) {
            (false, false) => return None,
            (true, false) => {
                let text = match old_name.as_str() {
                    "" => format!("{subject} isn't set up here."),
                    old => format!("{subject} isn't set up here, and was “{old}”."),
                };
                return Some((NoteKind::NotSetUp, text));
            }
            (false, true) => {
                let is = match name.as_str() {
                    "" => "is set up here".to_owned(),
                    name => format!("is “{name}” here"),
                };
                let text = format!("{subject} {is}, and wasn't set up where this came from.");
                return Some((NoteKind::NowSetUp, text));
            }
            (true, true) => {}
        }
        // Someone may only have named one of them.
        let is_named = !name.is_empty() && !old_name.is_empty();
        let is_other = !self.is_same_name(thing, &name, &old_name);
        if is_other && (is_named || !here.is_same(thing, there)) {
            return Some(other_name(&subject, &name, &old_name));
        }
        if here.unit(thing) != there.unit(thing) {
            let what = match thing {
                Thing::Sensor(_) => "another unit or number of decimals",
                _ => "another number of decimals",
            };
            let text = format!("{subject} has {what} here.");
            return Some((NoteKind::SetUpDifferently, text));
        }
        // Two inputs called “Roll” are for the same thing, even if one has more
        // expo.
        let name_is_enough = !matches!(
            thing,
            Thing::Curve(_)
                | Thing::LogicalSwitch(_)
                | Thing::Script(_)
                | Thing::ButtonGroup
                | Thing::SwashMix
        );
        let is_same = (name_is_enough && !name.is_empty()) || here.is_same(thing, there);
        let text = format!("{subject} is set up differently here.");
        (!is_same).then_some((NoteKind::SetUpDifferently, text))
    }

    /// What is different about the channel or input that lines were added to.
    /// `before` is this model without them.
    pub fn group(&self, thing: &Thing, before: &Model) -> Vec<Finding> {
        if !self.compares_models() {
            return Vec::new();
        }
        let before = Place {
            model: before,
            ..self.here
        };
        let label = self.here.label(thing);
        let (name, old_name) = (before.name(thing), self.there.name(thing));
        let mut findings = Vec::new();
        if !self.is_same_name(thing, &name, &old_name) && before.is_set_up(thing) {
            findings.push(other_name(&label, &name, &old_name));
        }
        let others = match thing {
            Thing::Input(number) => before.group(&INPUT_LINES, *number),
            Thing::Channel(number) => before.group(&MIXES, *number),
            _ => Vec::new(),
        };
        if !others.is_empty() {
            let text = match thing {
                Thing::Input(_) => format!(
                    "{label} already had lines here. The radio uses the first one that fits, so the ones after it may do nothing."
                ),
                _ => format!("{label} already had mixes here, which work together with this."),
            };
            findings.push((NoteKind::JoinsOthers, text));
        }
        findings
    }

    /// What the function does that isn't offered or allowed here.
    pub fn function(&self, function: &SpecialFunction) -> Vec<Finding> {
        let action = &function.action;
        let mut findings = Vec::new();
        if self.there.hardware.offers(action) && !self.here.hardware.offers(action) {
            let radio = self.here.radio().short_name;
            let text = format!("The {radio} doesn't offer this function.");
            findings.push((NoteKind::NotOffered, text));
        }
        let thing = match action {
            Action::OverrideChannel { channel, .. } => Thing::Channel(channel.saturating_add(1)),
            Action::AdjustVariable { variable, .. } => Thing::Variable(variable.saturating_add(1)),
            _ => return findings,
        };
        let is_outside = |place: &Place| match action {
            Action::OverrideChannel { percent, .. } => {
                percent.unsigned_abs() > place.model.override_limit().unsigned_abs()
            }
            Action::AdjustVariable {
                variable,
                adjustment,
            } => {
                let variable = place.variable(variable.saturating_add(1));
                let Some(limits) = variable.map(|variable| variable.limits()) else {
                    return false;
                };
                let widest = limits.end() - limits.start();
                match adjustment {
                    Adjustment::Value(value) => !limits.contains(value),
                    Adjustment::Step(step) => !(-widest..=widest).contains(step),
                    _ => false,
                }
            }
            _ => false,
        };
        let text = format!("The value that {} gets", self.here.label(&thing));
        findings.extend(self.outside(is_outside, &thing, text));
        findings
    }

    /// The same for the number that a logical switch compares something with.
    pub fn condition(&self, condition: &Condition) -> Option<Finding> {
        let Condition::Number {
            comparison,
            source,
            number,
        } = condition
        else {
            return None;
        };
        let mut uses = Uses::default();
        uses.source(source);
        let thing = uses.0.first()?;
        let is_outside = |place: &Place| {
            let limits = place.model.number_limits();
            !number_range(*comparison, source, &limits).contains(number)
        };
        let label = self.here.label(thing);
        let text = format!("The number that {label} is compared with");
        self.outside(is_outside, thing, text)
    }

    fn outside(
        &self,
        is_outside: impl Fn(&Place) -> bool,
        thing: &Thing,
        subject: String,
    ) -> Option<Finding> {
        let is_new = self.compares_models() && is_outside(&self.here) && !is_outside(&self.there);
        let text = format!("{subject} is outside its limits here.");
        (is_new && self.here.has(thing)).then_some((NoteKind::OutsideLimits, text))
    }

    /// The sensor here, other than `number`, that gets the same value.
    /// `before` is this model without the pasted sensors.
    pub fn same_sensor(&self, number: u8, before: &Model) -> Option<Finding> {
        let ids = |sensor: &Sensor| match sensor.kind {
            SensorKind::Received {
                id,
                instance,
                sub_id,
                ..
            } => Some((id, instance, sub_id)),
            _ => None,
        };
        let own = ids(&self.here.sensor(number)?)?;
        let others = before.sensors();
        let other = others.iter().find(|other| ids(other) == Some(own))?;
        let label = self.here.label(&Thing::Sensor(other.number));
        let text = match other.name.trim() {
            "" => format!("{label} already gets the same value from the receiver."),
            name => format!("{label} “{name}” already gets the same value from the receiver."),
        };
        self.compares_models()
            .then_some((NoteKind::SameSensor, text))
    }
}

fn other_name(subject: &str, now: &str, before: &str) -> Finding {
    let text = match (now, before) {
        ("", before) => format!("{subject} has no name here, and was “{before}”."),
        (now, "") => format!("{subject} is “{now}” here, and had no name."),
        _ => format!("{subject} is “{now}” here, and was “{before}”."),
    };
    (NoteKind::OtherName, text)
}

/// Says that settings already used the number of a pasted line.
pub(crate) fn already_used(here: Place, thing: &Thing, parts: &[Part]) -> Finding {
    let parts: Vec<_> = parts.iter().map(Part::to_string).collect();
    let parts = match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
        None => String::new(),
    };
    let label = here.label(thing);
    let text = format!("The {parts} here already used {label}, so they use this one now.");
    (NoteKind::AlreadyUsed, text)
}

/// Says that the lines use the copy of one of them, and not the original.
pub(crate) fn follows_copy(here: Place, old: &Thing, new: &Thing) -> Finding {
    let (old, new) = (here.label(old), here.label(new));
    let text = format!("What used {old} uses its copy now, {new}.");
    (NoteKind::FollowsCopy, text)
}
