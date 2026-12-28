// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of a model in words.
//!
//! The screens, the reports and the comparison of two models all take their
//! words from here, so that a setting has the same name everywhere.

pub mod buttons;
pub mod checks;
mod compare;
pub mod curves;
pub mod features;
pub mod flight_modes;
pub mod global_variables;
pub mod heli;
mod item;
pub mod logical_switches;
pub mod main_screens;
mod matches;
pub mod mixer_scripts;
pub mod model_settings;
pub mod modules;
pub mod number;
pub mod percent;
pub mod special_functions;
pub mod telemetry;
pub mod telemetry_screens;
pub mod timers;
pub mod times;
pub mod usb;

use std::fmt;
use std::sync::Arc;

use tx_workshop_model::{
    Amount, BUTTON_GROUPS, Button, Curve, CurveFunction, CustomCurve, DEFAULT_CENTER,
    FailsafePosition, FlightMode, GlobalVariable, Hardware, Helicopter, InputLine, InputTrim,
    Limit, LogicalSwitch, MainScreen, Mix, MixerScript, Model, ModelSetup, Module, ModuleSetup,
    Multiplex, Numbered, Output, Page, PageChoice, Part, PreflightChecks, RadioType, Sensor, Side,
    Source, SourceKind, SourceNames, SpecialFunction, Support, Switch, T15, TelemetryScreen,
    TelemetrySetup, TimeUnit, Timer, TopBarPlace, Trainer, UsbSetup, WidgetTypes,
};

pub use crate::compare::{
    Both, ComparedItem, ComparedModel, ComparedPart, ComparedSetting, ItemName, ModelComparison,
    Outcome, Place, Value,
};
pub use crate::item::{Item, ItemId, ItemKind, Key, Setting, global_functions};
use crate::times::seconds;

/// Everything that the app shows of a model.
#[derive(Clone)]
pub struct Described {
    pub names: SourceNames,
    pub mixes: Vec<Line>,
    pub inputs: Vec<InputRow>,
    pub outputs: Vec<OutputRow>,
    pub extended_limits: bool,
    /// The model's own ones.
    pub curves: Vec<CustomCurve>,
    pub flight_modes: Vec<FlightMode>,
    pub extended_trims: bool,
    pub variables: Vec<GlobalVariable>,
    pub logical_switches: Vec<LogicalSwitch>,
    pub special_functions: Vec<SpecialFunction>,
    pub timers: Vec<Timer>,
    pub setup: ModelSetup,
    pub checks: PreflightChecks,
    pub buttons: Vec<Button>,
    /// The internal one and the external one.
    pub modules: [ModuleSetup; 2],
    /// The model's own one, for modules that register their receivers.
    pub registration_id: Option<String>,
    /// Where each channel goes when the signal is lost.
    pub failsafe_positions: Vec<FailsafePosition>,
    pub trainer: Trainer,
    pub helicopter: Helicopter,
    pub usb: UsbSetup,
    /// The pages that the radio has, and whether it shows them.
    pub pages: Vec<(Page, PageChoice)>,
    pub scripts: Vec<MixerScript>,
    /// Only on radios with colour.
    pub main_screens: Vec<MainScreen>,
    pub top_bar: Vec<TopBarPlace>,
    /// Only on the other radios.
    pub telemetry_screens: Vec<TelemetryScreen>,
    pub sensors: Vec<Sensor>,
    pub telemetry: TelemetrySetup,
    /// For each group of buttons, whether one of them always stays on.
    pub always_on: [bool; BUTTON_GROUPS as usize],
    /// The radio that the model is for.
    pub radio: &'static RadioType,
    /// The same with how it is set up.
    pub hardware: Hardware,
    /// The names of the inputs, which are a setting of the model.
    input_names: Vec<(u32, String)>,
    /// What is known about widgets, if there is more than what the radio has
    /// itself.
    widget_types: Option<Arc<WidgetTypes>>,
    /// Made by [`Described::neutral`].
    is_neutral: bool,
}

impl Described {
    /// `radio_names` are the ones in the radio's settings.
    pub fn new(model: &Model, radio_names: &SourceNames, hardware: &Hardware) -> Described {
        Described::with_names(model, model.source_names(radio_names), hardware, false)
    }

    /// In words to compare two models with, which can be for two radios. It has
    /// the same items as [`Described::new`], with the same settings in the same
    /// order. These are different:
    ///
    /// - What a person called an input, a sensor and so on is only in the item
    ///   itself, and not wherever something refers to it.
    /// - `renumber` gives the numbers for those references, for things that have
    ///   another number in the other model. It gets the kind of item and the
    ///   number of its [`ItemId`], for inputs, curves, flight modes, global
    ///   variables, logical switches, timers, sensors and scripts. The items keep
    ///   their own numbers.
    /// - Every radio has the same words for the same thing. The controls keep the
    ///   labels that they have on the radio.
    pub fn neutral(
        model: &Model,
        hardware: &Hardware,
        renumber: &dyn Fn(ItemKind, u32) -> u32,
    ) -> Described {
        let mut names = SourceNames::own(hardware.radio);
        names.renumber(|what, number| renumber(what.into(), number));
        Described::with_names(model, names, hardware, true)
    }

