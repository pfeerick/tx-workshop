// SPDX-License-Identifier: GPL-3.0-or-later

//! What a graph draws.

use std::ops::Range;

use crate::column::Value;
use crate::log::Log;

/// Seconds since the start of the part, and the value there.
pub type Point = (f64, f64);

/// A pause that is this much longer than the steps around it breaks the line.
const PAUSE: f64 = 3.;
/// Shorter pauses come from a slow card, for example.
const SHORTEST_PAUSE: f64 = 1.;

/// A time during which a text stays the same, in seconds since the start of the
/// part.
#[derive(Clone, Debug, PartialEq)]
pub struct Span<'a> {
    pub from: f64,
    pub to: f64,
    pub text: &'a str,
}

impl Log {
    /// The lines to draw for a column, in the part of a graph that shows the
    /// seconds `from` to `to`. There are several if values are missing between
    /// them. A line can have a single point, so draw a dot for that.
    ///
    /// `dots` is how many pixels the graph is wide. Where there are more values
    /// than that, this keeps the first, lowest, highest and last one for each
    /// pixel. So a short spike never disappears, and there are never many more
    /// than four points a pixel. A line can go a little beyond both sides, so cut
    /// it off there.
    pub fn trace(
        &self,
        column: usize,
        part: usize,
        from: f64,
        to: f64,
        dots: usize,
    ) -> Vec<Vec<Point>> {
        let column = &self.columns()[column];
        let all = &self.parts()[part].rows;
        // One more on each side, so that the line reaches the edge.
        let first = self.first_from(all, from).saturating_sub(1).max(all.start);
        let end = (self.first_from(all, to) + 1).min(all.end);
        let width = (to - from) / dots.max(1) as f64;
        let mut drawing = Drawing::new(column.is_stepped());
        for row in first..end.max(first) {
            if row > first && self.is_after_pause(row, all) {
                drawing.lift();
            }
            match column.number(row) {
                Some(value) => {
                    let seconds = self.seconds(row);
                    let pixel = match width > 0. {
                        true => ((seconds - from) / width).floor() as i64,
                        false => row as i64,
                    };
                    drawing.add(pixel, (seconds, value));
                }
                None => drawing.lift(),
            }
        }
        drawing.lift();
        drawing.lines
    }

    /// Whether logging was off for a while before this line. Two SD Logs
    /// functions can write at different speeds, so this looks at both sides.
    fn is_after_pause(&self, row: usize, part: &Range<usize>) -> bool {
        let step = |row: usize| {
            let is_inside = row > part.start && row < part.end;
            is_inside.then(|| self.seconds(row) - self.seconds(row - 1))
        };
        let pause = step(row).unwrap_or(0.);
        let around = [step(row - 1), step(row + 1)].into_iter().flatten();
        let usual = around.reduce(f64::max);
        pause >= SHORTEST_PAUSE && usual.is_some_and(|usual| pause > usual * PAUSE)
    }

    /// When a column with text had which text, such as the flight modes.
    pub fn spans(&self, column: usize, part: usize) -> Vec<Span<'_>> {
        let column = &self.columns()[column];
        let text = |row| match column.value(row) {
            Some(Value::Text(text)) => Some(text),
            _ => None,
        };
        let runs = self.runs(part, text).into_iter();
        runs.map(|(from, to, text)| Span { from, to, text })
            .collect()
    }

    /// When there was no telemetry, from and to in seconds since the start of the
    /// part.
    pub fn lost(&self, part: usize) -> Vec<(f64, f64)> {
        let is_lost = |row| self.is_lost(row).then_some(());
        let runs = self.runs(part, is_lost).into_iter();
        runs.map(|(from, to, ())| (from, to)).collect()
    }

    /// Lines in a row with the same value, which lasts until the next line.
    fn runs<T: PartialEq>(
        &self,
        part: usize,
        value: impl Fn(usize) -> Option<T>,
    ) -> Vec<(f64, f64, T)> {
        let rows = &self.parts()[part].rows;
        let mut runs: Vec<(f64, f64, T)> = Vec::new();
        let mut is_running = false;
        for row in rows.clone() {
            let seconds = self.seconds(row);
            let is_apart = row > rows.start && self.is_after_pause(row, rows);
            if let Some(last) = runs.last_mut().filter(|_| is_running && !is_apart) {
                last.1 = seconds;
            }
            let value = value(row);
            let goes_on = is_running
                && !is_apart
                && runs.last().map(|last| &last.2) == value.as_ref()
                && value.is_some();
            is_running = value.is_some();
            if let Some(value) = value.filter(|_| !goes_on) {
                runs.push((seconds, seconds, value));
            }
        }
        runs
    }
}

struct Drawing {
    is_stepped: bool,
    lines: Vec<Vec<Point>>,
    is_down: bool,
    pixel: i64,
    /// The first, lowest, highest and last point in this pixel.
    points: Option<[Point; 4]>,
}

impl Drawing {
    fn new(is_stepped: bool) -> Drawing {
        Drawing {
            is_stepped,
            lines: Vec::new(),
            is_down: false,
            pixel: 0,
            points: None,
        }
    }

    fn add(&mut self, pixel: i64, point: Point) {
        if pixel != self.pixel {
            self.finish_pixel();
        }
        self.pixel = pixel;
        let points = self.points.get_or_insert([point; 4]);
        if point.1 < points[1].1 {
            points[1] = point;
        }
        if point.1 > points[2].1 {
            points[2] = point;
        }
        points[3] = point;
    }

    fn finish_pixel(&mut self) {
        let Some(mut points) = self.points.take() else {
            return;
        };
        if !self.is_down {
            self.lines.push(Vec::new());
            self.is_down = true;
        }
        let line = self.lines.last_mut().expect("there is a line");
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        for point in points {
            let last = line.last().copied();
            if last == Some(point) {
                continue;
            }
            if let Some(last) = last.filter(|last| self.is_stepped && last.1 != point.1) {
                line.push((point.0, last.1));
            }
            line.push(point);
        }
    }

    /// Ends the line here.
    fn lift(&mut self) {
        self.finish_pixel();
        self.is_down = false;
    }
}
