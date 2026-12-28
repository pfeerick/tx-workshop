// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use jiff::civil::DateTime;

use crate::field::{self, Form};

/// What a column holds, to group them in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A sensor of the model.
    Telemetry,
    /// A stick, or the wheel and trigger of a radio for cars.
    Stick,
    /// A knob or slider.
    Knob,
    Switch,
    /// A button that the radio calls SW1, SW2 and so on.
    Button,
    /// A logical switch, counted from 1.
    LogicalSwitch(u8),
    /// A channel, counted from 1.
    Channel(u8),
    /// The radio's own battery.
    Battery,
}

/// One value in the log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Number(f64),
    /// Latitude and longitude in degrees.
    Place(f64, f64),
    Moment(DateTime),
    /// Such as the flight mode that the model reports.
    Text(&'a str),
}

/// The lowest and highest value of some lines, with the line where each is
/// first, and the average.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub lowest: (usize, f64),
    pub highest: (usize, f64),
    pub average: f64,
}

/// One thing that the log follows, such as a sensor or a stick.
#[derive(Clone, Debug)]
pub struct Column {
    name: String,
    unit: String,
    kind: Kind,
    is_constant: bool,
    data: Data,
}

#[derive(Clone, Debug)]
enum Data {
    Numbers {
        values: Rows<f64>,
        decimals: u8,
    },
    Places(Rows<Option<(f64, f64)>>),
    Moments(Rows<Option<DateTime>>),
    Texts {
        /// Each text once.
        texts: Vec<String>,
        /// Which of them each line has.
        values: Rows<Option<u32>>,
    },
    /// One of the logical switches in the lines.
    Bit(Arc<Rows<Option<u64>>>, u8),
}

/// A value for each line. Most columns of a log never change, and then this
/// keeps the value only once.
#[derive(Clone, Debug)]
pub(crate) struct Rows<T> {
    first: Option<T>,
    count: usize,
    /// Empty as long as all are the same.
    each: Vec<T>,
}

impl<T: Copy> Rows<T> {
    pub fn new() -> Rows<T> {
        Rows {
            first: None,
            count: 0,
            each: Vec::new(),
        }
    }

    pub fn push(&mut self, value: T, is_same: impl Fn(T, T) -> bool) {
        let first = *self.first.get_or_insert(value);
        if self.each.is_empty() && !is_same(first, value) {
            self.each.resize(self.count, first);
        }
        // Lines that differ from the first one come after at least one.
        if !self.each.is_empty() {
            self.each.push(value);
        }
        self.count += 1;
    }

    pub fn get(&self, row: usize) -> Option<T> {
        match self.each.is_empty() {
            true => self.first.filter(|_| row < self.count),
            false => self.each.get(row).copied(),
        }
    }
}

/// Reads the values of a column.
pub(crate) enum Reader {
    Numbers(Rows<f64>, u8),
    Places(Rows<Option<(f64, f64)>>),
    Moments(Rows<Option<DateTime>>),
    Texts(HashMap<String, u32>, Rows<Option<u32>>),
    Bits(Rows<Option<u64>>),
}

impl Reader {
    /// For a column whose values have these forms.
    pub fn new(forms: &[Form]) -> Reader {
        let filled = || forms.iter().filter(|form| **form != Form::Empty);
        let decimals = |form: &Form| match form {
            Form::Decimals(decimals) => *decimals,
            _ => 0,
        };
        let only = |form: Form| filled().count() > 0 && filled().all(|other| *other == form);
        if only(Form::Bits) {
            Reader::Bits(Rows::new())
        } else if only(Form::Place) {
            Reader::Places(Rows::new())
        } else if only(Form::Moment) {
            Reader::Moments(Rows::new())
        } else if filled().all(|form| form.is_number()) {
            Reader::Numbers(Rows::new(), filled().map(decimals).max().unwrap_or(0))
        } else {
            Reader::Texts(HashMap::new(), Rows::new())
        }
    }

