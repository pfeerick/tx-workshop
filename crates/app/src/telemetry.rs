// SPDX-License-Identifier: GPL-3.0-or-later

//! The Telemetry screen: the model's sensors, and what applies to all of them.

use tx_workshop_model::{
    BatteryCell, CLIMB_CENTERS, CLIMB_SPEEDS, COMBINED_SOURCES, Calculation, MAX_PRECISION,
    MAX_SENSOR_NAME_BYTES, MAX_SENSOR_NUMBER, MAX_SIGNAL_ALARM, Model, Part, Reading, Sensor,
    SensorCombination, SensorEdit, SensorKind, SensorSource, SourceKind, TelemetryEdit, Unit,
};

use crate::describe::Described;
use crate::document::Document;
use crate::entry_form::{Action, Control, Layout};
use crate::entry_table::{Add, Page, Row};
use crate::form::{self, Choice};
use crate::number::Format;
use crate::parts;

pub static PAGE: Page = Page {
    part: Part::Telemetry,
    id: "telemetry",
    columns: &[("Sensor", 180.), ("Unit", 90.), ("Value", 0.)],
    heading,
    rows,
    form,
    add: Some(Add {
        label: "Add calculated sensor",
        is_full,
        add: |model, radio| model.add_sensor("Calc", empty(SensorCombination::Sum), radio),
    }),
};

// Past the most sensors that a radio can have.
const ALARMS: u8 = 101;
const CLIMB: u8 = 102;
const LIST: u8 = 103;
#[cfg(test)]
pub const NUMBERS: [u8; 7] = [1, 2, 3, 4, ALARMS, CLIMB, LIST];
/// Written for the tests. It goes at the end of a model.
#[cfg(test)]
pub const TEST_SENSORS: &str = "\
telemetrySensors:
   0:
      type: TYPE_CUSTOM
      id1:
         id: 528
      id2:
         instance: 3
      label: Volt
      unit: 1
      prec: 1
      logs: 1
      cfg:
         custom:
            ratio: 510
            offset: -25
   1:
      type: TYPE_CUSTOM
      label: Curr
      unit: 2
      prec: 2
   2:
      type: TYPE_CALCULATED
      id2:
         formula: FORMULA_MULTIPLY
      label: Watt
      unit: 15
      prec: 0
      cfg:
         calc:
            sources:
               0:
                  val: 1
               1:
                  val: -7
   3:
      type: TYPE_CUSTOM
      label: GPS
      unit: 40
";

const SOURCE_TITLES: [&str; COMBINED_SOURCES] = ["Source 1", "Source 2", "Source 3", "Source 4"];
const NONE: &str = "---";
const UNKNOWN: &str = "Unknown";
const AMPS: [Unit; 2] = [Unit::Amps, Unit::Milliamps];
const SPEEDS: [Unit; 2] = [Unit::MetersPerSecond, Unit::FeetPerSecond];
const HEIGHTS: [Unit; 2] = [Unit::Meters, Unit::Feet];

fn empty(how: SensorCombination) -> Calculation {
    let sources = [SensorSource::None; COMBINED_SOURCES];
    Calculation::Combine { how, sources }
}

fn combination(how: SensorCombination) -> &'static str {
    match how {
        SensorCombination::Sum => "Add",
        SensorCombination::Average => "Average",
        SensorCombination::Lowest => "Minimum",
        SensorCombination::Highest => "Maximum",
        SensorCombination::Product => "Multiply",
    }
}

fn formula(calculation: &Calculation) -> &'static str {
    match calculation {
        Calculation::Combine { how, .. } => combination(*how),
        Calculation::Total { .. } => "Totalize",
        Calculation::Consumption { .. } => "Consumpt (mAh used)",
        Calculation::Cell { .. } => "Cell",
        Calculation::Distance { .. } => "Distance",
    }
}

fn cell_name(cell: BatteryCell) -> &'static str {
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

