// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::RangeInclusive;

use crate::amount::source_after_saving;
use crate::card_file::FileKind;
use crate::codes::codes;
use crate::error::Error;
use crate::item::{check_name, normal_number};
use crate::logical_switch::split_values;
use crate::main_screen::MAIN_SCREENS;
use crate::mix::switch_after_saving;
use crate::model::Model;
use crate::names::{Source, SourceKind, Stick, Support, Switch};
use crate::radios::{Hardware, RadioType};
use crate::section::{Layout, Reader, Section, SectionKind};
use crate::telemetry_screen::TELEMETRY_SCREENS;

pub const SPECIAL_FUNCTIONS: usize = 64;
/// The longest name of a track or script, without its extension.
pub const MAX_FILE_NAME_BYTES: usize = 8;
/// In seconds. Just under nine hours.
pub const MAX_TIMER: u32 = 32399;
/// The most seconds between repeats.
pub const MAX_REPEAT: u32 = 60;
pub const MAX_HAPTIC_PATTERN: u8 = 3;
/// The most tenths of a second between two lines of a log.
pub const MAX_LOG_INTERVAL: u8 = 255;

pub(crate) const SPECIAL_FUNCTION_DATA: SectionKind = SectionKind {
    key: "customFn",
    layout: Layout::Numbered,
    values: &["swtch", "func", "def"],
    nested: &[],
    texts: &["def"],
    amounts: &[],
    written_by_radio: &[],
    normal: |path, text| match (path.rsplit('.').next(), text) {
        (Some("swtch"), "NONE") => None,
        _ => normal_number(text),
    },
};

codes! {
    /// A sound that is built into the radio.
    Sound {
        Beep1 = "Bp1",
        Beep2 = "Bp2",
        Beep3 = "Bp3",
        Warning1 = "Wrn1",
        Warning2 = "Wrn2",
        Cheep = "Chee",
        Ratata = "Rata",
        Tick = "Tick",
        Siren = "Sirn",
        Ring = "Ring",
        SciFi = "SciF",
        Robot = "Robt",
        Chirp = "Chrp",
        Tada = "Tada",
        Crickets = "Crck",
        Alarm = "Alrm",
    }
}

codes! {
    /// The place of a transmitter module: the built-in one, or the one in the bay
    /// at the back.
    Module {
        Internal = "Int",
        External = "Ext",
    }
}

codes! {
    /// An [`Action`] without any settings.
    PlainAction {
        /// Copies the stick positions into the trims, except for throttle. Only
        /// works for sticks that are used through an input.
        InstantTrim = "INSTANT_TRIM",
        PauseMusic = "BACKGND_MUSIC_PAUSE",
        Vario = "VARIO",
        Screenshot = "SCREENSHOT",
        RacingMode = "RACING_MODE",
        DisableTouch = "DISABLE_TOUCH",
        /// Only works if the radio's key lock setting is on.
        DisableKeys = "DISABLE_KEYS",
        DisableAmplifier = "DISABLE_AUDIO_AMP",
        RangeCheck = "RANGECHECK",
        Bind = "BIND",
        Test = "TEST",
    }
}

/// Which controls the trainer takes over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrainerControl {
    AllSticks,
    Stick(Stick),
    Channels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetTarget {
    /// 1 to 3.
    Timer(u8),
    /// The timers and telemetry.
    Flight,
    Telemetry,
    Trims,
    /// A telemetry sensor, counted from 0.
    Sensor(u8),
}

/// What to do to a global variable. The result stays within its limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Adjustment {
    Value(i32),
    /// The source as a percentage.
    Percent(Source),
    /// The source with 100% as 1024.
    Raw(Source),
    /// Another global variable, counted from 0.
    Variable {
        number: u8,
        inverted: bool,
    },
    /// Added each time the switch comes on.
    Step(i32),
}

/// How often something is done while the switch is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Once,
    /// Once, but not if the switch is already on when the radio starts.
    OnceNotAtStart,
    /// This many seconds apart, from 1 to [`MAX_REPEAT`].
    Every(u32),
}