    /// With the widgets of the scripts on a card, so that their settings have
    /// names.
    pub fn with_widget_types(mut self, types: Arc<WidgetTypes>) -> Described {
        self.widget_types = Some(types);
        self
    }

    /// The radio whose words to use.
    fn words(&self) -> &'static RadioType {
        match self.is_neutral {
            true => &T15,
            false => self.radio,
        }
    }

    /// A flight mode that something refers to.
    fn flight_mode(&self, number: u8) -> String {
        let shown = self.names.number(Numbered::FlightMode, number.into());
        let name = (self.flight_modes.get(usize::from(number)))
            .map(|mode| mode.name.trim())
            .filter(|name| !name.is_empty() && !self.is_neutral);
        with_name(&format!("FM{shown}"), name)
    }

    fn with_names(
        model: &Model,
        names: SourceNames,
        hardware: &Hardware,
        is_neutral: bool,
    ) -> Described {
        let radio = hardware.radio;
        let curves = model.custom_curves();
        let named_curves = if is_neutral { &[] } else { &curves[..] };
        let mixes = lines(model, &names, named_curves, radio);
        let own_names = model.source_names(&SourceNames::own(radio));
        let input_names = (0..tx_workshop_model::INPUTS).filter_map(|number| {
            let kind = SourceKind::Input(u8::try_from(number).ok()?);
            Some((number, own_names.get(&kind)?.to_owned()))
        });
        Described {
            inputs: input_rows(model, &names, named_curves),
            outputs: output_rows(model, &names, &mixes, named_curves),
            input_names: input_names.collect(),
            widget_types: None,
            is_neutral,
            curves,
            mixes,
            names,
            extended_limits: model.extended_limits(),
            flight_modes: model.flight_modes(),
            extended_trims: model.extended_trims(),
            variables: model.global_variables(radio),
            logical_switches: model.logical_switches(),
            special_functions: model.special_functions(),
            timers: model.timers(),
            setup: model.setup(radio),
            checks: model.checks(hardware),
            scripts: model.mixer_scripts(hardware),
            main_screens: match radio.has_colour_screen {
                true => model.main_screens(),
                false => Vec::new(),
            },
            top_bar: match radio.has_colour_screen {
                true => model.top_bar(radio),
                false => Vec::new(),
            },
            telemetry_screens: model.telemetry_screens(radio),
            buttons: model.buttons(radio),
            modules: [Module::Internal, Module::External].map(|place| model.module(place)),
            registration_id: model.registration_id(),
            failsafe_positions: model.failsafe_positions(),
            trainer: model.trainer(),
            helicopter: model.helicopter(),
            usb: model.usb(),
            pages: (Page::ALL.into_iter())
                .filter(|page| page.is_on(radio))
                .map(|page| (page, model.page(page)))
                .collect(),
            sensors: model.sensors(),
            telemetry: model.telemetry(),
            always_on: model.always_on_groups(),
            radio,
            hardware: hardware.clone(),
        }
    }
}

/// A mix with the texts that need the names that the person gave to sources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub mix: Mix,
    /// The first line of its channel, which sets the value.
    pub first: bool,
    /// The source's own name, such as `I01`.
    pub source: String,
    /// The name that the person gave the source.
    pub source_name: Option<String>,
    pub weight: String,
    pub offset: String,
    /// `None` if the line is straight.
    pub curve: Option<String>,
    /// The condition. `None` if the mix is always on.
    pub switch: Option<String>,
    /// `None` if the mix works in every flight mode.
    pub flight_modes: Option<String>,
    /// The radio stops at an earlier mix, which has no source.
    pub unreached: bool,
}

/// The names of those that the radio doesn't have.
pub fn missing(sources: &[&Source], switches: &[&Switch], radio: &RadioType) -> Vec<String> {
    let sources = (sources.iter())
        .filter(|source| source.support(radio) == Support::Missing)
        .map(|source| source.to_string());
    let switches = (switches.iter())
        .filter(|switch| switch.support(radio) == Support::Missing)
        .map(|switch| switch.to_string());
    let mut names: Vec<_> = sources.chain(switches).collect();
    names.dedup();
    names
}

fn amount_text(amount: &Amount, names: &SourceNames) -> String {
    match amount {
        Amount::Percent(percent) => format!("{percent}%"),
        Amount::Source(source) => names.label(source),
    }
}

