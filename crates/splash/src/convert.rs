// SPDX-License-Identifier: GPL-3.0-or-later

//! Makes start-up pictures from pictures of any size and colour.

use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use image::{ImageBuffer, Luma};

use crate::picture::{Format, Picture};

/// The widest screen of a radio without colour, in dots.
const WIDEST: u32 = 212;
/// How many dots of a picture can follow the mouse, with those outside the screen.
const MOST_DOTS: f64 = 200_000.;

/// How light each dot is, from 0 to 1. A dot with half the light of another
/// looks more than half as light, so this is right for mixing dots, and
/// [`seen`] for comparing them.
type Lights = ImageBuffer<Luma<f32>, Vec<f32>>;

/// A picture to make start-up pictures from.
pub struct Original {
    width: u32,
    height: u32,
    /// The light of each dot, less if it isn't opaque, and its opacity.
    dots: Vec<(f32, f32)>,
    /// The part with something on it, for each [`Background`]. In a large
    /// picture, it takes some time to find it.
    filled: [OnceLock<Area>; 2],
    /// The last one, because most changes don't need another.
    scaled: Mutex<Option<Arc<Scaled>>>,
}

/// How to make a start-up picture from another picture.
///
/// [`Original::suggestion`] has a good one to start from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conversion {
    pub fit: Fit,
    /// [`Original::moved`] helps to change this with the mouse.
    pub position: Position,
    /// Whether to leave out edges that have nothing on them, so that the rest
    /// can be larger.
    pub trim: bool,
    pub background: Background,
    pub look: Look,
    /// From -100 to 100, where 0 suits most pictures and more is darker.
    pub darkness: i8,
    /// Whether to make black white in the end, and the other way round.
    pub inverted: bool,
}

impl Conversion {
    const ALL_ON_WHITE: Conversion = Conversion {
        fit: Fit::Whole,
        position: Position::MIDDLE,
        trim: false,
        background: Background::White,
        look: Look::Sharp,
        darkness: 0,
        inverted: false,
    };
}

/// How large the picture is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// All of it, as large as it fits.
    Whole,
    /// So large that it fills the screen. Cuts off what doesn't fit.
    Fill,
    /// Dot for dot. Cuts off what doesn't fit.
    OwnSize,
}

impl Fit {
    pub const ALL: [Fit; 3] = [Fit::Whole, Fit::Fill, Fit::OwnSize];
}

/// Where the picture is on the screen, or which part of it, if it is larger.
///
/// Both go from 0, where the picture and the screen have the same left or upper
/// edge, to 1, where they have the same right or lower edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub across: f64,
    pub down: f64,
}

impl Position {
    pub const MIDDLE: Position = Position {
        across: 0.5,
        down: 0.5,
    };
}

/// What is next to the picture, and behind it where one can see through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    White,
    Black,
}

impl Background {
    pub const ALL: [Background; 2] = [Background::White, Background::Black];
}

/// How colours and greys become black and white.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Only black and white. For logos, drawings and text.
    Sharp,
    /// With greys, or patterns of dots that look like greys on radios that have
    /// none. For photos.
    Shaded,
    /// Black and white, with thin lines and dark areas, but without areas that
    /// are only grey. For photos and drawings of things.
    Lines,
}

impl Look {
    pub const ALL: [Look; 3] = [Look::Sharp, Look::Shaded, Look::Lines];
}

/// A part of a picture.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Area {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// How a picture lies on the screen. The first number is always across, and the
/// second is down.
struct Layout {
    /// The part of the picture that could be seen, if there were room.
    area: Area,
    /// Its size, in dots of the screen.
    size: [i64; 2],
    /// Where it starts. Before 0 if a part of it is cut off.
    start: [i64; 2],
    /// How far it can move. Less than 0 if it is larger than the screen.
    room: [i64; 2],
}

impl Layout {
    /// The columns or rows of the picture that are on the screen, with those
    /// outside that [`lines`] looks at.
    fn on_screen(&self, axis: usize) -> Range<i64> {
        const OUTSIDE: i64 = 8;
        let (start, size) = (self.start[axis], self.size[axis]);
        let screen = self.room[axis] + size;
        (-start - OUTSIDE).max(0)..size.min(screen - start + OUTSIDE)
    }
}

/// A picture in the size that it has on the screen, with what is cut off there.
struct Scaled {
    area: Area,
    size: [i64; 2],
    background: Background,
    /// `None` if it is so large that it is better to mix only what is on the
    /// screen.
    lights: Option<Lights>,
    tones: Tones,
}

/// The shades of a whole picture. What becomes black doesn't depend on the part
/// that is on the screen, so that a picture stays the same while it is moved.
#[derive(Clone, Copy)]
struct Tones {
    parts: Option<Parts>,
    /// The darkest and the lightest dot.
    range: (f32, f32),
    /// The same without the few that can be far from all others. Between these are
    /// all the shades that a photo needs.
    usual_range: (f32, f32),
}

impl Tones {
    fn of(lights: &Lights) -> Tones {
        let mut sorted = lights.as_raw().clone();
        sorted.sort_unstable_by(f32::total_cmp);
        let range = |few: usize| {
            let (darkest, lightest) = (sorted[few], sorted[sorted.len() - 1 - few]);
            match lightest - darkest > 0.02 {
                true => (darkest, lightest),
                // With a single shade there is nothing to make clearer.
                false => (0., 1.),
            }
        };
        Tones {
            parts: Parts::of(lights),
            range: range(0),
            usual_range: range(sorted.len() / 100),
        }
    }
}

impl Original {
    /// `rgba` has red, green, blue and opacity for each dot, row by row from
    /// the top. `None` if its length doesn't fit the size, or it is empty.
    pub fn new(width: u32, height: u32, rgba: &[u8]) -> Option<Original> {
        let (rgba, rest) = rgba.as_chunks::<4>();
        let length = u64::from(width) * u64::from(height);
        if rgba.is_empty() || !rest.is_empty() || rgba.len() as u64 != length {
            return None;
        }
        let light: [f32; 256] = std::array::from_fn(|value| {
            let value = value as f32 / 255.;
            match value <= 0.04045 {
                true => value / 12.92,
                false => ((value + 0.055) / 1.055).powf(2.4),
            }
        });
        let dots = rgba.iter().map(|[red, green, blue, opacity]| {
            let [red, green, blue] = [red, green, blue].map(|colour| light[usize::from(*colour)]);
            let opacity = f32::from(*opacity) / 255.;
            let all = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
            (all.min(1.) * opacity, opacity)
        });
        Some(Original {
            width,
            height,
            dots: dots.collect(),
            filled: Default::default(),
            scaled: Mutex::default(),
        })
    }

