// SPDX-License-Identifier: GPL-3.0-or-later

//! Sensors, and what applies to all of them, in words.

use tx_workshop_model::{
    BatteryCell, COMBINED_SOURCES, Calculation, Numbered, Reading, Sensor, SensorCombination,
    SensorKind, SensorSource, SourceKind, Unit,
};

use crate::Described;
use crate::number::Format;

pub const ALARMS: u8 = 101;
pub const CLIMB: u8 = 102;
pub const LIST: u8 = 103;
pub const NONE: &str = "---";
pub const UNKNOWN: &str = "Unknown";

pub fn combination(how: SensorCombination) -> &'static str {
    match how {
        SensorCombination::Sum => "Add",
        SensorCombination::Average => "Average",
        SensorCombination::Lowest => "Minimum",
        SensorCombination::Highest => "Maximum",
        SensorCombination::Product => "Multiply",
    }
}

pub fn formula(calculation: &Calculation) -> &'static str {
    match calculation {
        Calculation::Combine { how, .. } => combination(*how),
        Calculation::Total { .. } => "Totalize",
        Calculation::Consumption { .. } => "Consumpt (mAh used)",
        Calculation::Cell { .. } => "Cell",
        Calculation::Distance { .. } => "Distance",
    }
}

pub fn cell_name(cell: BatteryCell) -> &'static str {
    match cell {
        BatteryCell::Lowest => "Lowest",
        BatteryCell::Cell1 => "1",
        BatteryCell::Cell2 => "2",
        BatteryCell::Cell3 => "3",
        BatteryCell::Cell4 => "4",
        BatteryCell::Cell5 => "5",
        BatteryCell::Cell6 => "6",
        BatteryCell::Cell7 => "7",
        BatteryCell::Cell8 => "8",
        BatteryCell::Highest => "Highest",
        BatteryCell::Difference => "Delta",
    }
}

pub fn unit_name(unit: Option<Unit>) -> &'static str {
    match unit {
        None => UNKNOWN,
        Some(Unit::None) => NONE,
        Some(Unit::Cells) => "Cells",
        Some(Unit::DateTime) => "Date and time",
        Some(Unit::Position) => "GPS",
        Some(Unit::BitField) => "Bit field",
        Some(Unit::Text) => "Text",
        Some(unit) => unit.label(),
    }
}

pub fn find(number: u8, model: &Described) -> Option<&Sensor> {
    model.sensors.iter().find(|sensor| sensor.number == number)
}

/// Such as `Sensor 3 Curr`.
pub fn sensor_name(number: u8, model: &Described) -> String {
    let Some(index) = number.checked_sub(1) else {
        return NONE.into();
    };
    if find(number, model).is_none() {
        let shown = model.names.number(Numbered::Sensor, number.into());
        return format!("Sensor {shown} (missing)");
    }
    let kind = SourceKind::Telemetry {
        sensor: index,
        reading: Reading::Now,
    };
    model.names.label(&kind.into())
}

pub fn source_name(source: SensorSource, model: &Described) -> String {
    let (name, negative) = match source {
        SensorSource::None => return NONE.into(),
        SensorSource::Sensor { number, negative } => (sensor_name(number, model), negative),
        SensorSource::Variable { number, negative } => {
            let kind = SourceKind::GlobalVariable(number.saturating_sub(1));
            (model.names.label(&kind.into()), negative)
        }
    };
    format!("{}{name}", if negative { "-" } else { "" })
}

pub fn calculation(calculation: &Calculation, model: &Described) -> String {
    let name = |number| sensor_name(number, model);
    let formula = formula(calculation);
    match calculation {
        Calculation::Combine { how, sources } => {
            let used = used_sources(*how);
            let sources = sources.iter().take(used);
            let mut sources: Vec<_> = sources
                .filter(|source| **source != SensorSource::None)
                .map(|source| source_name(*source, model))
                .collect();
            if model.is_neutral {
                // The order makes no difference.
                sources.sort_unstable();
            }
            match sources.is_empty() {
                true => format!("{formula}: nothing yet"),
                false => format!("{formula}: {}", sources.join(", ")),
            }
        }
        Calculation::Total { sensor } | Calculation::Consumption { sensor } => {
            format!("{formula}: {}", name(*sensor))
        }
        Calculation::Cell { sensor, cell } => {
            let cell = cell.map_or(UNKNOWN, cell_name);
            format!("{formula} {cell}: {}", name(*sensor))
        }
        Calculation::Distance { position, altitude } => {
            format!("{formula}: {}, {}", name(*position), name(*altitude))
        }
    }
}

