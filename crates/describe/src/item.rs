// SPDX-License-Identifier: GPL-3.0-or-later

//! A model setting by setting, for reports and to compare two models.

use std::fmt;

use tx_workshop_model::{
    Amount, BUTTON_GROUPS, ButtonKind, ButtonStart, CheckedSwitch, Condition, CountdownSound,
    DEFAULT_CENTER, FailsafeMode, GlobalValue, InputTrim, JoystickCircles, JoystickKind,
    JoystickRole, KnobChecks, Limit, Module, ModuleKind, ModuleSetting, Multiplex, Numbered,
    PageChoice, Part, Position, RadioFile, Repeat, ScreenBar, ScreenLayout, ScriptState,
    SensorKind, SettingValues, Side, SourceKind, SpecialFunction, Stick, StickFilter, Swashplate,
    TelemetryScreen, TimeUnit, Timer, TimerMemory, TimerMode, TrainerMode, TrimDisplay, TrimStep,
    TrimUse, Unit, UsbMode,
};

use crate::number::{self, Format};
use crate::times::seconds;
use crate::{
    Described, buttons, channel, checks, combine, features, flight_modes, global_variables, heli,
    logical_switches, main_screens, mixer_scripts, model_settings, modules, side,
    special_functions, telemetry, telemetry_screens, timers, usb,
};

/// What an [`Item`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKind {
    /// How far the limits of all outputs can go.
    OutputLimits,
    /// How far the trims of all flight modes can go.
    TrimLimits,
    /// One line of a channel's mixes.
    Mix,
    /// An input's name. Its lines are items of their own.
    Input,
    InputLine,
    Output,
    Curve,
    /// With the values that the global variables have in it.
    FlightMode,
    GlobalVariable,
    LogicalSwitch,
    SpecialFunction,
    Timer,
    /// The groups on the page for the model's main settings.
    Setup,
    Checks,
    Button,
    ButtonGroup,
    /// The internal module is number 1 and the external one number 2.
    Module,
    /// Where a channel goes when the signal is lost.
    Failsafe,
    Trainer,
    Helicopter,
    Usb,
    /// What a channel does on a computer.
    UsbChannel,
    Pages,
    Script,
    MainScreen,
    TopBar,
    TelemetryScreen,
    Sensor,
    /// The groups of settings that apply to all sensors.
    Telemetry,
}

impl From<Numbered> for ItemKind {
    fn from(what: Numbered) -> ItemKind {
        match what {
            Numbered::Input => ItemKind::Input,
            Numbered::Curve => ItemKind::Curve,
            Numbered::FlightMode => ItemKind::FlightMode,
            Numbered::GlobalVariable => ItemKind::GlobalVariable,
            Numbered::LogicalSwitch => ItemKind::LogicalSwitch,
            Numbered::Timer => ItemKind::Timer,
            Numbered::Sensor => ItemKind::Sensor,
            Numbered::Script => ItemKind::Script,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId {
    pub kind: ItemKind,
    /// As in the radio's name for it: 1 for CH1, I01, CV1, GV1 and L01, but 0
    /// for FM0. It is 0 for a mix or input line with a number that isn't one.
    pub number: u32,
    /// The place of a mix in its channel or of a line in its input, from 0 on.
    /// Always 0 for the others.
    pub line: u32,
}

/// One thing with settings, such as a mix or a timer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: ItemId,
    /// The radio's name for it, such as `CH1` or `L01`.
    pub label: String,
    /// What the person called it. Often empty. It is one of the settings too, if
    /// it is stored with the item.
    pub name: String,
    /// Whether it does anything, or differs from what a new model has.
    pub is_used: bool,
    /// All that the item has, also those that are as usual.
    pub settings: Vec<Setting>,
}

impl Item {
    pub fn get(&self, name: &str) -> Option<&Setting> {
        self.settings
            .iter()
            .find(|setting| setting.key.name == name)
    }
}

/// Which setting of an item it is, whatever its value and the radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub name: &'static str,
    /// Counts those with the same name, such as the trims of a flight mode.
    /// Otherwise 0. For a flight mode's global variables, it is the number of
    /// the variable, with the other model's number in
    /// [neutral words](Described::neutral).
    pub number: u32,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Setting {
    pub key: Key,
    /// As on the app's screens, such as `Weight`.
    pub label: String,
    pub value: String,
    /// Whether it is as in a new model.
    pub is_default: bool,
    /// Only the radio writes it, such as how far a timer has come.
    pub is_stored: bool,
}

/// The key of [`Model::registration_id`](tx_workshop_model::Model::registration_id).
const REGISTRATION: &str = "registration";

/// Leaves out an ID that can identify a person.
impl fmt::Debug for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("Setting");
        debug.field("key", &self.key);
        if self.key.name == REGISTRATION {
            return debug.finish_non_exhaustive();
        }
        debug
            .field("label", &self.label)
            .field("value", &self.value)
            .field("is_default", &self.is_default)
            .field("is_stored", &self.is_stored)
            .finish()
    }
}

const NONE: &str = "None";

fn numbered(
    name: &'static str,
    number: impl Into<u32>,
    label: impl Into<String>,
    value: impl Into<String>,
    is_default: bool,
) -> Setting {
    Setting {
        key: Key {
            name,
            number: number.into(),
        },
        label: label.into(),
        value: value.into(),
        is_default,
        is_stored: false,
    }
}

fn setting(
    name: &'static str,
    label: impl Into<String>,
    value: impl Into<String>,
    is_default: bool,
) -> Setting {
    numbered(name, 0_u32, label, value, is_default)
}

/// The name that a person gave the item.
fn name(name: &str) -> Setting {
    setting("name", "Name", name, name.is_empty())
}

fn yes_no(on: bool) -> &'static str {
    if on { "Yes" } else { "No" }
}

/// Something that is off in a new model.
fn tick(name: &'static str, label: &str, on: bool) -> Setting {
    setting(name, label, yes_no(on), !on)
}

/// The text of something that most items don't have.
fn optional(name: &'static str, label: &str, value: Option<&String>, without: &str) -> Setting {
    let text = value.map_or(without, String::as_str);
    setting(name, label, text, value.is_none())
}

