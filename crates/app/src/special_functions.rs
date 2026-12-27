// SPDX-License-Identifier: GPL-3.0-or-later

//! The Special functions screen.

use std::rc::Rc;

use tx_workshop_model::{
    Action, Adjustment, CHANNELS, MAX_FILE_NAME_BYTES, MAX_HAPTIC_PATTERN, Model, Module, Part,
    PlainAction, RadioType, Reading, Repeat, ResetTarget, Sound, Source, SourceKind,
    SpecialFunction, SpecialFunctionEdit, TrainerControl,
};

use crate::buttons;
use crate::describe::{self, Described};
use crate::document::Document;
use crate::entry_form::{self, Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};
use crate::number::{self, Format};

pub static PAGE: Page = Page {
    part: Part::SpecialFunctions,
    id: "special-function",
    columns: &[
        ("Number", 68.),
        ("Switch", 104.),
        ("Function", 0.),
        ("Repeat", 80.),
        ("On", 40.),
    ],
    heading,
    rows,
    form,
    add: None,
};

/// The radio's own functions, which work with every model.
pub static GLOBAL_PAGE: Page = Page {
    id: "global-function",
    add: None,
    ..PAGE
};

/// The most screens that any model can have.
const MOST_SCREENS: u8 = 10;

/// The names are the ones that the radio shows.
fn plain(action: PlainAction) -> &'static str {
    match action {
        PlainAction::InstantTrim => "Instant Trim",
        PlainAction::PauseMusic => "BgMusic ||",
        PlainAction::Vario => "Vario",
        PlainAction::Screenshot => "Screenshot",
        PlainAction::RacingMode => "Racing Mode",
        PlainAction::DisableTouch => "No Touch",
        PlainAction::DisableKeys => "No Keys",
        PlainAction::DisableAmplifier => "Audio Amp Off",
        PlainAction::RangeCheck => "Range Check",
        PlainAction::Bind => "Module Bind",
        PlainAction::Test => "Test",
    }
}

fn sound(sound: Sound) -> &'static str {
    match sound {
        Sound::Beep1 => "Beep1",
        Sound::Beep2 => "Beep2",
        Sound::Beep3 => "Beep3",
        Sound::Warning1 => "Warn1",
        Sound::Warning2 => "Warn2",
        Sound::Cheep => "Cheep",
        Sound::Ratata => "Ratata",
        Sound::Tick => "Tick",
        Sound::Siren => "Siren",
        Sound::Ring => "Ring",
        Sound::SciFi => "SciFi",
        Sound::Robot => "Robot",
        Sound::Chirp => "Chirp",
        Sound::Tada => "Tada",
        Sound::Crickets => "Crickt",
        Sound::Alarm => "AlmClk",
    }
}

/// The radios that call their backlight this.
const BRIGHTNESS: [&str; 9] = [
    "bumblebee",
    "gx12",
    "n14",
    "t14",
    "t20",
    "t20v2",
    "tpros",
    "tprov2",
    "v14",
];

/// The function by the name that the radio shows, and what that means if the
/// name doesn't say it.
fn function(action: &Action, radio: &RadioType) -> (&'static str, &'static str) {
    // Some names are shorter where the screen is.
    let is_narrow = radio.screen.0 < 200;
    match action {
        Action::None => ("---", "choose a function"),
        Action::Plain(action) => {
            let more = match action {
                PlainAction::PauseMusic => "pause the music",
                _ => "",
            };
            (plain(*action), more)
        }
        Action::OverrideChannel { .. } if is_narrow => ("Overr.", "override a channel"),
        Action::PlayTrack { .. } if is_narrow => ("Ply Trk", "play a track"),
        Action::PlayValue { .. } if is_narrow => ("Play Val", "play a value"),
        Action::RunScript { .. } if is_narrow => ("Lua", "a script"),
        Action::OverrideChannel { .. } => ("Override", "a channel"),
        Action::Trainer(_) => ("Trainer", ""),
        Action::Reset(_) => ("Reset", ""),
        Action::SetTimer { .. } => ("Set", "a timer"),
        Action::AdjustVariable { .. } => ("Adjust", "a global variable"),
        Action::Volume(_) => ("Volume", ""),
        Action::Backlight(_) if BRIGHTNESS.contains(&radio.board) => ("Brightness", ""),
        Action::Backlight(_) => ("Backlight", ""),
        Action::SetFailsafe(_) => ("Set Failsafe", ""),
        Action::PlaySound { .. } => ("Play Sound", ""),
        Action::PlayTrack { .. } => ("Play Track", ""),
        Action::PlayValue { .. } => ("Play Value", ""),
        Action::PlayMusic { .. } => ("BgMusic", "background music"),
        Action::RunScript { .. } => ("Lua Script", ""),
        Action::RunLights { .. } => ("RGB leds", "a light script"),
        Action::Haptic { .. } => ("Haptic", ""),
        Action::Log { .. } => ("SD Logs", ""),
        Action::ShowScreen { .. } if !radio.has_colour_screen => ("Set Screen", ""),
        Action::ShowScreen { .. } => ("Set Main Screen", ""),
        Action::PressButton { .. } => ("Push CS", "press a button"),
        _ => ("Unknown", ""),
    }
}

