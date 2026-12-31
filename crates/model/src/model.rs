// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use crate::button::{
    BUTTON_DATA, BUTTON_GROUP_DATA, BUTTON_GROUPS, Button, ButtonEdit, OLDER_BUTTONS,
};
use crate::custom_curve::{CURVE_DATA, CURVE_NUMBERS, CustomCurve, CustomCurveEdit};
use crate::error::Error;
use crate::flight_mode::{
    EXTENDED_TRIMS, FLIGHT_MODE_DATA, FlightMode, FlightModeEdit, MAX_EXTENDED_TRIM, MAX_TRIM,
};
use crate::global_variable::{
    GLOBAL_VARIABLE_DATA, GlobalValue, GlobalVariable, GlobalVariableEdit, set_value,
};
use crate::helicopter::{HELICOPTER_DATA, Helicopter, HelicopterEdit};
use crate::input::{
    INPUT_LINES, INPUT_NAMES, INPUTS, InputEdit, InputLine, InputLineId, MAX_INPUT_LINES,
    MAX_INPUT_NAME_BYTES, new_input_line,
};
use crate::item::{Item, List, ListKind, check_name, new_id};
use crate::labels::{self, Label};
use crate::logical_switch::{
    Comparison, LOGICAL_SWITCH_DATA, LOGICAL_SWITCHES, LogicalSwitch, LogicalSwitchEdit,
    NumberLimits, entry, number_range, split_values,
};
use crate::main_screen::{
    MainScreen, SCREEN_DATA, ScreenEdit, TOP_BAR_DATA, TOP_BAR_SIZES, TopBarEdit, TopBarPlace,
};
use crate::mix::{FLIGHT_MODES, MIXES, Mix, MixEdit, MixId, new_mix, shorten};
use crate::mixer_script::{MixerScript, MixerScriptEdit, SCRIPT_DATA, ScriptValue};
use crate::module_setup::{
    FAILSAFE_DATA, FailsafePosition, MODULE_DATA, ModuleEdit, ModuleSetting, ModuleSetup,
    REGISTRATION_ID, is_arming_switch, receiver_path,
};
use crate::module_type::ModuleType;
use crate::names::{
    MOST_GLOBAL_VARIABLES, MOST_SENSORS, Reading, Source, SourceKind, SourceNames, Support, Switch,
    SwitchKind,
};
use crate::output::{EXTENDED_LIMITS, OUTPUTS, Output, OutputEdit};
use crate::page::{Page, PageChoice};
use crate::part::{Part, PartProblem, ProblemKind};
use crate::preflight::{
    CheckEdit, KNOB_CHECK_MODE, KNOB_PLACES, KnobChecks, OLDER_SWITCH_CHECKS, PreflightChecks,
    SWITCH_CHECKS,
};
use crate::radio::RadioSettings;
use crate::radios::{AWAY_FROM_CONTROLS, Hardware, RadioType, with_once};
use crate::screen_layout::ScreenLayout;
use crate::script_file::ScriptFile;
use crate::section::{Section, SectionKind, is_even};
use crate::setup::{HEADER, ModelSetup, SetupEdit, THROTTLE_SOURCE};
use crate::special_function::{
    Action, Limits, Module, ResetTarget, SPECIAL_FUNCTION_DATA, SPECIAL_FUNCTIONS, SpecialFunction,
    SpecialFunctionEdit,
};
use crate::storage::{read_settled, replace};
use crate::telemetry::{
    Calculation, SENSOR_DATA, Sensor, SensorEdit, SensorKind, TelemetryEdit, TelemetrySetup,
};
use crate::telemetry_screen::{TELEMETRY_SCREEN_DATA, TelemetryScreen, TelemetryScreenEdit};
use crate::text::{Line, Node, Style, find, in_each, join_lines, parse, split_lines};
use crate::timer::{TIMER_DATA, TIMERS, Timer, TimerEdit};
use crate::trainer::{TRAINER_DATA, Trainer, TrainerEdit, TrainerMode};
use crate::usb_joystick::{UsbEdit, UsbSetup};
use crate::widget::WidgetTypes;
use crate::{
    button, custom_curve, flight_mode, global_variable, helicopter, input, logical_switch,
    main_screen, mix, mixer_script, module_setup, output, page, preflight, setup, special_function,
    telemetry, telemetry_screen, timer, trainer, usb_joystick,
};

pub const CHANNELS: u32 = 32;
pub const MAX_MIXES: usize = 64;
pub const MAX_REGISTRATION_ID_BYTES: usize = 8;

/// What to do if a part that was edited here has changed in the file too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overwrite {
    /// Write nothing and return [`SaveOutcome::ChangedOnDisk`].
    Ask,
    /// Replace it. Changes to everything else are still kept.
    ChangedParts,
}

#[derive(Debug)]
#[must_use = "the model may not have been saved"]
pub enum SaveOutcome {
    Saved,
    /// Nothing was changed, so the file was left alone.
    NothingToSave,
    /// Nothing was written, because `parts` were changed both here and in the
    /// file.
    ChangedOnDisk {
        /// The model as it is in the file now.
        on_disk: Box<Model>,
        parts: Vec<Part>,
    },
}

/// How the file compares with what was last read or saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskState {
    Same,
    /// Something was rewritten, but nothing that was edited here. Saving keeps
    /// it.
    Changed,
    /// These parts were changed both here and in the file.
    Conflict(Vec<Part>),
}

/// A stretch of the file.
#[derive(Clone)]
enum Block {
    /// Something that can't be edited.
    Other(Vec<Line>),
    List(List),
    Section(Section),
}

impl Block {
    fn lines(&self) -> Vec<Line> {
        match self {
            Block::Other(lines) => lines.clone(),
            Block::List(list) => list.lines(),
            Block::Section(section) => section.lines.clone(),
        }
    }

    fn part(&self) -> Option<Part> {
        let key = match self {
            Block::Other(_) => return None,
            Block::List(list) => list.kind.key,
            Block::Section(section) => section.kind.key,
        };
        KINDS.iter().find(|(_, k)| k.key() == key).map(|(p, _)| *p)
    }

    /// Every setting that has a single value, with its key.
    fn settings(&self) -> Vec<(String, String)> {
        fn add(nodes: &[Node], lines: &[Line], settings: &mut Vec<(String, String)>) {
            for node in nodes {
                if let Some(key) = &node.key
                    && node.children.is_empty()
                {
                    settings.push((key.clone(), node.text(lines)));
                }
                add(&node.children, lines, settings);
            }
        }
        let lines = self.lines();
        let mut settings = Vec::new();
        add(&parse(&lines), &lines, &mut settings);
        settings
    }

    fn has_changes(&self) -> bool {
        match self {
            Block::Other(_) => false,
            Block::List(list) => list.has_changes(),
            Block::Section(section) => section.has_changes(),
        }
    }

    /// Whether two copies of a block mean the same, however they are written.
    fn same(&self, other: &Block) -> bool {
        match (self, other) {
            (Block::List(a), Block::List(b)) => a.same(b),
            (Block::Section(a), Block::Section(b)) => a.same(b),
            _ => false,
        }
    }

    /// Whether `on_disk` still has what this block was read or saved with.
    fn is_saved_as(&self, on_disk: &Block) -> bool {
        match (self, on_disk) {
            (Block::List(a), Block::List(b)) => a.is_saved_as(b),
            (Block::Section(a), Block::Section(b)) => a.is_saved_as(b),
            _ => false,
        }
    }

    fn replace(&mut self, other: &Block) {
        match (self, other) {
            (Block::List(a), Block::List(b)) => a.replace(b),
            (Block::Section(a), Block::Section(b)) => a.replace(b),
            _ => {}
        }
    }
}