    /// `None` for a line that doesn't have a value for this column.
    pub fn push(&mut self, field: Option<&str>) {
        let field = field.filter(|field| !field.is_empty());
        match self {
            Reader::Numbers(values, _) => {
                let number = field.and_then(field::number).unwrap_or(f64::NAN);
                values.push(number, |a, b| a == b || a.is_nan() && b.is_nan());
            }
            Reader::Places(values) => values.push(field.and_then(field::place), |a, b| a == b),
            Reader::Moments(values) => values.push(field.and_then(field::moment), |a, b| a == b),
            Reader::Bits(values) => values.push(field.and_then(field::bits), |a, b| a == b),
            Reader::Texts(texts, values) => {
                let text = field.map(field::text).filter(|text| !text.is_empty());
                let number = text.map(|text| {
                    let next = texts.len() as u32;
                    let known = texts.get(text).copied();
                    known.unwrap_or_else(|| *texts.entry(text.to_owned()).or_insert(next))
                });
                values.push(number, |a, b| a == b);
            }
        }
    }

    /// Usually one column. The logical switches become one each, but only those
    /// that were on at some time, as the file doesn't tell which ones exist.
    pub fn finish(self, name: String, mut unit: String, mut kind: Kind) -> Vec<Column> {
        // A knob with a name that `is_knob` doesn't know.
        let turns = |values: &Rows<f64>| {
            let mut all = (0..values.count).filter_map(|row| values.get(row));
            all.any(|value| value.abs() > 1.)
        };
        if let Reader::Numbers(values, _) = &self
            && kind == Kind::Switch
            && turns(values)
        {
            kind = Kind::Knob;
        }
        if matches!(kind, Kind::Stick | Kind::Knob) {
            unit = "%".into();
        }
        let (is_constant, data) = match self {
            Reader::Numbers(values, decimals) => {
                (values.each.is_empty(), Data::Numbers { values, decimals })
            }
            Reader::Places(values) => (values.each.is_empty(), Data::Places(values)),
            Reader::Moments(values) => (values.each.is_empty(), Data::Moments(values)),
            Reader::Texts(numbers, values) => {
                let mut texts = vec![String::new(); numbers.len()];
                for (text, number) in numbers {
                    texts[number as usize] = text;
                }
                (values.each.is_empty(), Data::Texts { texts, values })
            }
            Reader::Bits(values) => {
                let words = || (0..values.count).map(|row| values.get(row).flatten());
                let ever_on = words().flatten().fold(0, |all, word| all | word);
                let always_on = words().fold(u64::MAX, |all, word| all & word.unwrap_or(0));
                let values = Arc::new(values);
                let used = (0..64).filter(|bit| ever_on >> bit & 1 == 1);
                return used
                    .map(|bit| Column {
                        name: format!("L{:02}", bit + 1),
                        unit: String::new(),
                        kind: Kind::LogicalSwitch(bit + 1),
                        is_constant: always_on >> bit & 1 == 1,
                        data: Data::Bit(values.clone(), bit),
                    })
                    .collect();
            }
        };
        vec![Column {
            name,
            unit,
            kind,
            is_constant,
            data,
        }]
    }
}

impl Column {
    /// The name in the file, such as `RxBt`, `Rud` or `SA`. Sensors can have the
    /// same name as each other.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The unit after its numbers, or nothing. Sticks and knobs are in percent.
    pub fn unit(&self) -> &str {
        &self.unit
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Whether it has numbers, or switches, that a graph can show. The others
    /// are text, positions and times.
    pub fn has_graph(&self) -> bool {
        matches!(self.data, Data::Numbers { .. } | Data::Bit(..))
    }

    /// Whether it jumps from one value to the next, as switches do, so that a
    /// graph shouldn't slope between them.
    pub fn is_stepped(&self) -> bool {
        matches!(
            self.kind,
            Kind::Switch | Kind::Button | Kind::LogicalSwitch(_)
        )
    }

    /// Whether every line has the same value, or none. Usually most channels.
    pub fn is_constant(&self) -> bool {
        self.is_constant
    }

    /// How many decimals its numbers have.
    pub fn decimals(&self) -> u8 {
        match (&self.data, self.kind) {
            (_, Kind::Stick | Kind::Knob) => 1,
            (Data::Numbers { decimals, .. }, _) => *decimals,
            _ => 0,
        }
    }

    /// The value in a line, or `None` if it has none, such as telemetry while
    /// there is no connection.
    pub fn value(&self, row: usize) -> Option<Value<'_>> {
        match &self.data {
            Data::Numbers { .. } | Data::Bit(..) => self.number(row).map(Value::Number),
            Data::Places(values) => values.get(row)?.map(|(lat, lon)| Value::Place(lat, lon)),
            Data::Moments(values) => values.get(row)?.map(Value::Moment),
            Data::Texts { texts, values } => {
                let text = values.get(row)??;
                Some(Value::Text(&texts[text as usize]))
            }
        }
    }