/// Without the word that is the setting's label too.
fn curve(value: Option<&String>) -> Setting {
    let value = value.map(|text| text.strip_prefix("Curve ").unwrap_or(text).to_owned());
    optional("curve", "Curve", value.as_ref(), NONE)
}

fn item(kind: ItemKind, number: impl Into<u32>, label: impl Into<String>) -> Item {
    Item {
        id: ItemId {
            kind,
            number: number.into(),
            line: 0,
        },
        label: label.into(),
        name: String::new(),
        is_used: true,
        settings: Vec::new(),
    }
}

impl Item {
    fn named(mut self, name: &str) -> Item {
        name.trim().clone_into(&mut self.name);
        self
    }

    /// With settings that say whether the item is used.
    fn with(mut self, settings: Vec<Setting>) -> Item {
        self.is_used = settings.iter().any(|setting| !setting.is_default);
        self.settings = settings;
        self
    }

    fn used(mut self, is_used: bool) -> Item {
        self.is_used = is_used;
        self
    }
}

/// Gives each line its place among those with the same number.
fn count_lines(items: &mut [Item]) {
    let mut before = Vec::<u32>::new();
    for item in items {
        let number = item.id.number;
        item.id.line = before.iter().filter(|other| **other == number).count() as u32;
        before.push(number);
    }
}

fn time(tenths: i32) -> String {
    format!("{} s", number::seconds(tenths))
}

/// The radio's global functions, which work with every model.
pub fn global_functions(file: &RadioFile) -> Vec<Item> {
    let settings = file.settings();
    // They look like the special functions of a model.
    let model = file.global_functions_as_model();
    let described = Described::new(&model, settings.names(), settings.hardware());
    let functions = described.special_functions.iter();
    let functions = functions.map(|function| special_function(function, "GF", &described));
    functions.collect()
}

impl Described {
    /// Everything in a part of the model, in the order of the radio's pages. The
    /// settings are those that the file keeps in that part, except that a
    /// receiver's number and the registration ID are with their module.
    pub fn items(&self, part: Part) -> Vec<Item> {
        match part {
            Part::Mixes => self.mix_items(),
            Part::Inputs => self.input_items(),
            Part::Outputs => self.output_items(),
            Part::Curves => self.curve_items(),
            Part::FlightModes => self.flight_mode_items(),
            Part::GlobalVariables => self.variable_items(),
            Part::LogicalSwitches => self.logical_switch_items(),
            Part::SpecialFunctions => (self.special_functions.iter())
                .map(|function| special_function(function, "SF", self))
                .collect(),
            Part::Timers => self.timers.iter().map(|own| timer(own, self)).collect(),
            Part::Setup => self.setup_items(),
            Part::Checks => self.check_items(),
            Part::Buttons => self.button_items(),
            Part::Transmitter => self.transmitter_items(),
            Part::Helicopter => vec![self.helicopter_item()],
            Part::Usb => self.usb_items(),
            Part::Pages => vec![self.pages_item()],
            Part::Scripts => self.script_items(),
            Part::MainScreens => self.main_screen_items(),
            Part::TelemetryScreens => self.telemetry_screen_items(),
            Part::Telemetry => self.telemetry_items(),
            _ => Vec::new(),
        }
    }

    fn mix_items(&self) -> Vec<Item> {
        let items = self.mixes.iter().map(|line| {
            let mix = &line.mix;
            let duration = |key, label, time, unit: TimeUnit| {
                let text = format!("{} s", seconds(time, unit));
                setting(key, label, text, time == 0)
            };
            let adds = line.first || mix.multiplex == Multiplex::Add;
            let mut settings = vec![
                setting(
                    "source",
                    "Source",
                    self.names.label(&mix.source),
                    mix.source.is_none(),
                ),
                setting("combine", "Combine", combine(line), adds),
                setting(
                    "weight",
                    "Weight",
                    &line.weight,
                    mix.weight == Amount::Percent(100),
                ),
                setting(
                    "offset",
                    "Offset",
                    &line.offset,
                    mix.offset == Amount::Percent(0),
                ),
                optional("switch", "On when", line.switch.as_ref(), "Always on"),
                curve(line.curve.as_ref()),
                optional(
                    "flight modes",
                    "Flight modes",
                    line.flight_modes.as_ref(),
                    "In all of them",
                ),
                setting("trim", "Trim", yes_no(mix.includes_trim), mix.includes_trim),
            ];
            settings.extend([
                duration("delay up", "Delay up", mix.delay_up, mix.delay_unit),
                duration("delay down", "Delay down", mix.delay_down, mix.delay_unit),
                duration("slow up", "Slow up", mix.speed_up, mix.speed_unit),
                duration("slow down", "Slow down", mix.speed_down, mix.speed_unit),
                setting(
                    "warning",
                    "Warning while on",
                    match mix.warning {
                        0 => NONE.into(),
                        sound => format!("Sound {sound}"),
                    },
                    mix.warning == 0,
                ),
                name(&mix.name),
            ]);
            let number = mix.channel.map_or(0, |channel| channel.saturating_add(1));
            Item {
                settings,
                ..item(ItemKind::Mix, number, channel(mix.channel))
            }
            .named(&mix.name)
        });
        let mut items: Vec<_> = items.collect();
        count_lines(&mut items);
        items
    }