enum Kind {
    List(&'static ListKind),
    Section(&'static SectionKind),
}

impl Kind {
    fn key(&self) -> &'static str {
        match self {
            Kind::List(kind) => kind.key,
            Kind::Section(kind) => kind.key,
        }
    }
}

/// Everything in the file that can be edited.
static KINDS: [(Part, Kind); 67] = [
    (Part::Mixes, Kind::List(&MIXES)),
    (Part::Inputs, Kind::List(&INPUT_LINES)),
    (Part::Inputs, Kind::Section(&INPUT_NAMES)),
    (Part::Outputs, Kind::Section(&OUTPUTS)),
    (Part::Outputs, Kind::Section(&EXTENDED_LIMITS)),
    (Part::Curves, Kind::Section(&CURVE_DATA)),
    (Part::Curves, Kind::Section(&CURVE_NUMBERS)),
    (Part::FlightModes, Kind::Section(&FLIGHT_MODE_DATA)),
    (Part::FlightModes, Kind::Section(&EXTENDED_TRIMS)),
    (Part::GlobalVariables, Kind::Section(&GLOBAL_VARIABLE_DATA)),
    (Part::LogicalSwitches, Kind::Section(&LOGICAL_SWITCH_DATA)),
    (
        Part::SpecialFunctions,
        Kind::Section(&SPECIAL_FUNCTION_DATA),
    ),
    (Part::Timers, Kind::Section(&TIMER_DATA)),
    (Part::Setup, Kind::Section(&setup::HEADER)),
    (Part::Setup, Kind::Section(&setup::TRIM_STEP)),
    (Part::Setup, Kind::Section(&setup::TRIM_DISPLAY)),
    (Part::Setup, Kind::Section(&setup::THROTTLE_REVERSED)),
    (Part::Setup, Kind::Section(&setup::THROTTLE_SOURCE)),
    (Part::Setup, Kind::Section(&setup::IDLE_TRIM)),
    (Part::Setup, Kind::Section(&setup::THROTTLE_TRIM)),
    (Part::Setup, Kind::Section(&setup::STICK_FILTER)),
    (Part::Setup, Kind::Section(&setup::CENTER_BEEPS)),
    (Part::Checks, Kind::Section(&preflight::NO_THROTTLE_CHECK)),
    (Part::Checks, Kind::Section(&preflight::HAS_THROTTLE_PLACE)),
    (Part::Checks, Kind::Section(&preflight::THROTTLE_PLACE)),
    (Part::Checks, Kind::Section(&preflight::SWITCH_CHECKS)),
    (Part::Checks, Kind::Section(&preflight::KNOB_CHECK_MODE)),
    (Part::Checks, Kind::Section(&preflight::KNOB_CHECKS)),
    (Part::Checks, Kind::Section(&preflight::KNOB_PLACES)),
    (Part::Checks, Kind::Section(&preflight::CHECKLIST)),
    (Part::Checks, Kind::Section(&preflight::CHECKLIST_BOXES)),
    (Part::Buttons, Kind::Section(&BUTTON_DATA)),
    (Part::Buttons, Kind::Section(&BUTTON_GROUP_DATA)),
    (Part::Telemetry, Kind::Section(&telemetry::SENSOR_DATA)),
    (Part::Telemetry, Kind::Section(&telemetry::SIGNAL_ALARMS)),
    (Part::Telemetry, Kind::Section(&telemetry::CLIMB_TONES)),
    (Part::Telemetry, Kind::Section(&telemetry::NO_ALARMS)),
    (Part::Telemetry, Kind::Section(&telemetry::IGNORE_INSTANCES)),
    (Part::Telemetry, Kind::Section(&telemetry::SHOW_INSTANCES)),
    (Part::Transmitter, Kind::Section(&MODULE_DATA)),
    (Part::Transmitter, Kind::Section(&FAILSAFE_DATA)),
    (Part::Transmitter, Kind::Section(&TRAINER_DATA)),
    (Part::RegistrationId, Kind::Section(&REGISTRATION_ID)),
    (Part::Helicopter, Kind::Section(&HELICOPTER_DATA)),
    (Part::Usb, Kind::Section(&usb_joystick::USB_MODE)),
    (Part::Usb, Kind::Section(&usb_joystick::HAS_ROLES)),
    (Part::Usb, Kind::Section(&usb_joystick::JOYSTICK_KIND)),
    (Part::Usb, Kind::Section(&usb_joystick::CIRCLES)),
    (Part::Usb, Kind::Section(&usb_joystick::ROLES)),
    (Part::Scripts, Kind::Section(&SCRIPT_DATA)),
    (Part::Pages, Kind::Section(&page::HELICOPTER)),
    (Part::Pages, Kind::Section(&page::FLIGHT_MODES)),
    (Part::Pages, Kind::Section(&page::CURVES)),
    (Part::Pages, Kind::Section(&page::GLOBAL_VARIABLES)),
    (Part::Pages, Kind::Section(&page::LOGICAL_SWITCHES)),
    (Part::Pages, Kind::Section(&page::SPECIAL_FUNCTIONS)),
    (Part::Pages, Kind::Section(&page::SCRIPTS)),
    (Part::Pages, Kind::Section(&page::TELEMETRY)),
    (Part::Pages, Kind::Section(&page::THEMES)),
    (Part::Pages, Kind::Section(&page::GLOBAL_FUNCTIONS)),
    (Part::Pages, Kind::Section(&page::NO_GLOBAL_FUNCTIONS)),
    (Part::Pages, Kind::Section(&page::TRAINER)),
    (Part::MainScreens, Kind::Section(&SCREEN_DATA)),
    (Part::MainScreens, Kind::Section(&TOP_BAR_DATA)),
    (Part::MainScreens, Kind::Section(&TOP_BAR_SIZES)),
    (Part::MainScreens, Kind::Section(&main_screen::LAST_SHOWN)),
    (
        Part::TelemetryScreens,
        Kind::Section(&TELEMETRY_SCREEN_DATA),
    ),
];

/// A model file, with its mixes, inputs, outputs, curves, flight modes,
/// global variables, logical switches, special functions, timers and main
/// settings ready to edit.
///
/// Mixes are always in channel order and input lines in the order of their
/// inputs, as the radio writes them. That doesn't change what they do. The file
/// is only written by [`save`](Model::save), and stays byte for byte the same
/// apart from what was edited.
#[derive(Clone)]
pub struct Model {
    /// Copies share it, to tell them from other models.
    id: u64,
    /// Whether this only shows the radio's global functions.
    pub(crate) is_global: bool,
    path: PathBuf,
    /// The file as last read or written.
    disk: Vec<u8>,
    /// The file from top to bottom. Always has a block for each of [`KINDS`],
    /// which is empty if the file doesn't have it or it can't be edited.
    blocks: Vec<Block>,
    problems: Vec<PartProblem>,
    ending: &'static str,
}

/// Leaves out the contents, which can identify a person.
impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Model")
            .field("path", &self.path)
            .field("changed_parts", &self.changed_parts())
            .finish_non_exhaustive()
    }
}

impl Model {
    /// Reads a model file, waiting for it to stop changing.
    pub fn open(path: impl Into<PathBuf>) -> Result<Model, Error> {
        let path = path.into();
        let bytes = read_settled(&path)?;
        Ok(Model::from_bytes(path, bytes))
    }

