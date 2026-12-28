// SPDX-License-Identifier: GPL-3.0-or-later

//! The curves that a model has of its own. Their heights and positions are in
//! one list, one curve after the other, so a curve that gets longer or shorter
//! moves the numbers of all later ones.

use std::ops::Range;

use crate::curve::CURVES;
use crate::error::Error;
use crate::item::check_name;
use crate::mix::shorten;
use crate::section::{Layout, Reader, Section, SectionKind, plain_number};
use crate::text::{Line, Node};

pub const MAX_CURVE_NAME_BYTES: usize = 3;
pub const MIN_CURVE_POINTS: usize = 2;
pub const MAX_CURVE_POINTS: usize = 17;
/// How many numbers all curves together can have. If a model has more, the radio
/// cuts curves down to 2 points, starting with the last. An evenly spaced curve
/// needs one number for each point, a curve with chosen positions two for each
/// but the first and last. A curve that isn't used needs 5.
pub const MAX_CURVE_NUMBERS: usize = 512;
/// The slopes in degrees that the radio offers for a straight line.
pub const CURVE_SLOPES: [i32; 7] = [-45, -30, -15, 0, 15, 30, 45];

/// Curves have this many points unless the file says otherwise, which it does
/// with the difference from this.
const USUAL_POINTS: i32 = 5;

pub(crate) const CURVE_DATA: SectionKind = SectionKind {
    key: "curves",
    layout: Layout::Numbered,
    values: &["type", "smooth", "points", "name"],
    nested: &[],
    texts: &["name"],
    amounts: &[],
    written_by_radio: &[],
    normal: plain_number,
};

pub(crate) const CURVE_NUMBERS: SectionKind = SectionKind {
    key: "points",
    layout: Layout::Numbered,
    values: &["val"],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: plain_number,
};

/// Change one with
/// [`Model::edit_custom_curve`](crate::Model::edit_custom_curve).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CustomCurve {
    /// Counted from 1, as in [`Curve::Custom`](crate::Curve::Custom).
    pub number: u8,
    pub name: String,
    /// Whether the line is rounded instead of straight between points.
    pub smooth: bool,
    /// From left to right, in percent.
    pub heights: Vec<i32>,
    /// Where the points are, from -100 to 100, if someone chose that. Otherwise
    /// they are evenly spaced. Two points can be in the same place.
    pub positions: Option<Vec<i32>>,
}

impl CustomCurve {
    /// Where a point is, counted from 0. Evenly spaced points can be between two
    /// whole numbers.
    pub fn position(&self, point: usize) -> f64 {
        match &self.positions {
            Some(positions) => positions.get(point).copied().unwrap_or(100).into(),
            None => even_position(point, self.heights.len()),
        }
    }

    /// The height of the line at `position`, both in percent. This is within
    /// about 1% of what the radio does.
    pub fn height_at(&self, position: f64) -> f64 {
        let height = |point: usize| f64::from(self.heights[point]);
        let last = self.heights.len() - 1;
        if position <= self.position(0) {
            return height(0);
        }
        let Some(from) = (0..last).find(|point| position <= self.position(point + 1)) else {
            return height(last);
        };
        let (start, end) = (height(from), height(from + 1));
        let width = self.position(from + 1) - self.position(from);
        // How far along this piece of the line, from 0 to 1.
        let along = (position - self.position(from)) / width;
        if !self.smooth {
            return start + (end - start) * along;
        }
        // A cubic Hermite spline.
        let left = 1.0 - along;
        start * (1.0 + 2.0 * along) * left * left
            + end * along * along * (3.0 - 2.0 * along)
            + self.slope_at(from) * width * along * left * left
            - self.slope_at(from + 1) * width * along * along * left
    }

    /// How steep a rounded line is at a point. This was worked out from what the
    /// radio's channels do.
    fn slope_at(&self, point: usize) -> f64 {
        let last = self.heights.len() - 1;
        let after = |point: usize| {
            let width = self.position(point + 1) - self.position(point);
            let rise = f64::from(self.heights[point + 1]) - f64::from(self.heights[point]);
            if width > 0.0 { rise / width } else { 0.0 }
        };
        if point == 0 {
            return after(0);
        }
        if point == last {
            return after(last - 1);
        }
        let (before, after) = (after(point - 1), after(point));
        if before * after <= 0.0 {
            // Flat at a peak, so that the line never goes past its points.
            return 0.0;
        }
        let steepest = 3.0 * before.abs().min(after.abs());
        ((before + after) / 2.0).clamp(-steepest, steepest)
    }

