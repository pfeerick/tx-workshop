// SPDX-License-Identifier: GPL-3.0-or-later

//! The Timers screen, with the words that the radio uses.

use tx_workshop_model::{
    COUNTDOWN_STARTS, CountdownSound, MAX_TIMER_START, Model, Part, Timer, TimerEdit, TimerMemory,
    TimerMode,
};

use crate::describe::{self, Described};
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};

pub static PAGE: Page = Page {
    part: Part::Timers,
    id: "timer",
    columns: &[
        ("Timer", 72.),
        ("Name", 96.),
        ("Mode", 112.),
        ("Switch", 104.),
        ("Start", 88.),
    ],
    heading: |_| "A timer with a start time counts down from it. Without one, it counts up.".into(),
    rows,
    form,
};

fn mode(mode: TimerMode) -> &'static str {
    match mode {
        TimerMode::Off => "OFF",
        TimerMode::On => "ON",
        TimerMode::Start => "Start",
        TimerMode::Throttle => "Throttle",
        TimerMode::ThrottlePercent => "Throttle %",
        TimerMode::ThrottleStart => "Throttle Start",
    }
}

fn mode_help(mode: TimerMode) -> &'static str {
    match mode {
        TimerMode::Off => "The timer isn't used.",
        TimerMode::On => "Runs while the switch is on, or always without a switch.",
        TimerMode::Start => "Runs from the first time that the switch comes on.",
        TimerMode::Throttle => "Runs while the throttle isn't at idle.",
        TimerMode::ThrottlePercent => {
            "Runs as fast as the throttle is open, such as half speed at half throttle."
        }
        TimerMode::ThrottleStart => "Runs from the first time that the throttle opens.",
    }
}

fn mode_text(timer: &Timer) -> &'static str {
    // The radio turns off a mode that it doesn't know.
    timer.mode.map_or("Unknown", mode)
}

fn sound(sound: CountdownSound, also_vibrates: bool) -> String {
    let name = match sound {
        CountdownSound::Silent => "Silent",
        CountdownSound::Beeps => "Beeps",
        CountdownSound::Voice => "Voice",
        CountdownSound::Vibration => "Haptic",
    };
    match also_vibrates && sound != CountdownSound::Vibration {
        true => format!("{name} & Haptic"),
        false => name.into(),
    }
}

fn memory(memory: TimerMemory) -> &'static str {
    match memory {
        TimerMemory::None => "OFF",
        TimerMemory::UntilFlightReset => "Flight",
        TimerMemory::UntilTimerReset => "Manual Reset",
    }
}

/// Such as `5:00` or `1:05:00`.
fn time(seconds: i32) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let seconds = seconds.unsigned_abs();
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{sign}{minutes}:{rest:02}"),
        _ => format!("{sign}{hours}:{minutes:02}:{rest:02}"),
    }
}

fn parse_time(text: &str) -> Result<u32, String> {
    let wrong = || "Type minutes and seconds, such as 5:00".to_owned();
    let text = text.trim();
    if text.is_empty() || text == "0" {
        return Ok(0);
    }
    let parts: Vec<&str> = text.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return Err(wrong());
    }
    let mut seconds = 0_u64;
    for (index, part) in parts.iter().enumerate() {
        let is_number = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let number: u32 = part.parse().ok().filter(|_| is_number).ok_or_else(wrong)?;
        // The first can go on, as in 90:00.
        if index > 0 && number > 59 {
            return Err("Use up to 59 after a colon".into());
        }
        seconds = seconds * 60 + u64::from(number);
    }
    (u32::try_from(seconds).ok())
        .filter(|seconds| *seconds <= MAX_TIMER_START)
        .ok_or_else(|| format!("The longest time is {}", time(MAX_TIMER_START as i32)))
}

/// What the countdown sounds like, if it does.
fn countdown(timer: &Timer) -> Option<String> {
    let kind = timer.countdown_sound?;
    if timer.start <= 0 || (kind == CountdownSound::Silent && !timer.also_vibrates) {
        return None;
    }
    let text = sound(kind, timer.also_vibrates);
    Some(match timer.countdown_start {
        Some(start) => format!("{text} from {start} s"),
        None => text,
    })
}

fn tags(timer: &Timer) -> Vec<String> {
    let mut tags: Vec<String> = countdown(timer).into_iter().collect();
    if timer.announces_minutes {
        tags.push("Minute call".into());
    }
    if timer.start > 0 && timer.shows_elapsed {
        tags.push("Show Elapsed".into());
    }
    match timer.memory {
        Some(TimerMemory::None) => {}
        Some(kept) => tags.push(format!("Persistent: {}", memory(kept))),
        None => tags.push("Persistent: unknown".into()),
    }
    tags
}