impl Repeat {
    fn parse(text: &str) -> Option<Repeat> {
        match text {
            "" | "1x" => Some(Repeat::Once),
            "!1x" => Some(Repeat::OnceNotAtStart),
            _ => match text.parse().ok()? {
                0 => Some(Repeat::Once),
                seconds => Some(Repeat::Every(seconds)),
            },
        }
    }

    fn code(self) -> String {
        match self {
            Repeat::Once => "1x".into(),
            Repeat::OnceNotAtStart => "!1x".into(),
            Repeat::Every(seconds) => seconds.to_string(),
        }
    }
}

/// What a special function does. Files are named without their extension.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Action {
    /// The special function isn't used.
    None,
    Plain(PlainAction),
    /// The channel counts from 0. If several are on for one channel, the last
    /// one wins. See
    /// [`Model::override_limit`](crate::Model::override_limit).
    OverrideChannel {
        channel: u8,
        percent: i32,
    },
    Trainer(TrainerControl),
    Reset(ResetTarget),
    /// The timer is 1 to 3.
    SetTimer {
        timer: u8,
        seconds: u32,
    },
    /// The variable counts from 0. See
    /// [`GlobalVariable::limits`](crate::GlobalVariable::limits).
    AdjustVariable {
        variable: u8,
        adjustment: Adjustment,
    },
    Volume(Source),
    Backlight(Source),
    SetFailsafe(Module),
    PlaySound {
        sound: Sound,
        repeat: Repeat,
    },
    /// A file in the folder of the radio's language, such as `SOUNDS/en`.
    PlayTrack {
        file: String,
        repeat: Repeat,
    },
    PlayValue {
        source: Source,
        repeat: Repeat,
    },
    /// From the same folder as a track.
    PlayMusic {
        file: String,
    },
    /// A script in `SCRIPTS/FUNCTIONS`. It runs once or for as long as the
    /// switch is on.
    RunScript {
        file: String,
        keep_running: bool,
    },
    /// The same for `SCRIPTS/RGBLED`.
    RunLights {
        file: String,
        keep_running: bool,
    },
    /// The pattern is 0 to [`MAX_HAPTIC_PATTERN`].
    Haptic {
        pattern: u8,
        repeat: Repeat,
    },
    /// Writes a line every this many tenths of a second, from 1.
    Log {
        interval: u8,
    },
    /// See [`RadioType::screens_to_show`] for the numbers.
    ShowScreen {
        screen: u8,
        repeat: Repeat,
    },
    /// Presses a button for this many tenths of a second. They are counted from
    /// 1, as in [`Button::number`](crate::Button::number).
    PressButton {
        button: u8,
        tenths: u8,
    },
    /// A function or values that this library doesn't know. The radio turns an
    /// unknown function into [`Action::OverrideChannel`], which can be on.
    Unknown {
        function: String,
        values: String,
    },
}

/// What `def` ends with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    /// Whether the function is on.
    Plain,
    /// That, and a [`Repeat`].
    Repeats,
    /// That, and whether a script keeps running.
    Script,
}

/// What a function has in `def`: how many values of its own, and its ending.
fn layout(function: &str) -> Option<(usize, Ending)> {
    Some(match function {
        "OVERRIDE_CHANNEL" | "SET_TIMER" | "PUSH_CUST_SWITCH" => (2, Ending::Plain),
        "ADJUST_GVAR" => (3, Ending::Plain),
        "TRAINER" | "RESET" | "VOLUME" | "BACKLIGHT" | "SET_FAILSAFE" | "BACKGND_MUSIC"
        | "LOGS" => (1, Ending::Plain),
        "PLAY_SOUND" | "PLAY_TRACK" | "PLAY_VALUE" | "HAPTIC" | "SET_SCREEN" => {
            (1, Ending::Repeats)
        }
        "PLAY_SCRIPT" | "RGB_LED" => (1, Ending::Script),
        _ => {
            PlainAction::parse(function)?;
            (0, Ending::Plain)
        }
    })
}

fn has_file(function: &str) -> bool {
    matches!(
        function,
        "PLAY_TRACK" | "BACKGND_MUSIC" | "PLAY_SCRIPT" | "RGB_LED"
    )
}

fn timer(name: &str) -> Option<u8> {
    match Source::parse(name) {
        Source {
            inverted: false,
            kind: SourceKind::Timer(number),
        } => Some(number),
        _ => None,
    }
}