    fn input_items(&self) -> Vec<Item> {
        let lines = self.inputs.iter().map(|row| {
            let line = &row.line;
            let label = match line.input {
                Some(input) => format!("I{:02}", input.saturating_add(1)),
                None => "No input".into(),
            };
            let settings = vec![
                setting(
                    "source",
                    "Source",
                    self.names.label(&line.source),
                    line.source.is_none(),
                ),
                setting(
                    "weight",
                    "Weight",
                    &row.weight,
                    line.weight == Amount::Percent(100),
                ),
                setting(
                    "offset",
                    "Offset",
                    &row.offset,
                    line.offset == Amount::Percent(0),
                ),
                optional("switch", "Used when", row.switch.as_ref(), "Always"),
                setting("side", "Works on", side(line.side), line.side == Side::Both),
                curve(row.curve.as_ref()),
                optional(
                    "flight modes",
                    "Flight modes",
                    row.flight_modes.as_ref(),
                    "In all of them",
                ),
                setting(
                    "trim",
                    "Trim",
                    match line.trim {
                        InputTrim::OwnStick => "The stick's own".into(),
                        InputTrim::None => NONE.into(),
                        _ => row.trim.clone().unwrap_or_default(),
                    },
                    line.trim == InputTrim::OwnStick,
                ),
                setting("scale", "Scale", line.scale.to_string(), line.scale == 0),
                name(&line.name),
            ];
            let number = line.input.map_or(0, |input| input.saturating_add(1));
            Item {
                settings,
                ..item(ItemKind::InputLine, number, label)
            }
            .named(&line.name)
        });
        let mut lines: Vec<_> = lines.collect();
        count_lines(&mut lines);
        let mut numbers: Vec<_> = (self.input_names.iter().map(|(number, _)| number + 1))
            .chain(lines.iter().map(|line| line.id.number))
            .filter(|number| *number != 0)
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut items = Vec::new();
        for number in numbers {
            let own = self.input_names.iter().find(|own| own.0 + 1 == number);
            let own = own.map_or("", |own| own.1.as_str());
            let lines = lines.iter().filter(|line| line.id.number == number);
            let mut lines: Vec<_> = lines.cloned().collect();
            let input = item(ItemKind::Input, number, format!("I{number:02}"))
                .named(own)
                .with(vec![name(own)])
                .used(!lines.is_empty());
            items.push(input);
            items.append(&mut lines);
        }
        items.extend(lines.into_iter().filter(|line| line.id.number == 0));
        items
    }

    fn output_items(&self) -> Vec<Item> {
        let limits = item(ItemKind::OutputLimits, 0_u32, "All outputs").with(vec![setting(
            "extended",
            "Extended limits",
            match self.extended_limits {
                true => "Yes, up to 150%",
                false => "No, up to 100%",
            },
            !self.extended_limits,
        )]);
        let outputs = self.outputs.iter().map(|row| {
            let output = &row.output;
            let settings = vec![
                name(&output.name),
                setting("min", "Min", &row.min, output.min == Limit::Tenths(-1000)),
                setting("max", "Max", &row.max, output.max == Limit::Tenths(1000)),
                setting(
                    "subtrim",
                    "Subtrim",
                    &row.subtrim,
                    output.subtrim == Limit::Tenths(0),
                ),
                setting(
                    "symmetrical",
                    "With a subtrim",
                    match output.symmetrical {
                        true => "Keep the slope",
                        false => "Reach both limits",
                    },
                    !output.symmetrical,
                ),
                setting(
                    "direction",
                    "Direction",
                    match output.reversed {
                        true => "Reversed",
                        false => "Normal",
                    },
                    !output.reversed,
                ),
                curve(row.curve.as_ref()),
                setting(
                    "centre",
                    "Centre",
                    format!("{} µs", output.center),
                    output.center == DEFAULT_CENTER,
                ),
            ];
            let number = output.channel + 1;
            let item = item(ItemKind::Output, number, channel(Some(output.channel)))
                .named(&output.name)
                .with(settings);
            let is_used = item.is_used || row.used;
            item.used(is_used)
        });
        std::iter::once(limits).chain(outputs).collect()
    }

    fn curve_items(&self) -> Vec<Item> {
        let items = self.curves.iter().map(|curve| {
            let points = curve.heights.iter().enumerate();
            let points = points.map(|(index, height)| match &curve.positions {
                Some(positions) => {
                    format!("({}, {height})", positions.get(index).unwrap_or(&100))
                }
                None => height.to_string(),
            });
            let points: Vec<_> = points.collect();
            let is_flat = curve.heights.iter().all(|height| *height == 0);
            let settings = vec![
                name(&curve.name),
                setting(
                    "type",
                    "Type",
                    match curve.positions {
                        Some(_) => "Custom",
                        None => "Standard",
                    },
                    curve.positions.is_none(),
                ),
                setting(
                    "count",
                    "Number of points",
                    curve.heights.len().to_string(),
                    curve.heights.len() == 5,
                ),
                tick("smooth", "Smooth", curve.smooth),
                setting("points", "Points", points.join(", "), is_flat),
            ];
            item(ItemKind::Curve, curve.number, format!("CV{}", curve.number))
                .named(&curve.name)
                .with(settings)
                .used(curve.is_used())
        });
        items.collect()
    }

    fn flight_mode_items(&self) -> Vec<Item> {
        let trims = item(ItemKind::TrimLimits, 0_u32, "All trims").with(vec![setting(
            "extended",
            "Extended trims",
            match self.extended_trims {
                true => "Yes, up to 512",
                false => "No, up to 128",
            },
            !self.extended_trims,
        )]);
        let modes = self.flight_modes.iter().map(|mode| {
            let mut settings = vec![name(&mode.name)];
            if mode.number != 0 {
                settings.push(setting(
                    "switch",
                    "Switch",
                    match mode.switch.is_none() {
                        true => NONE.into(),
                        false => self.names.switch_label(&mode.switch),
                    },
                    mode.switch.is_none(),
                ));
            }
            settings.extend([
                setting("fade in", "Fade in", time(mode.fade_in), mode.fade_in == 0),
                setting(
                    "fade out",
                    "Fade out",
                    time(mode.fade_out),
                    mode.fade_out == 0,
                ),
            ]);
            let titles = flight_modes::trim_titles(self.radio);
            let trims = (1_u32..).zip(mode.trims.iter().zip(titles));
            settings.extend(trims.map(|(number, (trim, (title, _)))| {
                let value = match trim.uses {
                    TrimUse::Own => trim.value.to_string(),
                    TrimUse::AddedTo(other) => {
                        format!("{} {:+}", self.flight_mode(other), trim.value)
                    }
                    uses => flight_modes::trim_use(uses, |other| self.flight_mode(other)),
                };
                let is_plain = flight_modes::is_plain(mode.number, trim);
                numbered("trim", number, *title, value, is_plain)
            }));
            settings.extend(self.variables.iter().filter_map(|variable| {
                let value = *variable.values.get(usize::from(mode.number))?;
                let own = u32::from(variable.number) + 1;
                let shown = self.names.number(Numbered::GlobalVariable, own);
                let text = match value {
                    GlobalValue::Of(other) => format!("As in {}", self.flight_mode(other)),
                    value => global_variables::value(variable, value),
                };
                let plain = match mode.number {
                    0 => GlobalValue::Own(0),
                    _ => GlobalValue::Of(0),
                };
                let label = (self.names).label(&SourceKind::GlobalVariable(variable.number).into());
                Some(numbered("variable", shown, label, text, value == plain))
            }));
            item(
                ItemKind::FlightMode,
                mode.number,
                format!("FM{}", mode.number),
            )
            .named(&mode.name)
            .with(settings)
        });
        std::iter::once(trims).chain(modes).collect()
    }