/// The function, for the list to choose it from.
fn function_label(action: &Action, radio: &RadioType) -> String {
    match (action, function(action, radio)) {
        (Action::Unknown { function, .. }, _) => format!("Unknown: {function}"),
        (_, (name, "")) => name.into(),
        (_, (name, more)) => format!("{name} ({more})"),
    }
}

fn module(module: Module) -> &'static str {
    match module {
        Module::Internal => "Internal module",
        Module::External => "External module",
    }
}

fn trainer(control: TrainerControl, model: &Described) -> String {
    match control {
        TrainerControl::AllSticks => "Axis (all sticks)".into(),
        TrainerControl::Stick(stick) => model.names.label(&SourceKind::Stick(stick).into()),
        TrainerControl::Channels => "Chans (channels)".into(),
    }
}

fn sensor(number: u8, model: &Described) -> String {
    let kind = SourceKind::Telemetry {
        sensor: number,
        reading: Reading::Now,
    };
    model.names.label(&kind.into())
}

fn reset_target(target: ResetTarget, model: &Described) -> String {
    match target {
        ResetTarget::Timer(number) => timer(number, model),
        ResetTarget::Flight => "Flight (timers and telemetry)".into(),
        ResetTarget::Telemetry => "Telemetry".into(),
        ResetTarget::Trims => "Trims".into(),
        ResetTarget::Sensor(number) => sensor(number, model),
    }
}

fn timer(number: u8, model: &Described) -> String {
    model.names.label(&SourceKind::Timer(number).into())
}

fn variable(number: u8, model: &Described) -> String {
    model
        .names
        .label(&SourceKind::GlobalVariable(number).into())
}

fn format_of(number: u8, model: &Described) -> Format {
    Format::of_source(&SourceKind::GlobalVariable(number).into(), model)
}

fn repeat(repeat: Repeat) -> String {
    match repeat {
        Repeat::Once => "1x".into(),
        Repeat::OnceNotAtStart => "!1x".into(),
        Repeat::Every(seconds) => format!("Every {seconds} s"),
    }
}

/// How often the action is done, if it has that setting.
fn repeat_of(action: &Action) -> Option<Repeat> {
    match action {
        Action::PlaySound { repeat, .. }
        | Action::PlayTrack { repeat, .. }
        | Action::PlayValue { repeat, .. }
        | Action::Haptic { repeat, .. }
        | Action::ShowScreen { repeat, .. } => Some(*repeat),
        _ => None,
    }
}

fn with_repeat(action: &Action, new: Repeat) -> Action {
    let mut action = action.clone();
    if let Action::PlaySound { repeat, .. }
    | Action::PlayTrack { repeat, .. }
    | Action::PlayValue { repeat, .. }
    | Action::Haptic { repeat, .. }
    | Action::ShowScreen { repeat, .. } = &mut action
    {
        *repeat = new;
    }
    action
}