impl Action {
    /// Reads a function and whether it is on.
    fn parse(function: &str, values: &str) -> (Action, bool) {
        if function.is_empty() {
            return (Action::None, true);
        }
        let known = || {
            let (count, ending) = layout(function)?;
            // A file's name can have a bracket in it.
            let parts: Vec<_> = if has_file(function) {
                values.split(',').collect()
            } else {
                split_values(values)
            };
            let own = parts.get(..count)?;
            let rest = &parts[count..];
            // Older files leave the on or off setting out. The radio takes such
            // a function as on.
            let (on, last) = match (ending, rest) {
                (Ending::Plain, []) => (true, ""),
                (Ending::Plain, [on, ..]) => (*on == "1", ""),
                (_, []) => (true, ""),
                (_, [last]) => (true, *last),
                (_, [on, last, ..]) => (*on == "1", *last),
            };
            Some((Action::read(function, own, last)?, on))
        };
        known().unwrap_or_else(|| {
            let (function, values) = (function.to_owned(), values.to_owned());
            (Action::Unknown { function, values }, false)
        })
    }

    fn read(function: &str, own: &[&str], last: &str) -> Option<Action> {
        if let Some(action) = PlainAction::parse(function) {
            return Some(Action::Plain(action));
        }
        let first = *own.first()?;
        let source = || match first {
            "" => Source::NONE,
            name => Source::parse(name),
        };
        // Older files fill a short name up with these.
        let file = || first.trim_end_matches('\0').to_owned();
        let repeat = || Repeat::parse(last);
        let keep_running = last != "1x";
        Some(match function {
            "OVERRIDE_CHANNEL" => Action::OverrideChannel {
                channel: first.parse().ok()?,
                percent: own[1].parse().ok()?,
            },
            "TRAINER" => Action::Trainer(match first {
                "sticks" => TrainerControl::AllSticks,
                "chans" => TrainerControl::Channels,
                name => match Source::parse(name) {
                    Source {
                        inverted: false,
                        kind: SourceKind::Stick(stick),
                    } => TrainerControl::Stick(stick),
                    _ => return None,
                },
            }),
            "RESET" => Action::Reset(match first {
                "All" => ResetTarget::Flight,
                "Tele" => ResetTarget::Telemetry,
                "Trims" => ResetTarget::Trims,
                name => match timer(name) {
                    Some(number) => ResetTarget::Timer(number),
                    None => ResetTarget::Sensor(name.parse().ok()?),
                },
            }),
            "SET_TIMER" => Action::SetTimer {
                timer: timer(first)?,
                seconds: own[1].parse().ok()?,
            },
            "ADJUST_GVAR" => Action::AdjustVariable {
                variable: first.parse().ok()?,
                adjustment: match (own[1], own[2]) {
                    ("Cst", number) => Adjustment::Value(number.parse().ok()?),
                    ("IncDec", number) => Adjustment::Step(number.parse().ok()?),
                    ("Src", name) => Adjustment::Percent(Source::parse(name)),
                    ("SrcRaw", name) => Adjustment::Raw(Source::parse(name)),
                    // The radio reads a bare number as the first one.
                    ("GVar", name) if name.parse::<i32>().is_ok() => Adjustment::Variable {
                        number: 0,
                        inverted: false,
                    },
                    ("GVar", name) => match Source::parse(name) {
                        Source {
                            inverted,
                            kind: SourceKind::GlobalVariable(number),
                        } => Adjustment::Variable { number, inverted },
                        _ => return None,
                    },
                    _ => return None,
                },
            },
            "VOLUME" => Action::Volume(source()),
            "BACKLIGHT" => Action::Backlight(source()),
            "SET_FAILSAFE" => Action::SetFailsafe(Module::parse(first)?),
            "PLAY_SOUND" => Action::PlaySound {
                sound: Sound::parse(first)?,
                repeat: repeat()?,
            },
            "PLAY_TRACK" => Action::PlayTrack {
                file: file(),
                repeat: repeat()?,
            },
            "PLAY_VALUE" => Action::PlayValue {
                source: source(),
                repeat: repeat()?,
            },
            "BACKGND_MUSIC" => Action::PlayMusic { file: file() },
            "PLAY_SCRIPT" => Action::RunScript {
                file: file(),
                keep_running,
            },
            "RGB_LED" => Action::RunLights {
                file: file(),
                keep_running,
            },
            "HAPTIC" => Action::Haptic {
                pattern: first.parse().ok()?,
                repeat: repeat()?,
            },
            "LOGS" => Action::Log {
                interval: first.parse().ok()?,
            },
            "SET_SCREEN" => Action::ShowScreen {
                screen: first.parse().ok()?,
                repeat: repeat()?,
            },
            "PUSH_CUST_SWITCH" => Action::PressButton {
                button: first.parse::<u8>().ok()?.checked_add(1)?,
                tenths: own[1].parse().ok()?,
            },
            _ => return None,
        })
    }