    fn variable_items(&self) -> Vec<Item> {
        let items = self.variables.iter().map(|variable| {
            let format = Format::of_variable(variable);
            let furthest = tx_workshop_model::MAX_GLOBAL_VALUE;
            let settings = vec![
                name(&variable.name),
                setting(
                    "min",
                    "Lowest",
                    format.with_unit(variable.min),
                    variable.min == -furthest,
                ),
                setting(
                    "max",
                    "Highest",
                    format.with_unit(variable.max),
                    variable.max == furthest,
                ),
                setting(
                    "decimals",
                    "Numbers",
                    match variable.one_decimal {
                        true => "One decimal",
                        false => "Whole",
                    },
                    !variable.one_decimal,
                ),
                setting(
                    "unit",
                    "Unit",
                    if variable.percent { "%" } else { NONE },
                    !variable.percent,
                ),
                tick("popup", "Show changes", variable.popup),
            ];
            let number = u32::from(variable.number) + 1;
            let item = item(ItemKind::GlobalVariable, number, format!("GV{number}"))
                .named(&variable.name)
                .with(settings);
            let is_used = item.is_used || global_variables::is_used(variable);
            item.used(is_used)
        });
        items.collect()
    }

    fn logical_switch_items(&self) -> Vec<Item> {
        let items = self.logical_switches.iter().map(|logical| {
            let is_none = logical.condition == Condition::None;
            let function = match &logical.condition {
                Condition::Unknown(name) => format!("Unknown: {name}"),
                known => logical_switches::sign(known, self.words()).to_owned(),
            };
            let settings = vec![
                setting("function", "Function", function, is_none),
                setting(
                    "condition",
                    "On when",
                    logical_switches::condition(&logical.condition, self),
                    is_none,
                ),
                setting(
                    "and",
                    "AND switch",
                    match logical.and_switch.is_none() {
                        true => NONE.into(),
                        false => self.names.switch_label(&logical.and_switch),
                    },
                    logical.and_switch.is_none(),
                ),
                setting("delay", "Delay", time(logical.delay), logical.delay == 0),
                setting(
                    "duration",
                    "Duration",
                    time(logical.duration),
                    logical.duration == 0,
                ),
                tick("keeps", "Keep its state", logical.keeps_state),
            ];
            let number = logical.number;
            item(ItemKind::LogicalSwitch, number, format!("L{number:02}"))
                .with(settings)
                .used(!is_none)
        });
        items.collect()
    }

    fn setup_items(&self) -> Vec<Item> {
        let setup = &self.setup;
        let group = |number: u8, label: &str, settings| Item {
            settings,
            ..item(ItemKind::Setup, number, label)
        };
        let unknown = model_settings::UNKNOWN;
        let step = setup.trim_step;
        let display = setup.trim_display;
        let throttle_trim = setup.throttle_trim;
        let beeps = setup.center_beeps.iter();
        let beeps: Vec<_> = beeps
            .map(|control| self.names.label(&control.clone().into()))
            .collect();
        // Labels have no order in the radio's list.
        let mut labels = setup.labels.clone();
        if self.is_neutral {
            labels.sort_unstable();
        }
        let mut general = vec![
            name(&setup.name),
            setting(
                "labels",
                "Labels",
                match labels.is_empty() {
                    true => NONE.into(),
                    false => labels.join(", "),
                },
                labels.is_empty(),
            ),
        ];
        if self.radio.has_model_pictures() {
            let picture = match setup.picture.as_str() {
                "" => NONE.into(),
                // These radios leave out the only ending that they know.
                own if self.is_neutral && !self.radio.has_colour_screen => format!("{own}.bmp"),
                own => own.to_owned(),
            };
            let is_none = setup.picture.is_empty();
            general.push(setting("picture", "Picture", picture, is_none));
        }
        let throttle = &setup.throttle_source;
        let throttle_is_stick = matches!(
            throttle.kind,
            SourceKind::Stick(Stick::Throttle | Stick::Trigger)
        );
        vec![
            group(model_settings::GENERAL, "Model", general),
            group(
                model_settings::TRIMS,
                "Trims",
                vec![
                    setting(
                        "trim step",
                        "Trim step",
                        step.map_or(unknown, model_settings::trim_step),
                        step == Some(TrimStep::Fine),
                    ),
                    setting(
                        "trim display",
                        "Display trims",
                        display.map_or(unknown, model_settings::trim_display),
                        display == Some(TrimDisplay::Never),
                    ),
                ],
            ),
            group(
                model_settings::THROTTLE,
                "Throttle",
                vec![
                    setting(
                        "throttle source",
                        "Source",
                        self.names.label(throttle),
                        throttle_is_stick,
                    ),
                    tick("throttle reversed", "Reverse", setup.throttle_reversed),
                    tick("idle only", "Trim idle only", setup.trims_idle_only),
                    setting(
                        "throttle trim",
                        "Trim switch",
                        throttle_trim.map_or(unknown, model_settings::stick),
                        matches!(throttle_trim, Some(Stick::Throttle | Stick::Trigger)),
                    ),
                ],
            ),
            group(
                model_settings::OTHER,
                "Other",
                vec![
                    setting(
                        "filter",
                        "ADC filter",
                        (setup.stick_filter).map_or(unknown, model_settings::stick_filter),
                        setup.stick_filter == Some(StickFilter::Radio),
                    ),
                    setting(
                        "centre beeps",
                        "Beep in the middle",
                        match beeps.is_empty() {
                            true => NONE.into(),
                            false => beeps.join(", "),
                        },
                        beeps.is_empty(),
                    ),
                ],
            ),
        ]
    }

