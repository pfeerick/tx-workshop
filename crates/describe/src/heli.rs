// SPDX-License-Identifier: GPL-3.0-or-later

//! The mix for a swashplate in words.

use tx_workshop_model::{SwashControl, Swashplate};

use crate::Described;

pub const SWASH: u8 = 1;

pub fn swash_type(swashplate: Option<Swashplate>) -> &'static str {
    match swashplate {
        Some(Swashplate::Off) => "Off",
        Some(Swashplate::Degrees120) => "120",
        Some(Swashplate::Degrees120Turned) => "120X",
        Some(Swashplate::Degrees140) => "140",
        Some(Swashplate::Degrees90) => "90",
        None => "Unknown",
    }
}

pub fn control_name(control: SwashControl) -> &'static str {
    match control {
        SwashControl::Collective => "Coll. pitch",
        SwashControl::Aileron => "Lateral cyc.",
        SwashControl::Elevator => "Long. cyc.",
    }
}

/// For its source and its weight.
pub fn titles(control: SwashControl) -> [&'static str; 2] {
    match control {
        SwashControl::Collective => ["Coll. pitch source", "Coll. pitch weight"],
        SwashControl::Aileron => ["Lateral cyc. source", "Lateral cyc. weight"],
        SwashControl::Elevator => ["Long. cyc. source", "Long. cyc. weight"],
    }
}

pub fn summaries(model: &Described) -> Vec<(u8, &'static str, String)> {
    let helicopter = &model.helicopter;
    let mut parts = vec![match helicopter.swashplate {
        Some(Swashplate::Off) => "Off".to_owned(),
        swashplate => format!("Swash type {}", swash_type(swashplate)),
    }];
    if helicopter.ring != 0 {
        parts.push(format!("swash ring {}", helicopter.ring));
    }
    if helicopter.swashplate != Some(Swashplate::Off) {
        parts.extend(helicopter.inputs.iter().map(|input| {
            let source = model.names.label(&input.source);
            let name = control_name(input.control);
            format!("{name} {source} {}%", input.weight)
        }));
    }
    vec![(SWASH, "Heli", parts.join(", "))]
}