    /// What suits this picture best, as far as a program can tell.
    pub fn suggestion(&self, format: Format) -> Conversion {
        let is_small = self.width <= format.width && self.height <= format.height;
        // Someone made it dot by dot, perhaps for a radio with a wider screen.
        let is_drawn = self.width <= WIDEST
            && self.height <= format.height
            && (self.dots.iter())
                .all(|(light, opacity)| *opacity == 0. || *opacity == 1. && light.fract() == 0.);
        let mut conversion = Conversion {
            fit: if is_drawn { Fit::OwnSize } else { Fit::Whole },
            position: Position::MIDDLE,
            trim: !(is_drawn && is_small),
            background: self.background(format),
            look: Look::Sharp,
            darkness: 0,
            inverted: false,
        };
        let parts = self.tones(format, conversion).parts;
        if parts.is_some_and(|parts| !parts.are_clear) {
            conversion.look = Look::Shaded;
        }
        conversion
    }

    /// The one that the edges go on in without a border, once they are black or
    /// white. If one can see through them, white, as on the radio's screen.
    fn background(&self, format: Format) -> Background {
        let (width, height) = (self.width as usize, self.height as usize);
        let (mut count, mut light, mut opacity) = (0., 0., 0.);
        for (index, dot) in self.dots.iter().enumerate() {
            let (x, y) = (index % width, index / width);
            if x == 0 || y == 0 || x == width - 1 || y == height - 1 {
                count += 1.;
                light += dot.0;
                opacity += dot.1;
            }
        }
        let is_dark = if opacity > count / 2. {
            let parts = self.tones(format, Conversion::ALL_ON_WHITE).parts;
            parts.is_some_and(|parts| seen(light / opacity) < parts.limit)
        } else {
            // Nearly all of it would be lost on white.
            let (mut all, mut dark) = (0., 0.);
            for (light, opacity) in &self.dots {
                all += opacity;
                if seen(light / opacity.max(f32::EPSILON)) < 0.8 {
                    dark += opacity;
                }
            }
            all > 0. && dark < all / 10.
        };
        match is_dark {
            true => Background::Black,
            false => Background::White,
        }
    }

    fn light(&self, x: u32, y: u32, background: Background) -> f32 {
        let (light, opacity) = self.dots[y as usize * self.width as usize + x as usize];
        match background {
            Background::White => light + (1. - opacity),
            Background::Black => light,
        }
    }

    /// The part without the edges that have the same shade as the corners. All of
    /// it if there is nothing else, or if the corners differ, as in most photos.
    fn filled(&self, background: Background) -> Area {
        *self.filled[background as usize].get_or_init(|| self.find_filled(background))
    }