    fn check_items(&self) -> Vec<Item> {
        let checks = &self.checks;
        let throttle = match (checks.throttle, checks.has_throttle_place) {
            (false, _) => "Not checked".into(),
            (true, false) => "At idle".into(),
            (true, true) => format!("At {}%", checks.throttle_place),
        };
        let throttle = item(ItemKind::Checks, checks::THROTTLE, "Throttle").with(vec![setting(
            "throttle",
            "Throttle state",
            throttle,
            checks.throttle && !checks.has_throttle_place,
        )]);
        let switches = checks.switches.iter().map(|(switch, at)| {
            let (number, source) = match switch {
                CheckedSwitch::Switch(letter) => (*letter as u32, SourceKind::Switch(*letter)),
                CheckedSwitch::Button(number) => {
                    (100 + u32::from(*number), SourceKind::Button(*number))
                }
            };
            let is_button = matches!(switch, CheckedSwitch::Button(_));
            let value = match at {
                None => "Not checked",
                Some(Position::Down) if is_button => "On",
                Some(_) if is_button => "Off",
                Some(Position::Up) => "Up",
                Some(Position::Middle) => "Middle",
                Some(Position::Down) => "Down",
            };
            let label = self.names.label(&source.into());
            numbered("switch", number, label, value, at.is_none())
        });
        let switches = switches.collect();
        let mode = match checks.knob_checks {
            Some(KnobChecks::Off) => "Off",
            Some(KnobChecks::On) => "On",
            Some(KnobChecks::Automatic) => "Where they were last",
            None => "Unknown",
        };
        let is_off = checks.knob_checks == Some(KnobChecks::Off);
        let mut knobs = vec![setting("knob checks", "Pots & sliders", mode, is_off)];
        knobs.extend(checks.knobs.iter().map(|check| {
            let is_checked = check.is_checked && !is_off;
            let value = match (is_checked, checks.knob_checks) {
                (false, _) => "Not checked".into(),
                (true, Some(KnobChecks::Automatic)) => "Checked".into(),
                (true, _) => format!("At {}%", checks::percent(check.place)),
            };
            let label = self.names.label(&SourceKind::Knob(check.knob).into());
            numbered("knob", check.knob as u32, label, value, !is_checked)
        }));
        let checklist = vec![
            tick("checklist", "Display checklist", checks.shows_checklist),
            tick("boxes", "Interactive checklist", checks.has_boxes),
        ];
        vec![
            throttle,
            item(ItemKind::Checks, checks::SWITCHES, "Switches").with(switches),
            item(ItemKind::Checks, checks::KNOBS, "Pots & sliders").with(knobs),
            item(ItemKind::Checks, checks::CHECKLIST, "Checklist").with(checklist),
        ]
    }

    fn button_items(&self) -> Vec<Item> {
        let items = self.buttons.iter().map(|button| {
            let is_switch = button.switch.is_some();
            let usual = match is_switch {
                true => ButtonKind::Radio,
                false => ButtonKind::TwoPositions,
            };
            let group = buttons::group(button);
            let mut settings = vec![
                name(&button.name),
                setting(
                    "type",
                    "Type",
                    button.kind.map_or("Unknown", buttons::kind),
                    button.kind == Some(usual),
                ),
                setting(
                    "group",
                    "Group",
                    group.map_or(NONE.into(), |group| format!("Group {group}")),
                    group == (!is_switch).then_some(1),
                ),
            ];
            let start = buttons::start_text(button);
            let usual = match (is_switch, button.number) {
                (true, _) => ButtonStart::Previous,
                (_, 1) => ButtonStart::On,
                _ => ButtonStart::Off,
            };
            settings.push(setting(
                "start",
                "At startup",
                start,
                start == "---" || start == buttons::start(usual),
            ));
            for (key, label, colour, usual) in [
                ("on colour", "On colour", button.on_colour, 0xFF_FFFF),
                ("off colour", "Off colour", button.off_colour, 0),
            ] {
                let text = colour.map(|colour| format!("#{colour:06X}"));
                settings.extend(text.map(|text| setting(key, label, text, colour == Some(usual))));
            }
            let label = buttons::label(button.number, self.radio);
            item(ItemKind::Button, button.number, label)
                .named(&button.name)
                .with(settings)
                .used(!matches!(
                    button.kind,
                    Some(ButtonKind::None | ButtonKind::Radio)
                ))
        });
        let groups = (1..=BUTTON_GROUPS).filter_map(|number| {
            let members = buttons::members(self, number);
            if members.is_empty() {
                return None;
            }
            let start = buttons::group_start(&members);
            let always_on = self.always_on[usize::from(number) - 1];
            let settings = vec![
                setting(
                    "start",
                    "At startup",
                    buttons::group_start_text(start, self),
                    // New models have the buttons in group 1, with SW1 on.
                    start
                        == match number {
                            1 => buttons::GroupStart::Button(1),
                            _ => buttons::GroupStart::Off,
                        },
                ),
                setting(
                    "always on",
                    "Always one on",
                    yes_no(always_on),
                    always_on == (number == 1),
                ),
            ];
            let group = item(ItemKind::ButtonGroup, number, format!("Group {number}"));
            Some(Item { settings, ..group })
        });
        items.chain(groups).collect()
    }