    /// The function and its values as in the file.
    fn code(&self, on: bool) -> (&str, String) {
        let repeated = |repeat: &Repeat| Some(repeat.code());
        let script = |keep_running: &bool| {
            let last = if *keep_running { "On" } else { "1x" };
            Some(last.to_owned())
        };
        let (function, own, last) = match self {
            Action::None => return ("", String::new()),
            Action::Unknown { function, values } => return (function, values.clone()),
            Action::Plain(action) => (action.code(), None, None),
            Action::OverrideChannel { channel, percent } => (
                "OVERRIDE_CHANNEL",
                Some(format!("{channel},{percent}")),
                None,
            ),
            Action::Trainer(control) => {
                let control = match control {
                    TrainerControl::AllSticks => "sticks".to_owned(),
                    TrainerControl::Stick(stick) => SourceKind::Stick(*stick).to_string(),
                    TrainerControl::Channels => "chans".to_owned(),
                };
                ("TRAINER", Some(control), None)
            }
            Action::Reset(target) => {
                let target = match target {
                    ResetTarget::Timer(number) => SourceKind::Timer(*number).to_string(),
                    ResetTarget::Flight => "All".to_owned(),
                    ResetTarget::Telemetry => "Tele".to_owned(),
                    ResetTarget::Trims => "Trims".to_owned(),
                    ResetTarget::Sensor(number) => number.to_string(),
                };
                ("RESET", Some(target), None)
            }
            Action::SetTimer { timer, seconds } => {
                ("SET_TIMER", Some(format!("Tmr{timer},{seconds}")), None)
            }
            Action::AdjustVariable {
                variable,
                adjustment,
            } => {
                let (how, value) = match adjustment {
                    Adjustment::Value(number) => ("Cst", number.to_string()),
                    Adjustment::Percent(source) => ("Src", source.to_string()),
                    Adjustment::Raw(source) => ("SrcRaw", source.to_string()),
                    Adjustment::Variable { number, inverted } => {
                        let source = Source {
                            inverted: *inverted,
                            kind: SourceKind::GlobalVariable(*number),
                        };
                        ("GVar", source.to_string())
                    }
                    Adjustment::Step(number) => ("IncDec", number.to_string()),
                };
                (
                    "ADJUST_GVAR",
                    Some(format!("{variable},{how},{value}")),
                    None,
                )
            }
            Action::Volume(source) => ("VOLUME", Some(source.to_string()), None),
            Action::Backlight(source) => ("BACKLIGHT", Some(source.to_string()), None),
            Action::SetFailsafe(module) => ("SET_FAILSAFE", Some(module.code().into()), None),
            Action::PlaySound { sound, repeat } => {
                ("PLAY_SOUND", Some(sound.code().into()), repeated(repeat))
            }
            Action::PlayTrack { file, repeat } => {
                ("PLAY_TRACK", Some(file.clone()), repeated(repeat))
            }
            Action::PlayValue { source, repeat } => {
                ("PLAY_VALUE", Some(source.to_string()), repeated(repeat))
            }
            Action::PlayMusic { file } => ("BACKGND_MUSIC", Some(file.clone()), None),
            Action::RunScript { file, keep_running } => {
                ("PLAY_SCRIPT", Some(file.clone()), script(keep_running))
            }
            Action::RunLights { file, keep_running } => {
                ("RGB_LED", Some(file.clone()), script(keep_running))
            }
            Action::Haptic { pattern, repeat } => {
                ("HAPTIC", Some(pattern.to_string()), repeated(repeat))
            }
            Action::Log { interval } => ("LOGS", Some(interval.to_string()), None),
            Action::ShowScreen { screen, repeat } => {
                ("SET_SCREEN", Some(screen.to_string()), repeated(repeat))
            }
            Action::PressButton { button, tenths } => (
                "PUSH_CUST_SWITCH",
                Some(format!("{},{tenths}", button.saturating_sub(1))),
                None,
            ),
        };
        let on = if on { "1" } else { "0" }.to_owned();
        let parts: Vec<_> = [own, Some(on), last].into_iter().flatten().collect();
        (function, parts.join(","))
    }