    /// The same for a graph. Switches are -1 up, 0 in the middle and 1 down, and
    /// buttons and logical switches -1 or 0 off and 1 on.
    pub fn number(&self, row: usize) -> Option<f64> {
        match &self.data {
            Data::Numbers { values, .. } => {
                let value = values.get(row).filter(|value| !value.is_nan())?;
                Some(match self.kind {
                    Kind::Stick | Kind::Knob => value * 100. / 1024.,
                    _ => value,
                })
            }
            Data::Bit(words, bit) => Some((words.get(row)?? >> bit & 1) as f64),
            _ => None,
        }
    }

    /// The value in words, with its unit, such as `16.8 V`, `↓` or `On`.
    pub fn text(&self, row: usize) -> Option<String> {
        Some(match self.value(row)? {
            Value::Number(number) => self.number_text(number),
            Value::Place(latitude, longitude) => format!("{latitude:.6}, {longitude:.6}"),
            Value::Moment(time) => time.strftime("%Y-%m-%d %H:%M:%S").to_string(),
            Value::Text(text) => text.to_owned(),
        })
    }

    /// A number of this column in the same words, such as the highest one.
    pub fn number_text(&self, number: f64) -> String {
        let is_on = number > 0.;
        match self.kind {
            Kind::Switch if number < 0. => "↑".into(),
            Kind::Switch if is_on => "↓".into(),
            Kind::Switch => "-".into(),
            Kind::Button | Kind::LogicalSwitch(_) if is_on => "On".into(),
            Kind::Button | Kind::LogicalSwitch(_) => "Off".into(),
            _ => {
                let decimals = usize::from(self.decimals());
                let text = format!("{number:.decimals$}");
                // Such as -0.04 with one decimal.
                let is_zero = !text.bytes().any(|b| (b'1'..=b'9').contains(&b));
                let text = text.strip_prefix('-').filter(|_| is_zero).unwrap_or(&text);
                match &*self.unit {
                    "" => text.to_owned(),
                    unit @ ("%" | "°") => format!("{text}{unit}"),
                    unit => format!("{text} {unit}"),
                }
            }
        }
    }

    /// `None` if no line has a number.
    pub fn summary(&self, rows: Range<usize>) -> Option<Summary> {
        let mut numbers = rows.filter_map(|row| Some((row, self.number(row)?)));
        let first = numbers.next()?;
        let (mut lowest, mut highest, mut sum, mut count) = (first, first, first.1, 1.);
        for (row, number) in numbers {
            if number < lowest.1 {
                lowest = (row, number);
            }
            if number > highest.1 {
                highest = (row, number);
            }
            sum += number;
            count += 1.;
        }
        Some(Summary {
            lowest,
            highest,
            average: sum / count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_value_that_never_changes_once() {
        let mut rows = Rows::new();
        for value in [5, 5, 5] {
            rows.push(value, |a, b| a == b);
        }
        assert!(rows.each.is_empty());
        assert_eq!((rows.get(2), rows.get(3)), (Some(5), None));
        for value in [6, 5] {
            rows.push(value, |a, b| a == b);
        }
        let values: Vec<_> = (0..6).map(|row| rows.get(row)).collect();
        assert_eq!(values, [Some(5), Some(5), Some(5), Some(6), Some(5), None]);
    }
}
