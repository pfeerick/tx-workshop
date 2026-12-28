// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::ops::Range;
use std::path::Path;

use jiff::civil::DateTime;

use crate::column::{Column, Kind, Reader};
use crate::error::{Error, Result};
use crate::field::{self, Form};
use crate::lines::{self, Lines, Match, Problem};

/// About 40 hours of logging every tenth of a second. Real logs are far smaller.
pub const MAX_LOG_BYTES: u64 = 400_000_000;

/// The radio writes a line at least every 25.5 seconds, so after a longer pause
/// it logs anew.
const LONGEST_PAUSE: i64 = 30_000;

/// Units of values that are never all zero while telemetry comes in.
const LIVE_UNITS: [&str; 4] = ["V", "dB", "dBm", "%"];

/// A log file, read as a whole.
#[derive(Clone, Debug)]
pub struct Log {
    columns: Vec<Column>,
    parts: Vec<Part>,
    notes: Vec<Note>,
    has_dates: bool,
    /// For each line, see [`Line::time`](lines::Line).
    times: Vec<i64>,
    /// For each line, the milliseconds since its part began.
    elapsed: Vec<u32>,
    /// For each line, whether there was no telemetry.
    is_lost: Vec<bool>,
}

/// Lines without a long pause between them, usually one flight. A file has
/// several if the radio keeps one log a day.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub rows: Range<usize>,
    /// How long it lasts.
    pub seconds: f64,
}

/// Something that a person should know about the file, as a sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// The line where it starts, if it isn't about the whole file.
    pub row: Option<usize>,
}

impl Log {
    /// Reads a file. Call it away from the user interface thread.
    pub fn open(path: &Path) -> Result<Log> {
        let failed = |source| Error::Read {
            path: path.to_owned(),
            source,
        };
        let file = File::open(path).map_err(failed)?;
        if file.metadata().map_err(failed)?.len() > MAX_LOG_BYTES {
            return Err(Error::TooLarge);
        }
        let mut bytes = Vec::new();
        let mut file = file.take(MAX_LOG_BYTES + 1);
        file.read_to_end(&mut bytes).map_err(failed)?;
        Log::parse(&bytes)
    }

    /// Reads the contents of a file.
    pub fn parse(bytes: &[u8]) -> Result<Log> {
        if bytes.len() as u64 > MAX_LOG_BYTES {
            return Err(Error::TooLarge);
        }
        let text = String::from_utf8_lossy(bytes);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let lines = Lines::read(text).ok_or(Error::NotALog)?;
        if lines.lines.is_empty() {
            return Err(Error::NoLines);
        }
        let times: Vec<i64> = lines.lines.iter().map(|line| line.time).collect();
        let (parts, elapsed) = parts(&times, lines.has_dates);
        let mut log = Log {
            columns: Vec::new(),
            parts,
            notes: Vec::new(),
            has_dates: lines.has_dates,
            times,
            elapsed,
            is_lost: Vec::new(),
        };
        let matches = lines.matches();
        log.read_values(&lines, &matches);
        log.add_notes(&lines, &matches);
        Ok(log)
    }

