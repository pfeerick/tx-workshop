// SPDX-License-Identifier: GPL-3.0-or-later

//! Timers in words.

use tx_workshop_model::{CountdownSound, Timer, TimerMemory, TimerMode};

use crate::Described;

pub fn mode(mode: TimerMode) -> &'static str {
    match mode {
        TimerMode::Off => "OFF",
        TimerMode::On => "ON",
        TimerMode::Start => "Start",
        TimerMode::Throttle => "Throttle",
        TimerMode::ThrottlePercent => "Throttle %",
        TimerMode::ThrottleStart => "Throttle Start",
    }
}

pub fn mode_text(timer: &Timer) -> &'static str {
    // The radio turns off a mode that it doesn't know.
    timer.mode.map_or("Unknown", mode)
}

pub fn sound(sound: CountdownSound, also_vibrates: bool) -> String {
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

pub fn memory(memory: TimerMemory) -> &'static str {
    match memory {
        TimerMemory::None => "OFF",
        TimerMemory::UntilFlightReset => "Flight",
        TimerMemory::UntilTimerReset => "Manual Reset",
    }
}

/// Such as `5:00` or `1:05:00`.
pub fn time(seconds: i32) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let seconds = seconds.unsigned_abs();
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{sign}{minutes}:{rest:02}"),
        _ => format!("{sign}{hours}:{minutes:02}:{rest:02}"),
    }
}

/// What the countdown sounds like, if it does.
pub fn countdown(timer: &Timer) -> Option<String> {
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

pub fn tags(timer: &Timer) -> Vec<String> {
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