/// What the function does, starting with the radio's name for it.
pub fn action(action: &Action, model: &Described) -> String {
    let source = |source: &Source| match source.is_none() {
        true => "---".to_owned(),
        false => model.names.label(source),
    };
    let file = |file: &str| match file {
        "" => "---".to_owned(),
        file => format!("“{file}”"),
    };
    let script = |name: &str, keep_running: bool| match keep_running {
        true => file(name),
        false => format!("{} once", file(name)),
    };
    let tenths = |tenths: u8| number::seconds(tenths.into());
    let settings = match action {
        Action::None => return "---".into(),
        Action::Unknown { function, values } => return format!("Unknown: {function} {values}"),
        Action::OverrideChannel { channel, percent } => {
            let channel = describe::channel(Some((*channel).into()));
            format!("{channel} with {percent}%")
        }
        Action::Trainer(control) => trainer(*control, model),
        Action::Reset(target) => reset_target(*target, model),
        Action::SetTimer {
            timer: number,
            seconds,
        } => {
            let seconds = i32::try_from(*seconds).unwrap_or(i32::MAX);
            let time = Format::Seconds.text(seconds);
            format!("{} to {time}", timer(*number, model))
        }
        Action::AdjustVariable {
            variable: number,
            adjustment,
        } => {
            let format = format_of(*number, model);
            let name = variable(*number, model);
            match adjustment {
                Adjustment::Value(value) => format!("{name} to {}", format.with_unit(*value)),
                Adjustment::Percent(from) => format!("{name} to {} in percent", source(from)),
                Adjustment::Raw(from) => format!("{name} to {} up to 1024", source(from)),
                Adjustment::Variable { number, inverted } => {
                    let kind = SourceKind::GlobalVariable(*number);
                    let from = Source {
                        inverted: *inverted,
                        kind,
                    };
                    format!("{name} to {}", source(&from))
                }
                Adjustment::Step(step) => {
                    let way = if *step < 0 { "down" } else { "up" };
                    let size = format.with_unit(step.saturating_abs());
                    format!("{name} {way} by {size}")
                }
            }
        }
        Action::Volume(from) | Action::Backlight(from) => format!("from {}", source(from)),
        Action::SetFailsafe(which) => module(*which).into(),
        Action::PlaySound { sound: which, .. } => sound(*which).into(),
        Action::PlayTrack { file: name, .. } | Action::PlayMusic { file: name } => file(name),
        Action::PlayValue { source: from, .. } => source(from),
        Action::RunScript {
            file: name,
            keep_running,
        }
        | Action::RunLights {
            file: name,
            keep_running,
        } => script(name, *keep_running),
        Action::Haptic { pattern, .. } => format!("pattern {pattern}"),
        Action::Log { interval } => format!("every {} s", tenths(*interval)),
        Action::ShowScreen { screen, .. } => screen.to_string(),
        Action::PressButton {
            button,
            tenths: time,
        } => format!(
            "{} for {} s",
            buttons::label(*button, model.radio),
            tenths(*time)
        ),
        _ => String::new(),
    };
    let (name, _) = function(action, model.radio);
    match settings.as_str() {
        "" => name.into(),
        settings => format!("{name}: {settings}"),
    }
}

pub fn summary(special: &SpecialFunction, model: &Described) -> String {
    let mut parts = vec![action(&special.action, model)];
    if !special.switch.is_none() {
        let switch = model.names.switch_label(&special.switch);
        parts.push(format!("when {switch}"));
    }
    if let Some(how) = repeat_of(&special.action) {
        parts.push(repeat(how).to_lowercase());
    }
    if is_known(&special.action) && !special.enabled {
        parts.push("turned off".into());
    }
    parts.join(", ")
}

fn is_known(action: &Action) -> bool {
    !matches!(action, Action::None | Action::Unknown { .. })
}