fn lines(
    model: &Model,
    names: &SourceNames,
    curves: &[CustomCurve],
    radio: &RadioType,
) -> Vec<Line> {
    let unreached = model.unreached_mixes(radio);
    let amount = |amount: &Amount| amount_text(amount, names);
    let mut previous = None;
    model
        .mixes()
        .into_iter()
        .map(|mix| Line {
            first: previous.replace(mix.channel) != Some(mix.channel),
            source: names.own_label(&mix.source),
            source_name: names.get(&mix.source.kind).map(str::to_owned),
            weight: amount(&mix.weight),
            offset: amount(&mix.offset),
            curve: (!mix.curve.is_none()).then(|| curve(&mix.curve, names, curves)),
            switch: (!mix.switch.is_none()).then(|| names.switch_label(&mix.switch)),
            flight_modes: flight_modes(&mix.flight_modes, names),
            unreached: unreached.iter().any(|other| other.id == mix.id),
            mix,
        })
        .collect()
}

/// An input line with the texts that need names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputRow {
    pub line: InputLine,
    pub source: String,
    pub source_name: Option<String>,
    pub weight: String,
    pub offset: String,
    /// `None` if the line is straight.
    pub curve: Option<String>,
    /// The condition. `None` if the line is always on.
    pub switch: Option<String>,
    /// `None` if the line works in every flight mode.
    pub flight_modes: Option<String>,
    /// The trim it uses, if that isn't the stick's own.
    pub trim: Option<String>,
    /// An earlier line of the input always applies when this one would.
    pub never_reached: bool,
}

fn input_rows(model: &Model, names: &SourceNames, curves: &[CustomCurve]) -> Vec<InputRow> {
    let mut rows: Vec<InputRow> = Vec::new();
    for line in model.input_lines() {
        let never_reached =
            (rows.iter()).any(|row| row.line.input == line.input && always_first(&row.line, &line));
        rows.push(InputRow {
            source: names.own_label(&line.source),
            source_name: names.get(&line.source.kind).map(str::to_owned),
            weight: amount_text(&line.weight, names),
            offset: amount_text(&line.offset, names),
            curve: (!line.curve.is_none()).then(|| curve(&line.curve, names, curves)),
            switch: (!line.switch.is_none()).then(|| names.switch_label(&line.switch)),
            flight_modes: flight_modes(&line.flight_modes, names),
            trim: match line.trim {
                InputTrim::OwnStick => None,
                InputTrim::None => Some("No trim".into()),
                InputTrim::Trim(number) => Some(trim(number, names)),
                InputTrim::Unknown(number) => Some(format!("Trim {number}")),
            },
            never_reached,
            line,
        });
    }
    rows
}

/// Whether `line` can't be the first that matches, because `earlier` matches
/// whenever it does.
fn always_first(earlier: &InputLine, line: &InputLine) -> bool {
    (earlier.switch.is_none() || earlier.switch == line.switch)
        && matches!(earlier.side, Side::Both | Side::Positive | Side::Negative)
        && (earlier.side == Side::Both || earlier.side == line.side)
        && (earlier.flight_modes.iter().zip(&line.flight_modes))
            .all(|(earlier, on)| *earlier || !on)
}

pub fn trim(number: u8, names: &SourceNames) -> String {
    names.own_label(&SourceKind::Trim(number).into())
}

/// One of the model's own curves by the name that the radio shows, and the
/// one that the person gave it.
pub fn custom_curve(number: i32, curves: &[CustomCurve]) -> String {
    curve_label(number, number.unsigned_abs(), curves)
}

/// The same with another number to show.
fn curve_label(number: i32, shown: u32, curves: &[CustomCurve]) -> String {
    let place = number.unsigned_abs();
    let given = (curves.iter())
        .find(|curve| u32::from(curve.number) == place)
        .map(|curve| curve.name.trim())
        .filter(|name| !name.is_empty());
    let label = with_name(&format!("CV{shown}"), given);
    match number {
        0 => "None".into(),
        1.. => label,
        _ => format!("{label} from right to left"),
    }
}

/// The name that the radio shows.
pub fn function(function: CurveFunction) -> &'static str {
    match function {
        CurveFunction::PositiveOnly => "x>0",
        CurveFunction::NegativeOnly => "x<0",
        CurveFunction::Absolute => "|x|",
        CurveFunction::FullAbove => "f>0",
        CurveFunction::FullBelow => "f<0",
        CurveFunction::FullEitherSide => "|f|",
    }
}

pub fn function_help(function: CurveFunction) -> &'static str {
    match function {
        CurveFunction::PositiveOnly => "x above 0, otherwise 0",
        CurveFunction::NegativeOnly => "x below 0, otherwise 0",
        CurveFunction::Absolute => "x without its sign",
        CurveFunction::FullAbove => "100% above 0, otherwise 0",
        CurveFunction::FullBelow => "-100% below 0, otherwise 0",
        CurveFunction::FullEitherSide => "100% above 0, otherwise -100%",
    }
}

