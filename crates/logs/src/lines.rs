// SPDX-License-Identifier: GPL-3.0-or-later

//! Finds the lines of a log, and works out which value belongs to which heading.
//!
//! The radio writes the headings once, when it makes the file. If the columns
//! change later, because a sensor is found while it logs, or because the radio
//! keeps one file a day and the model was edited in between, the new lines have
//! other columns than the headings say. This notices that from the number and
//! the form of the values, and drops values rather than show them under the
//! wrong heading.

use std::ops::Range;

use jiff::civil::{DateTime, date};

use crate::field::{self, Form};
use crate::heading::Heading;

pub struct Lines<'a> {
    pub headings: Vec<Heading>,
    pub lines: Vec<Line<'a>>,
    /// Lines in a row with the same columns.
    pub stretches: Vec<Stretch>,
    /// How many lines couldn't be read.
    pub broken: usize,
    /// Whether the last line was cut off, as when the battery is pulled.
    pub is_cut_off: bool,
    pub has_dates: bool,
}

pub struct Line<'a> {
    pub text: &'a str,
    /// Milliseconds since the start of 1970, or since the radio was switched on
    /// if it has no clock.
    pub time: i64,
}

pub struct Stretch {
    pub heading: usize,
    pub lines: Range<usize>,
    pub forms: Vec<Form>,
}

/// What the values of a stretch are.
pub struct Match {
    /// For each heading, which value of the line belongs to it.
    pub places: Vec<Option<usize>>,
    /// Which values of the line are telemetry, if that is certain.
    pub telemetry: Option<Range<usize>>,
    pub problem: Option<Problem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The headings don't fit the first lines below them.
    Headings,
    /// This many values more than there are headings, which come after the known
    /// telemetry.
    Added(usize),
    /// The telemetry has other columns.
    Telemetry,
    /// The controls have, or it isn't clear which of the two.
    Controls,
    /// Both are unclear.
    Both,
    /// Only some columns look different.
    Some,
}