    /// Builds a model from a file's contents. `path` is where it will be saved.
    pub fn from_bytes(path: impl Into<PathBuf>, bytes: Vec<u8>) -> Model {
        let lines = split_lines(&bytes);
        let nodes = parse(&lines);
        let mut problems: Vec<PartProblem> = Vec::new();
        for (part, kind) in &KINDS {
            if !problems.iter().any(|problem| problem.part == *part)
                && let Some(kind) = find_problem(&lines, &nodes, kind)
            {
                problems.push(PartProblem { part: *part, kind });
            }
        }
        let mut found = Vec::new();
        let mut missing = Vec::new();
        for (part, kind) in &KINDS {
            let editable = !problems.iter().any(|problem| problem.part == *part);
            let node = find(&nodes, kind.key()).filter(|_| editable);
            let style = Style::detect(&lines, &nodes, kind.key());
            let block = match kind {
                Kind::List(kind) => Block::List(List::new(kind, &lines, node, style)),
                Kind::Section(kind) => {
                    Block::Section(Section::new(kind, &lines, &nodes, node, style))
                }
            };
            match node {
                Some(node) => found.push((node.line, node.last_line() + 1, block)),
                None => missing.push(block),
            }
        }
        found.sort_by_key(|(start, ..)| *start);
        let mut blocks = Vec::new();
        let mut from = 0;
        for (start, end, block) in found {
            blocks.push(Block::Other(lines[from..start].to_vec()));
            blocks.push(block);
            from = end;
        }
        blocks.push(Block::Other(lines[from..].to_vec()));
        blocks.extend(missing);
        Model {
            id: new_id(),
            is_global: false,
            path: path.into(),
            disk: bytes,
            blocks,
            problems,
            ending: Style::detect(&lines, &nodes, "").ending,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether this is a copy of the other one, whatever changed since.
    pub(crate) fn is_copy_of(&self, other: &Model) -> bool {
        self.id == other.id
    }

    /// Why a part can't be edited, if it can't. The part then reads as empty
    /// even though the file has something there.
    pub fn problem(&self, part: Part) -> Option<PartProblem> {
        self.problems.iter().find(|p| p.part == part).copied()
    }

    /// [`problem`](Model::problem) for the mixes.
    pub fn mix_list_problem(&self) -> Option<PartProblem> {
        self.problem(Part::Mixes)
    }

    /// The model's name. May be empty.
    pub fn name(&self) -> String {
        self.setting(&["header", "name"]).unwrap_or_default()
    }

    /// The firmware version that wrote the file.
    pub fn firmware_version(&self) -> Option<String> {
        self.setting(&["semver"])
    }

    /// The numbers of the inputs that have a line, counted from 0.
    pub(crate) fn inputs_in_use(&self) -> BTreeSet<u8> {
        let lines = self.lines();
        let nodes = parse(&lines);
        // Not from the list, which is empty if it can't be edited.
        let items = find(&nodes, INPUT_LINES.key).map_or(&[][..], |list| &list.children);
        let numbers = items.iter().filter_map(|item| {
            match item.child_text(&lines, INPUT_LINES.group).as_deref() {
                None | Some("") => Some(0),
                Some(number) => number.parse().ok().filter(|n| u32::from(*n) < INPUTS),
            }
        });
        numbers.collect()
    }

    /// Every source worth offering for this model on this radio.
    pub fn source_choices(&self, hardware: &Hardware) -> Vec<Source> {
        let in_use = |path: &[&str], unused: &str| {
            self.setting(path)
                .is_some_and(|value| !value.is_empty() && value != unused)
        };
        let mut kinds = vec![SourceKind::None];
        kinds.extend(self.inputs_in_use().into_iter().map(SourceKind::Input));
        let scripts = self.mixer_scripts(hardware);
        kinds.extend(scripts.iter().flat_map(MixerScript::sources));
        kinds.extend((hardware.radio.sticks.iter()).map(|stick| SourceKind::Stick(*stick)));
        kinds.extend(
            hardware
                .knobs()
                .map(|(_, place)| SourceKind::Knob(place.knob)),
        );
        kinds.extend([SourceKind::Min, SourceKind::Max]);
        kinds.extend(hardware.switches().map(SourceKind::Switch));
        kinds.extend((hardware.flex_switches()).map(|(number, _)| SourceKind::FlexSwitch(number)));
        if hardware.radio.buttons > 0 {
            kinds.extend((1..=hardware.radio.buttons).map(SourceKind::Button));
            kinds.push(SourceKind::ButtonGroup);
        }
        kinds.extend((1..=hardware.radio.trims).map(SourceKind::Trim));
        kinds.extend((0..32).map(SourceKind::Channel));
        kinds.extend((0..hardware.radio.global_variables).map(SourceKind::GlobalVariable));
        kinds.extend((1..=64).map(SourceKind::LogicalSwitch));
        if in_use(&["trainerData", "mode"], "OFF") {
            kinds.extend((0..16).map(SourceKind::Trainer));
        }
        if hardware.radio.has_helicopter && in_use(&["swashR", "type"], "TYPE_NONE") {
            kinds.extend((1..=3).map(SourceKind::Cyclic));
        }
        kinds.into_iter().map(Source::from).collect()
    }

    /// Every source worth offering for a logical switch: those of
    /// [`source_choices`](Model::source_choices), the timers, the battery, the
    /// clock and the model's telemetry sensors. Mixes and inputs can use them
    /// too, but few would.
    pub fn logical_source_choices(&self, hardware: &Hardware) -> Vec<Source> {
        let lines = self.lines();
        let nodes = parse(&lines);
        let mut choices = self.source_choices(hardware);
        let mut add = |kind| choices.push(Source::from(kind));
        (1..=3).map(SourceKind::Timer).for_each(&mut add);
        add(SourceKind::Battery);
        add(SourceKind::Clock);
        for (sensor, _) in in_each(&lines, &nodes, "telemetrySensors", "label") {
            if let Some(sensor) = sensor.parse().ok().filter(|n| *n < hardware.radio.sensors) {
                for reading in [Reading::Now, Reading::Lowest, Reading::Highest] {
                    add(SourceKind::Telemetry { sensor, reading });
                }
            }
        }
        choices
    }

    /// Every condition worth offering: those of the radio and the trainer, and the
    /// model's telemetry. See [`function_switch_choices`](Self::function_switch_choices)
    /// for those of special functions.
    pub fn switch_choices(&self, hardware: &Hardware) -> Vec<Switch> {
        let sensors = self.sensors().into_iter();
        let sensors = sensors.map(|sensor| SwitchKind::Sensor(sensor.number));
        (hardware.switch_choices().into_iter())
            .chain(AWAY_FROM_CONTROLS.map(Switch::from))
            .chain(sensors.map(Switch::from))
            .collect()
    }

    /// The same for a special function, which can also run once.
    pub fn function_switch_choices(&self, hardware: &Hardware) -> Vec<Switch> {
        with_once(self.switch_choices(hardware))
    }

    /// The names that the person gave to sources in this model, and those in
    /// `radio`. This reads the whole file, so keep the result for a list of
    /// mixes.
    pub fn source_names(&self, radio: &SourceNames) -> SourceNames {
        let lines = self.lines();
        let nodes = parse(&lines);
        let numbered = |list, setting, count: u8, kind: fn(u8) -> SourceKind| {
            in_each(&lines, &nodes, list, setting).filter_map(move |(number, name)| {
                let number = number.parse().ok().filter(|n| *n < count)?;
                Some((kind(number), name))
            })
        };
        let in_buttons = |setting| {
            in_each(&lines, &nodes, "customSwitches", setting)
                .map(|(button, text)| (Source::parse(&button).kind, text))
        };
        // The radio's name for a button only counts if the model says so.
        let global: Vec<_> = in_buttons("type")
            .filter_map(|(button, kind)| (kind == "GLOBAL").then_some(button))
            .collect();
        let mut names = radio.clone();
        let own: Vec<_> = in_buttons("type").map(|(button, _)| button).collect();
        names.retain(|source| {
            let is_set_up = matches!(source, SourceKind::Button(_)) || own.contains(source);
            !is_set_up || global.contains(source)
        });
        names.extend(in_buttons("name").filter(|(button, _)| !global.contains(button)));
        names.extend(numbered("inputNames", "val", 32, SourceKind::Input));
        names.extend(numbered("limitData", "name", 32, SourceKind::Channel));
        names.extend(numbered(
            "gvars",
            "name",
            MOST_GLOBAL_VARIABLES,
            SourceKind::GlobalVariable,
        ));
        names.extend(numbered(
            "telemetrySensors",
            "label",
            MOST_SENSORS,
            |sensor| SourceKind::Telemetry {
                sensor,
                reading: Reading::Now,
            },
        ));
        let files = radio.script_files.as_deref();
        for script in self.read_scripts(radio.radio, files) {
            names.extend(script.output_names());
        }
        names
    }

    /// The mixes in channel order.
    pub fn mixes(&self) -> Vec<Mix> {
        self.list(&MIXES).items.iter().map(Mix::read).collect()
    }

    /// The mixes that never do anything on this radio, because one before them
    /// has no source, or a control that the radio doesn't have. Radios without colour
    /// stop there. Other radios only skip that one.
    pub fn unreached_mixes(&self, radio: &RadioType) -> Vec<Mix> {
        let mut mixes = self.mixes();
        let is_empty = |source: &Source| match source.kind {
            SourceKind::None => true,
            // It makes something else of these.
            SourceKind::GlobalVariable(_) | SourceKind::Telemetry { .. } => false,
            _ => source.support(radio) == Support::Missing,
        };
        let stop = mixes.iter().position(|mix| is_empty(&mix.source));
        match stop {
            Some(stop) if !radio.has_colour_screen => mixes.split_off(stop + 1),
            _ => Vec::new(),
        }
    }

    pub fn mix(&self, id: MixId) -> Option<Mix> {
        let mixes = self.list(&MIXES);
        mixes.index(id.0).map(|i| Mix::read(&mixes.items[i]))
    }

    /// Changes one setting of a mix. To change its channel, use
    /// [`move_mix`](Model::move_mix).
    pub fn edit_mix(&mut self, id: MixId, edit: MixEdit) -> Result<(), Error> {
        let (mixes, index) = self.mix_at(id)?;
        edit.apply(&mut mixes.items[index], &mixes.style)
    }

    /// Adds a mix at 100% to a channel, counted from 0. `position` is its place
    /// among that channel's mixes; anything past the end adds it last.
    pub fn add_mix(
        &mut self,
        channel: u32,
        position: usize,
        source: Source,
    ) -> Result<MixId, Error> {
        self.check_editable(Part::Mixes)?;
        check_channel(channel)?;
        if !source.is_writable() {
            return Err(Error::BadValue("not a source"));
        }
        let mixes = self.list_mut(&MIXES);
        if mixes.items.len() >= MAX_MIXES {
            return Err(Error::TooManyMixes);
        }
        let id = mixes.add(channel, position, &new_mix(&source.to_string()));
        Ok(MixId(id))
    }

    pub fn delete_mix(&mut self, id: MixId) -> Result<(), Error> {
        let (mixes, index) = self.mix_at(id)?;
        mixes.items.remove(index);
        Ok(())
    }

    /// Moves a mix within its channel or to another one. `position` is its place
    /// among that channel's other mixes; anything past the end puts it last.
    pub fn move_mix(&mut self, id: MixId, channel: u32, position: usize) -> Result<(), Error> {
        check_channel(channel)?;
        let (mixes, index) = self.mix_at(id)?;
        mixes.move_to(index, channel, position);
        Ok(())
    }

    /// The input lines in the order of their inputs.
    pub fn input_lines(&self) -> Vec<InputLine> {
        let lines = &self.list(&INPUT_LINES).items;
        lines.iter().map(InputLine::read).collect()
    }

    pub fn input_line(&self, id: InputLineId) -> Option<InputLine> {
        let lines = self.list(&INPUT_LINES);
        lines.index(id.0).map(|i| InputLine::read(&lines.items[i]))
    }

    /// Changes one setting of an input line. To change its input, use
    /// [`move_input_line`](Model::move_input_line).
    pub fn edit_input_line(&mut self, id: InputLineId, edit: InputEdit) -> Result<(), Error> {
        let (lines, index) = self.input_line_at(id)?;
        edit.apply(&mut lines.items[index], &lines.style)
    }

    /// Adds a line at 100% to an input, counted from 0. `position` is its place
    /// among that input's lines; anything past the end adds it last.
    pub fn add_input_line(
        &mut self,
        input: u32,
        position: usize,
        source: Source,
    ) -> Result<InputLineId, Error> {
        self.check_editable(Part::Inputs)?;
        check_input(input)?;
        if !source.is_writable() {
            return Err(Error::BadValue("not a source"));
        }
        let lines = self.list_mut(&INPUT_LINES);
        if lines.items.len() >= MAX_INPUT_LINES {
            return Err(Error::TooManyInputLines);
        }
        let id = lines.add(input, position, &new_input_line(&source.to_string()));
        Ok(InputLineId(id))
    }

    /// Deletes a line. An input keeps its name when its last line goes.
    pub fn delete_input_line(&mut self, id: InputLineId) -> Result<(), Error> {
        let (lines, index) = self.input_line_at(id)?;
        lines.items.remove(index);
        Ok(())
    }

    /// Moves a line within its input or to another one. `position` is its place
    /// among that input's other lines; anything past the end puts it last.
    pub fn move_input_line(
        &mut self,
        id: InputLineId,
        input: u32,
        position: usize,
    ) -> Result<(), Error> {
        check_input(input)?;
        let (lines, index) = self.input_line_at(id)?;
        lines.move_to(index, input, position);
        Ok(())
    }

    /// The name of an input, counted from 0. Empty if it has none.
    pub fn input_name(&self, input: u32) -> String {
        self.section(&INPUT_NAMES).get(&[&input.to_string(), "val"])
    }

    /// Names an input. An empty name brings back the radio's own.
    pub fn set_input_name(&mut self, input: u32, name: &str) -> Result<(), Error> {
        self.check_editable(Part::Inputs)?;
        check_input(input)?;
        check_name(
            name,
            MAX_INPUT_NAME_BYTES,
            "an input's name can have up to 4 unaccented letters, digits and symbols",
        )?;
        if self.input_name(input) != name {
            self.section_mut(&INPUT_NAMES)
                .set(&[&input.to_string(), "val"], name);
        }
        Ok(())
    }

    /// The settings of all output channels, CH1 first. Channels that aren't in
    /// the file have the default ones.
    pub fn outputs(&self) -> Vec<Output> {
        let reader = self.section(&OUTPUTS).reader();
        (0..CHANNELS)
            .map(|channel| Output::read(&reader, channel))
            .collect()
    }

    /// Names in the inputs, mixes and outputs of things that a radio doesn't have,
    /// such as the switches of the radio that the model is from.
    pub fn missing_on(&self, radio: &RadioType) -> Vec<String> {
        let (inputs, mixes, outputs) = (self.input_lines(), self.mixes(), self.outputs());
        let inputs = inputs.iter().flat_map(|line| line.missing_on(radio));
        let mixes = mixes.iter().flat_map(|mix| mix.missing_on(radio));
        let outputs = outputs.iter().flat_map(|output| output.missing_on(radio));
        let mut names = Vec::new();
        for name in inputs.chain(mixes).chain(outputs) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// Changes one setting of an output channel, counted from 0.
    pub fn edit_output(&mut self, channel: u32, edit: OutputEdit) -> Result<(), Error> {
        self.check_editable(Part::Outputs)?;
        check_channel(channel)?;
        let extended = self.extended_limits();
        edit.apply(self.section_mut(&OUTPUTS), channel, extended)
    }

    /// Brings a channel's settings back to those of a new model. It keeps its
    /// name, as on the radio.
    pub fn reset_output(&mut self, channel: u32) -> Result<(), Error> {
        for edit in OutputEdit::defaults() {
            self.edit_output(channel, edit)?;
        }
        Ok(())
    }

    /// Whether limits can go up to 150% instead of 100%.
    pub fn extended_limits(&self) -> bool {
        self.section(&EXTENDED_LIMITS).get(&[]).parse() == Ok(1)
    }

    /// Limits that are already beyond 100% stay as they are, and the radio
    /// still obeys them.
    pub fn set_extended_limits(&mut self, on: bool) -> Result<(), Error> {
        self.check_editable(Part::Outputs)?;
        if self.extended_limits() != on {
            let value = if on { "1" } else { "0" };
            self.section_mut(&EXTENDED_LIMITS).set(&[], value);
        }
        Ok(())
    }

    /// All of the model's own curves, CV1 first. Unused ones are included.
    pub fn custom_curves(&self) -> Vec<CustomCurve> {
        custom_curve::read(self.section(&CURVE_DATA), self.section(&CURVE_NUMBERS))
    }

    /// Changes one setting of a curve, counted from 1.
    pub fn edit_custom_curve(&mut self, number: u8, edit: CustomCurveEdit) -> Result<(), Error> {
        self.change_curves(|curves, numbers| custom_curve::edit(curves, numbers, number, &edit))
    }

    /// Removes everything about a curve, counted from 1. The others keep their
    /// numbers. What uses the curve then gets 0.
    pub fn clear_custom_curve(&mut self, number: u8) -> Result<(), Error> {
        self.change_curves(|curves, numbers| custom_curve::clear(curves, numbers, number))
    }

    /// Changes both sections that curves are in, or neither.
    pub(crate) fn change_curves(
        &mut self,
        change: impl FnOnce(&mut Section, &mut Section) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.check_editable(Part::Curves)?;
        let mut curves = self.section(&CURVE_DATA).clone();
        let mut numbers = self.section(&CURVE_NUMBERS).clone();
        change(&mut curves, &mut numbers)?;
        *self.section_mut(&CURVE_DATA) = curves;
        *self.section_mut(&CURVE_NUMBERS) = numbers;
        Ok(())
    }

    /// All flight modes, FM0 first.
    pub fn flight_modes(&self) -> Vec<FlightMode> {
        let reader = self.section(&FLIGHT_MODE_DATA).reader();
        (0..FLIGHT_MODES as u8)
            .map(|number| FlightMode::read(&reader, number))
            .collect()
    }

    /// Changes one setting of a flight mode, 0 to 8.
    pub fn edit_flight_mode(
        &mut self,
        number: u8,
        edit: FlightModeEdit,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::FlightModes)?;
        if usize::from(number) >= FLIGHT_MODES {
            return Err(Error::BadValue("a flight mode must be from FM0 to FM8"));
        }
        let extended = self.extended_trims();
        edit.apply(self.section_mut(&FLIGHT_MODE_DATA), number, extended, radio)
    }

    /// Whether trims can go up to 512 instead of 128.
    pub fn extended_trims(&self) -> bool {
        self.section(&EXTENDED_TRIMS).get(&[]).parse() == Ok(1)
    }

    /// All global variables, GV1 first.
    pub fn global_variables(&self, radio: &RadioType) -> Vec<GlobalVariable> {
        self.first_global_variables(radio.global_variables)
    }

    fn first_global_variables(&self, count: u8) -> Vec<GlobalVariable> {
        let variables = self.section(&GLOBAL_VARIABLE_DATA).reader();
        let modes = self.section(&FLIGHT_MODE_DATA).reader();
        (0..count)
            .map(|number| GlobalVariable::read(&variables, &modes, number))
            .collect()
    }

    /// Changes one setting of a global variable, counted from 0.
    pub fn edit_global_variable(
        &mut self,
        number: u8,
        edit: GlobalVariableEdit,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::GlobalVariables)?;
        let now = self.global_variable(number, radio)?;
        edit.apply(self.section_mut(&GLOBAL_VARIABLE_DATA), &now)
    }

    /// Sets what a global variable, counted from 0, is in a flight mode. This
    /// changes [`Part::FlightModes`]. A new value must be within the variable's
    /// limits.
    pub fn set_global_value(
        &mut self,
        number: u8,
        mode: u8,
        value: GlobalValue,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::FlightModes)?;
        // The limits can't be read otherwise.
        self.check_editable(Part::GlobalVariables)?;
        let now = self.global_variable(number, radio)?;
        if let GlobalValue::Own(own) = value
            && now.values.get(usize::from(mode)) != Some(&value)
            && !(now.min..=now.max).contains(&own)
        {
            return Err(Error::BadValue(
                "a global variable must be within its limits",
            ));
        }
        set_value(self.section_mut(&FLIGHT_MODE_DATA), &now, mode, value)
    }