fn own_curve(number: i32, names: &SourceNames, curves: &[CustomCurve]) -> String {
    let shown = names.number(Numbered::Curve, number.unsigned_abs());
    format!("Curve {}", curve_label(number, shown, curves))
}

fn curve(curve: &Curve, names: &SourceNames, curves: &[CustomCurve]) -> String {
    match curve {
        Curve::Differential(amount) => format!("Diff {}", amount_text(amount, names)),
        Curve::Expo(amount) => format!("Expo {}", amount_text(amount, names)),
        Curve::Function(which) => format!("Curve {}", function(*which)),
        Curve::Custom(number) => own_curve(*number, names, curves),
        Curve::Unknown { kind, value } => format!("Curve {kind} {value}"),
    }
}

pub fn side(side: Side) -> String {
    match side {
        Side::Both => "Both sides".into(),
        Side::Positive => "Zero and above".into(),
        Side::Negative => "Below zero".into(),
        Side::Never => "Never".into(),
        Side::Unknown(number) => number.to_string(),
    }
}

/// The settings that most input lines leave alone.
pub fn input_extras(row: &InputRow) -> Vec<String> {
    let line = &row.line;
    let mut extras = Vec::new();
    extras.extend(row.curve.clone());
    extras.extend(row.flight_modes.clone());
    extras.extend(row.trim.clone());
    if line.scale != 0 {
        extras.push(format!("Scale {}", line.scale));
    }
    extras
}

pub fn input_summary(row: &InputRow) -> String {
    let line = &row.line;
    let source = with_name(&row.source, row.source_name.as_deref());
    let mut parts = vec![format!("{source} × {}", row.weight)];
    if line.offset != Amount::Percent(0) {
        parts.push(format!("offset {}", row.offset));
    }
    if line.side != Side::Both {
        parts.push(side(line.side));
    }
    if let Some(switch) = &row.switch {
        parts.push(format!("when {switch}"));
    }
    parts.extend(input_extras(row));
    if !line.name.is_empty() {
        parts.push(format!("“{}”", line.name));
    }
    parts.join(", ")
}