pub fn summary(timer: &Timer, model: &Described) -> String {
    let mut parts = vec![mode_text(timer).to_owned()];
    if !timer.switch.is_none() {
        parts.push(format!(
            "switch {}",
            model.names.switch_label(&timer.switch)
        ));
    }
    if timer.start != 0 {
        parts.push(format!("from {}", time(timer.start)));
    }
    parts.extend(tags(timer));
    if !timer.name.is_empty() {
        parts.push(format!("“{}”", timer.name));
    }
    parts.join(", ")
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let row = |timer: &Timer| {
        let missing = describe::missing(&[], &[&timer.switch], model.radio);
        Row {
            number: timer.number,
            cells: vec![
                format!("Timer {}", timer.number),
                timer.name.clone(),
                mode_text(timer).into(),
                match timer.switch.is_none() {
                    true => "---".into(),
                    false => model.names.switch_label(&timer.switch),
                },
                match timer.start {
                    0 => "---".into(),
                    start => time(start),
                },
            ],
            tags: tags(timer),
            warnings: form::missing(&missing, model.radio).into_iter().collect(),
            curve: None,
            used: timer.is_used(),
            summary: format!("Timer {}: {}", timer.number, summary(timer, model)),
        }
    };
    model.timers.iter().map(row).collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let radio = model.radio;
    let Some(timer) = model.timers.iter().find(|timer| timer.number == number) else {
        return Layout::default();
    };
    let set = move |edit| move |model: &mut Model| model.edit_timer(number, edit, radio);

    let modes = TimerMode::ALL.iter();
    let modes = modes.map(|each| Choice::new(mode(*each), Some(*each)));
    let modes = form::with_current(modes.collect(), timer.mode, || mode_text(timer).into());
    let now = timer.mode;
    let mut rows = vec![vec![
        Control::text("Name", timer.name.clone(), "", move |text| {
            let name = form::name(text, radio.timer_name_bytes)?;
            Ok(set(TimerEdit::Name(name)))
        }),
        Control::choose("Mode", modes, &now, move |mode| {
            set(TimerEdit::Mode(mode.unwrap_or(TimerMode::Off)))
        }),
        Control::switch("Switch", document, "None", &timer.switch, move |switch| {
            set(TimerEdit::Switch(switch))
        }),
    ]];
    let start = Control::text("Start", time(timer.start), "", move |text| {
        Ok(set(TimerEdit::Start(parse_time(text)?)))
    });
    let minutes = Control::check(
        "Minute call",
        "Say every minute",
        timer.announces_minutes,
        move |on| set(TimerEdit::AnnouncesMinutes(on)),
    );
    let kept = [
        (TimerMemory::None, "OFF (starts again each time)"),
        (TimerMemory::UntilFlightReset, "Flight (until it is reset)"),
        (TimerMemory::UntilTimerReset, "Manual Reset"),
    ];
    let kept = kept.map(|(memory, label)| Choice::new(label, Some(memory)));
    let kept = form::with_current(kept.into(), timer.memory, || "Unknown".into());
    let kept = Control::choose("Persistent", kept, &timer.memory, move |memory| {
        set(TimerEdit::Memory(memory.unwrap_or(TimerMemory::None)))
    });
    rows.push(vec![start, minutes, kept.wide()]);

    // These always show, because typing a start time doesn't bring controls.
    let directions = vec![
        Choice::new("Show Remain", false),
        Choice::new("Show Elapsed", true),
    ];
    let current = (timer.countdown_sound, timer.also_vibrates);
    let sounds = [
        (CountdownSound::Silent, false),
        (CountdownSound::Beeps, false),
        (CountdownSound::Voice, false),
        (CountdownSound::Vibration, false),
        (CountdownSound::Beeps, true),
        (CountdownSound::Voice, true),
    ];
    let sounds = sounds.map(|(each, also)| Choice::new(sound(each, also), (Some(each), also)));
    let sounds = form::with_current(sounds.into(), current, || match current {
        (Some(each), also) => sound(each, also),
        (None, _) => "Unknown".into(),
    });
    let starts = COUNTDOWN_STARTS.map(|start| Choice::new(format!("{start} s"), Some(start)));
    let starts = form::with_current(starts.into(), timer.countdown_start, || "Unknown".into());
    rows.push(vec![
        Control::choose(
            "Direction",
            directions,
            &timer.shows_elapsed,
            move |elapsed| set(TimerEdit::ShowsElapsed(elapsed)),
        ),
        Control::choose("Countdown", sounds, &current, move |(kind, also)| {
            move |model: &mut Model| {
                if let Some(kind) = kind {
                    model.edit_timer(number, TimerEdit::CountdownSound(kind), radio)?;
                }
                model.edit_timer(number, TimerEdit::AlsoVibrates(also), radio)
            }
        }),
        Control::choose(
            "Countdown from",
            starts,
            &timer.countdown_start,
            move |start| set(TimerEdit::CountdownStart(start.unwrap_or(20))),
        ),
    ]);
    let mut notes = Vec::new();
    notes.extend(timer.mode.map(|mode| mode_help(mode).to_owned()));
    notes.push("Direction and countdown only matter with a start time.".into());
    Layout {
        rows,
        notes,
        ..Layout::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_can_be_typed_as_they_are_shown() {
        for (seconds, text) in [
            (0, "0:00"),
            (65, "1:05"),
            (3600, "1:00:00"),
            (MAX_TIMER_START, "1165:05:03"),
        ] {
            assert_eq!(time(seconds as i32), text);
            assert_eq!(parse_time(text), Ok(seconds));
        }
        assert_eq!(parse_time(" 90:00 "), Ok(5400));
        assert_eq!(parse_time(""), Ok(0));
        assert_eq!(time(-5), "-0:05");
        for wrong in ["5", "a:00", "5:60", "1:2:3:4", "5:", "-1:00", "1165:05:04"] {
            assert!(parse_time(wrong).is_err(), "{wrong}");
        }
    }
}