    pub(crate) fn source_mut(&mut self) -> Option<&mut Source> {
        match self {
            Action::Volume(source)
            | Action::Backlight(source)
            | Action::PlayValue { source, .. }
            | Action::AdjustVariable {
                adjustment: Adjustment::Percent(source) | Adjustment::Raw(source),
                ..
            } => Some(source),
            _ => None,
        }
    }

    /// The file that this names, and where to look for it with
    /// [`Card::file_list`](crate::Card::file_list) and
    /// [`Card::find_file`](crate::Card::find_file). The name is empty until a
    /// person chooses one.
    pub fn file(&self) -> Option<(FileKind, &str)> {
        match self {
            Action::PlayTrack { file, .. } | Action::PlayMusic { file } => {
                Some((FileKind::Track, file))
            }
            Action::RunScript { file, .. } => Some((FileKind::FunctionScript, file)),
            Action::RunLights { file, .. } => Some((FileKind::LightScript, file)),
            _ => None,
        }
    }

    fn file_mut(&mut self) -> Option<&mut String> {
        match self {
            Action::PlayTrack { file, .. }
            | Action::PlayMusic { file }
            | Action::RunScript { file, .. }
            | Action::RunLights { file, .. } => Some(file),
            _ => None,
        }
    }

    /// `now` is the action that this one replaces. Its file can stay, whatever
    /// its name is.
    fn check(&self, now: &Action, limits: &Limits) -> Result<(), Error> {
        let bad = |is_fine: bool, error| match is_fine {
            true => Ok(()),
            false => Err(Error::BadValue(error)),
        };
        let mut copy = self.clone();
        let keeps_file = self.file() == now.file();
        if let Some(source) = copy.source_mut() {
            bad(source.is_writable(), "not a source")?;
        }
        if let Some(file) = copy.file_mut()
            && !keeps_file
        {
            let error = "a file's name can have up to 8 unaccented letters, digits and symbols, \
                         but no comma";
            check_name(file, MAX_FILE_NAME_BYTES, error)?;
            bad(!file.contains(','), error)?;
        }
        if let Action::PlaySound { repeat, .. }
        | Action::PlayTrack { repeat, .. }
        | Action::PlayValue { repeat, .. }
        | Action::Haptic { repeat, .. }
        | Action::ShowScreen { repeat, .. } = self
            && let Repeat::Every(seconds) = repeat
        {
            bad(
                (1..=MAX_REPEAT).contains(seconds),
                "a repeat must be from 1 to 60 seconds",
            )?;
        }
        let timer = |number: &u8| bad((1..=3).contains(number), "a timer must be from 1 to 3");
        let variable = |number: &u8| {
            let error = "the radio doesn't have this global variable";
            bad(usize::from(*number) < limits.variables.len(), error)
        };
        match self {
            Action::None => bad(false, "clear the special function instead"),
            Action::Unknown { .. } => bad(false, "not a function"),
            Action::OverrideChannel { channel, percent } => {
                bad(*channel < 32, "a channel must be from CH1 to CH32")?;
                let range = -limits.override_channel..=limits.override_channel;
                let error = "the channel's value is outside its limits";
                bad(range.contains(percent), error)
            }
            Action::Reset(ResetTarget::Timer(number)) => timer(number),
            Action::Reset(ResetTarget::Sensor(number)) => bad(
                *number < limits.sensors,
                "the radio doesn't have this sensor",
            ),
            Action::SetTimer {
                timer: number,
                seconds,
            } => {
                timer(number)?;
                let error = "a timer can be set to just under 9 hours at most";
                bad(*seconds <= MAX_TIMER, error)
            }
            Action::AdjustVariable {
                variable: number,
                adjustment,
            } => {
                variable(number)?;
                let range = &limits.variables[usize::from(*number)];
                let widest = range.end() - range.start();
                match adjustment {
                    Adjustment::Value(value) => bad(
                        range.contains(value),
                        "a global variable must be within its limits",
                    ),
                    Adjustment::Step(step) => bad(
                        (-widest..=widest).contains(step),
                        "the step is larger than the variable's limits allow",
                    ),
                    Adjustment::Variable { number, .. } => variable(number),
                    Adjustment::Percent(_) | Adjustment::Raw(_) => Ok(()),
                }
            }
            Action::Haptic { pattern, .. } => bad(
                *pattern <= MAX_HAPTIC_PATTERN,
                "a haptic pattern must be from 0 to 3",
            ),
            Action::Log { interval } => {
                bad(*interval > 0, "a log needs a time of at least 0.1 seconds")
            }
            Action::ShowScreen { screen, .. } => {
                bad(limits.screens.contains(screen), "there is no such screen")
            }
            Action::PressButton { button, .. } => bad(
                (1..=limits.buttons).contains(button),
                "the radio doesn't have this button",
            ),
            _ => Ok(()),
        }
    }