impl<'a> Lines<'a> {
    /// `None` if the text doesn't start with headings.
    pub fn read(text: &'a str) -> Option<Lines<'a>> {
        let mut pieces = text.split('\n').peekable();
        let first = pieces.next()?.trim_end_matches('\r');
        let heading = Heading::parse(first)?;
        let mut found = Lines {
            has_dates: heading.telemetry_start == 2,
            headings: vec![heading],
            lines: Vec::new(),
            stretches: Vec::new(),
            broken: 0,
            is_cut_off: false,
        };
        let mut heading = 0;
        let mut fields = Vec::new();
        let mut forms = Vec::new();
        while let Some(piece) = pieces.next() {
            let text = piece.trim_end_matches('\r');
            if text.trim().is_empty() {
                continue;
            }
            let has_end = pieces.peek().is_some();
            if text.starts_with("Date,") || text.starts_with("Time,") {
                let repeated = Heading::parse(text).filter(|new| {
                    new.telemetry_start == found.headings[0].telemetry_start && has_end
                });
                match repeated {
                    Some(new) => {
                        heading = found.headings.len();
                        found.headings.push(new);
                    }
                    None => found.broken += 1,
                }
                continue;
            }
            let columns = &found.headings[heading];
            // After a power cut, the next line follows on the unfinished one.
            let second = second_start(text).filter(|_| found.has_dates);
            found.broken += usize::from(second.is_some());
            let text = second.unwrap_or(text);
            let line = read_line(text, columns, &mut fields, &mut forms);
            let last = found.stretches.last_mut();
            let last = last.filter(|stretch| stretch.heading == heading);
            let fits = last.as_ref().is_some_and(|stretch| stretch.fits(&forms));
            // Without a date, it only shows from the lines around it.
            let is_joined = !found.has_dates
                && last.as_ref().is_some_and(|stretch| {
                    let count = stretch.forms.len();
                    let next = pieces.peek().map(|next| next.trim_end_matches('\r'));
                    forms.len() > count
                        && next.is_some_and(|next| {
                            field::split(next, &mut fields);
                            fields.len() == count
                        })
                });
            // Without its end, the last value may lack digits.
            let is_whole = (has_end || fits) && !is_joined;
            let Some(line) = line.filter(|_| is_whole) else {
                match has_end {
                    true => found.broken += 1,
                    false => found.is_cut_off = true,
                }
                continue;
            };
            let number = found.lines.len();
            found.lines.push(line);
            match last.filter(|_| fits) {
                Some(stretch) => stretch.add(&forms),
                None => found.stretches.push(Stretch {
                    heading,
                    lines: number..number + 1,
                    forms: forms.clone(),
                }),
            }
        }
        Some(found)
    }

    /// Works out what the values of each stretch are.
    pub fn matches(&self) -> Vec<Match> {
        let mut known: Vec<Option<&[Form]>> = vec![None; self.headings.len()];
        let mut is_first = vec![true; self.headings.len()];
        let matches = self.stretches.iter().map(|stretch| {
            let heading = &self.headings[stretch.heading];
            let is_first = std::mem::take(&mut is_first[stretch.heading]);
            if is_first && stretch.forms.len() == heading.names.len() {
                known[stretch.heading] = Some(&stretch.forms);
            }
            self.match_stretch(stretch, heading, known[stretch.heading])
        });
        matches.collect()
    }

    /// `known` has the forms of the first lines below the headings, if there were
    /// as many values as headings.
    fn match_stretch(&self, stretch: &Stretch, heading: &Heading, known: Option<&[Form]>) -> Match {
        let (all, count) = (heading.names.len(), stretch.forms.len());
        let start = heading.telemetry_start;
        if let Some(known) = known
            && known.len() == count
            && known.iter().zip(&stretch.forms).all(|(a, b)| a.fits(*b))
        {
            return Match {
                places: (0..all).map(Some).collect(),
                telemetry: Some(heading.telemetry()),
                problem: None,
            };
        }
        let mut places = vec![None; all];
        let Some(tail) = heading.tail() else {
            // Nothing in the line tells where it is. `read_line` makes sure that
            // there are as many values as headings.
            for index in start..all {
                let fits = known.is_none_or(|known| known[index].fits(stretch.forms[index]));
                places[index] = fits.then_some(index);
            }
            return Match {
                places,
                telemetry: None,
                problem: Some(Problem::Some),
            };
        };
        let (old_end, end) = (all - tail, count - tail);
        for index in 0..tail {
            places[old_end + index] = Some(end + index);
        }
        let Some(known) = known else {
            return Match {
                places,
                telemetry: None,
                problem: Some(Problem::Headings),
            };
        };
        let fits = |range: Range<usize>, by: usize| {
            let mut pairs = range.map(|index| (known[index], stretch.forms.get(index - by)));
            pairs.all(|(known, form)| form.is_some_and(|form| known.fits(*form)))
        };
        let telemetry = heading.telemetry();
        let controls = heading.controls.clone();
        let switches = controls.len() - heading.movable.min(controls.len());
        // Is this other telemetry with the same controls?
        let controls_start = end.checked_sub(controls.len()).filter(|at| *at >= start);
        let same_controls = controls_start
            .filter(|at| self.are_controls(stretch, *at..end, heading.movable, switches));
        // Or the same telemetry with other controls? Their number has changed
        // then, so only the first and last ones have to be right.
        let same_telemetry = telemetry.end <= end && fits(telemetry.clone(), 0);
        let other_controls = same_telemetry && count != all && {
            let first = heading.movable.min(controls.len()).min(MOST_STICKS);
            let switches = switches.saturating_sub(all.saturating_sub(count));
            self.are_controls(stretch, telemetry.end..end, first, switches)
        };
        if count == all {
            // One column that looks different has other decimals. Anything more
            // is another order.
            let differs = |index: &usize| !known[*index].fits(stretch.forms[*index]);
            let different: Vec<usize> = (start..old_end).filter(differs).collect();
            if let [index] = different[..]
                && known[index].is_number()
                && stretch.forms[index].is_number()
                && telemetry.contains(&index)
            {
                let same = (start..old_end).filter(|other| *other != index);
                same.for_each(|index| places[index] = Some(index));
                return Match {
                    places,
                    telemetry: Some(telemetry),
                    problem: Some(Problem::Some),
                };
            }
        }
        // Without sticks in the headings, the controls are somewhere in what this
        // takes for telemetry.
        let has_controls = !controls.is_empty();
        let place_controls = same_controls.filter(|_| has_controls && !other_controls);
        if let Some(at) = place_controls {
            for (index, place) in controls.clone().zip(at..) {
                places[index] = Some(place);
            }
        }
        // New sensors usually come after the old ones. The forms wouldn't fit any
        // more if one had filled a gap, unless all are alike.
        let place_telemetry = has_controls
            && same_telemetry
            && count != all
            && (count > all || same_controls.is_none());
        if place_telemetry {
            for index in telemetry.clone() {
                places[index] = Some(index);
            }
        }
        let problem = match (place_telemetry, place_controls) {
            (true, Some(_)) => Problem::Added(count - all),
            (false, Some(_)) => Problem::Telemetry,
            (true, None) => Problem::Controls,
            (false, None) => Problem::Both,
        };
        Match {
            places,
            telemetry: place_controls.map(|at| start..at),
            problem: Some(problem),
        }
    }

    /// Whether these values could be sticks and knobs, and then switches. `first`
    /// and `switches` say how many there are of them at least.
    fn are_controls(
        &self,
        stretch: &Stretch,
        values: Range<usize>,
        first: usize,
        switches: usize,
    ) -> bool {
        let mut fields = Vec::new();
        let is_long_enough = values.len() >= first + switches;
        let switches = values.end.saturating_sub(switches)..values.end;
        let can_be = |index: usize, field: &str| {
            let most = if switches.contains(&index) { 1 } else { 1024 };
            let digits = field.strip_prefix('-').unwrap_or(field);
            field::whole(digits).is_some_and(|number| number <= most)
        };
        is_long_enough
            && self.lines[stretch.lines.clone()].iter().all(|line| {
                field::split(line.text, &mut fields);
                values.clone().all(|index| can_be(index, fields[index]))
            })
    }
}

/// Every radio has at most four sticks, and they come first.
const MOST_STICKS: usize = 4;

impl Stretch {
    fn fits(&self, forms: &[Form]) -> bool {
        let mut pairs = self.forms.iter().zip(forms);
        self.forms.len() == forms.len() && pairs.all(|(known, form)| known.fits(*form))
    }