fn warnings(special: &SpecialFunction, document: &Document) -> Vec<String> {
    let model = document.described();
    let action = &special.action;
    let mut warnings = Vec::new();
    let source = match action {
        Action::Volume(source)
        | Action::Backlight(source)
        | Action::PlayValue { source, .. }
        | Action::AdjustVariable {
            adjustment: Adjustment::Percent(source) | Adjustment::Raw(source),
            ..
        } => Some(source),
        _ => None,
    };
    if source.is_some_and(Source::is_none) {
        warnings.push("Choose a source.".into());
    }
    if let Action::Unknown { function, .. } = action {
        warnings.push(format!(
            "The app doesn't know the function {function}, or its values. If the radio doesn't \
             either, it turns this into an override of a channel, which can be on. Don't run or \
             copy this model to a radio before you have changed or cleared it."
        ));
    }
    if let Action::PlayTrack { file, .. }
    | Action::PlayMusic { file }
    | Action::RunScript { file, .. }
    | Action::RunLights { file, .. } = action
        && file.is_empty()
    {
        warnings.push("Type the name of a file.".into());
    }
    match (special.is_used(), special.switch.is_none()) {
        (true, true) => warnings.push(
            match document.is_global() {
                true => {
                    "Choose a switch. Without one, the radio removes this the next time it \
                     saves its settings."
                }
                false => {
                    "Choose a switch. Without one, the radio removes this the next time it \
                     saves the model."
                }
            }
            .into(),
        ),
        (false, false) => warnings.push("Choose a function.".into()),
        _ => {}
    }
    let sources: Vec<_> = source.into_iter().collect();
    let missing = describe::missing(&sources, &[&special.switch], model.radio);
    warnings.extend(form::missing(&missing, model.radio));
    warnings
}

fn heading(document: &Document) -> String {
    let functions = &document.described().special_functions;
    let used = functions.iter().filter(|special| special.is_used()).count();
    let kind = match document.is_global() {
        true => "global",
        false => "special",
    };
    format!("{used} of {} {kind} functions used", functions.len())
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let functions = model.special_functions.iter();
    functions
        .map(|special| {
            let short = if document.is_global() { "GF" } else { "SF" };
            let title = format!("{short}{}", special.number);
            let known = is_known(&special.action);
            Row {
                number: special.number,
                summary: format!("{title}: {}", summary(special, model)),
                cells: vec![
                    title,
                    match special.switch.is_none() {
                        true => "---".into(),
                        false => model.names.switch_label(&special.switch),
                    },
                    action(&special.action, model),
                    repeat_of(&special.action).map_or_else(String::new, repeat),
                    match (known, special.enabled) {
                        (false, _) => "",
                        (true, true) => "Yes",
                        (true, false) => "No",
                    }
                    .into(),
                ],
                tags: Vec::new(),
                warnings: warnings(special, document),
                curve: None,
                used: special.is_used() && (special.enabled || !known),
            }
        })
        .collect()
}