    fn transmitter_items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let places = [modules::INTERNAL, modules::EXTERNAL];
        for (number, setup) in places.into_iter().zip(&self.modules) {
            let is_there = setup.place == Module::External
                || setup.kind != ModuleKind::Off
                || !self.radio.internal_modules().is_empty();
            if !is_there {
                continue;
            }
            let is_off = setup.kind == ModuleKind::Off;
            let kind = modules::kind_label(&setup.kind);
            let mut settings = vec![setting("mode", "Mode", kind, is_off)];
            let own = match setup.module_type() {
                Some(_) => setup.settings(&self.hardware),
                None => Vec::new(),
            };
            let mut own: Vec<_> = (own.into_iter())
                .map(|(which, values)| {
                    let (title, _) = modules::titles(which, setup);
                    let (text, is_usual) = match which {
                        ModuleSetting::ArmsWithSwitch if setup.value(which) != Some(0) => {
                            (self.names.switch_label(&setup.arming_switch), false)
                        }
                        ModuleSetting::ArmsWithSwitch => ("By channel 5".into(), true),
                        _ => {
                            let has_usual =
                                matches!(values, SettingValues::OnOff | SettingValues::Range(_));
                            let is_usual = has_usual && setup.value(which) == Some(0);
                            (modules::value_text(which, &values, setup), is_usual)
                        }
                    };
                    (
                        which,
                        numbered("module", which as u32, title, text, is_usual),
                    )
                })
                .collect();
            // What kind of module it is comes first.
            let is_kind = |which: &ModuleSetting| {
                matches!(
                    which,
                    ModuleSetting::Variant | ModuleSetting::Protocol | ModuleSetting::Subtype
                )
            };
            settings.extend((own.extract_if(.., |(which, _)| is_kind(which))).map(|own| own.1));
            if setup.module_type().is_some() {
                settings.push(setting(
                    "channels",
                    "Channels",
                    modules::channel_range(setup.first_channel, setup.channels),
                    false,
                ));
            }
            if setup.receivers().is_some() {
                let receiver = setup.receiver.to_string();
                let is_first = setup.receiver == 0;
                settings.push(setting("receiver", "Receiver number", receiver, is_first));
            }
            if setup.has_failsafe() {
                settings.push(setting(
                    "failsafe",
                    "Failsafe",
                    modules::failsafe_label(setup.failsafe),
                    setup.failsafe == Some(FailsafeMode::NotSet),
                ));
            }
            if setup.registers_receivers() {
                let id = self.registration_id.as_deref();
                let text = id.unwrap_or("None yet");
                settings.push(setting(REGISTRATION, "Registration ID", text, id.is_none()));
            }
            if !setup.registered_receivers.is_empty() {
                let receivers = setup.registered_receivers.join(", ");
                settings.push(setting("receivers", "Receivers", receivers, false));
            }
            settings.extend(own.into_iter().map(|own| own.1));
            let label = modules::place_label(setup.place);
            items.push(Item {
                settings,
                is_used: !is_off,
                ..item(ItemKind::Module, number, label)
            });
        }
        items.extend(
            modules::custom_channels(self)
                .into_iter()
                .filter_map(|own| {
                    let number = u32::try_from(own).ok()?;
                    let position = *self.failsafe_positions.get(number as usize)?;
                    let text = modules::position_text(position);
                    let label = channel(Some(number));
                    let settings = vec![setting("position", "Failsafe", text, false)];
                    let item = item(ItemKind::Failsafe, number + 1, label);
                    Some(Item { settings, ..item })
                }),
        );
        let trainer = &self.trainer;
        let mode = modules::trainer_label(trainer.mode);
        let is_off = trainer.mode == Some(TrainerMode::Off);
        let mut settings = vec![setting("mode", "Mode", mode, is_off)];
        if trainer.mode == Some(TrainerMode::StudentByCable) {
            let channels = modules::channel_range(trainer.first_channel, trainer.channels);
            let polarity = match trainer.is_positive {
                true => "Positive",
                false => "Negative",
            };
            settings.extend([
                setting("channels", "Channels", channels, false),
                setting(
                    "frame",
                    "PPM frame",
                    modules::frame(trainer.frame_length),
                    trainer.frame_length == 0,
                ),
                setting(
                    "pulse",
                    "Pulse",
                    modules::pulse(trainer.delay),
                    trainer.delay == 0,
                ),
                setting("polarity", "Polarity", polarity, !trainer.is_positive),
            ]);
        }
        items.push(item(ItemKind::Trainer, 0_u32, "Trainer").with(settings));
        items
    }

    fn helicopter_item(&self) -> Item {
        let helicopter = &self.helicopter;
        let is_off = helicopter.swashplate == Some(Swashplate::Off);
        let mut settings = vec![
            setting(
                "type",
                "Swash type",
                heli::swash_type(helicopter.swashplate),
                is_off,
            ),
            setting(
                "ring",
                "Swash ring",
                helicopter.ring.to_string(),
                helicopter.ring == 0,
            ),
        ];
        for (number, input) in (0_u32..).zip(&helicopter.inputs) {
            let [source, weight] = heli::titles(input.control);
            let is_none = input.source.is_none();
            let label = self.names.label(&input.source);
            settings.push(numbered("source", number, source, label, is_none));
            let percent = format!("{}%", input.weight);
            settings.push(numbered(
                "weight",
                number,
                weight,
                percent,
                input.weight == 0,
            ));
        }
        item(ItemKind::Helicopter, 0_u32, "Heli")
            .with(settings)
            .used(!is_off)
    }

    fn usb_items(&self) -> Vec<Item> {
        let usb = &self.usb;
        let mode = match usb.mode {
            Some(UsbMode::Radio) => "Global",
            mode => usb::known(&usb::MODES, mode),
        };
        let mut settings = vec![
            setting("mode", "USB mode", mode, usb.mode == Some(UsbMode::Radio)),
            setting(
                "joystick",
                "Joystick mode",
                match usb.has_roles {
                    true => "Advanced",
                    false => "Classic",
                },
                !usb.has_roles,
            ),
        ];
        let mut items = Vec::new();
        if usb.has_roles {
            settings.extend([
                setting(
                    "kind",
                    "Interface mode",
                    usb::known(&usb::KINDS, usb.kind),
                    usb.kind == Some(JoystickKind::Joystick),
                ),
                setting(
                    "circles",
                    "Circular cutout",
                    usb::known(&usb::CUTOUTS, usb.circles),
                    usb.circles == Some(JoystickCircles::None),
                ),
            ]);
            items.extend(usb.channels.iter().map(|each| {
                let is_none = each.role == JoystickRole::None;
                let settings = vec![
                    setting("role", "Mode", usb::role(&each.role), is_none),
                    tick("inverted", "Inverted", each.is_inverted),
                ];
                let index = u32::from(each.channel);
                item(ItemKind::UsbChannel, index + 1, channel(Some(index)))
                    .with(settings)
                    .used(!is_none)
            }));
        }
        items.insert(0, item(ItemKind::Usb, 0_u32, "USB joystick").with(settings));
        items
    }

    fn pages_item(&self) -> Item {
        let settings = self.pages.iter().map(|(page, choice)| {
            let value = match choice {
                PageChoice::Radio => "Global",
                PageChoice::Show => "On",
                PageChoice::Hide => "Off",
            };
            numbered(
                "page",
                *page as u32,
                features::page_name(*page),
                value,
                *choice == PageChoice::Radio,
            )
        });
        item(ItemKind::Pages, 0_u32, "Enabled features").with(settings.collect())
    }

    fn script_items(&self) -> Vec<Item> {
        let items = self.scripts.iter().map(|script| {
            let file = match script.state {
                ScriptState::Unused => NONE.into(),
                ScriptState::NoFile => format!("{} (not on the card)", script.file),
                ScriptState::Faulty => format!("{} (has a mistake)", script.file),
                ScriptState::Unclear | ScriptState::Known => script.file.clone(),
            };
            let is_unused = script.state == ScriptState::Unused;
            let mut settings = vec![setting("file", "File", file, is_unused), name(&script.name)];
            let inputs = script.inputs.iter().enumerate();
            let inputs = inputs.filter(|(_, input)| {
                script.state == ScriptState::Known || mixer_scripts::is_set(input)
            });
            settings.extend(inputs.map(|(index, input)| {
                numbered(
                    "input",
                    index as u32 + 1,
                    mixer_scripts::input_name(input, index),
                    mixer_scripts::input_value(input, self),
                    !mixer_scripts::is_set(input),
                )
            }));
            let number = mixer_scripts::row_number(script);
            item(ItemKind::Script, number, mixer_scripts::title(script))
                .named(&script.name)
                .with(settings)
                .used(!is_unused)
        });
        items.collect()
    }

    fn main_screen_items(&self) -> Vec<Item> {
        let screens = (1_u32..).zip(&self.main_screens).map(|(number, screen)| {
            let layout = main_screens::layout_name(screen.layout);
            let is_usual_layout = screen.layout == Some(ScreenLayout::TwoAndOne);
            let shown = ScreenBar::ALL.into_iter();
            let shown = shown.filter(|bar| main_screens::is_on(screen, *bar));
            let shown: Vec<_> = shown
                .map(|bar| main_screens::bar_name(bar).to_owned())
                .collect();
            let mut settings = vec![
                setting("layout", "Layout", layout, is_usual_layout),
                setting(
                    "show",
                    "Show",
                    match shown.is_empty() {
                        true => NONE.into(),
                        false => shown.join(", "),
                    },
                    shown.len() == ScreenBar::ALL.len() - 1 && !screen.options.is_mirrored,
                ),
            ];
            let panels = (1_u32..).zip(&screen.options.panels);
            settings.extend(panels.map(|(place, panel)| {
                let label = match (place, screen.options.panels.len()) {
                    (_, 1) => "Background colour".into(),
                    (1, 2) => "Left background".into(),
                    (2, 2) => "Right background".into(),
                    _ => format!("Background {place}"),
                };
                let value = match panel.is_on {
                    true => panel.colour.label(),
                    false => NONE.into(),
                };
                numbered("background", place, label, value, !panel.is_on)
            }));
            let widgets = (1_u32..).zip(&screen.widgets);
            settings.extend(widgets.map(|(place, widget)| {
                let text = main_screens::widget_details(widget.as_ref(), self);
                let label = format!("Widget {place}");
                numbered("widget", place, label, text, widget.is_none())
            }));
            if screen.hidden_widgets > 0 {
                settings.push(setting(
                    "hidden widgets",
                    "Hidden widgets",
                    screen.hidden_widgets.to_string(),
                    false,
                ));
            }
            Item {
                settings,
                is_used: screen.is_shown,
                ..item(ItemKind::MainScreen, number, format!("Screen {number}"))
            }
        });
        let places = (1_u32..).zip(&self.top_bar).map(|(number, place)| {
            let text = main_screens::widget_details(place.widget.as_ref(), self);
            let text = match place.size {
                1 => text,
                size => format!("{text}, over {size} places"),
            };
            let label = format!("Place {number}");
            numbered("widget", number, label, text, place.widget.is_none())
        });
        let places: Vec<_> = places.collect();
        let top =
            (!places.is_empty()).then(|| item(ItemKind::TopBar, 0_u32, "Top bar").with(places));
        screens.chain(top).collect()
    }

    fn telemetry_screen_items(&self) -> Vec<Item> {
        let screens = (1_u32..).zip(&self.telemetry_screens);
        let items = screens.map(|(number, screen)| {
            let is_none = *screen == TelemetryScreen::None;
            let kind = telemetry_screens::kind_name(screen.kind());
            let mut settings = vec![setting("type", "Type", kind, is_none)];
            match screen {
                TelemetryScreen::Values(lines) => {
                    settings.extend((1_u32..).zip(lines).map(|(line, sources)| {
                        let sources = sources.iter().filter(|source| !source.is_none());
                        let sources: Vec<_> =
                            sources.map(|source| self.names.label(source)).collect();
                        let text = match sources.is_empty() {
                            true => NONE.into(),
                            false => sources.join(", "),
                        };
                        let label = format!("Line {line}");
                        numbered("line", line, label, text, sources.is_empty())
                    }));
                }
                TelemetryScreen::Bars(bars) => {
                    settings.extend((1_u32..).zip(bars).map(|(line, bar)| {
                        let is_empty = bar.source.is_none();
                        let text = match is_empty {
                            true => NONE.into(),
                            false => telemetry_screens::bar_text(bar, self),
                        };
                        numbered("line", line, format!("Bar {line}"), text, is_empty)
                    }));
                }
                TelemetryScreen::Script(file) => {
                    settings.push(setting("script", "Script", file, file.is_empty()));
                }
                _ => {}
            }
            item(
                ItemKind::TelemetryScreen,
                number,
                format!("Screen {number}"),
            )
            .with(settings)
        });
        items.collect()
    }

    fn telemetry_items(&self) -> Vec<Item> {
        let sensors = self.sensors.iter().map(|sensor| {
            let mut settings = vec![
                name(&sensor.name),
                setting("value", "Value", telemetry::value(sensor, self), false),
                setting(
                    "unit",
                    "Unit",
                    match sensor.unit {
                        Some(Unit::None) => NONE,
                        unit => telemetry::unit_name(unit),
                    },
                    sensor.unit == Some(Unit::None),
                ),
                setting(
                    "precision",
                    "Decimals",
                    sensor.precision.to_string(),
                    sensor.precision == 0,
                ),
            ];
            if let SensorKind::Received { ratio, offset, .. } = sensor.kind {
                let (first, second) = telemetry::ratio_titles(sensor);
                let offset_text = telemetry::offset_format(sensor).text(offset);
                settings.extend([
                    setting("ratio", first, ratio.to_string(), ratio == 0),
                    setting("offset", second, offset_text, offset == 0),
                ]);
            }
            settings.extend([
                tick("zero", "Auto Offset", sensor.starts_at_zero),
                tick("positive", "Positive", sensor.only_positive),
                tick("filter", "Filter", sensor.is_smoothed),
                tick("persistent", "Persistent", sensor.keeps_value),
                tick("logs", "Logs", sensor.is_logged),
            ]);
            let number = sensor.number;
            Item {
                settings,
                ..item(ItemKind::Sensor, number, format!("Sensor {number}"))
            }
            .named(&sensor.name)
        });
        let setup = &self.telemetry;
        let mut alarms = vec![setting(
            "alarms",
            "Telemetry alarms",
            match setup.has_alarms {
                true => "On",
                false => "Off",
            },
            setup.has_alarms,
        )];
        if setup.has_alarms {
            let (low, critical) = (setup.low_alarm, setup.critical_alarm);
            alarms.extend([
                setting("low alarm", "Low alarm", low.to_string(), low == 45),
                setting(
                    "critical alarm",
                    "Critical alarm",
                    critical.to_string(),
                    critical == 42,
                ),
            ]);
        }
        let climb = &setup.climb_tones;
        let sensor = climb.sensor;
        let source = sensor.map_or(NONE.into(), |sensor| telemetry::sensor_name(sensor, self));
        let mut vario = vec![setting("source", "Source", source, sensor.is_none())];
        if sensor.is_some() {
            let tenths = Format::Decimals(1, "");
            let speed = |tenths: String| format!("{tenths} m/s");
            vario.extend([
                setting(
                    "range",
                    "Range",
                    speed(format!("{} to {}", climb.lowest, climb.highest)),
                    (climb.lowest, climb.highest) == (-10, 10),
                ),
                setting(
                    "centre",
                    "Center",
                    speed(format!(
                        "{} to {}",
                        tenths.text(climb.center_lowest),
                        tenths.text(climb.center_highest)
                    )),
                    (climb.center_lowest, climb.center_highest) == (-5, 5),
                ),
                setting(
                    "centre tone",
                    "In the center",
                    match climb.is_center_silent {
                        true => "Silent",
                        false => "Tone",
                    },
                    !climb.is_center_silent,
                ),
            ]);
        }
        let instances = vec![
            tick("ids", "Show instance ID", setup.shows_instances),
            tick("ignore", "Ignore instances", setup.ignores_instances),
        ];
        let group = |number: u8, label: &str, settings| {
            item(ItemKind::Telemetry, number, label).with(settings)
        };
        let groups = [
            group(telemetry::ALARMS, "Signal alarms", alarms),
            group(telemetry::CLIMB, "Variometer", vario),
            group(telemetry::LIST, "Instances", instances),
        ];
        sensors.chain(groups).collect()
    }
}