    fn find_filled(&self, background: Background) -> Area {
        /// Many files have small differences that nobody sees.
        const SAME: f32 = 0.06;
        let all = self.all();
        let (last_x, last_y) = (self.width - 1, self.height - 1);
        let corner = seen(self.light(0, 0, background));
        let differs = |x, y| (seen(self.light(x, y, background)) - corner).abs() > SAME;
        if differs(last_x, 0) || differs(0, last_y) || differs(last_x, last_y) {
            return all;
        }
        let (mut left, mut right, mut top, mut bottom) = (u32::MAX, 0, u32::MAX, 0);
        for y in 0..self.height {
            for x in (0..self.width).filter(|x| differs(*x, y)) {
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
        match left <= right {
            true => Area {
                x: left,
                y: top,
                width: right - left + 1,
                height: bottom - top + 1,
            },
            false => all,
        }
    }

    fn all(&self) -> Area {
        Area {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        }
    }

    /// The position after moving the picture by so many dots of the screen. For
    /// the mouse, start from where the picture was when the button was pressed.
    ///
    /// It stops at the edges, so that nothing is cut off as long as there is room,
    /// and a larger picture always fills the screen.
    pub fn moved(&self, format: Format, conversion: Conversion, right: i32, down: i32) -> Position {
        let Layout { start, room, .. } = self.layout(format, conversion);
        let moved = |axis: usize, by: i32, old: f64| {
            let start = (start[axis] + i64::from(by)).clamp(room[axis].min(0), room[axis].max(0));
            match room[axis] {
                0 => old,
                room => start as f64 / room as f64,
            }
        };
        Position {
            across: moved(0, right, conversion.position.across),
            down: moved(1, down, conversion.position.down),
        }
    }

    /// Whether the picture can be moved to the left or right, and up or down.
    pub fn can_move(&self, format: Format, conversion: Conversion) -> (bool, bool) {
        let [across, down] = self.layout(format, conversion).room;
        (across != 0, down != 0)
    }

    /// Takes some milliseconds, so it can follow a slider or the mouse. With
    /// pictures from a camera, the first time takes longer, and so does each change
    /// of the size, the edges or the background.
    ///
    /// With greys, it uses as many as there is room for in the firmware. With
    /// many small parts not even black and white may fit on radios with greys,
    /// whatever the look, so ask [`Picture::check`] too.
    pub fn convert(&self, format: Format, conversion: Conversion) -> Picture {
        let layout = self.layout(format, conversion);
        let scaled = self.scaled(&layout, conversion.background);
        let on_screen;
        let (lights, start) = match &scaled.lights {
            Some(all) => (all, layout.start),
            None => {
                let places = [0, 1].map(|axis| layout.on_screen(axis));
                let start = [0, 1].map(|axis| layout.start[axis] + places[axis].start);
                let places = places.map(Range::collect);
                on_screen = self.mixed(&layout, conversion.background, places);
                (&on_screen, start)
            }
        };
        let place = |shades| place(format, conversion, lights.width(), start, shades);
        let tones = scaled.tones;
        match conversion.look {
            Look::Sharp => place(sharp(lights, tones, conversion, format.black)),
            Look::Lines => place(lines(lights, tones, conversion, format.black)),
            Look::Shaded => {
                let lights = stretched(lights, tones, conversion.darkness);
                if !format.has_greys() {
                    return place(dotted(&lights));
                }
                let mut steps = format.black;
                loop {
                    let picture = place(greys(&lights, format.black, steps));
                    if steps == 1 || picture.check().is_ok() {
                        return picture;
                    }
                    steps -= 1;
                }
            }
        }
    }

    fn layout(&self, format: Format, conversion: Conversion) -> Layout {
        let area = match conversion.trim {
            true => self.filled(conversion.background),
            false => self.all(),
        };
        let own = [area.width, area.height].map(f64::from);
        let screen = [format.width, format.height];
        let [across, down] = [0, 1].map(|axis| f64::from(screen[axis]) / own[axis]);
        let scale = match conversion.fit {
            Fit::Whole => across.min(down),
            Fit::Fill => across.max(down),
            Fit::OwnSize => 1.,
        };
        let size = own.map(|own| ((own * scale).round() as i64).max(1));
        let room = [0, 1].map(|axis| i64::from(screen[axis]) - size[axis]);
        let Position { across, down } = conversion.position;
        let start = |axis: usize, part: f64| (room[axis] as f64 * part.clamp(0., 1.)).round();
        Layout {
            area,
            size,
            start: [start(0, across) as i64, start(1, down) as i64],
            room,
        }
    }

    fn tones(&self, format: Format, conversion: Conversion) -> Tones {
        let layout = self.layout(format, conversion);
        self.scaled(&layout, conversion.background).tones
    }

    fn scaled(&self, layout: &Layout, background: Background) -> Arc<Scaled> {
        let mut last = (self.scaled.lock()).unwrap_or_else(PoisonError::into_inner);
        let new = (layout.area, layout.size, background);
        let is_same = |last: &&Arc<Scaled>| (last.area, last.size, last.background) == new;
        if let Some(last) = last.as_ref().filter(is_same) {
            return last.clone();
        }
        // In a larger one, some dots of all its parts are enough to know its shades.
        let [across, down] = layout.size;
        let every = (across as f64 * down as f64 / MOST_DOTS).sqrt().ceil() as usize;
        let places = layout.size.map(|size| (0..size).step_by(every).collect());
        let lights = self.mixed(layout, background, places);
        let scaled = Arc::new(Scaled {
            area: layout.area,
            size: layout.size,
            background,
            tones: Tones::of(&lights),
            lights: (every == 1).then_some(lights),
        });
        *last = Some(scaled.clone());
        scaled
    }

    /// Some columns and rows of the picture, in the size that it has on the screen.
    fn mixed(&self, layout: &Layout, background: Background, places: [Vec<i64>; 2]) -> Lights {
        let area = layout.area;
        let [across, down] = layout.size;
        let [columns, rows] = places;
        let mixes = |places: Vec<i64>, own, size| -> Vec<_> {
            let mixes = places.into_iter().map(|place| Mix::new(own, size, place));
            mixes.collect()
        };
        let columns = mixes(columns, area.width, across);
        let rows = mixes(rows, area.height, down);
        // Only the rows that something is taken from.
        let first = rows.iter().map(|row| row.first).min().unwrap_or(0);
        let end = rows.iter().map(|row| row.first + row.parts.len() as u32);
        let mut narrow = Vec::new();
        for y in first..end.max().unwrap_or(0) {
            let light = |x| self.light(area.x + x, area.y + y, background);
            narrow.extend(columns.iter().map(|column| column.of(light)));
        }
        Lights::from_fn(columns.len() as u32, rows.len() as u32, |x, y| {
            let light = |row| narrow[(row - first) as usize * columns.len() + x as usize];
            Luma([rows[y as usize].of(light)])
        })
    }
}

/// What a dot of a row is made of, if the row gets another length.
struct Mix {
    first: u32,
    /// How much there is of the first dot and of those after it, 1 in all.
    parts: Vec<f32>,
}

impl Mix {
    /// For the dot at `place`, if a row with `own` dots gets `size` of them.
    fn new(own: u32, size: i64, place: i64) -> Mix {
        // How many of the old dots one of the new ones covers.
        let covers = f64::from(own) / size as f64;
        let middle = (place as f64 + 0.5) * covers;
        let is_larger = covers < 1.;
        let reach = if is_larger { 2. } else { covers };
        let part = |dot: u32| {
            let far = (f64::from(dot) + 0.5 - middle).abs();
            match far {
                _ if far >= reach => 0.,
                _ if !is_larger => 1. - far / covers,
                // Catmull and Rom's curve keeps edges sharp in a larger picture.
                _ if far < 1. => (1.5 * far - 2.5) * far * far + 1.,
                _ => ((2.5 - 0.5 * far) * far - 4.) * far + 2.,
            }
        };
        let first = (middle - reach).floor().max(0.) as u32;
        let end = ((middle + reach).ceil() as u32).min(own);
        let parts: Vec<_> = (first..end).map(part).collect();
        let all: f64 = parts.iter().sum();
        Mix {
            first,
            parts: parts.iter().map(|part| (part / all) as f32).collect(),
        }
    }

    /// Never lighter or darker than all that is mixed. Otherwise, a few dots that
    /// are lighter than white paper would make the paper grey.
    fn of(&self, light: impl Fn(u32) -> f32) -> f32 {
        let (mut sum, mut darkest, mut lightest) = (0., f32::MAX, f32::MIN);
        for (dot, part) in (self.first..).zip(&self.parts) {
            let light = light(dot);
            sum += light * part;
            darkest = darkest.min(light);
            lightest = lightest.max(light);
        }
        sum.clamp(darkest, lightest)
    }
}

/// Puts dots on the screen, in rows of a width.
fn place(
    format: Format,
    conversion: Conversion,
    width: u32,
    [left, top]: [i64; 2],
    shades: Vec<u8>,
) -> Picture {
    let mut picture = Picture::new(format);
    if conversion.background == Background::Black {
        picture.invert();
    }
    for (y, row) in (top..).zip(shades.chunks_exact(width as usize)) {
        for (x, shade) in (left..).zip(row) {
            picture.set_dot(x as i32, y as i32, *shade);
        }
    }
    if conversion.inverted {
        picture.invert();
    }
    picture
}

/// About how light a dot looks, from 0 to 1.
fn seen(light: f32) -> f32 {
    light.clamp(0., 1.).sqrt()
}

fn sharp(lights: &Lights, tones: Tones, conversion: Conversion, black: u8) -> Vec<u8> {
    let darkness = f32::from(conversion.darkness.clamp(-100, 100)) / 100.;
    let usual = limit(tones.parts, conversion.background);
    let limit = match darkness > 0. {
        true => usual + (1. - usual) * darkness,
        false => usual + usual * darkness,
    };
    let shade = |light: &Luma<f32>| if seen(light.0[0]) < limit { black } else { 0 };
    lights.pixels().map(shade).collect()
}

/// Black where it is dark, or darker than around it.
fn lines(lights: &Lights, tones: Tones, conversion: Conversion, black: u8) -> Vec<u8> {
    /// How many dots on each side are around one.
    const AROUND: u32 = 3;
    /// Something that isn't dark needs as many dots, or it is only dirt.
    const FEWEST: usize = 6;
    // On black, lines are light.
    let is_light = conversion.background == Background::Black;
    let darkness = f32::from(conversion.darkness.clamp(-100, 100)) / 100.;
    let stronger = if is_light { -darkness } else { darkness };
    let dark = match stronger > 0. {
        true => 0.35 + 0.5 * stronger,
        false => 0.35 + 0.35 * stronger,
    };
    let difference = 0.12 * 4_f32.powf(-stronger);
    let (darkest, lightest) = (seen(tones.range.0), seen(tones.range.1));
    // Small differences in empty paper aren't lines.
    let range = (lightest - darkest).max(0.15);
    let (width, height) = lights.dimensions();
    let lights = Lights::from_fn(width, height, |x, y| {
        let light = seen(lights.get_pixel(x, y).0[0]);
        let from_paper = if is_light {
            light - darkest
        } else {
            lightest - light
        };
        Luma([1. - from_paper / range])
    });
    let light = |x, y| lights.get_pixel(x, y).0[0];
    // The average around each dot, first in its row, and then of these rows.
    let near = |at: u32, length: u32| at.saturating_sub(AROUND)..(at + AROUND + 1).min(length);
    let in_row = Lights::from_fn(width, height, |x, y| {
        let count = near(x, width).len() as f32;
        Luma([near(x, width).map(|x| light(x, y)).sum::<f32>() / count])
    });
    let is_line = |x, y| {
        let count = near(y, height).len() as f32;
        let rows = near(y, height).map(|y| in_row.get_pixel(x, y).0[0]);
        light(x, y) < dark || light(x, y) < rows.sum::<f32>() / count - difference
    };
    let place = |x: u32, y: u32| (y * width + x) as usize;
    let mut is_on = vec![false; place(0, height)];
    for (x, y, _) in lights.enumerate_pixels() {
        is_on[place(x, y)] = is_line(x, y);
    }
    let mut is_done = vec![false; is_on.len()];
    for (x, y, _) in lights.enumerate_pixels() {
        // All that belongs together, also across corners.
        let (mut found, mut places) = (Vec::new(), vec![(x, y)]);
        while let Some((x, y)) = places.pop() {
            if is_on[place(x, y)] && !std::mem::replace(&mut is_done[place(x, y)], true) {
                found.push((x, y));
                let down = y.saturating_sub(1)..(y + 2).min(height);
                let across = x.saturating_sub(1)..(x + 2).min(width);
                places.extend(down.flat_map(|y| across.clone().map(move |x| (x, y))));
            }
        }
        if found.len() < FEWEST && found.iter().all(|(x, y)| light(*x, *y) >= dark) {
            for (x, y) in found {
                is_on[place(x, y)] = false;
            }
        }
    }
    let shade = |is_on: bool| if is_on != is_light { black } else { 0 };
    is_on.into_iter().map(shade).collect()
}

/// What is darker than this, as [`seen`], becomes black.
fn limit(parts: Option<Parts>, background: Background) -> f32 {
    match (parts, background) {
        (Some(parts), _) => parts.limit,
        // With one shade alone, it shouldn't be lost on its background.
        (None, Background::White) => 0.94,
        (None, Background::Black) => 0.06,
    }
}

/// The dark and the light part of a picture.
#[derive(Clone, Copy)]
struct Parts {
    /// The lightness between them, as [`seen`].
    limit: f32,
    /// Whether most dots are clearly in one of them, as in a logo and not as in
    /// a photo.
    are_clear: bool,
}

impl Parts {
    /// Divides a picture where the averages of both parts are furthest apart,
    /// for their sizes (Otsu's method). `None` if it has only one shade.
    fn of(lights: &Lights) -> Option<Parts> {
        const STEPS: usize = 256;
        /// How far shades are from their average, in steps, if nobody sees that
        /// there is more than one.
        const SAME: f64 = 3.;
        /// How much of all differences is the one between the two parts. It is 1
        /// in a picture with two shades, and 0.75 if it has all of them equally
        /// often.
        const CLEAR: f64 = 0.8;
        let mut counts = [0_u32; STEPS];
        for light in lights.pixels() {
            counts[(seen(light.0[0]) * (STEPS - 1) as f32).round() as usize] += 1;
        }
        let counts = counts.map(f64::from);
        let all: f64 = counts.iter().sum();
        let average = |power: i32| -> f64 {
            let steps = counts.iter().enumerate();
            let sums = steps.map(|(step, count)| (step as f64).powi(power) * count);
            sums.sum::<f64>() / all
        };
        let middle = average(1);
        let spread = average(2) - middle * middle;
        if spread < SAME * SAME {
            return None;
        }
        let (mut dark, mut dark_sum) = (0., 0.);
        let (mut best, mut first, mut last) = (0., 0, 0);
        for (step, count) in counts.iter().enumerate() {
            dark += count;
            dark_sum += step as f64 * count;
            let light = all - dark;
            if dark == 0. || light == 0. {
                continue;
            }
            let apart = dark_sum / dark - (all * middle - dark_sum) / light;
            let own = dark * light / (all * all) * apart * apart;
            if own > best {
                (best, first, last) = (own, step, step);
            } else if own == best {
                last = step;
            }
        }
        Some(Parts {
            limit: (first + last + 1) as f32 / 2. / (STEPS - 1) as f32,
            are_clear: best >= spread * CLEAR,
        })
    }
}

/// Gives each dot the closest grey of some that are equally far apart. `steps`
/// is one less than how many there are, with black and white.
fn greys(lights: &Lights, black: u8, steps: u8) -> Vec<u8> {
    let (black, steps) = (f32::from(black), f32::from(steps));
    let step = |light: &f32| ((1. - seen(*light)) * steps).round();
    let shade = |light| (step(light) * black / steps).round() as u8;
    lights.as_raw().iter().map(shade).collect()
}

/// Gives what a dot is too dark or too light to its neighbours, so that a group
/// of dots has the right light together (Floyd and Steinberg's method). A dot is
/// 0 for white or 1 for black.
fn dotted(lights: &Lights) -> Vec<u8> {
    /// What is nearly black or white becomes that. A few dots that are far apart
    /// don't look like a shade, but like dirt.
    const NEARLY: Range<f32> = 0.02..0.95;
    let width = lights.width() as usize;
    let clean = |light| (light - NEARLY.start) / (NEARLY.end - NEARLY.start);
    let lights = lights.as_raw().iter();
    let lights: Vec<_> = lights.map(|light| clean(light).clamp(0., 1.)).collect();
    let mut shades = vec![0; lights.len()];
    // For each dot of this row and the next, with one more at both ends.
    let mut errors = [vec![0_f32; width + 2], vec![0_f32; width + 2]];
    for (row, lights) in lights.chunks_exact(width).enumerate() {
        // Every second row goes back, which avoids slanted lines.
        let back = row % 2 == 1;
        for step in 0..width {
            let x = if back { width - 1 - step } else { step };
            let wanted = 1. - lights[x] + errors[0][x + 1];
            let shade = wanted.round().clamp(0., 1.);
            shades[row * width + x] = shade as u8;
            let error = (wanted - shade) / 16.;
            let (next, before) = if back { (x, x + 2) } else { (x + 2, x) };
            errors[0][next] += error * 7.;
            errors[1][before] += error * 3.;
            errors[1][x + 1] += error * 5.;
            errors[1][next] += error;
        }
        errors.swap(0, 1);
        errors[1].fill(0.);
    }
    shades
}

/// The light of all dots, so that they are from black to white and as dark as a
/// person wants.
fn stretched(lights: &Lights, tones: Tones, darkness: i8) -> Lights {
    let stronger = 2_f32.powf(f32::from(darkness.clamp(-100, 100)) / 50.);
    let (darkest, lightest) = tones.usual_range;
    let mut lights = lights.clone();
    for light in lights.iter_mut() {
        let part = (*light - darkest) / (lightest - darkest);
        *light = part.clamp(0., 1.).powf(stronger);
    }
    lights
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::tests::drawn;

    const GX12: Format = Format {
        width: 128,
        height: 64,
        black: 1,
    };
    const GREYS: Format = Format {
        width: 212,
        height: 64,
        black: 15,
    };
    const SHARP: Conversion = Conversion {
        fit: Fit::OwnSize,
        position: Position::MIDDLE,
        trim: false,
        background: Background::White,
        look: Look::Sharp,
        darkness: 0,
        inverted: false,
    };

    fn small(width: u32, height: u32) -> Format {
        Format {
            width,
            height,
            black: 1,
        }
    }

    fn original(width: u32, height: u32, dot: impl Fn(u32, u32) -> [u8; 4]) -> Original {
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let rgba: Vec<_> = places.flat_map(|(x, y)| dot(x, y)).collect();
        Original::new(width, height, &rgba).unwrap()
    }

    fn grey(value: u8) -> [u8; 4] {
        [value, value, value, 255]
    }

    /// The part of the dots that are black.
    fn ink(picture: &Picture) -> f32 {
        let Format { width, height, .. } = picture.format();
        let places = (0..height as i32).flat_map(|y| (0..width as i32).map(move |x| (x, y)));
        let black = places.filter(|(x, y)| picture.dot(*x, *y) == Some(1));
        black.count() as f32 / (width * height) as f32
    }

    #[test]
    fn only_whole_pictures_can_be_read() {
        assert!(Original::new(0, 0, &[]).is_none());
        assert!(Original::new(0, 5, &[]).is_none());
        assert!(Original::new(2, 1, &[0; 7]).is_none());
        assert!(Original::new(2, 1, &[0; 9]).is_none());
        assert!(Original::new(u32::MAX, u32::MAX, &[0; 4]).is_none());
        assert!(Original::new(2, 1, &[0; 8]).is_some());
    }

    #[test]
    fn a_drawn_picture_keeps_its_dots() {
        let shapes = drawn(&["#..#", ".##.", "#..#"]);
        let own = Original::new(4, 3, &shapes.to_rgba()).unwrap();
        let conversion = own.suggestion(GX12);
        assert_eq!(conversion, SHARP);
        let picture = own.convert(small(6, 5), conversion);
        let around = ["......", ".#..#.", "..##..", ".#..#.", "......"];
        assert_eq!(picture, drawn(&around));
        // What doesn't fit is cut off, the same on both sides.
        assert_eq!(own.convert(small(2, 1), conversion), drawn(&["##"]));
        let inverted = Conversion {
            inverted: true,
            ..conversion
        };
        let around = ["######", "#.##.#", "##..##", "#.##.#", "######"];
        assert_eq!(own.convert(small(6, 5), inverted), drawn(&around));
    }

    #[test]
    fn a_picture_for_a_wider_screen_keeps_its_dots() {
        // A drawing of 212 by 64 with three marks, on a screen of 128 by 64.
        let marks = [30, 110, 180];
        let wide = original(212, 64, |x, y| {
            grey(if y == 20 && marks.contains(&x) {
                0
            } else {
                255
            })
        });
        let conversion = wide.suggestion(GX12);
        assert_eq!((conversion.fit, conversion.trim), (Fit::OwnSize, true));
        let all = Conversion {
            trim: false,
            ..conversion
        };
        assert_eq!(wide.can_move(GX12, all), (true, false));
        let shown = |position| {
            let picture = wide.convert(GX12, Conversion { position, ..all });
            let row = (0..128).filter(|x| picture.dot(*x, 20) == Some(1));
            row.collect::<Vec<_>>()
        };
        assert_eq!(shown(Position::MIDDLE), [68]);
        // It follows the mouse dot by dot, and stops at its edges.
        let moved = |right| wide.moved(GX12, all, right, 5);
        assert_eq!(shown(moved(1)), [69]);
        assert_eq!(shown(moved(41)), [29, 109]);
        assert_eq!(shown(moved(42)), [30, 110]);
        assert_eq!(moved(42), moved(i32::MAX));
        assert_eq!(shown(moved(-42)), [26, 96]);
        assert_eq!(moved(-42), moved(i32::MIN));
        assert_eq!(moved(-42).across, 1.);
        assert_eq!(moved(-42).down, 0.5);
        // From anywhere to anywhere.
        for one in -42..=42 {
            let from = Conversion {
                position: moved(one),
                ..all
            };
            let to = wide.moved(GX12, from, 7 - one, 0);
            assert_eq!(shown(to), [75], "{one}");
        }
    }

    #[test]
    fn a_smaller_picture_goes_to_the_edges() {
        let dot = original(1, 1, |_, _| grey(0));
        let shown = |position| {
            let picture = dot.convert(small(5, 3), Conversion { position, ..SHARP });
            let mut places = (0..3).flat_map(|y| (0..5).map(move |x| (x, y)));
            places.find(|(x, y)| picture.dot(*x, *y) == Some(1))
        };
        assert_eq!(shown(Position::MIDDLE), Some((2, 1)));
        let moved = |right, down| dot.moved(small(5, 3), SHARP, right, down);
        assert_eq!(shown(moved(1, -1)), Some((3, 0)));
        assert_eq!(shown(moved(-9, 9)), Some((0, 2)));
        // Numbers that make no sense do no harm.
        for (across, down) in [(f64::NAN, -3.), (f64::INFINITY, f64::NEG_INFINITY)] {
            assert!(shown(Position { across, down }).is_some());
        }
    }

    #[test]
    fn moving_changes_no_dots() {
        // Light on one side and dark on the other, with something everywhere.
        let photo = original(301, 97, |x, y| {
            grey((x / 2 + (x * 37 + y * 91 + x * y) % 90) as u8)
        });
        for (fit, format) in [
            (Fit::Fill, GX12),
            (Fit::OwnSize, GX12),
            (Fit::OwnSize, GREYS),
        ] {
            for look in Look::ALL {
                let first = Conversion {
                    fit,
                    look,
                    position: Position {
                        across: 1.,
                        down: 0.3,
                    },
                    ..SHARP
                };
                let before = photo.convert(format, first);
                for right in [1, 14, 40] {
                    let position = photo.moved(format, first, right, 0);
                    let after = photo.convert(format, Conversion { position, ..first });
                    let places =
                        (0..64).flat_map(|y| (0..format.width as i32).map(move |x| (x, y)));
                    for (x, y) in places.filter(|(x, _)| *x >= right) {
                        assert_eq!(
                            after.dot(x, y),
                            before.dot(x - right, y),
                            "{look:?} {x} {y}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn large_pictures_keep_their_shades_too() {
        // Too large to keep all of it, with an empty part on the right.
        let large = original(1000, 700, |x, y| {
            grey(match x {
                0..500 if (x / 40 + y / 40) % 2 == 0 => 30,
                0..500 => 120,
                _ => 240 + ((x * 3 + y * 7) % 5) as u8,
            })
        });
        for look in Look::ALL {
            let shown = |across| {
                let position = Position { across, down: 0.5 };
                ink(&large.convert(
                    GX12,
                    Conversion {
                        look,
                        position,
                        ..SHARP
                    },
                ))
            };
            assert_eq!(shown(1.), 0., "{look:?}");
            assert!(shown(0.) > 0.3, "{look:?}");
        }
        for look in [Look::Sharp, Look::Lines] {
            let first = Conversion { look, ..SHARP };
            let before = large.convert(GX12, first);
            let position = large.moved(GX12, first, 9, 3);
            let after = large.convert(GX12, Conversion { position, ..first });
            for (x, y) in (9..128).flat_map(|x| (3..64).map(move |y| (x, y))) {
                assert_eq!(
                    after.dot(x, y),
                    before.dot(x - 9, y - 3),
                    "{look:?} {x} {y}"
                );
            }
        }
    }

    #[test]
    fn empty_paper_stays_empty() {
        // Each colour of each dot is a little lighter or darker, as in a photo.
        let mut seed = 1_u32;
        let mut noise = |size: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) % (2 * size + 1)) as u8
        };
        for (paper, size) in [(242, 3), (237, 8), (220, 15)] {
            let rgba: Vec<u8> = (0..400 * 300)
                .flat_map(|_| {
                    [
                        paper + noise(size),
                        paper + noise(size),
                        paper + noise(size),
                        255,
                    ]
                })
                .collect();
            let own = Original::new(400, 300, &rgba).unwrap();
            let conversion = own.suggestion(GX12);
            assert_eq!(conversion.background, Background::White, "{size}");
            for fit in [Fit::Whole, Fit::Fill] {
                let look = Look::Lines;
                let picture = own.convert(
                    GX12,
                    Conversion {
                        look,
                        fit,
                        ..conversion
                    },
                );
                assert_eq!(ink(&picture), 0., "{size} {fit:?}");
            }
        }
    }

    #[test]
    fn light_backgrounds_stay_clean() {
        // Nearly white paper, as in many pictures, with a grey ring and a black dot.
        let ring = original(60, 40, |x, y| {
            let far = (f64::from(x) - 20.).hypot(f64::from(y) - 20.);
            match far {
                _ if far < 4. => grey(0),
                _ if (12. ..17.).contains(&far) => grey(150),
                _ => grey(245 + ((x * 7 + y * 5) % 5) as u8),
            }
        });
        let conversion = Conversion {
            fit: Fit::Fill,
            look: Look::Shaded,
            ..SHARP
        };
        let picture = ring.convert(GX12, conversion);
        let black = |from: i32, to: i32| {
            let places = (0..64).flat_map(|y| (from..to).map(move |x| (x, y)));
            places
                .filter(|(x, y)| picture.dot(*x, *y) == Some(1))
                .count()
        };
        assert_eq!(black(83, 128), 0);
        assert!(black(0, 80) > 500);
    }

    #[test]
    fn lines_leave_out_greys() {
        // A grey area with a dark line around it, and a pale line across the paper.
        let own = original(128, 64, |x, y| match (x, y) {
            (20..=60, 10..=50) if matches!(x, 20 | 60) || matches!(y, 10 | 50) => grey(60),
            (20..=60, 10..=50) => grey(170),
            (90, _) => grey(180),
            // Dirt.
            (110..=111, 30..=31) => grey(200),
            _ => grey(250),
        });
        let conversion = Conversion {
            look: Look::Lines,
            ..SHARP
        };
        let picture = own.convert(GX12, conversion);
        for (place, shade) in [
            ((20, 30), 1),
            ((40, 10), 1),
            ((40, 30), 0),
            ((90, 5), 1),
            ((89, 5), 0),
            ((110, 30), 0),
            ((5, 5), 0),
        ] {
            assert_eq!(picture.dot(place.0, place.1), Some(shade), "{place:?}");
        }
        let mut last = 0.;
        for darkness in [-100, -50, 0, 50, 100] {
            let now = ink(&own.convert(
                GX12,
                Conversion {
                    darkness,
                    ..conversion
                },
            ));
            assert!(now >= last, "{darkness}");
            last = now;
        }

        // The other way round on black.
        let night = original(128, 64, |x, _| {
            grey(match x {
                40 => 250,
                60..=100 => 70,
                _ => 10,
            })
        });
        let conversion = Conversion {
            background: Background::Black,
            ..conversion
        };
        let picture = night.convert(GX12, conversion);
        assert_eq!(picture.dot(40, 9), Some(0));
        assert_eq!(picture.dot(80, 9), Some(1));
        assert_eq!(picture.dot(5, 9), Some(1));
    }

    #[test]
    fn a_logo_fills_the_height() {
        // A dark ring in the corner of a much larger light picture.
        let logo = original(1000, 800, |x, y| {
            let far = (f64::from(x) - 200.).hypot(f64::from(y) - 200.);
            grey(if (60. ..100.).contains(&far) { 40 } else { 250 })
        });
        let conversion = logo.suggestion(GX12);
        assert_eq!((conversion.fit, conversion.trim), (Fit::Whole, true));
        assert_eq!(conversion.look, Look::Sharp);
        let picture = logo.convert(GX12, conversion);
        let row = |y| (0..128).map(move |x| (x, y));
        let is_black = |(x, y): (i32, i32)| picture.dot(x, y) == Some(1);
        // It touches the top and the bottom, and is in the middle.
        assert!(row(0).any(is_black) && row(63).any(is_black));
        let across: Vec<_> = row(32).filter(|place| is_black(*place)).collect();
        assert_eq!(across.first().unwrap().0, 32);
        assert_eq!(across.last().unwrap().0, 95);
        assert_eq!(picture.dot(64, 32), Some(0));

        let whole = logo.convert(
            GX12,
            Conversion {
                trim: false,
                ..conversion
            },
        );
        assert!(ink(&whole) < ink(&picture) / 10.);
        assert!(ink(&whole) > 0.);
    }

    #[test]
    fn each_fit_shows_its_part() {
        // Black above, white below, and so high that it can't all be large.
        let high = original(100, 400, |_, y| grey(if y < 200 { 0 } else { 255 }));
        let convert = |fit| high.convert(GX12, Conversion { fit, ..SHARP });
        // 16 dots wide.
        let whole = convert(Fit::Whole);
        assert_eq!(whole.dot(56, 0), Some(1));
        assert_eq!(whole.dot(55, 0), Some(0));
        assert_eq!(whole.dot(71, 31), Some(1));
        assert_eq!(whole.dot(72, 31), Some(0));
        assert_eq!(ink(&whole), 0.0625);
        let filled = convert(Fit::Fill);
        assert_eq!(filled.dot(0, 31), Some(1));
        assert_eq!(filled.dot(127, 32), Some(0));
        assert_eq!(ink(&filled), 0.5);
        let own = convert(Fit::OwnSize);
        assert_eq!(own.dot(14, 0), Some(1));
        assert_eq!(own.dot(13, 0), Some(0));
        assert_eq!(own.dot(14, 32), Some(0));
    }

    #[test]
    fn white_on_nothing_can_be_seen() {
        let clear = |colour: [u8; 3]| {
            original(300, 300, |x, y| match x / 100 == 1 && y / 100 == 1 {
                true => [colour[0], colour[1], colour[2], 255],
                // Programs leave any colour in what can't be seen.
                false => [0, 0, 255, 0],
            })
        };
        for (colour, background, middle) in [
            ([255, 255, 255], Background::Black, 0),
            ([255, 240, 220], Background::Black, 0),
            ([30, 60, 160], Background::White, 1),
            ([240, 120, 20], Background::White, 1),
        ] {
            let own = clear(colour);
            let conversion = own.suggestion(GX12);
            assert_eq!(conversion.background, background, "{colour:?}");
            let picture = own.convert(GX12, conversion);
            assert_eq!(picture.dot(64, 32), Some(middle));
            assert_eq!(picture.dot(0, 0), Some(1 - middle));
        }
        // One shade alone, and so not darker or lighter than the rest.
        let own = original(90, 90, |_, _| [240, 120, 20, 255]);
        assert_eq!(ink(&own.convert(GX12, own.suggestion(GX12))), 0.5);
        // Nothing at all.
        let conversion = original(9, 9, |_, _| [0; 4]).suggestion(GX12);
        assert_eq!(conversion.background, Background::White);
    }

    #[test]
    fn dark_pictures_get_a_dark_background() {
        let own = original(200, 200, |x, y| {
            let is_inside = (50..150).contains(&x) && (50..150).contains(&y);
            grey(if is_inside { 240 } else { 20 })
        });
        let conversion = own.suggestion(GX12);
        assert_eq!(conversion.background, Background::Black);
        let picture = own.convert(GX12, conversion);
        assert_eq!(picture.dot(0, 0), Some(1));
        assert_eq!(picture.dot(64, 32), Some(0));
    }

    #[test]
    fn edges_go_on_in_the_background() {
        // Its own background is neither light nor dark.
        let own = original(200, 200, |x, y| {
            let is_inside = (50..150).contains(&x) && (50..150).contains(&y);
            match is_inside && (x + y) % 100 < 50 {
                true => grey(250),
                false => [40, 110, 200, 255],
            }
        });
        let conversion = own.suggestion(GX12);
        assert_eq!(conversion.background, Background::Black);
        assert_eq!(own.convert(GX12, conversion).dot(0, 0), Some(1));
    }

    #[test]
    fn weak_pictures_are_not_lost() {
        for value in [20, 60, 128, 200] {
            let own = original(128, 64, |_, _| grey(value));
            assert_eq!(ink(&own.convert(GX12, own.suggestion(GX12))), 1., "{value}");
        }
        // Two shades that are nearly the same.
        let own = original(128, 64, |x, _| grey(if x < 64 { 120 } else { 130 }));
        let picture = own.convert(GX12, own.suggestion(GX12));
        assert_eq!(picture.dot(0, 0), Some(1));
        assert_eq!(ink(&picture), 0.5);
    }

    #[test]
    fn only_empty_edges_are_left_out() {
        // The sky of a photo is above, and not all around.
        let photo = original(100, 50, |_, y| grey(if y < 30 { 250 } else { 90 }));
        let conversion = Conversion {
            fit: Fit::Whole,
            trim: true,
            ..SHARP
        };
        let picture = photo.convert(small(100, 50), conversion);
        assert_eq!(ink(&picture), 0.4);
    }

    #[test]
    fn dots_have_the_light_of_the_photo() {
        let ramp = original(512, 256, |x, _| grey((x / 2) as u8));
        let conversion = ramp.suggestion(GX12);
        assert_eq!(conversion.look, Look::Shaded);
        let picture = ramp.convert(GX12, conversion);
        // A grey of 188 gives half the light of white.
        let part = |from: i32, to: i32| {
            let places = (0..64).flat_map(|y| (from..to).map(move |x| (x, y)));
            let black = places.filter(|(x, y)| picture.dot(*x, *y) == Some(1));
            black.count() as f32 / ((to - from) * 64) as f32
        };
        assert!((part(90, 98) - 0.5).abs() < 0.05, "{}", part(90, 98));
        assert!(part(0, 8) > 0.98);
        assert!(part(120, 128) < 0.1);

        let mut last = 0.;
        for darkness in [i8::MIN, -100, -50, 0, 50, 100, i8::MAX] {
            let now = ink(&ramp.convert(
                GX12,
                Conversion {
                    darkness,
                    ..conversion
                },
            ));
            assert!(now >= last, "{darkness}");
            last = now;
        }
        assert!(last > ink(&picture) + 0.1);
    }

    #[test]
    fn darkness_goes_to_both_ends() {
        let ramp = original(256, 64, |x, _| grey(x as u8));
        let ink = |darkness| {
            let conversion = Conversion {
                fit: Fit::Whole,
                darkness,
                ..SHARP
            };
            ink(&ramp.convert(small(256, 64), conversion))
        };
        assert_eq!(ink(-100), 0.);
        assert!(ink(100) > 0.99 && ink(100) < 1.);
        assert!(ink(-30) < ink(0) && ink(0) < ink(30));
    }

    #[test]
    fn a_single_shade_stays() {
        for look in Look::ALL {
            for (value, ink_there) in [(0, 1.), (255, 0.)] {
                for fit in Fit::ALL {
                    let own = original(128, 64, |_, _| grey(value));
                    let conversion = Conversion {
                        fit,
                        look,
                        trim: true,
                        ..SHARP
                    };
                    assert_eq!(ink(&own.convert(GX12, conversion)), ink_there);
                }
            }
        }
        let own = original(128, 64, |_, _| grey(188));
        let conversion = Conversion {
            look: Look::Shaded,
            ..SHARP
        };
        let there = ink(&own.convert(GX12, conversion));
        assert!((there - 0.5).abs() < 0.02, "{there}");
    }

    #[test]
    fn any_size_can_be_converted() {
        let sizes = [(1, 1), (1, 900), (900, 1), (127, 65), (129, 63), (3, 2)];
        for (width, height) in sizes {
            let own = original(width, height, |x, y| grey((x * 37 + y * 91) as u8));
            for fit in Fit::ALL {
                for look in Look::ALL {
                    for trim in [false, true] {
                        let conversion = Conversion {
                            fit,
                            trim,
                            look,
                            ..own.suggestion(GX12)
                        };
                        let picture = own.convert(GX12, conversion);
                        assert_eq!(picture.format(), GX12);
                    }
                }
            }
        }
    }

    #[test]
    fn greys_are_as_many_as_fit() {
        const X9E: Format = Format {
            width: 212,
            height: 64,
            black: 15,
        };
        let shades = |picture: &Picture| {
            let dots = (0..64).flat_map(|y| (0..212).map(move |x| (x, y)));
            let shades: std::collections::BTreeSet<_> =
                dots.map(|(x, y)| picture.dot(x, y).unwrap()).collect();
            shades
        };
        let ramp = original(512, 256, |x, _| grey((x / 2) as u8));
        let conversion = Conversion {
            fit: Fit::Fill,
            ..ramp.suggestion(X9E)
        };
        assert_eq!(conversion.look, Look::Shaded);
        let picture = ramp.convert(X9E, conversion);
        assert_eq!(shades(&picture), (0..=15).collect());
        assert_eq!(picture.dot(0, 5), Some(15));
        assert_eq!(picture.dot(100, 5), Some(8));

        // The same with so many small differences that fewer greys have to do.
        let rough = original(512, 256, |x, y| {
            grey((x / 4 + x * x * 7 % 61 + y * x * 13 % 47) as u8)
        });
        let picture = rough.convert(X9E, conversion);
        assert_eq!(picture.check(), Ok(()));
        let shades = shades(&picture);
        assert!(shades.len() < 8, "{shades:?}");
        assert!(shades.contains(&0) && shades.contains(&15));
    }
}