/// One action for each function, except that the current function has the
/// current action.
fn choices(now: &Action, document: &Document) -> Vec<Choice<Action>> {
    let model = document.described();
    let once = Repeat::Once;
    let limits = (model.variables.first()).map_or(0..=0, |variable| variable.limits());
    let mut all = vec![
        Action::OverrideChannel {
            channel: 0,
            percent: 0,
        },
        Action::Trainer(TrainerControl::AllSticks),
        Action::Plain(PlainAction::InstantTrim),
        Action::Reset(ResetTarget::Timer(1)),
        Action::SetTimer {
            timer: 1,
            seconds: 0,
        },
        Action::AdjustVariable {
            variable: 0,
            adjustment: Adjustment::Value(0.clamp(*limits.start(), *limits.end())),
        },
        Action::Volume(Source::NONE),
        Action::SetFailsafe(Module::Internal),
        Action::PlaySound {
            sound: Sound::Beep1,
            repeat: once,
        },
        Action::PlayTrack {
            file: String::new(),
            repeat: once,
        },
        Action::PlayValue {
            source: Source::NONE,
            repeat: once,
        },
        Action::PlayMusic {
            file: String::new(),
        },
        Action::RunScript {
            file: String::new(),
            keep_running: true,
        },
        Action::RunLights {
            file: String::new(),
            keep_running: true,
        },
        Action::Haptic {
            pattern: 0,
            repeat: once,
        },
        Action::Log { interval: 10 },
        Action::Backlight(Source::NONE),
        Action::ShowScreen {
            screen: 1,
            repeat: once,
        },
        Action::PressButton {
            button: 1,
            tenths: 5,
        },
    ];
    let others = PlainAction::ALL.iter().copied();
    let others = others.filter(|action| *action != PlainAction::InstantTrim);
    all.extend(others.map(Action::Plain));
    all.retain(|action| match document.is_global() {
        true => model.hardware.offers_globally(action),
        false => model.hardware.offers(action),
    });
    let choices = all.into_iter().map(|action| {
        let name = function_label(&action, model.radio);
        match name == function_label(now, model.radio) {
            true => Choice::new(name, now.clone()),
            false => Choice::new(name, action),
        }
    });
    let mut choices: Vec<_> = choices.collect();
    choices.sort_by_key(|choice| choice.label.to_lowercase());
    form::with_current(choices, now.clone(), || function_label(now, model.radio))
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let radio = model.radio;
    let index = usize::from(number).checked_sub(1);
    let Some(special) = index.and_then(|index| model.special_functions.get(index)) else {
        return Layout::default();
    };
    let edit =
        move |edit| move |model: &mut Model| model.edit_special_function(number, edit, radio);
    let set = move |action| edit(SpecialFunctionEdit::Action(action));
    let now = &special.action;

    let change = move |switch| edit(SpecialFunctionEdit::Switch(switch));
    let mut switch = Control::function_switch(
        "Switch",
        document,
        "Choose a switch",
        &special.switch,
        change,
    );
    if !special.switch.is_none() {
        // The radio drops one without a switch, so there is no way back to it.
        switch.leave_out("Choose a switch");
    }
    let mut first = vec![
        switch,
        Control::choose("Function", choices(now, document), now, set).wide(),
    ];
    if is_known(now) {
        first.push(Control::check(
            "This function",
            "On",
            special.enabled,
            move |on| edit(SpecialFunctionEdit::Enabled(on)),
        ));
    }
    let mut rows = vec![
        first,
        settings(document, now, Rc::new(move |action| Box::new(set(action)))),
    ];
    if let Some(how) = repeat_of(now) {
        let every = match how {
            Repeat::Every(_) => how,
            _ => Repeat::Every(5),
        };
        let ways = [
            ("1x (once)", Repeat::Once),
            ("!1x (once, not at start)", Repeat::OnceNotAtStart),
            ("Again and again", every),
        ];
        let ways = ways.map(|(label, way)| Choice::new(label, way)).to_vec();
        let action = now.clone();
        let mut controls = vec![Control::choose("Repeat", ways, &how, move |how| {
            set(with_repeat(&action, how))
        })];
        if let Repeat::Every(seconds) = how {
            let action = now.clone();
            controls.push(Control::text(
                "Every",
                seconds.to_string(),
                "s",
                move |text| {
                    let seconds = whole(text)?;
                    Ok(set(with_repeat(&action, Repeat::Every(seconds))))
                },
            ));
        }
        rows.push(controls);
    }
    rows.retain(|row| !row.is_empty());

    let mut notes = Vec::new();
    notes.extend(note(now).map(str::to_owned));
    notes.extend(warnings(special, document));
    Layout {
        rows,
        notes,
        drawing: None,
        buttons: vec![entry_form::Action::new(
            "Clear",
            "Removes this function. The others keep their numbers.",
            !special.is_used() && special.switch.is_none(),
            move || move |model: &mut Model| model.clear_special_function(number),
        )],
    }
}

fn whole<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    (text.trim().parse()).map_err(|_| "Type a whole number that isn't below 0".to_owned())
}

/// What a person needs to know to choose the settings.
fn note(action: &Action) -> Option<&'static str> {
    Some(match action {
        Action::OverrideChannel { .. } => {
            "If several of these are on for one channel, the last one wins."
        }
        Action::Plain(PlainAction::InstantTrim) => {
            "Copies the stick positions into the trims, except for throttle. It only works for \
             sticks that are used through an input."
        }
        Action::Plain(PlainAction::DisableKeys) => {
            "This only works when the radio's key lock setting is on."
        }
        Action::PlayTrack { .. } | Action::PlayMusic { .. } => {
            "The name of a .wav file in the folder of the radio's language, such as SOUNDS/en, \
             without the .wav."
        }
        Action::RunScript { .. } => "The name of a script in SCRIPTS/FUNCTIONS.",
        Action::RunLights { .. } => "The name of a script in SCRIPTS/RGBLED.",
        Action::AdjustVariable { .. } => "The result stays within the variable's limits.",
        _ => return None,
    })
}

type Set = Rc<dyn Fn(Action) -> entry_form::Change>;