    /// Makes a global variable 0 in every flight mode, even if that is outside
    /// its limits. As on the radio, everything else about it stays.
    pub fn clear_global_variable(&mut self, number: u8, radio: &RadioType) -> Result<(), Error> {
        self.set_global_values(number, GlobalValue::Own(0), radio)
    }

    /// Makes a global variable 0 in FM0, and has the other flight modes use
    /// that. As on the radio, everything else about it stays.
    pub fn reset_global_variable(&mut self, number: u8, radio: &RadioType) -> Result<(), Error> {
        self.set_global_values(number, GlobalValue::Of(0), radio)
    }

    fn set_global_values(
        &mut self,
        number: u8,
        others: GlobalValue,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::FlightModes)?;
        let now = self.global_variable(number, radio)?;
        let modes = self.section_mut(&FLIGHT_MODE_DATA);
        for mode in 0..FLIGHT_MODES as u8 {
            let value = if mode == 0 {
                GlobalValue::Own(0)
            } else {
                others
            };
            set_value(modes, &now, mode, value)?;
        }
        Ok(())
    }

    fn global_variable(&self, number: u8, radio: &RadioType) -> Result<GlobalVariable, Error> {
        let mut variables = self.global_variables(radio).into_iter();
        let variable = variables.nth(number.into());
        variable.ok_or(Error::BadValue(
            "the radio doesn't have this global variable",
        ))
    }

    /// All logical switches, L1 first. Unused ones are included.
    pub fn logical_switches(&self) -> Vec<LogicalSwitch> {
        let reader = self.section(&LOGICAL_SWITCH_DATA).reader();
        (0..LOGICAL_SWITCHES as u8)
            .map(|index| LogicalSwitch::read(&reader, &index.to_string(), index + 1))
            .collect()
    }

    /// Changes one setting of a logical switch, counted from 1.
    pub fn edit_logical_switch(
        &mut self,
        number: u8,
        edit: LogicalSwitchEdit,
    ) -> Result<(), Error> {
        self.check_editable(Part::LogicalSwitches)?;
        let limits = self.number_limits();
        edit.apply(self.section_mut(&LOGICAL_SWITCH_DATA), number, &limits)
    }

    /// Removes everything about a logical switch, counted from 1.
    pub fn clear_logical_switch(&mut self, number: u8) -> Result<(), Error> {
        self.check_editable(Part::LogicalSwitches)?;
        let entry = entry(number)?;
        self.section_mut(&LOGICAL_SWITCH_DATA).remove_entry(&entry);
        Ok(())
    }

    /// The numbers that a logical switch can compare a source with. They are
    /// percentages for most sources, a trim's own steps, tenths of a volt for the battery, seconds
    /// for a timer and minutes since midnight for the clock. For a global
    /// variable or a sensor they are the stored number, without its decimal
    /// point.
    pub fn comparison_range(&self, comparison: Comparison, source: &Source) -> RangeInclusive<i32> {
        number_range(comparison, source, &self.number_limits())
    }

    pub(crate) fn number_limits(&self) -> NumberLimits {
        NumberLimits {
            variables: self.first_global_variables(MOST_GLOBAL_VARIABLES),
            channel: self.override_limit(),
            trim: if self.extended_trims() {
                MAX_EXTENDED_TRIM
            } else {
                MAX_TRIM
            },
        }
    }

    /// All special functions, SF1 first. Unused ones are included.
    pub fn special_functions(&self) -> Vec<SpecialFunction> {
        let reader = self.section(&SPECIAL_FUNCTION_DATA).reader();
        (0..SPECIAL_FUNCTIONS as u8)
            .map(|index| SpecialFunction::read(&reader, &index.to_string(), index + 1))
            .collect()
    }

    /// Changes one setting of a special function, counted from 1.
    pub fn edit_special_function(
        &mut self,
        number: u8,
        edit: SpecialFunctionEdit,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::SpecialFunctions)?;
        let variables = self.global_variables(radio);
        let limits = Limits {
            override_channel: self.override_limit(),
            screens: radio.screens_to_show(Some(self)),
            sensors: radio.sensors,
            buttons: radio.button_count(),
            variables: variables.iter().map(GlobalVariable::limits).collect(),
        };
        edit.apply(self.section_mut(&SPECIAL_FUNCTION_DATA), number, &limits)
    }

    /// Removes a special function, counted from 1. The others keep their
    /// numbers.
    pub fn clear_special_function(&mut self, number: u8) -> Result<(), Error> {
        self.check_editable(Part::SpecialFunctions)?;
        let entry = special_function::entry(number)?;
        self.section_mut(&SPECIAL_FUNCTION_DATA)
            .remove_entry(&entry);
        Ok(())
    }

    /// The furthest that a special function can override a channel, in percent.
    pub fn override_limit(&self) -> i32 {
        if self.extended_limits() { 150 } else { 100 }
    }

    /// All timers, the first one first. Unused ones are included.
    pub fn timers(&self) -> Vec<Timer> {
        let reader = self.section(&TIMER_DATA).reader();
        (0..TIMERS as u8)
            .map(|index| Timer::read(&reader, &index.to_string(), index + 1))
            .collect()
    }

    /// Changes one setting of a timer, counted from 1.
    pub fn edit_timer(
        &mut self,
        number: u8,
        edit: TimerEdit,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::Timers)?;
        edit.apply(self.section_mut(&TIMER_DATA), number, radio)
    }

    /// The model's name and labels, and what applies to the whole model.
    pub fn setup(&self, radio: &RadioType) -> ModelSetup {
        ModelSetup::read(
            &self.read_setting(),
            self.labels(),
            self.extended_trims(),
            radio,
        )
    }

    /// The model's labels, as the radio reads them.
    pub fn labels(&self) -> Vec<String> {
        self.label_list().iter().map(Label::name).collect()
    }

    pub(crate) fn label_list(&self) -> Vec<Label> {
        let text = self.setting_bytes(&["header", "labels"]);
        labels::read(&text.unwrap_or_default())
    }

    /// Leaves the file as it is written if the labels stay the same.
    pub(crate) fn set_label_list(&mut self, labels: &[Label]) -> Result<(), Error> {
        self.check_editable(Part::Setup)?;
        if labels != self.label_list() {
            let text = labels::write_in_model(labels)?;
            self.section_mut(&HEADER).set_bytes(&["labels"], &text);
        }
        Ok(())
    }

    pub fn edit_setup(&mut self, edit: SetupEdit, radio: &RadioType) -> Result<(), Error> {
        match &edit {
            SetupEdit::ExtendedTrims(on) => {
                self.check_editable(Part::FlightModes)?;
                if self.extended_trims() != *on {
                    let value = if *on { "1" } else { "0" };
                    self.section_mut(&EXTENDED_TRIMS).set(&[], value);
                }
                return Ok(());
            }
            SetupEdit::Label(name, on) => {
                let mut labels = self.label_list();
                if !on {
                    labels.retain(|label| !label.is(name));
                } else if !labels.iter().any(|label| label.is(name)) {
                    labels.push(Label::kept(name)?);
                }
                return self.set_label_list(&labels);
            }
            SetupEdit::Labels(names) => {
                let labels = labels::replaced(&self.label_list(), names)?;
                return self.set_label_list(&labels);
            }
            _ => {}
        }
        self.check_editable(Part::Setup)?;
        let change = edit.change(&self.read_setting(), radio)?;
        if let Some((kind, path, value)) = change {
            let path: Vec<_> = path.iter().map(String::as_str).collect();
            self.section_mut(kind).set(&path, &value);
        }
        Ok(())
    }

    /// What the radio checks before a flight.
    pub fn checks(&self, hardware: &Hardware) -> PreflightChecks {
        PreflightChecks::read(&self.read_setting(), hardware)
    }

    /// Changes one of the checks before a flight.
    pub fn edit_check(&mut self, edit: CheckEdit, hardware: &Hardware) -> Result<(), Error> {
        self.check_editable(Part::Checks)?;
        let change = edit.change(&self.read_setting(), hardware)?;
        if let Some((kind, path, value)) = change {
            let section = self.section_mut(kind);
            if let CheckEdit::Switch(switch, None) = edit {
                section.remove_entry(&switch.to_string());
            } else {
                let path: Vec<_> = path.iter().map(String::as_str).collect();
                section.set(&path, &value);
            }
            if kind.key == SWITCH_CHECKS.key {
                preflight::put_missing_last(section, hardware.radio);
            }
        }
        Ok(())
    }

    fn read_setting(&self) -> impl Fn(&SectionKind, &[&str]) -> String {
        |kind, path| self.section(kind).get(path)
    }

    /// The buttons that a model sets up for itself, SW1 first. The GX12's SD and
    /// SA come last.
    pub fn buttons(&self, radio: &RadioType) -> Vec<Button> {
        button::read(self.section(&BUTTON_DATA), radio)
    }

    /// Changes one setting of a button, counted from 1.
    pub fn edit_button(
        &mut self,
        number: u8,
        edit: ButtonEdit,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::Buttons)?;
        let mut buttons = self.section(&BUTTON_DATA).clone();
        let groups = self.section(&BUTTON_GROUP_DATA);
        button::edit(&mut buttons, groups, number, &edit, radio)?;
        *self.section_mut(&BUTTON_DATA) = buttons;
        Ok(())
    }

    /// For each group of buttons, from group 1 on, whether one of its buttons
    /// always stays on. Without that, pressing the one that is on turns them all
    /// off.
    pub fn always_on_groups(&self) -> [bool; BUTTON_GROUPS as usize] {
        button::read_groups(self.section(&BUTTON_GROUP_DATA))
    }

    /// Changes that for one group, counted from 1.
    pub fn set_always_on(&mut self, group: u8, on: bool, radio: &RadioType) -> Result<(), Error> {
        self.check_editable(Part::Buttons)?;
        let mut groups = self.section(&BUTTON_GROUP_DATA).clone();
        let buttons = self.section(&BUTTON_DATA);
        button::set_always_on(buttons, &mut groups, group, on, radio)?;
        *self.section_mut(&BUTTON_GROUP_DATA) = groups;
        Ok(())
    }

    /// The telemetry sensors, in the order of their numbers.
    pub fn sensors(&self) -> Vec<Sensor> {
        telemetry::read(self.section(&SENSOR_DATA))
    }

    /// Changes one setting of a sensor, counted from 1.
    pub fn edit_sensor(
        &mut self,
        number: u8,
        edit: SensorEdit,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::Telemetry)?;
        edit.apply(self.section_mut(&SENSOR_DATA), number, radio)
    }

    /// Adds a sensor that is worked out from others, and returns its number.
    /// The radio finds received ones itself.
    pub fn add_sensor(
        &mut self,
        name: &str,
        calculation: Calculation,
        radio: &RadioType,
    ) -> Result<u8, Error> {
        self.check_editable(Part::Telemetry)?;
        telemetry::add(self.section_mut(&SENSOR_DATA), name, &calculation, radio)
    }

    /// Removes a sensor. The others keep their numbers, and what used this one
    /// still does, so check [`sensor_uses`](Model::sensor_uses) first.
    pub fn delete_sensor(&mut self, number: u8) -> Result<(), Error> {
        self.check_editable(Part::Telemetry)?;
        telemetry::delete(self.section_mut(&SENSOR_DATA), number)
    }

    /// The parts of the model that use a sensor, counted from 1. This doesn't
    /// look at what the mixer scripts use.
    pub fn sensor_uses(&self, number: u8) -> Vec<Part> {
        let is_source = |source: &Source| {
            matches!(source.kind,
                SourceKind::Telemetry { sensor, .. } if sensor.checked_add(1) == Some(number))
        };
        let is_switch = |switch: &Switch| switch.kind == SwitchKind::Sensor(number);
        let resets = || {
            (self.special_functions().iter()).any(|function| {
                matches!(function.action, Action::Reset(ResetTarget::Sensor(sensor))
                    if sensor.checked_add(1) == Some(number))
            })
        };
        let is_used = |part| match part {
            Part::Telemetry => {
                let others = self.sensors().into_iter().any(|sensor| match sensor.kind {
                    SensorKind::Calculated(calculation) => calculation.sensors().contains(&number),
                    _ => false,
                });
                others || self.telemetry().climb_tones.sensor == Some(number)
            }
            Part::SpecialFunctions if resets() => true,
            _ => self.uses(part, &is_source, &is_switch),
        };
        let mut parts = Part::ALL.to_vec();
        parts.retain(|part| is_used(*part));
        parts
    }

    /// Whether a part has a source or condition of some kind.
    fn uses(
        &self,
        part: Part,
        is_source: &dyn Fn(&Source) -> bool,
        is_switch: &dyn Fn(&Switch) -> bool,
    ) -> bool {
        if part == Part::LogicalSwitches {
            return self.logical_switches().iter().any(|switch| {
                is_switch(&switch.and_switch) || switch.condition.uses(is_source, is_switch)
            });
        }
        let (sources, switches) = self.names_in(part);
        sources.iter().any(is_source) || switches.iter().any(is_switch)
    }

    /// Everything in a part that could be the name of a source or a condition.
    /// The logical switches have both in one setting, so this can't tell there.
    pub(crate) fn names_in(&self, part: Part) -> (Vec<Source>, Vec<Switch>) {
        let blocks = (self.blocks.iter()).filter(|block| block.part() == Some(part));
        let (mut sources, mut switches) = (Vec::new(), Vec::new());
        for (key, value) in blocks.flat_map(Block::settings) {
            match key.as_str() {
                "swtch" | "crsfArmingTrigger" => switches.push(Switch::parse(&value)),
                "name" | "label" | "labels" | "bitmap" | "widgetName" | "stringValue" | "file" => {}
                key if key == REGISTRATION_ID.key => {}
                _ => sources.extend(
                    split_values(&value)
                        .iter()
                        .map(|name| Source::parse(name.trim())),
                ),
            }
        }
        (sources, switches)
    }

    /// What applies to all of telemetry.
    pub fn telemetry(&self) -> TelemetrySetup {
        TelemetrySetup::read(&self.read_setting())
    }

    pub fn edit_telemetry(&mut self, edit: TelemetryEdit) -> Result<(), Error> {
        self.check_editable(Part::Telemetry)?;
        let change = edit.change(&self.read_setting(), &self.sensors())?;
        if let Some((kind, path, value)) = change {
            let path: Vec<_> = path.iter().map(String::as_str).collect();
            self.section_mut(kind).set(&path, &value);
        }
        Ok(())
    }

    /// One of the two transmitter modules.
    pub fn module(&self, place: Module) -> ModuleSetup {
        let receiver = self.section(&HEADER).get(&receiver_path(place));
        ModuleSetup::read(&self.section(&MODULE_DATA).reader(), &receiver, place)
    }

    /// Whether a module of the model registers its receivers with an ID, as FrSky's
    /// ACCESS does. The other functions about that ID only matter if so.
    pub fn registers_receivers(&self) -> bool {
        let mut modules = [Module::Internal, Module::External].into_iter();
        modules.any(|place| self.module(place).registers_receivers())
    }

    /// The ID that the model's receivers know the radio by. Without one, the model
    /// gets the owner's ID of the radio when that loads it.
    pub fn registration_id(&self) -> Option<String> {
        let id = self.section(&REGISTRATION_ID).get(&[]);
        Some(id).filter(|id| !id.is_empty())
    }

    /// Whether the model registers its receivers with another ID than the radio
    /// gives to new models. That is fine if they know that one.
    pub fn has_other_registration_id(&self, radio: &RadioSettings) -> bool {
        let ids = self.registration_id().zip(radio.owner_id());
        self.registers_receivers() && ids.is_some_and(|(own, radio)| own != radio)
    }

    /// Changes the ID, as "Reg. ID" does when a receiver is registered on the
    /// radio. The radio sends it only to register or bind a receiver. Say that
    /// receivers which were registered with another one may have to be registered
    /// again before they can be bound again.
    pub fn set_registration_id(&mut self, id: &str) -> Result<(), Error> {
        self.check_editable(Part::RegistrationId)?;
        if self.registration_id().as_deref().unwrap_or_default() == id {
            return Ok(());
        }
        let error = "the ID needs 1 to 8 unaccented letters, digits and symbols";
        if id.is_empty() {
            return Err(Error::BadValue(error));
        }
        check_name(id, MAX_REGISTRATION_ID_BYTES, error)?;
        self.section_mut(&REGISTRATION_ID).set(&[], id);
        Ok(())
    }

    /// The types that a module can have, as far as the radio, its settings and
    /// the other module allow. Turning it off is always possible, and a module
    /// that has another type can keep it.
    pub fn module_type_choices(&self, place: Module, hardware: &Hardware) -> Vec<ModuleType> {
        let module_type = |place| self.module(place).module_type();
        match place {
            Module::Internal => {
                let internal = hardware.internal_module(module_type(Module::External));
                internal.into_iter().collect()
            }
            Module::External => {
                let trainer = self.trainer().mode;
                let trainer_uses_bay = trainer.is_some_and(TrainerMode::uses_bay);
                hardware.external_modules(module_type(Module::Internal), trainer_uses_bay)
            }
        }
    }

    /// Changes one setting of a transmitter module.
    pub fn edit_module(
        &mut self,
        place: Module,
        edit: ModuleEdit,
        hardware: &Hardware,
    ) -> Result<(), Error> {
        self.check_editable(Part::Transmitter)?;
        let receiver = match edit {
            ModuleEdit::Receiver(number) => Some(number),
            ModuleEdit::Setting(ModuleSetting::Protocol, _) => Some(0),
            _ => None,
        };
        if receiver.is_some() {
            self.check_editable(Part::Setup)?;
        }
        let setup = self.module(place);
        let types = self.module_type_choices(place, hardware);
        let modules = self.section_mut(&MODULE_DATA);
        let is_new = module_setup::edit(modules, &setup, &edit, &types, hardware)?;
        if let Some(number) = receiver
            && number != setup.receiver
            && (is_new || matches!(edit, ModuleEdit::Receiver(_)))
        {
            let path = receiver_path(place);
            self.section_mut(&HEADER).set(&path, &number.to_string());
        }
        Ok(())
    }

    /// The switches worth offering for
    /// [`ModuleEdit::ArmingSwitch`], without logical switches and flight modes
    /// that aren't set up. They can be inverted too.
    pub fn arming_switch_choices(&self, hardware: &Hardware) -> Vec<Switch> {
        let logical = self.logical_switches();
        let modes = self.flight_modes();
        let mut choices = self.switch_choices(hardware);
        choices.retain(|switch| {
            is_arming_switch(switch, hardware.radio)
                && match switch.kind {
                    SwitchKind::Logical(number) => {
                        logical.iter().any(|l| l.number == number && l.is_used())
                    }
                    SwitchKind::FlightMode(number) => {
                        number == 0
                            || (modes.get(usize::from(number)))
                                .is_some_and(|mode| !mode.switch.is_none())
                    }
                    _ => true,
                }
        });
        choices
    }

    /// Where each channel goes when the signal is lost, CH1 first. Both modules
    /// use these if they have [`FailsafeMode::Custom`](crate::FailsafeMode::Custom).
    pub fn failsafe_positions(&self) -> Vec<FailsafePosition> {
        module_setup::read_failsafe(self.section(&FAILSAFE_DATA))
    }

    /// Changes that for one channel, counted from 0.
    pub fn set_failsafe_position(
        &mut self,
        channel: u32,
        position: FailsafePosition,
    ) -> Result<(), Error> {
        self.check_editable(Part::Transmitter)?;
        check_channel(channel)?;
        module_setup::set_failsafe(self.section_mut(&FAILSAFE_DATA), channel, position)
    }

    pub fn trainer(&self) -> Trainer {
        Trainer::read(self.section(&TRAINER_DATA))
    }

    /// The kinds of trainer that the radio would offer for this model. A model
    /// that has another one can keep it.
    pub fn trainer_mode_choices(&self, hardware: &Hardware) -> Vec<TrainerMode> {
        let modules = [Module::Internal, Module::External].map(|place| self.module(place).kind);
        let mut modes = TrainerMode::ALL.to_vec();
        modes.retain(|mode| mode.is_offered(hardware, modules.each_ref()));
        modes
    }

    pub fn edit_trainer(&mut self, edit: TrainerEdit, hardware: &Hardware) -> Result<(), Error> {
        self.check_editable(Part::Transmitter)?;
        let choices = self.trainer_mode_choices(hardware);
        edit.apply(self.section_mut(&TRAINER_DATA), &choices)
    }

    pub fn helicopter(&self) -> Helicopter {
        Helicopter::read(self.section(&HELICOPTER_DATA))
    }

    /// The sources that the radio can use in the helicopter mix.
    pub fn swash_source_choices(&self, hardware: &Hardware) -> Vec<Source> {
        let mut choices = self.source_choices(hardware);
        choices.retain(|source| helicopter::takes(source, hardware.radio));
        choices
    }

    pub fn edit_helicopter(
        &mut self,
        edit: HelicopterEdit,
        radio: &RadioType,
    ) -> Result<(), Error> {
        self.check_editable(Part::Helicopter)?;
        edit.apply(self.section_mut(&HELICOPTER_DATA), radio)
    }

    /// What the radio does when it is plugged into a computer.
    pub fn usb(&self) -> UsbSetup {
        UsbSetup::read(&self.read_setting())
    }

    pub fn edit_usb(&mut self, edit: UsbEdit) -> Result<(), Error> {
        self.check_editable(Part::Usb)?;
        let changes = edit.changes(&self.read_setting())?;
        for (kind, path, value) in changes {
            let path: Vec<_> = path.iter().map(String::as_str).collect();
            self.section_mut(kind).set(&path, &value);
        }
        Ok(())
    }

    /// The scripts that this radio can run for the model, LUA1 first. Unused
    /// ones are included.
    pub fn mixer_scripts(&self, hardware: &Hardware) -> Vec<MixerScript> {
        self.read_scripts(hardware.radio, hardware.script_files())
    }

    fn read_scripts(&self, radio: &RadioType, files: Option<&[ScriptFile]>) -> Vec<MixerScript> {
        let reader = self.section(&SCRIPT_DATA).reader();
        let firmware = self.firmware_version().unwrap_or_default();
        (0..radio.mixer_scripts())
            .map(|number| MixerScript::read(&reader, number, radio, files, &firmware))
            .collect()
    }

    /// Changes one setting of a script, counted from 0.
    pub fn edit_mixer_script(
        &mut self,
        number: u8,
        edit: MixerScriptEdit,
        hardware: &Hardware,
    ) -> Result<(), Error> {
        self.check_editable(Part::Scripts)?;
        let scripts = self.mixer_scripts(hardware);
        let section = self.section_mut(&SCRIPT_DATA);
        edit.apply(section, &scripts, number, hardware)
    }

    /// Removes a script, counted from 0. The others keep their numbers, and what
    /// used this one still does, so check
    /// [`mixer_script_uses`](Model::mixer_script_uses) first. A mix that takes
    /// its value from a script that isn't there gets 0.
    pub fn clear_mixer_script(&mut self, number: u8) -> Result<(), Error> {
        self.check_editable(Part::Scripts)?;
        let entry = mixer_script::entry(number)?;
        self.section_mut(&SCRIPT_DATA).remove_entry(&entry);
        Ok(())
    }

    /// The parts of the model that use an output of a script, counted from 0.
    /// This can't tell for the inputs of other scripts that have only a number:
    /// [`ScriptValue::Stored`] and [`ScriptValue::NumberedSource`].
    pub fn mixer_script_uses(&self, number: u8, hardware: &Hardware) -> Vec<Part> {
        let is_source = |source: &Source| {
            matches!(source.kind,
                SourceKind::ScriptOutput { script, .. } if script == number)
        };
        // One script can use the outputs of another.
        let in_scripts = || {
            let scripts = self.mixer_scripts(hardware).into_iter();
            let others = scripts.filter(|script| script.number != number);
            others.flat_map(|script| script.inputs).any(
                |input| matches!(input.value, ScriptValue::Source(source) if is_source(&source)),
            )
        };
        let mut parts = Part::ALL.to_vec();
        parts.retain(|part| match part {
            Part::Scripts => in_scripts(),
            _ => self.uses(*part, &is_source, &|_| false),
        });
        parts
    }

    /// How many inputs and outputs the model's scripts have together, as far as
    /// that is known: it leaves out scripts whose state isn't
    /// [`Known`](crate::ScriptState::Known). An edit can't take it above
    /// [`MAX_SCRIPT_LINKS`](crate::MAX_SCRIPT_LINKS), but warn if a file does.
    pub fn script_links(&self, hardware: &Hardware) -> usize {
        let scripts = self.mixer_scripts(hardware);
        scripts.iter().map(MixerScript::links).sum()
    }

    /// Whether the radio shows a page for this model.
    pub fn page(&self, page: Page) -> PageChoice {
        if page == Page::GlobalFunctions && self.has_no_global_functions() {
            return PageChoice::Hide;
        }
        PageChoice::read(&self.section(page.setting()).get(&[]))
    }

    /// Whether an older file switches them off. The radio then hides their page,
    /// whatever the newer setting says.
    fn has_no_global_functions(&self) -> bool {
        self.section(&page::NO_GLOBAL_FUNCTIONS).get(&[]).parse() == Ok(1)
    }

    pub fn set_page(&mut self, page: Page, choice: PageChoice) -> Result<(), Error> {
        self.check_editable(Part::Pages)?;
        if self.page(page) != choice {
            self.section_mut(page.setting()).set(&[], choice.text());
            if page == Page::GlobalFunctions && self.has_no_global_functions() {
                self.section_mut(&page::NO_GLOBAL_FUNCTIONS).set(&[], "0");
            }
        }
        Ok(())
    }

    /// The main screens of a colour radio, in order. A model without any gets one
    /// from the radio, which is given here too.
    pub fn main_screens(&self) -> Vec<MainScreen> {
        main_screen::read(self.section(&SCREEN_DATA))
    }

    /// Adds a main screen after the others, and returns its place among them.
    pub fn add_main_screen(&mut self, layout: ScreenLayout) -> Result<usize, Error> {
        self.change_section(Part::MainScreens, &SCREEN_DATA, |screens| {
            main_screen::add(screens, layout)
        })
    }

    /// Removes a main screen, counted from 0. The last one has to stay.
    pub fn remove_main_screen(&mut self, screen: usize) -> Result<(), Error> {
        let mut last_shown = self.section(&main_screen::LAST_SHOWN).clone();
        self.change_section(Part::MainScreens, &SCREEN_DATA, |screens| {
            main_screen::remove(screens, &mut last_shown, screen)
        })?;
        *self.section_mut(&main_screen::LAST_SHOWN) = last_shown;
        Ok(())
    }

    /// Moves a main screen to another place, both counted from 0.
    pub fn move_main_screen(&mut self, from: usize, to: usize) -> Result<(), Error> {
        self.change_section(Part::MainScreens, &SCREEN_DATA, |screens| {
            main_screen::move_to(screens, from, to)
        })
    }

    /// Changes one thing about a main screen, counted from 0. `types` are the
    /// widgets that the radio has.
    pub fn edit_main_screen(
        &mut self,
        screen: usize,
        edit: &ScreenEdit,
        types: &WidgetTypes,
    ) -> Result<(), Error> {
        self.change_section(Part::MainScreens, &SCREEN_DATA, |screens| {
            main_screen::edit(screens, screen, edit, types)
        })
    }

    /// The places of a colour radio's top bar, from the left.
    pub fn top_bar(&self, radio: &RadioType) -> Vec<TopBarPlace> {
        let (widgets, sizes) = (self.section(&TOP_BAR_DATA), self.section(&TOP_BAR_SIZES));
        main_screen::read_top_bar(widgets, sizes, radio)
    }

    /// Changes one thing about the top bar. `types` are the widgets that the
    /// radio has.
    pub fn edit_top_bar(&mut self, edit: &TopBarEdit, types: &WidgetTypes) -> Result<(), Error> {
        self.check_editable(Part::MainScreens)?;
        let mut widgets = self.section(&TOP_BAR_DATA).clone();
        let mut sizes = self.section(&TOP_BAR_SIZES).clone();
        main_screen::edit_top_bar(&mut widgets, &mut sizes, edit, types)?;
        *self.section_mut(&TOP_BAR_DATA) = widgets;
        *self.section_mut(&TOP_BAR_SIZES) = sizes;
        Ok(())
    }

    /// The telemetry screens of a radio without colour. Empty for other radios.
    pub fn telemetry_screens(&self, radio: &RadioType) -> Vec<TelemetryScreen> {
        telemetry_screen::read(self.section(&TELEMETRY_SCREEN_DATA), radio)
    }

    /// Changes one thing about a telemetry screen, counted from 0.
    pub fn edit_telemetry_screen(
        &mut self,
        screen: usize,
        edit: &TelemetryScreenEdit,
        radio: &RadioType,
    ) -> Result<(), Error> {
        let limits = self.number_limits();
        let range = |source: &Source| number_range(Comparison::Above, source, &limits);
        self.change_section(Part::TelemetryScreens, &TELEMETRY_SCREEN_DATA, |screens| {
            telemetry_screen::edit(screens, screen, edit, radio, range)
        })
    }

    /// The numbers that a bar on a telemetry screen can start and end at, in
    /// the units of [`comparison_range`](Model::comparison_range).
    pub fn telemetry_bar_range(&self, source: &Source) -> RangeInclusive<i32> {
        self.comparison_range(Comparison::Above, source)
    }

    /// Changes a section, or leaves it as it was if that fails.
    fn change_section<T>(
        &mut self,
        part: Part,
        kind: &SectionKind,
        change: impl FnOnce(&mut Section) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.check_editable(part)?;
        let mut section = self.section(kind).clone();
        let result = change(&mut section)?;
        *self.section_mut(kind) = section;
        Ok(result)
    }

    /// Sets the values of timers and sensors that the radio has stored in the
    /// model to 0.
    pub(crate) fn reset_stored_values(&mut self) -> Result<(), Error> {
        for (part, kind, path) in [
            (Part::Timers, &TIMER_DATA, &["value"][..]),
            (Part::Telemetry, &SENSOR_DATA, &["id1", "persistentValue"]),
        ] {
            self.check_editable(part)?;
            let section = self.section_mut(kind);
            for entry in section.entries() {
                let path = [&[entry.as_str()], path].concat();
                if !matches!(section.get(&path).as_str(), "" | "0") {
                    section.set(&path, "0");
                }
            }
        }
        Ok(())
    }

    /// How many main screens the model has on a colour radio.
    pub fn screens(&self) -> u8 {
        let lines = self.lines();
        let nodes = parse(&lines);
        let count = find(&nodes, "screenData").map_or(0, |screens| screens.children.len());
        count.clamp(1, u8::MAX.into()) as u8
    }

    /// Takes over one part of another copy of the model, and nothing else. Use
    /// it to pass edits to and from the simulator's copy.
    pub fn replace_part(&mut self, part: Part, other: &Model) -> Result<(), Error> {
        self.check_editable(part)?;
        other.check_editable(part)?;
        for block in self.blocks.iter_mut().filter(|b| b.part() == Some(part)) {
            if let Some(theirs) = other.matching(block)
                && !other.leaves_to_radio(block)
            {
                block.replace(theirs);
            }
        }
        Ok(())
    }

    /// [`replace_part`](Model::replace_part) for the mixes.
    pub fn replace_mixes(&mut self, other: &Model) -> Result<(), Error> {
        self.replace_part(Part::Mixes, other)
    }

    /// Undoes what the radio does to every model that it saves. It replaces
    /// controls that it doesn't have with `NONE`, shortens names and drops
    /// settings that it doesn't know. `sent` is the model that the radio was
    /// given. Mixes, input lines, outputs, curves, flight modes, global variables,
    /// logical switches, special functions, timers and main settings that differ from it only in
    /// that way become what they were; those that a person changed on the radio
    /// stay changed.
    pub fn restore_lost_settings(&mut self, sent: &Model, radio: &RadioType) {
        for block in &mut self.blocks {
            let theirs = sent.matching(block);
            match (block, theirs) {
                (Block::List(list), Some(Block::List(sent))) => {
                    let is_after_saving: fn(&Item, &Item, &RadioType) -> bool =
                        if list.kind == &MIXES {
                            mix::is_after_saving
                        } else {
                            input::is_after_saving
                        };
                    list.restore(sent, |sent, saved| is_after_saving(sent, saved, radio));
                }
                (Block::Section(section), Some(Block::Section(sent)))
                    if section.kind.key == THROTTLE_SOURCE.key =>
                {
                    if setup::is_throttle_after_saving(sent, section, radio) {
                        section.replace(sent);
                    }
                }
                (Block::Section(section), Some(Block::Section(sent)))
                    if section.kind.key == REGISTRATION_ID.key =>
                {
                    // The simulated radio fills in one of its own.
                    if sent.get(&[]).is_empty() {
                        section.replace(sent);
                    }
                }
                (Block::Section(section), Some(Block::Section(sent)))
                    if usb_joystick::is_value_after_saving(sent, section) =>
                {
                    section.replace(sent);
                }
                (Block::Section(section), Some(Block::Section(sent)))
                    if main_screen::is_added_by_radio(sent, section) =>
                {
                    section.replace(sent);
                }
                (Block::Section(section), Some(Block::Section(sent))) => {
                    for entry in sent.entries() {
                        let is_same = section.entry_meaning(&entry) == sent.entry_meaning(&entry);
                        if is_same {
                            continue;
                        }
                        if is_entry_after_saving(sent, section, &entry, radio) {
                            section.replace_entry(&entry, sent);
                        } else if section.kind.key == FLIGHT_MODE_DATA.key {
                            flight_mode::restore_lost_trims(sent, section, &entry, radio);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether two copies of a model mean the same in one part, however it is
    /// written. `false` if either can't be edited.
    pub fn has_same_part(&self, part: Part, other: &Model) -> bool {
        self.problem(part).is_none()
            && other.problem(part).is_none()
            && (self.blocks.iter().filter(|b| b.part() == Some(part))).all(|block| {
                other.matching(block).is_some_and(|b| block.same(b))
                    || (self.leaves_to_radio(block) && other.leaves_to_radio(block))
            })
    }

    /// Whether the radio itself writes this block each time it saves the model.
    fn leaves_to_radio(&self, block: &Block) -> bool {
        matches!(block, Block::Section(section) if section.kind.key == KNOB_PLACES.key)
            && KnobChecks::parse(&self.section(&KNOB_CHECK_MODE).get(&[]))
                == Some(KnobChecks::Automatic)
    }

    /// [`has_same_part`](Model::has_same_part) for the mixes.
    pub fn has_same_mixes(&self, other: &Model) -> bool {
        self.has_same_part(Part::Mixes, other)
    }

    /// The parts in which two copies of a model differ.
    pub fn differences(&self, other: &Model) -> Vec<Part> {
        let mut parts = Part::ALL.to_vec();
        parts.retain(|part| !self.has_same_part(*part, other));
        parts
    }

    /// The settings in which two copies differ in one part, as the file calls
    /// them, such as `header.bitmap`. This includes those that this library
    /// keeps but doesn't know. Of the mixes and input lines, it is only the name
    /// of the list.
    pub fn different_settings(&self, part: Part, other: &Model) -> Vec<String> {
        let mut different = Vec::new();
        for block in self.blocks.iter().filter(|b| b.part() == Some(part)) {
            match (block, other.matching(block)) {
                (Block::List(own), Some(Block::List(theirs))) if !own.same(theirs) => {
                    different.push(own.kind.key.to_owned());
                }
                (Block::Section(own), Some(Block::Section(theirs)))
                    if !(self.leaves_to_radio(block) && other.leaves_to_radio(block)) =>
                {
                    let key = own.kind.key;
                    let (own, theirs) = (own.meaning(), theirs.meaning());
                    let paths: BTreeSet<_> = own.keys().chain(theirs.keys()).collect();
                    let changed = paths
                        .into_iter()
                        .filter(|path| own.get(*path) != theirs.get(*path));
                    different.extend(changed.map(|path| match path.as_str() {
                        "" => key.to_owned(),
                        path => format!("{key}.{path}"),
                    }));
                }
                _ => {}
            }
        }
        different
    }

    /// Whether two copies differ in the values of their trims and in nothing else
    /// that can be edited, as they do after someone pressed the trim buttons.
    pub fn only_trims_differ(&self, other: &Model) -> bool {
        let is_value = |path: &String| {
            let steps: Vec<_> = path.split('.').collect();
            matches!(steps[..], ["flightModeData", _, "trim", _, "value"])
        };
        let settings = self.different_settings(Part::FlightModes, other);
        let mut parts = self.differences(other);
        parts.retain(|part| self.problem(*part).is_none() && other.problem(*part).is_none());
        parts == [Part::FlightModes] && !settings.is_empty() && settings.iter().all(is_value)
    }

    /// Whether there is anything to save.
    pub fn has_changes(&self) -> bool {
        self.blocks.iter().any(Block::has_changes)
    }

    /// The parts that were edited since the model was read or saved.
    pub fn changed_parts(&self) -> Vec<Part> {
        let changed: Vec<_> = (self.blocks.iter())
            .filter(|block| block.has_changes())
            .filter_map(Block::part)
            .collect();
        let mut parts = Part::ALL.to_vec();
        parts.retain(|part| changed.contains(part));
        parts
    }

    /// The whole file with the edits in it.
    pub fn to_bytes(&self) -> Vec<u8> {
        if !self.has_changes() {
            return self.disk.clone();
        }
        join_lines(self.lines().iter(), self.ending)
    }

    /// Compares the file with what was last read or saved.
    pub fn check_disk(&self) -> Result<DiskState, Error> {
        let bytes = read_settled(&self.path)?;
        if bytes == self.disk {
            return Ok(DiskState::Same);
        }
        let conflicts = self.conflicts(&Model::from_bytes(&self.path, bytes));
        Ok(if conflicts.is_empty() {
            DiskState::Changed
        } else {
            DiskState::Conflict(conflicts)
        })
    }

    /// Writes the edits to the file.
    ///
    /// If the radio changed something else in the meantime, that is kept. If it
    /// changed a part that was edited here too, `overwrite` decides.
    pub fn save(&mut self, overwrite: Overwrite) -> Result<SaveOutcome, Error> {
        if !self.has_changes() {
            return Ok(SaveOutcome::NothingToSave);
        }
        let on_disk = match read_settled(&self.path) {
            Ok(bytes) => bytes,
            Err(Error::Io { source, .. })
                if source.kind() == io::ErrorKind::NotFound
                    && overwrite == Overwrite::ChangedParts =>
            {
                let bytes = self.to_bytes();
                replace(&self.path, &bytes, None)?;
                self.mark_saved(bytes);
                return Ok(SaveOutcome::Saved);
            }
            Err(error) => return Err(error),
        };
        if on_disk == self.disk {
            let bytes = self.to_bytes();
            replace(&self.path, &bytes, Some(&on_disk))?;
            self.mark_saved(bytes);
            return Ok(SaveOutcome::Saved);
        }
        let mut merged = Model::from_bytes(&self.path, on_disk);
        let parts = self.conflicts(&merged);
        if overwrite == Overwrite::Ask && !parts.is_empty() {
            let on_disk = Box::new(merged);
            return Ok(SaveOutcome::ChangedOnDisk { on_disk, parts });
        }
        for part in self.changed_parts() {
            merged.replace_part(part, self)?;
        }
        merged.keep_ids(self);
        let bytes = merged.to_bytes();
        if bytes != merged.disk {
            replace(&self.path, &bytes, Some(&merged.disk))?;
        }
        merged.mark_saved(bytes);
        *self = merged;
        Ok(SaveOutcome::Saved)
    }

    /// The parts that were changed here and also, in another way, in the file.
    fn conflicts(&self, on_disk: &Model) -> Vec<Part> {
        let is_saved = |part| {
            on_disk.problem(part).is_none()
                && (self.blocks.iter().filter(|b| b.part() == Some(part))).all(|block| {
                    on_disk
                        .matching(block)
                        .is_some_and(|b| block.is_saved_as(b))
                        || (self.leaves_to_radio(block) && on_disk.leaves_to_radio(block))
                })
        };
        let mut parts = self.changed_parts();
        parts.retain(|part| !is_saved(*part) && !self.has_same_part(*part, on_disk));
        parts
    }

    fn keep_ids(&mut self, other: &Model) {
        for block in &mut self.blocks {
            if let Some(Block::List(theirs)) = other.matching(block)
                && let Block::List(list) = block
            {
                list.keep_ids(theirs);
            }
        }
    }

    fn mark_saved(&mut self, bytes: Vec<u8>) {
        self.disk = bytes;
        for block in &mut self.blocks {
            match block {
                Block::Other(_) => {}
                Block::List(list) => list.mark_saved(),
                Block::Section(section) => section.mark_saved(),
            }
        }
    }

    /// The same block in this copy of the model.
    fn matching(&self, block: &Block) -> Option<&Block> {
        self.blocks.iter().find(|own| match (own, block) {
            (Block::List(a), Block::List(b)) => a.kind == b.kind,
            (Block::Section(a), Block::Section(b)) => a.kind.key == b.kind.key,
            _ => false,
        })
    }

    pub(crate) fn list(&self, kind: &ListKind) -> &List {
        let mut lists = self.blocks.iter().filter_map(|block| match block {
            Block::List(list) if list.kind == kind => Some(list),
            _ => None,
        });
        lists.next().expect("a model has every list")
    }

    pub(crate) fn list_mut(&mut self, kind: &ListKind) -> &mut List {
        let mut lists = self.blocks.iter_mut().filter_map(|block| match block {
            Block::List(list) if list.kind == kind => Some(list),
            _ => None,
        });
        lists.next().expect("a model has every list")
    }

    pub(crate) fn section(&self, kind: &SectionKind) -> &Section {
        let mut sections = self.blocks.iter().filter_map(|block| match block {
            Block::Section(section) if section.kind.key == kind.key => Some(section),
            _ => None,
        });
        sections.next().expect("a model has every section")
    }

    pub(crate) fn section_mut(&mut self, kind: &SectionKind) -> &mut Section {
        let mut sections = self.blocks.iter_mut().filter_map(|block| match block {
            Block::Section(section) if section.kind.key == kind.key => Some(section),
            _ => None,
        });
        sections.next().expect("a model has every section")
    }

    fn mix_at(&mut self, id: MixId) -> Result<(&mut List, usize), Error> {
        self.check_editable(Part::Mixes)?;
        let mixes = self.list_mut(&MIXES);
        let index = mixes.index(id.0).ok_or(Error::NoSuchMix)?;
        Ok((mixes, index))
    }

    fn input_line_at(&mut self, id: InputLineId) -> Result<(&mut List, usize), Error> {
        self.check_editable(Part::Inputs)?;
        let lines = self.list_mut(&INPUT_LINES);
        let index = lines.index(id.0).ok_or(Error::NoSuchInputLine)?;
        Ok((lines, index))
    }

    pub(crate) fn check_editable(&self, part: Part) -> Result<(), Error> {
        self.problem(part)
            .map_or(Ok(()), |problem| Err(Error::NotEditable(problem)))
    }

    /// The whole file with the edits in it.
    fn lines(&self) -> Vec<Line> {
        self.blocks.iter().flat_map(Block::lines).collect()
    }

    fn setting(&self, path: &[&str]) -> Option<String> {
        let bytes = self.setting_bytes(path)?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn setting_bytes(&self, path: &[&str]) -> Option<Vec<u8>> {
        let lines = self.lines();
        let nodes = parse(&lines);
        let (first, rest) = path.split_first()?;
        let node = rest
            .iter()
            .try_fold(find(&nodes, first)?, |node, key| node.child(key))?;
        Some(node.bytes(&lines))
    }
}

/// Whether `saved` has what the radio makes of an entry of `sent` when it saves
/// it without anyone having changed it.
fn is_entry_after_saving(sent: &Section, saved: &Section, entry: &str, radio: &RadioType) -> bool {
    if sent.kind.key == HEADER.key {
        return setup::is_header_after_saving(sent, saved, entry, radio);
    } else if sent.kind.key == SWITCH_CHECKS.key {
        return preflight::is_lost(sent, saved, entry, radio);
    } else if sent.kind.key == BUTTON_DATA.key {
        return button::is_after_saving(sent, saved, entry, radio);
    } else if sent.kind.key == TRAINER_DATA.key {
        return trainer::is_after_saving(sent, saved, entry);
    } else if sent.kind.key == HELICOPTER_DATA.key {
        return helicopter::is_after_saving(sent, saved, entry, radio);
    } else if [&SCREEN_DATA, &TOP_BAR_DATA, &TOP_BAR_SIZES]
        .iter()
        .any(|own| own.key == sent.kind.key)
    {
        return main_screen::is_after_saving(sent, saved, entry, radio);
    } else if sent.kind.key == TELEMETRY_SCREEN_DATA.key {
        return telemetry_screen::is_after_saving(sent, saved, entry, radio);
    }
    let Ok(number) = entry.parse::<u32>() else {
        return false;
    };
    if sent.kind.key == OUTPUTS.key {
        let read = |section: &Section| Output::read(&section.reader(), number);
        output::is_after_saving(&read(sent), &read(saved), radio)
    } else if sent.kind.key == INPUT_NAMES.key {
        let mut name = sent.get(&[entry, "val"]);
        shorten(&mut name, radio.input_name_bytes);
        name == saved.get(&[entry, "val"])
    } else if sent.kind.key == CURVE_DATA.key {
        custom_curve::is_after_saving(sent, saved, entry)
    } else if sent.kind.key == FLIGHT_MODE_DATA.key {
        u8::try_from(number).is_ok_and(|n| flight_mode::is_after_saving(sent, saved, n, radio))
    } else if sent.kind.key == GLOBAL_VARIABLE_DATA.key {
        global_variable::is_after_saving(sent, saved, entry)
    } else if sent.kind.key == LOGICAL_SWITCH_DATA.key {
        logical_switch::is_after_saving(sent, saved, entry, radio)
    } else if sent.kind.key == SPECIAL_FUNCTION_DATA.key {
        special_function::is_after_saving(sent, saved, entry, radio)
    } else if sent.kind.key == TIMER_DATA.key {
        timer::is_after_saving(sent, saved, entry, radio)
    } else if sent.kind.key == SENSOR_DATA.key {
        telemetry::is_after_saving(sent, saved, entry, radio)
    } else if sent.kind.key == MODULE_DATA.key {
        module_setup::is_after_saving(sent, saved, entry, radio)
    } else if sent.kind.key == SCRIPT_DATA.key {
        mixer_script::is_after_saving(sent, saved, entry, radio)
    } else if sent.kind.key == usb_joystick::ROLES.key {
        usb_joystick::is_after_saving(sent, saved, entry)
    } else if sent.kind.key == FAILSAFE_DATA.key {
        number >= CHANNELS && !saved.entries().iter().any(|other| other == entry)
    } else {
        false
    }
}

pub(crate) fn check_channel(channel: u32) -> Result<(), Error> {
    if channel < CHANNELS {
        Ok(())
    } else {
        Err(Error::BadValue("a channel must be from CH1 to CH32"))
    }
}

pub(crate) fn check_input(input: u32) -> Result<(), Error> {
    if input < INPUTS {
        Ok(())
    } else {
        Err(Error::BadValue("an input must be from 1 to 32"))
    }
}

fn find_problem(lines: &[Line], nodes: &[Node], kind: &Kind) -> Option<ProblemKind> {
    let tabs = |line: &Line| {
        let text = &line.text;
        let indent = text.len() - text.trim_ascii_start().len();
        indent < text.len() && text[..indent].contains(&b'\t')
    };
    if lines.iter().any(tabs) {
        return Some(ProblemKind::Tabs);
    }
    let older = match kind.key() {
        key if key == SWITCH_CHECKS.key => find(nodes, OLDER_SWITCH_CHECKS),
        key if key == BUTTON_DATA.key => find(nodes, OLDER_BUTTONS),
        _ => None,
    };
    if older.is_some_and(|node| !node.children.is_empty() || !node.bytes(lines).is_empty()) {
        return Some(ProblemKind::OlderFormat);
    }
    let mut same = nodes
        .iter()
        .filter(|n| n.key.as_deref() == Some(kind.key()));
    let node = same.next()?;
    if same.next().is_some() {
        return Some(ProblemKind::Repeated);
    }
    match kind {
        Kind::List(kind) => List::problem(kind, node),
        Kind::Section(kind)
            if kind.key == CURVE_DATA.key && !custom_curve::has_known_shapes(node, lines) =>
        {
            Some(ProblemKind::UnknownCurve)
        }
        Kind::Section(kind)
            if [&SCREEN_DATA, &TOP_BAR_DATA, &TELEMETRY_SCREEN_DATA]
                .iter()
                .any(|own| own.key == kind.key)
                && !is_even(node) =>
        {
            Some(ProblemKind::BadLayout)
        }
        Kind::Section(kind) => Section::problem(kind, node),
    }
}
