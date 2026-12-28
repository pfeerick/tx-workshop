// SPDX-License-Identifier: GPL-3.0-or-later

//! Makes start-up pictures from pictures of any size and colour.

use image::imageops::{self, FilterType};
use image::{ImageBuffer, Luma};

use crate::picture::{Format, Picture};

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
}

/// How to make a start-up picture from another picture.
///
/// [`Original::suggestion`] has a good one to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conversion {
    pub fit: Fit,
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

/// Which part of the picture is on the screen, and how large.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// All of it, as large as it fits.
    Whole,
    /// Its middle, so that it fills the screen.
    Fill,
    /// Dot for dot. Cuts off what doesn't fit.
    OwnSize,
}

impl Fit {
    pub const ALL: [Fit; 3] = [Fit::Whole, Fit::Fill, Fit::OwnSize];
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
}

impl Look {
    pub const ALL: [Look; 2] = [Look::Sharp, Look::Shaded];
}

/// A part of a picture.
#[derive(Clone, Copy)]
struct Area {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Area {
    fn all(lights: &Lights) -> Area {
        Area {
            x: 0,
            y: 0,
            width: lights.width(),
            height: lights.height(),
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
        })
    }

    /// What suits this picture best, as far as a program can tell.
    pub fn suggestion(&self, format: Format) -> Conversion {
        let is_small = self.width <= format.width && self.height <= format.height;
        // Someone made it dot by dot, perhaps for another radio.
        let is_drawn = is_small
            && (self.dots.iter())
                .all(|(light, opacity)| *opacity == 0. || *opacity == 1. && light.fract() == 0.);
        let mut conversion = Conversion {
            fit: if is_drawn { Fit::OwnSize } else { Fit::Whole },
            trim: !is_drawn,
            background: self.background(),
            look: Look::Sharp,
            darkness: 0,
            inverted: false,
        };
        let parts = Parts::of(&self.fitted(format, conversion));
        if parts.is_some_and(|parts| !parts.are_clear) {
            conversion.look = Look::Shaded;
        }
        conversion
    }