fn timer(timer: &Timer, model: &Described) -> Item {
    let usual_countdown = timer.countdown_sound == Some(CountdownSound::Silent);
    let countdown = match timer.countdown_sound {
        Some(sound) => timers::sound(sound, timer.also_vibrates),
        None => "Unknown".into(),
    };
    let from = timer.countdown_start;
    let settings = vec![
        name(&timer.name),
        setting(
            "mode",
            "Mode",
            timers::mode_text(timer),
            timer.mode == Some(TimerMode::Off),
        ),
        setting(
            "switch",
            "Switch",
            match timer.switch.is_none() {
                true => NONE.into(),
                false => model.names.switch_label(&timer.switch),
            },
            timer.switch.is_none(),
        ),
        setting(
            "start",
            "Start",
            timers::time(timer.start),
            timer.start == 0,
        ),
        setting(
            "direction",
            "Direction",
            match timer.shows_elapsed {
                true => "Show Elapsed",
                false => "Show Remain",
            },
            !timer.shows_elapsed,
        ),
        setting(
            "countdown",
            "Countdown",
            countdown,
            usual_countdown && !timer.also_vibrates,
        ),
        setting(
            "countdown from",
            "Countdown from",
            from.map_or("Unknown".into(), |from| format!("{from} s")),
            from == Some(20),
        ),
        tick("minutes", "Minute call", timer.announces_minutes),
        setting(
            "persistent",
            "Persistent",
            timer.memory.map_or("Unknown", timers::memory),
            timer.memory == Some(TimerMemory::None),
        ),
        Setting {
            is_stored: true,
            ..setting(
                "stored",
                "Stored time",
                timers::time(timer.stored),
                timer.stored == 0,
            )
        },
    ];
    let is_used = timer.mode != Some(TimerMode::Off) || !timer.name.is_empty();
    item(
        ItemKind::Timer,
        timer.number,
        format!("Timer {}", timer.number),
    )
    .named(&timer.name)
    .with(settings)
    .used(is_used)
}