    /// Whether `saved` is what the radio makes of this when it saves it.
    fn is_after_saving(&self, enabled: bool, saved: &(Action, bool), radio: &RadioType) -> bool {
        if let Action::Unknown { function, values } = self
            && layout(function).is_none()
        {
            return *saved == as_override(values);
        }
        let mut given = self.clone();
        if let Some(file) = given.file_mut() {
            file.truncate(file.floor_char_boundary(MAX_FILE_NAME_BYTES));
        }
        let (mut action, saved_enabled) = saved.clone();
        if let (Some(ours), Some(theirs)) = (given.source_mut(), action.source_mut()) {
            if !source_after_saving(ours, theirs, radio) {
                return false;
            }
            *ours = theirs.clone();
        }
        given == action && enabled == saved_enabled
    }
}

/// What the radio makes of the values of a function that it doesn't know.
fn as_override(values: &str) -> (Action, bool) {
    let values = split_values(values);
    let value = |index: usize| values.get(index).copied();
    let channel = value(0).and_then(|channel| channel.parse().ok());
    let percent = value(1).and_then(|percent| percent.parse().ok());
    let (channel, percent, enabled) = match (channel, percent) {
        (Some(channel), Some(percent)) => (channel, percent, value(2).is_none_or(|on| on == "1")),
        (channel, _) => (channel.unwrap_or(0), 0, false),
    };
    (Action::OverrideChannel { channel, percent }, enabled)
}

impl RadioType {
    /// The screens that [`Action::ShowScreen`] can choose from: in a model, or in
    /// any model for a global function.
    ///
    /// On a colour radio these are the main screens. On the others they are the
    /// telemetry screens, whichever of them are set up, and 0 goes back to the
    /// main screen.
    pub fn screens_to_show(&self, model: Option<&Model>) -> RangeInclusive<u8> {
        match model {
            _ if !self.has_colour_screen => 0..=TELEMETRY_SCREENS as u8,
            Some(model) => 1..=model.screens(),
            None => 1..=MAIN_SCREENS as u8,
        }
    }
}

/// What the rest of the model allows.
pub(crate) struct Limits {
    pub override_channel: i32,
    pub screens: RangeInclusive<u8>,
    pub sensors: u8,
    pub buttons: u8,
    /// Of all global variables.
    pub variables: Vec<RangeInclusive<i32>>,
}

impl Limits {
    /// For global functions, which can't use anything of a model.
    pub fn global(radio: &RadioType) -> Limits {
        Limits {
            override_channel: 0,
            screens: radio.screens_to_show(None),
            sensors: radio.sensors,
            buttons: 0,
            variables: Vec::new(),
        }
    }
}