pub fn used_sources(how: SensorCombination) -> usize {
    match how {
        SensorCombination::Product => 2,
        _ => COMBINED_SOURCES,
    }
}

pub fn value(sensor: &Sensor, model: &Described) -> String {
    match &sensor.kind {
        SensorKind::Received { .. } => "From the receiver".into(),
        SensorKind::Calculated(how) => calculation(how, model),
        _ => "Unknown formula".into(),
    }
}

/// The settings that most sensors leave alone.
pub fn extras(sensor: &Sensor) -> Vec<String> {
    let mut extras = Vec::new();
    if let SensorKind::Received { ratio, offset, .. } = sensor.kind {
        let (first, second) = ratio_titles(sensor);
        if ratio != 0 {
            extras.push(format!("{first} {ratio}"));
        }
        if offset != 0 {
            extras.push(format!("{second} {}", offset_format(sensor).text(offset)));
        }
    }
    let flags = [
        (sensor.starts_at_zero, "Auto Offset"),
        (sensor.only_positive, "Positive"),
        (sensor.is_smoothed, "Filter"),
        (sensor.keeps_value, "Persistent"),
        (sensor.is_logged, "Logs"),
    ];
    let on = flags.into_iter().filter(|(on, _)| *on);
    extras.extend(on.map(|(_, label)| label.to_owned()));
    extras
}

pub fn ratio_titles(sensor: &Sensor) -> (&'static str, &'static str) {
    match sensor.unit {
        Some(Unit::Rpm) => ("Blades", "Multiplier"),
        _ => ("Ratio", "Offset"),
    }
}

pub fn offset_format(sensor: &Sensor) -> Format {
    match sensor.unit {
        Some(Unit::Rpm) => Format::Whole(""),
        _ => Format::of_sensor(sensor),
    }
}

pub fn alarms_text(model: &Described) -> String {
    let setup = &model.telemetry;
    match setup.has_alarms {
        true => format!(
            "Low alarm {}, critical alarm {}",
            setup.low_alarm, setup.critical_alarm
        ),
        false => "Disabled".into(),
    }
}

pub fn climb_text(model: &Described) -> String {
    let climb = &model.telemetry.climb_tones;
    let Some(sensor) = climb.sensor else {
        return "No source".into();
    };
    let tenths = Format::Decimals(1, "");
    format!(
        "{}, range {} to {} m/s, center {} to {} m/s, {}",
        sensor_name(sensor, model),
        climb.lowest,
        climb.highest,
        tenths.text(climb.center_lowest),
        tenths.text(climb.center_highest),
        if climb.is_center_silent {
            "silent"
        } else {
            "tone"
        }
    )
}

pub fn list_text(model: &Described) -> String {
    let setup = &model.telemetry;
    let mut on = Vec::new();
    if setup.shows_instances {
        on.push("Show instance ID");
    }
    if setup.ignores_instances {
        on.push("Ignore instances");
    }
    match on.is_empty() {
        true => NONE.into(),
        false => on.join(", "),
    }
}

pub fn settings(model: &Described) -> [(u8, &'static str, String); 3] {
    [
        (ALARMS, "Signal alarms", alarms_text(model)),
        (CLIMB, "Variometer", climb_text(model)),
        (LIST, "Instances", list_text(model)),
    ]
}

/// Everything on the screen, each with its label and what it says now.
pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let sensors = model.sensors.iter().map(|sensor| {
        let mut parts = vec![value(sensor, model)];
        if sensor.unit != Some(Unit::None) {
            parts.push(unit_name(sensor.unit).into());
        }
        if sensor.precision != 0 {
            parts.push(match sensor.precision {
                1 => "1 decimal".into(),
                places => format!("{places} decimals"),
            });
        }
        parts.extend(extras(sensor));
        let label = sensor_name(sensor.number, model);
        (sensor.number, label, parts.join(", "))
    });
    let settings = settings(model).into_iter();
    sensors
        .chain(settings.map(|(number, label, text)| (number, label.into(), text)))
        .collect()
}