/// A list for in a sentence, such as `mixes and outputs`.
pub fn joined(texts: &[String]) -> String {
    match texts {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn with_name(own: &str, given: Option<&str>) -> String {
    match given {
        Some(name) => format!("{own} {name}"),
        None => own.to_owned(),
    }
}

/// The name that the radio shows for an input, such as `I01`.
pub fn input(input: Option<u32>, names: &SourceNames) -> String {
    match input.map(u8::try_from) {
        Some(Ok(input)) => names.own_label(&SourceKind::Input(input).into()),
        _ => "No input".into(),
    }
}

/// An output channel with the texts that need names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputRow {
    pub output: Output,
    pub min: String,
    pub max: String,
    pub subtrim: String,
    /// `None` if it has no curve.
    pub curve: Option<String>,
    /// Whether a mix sets the channel.
    pub used: bool,
}

fn output_rows(
    model: &Model,
    names: &SourceNames,
    mixes: &[Line],
    curves: &[CustomCurve],
) -> Vec<OutputRow> {
    let limit = |limit: &Limit| match limit {
        Limit::Tenths(tenths) => format!("{}%", percent::from_tenths(*tenths)),
        Limit::Source(source) => names.label(source),
    };
    (model.outputs().into_iter())
        .map(|output| OutputRow {
            min: limit(&output.min),
            max: limit(&output.max),
            subtrim: limit(&output.subtrim),
            curve: (output.curve != 0).then(|| own_curve(output.curve, names, curves)),
            used: (mixes.iter()).any(|line| line.mix.channel == Some(output.channel)),
            output,
        })
        .collect()
}

/// The settings that most outputs leave alone, except for the reverse.
pub fn output_extras(row: &OutputRow) -> Vec<String> {
    let output = &row.output;
    let mut extras = Vec::new();
    if output.symmetrical {
        extras.push("Subtrim keeps the slope".into());
    }
    extras.extend(row.curve.clone());
    if output.center != DEFAULT_CENTER {
        extras.push(format!("Centre {} µs", output.center));
    }
    extras
}

pub fn output_summary(row: &OutputRow) -> String {
    let output = &row.output;
    let mut parts = vec![format!("{} to {}", row.min, row.max)];
    if output.subtrim != Limit::Tenths(0) {
        parts.push(format!("subtrim {}", row.subtrim));
    }
    if output.reversed {
        parts.push("reversed".into());
    }
    parts.extend(output_extras(row));
    if !output.name.is_empty() {
        parts.push(format!("“{}”", output.name));
    }
    parts.join(", ")
}

/// The name of a channel without its given one.
pub fn channel(channel: Option<u32>) -> String {
    let number = channel.map(|channel| channel.saturating_add(1));
    number.map_or("No channel".into(), |number| format!("CH{number}"))
}

/// How a line combines with the ones above it.
pub fn combine(line: &Line) -> String {
    if line.first {
        return "Sets".into();
    }
    combination(&line.mix.multiplex)
}

/// The same for a line that isn't the first of its channel.
fn combination(how: &Multiplex) -> String {
    match how {
        Multiplex::Add => "Adds".into(),
        Multiplex::Multiply => "Multiplies".into(),
        Multiplex::Replace => "Replaces".into(),
        Multiplex::Unknown(text) if text.is_empty() => "Not set".into(),
        Multiplex::Unknown(text) => text.clone(),
    }
}

/// The settings that most mixes leave alone, one text for each that is used.
pub fn extras(line: &Line) -> Vec<String> {
    let mix = &line.mix;
    let mut extras = Vec::new();
    extras.extend(line.curve.clone());
    extras.extend(line.flight_modes.clone());
    let pair = |name, up, down, unit: TimeUnit| {
        let part = |label, time| (time != 0).then(|| format!("{label} {} s", seconds(time, unit)));
        let parts: Vec<_> = [part("up", up), part("down", down)]
            .into_iter()
            .flatten()
            .collect();
        (!parts.is_empty()).then(|| format!("{name} {}", parts.join(", ")))
    };
    extras.extend(pair("Delay", mix.delay_up, mix.delay_down, mix.delay_unit));
    extras.extend(pair("Slow", mix.speed_up, mix.speed_down, mix.speed_unit));
    if !mix.includes_trim {
        extras.push("No trim".into());
    }
    if mix.warning != 0 {
        extras.push(format!("Warning sound {}", mix.warning));
    }
    extras
}

/// `None` for something that works in every flight mode.
fn flight_modes(modes: &[bool], names: &SourceNames) -> Option<String> {
    let list = |wanted: bool| -> Vec<String> {
        let modes = (0..).zip(modes).filter(|(_, on)| **on == wanted);
        let mut numbers: Vec<_> = modes
            .map(|(mode, _)| names.number(Numbered::FlightMode, mode))
            .collect();
        numbers.sort_unstable();
        numbers.iter().map(|mode| format!("FM{mode}")).collect()
    };
    let (on, off) = (list(true), list(false));
    if off.is_empty() {
        None
    } else if on.is_empty() {
        Some("Off in every flight mode".into())
    } else if on.len() <= off.len() {
        Some(format!("Only in {}", on.join(", ")))
    } else {
        Some(format!("Not in {}", off.join(", ")))
    }
}

/// The whole mix on one line.
pub fn summary(line: &Line) -> String {
    let mix = &line.mix;
    let source = with_name(&line.source, line.source_name.as_deref());
    let mut parts = vec![format!("{} {source} × {}", combine(line), line.weight)];
    if mix.offset != Amount::Percent(0) {
        parts.push(format!("offset {}", line.offset));
    }
    if let Some(switch) = &line.switch {
        parts.push(format!("when {switch}"));
    }
    parts.extend(extras(line));
    if !mix.name.is_empty() {
        parts.push(format!("“{}”", mix.name));
    }
    parts.join(", ")
}

/// A channel or input that differs between two copies of a model.
#[derive(Clone, PartialEq, Eq)]
pub struct Difference {
    pub part: Part,
    /// Such as `CH1`.
    pub label: String,
    pub mine: Vec<String>,
    pub theirs: Vec<String>,
}

/// Leaves out an ID that can identify a person.
impl fmt::Debug for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("Difference");
        debug.field("part", &self.part).field("label", &self.label);
        if self.part == Part::RegistrationId {
            return debug.finish_non_exhaustive();
        }
        debug
            .field("mine", &self.mine)
            .field("theirs", &self.theirs)
            .finish()
    }
}

/// What differs in these parts. A part has none if the only difference is in
/// something the app doesn't show.
pub fn differences(mine: &Described, theirs: &Described, parts: &[Part]) -> Vec<Difference> {
    let mut differences = Vec::new();
    for part in parts {
        let (mine, theirs) = (texts(mine, *part), texts(theirs, *part));
        let mut places: Vec<_> = mine.iter().chain(&theirs).map(|t| (t.0, &t.1)).collect();
        places.sort_unstable();
        places.dedup();
        for (place, label) in places {
            let of = |texts: &[Text]| -> Vec<String> {
                let own = texts
                    .iter()
                    .filter(|text| (text.0, &text.1) == (place, label));
                own.map(|text| text.2.clone()).collect()
            };
            let (mine, theirs) = (of(&mine), of(&theirs));
            if mine != theirs {
                differences.push(Difference {
                    part: *part,
                    label: label.clone(),
                    mine,
                    theirs,
                });
            }
        }
    }
    differences
}