fn unit_name(unit: Option<Unit>) -> &'static str {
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

fn find(number: u8, model: &Described) -> Option<&Sensor> {
    model.sensors.iter().find(|sensor| sensor.number == number)
}

/// Such as `Sensor 3 Curr`.
fn sensor_name(number: u8, model: &Described) -> String {
    let Some(index) = number.checked_sub(1) else {
        return NONE.into();
    };
    if find(number, model).is_none() {
        return format!("Sensor {number} (missing)");
    }
    let kind = SourceKind::Telemetry {
        sensor: index,
        reading: Reading::Now,
    };
    model.names.label(&kind.into())
}

fn source_name(source: SensorSource, model: &Described) -> String {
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

fn calculation(calculation: &Calculation, model: &Described) -> String {
    let name = |number| sensor_name(number, model);
    let formula = formula(calculation);
    match calculation {
        Calculation::Combine { how, sources } => {
            let used = used_sources(*how);
            let sources = sources.iter().take(used);
            let sources: Vec<_> = sources
                .filter(|source| **source != SensorSource::None)
                .map(|source| source_name(*source, model))
                .collect();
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

fn used_sources(how: SensorCombination) -> usize {
    match how {
        SensorCombination::Product => 2,
        _ => COMBINED_SOURCES,
    }
}

fn value(sensor: &Sensor, model: &Described) -> String {
    match &sensor.kind {
        SensorKind::Received { .. } => "From the receiver".into(),
        SensorKind::Calculated(how) => calculation(how, model),
        _ => "Unknown formula".into(),
    }
}

/// The settings that most sensors leave alone.
fn extras(sensor: &Sensor) -> Vec<String> {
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

fn ratio_titles(sensor: &Sensor) -> (&'static str, &'static str) {
    match sensor.unit {
        Some(Unit::Rpm) => ("Blades", "Multiplier"),
        _ => ("Ratio", "Offset"),
    }
}

fn offset_format(sensor: &Sensor) -> Format {
    match sensor.unit {
        Some(Unit::Rpm) => Format::Whole(""),
        _ => Format::of_sensor(sensor),
    }
}

fn alarms_text(model: &Described) -> String {
    let setup = &model.telemetry;
    match setup.has_alarms {
        true => format!(
            "Low alarm {}, critical alarm {}",
            setup.low_alarm, setup.critical_alarm
        ),
        false => "Disabled".into(),
    }
}

fn climb_text(model: &Described) -> String {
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

fn list_text(model: &Described) -> String {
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

fn settings(model: &Described) -> [(u8, &'static str, String); 3] {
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

fn is_full(document: &Document) -> bool {
    let model = document.described();
    let count = |number: &u8| find(*number, model).is_some();
    (1..=model.radio.sensors).all(|number| count(&number))
}

fn heading(document: &Document) -> String {
    let model = document.described();
    format!(
        "{} of {} sensors. The radio adds the ones that the receiver sends, with Discover new.",
        model.sensors.len(),
        model.radio.sensors
    )
}

fn warnings(sensor: &Sensor, model: &Described) -> Vec<String> {
    let mut warnings = Vec::new();
    match &sensor.kind {
        SensorKind::Calculated(calculation) => {
            let used = calculation.sensors();
            if used.iter().any(|number| find(*number, model).is_none()) {
                warnings.push("It uses a sensor that isn't there.".into());
            }
        }
        SensorKind::Received { .. } => {}
        _ => warnings.push(
            "The app doesn't know this formula. The radio takes it for Add, without sources."
                .into(),
        ),
    }
    if sensor.number > model.radio.sensors {
        warnings.push("The radio has no room for this sensor.".into());
    }
    warnings
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let mut summaries = summaries(model).into_iter();
    let mut rows = Vec::new();
    for sensor in &model.sensors {
        let Some((number, label, text)) = summaries.next() else {
            break;
        };
        rows.push(Row {
            number,
            summary: format!("{label}: {text}"),
            cells: vec![label, unit_name(sensor.unit).into(), value(sensor, model)],
            tags: extras(sensor),
            warnings: warnings(sensor, model),
            curve: None,
            used: true,
        });
    }
    rows.extend(settings(model).map(|(number, label, text)| Row {
        cells: vec![label.into(), String::new(), text.clone()],
        ..Row::setting(number, label.into(), text)
    }));
    rows
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    match number {
        ALARMS => alarms_form(model),
        CLIMB => climb_form(model),
        LIST => list_form(model),
        _ => match find(number, model) {
            Some(sensor) => sensor_form(sensor, document),
            None => Layout::default(),
        },
    }
}

/// Reads a number that has to be in a range.
fn number_in(text: &str, format: Format, lowest: i32, highest: i32) -> Result<i32, String> {
    let number = format.parse(text)?;
    match (lowest..=highest).contains(&number) {
        true => Ok(number),
        false => Err(format!(
            "Type a number from {} to {}",
            format.text(lowest),
            format.text(highest)
        )),
    }
}

/// The sensors with one of these units, or all for no units, apart from the
/// sensor that asks.
fn sensor_choices(model: &Described, asking: u8, units: &[Unit]) -> Vec<Choice<u8>> {
    let mut choices = vec![Choice::new(NONE, 0)];
    let fits = |sensor: &&Sensor| {
        let unit = sensor.unit.unwrap_or(Unit::None);
        let is_there = (1..=model.radio.sensors).contains(&sensor.number);
        is_there && sensor.number != asking && (units.is_empty() || units.contains(&unit))
    };
    let sensors = model.sensors.iter().filter(fits);
    choices.extend(
        sensors.map(|sensor| Choice::new(sensor_name(sensor.number, model), sensor.number)),
    );
    choices
}

fn sensor_form(sensor: &Sensor, document: &Document) -> Layout {
    let model = document.described();
    let (number, radio) = (sensor.number, model.radio);
    let set = move |edit| move |model: &mut Model| model.edit_sensor(number, edit, radio);
    // The others hold something else than a number.
    let has_number = sensor.unit.is_none_or(Unit::is_offered);
    let mut notes = Vec::new();

    let mut first = vec![Control::name(
        "Name",
        &sensor.name,
        MAX_SENSOR_NAME_BYTES,
        move |name| set(SensorEdit::Name(name)),
    )];
    if has_number {
        let units = Unit::ALL.iter().filter(|unit| unit.is_offered());
        let units = units.map(|unit| Choice::new(unit_name(Some(*unit)), Some(*unit)));
        let units = form::with_current(units.collect(), sensor.unit, || UNKNOWN.into());
        first.push(
            Control::choose("Unit", units, &sensor.unit, move |unit| {
                set(SensorEdit::Unit(unit.unwrap_or(Unit::None)))
            })
            .medium(),
        );
        let places = (0..=MAX_PRECISION).map(|places| {
            let example = match places {
                0 => "0",
                1 => "0.0",
                _ => "0.00",
            };
            Choice::new(example, places)
        });
        let now = sensor.precision;
        let places = form::with_current(places.collect(), now, || now.to_string());
        first.push(
            Control::choose("Precision", places, &now, move |places| {
                set(SensorEdit::Precision(places))
            })
            .medium(),
        );
    } else {
        let unit = unit_name(sensor.unit);
        notes.push(format!(
            "Its value is of the kind {unit}, which can't change."
        ));
    }

    let mut rows = vec![first];
    match &sensor.kind {
        SensorKind::Received {
            id,
            instance,
            ratio,
            offset,
            ..
        } => {
            notes.push(format!(
                "The receiver sends it, with ID {id:04X} and instance {instance}."
            ));
            if has_number && sensor.unit.is_some() {
                let (first, second) = ratio_titles(sensor);
                let whole = Format::Whole("");
                let offsets = offset_format(sensor);
                rows.push(vec![
                    Control::text(first, ratio.to_string(), "", move |text| {
                        let ratio = number_in(text, whole, 0, MAX_SENSOR_NUMBER)?;
                        Ok(set(SensorEdit::Ratio(ratio)))
                    }),
                    Control::text(second, offsets.text(*offset), offsets.unit(), move |text| {
                        let furthest = MAX_SENSOR_NUMBER;
                        let offset = number_in(text, offsets, -furthest, furthest)?;
                        Ok(set(SensorEdit::Offset(offset)))
                    }),
                ]);
                if sensor.unit != Some(Unit::Rpm) {
                    notes.push(
                        "A ratio of 510 doubles the value and 128 halves it. 0 and 255 leave it \
                         as it is. The offset is added after that."
                            .into(),
                    );
                }
            }
        }
        SensorKind::Calculated(calculation) => {
            rows.extend(calculation_rows(
                sensor,
                Some(calculation),
                model,
                &mut notes,
            ));
        }
        _ => {
            rows.extend(calculation_rows(sensor, None, model, &mut notes));
        }
    }

    let is_calculated = !matches!(sensor.kind, SensorKind::Received { .. });
    let mut checks = Vec::new();
    if has_number {
        checks.push(Control::check(
            "Auto Offset",
            "The first value is zero",
            sensor.starts_at_zero,
            move |on| set(SensorEdit::StartsAtZero(on)),
        ));
        checks.push(Control::check(
            "Positive",
            "Below zero becomes 0",
            sensor.only_positive,
            move |on| set(SensorEdit::OnlyPositive(on)),
        ));
        checks.push(Control::check(
            "Filter",
            "Average of the last values",
            sensor.is_smoothed,
            move |on| set(SensorEdit::IsSmoothed(on)),
        ));
    }
    if is_calculated {
        checks.push(Control::check(
            "Persistent",
            "Kept when turned off",
            sensor.keeps_value,
            move |on| set(SensorEdit::KeepsValue(on)),
        ));
    }
    checks.push(Control::check(
        "Logs",
        "In log files",
        sensor.is_logged,
        move |on| set(SensorEdit::IsLogged(on)),
    ));
    rows.push(checks);

    let uses = document.model().sensor_uses(number);
    if !uses.is_empty() {
        notes.push(format!(
            "Used in {}. If you delete it, what uses it still asks for sensor {number}, and the \
             next sensor that you add can take that number.",
            parts::names(&uses)
        ));
    }
    Layout {
        rows,
        notes,
        buttons: vec![
            Action::new(
                "Copy",
                "Adds a sensor with the same settings.",
                is_full(document),
                move || move |model: &mut Model| model.copy_sensor(number, radio).map(|_| ()),
            ),
            Action::new(
                "Delete sensor",
                "Removes this sensor. The others keep their numbers.",
                false,
                move || move |model: &mut Model| model.delete_sensor(number),
            )
            .deleting(),
        ],
        ..Layout::default()
    }
}

/// What each formula starts with, when it takes over from another one.
fn formulas(sensor: &Sensor, now: Option<&Calculation>, model: &Described) -> Vec<Calculation> {
    let sources = match now {
        Some(Calculation::Combine { sources, .. }) => *sources,
        _ => {
            let mut sources = [SensorSource::None; COMBINED_SOURCES];
            let used = now.map(Calculation::sensors).unwrap_or_default();
            for (source, number) in sources.iter_mut().zip(used) {
                let negative = false;
                *source = SensorSource::Sensor { number, negative };
            }
            sources
        }
    };
    let used = now.map(Calculation::sensors).unwrap_or_default();
    // One that is used already, or else the first that fits.
    let pick = |units: &[Unit]| {
        let choices = sensor_choices(model, sensor.number, units);
        let mut fitting = choices.iter().map(|choice| choice.value).skip(1);
        let first = fitting.clone().next().unwrap_or(0);
        fitting
            .find(|number| used.contains(number))
            .unwrap_or(first)
    };
    let combinations = SensorCombination::ALL.iter();
    let mut formulas: Vec<_> = combinations
        .map(|how| Calculation::Combine { how: *how, sources })
        .collect();
    formulas.extend([
        Calculation::Total { sensor: pick(&[]) },
        Calculation::Cell {
            sensor: pick(&[Unit::Cells]),
            cell: Some(BatteryCell::Lowest),
        },
        Calculation::Consumption {
            sensor: pick(&AMPS),
        },
        Calculation::Distance {
            position: pick(&[Unit::Position]),
            altitude: pick(&HEIGHTS),
        },
    ]);
    if let Some(now) = now {
        for other in &mut formulas {
            if formula(other) == formula(now) {
                *other = *now;
            }
        }
    }
    formulas
}

fn calculation_rows(
    sensor: &Sensor,
    now: Option<&Calculation>,
    model: &Described,
    notes: &mut Vec<String>,
) -> Vec<Vec<Control>> {
    let (number, radio) = (sensor.number, model.radio);
    let set = move |calculation| {
        move |model: &mut Model| {
            model.edit_sensor(number, SensorEdit::Calculation(calculation), radio)
        }
    };
    let choices = formulas(sensor, now, model).into_iter();
    let choices = choices.map(|each| Choice::new(formula(&each), Some(each)));
    let current = now.copied();
    let choices = form::with_current(choices.collect(), current, || UNKNOWN.into());
    let mut first = vec![Control::choose(
        "Formula",
        choices,
        &current,
        move |chosen| set(chosen.unwrap_or(empty(SensorCombination::Sum))),
    )];
    let pick = |title, now: u8, units: &[Unit], change: fn(Calculation, u8) -> Calculation| {
        let choices = sensor_choices(model, number, units);
        let choices = form::with_current(choices, now, || sensor_name(now, model));
        Control::choose(title, choices, &now, move |sensor| {
            set(change(
                current.unwrap_or(empty(SensorCombination::Sum)),
                sensor,
            ))
        })
    };
    match now {
        None => vec![first],
        Some(Calculation::Combine { how, sources }) => {
            let (how, sources) = (*how, *sources);
            let used = used_sources(how);
            let mut rows = vec![first];
            let mut pairs = Vec::new();
            for (index, source) in sources.iter().take(used).enumerate() {
                let change = move |source| {
                    let mut sources = sources;
                    sources[index] = source;
                    set(Calculation::Combine { how, sources })
                };
                pairs.push(source_control(index, *source, number, model, change));
            }
            while !pairs.is_empty() {
                let rest = pairs.split_off(pairs.len().min(2));
                rows.push(pairs);
                pairs = rest;
            }
            notes.push(
                "A global variable counts in the sensor's decimals: 20 is 2.0 with one decimal."
                    .into(),
            );
            rows
        }
        Some(Calculation::Total { sensor }) => {
            first.push(pick(SOURCE_TITLES[0], *sensor, &[], |_, sensor| {
                Calculation::Total { sensor }
            }));
            notes.push("Adds up every value that comes in.".into());
            vec![first]
        }
        Some(Calculation::Consumption { sensor }) => {
            first.push(pick("Current sensor", *sensor, &AMPS, |_, sensor| {
                Calculation::Consumption { sensor }
            }));
            notes.push("Needs a sensor in A or mA.".into());
            vec![first]
        }
        Some(Calculation::Cell { sensor, cell }) => {
            let (sensor, cell) = (*sensor, *cell);
            first.push(pick(
                "Cell sensor",
                sensor,
                &[Unit::Cells],
                |now, sensor| {
                    let cell = match now {
                        Calculation::Cell { cell, .. } => cell,
                        _ => None,
                    };
                    let cell = cell.or(Some(BatteryCell::Lowest));
                    Calculation::Cell { sensor, cell }
                },
            ));
            let cells = BatteryCell::ALL.iter();
            let cells = cells.map(|cell| Choice::new(cell_name(*cell), Some(*cell)));
            let cells = form::with_current(cells.collect(), cell, || UNKNOWN.into());
            first.push(Control::choose("Cell index", cells, &cell, move |cell| {
                set(Calculation::Cell { sensor, cell })
            }));
            notes.push("Needs a sensor that sends the voltage of each cell.".into());
            vec![first]
        }
        Some(Calculation::Distance { position, altitude }) => {
            first.push(pick(
                "GPS sensor",
                *position,
                &[Unit::Position],
                |now, position| match now {
                    Calculation::Distance { altitude, .. } => {
                        Calculation::Distance { position, altitude }
                    }
                    now => now,
                },
            ));
            first.push(pick(
                "Alt sensor",
                *altitude,
                &HEIGHTS,
                |now, altitude| match now {
                    Calculation::Distance { position, .. } => {
                        Calculation::Distance { position, altitude }
                    }
                    now => now,
                },
            ));
            notes.push("How far the model is from where it started.".into());
            vec![first]
        }
    }
}

fn source_control<C>(
    index: usize,
    now: SensorSource,
    asking: u8,
    model: &Described,
    change: impl Fn(SensorSource) -> C + Copy + 'static,
) -> Control
where
    C: FnOnce(&mut Model) -> Result<(), tx_workshop_model::Error> + 'static,
{
    let is_negative = match now {
        SensorSource::None => false,
        SensorSource::Sensor { negative, .. } | SensorSource::Variable { negative, .. } => negative,
    };
    let with_sign = |source, negative| match source {
        SensorSource::None => SensorSource::None,
        SensorSource::Sensor { number, .. } => SensorSource::Sensor { number, negative },
        SensorSource::Variable { number, .. } => SensorSource::Variable { number, negative },
    };
    let sensors = sensor_choices(model, asking, &[]).into_iter();
    let mut choices: Vec<_> = sensors
        .map(|choice| {
            let source = match choice.value {
                0 => SensorSource::None,
                number => SensorSource::Sensor {
                    number,
                    negative: false,
                },
            };
            Choice::new(choice.label, source)
        })
        .collect();
    choices.extend((1..=model.radio.global_variables).map(|number| {
        let source = SensorSource::Variable {
            number,
            negative: false,
        };
        Choice::new(source_name(source, model), source)
    }));
    let plain = with_sign(now, false);
    let choices = form::with_current(choices, plain, || source_name(plain, model));
    Control::choose(SOURCE_TITLES[index], choices, &plain, move |source| {
        change(with_sign(source, is_negative))
    })
    .with_check(
        "Minus",
        is_negative,
        now == SensorSource::None,
        move |negative| change(with_sign(now, negative)),
    )
}

fn set(edit: TelemetryEdit) -> impl FnOnce(&mut Model) -> Result<(), tx_workshop_model::Error> {
    move |model: &mut Model| model.edit_telemetry(edit)
}

fn alarms_form(model: &Described) -> Layout {
    let setup = &model.telemetry;
    let alarm = |title, now: i32, edit: fn(i32) -> TelemetryEdit| {
        Control::text(title, now.to_string(), "", move |text| {
            let signal = number_in(text, Format::Whole(""), 0, MAX_SIGNAL_ALARM)?;
            Ok(set(edit(signal)))
        })
    };
    Layout {
        rows: vec![vec![
            alarm("Low alarm", setup.low_alarm, TelemetryEdit::LowAlarm),
            alarm(
                "Critical alarm",
                setup.critical_alarm,
                TelemetryEdit::CriticalAlarm,
            ),
            Control::check(
                "Telemetry alarms",
                "Disable telemetry alarms",
                !setup.has_alarms,
                |off| set(TelemetryEdit::HasAlarms(!off)),
            ),
        ]],
        notes: vec![
            "The radio warns when the signal falls below these numbers. New models have 45 and 42."
                .into(),
        ],
        ..Layout::default()
    }
}

fn climb_form(model: &Described) -> Layout {
    let climb = &model.telemetry.climb_tones;
    let choices = sensor_choices(model, 0, &SPEEDS);
    let now = climb.sensor.unwrap_or(0);
    let choices = form::with_current(choices, now, || sensor_name(now, model));
    let field = |title, now: i32, format: Format, (from, to), edit: fn(i32) -> TelemetryEdit| {
        Control::text(title, format.text(now), format.unit(), move |text| {
            Ok(set(edit(number_in(text, format, from, to)?)))
        })
    };
    let speeds = (*CLIMB_SPEEDS.start(), *CLIMB_SPEEDS.end());
    let centers = (*CLIMB_CENTERS.start(), *CLIMB_CENTERS.end());
    let (whole, tenths) = (Format::Whole("m/s"), Format::Decimals(1, "m/s"));
    let silent = vec![Choice::new("Tone", false), Choice::new("Silent", true)];
    Layout {
        rows: vec![
            vec![Control::choose("Source", choices, &now, |sensor| {
                set(TelemetryEdit::ClimbSensor((sensor != 0).then_some(sensor)))
            })],
            vec![
                field(
                    "Range from",
                    climb.lowest,
                    whole,
                    speeds,
                    TelemetryEdit::ClimbLowest,
                ),
                field(
                    "Range to",
                    climb.highest,
                    whole,
                    speeds,
                    TelemetryEdit::ClimbHighest,
                ),
            ],
            vec![
                field(
                    "Center from",
                    climb.center_lowest,
                    tenths,
                    centers,
                    TelemetryEdit::ClimbCenterLowest,
                ),
                field(
                    "Center to",
                    climb.center_highest,
                    tenths,
                    centers,
                    TelemetryEdit::ClimbCenterHighest,
                ),
                Control::choose("In the center", silent, &climb.is_center_silent, |silent| {
                    set(TelemetryEdit::IsClimbCenterSilent(silent))
                })
                .medium(),
            ],
        ],
        notes: vec![
            "The source is a sensor in m/s or ft/s. The tone changes with the climb inside the \
             range, and stays the same in the center."
                .into(),
            "You also need a Vario special function to hear the tones.".into(),
        ],
        ..Layout::default()
    }
}

fn list_form(model: &Described) -> Layout {
    let setup = &model.telemetry;
    Layout {
        rows: vec![vec![
            Control::check(
                "Show instance ID",
                "In the radio's list of sensors",
                setup.shows_instances,
                |on| set(TelemetryEdit::ShowsInstances(on)),
            ),
            Control::check(
                "Ignore instances",
                "A sensor takes its value from any receiver",
                setup.ignores_instances,
                |on| set(TelemetryEdit::IgnoresInstances(on)),
            ),
        ]],
        ..Layout::default()
    }
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;
    use crate::test_card::TestCard;

    #[test]
    fn describes_sensors() {
        let card = TestCard::new();
        card.write(&format!("{}{TEST_SENSORS}", card.read()));
        let document = Document::new(card.model(), &RadioSettings::from_bytes(b""));
        let rows = rows(&document);
        let texts: Vec<_> = rows.iter().map(|row| row.summary.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Sensor 1 Volt: From the receiver, V, 1 decimal, Ratio 510, Offset -2.5, Logs",
                "Sensor 2 Curr: From the receiver, A, 2 decimals",
                "Sensor 3 Watt: Multiply: Sensor 1 Volt, -Sensor 7 (missing), W",
                "Sensor 4 GPS: From the receiver, GPS",
                "Signal alarms: Low alarm 45, critical alarm 42",
                "Variometer: No source",
                "Instances: ---",
            ]
        );
        assert!(rows[0].warnings.is_empty());
        assert_eq!(rows[2].warnings.len(), 1);
        assert!(heading(&document).starts_with("4 of 60 sensors"));
        assert!(!is_full(&document));
    }
}
