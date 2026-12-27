// SPDX-License-Identifier: GPL-3.0-or-later

use crate::codes::codes;
use crate::error::Error;
use crate::item::{check_name, normal_number};
use crate::mix::{shorten, switch_after_saving};
use crate::names::Switch;
use crate::radios::RadioType;
use crate::section::{Layout, Reader, Section, SectionKind};

pub const TIMERS: usize = 3;
/// In seconds. The radio's own screen goes further, but such times can come back
/// wrong.
pub const MAX_TIMER_START: u32 = 4_194_303;
/// How many seconds before the end a countdown can start to sound.
pub const COUNTDOWN_STARTS: [u8; 4] = [5, 10, 20, 30];

pub(crate) const TIMER_DATA: SectionKind = SectionKind {
    key: "timers",
    layout: Layout::Numbered,
    values: &[
        "name",
        "mode",
        "swtch",
        "start",
        "value",
        "persistent",
        "minuteBeep",
        "countdownBeep",
        "countdownStart",
        "extraHaptic",
        "showElapsed",
    ],
    nested: &[],
    texts: &["name"],
    amounts: &[],
    written_by_radio: &["value"],
    normal: |path, text| match (path.rsplit('.').next(), text) {
        (Some("mode"), "OFF") | (Some("swtch"), "NONE") => None,
        _ => normal_number(text),
    },
};

codes! {
    /// When a timer runs. The throttle ones also need the timer's switch to be
    /// on.
    TimerMode {
        Off = "OFF",
        /// While its switch is on.
        On = "ON",
        /// From the first time that its switch comes on.
        Start = "START",
        /// While the throttle isn't at idle.
        Throttle = "THR",
        /// As fast as the throttle is open: half speed at half throttle.
        ThrottlePercent = "THR_REL",
        /// From the first time that the throttle opens.
        ThrottleStart = "THR_START",
    }
}

codes! {
    /// Whether a timer goes on where it was after the radio was off.
    TimerMemory {
        /// It starts again each time.
        None = "0",
        /// It keeps its time until the flight is reset.
        UntilFlightReset = "1",
        /// It keeps its time until the timer itself is reset.
        UntilTimerReset = "2",
    }
}

codes! {
    /// What the last seconds of a countdown sound like.
    CountdownSound {
        Silent = "0",
        Beeps = "1",
        Voice = "2",
        /// Only vibration.
        Vibration = "3",
    }
}

/// Change one with [`Model::edit_timer`](crate::Model::edit_timer).
///
/// Some settings are `None` if the file has something that this library doesn't
/// know.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Timer {
    /// Counted from 1.
    pub number: u8,
    pub name: String,
    /// The radio turns a mode that it doesn't know into
    /// [`Off`](TimerMode::Off).
    pub mode: Option<TimerMode>,
    /// `NONE` if the timer doesn't depend on a switch.
    pub switch: Switch,
    /// In seconds. The timer counts down from this, or up if it is 0. A
    /// countdown goes on below 0.
    pub start: i32,
    /// Whether a countdown shows the time that has passed instead of the time
    /// that is left.
    pub shows_elapsed: bool,
    pub announces_minutes: bool,
    pub countdown_sound: Option<CountdownSound>,
    /// One of [`COUNTDOWN_STARTS`].
    pub countdown_start: Option<u8>,
    /// Whether the radio also vibrates when a countdown beeps or speaks.
    pub also_vibrates: bool,
    pub memory: Option<TimerMemory>,
    /// What the radio last stored, in seconds. The timer goes on from `start`
    /// plus this, so it is below 0 for a countdown. It only means something with
    /// a [`memory`](Timer::memory), and only the radio changes it.
    pub stored: i32,
}

impl Timer {
    pub(crate) fn read(timers: &Reader, entry: &str, number: u8) -> Timer {
        let text = |key| timers.get(&[entry, key]);
        let whole = |key| text(key).parse().unwrap_or(0_i32);
        // What is missing is 0.
        let code = |key| match text(key) {
            text if text.is_empty() => "0".to_owned(),
            text => text,
        };
        Timer {
            number,
            name: text("name"),
            mode: match text("mode").as_str() {
                "" => Some(TimerMode::Off),
                mode => TimerMode::parse(mode),
            },
            switch: match text("swtch") {
                switch if switch.is_empty() => Switch::NONE,
                switch => Switch::parse(&switch),
            },
            start: whole("start"),
            shows_elapsed: whole("showElapsed") == 1,
            announces_minutes: whole("minuteBeep") == 1,
            countdown_sound: CountdownSound::parse(&code("countdownBeep")),
            countdown_start: match code("countdownStart").as_str() {
                "-2" => Some(5),
                "-1" => Some(10),
                "0" => Some(20),
                "1" => Some(30),
                _ => None,
            },
            also_vibrates: whole("extraHaptic") == 1,
            memory: TimerMemory::parse(&code("persistent")),
            stored: whole("value"),
        }
    }