/// The place in the list, the name of that place, and one of its lines.
type Text = (u32, String, String);

/// A part of the model as lines of text.
fn texts(model: &Described, part: Part) -> Vec<Text> {
    match part {
        Part::Mixes => (model.mixes.iter())
            .map(|line| {
                let number = line.mix.channel;
                (number.unwrap_or(u32::MAX), channel(number), summary(line))
            })
            .collect(),
        Part::Inputs => {
            let names = (0..tx_workshop_model::INPUTS).filter_map(|number| {
                let kind = SourceKind::Input(u8::try_from(number).ok()?);
                let name = model.names.get(&kind)?;
                Some((
                    number,
                    input(Some(number), &model.names),
                    format!("Named “{name}”"),
                ))
            });
            let lines = model.inputs.iter().map(|row| {
                let number = row.line.input;
                let label = input(number, &model.names);
                (number.unwrap_or(u32::MAX), label, input_summary(row))
            });
            names.chain(lines).collect()
        }
        Part::Outputs => {
            let furthest = if model.extended_limits { 150 } else { 100 };
            let limits = (0, "Limits".into(), format!("Up to {furthest}%"));
            let outputs = model.outputs.iter().map(|row| {
                let number = row.output.channel;
                (number + 1, channel(Some(number)), output_summary(row))
            });
            std::iter::once(limits).chain(outputs).collect()
        }
        Part::Curves => (model.curves.iter())
            .map(|curve| {
                let text = curves::summary(curve);
                (curve.number.into(), format!("CV{}", curve.number), text)
            })
            .collect(),
        Part::FlightModes => {
            let furthest = if model.extended_trims { 512 } else { 128 };
            let trims = (0, "Trims".into(), format!("Up to {furthest}"));
            let modes = model.flight_modes.iter().flat_map(|mode| {
                let place = u32::from(mode.number) + 1;
                let label = format!("FM{}", mode.number);
                std::iter::once(flight_modes::summary(mode, model))
                    .chain(flight_modes::variables(mode, model))
                    .map(move |text| (place, label.clone(), text))
            });
            std::iter::once(trims).chain(modes).collect()
        }
        Part::GlobalVariables => (model.variables.iter())
            .map(|variable| {
                let place = u32::from(variable.number) + 1;
                (
                    place,
                    format!("GV{place}"),
                    global_variables::summary(variable),
                )
            })
            .collect(),
        Part::LogicalSwitches => (model.logical_switches.iter())
            .map(|switch| {
                let label = logical_switches::title(switch.number, model);
                let text = logical_switches::summary(switch, model);
                (switch.number.into(), label, text)
            })
            .collect(),
        Part::SpecialFunctions => (model.special_functions.iter())
            .map(|function| {
                let label = format!("SF{}", function.number);
                let text = special_functions::summary(function, model);
                (function.number.into(), label, text)
            })
            .collect(),
        Part::Timers => (model.timers.iter())
            .map(|timer| {
                let label = format!("Timer {}", timer.number);
                (timer.number.into(), label, timers::summary(timer, model))
            })
            .collect(),
        Part::Setup => settings(model_settings::summaries(model)),
        Part::Checks => settings(checks::summaries(model)),
        Part::Buttons => settings(buttons::summaries(model)),
        Part::Transmitter => settings(modules::summaries(model)),
        Part::RegistrationId => (model.registration_id.iter())
            .map(|id| (0, "Registration ID".into(), id.clone()))
            .collect(),
        Part::Helicopter => settings(heli::summaries(model)),
        Part::Usb => settings(usb::summaries(model)),
        Part::Pages => settings(features::summaries(model)),
        Part::Scripts => settings(mixer_scripts::summaries(model)),
        Part::MainScreens => settings(main_screens::summaries(model)),
        Part::TelemetryScreens => settings(telemetry_screens::summaries(model)),
        Part::Telemetry => settings(telemetry::summaries(model)),
        _ => Vec::new(),
    }
}

fn settings<T: Into<String>>(all: Vec<(u8, T, String)>) -> Vec<(u32, String, String)> {
    let all = all.into_iter();
    all.map(|(number, label, text)| (number.into(), label.into(), text))
        .collect()
}