    /// The one that the edges go on in without a border, once they are black or
    /// white. If one can see through them, white, as on the radio's screen.
    fn background(&self) -> Background {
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
            let parts = Parts::of(&self.lights(Background::White));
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

    fn lights(&self, background: Background) -> Lights {
        let behind = match background {
            Background::White => 1.,
            Background::Black => 0.,
        };
        let lights = self.dots.iter();
        let lights = lights.map(|(light, opacity)| light + (1. - opacity) * behind);
        Lights::from_vec(self.width, self.height, lights.collect())
            .expect("there is one for each dot")
    }

    /// Takes some milliseconds, so it can follow a slider.
    ///
    /// With greys, it uses as many as there is room for in the firmware. With
    /// many small parts not even black and white may fit on radios with greys,
    /// whatever the look, so ask [`Picture::check`] too.
    pub fn convert(&self, format: Format, conversion: Conversion) -> Picture {
        let lights = self.fitted(format, conversion);
        let place = |shades| place(format, conversion, &lights, shades);
        match conversion.look {
            Look::Sharp => place(sharp(&lights, conversion, format.black)),
            Look::Shaded if !format.has_greys() => place(dotted(&lights, conversion.darkness)),
            Look::Shaded => {
                let mut steps = format.black;
                loop {
                    let picture = place(greys(&lights, conversion.darkness, format.black, steps));
                    if steps == 1 || picture.check().is_ok() {
                        return picture;
                    }
                    steps -= 1;
                }
            }
        }
    }

    /// The part that is on the screen, with the size that it has there.
    fn fitted(&self, format: Format, conversion: Conversion) -> Lights {
        let lights = self.lights(conversion.background);
        let area = match conversion.trim {
            true => filled(&lights),
            false => Area::all(&lights),
        };
        let across = f64::from(format.width) / f64::from(area.width);
        let down = f64::from(format.height) / f64::from(area.height);
        let scale = match conversion.fit {
            Fit::Whole => across.min(down),
            Fit::Fill => across.max(down),
            Fit::OwnSize => 1.,
        };
        let length = |own: u32, screen: u32| {
            // As much of it as fits on the screen, and its length there.
            let part = f64::from(own).min(f64::from(screen) / scale);
            let there = (part * scale).round().clamp(1., f64::from(screen));
            ((part.round() as u32).clamp(1, own), there as u32)
        };
        let (width, new_width) = length(area.width, format.width);
        let (height, new_height) = length(area.height, format.height);
        let part = imageops::crop_imm(
            &lights,
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        if (width, height) == (new_width, new_height) {
            return part.to_image();
        }
        let filter = match scale < 1. {
            true => FilterType::Triangle,
            false => FilterType::CatmullRom,
        };
        imageops::resize(&*part, new_width, new_height, filter)
    }
}

/// Puts the dots in the middle of the screen.
fn place(format: Format, conversion: Conversion, lights: &Lights, shades: Vec<u8>) -> Picture {
    let mut picture = Picture::new(format);
    if conversion.background == Background::Black {
        picture.invert();
    }
    let left = (format.width - lights.width()) / 2;
    let top = (format.height - lights.height()) / 2;
    for ((x, y, _), shade) in lights.enumerate_pixels().zip(shades) {
        picture.set_dot((left + x) as i32, (top + y) as i32, shade);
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

/// The part without the edges that have the same shade as the corners. All of it
/// if there is nothing else, or if the corners differ, as in most photos.
fn filled(lights: &Lights) -> Area {
    /// Many files have small differences that nobody sees.
    const SAME: f32 = 0.06;
    let (last_x, last_y) = (lights.width() - 1, lights.height() - 1);
    let corner = seen(lights.get_pixel(0, 0).0[0]);
    let differs = |light: &Luma<f32>| (seen(light.0[0]) - corner).abs() > SAME;
    let corners = [(last_x, 0), (0, last_y), (last_x, last_y)];
    if (corners.iter()).any(|(x, y)| differs(lights.get_pixel(*x, *y))) {
        return Area::all(lights);
    }
    let (mut left, mut right, mut top, mut bottom) = (u32::MAX, 0, u32::MAX, 0);
    for (x, y, light) in lights.enumerate_pixels() {
        if differs(light) {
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
        false => Area::all(lights),
    }
}

fn sharp(lights: &Lights, conversion: Conversion, black: u8) -> Vec<u8> {
    let darkness = f32::from(conversion.darkness.clamp(-100, 100)) / 100.;
    let usual = limit(Parts::of(lights), conversion.background);
    let limit = match darkness > 0. {
        true => usual + (1. - usual) * darkness,
        false => usual + usual * darkness,
    };
    let shade = |light: &Luma<f32>| if seen(light.0[0]) < limit { black } else { 0 };
    lights.pixels().map(shade).collect()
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
fn greys(lights: &Lights, darkness: i8, black: u8, steps: u8) -> Vec<u8> {
    let (black, steps) = (f32::from(black), f32::from(steps));
    let lights = stretched(lights, darkness);
    let step = lights.map(|light| ((1. - seen(light)) * steps).round());
    step.map(|step| (step * black / steps).round() as u8)
        .collect()
}

/// Gives what a dot is too dark or too light to its neighbours, so that a group
/// of dots has the right light together (Floyd and Steinberg's method). A dot is
/// 0 for white or 1 for black.
fn dotted(lights: &Lights, darkness: i8) -> Vec<u8> {
    let width = lights.width() as usize;
    let lights: Vec<_> = stretched(lights, darkness).collect();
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
fn stretched(lights: &Lights, darkness: i8) -> impl Iterator<Item = f32> {
    let stronger = 2_f32.powf(f32::from(darkness.clamp(-100, 100)) / 50.);
    let (darkest, lightest) = range(lights);
    let lights = lights.as_raw().iter();
    lights.map(move |light| {
        let light = (light - darkest) / (lightest - darkest);
        light.clamp(0., 1.).powf(stronger)
    })
}

/// The darkest and the lightest dot, without the few that are far from all
/// others. Between these are all the shades that a photo needs.
fn range(lights: &Lights) -> (f32, f32) {
    let mut sorted = lights.as_raw().clone();
    sorted.sort_by(f32::total_cmp);
    let few = sorted.len() / 100;
    let (darkest, lightest) = (sorted[few], sorted[sorted.len() - 1 - few]);
    match lightest - darkest > 0.02 {
        true => (darkest, lightest),
        // With a single shade there is nothing to make clearer.
        false => (0., 1.),
    }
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
    const SHARP: Conversion = Conversion {
        fit: Fit::OwnSize,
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
