// SPDX-License-Identifier: GPL-3.0-or-later

//! The name, the trims, the throttle and the others in words.

use tx_workshop_model::{Stick, StickFilter, TrimDisplay, TrimStep};

use crate::Described;

pub const GENERAL: u8 = 1;
pub const TRIMS: u8 = 2;
pub const THROTTLE: u8 = 3;
pub const OTHER: u8 = 4;

pub fn trim_step(step: TrimStep) -> &'static str {
    match step {
        TrimStep::Exponential => "Exponential",
        TrimStep::ExtraFine => "Extra Fine",
        TrimStep::Fine => "Fine",
        TrimStep::Medium => "Medium",
        TrimStep::Coarse => "Coarse",
    }
}

pub fn trim_display(display: TrimDisplay) -> &'static str {
    match display {
        TrimDisplay::Never => "No",
        TrimDisplay::AfterChange => "Change",
        TrimDisplay::Always => "Yes",
    }
}

pub fn stick_filter(filter: StickFilter) -> &'static str {
    match filter {
        StickFilter::Radio => "Global",
        StickFilter::Off => "Off",
        StickFilter::On => "On",
    }
}

pub fn stick(stick: Stick) -> &'static str {
    match stick {
        Stick::Rudder => "Rud",
        Stick::Elevator => "Ele",
        Stick::Throttle => "Thr",
        Stick::Aileron => "Ail",
        Stick::Steering => "ST",
        Stick::Trigger => "TH",
    }
}

pub const UNKNOWN: &str = "Unknown";

/// Each group with what it says now.
pub fn summaries(model: &Described) -> Vec<(u8, &'static str, String)> {
    let setup = &model.setup;
    let text = |parts: Vec<String>| parts.join(", ");
    let mut general = vec![match setup.name.is_empty() {
        true => "No name".into(),
        false => format!("“{}”", setup.name),
    }];
    if !setup.labels.is_empty() {
        general.push(format!("labels {}", setup.labels.join(" and ")));
    }
    if !setup.picture.is_empty() && model.radio.has_model_pictures() {
        general.push(format!("picture {}", setup.picture));
    }
    let mut trims = vec![
        format!("Step {}", setup.trim_step.map_or(UNKNOWN, trim_step)),
        format!(
            "display {}",
            setup.trim_display.map_or(UNKNOWN, trim_display)
        ),
    ];
    if setup.extended_trims {
        trims.push("extended".into());
    }
    let mut throttle = vec![format!(
        "Source {}",
        model.names.label(&setup.throttle_source)
    )];
    if setup.throttle_reversed {
        throttle.push("reversed".into());
    }
    if setup.trims_idle_only {
        throttle.push("trim idle only".into());
    }
    if setup.throttle_trim != Some(Stick::Throttle) {
        let trim = setup.throttle_trim.map_or(UNKNOWN, stick);
        throttle.push(format!("trim switch {trim}"));
    }
    let filter = setup.stick_filter.map_or(UNKNOWN, stick_filter);
    let mut other = vec![format!("ADC filter {filter}")];
    if !setup.center_beeps.is_empty() {
        let beeps = setup.center_beeps.iter();
        let beeps: Vec<_> = beeps
            .map(|control| model.names.label(&control.clone().into()))
            .collect();
        other.push(format!("beep when centered {}", beeps.join(" and ")));
    }
    vec![
        (GENERAL, "Model", text(general)),
        (TRIMS, "Trims", text(trims)),
        (THROTTLE, "Throttle", text(throttle)),
        (OTHER, "Other", text(other)),
    ]
}