    /// Whether anything about it differs from a curve that nobody has touched.
    pub fn is_used(&self) -> bool {
        *self != CustomCurve::unused(self.number)
    }

    fn unused(number: u8) -> CustomCurve {
        CustomCurve {
            number,
            name: String::new(),
            smooth: false,
            heights: vec![0; USUAL_POINTS as usize],
            positions: None,
        }
    }

    /// Changes the number of points and how they are spaced, and keeps the shape
    /// as well as the new points can. This is also what the radio does.
    fn respace(&mut self, count: usize, chosen: bool) {
        let mut spaced = CustomCurve {
            heights: vec![0; count],
            positions: chosen.then(|| even_positions(count)),
            ..self.clone()
        };
        let height = |point| self.height_at(spaced.position(point)).round() as i32;
        spaced.heights = (0..count).map(height).collect();
        *self = spaced;
    }

    /// The curve's numbers in the order of the file.
    fn numbers(&self) -> impl Iterator<Item = i32> {
        let inner = self.positions.iter().flat_map(|positions| {
            let last = positions.len() - 1;
            &positions[1..last]
        });
        self.heights.iter().chain(inner).copied()
    }
}

fn even_position(point: usize, count: usize) -> f64 {
    -100.0 + 200.0 * point as f64 / (count - 1) as f64
}

fn even_positions(count: usize) -> Vec<i32> {
    (0..count)
        .map(|point| even_position(point, count).round() as i32)
        .collect()
}

/// One change to one setting of a custom curve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomCurveEdit {
    /// Up to [`MAX_CURVE_NAME_BYTES`] letters.
    Name(String),
    Smooth(bool),
    /// How many points it has, from [`MIN_CURVE_POINTS`] to
    /// [`MAX_CURVE_POINTS`]. The new points are evenly spaced and follow the old
    /// line.
    Points(usize),
    /// Whether the points' positions can be chosen. They start evenly spaced.
    /// Without this they are always evenly spaced, and follow the old line.
    ChosenPositions(bool),
    /// The height of a point, counted from 0, from -100 to 100.
    Height(usize, i32),
    /// Where a point is, counted from 0. It can go from the point before it to
    /// the one after it. The first and last can't be moved.
    Position(usize, i32),
    /// Turns the line upside down.
    Mirror,
    /// Makes it a straight line through the middle, at one of [`CURVE_SLOPES`].
    /// It keeps its number of points, and those are evenly spaced again.
    Straight(i32),
}

impl CustomCurveEdit {
    fn apply(&self, curve: &mut CustomCurve) -> Result<(), Error> {
        let count = curve.heights.len();
        match self {
            CustomCurveEdit::Name(name) => {
                if *name != curve.name {
                    check_name(
                        name,
                        MAX_CURVE_NAME_BYTES,
                        "a curve's name can have up to 3 unaccented letters, digits and symbols",
                    )?;
                }
                curve.name.clone_from(name);
            }
            CustomCurveEdit::Smooth(on) => curve.smooth = *on,
            CustomCurveEdit::Points(points) => {
                if !(MIN_CURVE_POINTS..=MAX_CURVE_POINTS).contains(points) {
                    return Err(Error::BadValue("a curve must have from 2 to 17 points"));
                }
                if *points != count {
                    curve.respace(*points, curve.positions.is_some());
                }
            }
            CustomCurveEdit::ChosenPositions(chosen) => {
                if *chosen && curve.positions.is_none() {
                    curve.positions = Some(even_positions(count));
                } else if !chosen && curve.positions.is_some() {
                    curve.respace(count, false);
                }
            }
            CustomCurveEdit::Height(point, height) => {
                let now = (curve.heights.get_mut(*point)).ok_or(NO_SUCH_POINT)?;
                if height != now && !(-100..=100).contains(height) {
                    return Err(Error::BadValue("a point's height must be from -100 to 100"));
                }
                *now = *height;
            }
            CustomCurveEdit::Position(point, position) => {
                let positions = curve.positions.as_mut().ok_or(Error::BadValue(
                    "the points of this curve are evenly spaced",
                ))?;
                let now = *positions.get(*point).ok_or(NO_SUCH_POINT)?;
                if *position != now {
                    if *point == 0 || *point == count - 1 {
                        return Err(Error::BadValue(
                            "the first and last point of a curve can't be moved",
                        ));
                    }
                    let (before, after) = (positions[point - 1], positions[point + 1]);
                    if !(before.max(-100)..=after.min(100)).contains(position) {
                        return Err(Error::BadValue(
                            "a point must stay between the ones before and after it",
                        ));
                    }
                    positions[*point] = *position;
                }
            }
            CustomCurveEdit::Mirror => {
                for height in &mut curve.heights {
                    *height = height.saturating_neg();
                }
            }
            CustomCurveEdit::Straight(degrees) => {
                if !CURVE_SLOPES.contains(degrees) {
                    return Err(Error::BadValue(
                        "a straight line can have a slope of 0, 15, 30 or 45 degrees, up or down",
                    ));
                }
                let slope = f64::from(*degrees) / 45.0;
                let height = |point| (even_position(point, count) * slope).round() as i32;
                curve.heights = (0..count).map(height).collect();
                if let Some(positions) = &mut curve.positions {
                    *positions = even_positions(count);
                }
            }
        }
        Ok(())
    }
}