    fn add(&mut self, forms: &[Form]) {
        self.lines.end += 1;
        for (known, form) in self.forms.iter_mut().zip(forms) {
            if *known == Form::Empty {
                *known = *form;
            }
        }
    }
}

/// `None` if the line is damaged or not finished.
fn read_line<'a>(
    text: &'a str,
    heading: &Heading,
    fields: &mut Vec<&'a str>,
    forms: &mut Vec<Form>,
) -> Option<Line<'a>> {
    field::split(text, fields);
    forms.clear();
    forms.extend(fields.iter().map(|field| Form::of(field)));
    let time = match heading.telemetry_start {
        2 => {
            let time = field::time_of_day(fields.get(1)?)?;
            milliseconds(field::date(fields[0])?.to_datetime(time))
        }
        // Hundredths of a second.
        _ => i64::from(field::whole(fields[0])?) * 10,
    };
    let is_whole = match heading.tail() {
        Some(tail) => fields.len().checked_sub(tail).is_some_and(|at| {
            let is_number = |form: &Form| form.is_number();
            at >= heading.telemetry_start
                && forms[at] == Form::Bits
                && forms[at + 1..].iter().all(is_number)
        }),
        None => fields.len() == heading.names.len(),
    };
    (is_whole && !text.contains('\0')).then_some(Line { text, time })
}

/// The time of a line, for lines that [`Lines::read`] would keep.
pub fn time_of(text: &str, heading: &Heading) -> Option<DateTime> {
    let (mut fields, mut forms) = (Vec::new(), Vec::new());
    let mut read = |text| read_line(text, heading, &mut fields, &mut forms);
    let line = match second_start(text) {
        Some(rest) => read(rest),
        None => read(text),
    };
    line.map(|line| to_clock(line.time))
}

/// Where the next line starts inside an unfinished one.
fn second_start(text: &str) -> Option<&str> {
    let is_start = |at: usize| {
        let start = text.get(at..)?;
        let (date, rest) = start.split_once(',')?;
        let (time, _) = rest.split_once(',')?;
        (field::date(date).is_some() && field::time_of_day(time).is_some()).then_some(start)
    };
    let after_dash = text.match_indices('-').map(|(at, _)| at);
    after_dash
        .filter_map(|dash| is_start(dash.checked_sub(4).filter(|at| *at > 0)?))
        .next_back()
}

fn milliseconds(time: DateTime) -> i64 {
    time.duration_since(date(1970, 1, 1).to_datetime(Default::default()))
        .as_millis() as i64
}

/// The other way round.
pub fn to_clock(milliseconds: i64) -> DateTime {
    date(1970, 1, 1).at(0, 0, 0, 0) + jiff::SignedDuration::from_millis(milliseconds)
}