    fn read_values(&mut self, lines: &Lines, matches: &[Match]) {
        // The headings can be repeated with others, and two sensors can have the
        // same name. The first of a name is one column everywhere.
        let mut columns = Vec::new();
        let mut known = HashMap::new();
        let mut columns_of = Vec::new();
        for heading in &lines.headings {
            let mut seen = HashMap::new();
            let numbers = heading.names.iter().skip(heading.telemetry_start);
            let numbers = numbers.map(|name| {
                let times = seen
                    .entry(&*name.written)
                    .and_modify(|n| *n += 1)
                    .or_insert(0);
                *known.entry((&*name.written, *times)).or_insert_with(|| {
                    columns.push((name, Vec::<Form>::new()));
                    columns.len() - 1
                })
            });
            columns_of.push(numbers.collect::<Vec<usize>>());
        }
        // For each stretch, where in the line the value of each column is.
        let mut places = Vec::new();
        for (stretch, found) in lines.stretches.iter().zip(matches) {
            let heading = &lines.headings[stretch.heading];
            let mut place_of = vec![None; columns.len()];
            let its_places = &found.places[heading.telemetry_start..];
            for (column, place) in columns_of[stretch.heading].iter().zip(its_places) {
                place_of[*column] = *place;
                if let Some(place) = place {
                    let forms = &mut columns[*column].1;
                    if !forms.contains(&stretch.forms[*place]) {
                        forms.push(stretch.forms[*place]);
                    }
                }
            }
            places.push(place_of);
        }
        let mut readers: Vec<Reader> = columns
            .iter()
            .map(|(_, forms)| Reader::new(forms))
            .collect();
        let shows_loss = columns
            .iter()
            .any(|(name, _)| name.kind == Kind::Telemetry && LIVE_UNITS.contains(&&*name.unit));
        let mut fields = Vec::new();
        for ((stretch, found), place_of) in lines.stretches.iter().zip(matches).zip(places) {
            for line in &lines.lines[stretch.lines.clone()] {
                field::split(line.text, &mut fields);
                let telemetry = found.telemetry.clone().filter(|_| shows_loss);
                let is_lost = telemetry.is_some_and(|telemetry| {
                    !telemetry.is_empty() && fields[telemetry].iter().all(|field| is_zero(field))
                });
                self.is_lost.push(is_lost);
                for ((reader, place), (name, _)) in readers.iter_mut().zip(&place_of).zip(&columns)
                {
                    let is_there = !is_lost || name.kind != Kind::Telemetry;
                    reader.push(place.filter(|_| is_there).map(|place| fields[place]));
                }
            }
        }
        self.columns = columns
            .into_iter()
            .zip(readers)
            .flat_map(|((name, _), reader)| {
                reader.finish(name.name.clone(), name.unit.clone(), name.kind)
            })
            .collect();
    }

    fn add_notes(&mut self, lines: &Lines, matches: &[Match]) {
        let mut notes = notes_on(lines, matches);
        for note in &mut notes {
            let time = note.row.and_then(|row| self.time_text(row));
            note.text = match time {
                Some(time) => format!("From {time} on, {}", note.text),
                None => note.text.replacen("the", "The", 1),
            };
        }
        if lines.is_cut_off {
            notes.push(Note {
                text: "The last line isn’t complete, so it is left out. That happens when the \
                       radio is switched off or loses power while it logs."
                    .into(),
                row: None,
            });
        }
        if lines.broken > 0 {
            let (count, are) = match lines.broken {
                1 => ("One line is".into(), "is"),
                count => (format!("{count} lines are"), "are"),
            };
            notes.push(Note {
                text: format!("{count} damaged and {are} left out."),
                row: None,
            });
        }
        self.notes = notes;
    }

    /// The columns in the order of the file, without the date and time.
    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// What is wrong or missing. Show these with the graph.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// How many lines there are, without the headings and damaged ones.
    pub fn rows(&self) -> usize {
        self.times.len()
    }

    /// The date and time of a line on the radio's clock, which can be wrong.
    /// `None` for radios without a clock.
    pub fn clock(&self, row: usize) -> Option<DateTime> {
        let time = self.times.get(row).filter(|_| self.has_dates)?;
        Some(lines::to_clock(*time))
    }

    /// The time of a line in words: `05:41:07.100`, or for radios without a clock
    /// `6.1 s after the radio was switched on`.
    pub fn time_text(&self, row: usize) -> Option<String> {
        let time = *self.times.get(row)?;
        Some(match self.has_dates {
            true => lines::to_clock(time).strftime("%H:%M:%S%.3f").to_string(),
            false => format!(
                "{:.1} s after the radio was switched on",
                time as f64 / 1000.
            ),
        })
    }

    /// The part that a line is in.
    pub fn part_of(&self, row: usize) -> Option<usize> {
        let part = self.parts.partition_point(|part| part.rows.end <= row);
        (part < self.parts.len()).then_some(part)
    }