const NO_SUCH_POINT: Error = Error::BadValue("the curve doesn't have this point");

/// The number of points in a curve and whether their positions were chosen.
/// `None` if the file says something that makes no sense.
fn shape(kind: &str, points: &str) -> Option<(usize, bool)> {
    let whole = |text: &str| match text {
        "" => Some(0),
        text => text.parse::<i32>().ok(),
    };
    let chosen = match whole(kind)? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let count = usize::try_from(whole(points)?.checked_add(USUAL_POINTS)?).ok()?;
    let is_possible = (MIN_CURVE_POINTS..=MAX_CURVE_POINTS).contains(&count);
    is_possible.then_some((count, chosen))
}

/// Whether it is clear which numbers belong to which curve.
pub(crate) fn has_known_shapes(curves: &Node, lines: &[Line]) -> bool {
    curves.children.iter().all(|curve| {
        let text = |key| curve.child_text(lines, key).unwrap_or_default();
        shape(&text("type"), &text("points")).is_some()
    })
}

/// Which numbers in the list each curve has.
fn places(curves: &Reader) -> Vec<Range<usize>> {
    let mut start = 0;
    let place = |index| {
        let (count, chosen) = read_shape(curves, index);
        let from = start;
        start += if chosen { 2 * count - 2 } else { count };
        from..start
    };
    (0..CURVES as usize).map(place).collect()
}

fn read_shape(curves: &Reader, index: usize) -> (usize, bool) {
    let entry = index.to_string();
    let text = |key| curves.get(&[&entry, key]);
    shape(&text("type"), &text("points")).unwrap_or((USUAL_POINTS as usize, false))
}

fn read_number(numbers: &Reader, place: usize) -> i32 {
    let text = numbers.get(&[&place.to_string(), "val"]);
    text.parse().unwrap_or(0)
}

pub(crate) fn read(curves: &Section, numbers: &Section) -> Vec<CustomCurve> {
    let (curves, numbers) = (curves.reader(), numbers.reader());
    let read = |(index, places): (usize, Range<usize>)| {
        let (count, chosen) = read_shape(&curves, index);
        let entry = index.to_string();
        let mut own = places.map(|place| read_number(&numbers, place));
        CustomCurve {
            number: index as u8 + 1,
            name: curves.get(&[&entry, "name"]),
            smooth: curves.get(&[&entry, "smooth"]).parse() == Ok(1),
            heights: own.by_ref().take(count).collect(),
            positions: chosen.then(|| [-100].into_iter().chain(own).chain([100]).collect()),
        }
    };
    places(&curves).into_iter().enumerate().map(read).collect()
}

/// Changes one setting of a curve, counted from 1. What stays the same is left
/// as it is written.
pub(crate) fn edit(
    curves: &mut Section,
    numbers: &mut Section,
    number: u8,
    edit: &CustomCurveEdit,
) -> Result<(), Error> {
    let now = curve(curves, numbers, number)?;
    let mut new = now.clone();
    edit.apply(&mut new)?;
    if new == now {
        return Ok(());
    }
    write_numbers(curves, numbers, &new)?;
    let entry = (number - 1).to_string();
    let points = |curve: &CustomCurve| curve.heights.len() as i32 - USUAL_POINTS;
    let flag = |on: bool| i32::from(on).to_string();
    let chosen = |curve: &CustomCurve| curve.positions.is_some();
    for (key, value, is_new) in [
        ("type", flag(chosen(&new)), chosen(&new) != chosen(&now)),
        ("smooth", flag(new.smooth), new.smooth != now.smooth),
        (
            "points",
            points(&new).to_string(),
            points(&new) != points(&now),
        ),
        ("name", new.name.clone(), new.name != now.name),
    ] {
        if is_new {
            curves.set(&[&entry, key], &value);
        }
    }
    Ok(())
}