/// Names what was changed, such as `mixes for CH1 and outputs CH2, CH3`.
pub fn changed(parts: &[Part], differences: &[Difference]) -> String {
    let texts: Vec<_> = (parts.iter())
        .map(|part| {
            let places: Vec<_> = (differences.iter())
                .filter(|difference| difference.part == *part)
                .map(|difference| difference.label.as_str())
                .collect();
            match (part, places.is_empty()) {
                (_, true) => part.to_string(),
                (Part::Mixes, false) => format!("mixes for {}", places.join(", ")),
                (_, false) => format!("{part} ({})", places.join(", ")),
            }
        })
        .collect();
    joined(&texts)
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;

    // Written for this test. Nothing in it comes from a radio.
    const MODEL: &str = "\
header:
  name: Test
expoData:
  - chn: 0
    name: A line
inputNames:
  0:
    val: Roll
mixData:
  - destCh: 0
    srcRaw: I0
    weight: 100
    mltpx: ADD
  - destCh: 0
    srcRaw: SA
    weight: gv(0)
    offset: -5
    mltpx: MUL
    swtch: SB2
    flightModes: 011111111
    delayUp: 5
    speedDown: 12
    speedPrec: 1
    carryTrim: 1
    mixWarn: 2
    name: Extra
";

    #[test]
    fn some_radios_stop_at_a_mix_without_a_source() {
        let unreached = |board: &str| {
            let radio = RadioSettings::from_bytes(format!("board: {board}\n").as_bytes());
            let text = MODEL.replacen("srcRaw: I0", "srcRaw: NONE", 1);
            let model = Model::from_bytes("model1.yml", text.into());
            let described = Described::new(&model, radio.names(), radio.hardware());
            let mixes = described.mixes.iter().map(|line| line.unreached);
            mixes.collect::<Vec<_>>()
        };
        assert_eq!(unreached("gx12"), [false, true]);
        assert_eq!(unreached("t15"), [false, false]);
    }

    fn model(text: &str) -> Described {
        let radio = "switchConfig:\n  SA:\n    name: Flaps\n  SB:\n    name: \"\"\n";
        let radio = RadioSettings::from_bytes(radio.as_bytes());
        let model = Model::from_bytes("model1.yml", text.into());
        Described::new(&model, radio.names(), radio.hardware())
    }

    #[test]
    fn describes_every_setting() {
        let lines = model(MODEL).mixes;
        assert_eq!(summary(&lines[0]), "Sets I01 Roll × 100%");
        assert_eq!(
            summary(&lines[1]),
            "Multiplies SA Flaps × GV1, offset -5%, when SB↓, Only in FM0, Delay up 0.5 s, \
             Slow down 0.12 s, No trim, Warning sound 2, “Extra”"
        );
    }

    #[test]
    fn lists_only_channels_that_differ() {
        let mine = model(MODEL);
        let theirs = model(&MODEL.replacen("weight: 100", "weight: 80", 1));
        assert_eq!(differences(&mine, &mine, &Part::ALL), []);
        let found = differences(&mine, &theirs, &Part::ALL);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "CH1");
        assert_eq!(found[0].theirs[0], "Sets I01 Roll × 80%");
        assert_eq!(changed(&[Part::Mixes], &found), "mixes for CH1");
        assert_eq!(changed(&[Part::Mixes], &[]), "mixes");
    }

    const INPUTS_AND_OUTPUTS: &str = "\
extendedLimits: 1
expoData:
  - chn: 0
    srcRaw: Ail
    mode: 1
    weight: 60
    offset: 5
    swtch: SB2
    curve:
      type: 1
      value: 30
    trimSource: -2
    name: Low
  - chn: 0
    srcRaw: Ail
    mode: 3
    weight: 100
  - chn: 0
    srcRaw: Ele
    mode: 2
    weight: 100
    swtch: SA0
    trimSource: 1
  - chn: 3
    srcRaw: tele(0)
    mode: 0
    weight: gv(0)
    scale: 200
inputNames:
  0:
    val: Roll
limitData:
  1:
    min: -300
    max: gv(1)
    offset: 125
    symetrical: 1
    revert: 1
    curve: -3
    ppmCenter: 20
    name: Flap
";

    #[test]
    fn describes_inputs_and_outputs() {
        let model = model(INPUTS_AND_OUTPUTS);
        let inputs: Vec<_> = model.inputs.iter().map(input_summary).collect();
        assert_eq!(
            inputs,
            [
                "Ail × 60%, offset 5%, Below zero, when SB↓, Expo 30%, Trim Ele, “Low”",
                "Ail × 100%",
                "Ele × 100%, Zero and above, when SA↑ Flaps, No trim",
                "Sensor 1 × GV1, Never, Scale 200",
            ]
        );
        let reached: Vec<_> = model.inputs.iter().map(|row| !row.never_reached).collect();
        assert_eq!(reached, [true, true, false, true]);
        assert_eq!(output_summary(&model.outputs[0]), "-100% to 100%");
        assert_eq!(
            output_summary(&model.outputs[1]),
            "-130% to GV2, subtrim 12.5%, reversed, Subtrim keeps the slope, Curve CV3 from \
             right to left, Centre 1520 µs, “Flap”"
        );
    }

    #[test]
    fn compares_names_and_limits_too() {
        let mine = model(INPUTS_AND_OUTPUTS);
        let theirs = INPUTS_AND_OUTPUTS
            .replace("Roll", "Bank")
            .replace("offset: 125", "offset: 120")
            .replace("extendedLimits: 1", "extendedLimits: 0");
        let theirs = model(&theirs);
        let found = differences(&mine, &theirs, &Part::ALL);
        assert_eq!(
            changed(&[Part::Inputs, Part::Outputs], &found),
            "inputs (I01) and outputs (Limits, CH2)"
        );
        assert_eq!(found[0].mine[0], "Named “Roll”");
        assert_eq!(found[1].theirs, ["Up to 100%"]);
    }

    const LOGIC: &str = "\
extendedTrims: 1
flightModeData:
  0:
    gvars:
      0:
        val: 30
  1:
    name: Land
    swtch: SB2
    fadeIn: 5
    trim:
      0:
        value: -7
        mode: 1
      1:
        mode: 31
    gvars:
      0:
        val: -20