    /// Seconds from the start of its part to a line, for the axis of a graph.
    pub fn seconds(&self, row: usize) -> f64 {
        f64::from(self.elapsed[row]) / 1000.
    }

    /// The line of a part that is nearest to a time on that axis, such as where
    /// the pointer is.
    pub fn row_at(&self, part: usize, seconds: f64) -> usize {
        let rows = self.parts[part].rows.clone();
        let next = self.first_from(&rows, seconds);
        if next == rows.start {
            return next;
        }
        let before = next - 1;
        let is_nearer = |row: usize| seconds - self.seconds(before) > self.seconds(row) - seconds;
        match next < rows.end && is_nearer(next) {
            true => next,
            false => before,
        }
    }

    /// The first of these lines that isn't before a time.
    pub(crate) fn first_from(&self, rows: &Range<usize>, seconds: f64) -> usize {
        let before = |time: &u32| f64::from(*time) / 1000. < seconds;
        rows.start + self.elapsed[rows.clone()].partition_point(before)
    }

    /// Whether there was no telemetry in a line. The radio writes zeros then, and
    /// this leaves them out, so that the lowest voltage isn't always 0. Firmware
    /// up to 2.10 repeats the last values instead, and nothing in the file tells.
    pub fn is_lost(&self, row: usize) -> bool {
        self.is_lost.get(row).copied().unwrap_or(false)
    }

    /// The columns to show first: up to four that change and that people mostly
    /// look for.
    pub fn suggested(&self) -> Vec<usize> {
        const SENSORS: [&[&str]; 4] = [
            &["RxBt", "VFAS", "Cels", "A1", "Batt"],
            &["Curr"],
            &["RQly", "RSSI", "1RSS"],
            &["Alt", "GAlt"],
        ];
        let changes = |column: &Column| column.has_graph() && !column.is_constant();
        let find = |names: &&[&str]| {
            names.iter().find_map(|name| {
                let is_it = |column: &Column| {
                    column.kind() == Kind::Telemetry && column.name() == *name && changes(column)
                };
                self.columns.iter().position(is_it)
            })
        };
        let found: Vec<usize> = SENSORS.iter().filter_map(find).collect();
        if !found.is_empty() {
            return found;
        }
        let of_kind = |kind| {
            let columns = self.columns.iter().enumerate();
            let its = columns.filter(move |(_, column)| column.kind() == kind && changes(column));
            its.map(|(index, _)| index).take(4).collect::<Vec<usize>>()
        };
        let mut kinds = [Kind::Telemetry, Kind::Stick].into_iter().map(of_kind);
        kinds.find(|found| !found.is_empty()).unwrap_or_default()
    }
}

/// Whether a value is what the radio writes for a sensor without telemetry: 0,
/// nothing, empty text or an empty date.
fn is_zero(field: &str) -> bool {
    field.bytes().all(|b| b"0.-: \"".contains(&b))
}

/// Splits lines at long pauses, and counts the time in each part.
fn parts(times: &[i64], has_dates: bool) -> (Vec<Part>, Vec<u32>) {
    let mut parts: Vec<Part> = Vec::new();
    let mut elapsed: Vec<u32> = Vec::with_capacity(times.len());
    let mut start = 0;
    let mut end = |rows: Range<usize>, elapsed: &[u32]| {
        let last = elapsed.last().copied().unwrap_or(0);
        parts.push(Part {
            rows,
            seconds: f64::from(last) / 1000.,
        });
    };
    // The last two steps forward. The smaller one is what a step back stands for,
    // as the other can be the clock being set.
    let mut steps = [0; 2];
    for (row, time) in times.iter().enumerate() {
        let step = match row.checked_sub(1) {
            Some(before) => time.saturating_sub(times[before]),
            None => 0,
        };
        // Without a clock, going back means that the radio was switched on again.
        // A clock can be set while it runs, as GPS does, which moves it a little.
        let is_new = step > LONGEST_PAUSE || step < if has_dates { -LONGEST_PAUSE } else { 0 };
        if is_new {
            end(start..row, &elapsed);
            start = row;
            steps = [0; 2];
        }
        let since_start = match row > start {
            true => {
                let step = match u32::try_from(step) {
                    Ok(step) => {
                        steps = [if row == start + 1 { step } else { steps[1] }, step];
                        step
                    }
                    Err(_) => steps[0].min(steps[1]),
                };
                elapsed[row - 1].saturating_add(step)
            }
            false => 0,
        };
        elapsed.push(since_start);
    }
    end(start..times.len(), &elapsed);
    (parts, elapsed)
}