/// A special function of the model, or a global one of the radio with another
/// label.
pub(crate) fn special_function(special: &SpecialFunction, label: &str, model: &Described) -> Item {
    let action = &special.action;
    let is_used = *action != tx_workshop_model::Action::None;
    let (function, _) = special_functions::function(action, model.words());
    let function = match action {
        tx_workshop_model::Action::Unknown { function, .. } => format!("Unknown: {function}"),
        _ => function.into(),
    };
    let mut settings = vec![
        setting(
            "switch",
            "On when",
            match special.switch.is_none() {
                true => NONE.into(),
                false => model.names.switch_label(&special.switch),
            },
            special.switch.is_none(),
        ),
        setting("function", "Function", function, !is_used),
        setting(
            "value",
            "Value",
            special_functions::settings(action, model),
            !is_used,
        ),
    ];
    if let Some(repeat) = special_functions::repeat_of(action) {
        let text = special_functions::repeat(repeat);
        settings.push(setting("repeat", "Repeat", text, repeat == Repeat::Once));
    }
    let is_on = special.enabled || !special_functions::is_known(action);
    settings.push(setting("enabled", "Turned on", yes_no(is_on), is_on));
    let number = special.number;
    item(
        ItemKind::SpecialFunction,
        number,
        format!("{label}{number}"),
    )
    .with(settings)
    .used(is_used)
}