/// The settings that only this kind of action has.
fn settings(document: &Document, now: &Action, set: Set) -> Vec<Control> {
    let model = document.described();
    let numbers = |from: u8, to: u8, label: &dyn Fn(u8) -> String| -> Vec<Choice<u8>> {
        (from..=to)
            .map(|number| Choice::new(label(number), number))
            .collect()
    };
    let shown =
        |choices: Vec<Choice<u8>>, now: u8| form::with_current(choices, now, || now.to_string());
    let source = |now: &Source, make: Box<dyn Fn(Source) -> Action>| {
        let set = set.clone();
        Control::source("Source", document, now, move |source| set(make(source)))
    };
    let file = |now: &str, make: Box<dyn Fn(String) -> Action>| {
        let set = set.clone();
        Control::name("File", now, MAX_FILE_NAME_BYTES, move |name| {
            set(make(name.trim().to_owned()))
        })
    };
    let script = |now: bool, make: Box<dyn Fn(bool) -> Action>| {
        let set = set.clone();
        let ways = vec![
            Choice::new("As long as the switch is on", true),
            Choice::new("Once", false),
        ];
        Control::choose("Runs", ways, &now, move |keep| set(make(keep)))
    };
    let seconds = |title, now: u8, make: Box<dyn Fn(u8) -> Action>| {
        let set = set.clone();
        Control::text(title, number::seconds(now.into()), "s", move |text| {
            let tenths = u8::try_from(number::to_tenths(text)?);
            let tenths = tenths.map_err(|_| "The longest time is 25.5 seconds".to_owned())?;
            Ok(set(make(tenths)))
        })
    };
    match now.clone() {
        Action::OverrideChannel { channel, percent } => {
            let last = (CHANNELS - 1) as u8;
            let channels = numbers(0, last, &|n| document.channel_label(n.into()));
            let set_percent = set.clone();
            vec![
                Control::choose("Channel", shown(channels, channel), &channel, {
                    let set = set.clone();
                    move |channel| set(Action::OverrideChannel { channel, percent })
                }),
                Control::text("Value", percent.to_string(), "%", move |text| {
                    let percent = Format::Whole("%").parse(text)?;
                    Ok(set_percent(Action::OverrideChannel { channel, percent }))
                }),
            ]
        }
        Action::Trainer(control) => {
            let sticks = document
                .hardware()
                .radio
                .sticks
                .iter()
                .copied()
                .map(TrainerControl::Stick);
            let controls = std::iter::once(TrainerControl::AllSticks)
                .chain(sticks)
                .chain([TrainerControl::Channels]);
            let controls = controls.map(|c| Choice::new(trainer(c, model), c));
            vec![Control::choose(
                "Takes over",
                controls.collect(),
                &control,
                move |control| set(Action::Trainer(control)),
            )]
        }
        Action::Reset(target) => {
            let mut targets: Vec<_> = (1..=3).map(ResetTarget::Timer).collect();
            targets.extend([
                ResetTarget::Flight,
                ResetTarget::Telemetry,
                ResetTarget::Trims,
            ]);
            let sources = (document.model()).logical_source_choices(document.hardware());
            targets.extend(sources.into_iter().filter_map(|source| match source.kind {
                SourceKind::Telemetry {
                    sensor,
                    reading: Reading::Now,
                } => Some(ResetTarget::Sensor(sensor)),
                _ => None,
            }));
            let targets = targets
                .into_iter()
                .map(|target| Choice::new(reset_target(target, model), target));
            let targets =
                form::with_current(targets.collect(), target, || reset_target(target, model));
            vec![Control::choose(
                "What to reset",
                targets,
                &target,
                move |target| set(Action::Reset(target)),
            )]
        }
        Action::SetTimer {
            timer: which,
            seconds,
        } => {
            let timers = numbers(1, 3, &|number| timer(number, model));
            let shown_time = i32::try_from(seconds).unwrap_or(i32::MAX);
            let set_time = set.clone();
            vec![
                Control::choose("Timer", shown(timers, which), &which, move |timer| {
                    set(Action::SetTimer { timer, seconds })
                }),
                Control::text("Time", Format::Seconds.text(shown_time), "", move |text| {
                    let seconds = Format::Seconds.parse(text)?;
                    let seconds = u32::try_from(seconds)
                        .map_err(|_| "The time can't be below 0".to_owned())?;
                    Ok(set_time(Action::SetTimer {
                        timer: which,
                        seconds,
                    }))
                }),
            ]
        }
        Action::AdjustVariable {
            variable: which,
            adjustment,
        } => adjust(document, which, &adjustment, &set),
        Action::Volume(from) => vec![source(&from, Box::new(Action::Volume))],
        Action::Backlight(from) => vec![source(&from, Box::new(Action::Backlight))],
        Action::SetFailsafe(which) => {
            let modules = Module::ALL.iter();
            let modules = modules.map(|which| Choice::new(module(*which), *which));
            vec![Control::choose(
                "Module",
                modules.collect(),
                &which,
                move |which| set(Action::SetFailsafe(which)),
            )]
        }
        Action::PlaySound {
            sound: which,
            repeat,
        } => {
            let sounds = Sound::ALL.iter();
            let sounds = sounds.map(|which| Choice::new(sound(*which), *which));
            vec![Control::choose(
                "Sound",
                sounds.collect(),
                &which,
                move |sound| set(Action::PlaySound { sound, repeat }),
            )]
        }
        Action::PlayTrack { file: name, repeat } => vec![file(
            &name,
            Box::new(move |file| Action::PlayTrack { file, repeat }),
        )],
        Action::PlayValue {
            source: from,
            repeat,
        } => vec![source(
            &from,
            Box::new(move |source| Action::PlayValue { source, repeat }),
        )],
        Action::PlayMusic { file: name } => {
            vec![file(&name, Box::new(|file| Action::PlayMusic { file }))]
        }
        Action::RunScript {
            file: name,
            keep_running,
        } => vec![
            file(
                &name,
                Box::new(move |file| Action::RunScript { file, keep_running }),
            ),
            script(
                keep_running,
                Box::new(move |keep_running| Action::RunScript {
                    file: name.clone(),
                    keep_running,
                }),
            ),
        ],
        Action::RunLights {
            file: name,
            keep_running,
        } => vec![
            file(
                &name,
                Box::new(move |file| Action::RunLights { file, keep_running }),
            ),
            script(
                keep_running,
                Box::new(move |keep_running| Action::RunLights {
                    file: name.clone(),
                    keep_running,
                }),
            ),
        ],
        Action::Haptic { pattern, repeat } => {
            let patterns = numbers(0, MAX_HAPTIC_PATTERN, &|number| number.to_string());
            vec![Control::choose(
                "Pattern",
                shown(patterns, pattern),
                &pattern,
                move |pattern| set(Action::Haptic { pattern, repeat }),
            )]
        }
        Action::Log { interval } => vec![seconds(
            "A line every",
            interval,
            Box::new(|interval| Action::Log { interval }),
        )],
        Action::ShowScreen { screen, repeat } => {
            let last = match document.is_global() {
                true => MOST_SCREENS,
                false => document.model().screens(),
            };
            let screens = numbers(1, last, &|n| format!("Screen {n}"));
            vec![Control::choose(
                "Screen",
                shown(screens, screen),
                &screen,
                move |screen| set(Action::ShowScreen { screen, repeat }),
            )]
        }
        Action::PressButton { button, tenths } => {
            let buttons = numbers(1, model.radio.button_count(), &|number| {
                buttons::label(number, model.radio)
            });
            vec![
                Control::choose("Button", shown(buttons, button), &button, {
                    let set = set.clone();
                    move |button| set(Action::PressButton { button, tenths })
                }),
                seconds(
                    "Held for",
                    tenths,
                    Box::new(move |tenths| Action::PressButton { button, tenths }),
                ),
            ]
        }
        _ => Vec::new(),
    }
}