/// Notes on columns that don't fit the headings, each only once.
fn notes_on(lines: &Lines, matches: &[Match]) -> Vec<Note> {
    let mut notes: Vec<Note> = Vec::new();
    let problems = lines.stretches.iter().zip(matches);
    for (stretch, problem) in problems.filter_map(|(at, found)| Some((at, found.problem?))) {
        let text = match problem {
            Problem::Headings => {
                "the values don’t fit the headings, so only logical switches, channels and the \
                 radio’s battery are shown. That happens if a sensor or switch has a comma in \
                 its name."
                    .into()
            }
            Problem::Added(count) => {
                let (values, are) = match count {
                    1 => ("one value".to_owned(), "isn’t"),
                    _ => (format!("{count} values"), "aren’t"),
                };
                format!(
                    "each line has {values} more than the headings, which {are} shown. Sensors \
                     were probably added while the radio kept the same file."
                )
            }
            Problem::Telemetry => {
                "the telemetry has other columns than the headings say, so it isn’t shown. The \
                 sensors were probably changed while the radio kept the same file."
                    .into()
            }
            Problem::Controls => {
                "the sticks, knobs and switches can’t be told apart, because the headings don’t \
                 fit, so they aren’t shown. A switch or knob was probably changed while the \
                 radio kept the same file."
                    .into()
            }
            Problem::Both => {
                "the values don’t fit the headings any more, so only logical switches, channels \
                 and the radio’s battery are shown. Sensors or switches were probably changed \
                 while the radio kept the same file."
                    .into()
            }
            Problem::Some => {
                "a column looks different from before, so it isn’t shown there. A sensor was \
                 probably changed while the radio kept the same file."
                    .into()
            }
        };
        if !notes.iter().any(|note| note.text == text) {
            let row = (problem != Problem::Headings).then_some(stretch.lines.start);
            notes.push(Note { text, row });
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_is_set_doesnt_split_a_flight() {
        let times = [0, 500, 1000, -200, 300, 800, 31_000, 61_001, 61_501];
        let (parts, elapsed) = parts(&times, true);
        let rows: Vec<_> = parts.iter().map(|part| part.rows.clone()).collect();
        assert_eq!(rows, [0..6, 6..7, 7..9]);
        assert_eq!(elapsed, [0, 500, 1000, 1500, 2000, 2500, 0, 0, 500]);
        assert_eq!(parts[0].seconds, 2.5);
    }

    #[test]
    fn a_clock_that_is_set_twice_moves_a_flight_only_once() {
        let times = [0, 500, 1000, 25_000, 24_800, 25_300];
        let (_, elapsed) = parts(&times, true);
        assert_eq!(elapsed, [0, 500, 1000, 25_000, 25_500, 26_000]);
    }

    #[test]
    fn a_counter_that_goes_back_starts_a_new_part() {
        let (parts, elapsed) = parts(&[610, 1110, 610, 1110], false);
        assert_eq!(parts.len(), 2);
        assert_eq!(elapsed, [0, 500, 0, 500]);
    }

    #[test]
    fn knows_what_the_radio_writes_without_telemetry() {
        for zero in ["0", "0.00", "", "\"\"", "   0-00-00 00:00:00"] {
            assert!(is_zero(zero), "{zero}");
        }
        for value in ["-0.05", "10", "\"ACRO\"", "2026-12-28 00:00:00"] {
            assert!(!is_zero(value), "{value}");
        }
    }
}