/// Change one with
/// [`Model::edit_special_function`](crate::Model::edit_special_function).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpecialFunction {
    /// Counted from 1, as on the radio.
    pub number: u8,
    /// What sets it off. The radio drops a special function without one.
    pub switch: Switch,
    pub action: Action,
    /// Means nothing for [`Action::Unknown`].
    pub enabled: bool,
}

/// `number` counts from 1, but the file from 0.
pub(crate) fn entry(number: u8) -> Result<String, Error> {
    match number.checked_sub(1) {
        Some(index) if usize::from(index) < SPECIAL_FUNCTIONS => Ok(index.to_string()),
        _ => Err(Error::BadValue(
            "a special function must be from SF1 to SF64",
        )),
    }
}

impl SpecialFunction {
    pub(crate) fn read(functions: &Reader, entry: &str, number: u8) -> SpecialFunction {
        let text = |key| functions.get(&[entry, key]);
        let (action, enabled) = Action::parse(&text("func"), &text("def"));
        SpecialFunction {
            number,
            switch: match text("swtch") {
                switch if switch.is_empty() => Switch::NONE,
                switch => Switch::parse(&switch),
            },
            action,
            enabled,
        }
    }

    pub fn is_used(&self) -> bool {
        self.action != Action::None
    }

    /// Whether it can be a new global function.
    pub(crate) fn check_global(&self, hardware: &Hardware) -> Result<(), Error> {
        if self.switch.is_none() {
            return Err(Error::BadValue("a global function needs a switch"));
        }
        if !self.switch.can_be_global() || !self.switch.is_writable() {
            return Err(Error::BadValue("a global function can't have this switch"));
        }
        if !self.is_used() {
            return Ok(());
        }
        if !hardware.offers_globally(&self.action) {
            return Err(Error::BadValue(
                "the radio doesn't offer this for all models",
            ));
        }
        let limits = Limits::global(hardware.radio);
        self.action.check(&Action::None, &limits)
    }
}

/// One change to one setting of a special function. A new one needs a switch
/// and an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecialFunctionEdit {
    /// Not `NONE`.
    Switch(Switch),
    /// A new special function is enabled.
    Action(Action),
    Enabled(bool),
}

impl SpecialFunctionEdit {
    /// Changes one setting. A value that already means the same is left as it
    /// is written, even if it is out of range.
    pub(crate) fn apply(
        &self,
        functions: &mut Section,
        number: u8,
        limits: &Limits,
    ) -> Result<(), Error> {
        let entry = entry(number)?;
        let now = SpecialFunction::read(&functions.reader(), &entry, number);
        match self {
            SpecialFunctionEdit::Switch(switch) => {
                if *switch != now.switch {
                    if switch.is_none() || !switch.is_writable() {
                        return Err(Error::BadValue("a special function needs a switch"));
                    }
                    functions.set(&[&entry, "swtch"], &switch.to_string());
                }
            }
            SpecialFunctionEdit::Action(action) => {
                if *action != now.action {
                    action.check(&now.action, limits)?;
                    let enabled = now.enabled || matches!(now.action, Action::Unknown { .. });
                    let (function, values) = action.code(enabled);
                    functions.set(&[&entry, "func"], function);
                    functions.set(&[&entry, "def"], &values);
                }
            }
            SpecialFunctionEdit::Enabled(enabled) => {
                if matches!(now.action, Action::None | Action::Unknown { .. }) {
                    return Err(Error::BadValue("choose a function first"));
                }
                if *enabled != now.enabled {
                    let (_, values) = now.action.code(*enabled);
                    functions.set(&[&entry, "def"], &values);
                }
            }
        }
        Ok(())
    }
}

/// Whether `saved` has what the radio makes of a special function of `sent` when
/// it saves it without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    let given = SpecialFunction::read(&sent.reader(), entry, 0);
    let view = SpecialFunction::read(&saved.reader(), entry, 0);
    if !view.is_used() {
        // The radio drops those without a switch.
        return given.switch.is_none() || given.switch.support(radio) != Support::Available;
    }
    let view_action = (view.action, view.enabled);
    switch_after_saving(&given.switch, &view.switch, radio)
        && (given.action).is_after_saving(given.enabled, &view_action, radio)
}