    /// Whether it does anything.
    pub fn is_used(&self) -> bool {
        !matches!(self.mode, None | Some(TimerMode::Off))
    }
}

/// One change to one setting of a timer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimerEdit {
    /// Up to [`RadioType::timer_name_bytes`] letters.
    Name(String),
    Mode(TimerMode),
    Switch(Switch),
    /// In seconds, up to [`MAX_TIMER_START`]. 0 counts up.
    Start(u32),
    ShowsElapsed(bool),
    AnnouncesMinutes(bool),
    CountdownSound(CountdownSound),
    /// One of [`COUNTDOWN_STARTS`].
    CountdownStart(u8),
    AlsoVibrates(bool),
    Memory(TimerMemory),
}

impl TimerEdit {
    /// Changes one setting. A value that already means the same is left as it
    /// is written, even if it is out of range.
    pub(crate) fn apply(
        &self,
        timers: &mut Section,
        number: u8,
        radio: &RadioType,
    ) -> Result<(), Error> {
        if !(1..=TIMERS as u8).contains(&number) {
            return Err(Error::BadValue("a timer must be from 1 to 3"));
        }
        let entry = (number - 1).to_string();
        let now = Timer::read(&timers.reader(), &entry, number);
        let flag = |on: bool, now: bool| (if on { "1" } else { "0" }.to_owned(), on == now);
        let (key, (value, same)) = match self {
            TimerEdit::Name(name) => {
                let same = *name == now.name;
                if !same {
                    check_name(
                        name,
                        radio.timer_name_bytes,
                        "a timer's name is too long for the radio, or has something else than \
                         unaccented letters, digits and symbols",
                    )?;
                }
                ("name", (name.clone(), same))
            }
            TimerEdit::Mode(mode) => ("mode", (mode.code().to_owned(), Some(*mode) == now.mode)),
            TimerEdit::Switch(switch) => {
                if !switch.is_writable() {
                    return Err(Error::BadValue("not a switch"));
                }
                ("swtch", (switch.to_string(), *switch == now.switch))
            }
            TimerEdit::Start(start) => {
                let same = i64::from(*start) == i64::from(now.start);
                if !same && *start > MAX_TIMER_START {
                    return Err(Error::BadValue(
                        "a timer can start from 1165 hours, 5 minutes and 3 seconds at most",
                    ));
                }
                ("start", (start.to_string(), same))
            }
            TimerEdit::ShowsElapsed(on) => ("showElapsed", flag(*on, now.shows_elapsed)),
            TimerEdit::AnnouncesMinutes(on) => ("minuteBeep", flag(*on, now.announces_minutes)),
            TimerEdit::CountdownSound(sound) => (
                "countdownBeep",
                (sound.code().to_owned(), Some(*sound) == now.countdown_sound),
            ),
            TimerEdit::CountdownStart(seconds) => {
                let code = match seconds {
                    5 => "-2",
                    10 => "-1",
                    20 => "0",
                    30 => "1",
                    _ => {
                        return Err(Error::BadValue(
                            "a countdown can start to sound at 5, 10, 20 or 30 seconds",
                        ));
                    }
                };
                let same = Some(*seconds) == now.countdown_start;
                ("countdownStart", (code.to_owned(), same))
            }
            TimerEdit::AlsoVibrates(on) => ("extraHaptic", flag(*on, now.also_vibrates)),
            TimerEdit::Memory(memory) => (
                "persistent",
                (memory.code().to_owned(), Some(*memory) == now.memory),
            ),
        };
        if !same {
            timers.set(&[&entry, key], &value);
        }
        Ok(())
    }
}

/// Whether `saved` has what the radio makes of a timer of `sent` when it saves
/// it without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    let mut given = Timer::read(&sent.reader(), entry, 0);
    let view = Timer::read(&saved.reader(), entry, 0);
    if !switch_after_saving(&given.switch, &view.switch, radio) {
        return false;
    }
    given.switch = view.switch.clone();
    given.mode = given.mode.or(Some(TimerMode::Off));
    given.stored = view.stored;
    shorten(&mut given.name, radio.timer_name_bytes);
    given == view
}