/// The settings for changing a global variable.
fn adjust(document: &Document, which: u8, now: &Adjustment, set: &Set) -> Vec<Control> {
    let model = document.described();
    let format = format_of(which, model);
    let limits = |which: u8| {
        let variable = model.variables.get(usize::from(which));
        variable.map_or(0..=0, |variable| variable.limits())
    };
    let variables = |now: u8| {
        let numbers = model.variables.iter().map(|variable| variable.number);
        let choices = numbers.map(|number| Choice::new(variable(number, model), number));
        form::with_current(choices.collect(), now, || variable(now, model))
    };
    let set = {
        let set = set.clone();
        move |variable, adjustment| {
            set(Action::AdjustVariable {
                variable,
                adjustment,
            })
        }
    };
    let range = limits(which);
    let start = 0.clamp(*range.start(), *range.end());
    let ways = [
        ("To a number", Adjustment::Value(start)),
        ("To a source in percent", Adjustment::Percent(Source::NONE)),
        ("To a source up to 1024", Adjustment::Raw(Source::NONE)),
        (
            "To another variable",
            Adjustment::Variable {
                number: 0,
                inverted: false,
            },
        ),
        ("Up or down by a step", Adjustment::Step(1)),
    ];
    let ways = ways.map(|(label, way)| {
        let same = std::mem::discriminant(&way) == std::mem::discriminant(now);
        Choice::new(label, if same { now.clone() } else { way })
    });
    // The number must fit the new variable too.
    let all_limits: Vec<_> = model.variables.iter().map(|v| v.limits()).collect();
    let (adjustment, set_variable, set_way) = (now.clone(), set.clone(), set.clone());
    let mut controls = vec![
        Control::choose("Variable", variables(which), &which, move |which| {
            let range = all_limits.get(usize::from(which)).cloned();
            let range = range.unwrap_or(0..=0);
            let (low, high) = range.into_inner();
            let adjustment = match adjustment.clone() {
                Adjustment::Value(value) => Adjustment::Value(value.clamp(low, high)),
                Adjustment::Step(step) => Adjustment::Step(step.clamp(low - high, high - low)),
                other => other,
            };
            set_variable(which, adjustment)
        }),
        Control::choose("Change it", ways.to_vec(), now, move |way| {
            set_way(which, way)
        }),
    ];
    let number = |title, now: i32, make: fn(i32) -> Adjustment| {
        let set = set.clone();
        Control::text(title, format.text(now), format.unit(), move |text| {
            Ok(set(which, make(format.parse(text)?)))
        })
    };
    let source = |now: &Source, make: fn(Source) -> Adjustment| {
        let set = set.clone();
        Control::source("Source", document, now, move |source| {
            set(which, make(source))
        })
    };
    controls.push(match now {
        Adjustment::Value(value) => number("Value", *value, Adjustment::Value),
        Adjustment::Step(step) => number("Step", *step, Adjustment::Step),
        Adjustment::Percent(from) => source(from, Adjustment::Percent),
        Adjustment::Raw(from) => source(from, Adjustment::Raw),
        Adjustment::Variable { number, inverted } => {
            let (inverted, set) = (*inverted, set.clone());
            let mut choices = Vec::new();
            for choice in variables(*number) {
                let label = choice.label.clone();
                choices.push(Choice::new(label.clone(), (choice.value, false)));
                choices.push(Choice::new(format!("-{label}"), (choice.value, true)));
            }
            Control::choose(
                "Other variable",
                choices,
                &(*number, inverted),
                move |(number, inverted)| set(which, Adjustment::Variable { number, inverted }),
            )
        }
    });
    controls
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;
    use crate::test_card::TestCard;

    #[test]
    fn offers_what_the_radio_lists() {
        let card = TestCard::new();
        let names = |settings: &str| -> Vec<String> {
            let settings = RadioSettings::from_bytes(settings.as_bytes());
            let document = Document::new(card.model(), &settings);
            let choices = choices(&Action::None, &document);
            choices.into_iter().map(|c| c.label.to_string()).collect()
        };
        let has = |names: &[String], name: &str| names.iter().any(|n| n.starts_with(name));
        let t15 = names("");
        assert!(has(&t15, "Audio Amp Off") && has(&t15, "Push CS"));
        for name in ["RGB leds", "Test", "Range Check", "Module Bind", "No Keys"] {
            assert!(!has(&t15, name), "{name}");
        }
        assert!(has(&names("keyLockEnabled: 1\n"), "No Keys"));
        let mk3 = names("board: tx16smk3\n");
        assert!(has(&mk3, "RGB leds") && !has(&mk3, "Audio Amp Off"));

        // One without colour has names of its own.
        let own = ["Set Screen", "Brightness", "Ply Trk", "Lua (", "Overr."];
        let gx12 = names("board: gx12\n");
        assert!(own.iter().all(|name| has(&gx12, name)), "{gx12:?}");
        assert!(!own.iter().any(|name| has(&t15, name)), "{t15:?}");
        assert!(!has(&gx12, "No Touch"));
    }
}
