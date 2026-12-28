// SPDX-License-Identifier: GPL-3.0-or-later

//! Special functions in words.

use tx_workshop_model::{
    Action, Adjustment, Module, PlainAction, RadioType, Reading, Repeat, ResetTarget, Sound,
    Source, SourceKind, SpecialFunction, TrainerControl,
};

use crate::Described;
use crate::buttons;
use crate::number::{self, Format};

/// The names are the ones that the radio shows.
pub fn plain(action: PlainAction) -> &'static str {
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

pub fn sound(sound: Sound) -> &'static str {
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
pub const BRIGHTNESS: [&str; 9] = [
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
pub fn function(action: &Action, radio: &RadioType) -> (&'static str, &'static str) {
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
pub fn function_label(action: &Action, radio: &RadioType) -> String {
    match (action, function(action, radio)) {
        (Action::Unknown { function, .. }, _) => format!("Unknown: {function}"),
        (_, (name, "")) => name.into(),
        (_, (name, more)) => format!("{name} ({more})"),
    }
}

pub fn module(module: Module) -> &'static str {
    match module {
        Module::Internal => "Internal module",
        Module::External => "External module",
    }
}

pub fn trainer(control: TrainerControl, model: &Described) -> String {
    match control {
        TrainerControl::AllSticks => "Axis (all sticks)".into(),
        TrainerControl::Stick(stick) => model.names.label(&SourceKind::Stick(stick).into()),
        TrainerControl::Channels => "Chans (channels)".into(),
    }
}

pub fn sensor(number: u8, model: &Described) -> String {
    let kind = SourceKind::Telemetry {
        sensor: number,
        reading: Reading::Now,
    };
    model.names.label(&kind.into())
}

pub fn reset_target(target: ResetTarget, model: &Described) -> String {
    match target {
        ResetTarget::Timer(number) => timer(number, model),
        ResetTarget::Flight => "Flight (timers and telemetry)".into(),
        ResetTarget::Telemetry => "Telemetry".into(),
        ResetTarget::Trims => "Trims".into(),
        ResetTarget::Sensor(number) => sensor(number, model),
    }
}

pub fn timer(number: u8, model: &Described) -> String {
    model.names.label(&SourceKind::Timer(number).into())
}

pub fn variable(number: u8, model: &Described) -> String {
    model
        .names
        .label(&SourceKind::GlobalVariable(number).into())
}

pub fn format_of(number: u8, model: &Described) -> Format {
    Format::of_source(&SourceKind::GlobalVariable(number).into(), model)
}

/// One of [`RadioType::screens_to_show`], for the list to choose it from.
pub fn screen(number: u8, radio: &RadioType) -> String {
    match number {
        number if radio.has_colour_screen => format!("Screen {number}"),
        0 => "Main screen".into(),
        number => format!("Telemetry screen {number}"),
    }
}

pub fn repeat(repeat: Repeat) -> String {
    match repeat {
        Repeat::Once => "1x".into(),
        Repeat::OnceNotAtStart => "!1x".into(),
        Repeat::Every(seconds) => format!("Every {seconds} s"),
    }
}

/// How often the action is done, if it has that setting.
pub fn repeat_of(action: &Action) -> Option<Repeat> {
    match action {
        Action::PlaySound { repeat, .. }
        | Action::PlayTrack { repeat, .. }
        | Action::PlayValue { repeat, .. }
        | Action::Haptic { repeat, .. }
        | Action::ShowScreen { repeat, .. } => Some(*repeat),
        _ => None,
    }
}

/// What the function does, starting with the radio's name for it.
pub fn action(action: &Action, model: &Described) -> String {
    match action {
        Action::None => return "---".into(),
        Action::Unknown { function, values } => return format!("Unknown: {function} {values}"),
        _ => {}
    }
    let (name, _) = function(action, model.words());
    match settings(action, model).as_str() {
        "" => name.into(),
        settings => format!("{name}: {settings}"),
    }
}

/// What the function does it with. Empty if it has nothing to set.
pub fn settings(action: &Action, model: &Described) -> String {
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
    match action {
        Action::Unknown { values, .. } => values.clone(),
        Action::OverrideChannel { channel, percent } => {
            let channel = crate::channel(Some((*channel).into()));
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
        // The function's name says already that it is a main screen.
        Action::ShowScreen { screen: which, .. } if model.radio.has_colour_screen => {
            which.to_string()
        }
        Action::ShowScreen { screen: which, .. } => screen(*which, model.radio).to_lowercase(),
        Action::PressButton {
            button,
            tenths: time,
        } => format!(
            "{} for {} s",
            buttons::label(*button, model.radio),
            tenths(*time)
        ),
        _ => String::new(),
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

pub fn is_known(action: &Action) -> bool {
    !matches!(action, Action::None | Action::Unknown { .. })
}