/// Brings a curve, counted from 1, back to one that nobody has touched.
pub(crate) fn clear(curves: &mut Section, numbers: &mut Section, number: u8) -> Result<(), Error> {
    curve(curves, numbers, number)?;
    write_numbers(curves, numbers, &CustomCurve::unused(number))?;
    curves.remove_entry(&(number - 1).to_string());
    Ok(())
}

/// Makes curves copies of those of another model, or of this one as it was.
/// `places` has the number there and the one here of each, counted from 1.
pub(crate) fn paste(
    curves: &mut Section,
    numbers: &mut Section,
    from: (&Section, &Section),
    places: &[(u8, u8)],
) -> Result<(), Error> {
    let before = count_numbers(curves);
    for (theirs, ours) in places {
        curve(curves, numbers, *ours)?;
        let new = CustomCurve {
            number: *ours,
            ..curve(from.0, from.1, *theirs)?
        };
        put_numbers(curves, numbers, &new);
        let entry = |number: &u8| (number - 1).to_string();
        curves.paste_entry(&entry(ours), from.0, &entry(theirs));
    }
    check_count(before, count_numbers(curves))
}

fn curve(curves: &Section, numbers: &Section, number: u8) -> Result<CustomCurve, Error> {
    let mut all = read(curves, numbers).into_iter();
    all.find(|curve| curve.number == number)
        .ok_or(Error::BadValue("a curve must be from 1 to 32"))
}

/// Puts a curve's numbers in the list, and moves those of later curves if it
/// needs more or fewer than it had. Don't use the sections if this fails.
fn write_numbers(
    curves: &Section,
    numbers: &mut Section,
    curve: &CustomCurve,
) -> Result<(), Error> {
    let (before, after) = put_numbers(curves, numbers, curve);
    check_count(before, after)
}

/// How many numbers the curves have together.
fn count_numbers(curves: &Section) -> usize {
    places(&curves.reader()).last().map_or(0, |last| last.end)
}

fn check_count(before: usize, after: usize) -> Result<(), Error> {
    if after > MAX_CURVE_NUMBERS && after > before {
        return Err(Error::TooManyCurvePoints);
    }
    Ok(())
}

/// Does that even if there is no room, and returns how many numbers there were
/// and how many there are now.
fn put_numbers(curves: &Section, numbers: &mut Section, curve: &CustomCurve) -> (usize, usize) {
    let places = places(&curves.reader());
    let end = places.last().map_or(0, |last| last.end);
    let now: Vec<_> = {
        let reader = numbers.reader();
        (0..end).map(|place| read_number(&reader, place)).collect()
    };
    let mut new = now.clone();
    new.splice(
        places[usize::from(curve.number - 1)].clone(),
        curve.numbers(),
    );
    for place in 0..now.len().max(new.len()) {
        // What comes after the last curve has no meaning, so take it as unknown
        // when a curve moves there.
        let (now, new) = (now.get(place), new.get(place).copied().unwrap_or(0));
        if now != Some(&new) {
            let entry = place.to_string();
            // The radio leaves these out.
            if new == 0 {
                numbers.remove_entry(&entry);
            } else {
                numbers.set(&[&entry, "val"], &new.to_string());
            }
        }
    }
    (now.len(), new.len())
}

/// Whether `saved` has what the radio makes of a curve of `sent` when it saves
/// it without anyone having changed it.
pub(crate) fn is_after_saving(sent: &Section, saved: &Section, entry: &str) -> bool {
    let settings = |section: &Section| {
        ["type", "smooth", "points"].map(|key| section.get(&[entry, key]).parse().unwrap_or(0_i64))
    };
    let mut name = sent.get(&[entry, "name"]);
    shorten(&mut name, MAX_CURVE_NAME_BYTES);
    name == saved.get(&[entry, "name"]) && settings(sent) == settings(saved)
}