gvars:
  0:
    name: Rat
    min: 924
    max: 924
    prec: 1
    unit: 1
logicalSw:
  0:
    func: FUNC_VPOS
    def: \"I0,50\"
    andsw: SB0
    delay: 5
  1:
    func: FUNC_DIFFEGREATER
    def: \"gv(0),-15\"
  2:
    func: FUNC_EDGE
    def: \"SA0,5,-\"
    duration: 20
  3:
    func: FUNC_VNEG
    def: \"TX_VOLTAGE,74\"
  4:
    func: FUNC_XOR
    def: \"!SA0,L1\"
  5:
    func: FUNC_STICKY
    def: \"SB0,SB2\"
    lsPersist: 1
customFn:
  0:
    swtch: SB2
    func: OVERRIDE_CHANNEL
    def: \"2,-100,0\"
  1:
    swtch: SA0
    func: PLAY_TRACK
    def: \"gearup,1,10\"
  2:
    swtch: SA0
    func: ADJUST_GVAR
    def: \"0,IncDec,-5,1\"
  3:
    swtch: SA0
    func: SET_TIMER
    def: \"Tmr2,90,1\"
  4:
    swtch: SA0
    func: MAKE_TEA
    def: \"1,2\"
";

    #[test]
    fn says_which_kind_of_screen_a_function_shows() {
        let text = |board: &str, screen| {
            let text = format!(
                "customFn:\n  0:\n    swtch: SA2\n    func: SET_SCREEN\n    def: \"{screen},1,1x\"\n"
            );
            let radio = RadioSettings::from_bytes(format!("board: {board}\n").as_bytes());
            let model = Model::from_bytes("model1.yml", text.into_bytes());
            let model = Described::new(&model, radio.names(), radio.hardware());
            special_functions::action(&model.special_functions[0].action, &model)
        };
        assert_eq!(text("t15", 2), "Set Main Screen: 2");
        assert_eq!(text("gx12", 2), "Set Screen: telemetry screen 2");
        assert_eq!(text("gx12", 0), "Set Screen: main screen");
    }

    #[test]
    fn describes_the_logic() {
        let model = model(LOGIC);
        let texts = |part| -> Vec<String> {
            let texts = texts(&model, part).into_iter();
            texts
                .map(|(_, label, text)| format!("{label}: {text}"))
                .collect()
        };
        assert_eq!(
            texts(Part::FlightModes)[..5],
            [
                "Trims: Up to 512",
                "FM0: Used when no other mode is",
                "FM0: GV1 3%",
                "FM1: when SB↓, fade in 0.5 s, Trim Rud: FM0 -7, Trim Ele: none, “Land”",
                "FM1: GV1 -2%",
            ]
        );
        assert_eq!(
            texts(Part::GlobalVariables)[0],
            "GV1: -10% to 10%, one decimal, “Rat”"
        );
        assert_eq!(
            texts(Part::LogicalSwitches)[..7],
            [
                "L01: a>x: I01 is above 50%, and SB↑, delay 0.5 s",
                "L02: Δ≥x: GV1 Rat goes down by 1.5% or more",
                "L03: Edge: SA↑ Flaps released after 0.5 s or more, duration 2 s",
                "L04: a<x: Batt is below 7.4 V",
                "L05: XOR: Either !SA↑ Flaps or L01, not both",
                "L06: Sticky: From SB↑ until SB↓, keeps its state",
                "L07: ---",
            ]
        );
        assert_eq!(
            texts(Part::SpecialFunctions)[..6],
            [
                "SF1: Override: CH3 with -100%, when SB↓, turned off",
                "SF2: Play Track: “gearup”, when SA↑ Flaps, every 10 s",
                "SF3: Adjust: GV1 Rat down by 0.5%, when SA↑ Flaps",
                "SF4: Set: Tmr2 to 1:30, when SA↑ Flaps",
                "SF5: Unknown: MAKE_TEA 1,2, when SA↑ Flaps",
                "SF6: ---",
            ]
        );
    }
}
