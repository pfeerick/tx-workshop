// SPDX-License-Identifier: GPL-3.0-or-later

//! The colours of the lines in a graph. How different two of them look is worked
//! out in Oklab, where the same distance looks about equally large everywhere.

use std::sync::LazyLock;

use gpui::{Hsla, rgb};

use crate::form::number_of;

/// Closer ones are too alike for two lines in one graph.
const ALIKE: f32 = 0.06;

/// Easy to tell apart, also for people who don't see all colours: for a light and
/// for a dark background.
pub const FIRST: [[u32; 2]; 8] = [
    [0x25_7de0, 0x33_8ced],
    [0xf4_7230, 0xe7_6624],
    [0x00_b894, 0x00_a888],
    [0xf2_a600, 0xd2_8e05],
    [0xee_7fac, 0xe2_4d8b],
    [0x00_8a17, 0x0a_ac23],
    [0x6a_4ce2, 0x98_87ef],
    [0xec_4647, 0xeb_6263],
];

/// The first ones, and then always the one that is the least like those before it.
static ALL: LazyLock<Vec<[u32; 2]>> = LazyLock::new(|| {
    let hues = (0..36).map(|hue| hue as f32 * 10.);
    let mut others: Vec<[u32; 2]> = hues
        .flat_map(|hue| {
            let shades = [(0.42, 0.56, 0.09), (0.55, 0.68, 0.13), (0.68, 0.8, 0.11)];
            shades.map(|(light, dark, strength)| {
                [light, dark].map(|lightness| {
                    let (sin, cos) = hue.to_radians().sin_cos();
                    from_lab([lightness, strength * cos, strength * sin])
                })
            })
        })
        .collect();
    let mut all = FIRST.to_vec();
    let mut nearest: Vec<f32> = (others.iter())
        .map(|other| {
            let first = FIRST.iter().map(|one| pair_distance(*one, *other));
            first.fold(f32::MAX, f32::min)
        })
        .collect();
    while let Some(best) = (0..others.len()).max_by(|a, b| nearest[*a].total_cmp(&nearest[*b])) {
        let new = others.swap_remove(best);
        nearest.swap_remove(best);
        for (other, nearest) in others.iter().zip(&mut nearest) {
            *nearest = nearest.min(pair_distance(new, *other));
        }
        all.push(new);
    }
    all
});

/// The colour of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    /// One of the app's own, by its number.
    Own(usize),
    /// As `0xRRGGBB`, from the person.
    Chosen(u32),
}

impl Paint {
    /// An own colour that isn't like any of these.
    pub fn unlike(others: &[Paint]) -> Paint {
        let is_free = |own: &Paint| others.iter().all(|other| !own.is_like(*other));
        let mut all = (0..ALL.len()).map(Paint::Own);
        // Many chosen ones can leave none free.
        let unused = all.clone().find(|own| !others.contains(own));
        all.find(is_free).or(unused).unwrap_or(Paint::Own(0))
    }

    pub fn is_like(self, other: Paint) -> bool {
        match (self, other) {
            (Paint::Own(one), Paint::Own(other)) => one == other,
            (one, other) => {
                let pairs = one.pair().into_iter().zip(other.pair());
                pairs
                    .into_iter()
                    .any(|(one, other)| distance(one, other) < ALIKE)
            }
        }
    }

    /// For a light and for a dark background.
    fn pair(self) -> [u32; 2] {
        match self {
            Paint::Own(number) => ALL[number % ALL.len()],
            Paint::Chosen(colour) => [colour; 2],
        }
    }

    pub fn on(self, background: Hsla, is_dark: bool) -> Hsla {
        let colour = self.pair()[usize::from(is_dark)];
        match self {
            Paint::Own(_) => rgb(colour).into(),
            Paint::Chosen(_) => readable(rgb(colour).into(), background, 3.),
        }
    }
}

/// This colour, only as much lighter or darker as it needs to stand out from the
/// background. For text, `contrast` is 4.5.
pub fn readable(colour: Hsla, background: Hsla, contrast: f32) -> Hsla {
    let ground = luminance(background);
    let way = if ground > 0.18 { -0.01 } else { 0.01 };
    let mut lab = to_lab(number_of(colour));
    let mut found = colour;
    for _ in 0..100 {
        let own = luminance(found);
        if (own.max(ground) + 0.05) / (own.min(ground) + 0.05) >= contrast {
            break;
        }
        lab[0] = (lab[0] + way).clamp(0., 1.);
        found = rgb(from_lab(lab)).into();
    }
    found
}

fn pair_distance(one: [u32; 2], other: [u32; 2]) -> f32 {
    distance(one[0], other[0]).min(distance(one[1], other[1]))
}

fn distance(one: u32, other: u32) -> f32 {
    let (one, other) = (to_lab(one), to_lab(other));
    let squares = one.iter().zip(other).map(|(a, b)| (a - b).powi(2));
    squares.sum::<f32>().sqrt()
}

/// Red, green and blue as amounts of light.
fn amounts(colour: u32) -> [f32; 3] {
    let [_, red, green, blue] = colour.to_be_bytes();
    [red, green, blue].map(|part| match f32::from(part) / 255. {
        dark if dark <= 0.04045 => dark / 12.92,
        part => ((part + 0.055) / 1.055).powf(2.4),
    })
}

fn luminance(colour: Hsla) -> f32 {
    let [red, green, blue] = amounts(number_of(colour));
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// Björn Ottosson's published numbers for Oklab.
fn to_lab(colour: u32) -> [f32; 3] {
    let [red, green, blue] = amounts(colour);
    let l = (0.412_221_46 * red + 0.536_332_55 * green + 0.051_445_995 * blue).cbrt();
    let m = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
    let s = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_lab([lightness, a, b]: [f32; 3]) -> u32 {
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let amounts = [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ];
    let [red, green, blue] = amounts.map(|amount| {
        let part = match amount.clamp(0., 1.) {
            dark if dark <= 0.003_130_8 => dark * 12.92,
            light => 1.055 * light.powf(1. / 2.4) - 0.055,
        };
        (part * 255.).round() as u8
    });
    u32::from_be_bytes([0, red, green, blue])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_all_different() {
        for colour in [0x00_0000, 0xFF_FFFF, 0x25_7de0, 0xf2_a600, 0x12_3456] {
            assert_eq!(from_lab(to_lab(colour)), colour);
        }
        assert!(ALL.len() > 100);
        for (index, one) in ALL.iter().enumerate() {
            assert!(ALL[..index].iter().all(|other| one != other));
        }
        // The next ones are as different as they can be.
        for (index, one) in ALL[..20].iter().enumerate() {
            for other in &ALL[..index] {
                assert!(
                    pair_distance(*one, *other) > ALIKE,
                    "{one:06x?} {other:06x?}"
                );
            }
        }
    }

    #[test]
    fn a_new_colour_is_not_like_a_chosen_one() {
        assert_eq!(Paint::unlike(&[]), Paint::Own(0));
        assert_eq!(
            Paint::unlike(&[Paint::Own(0), Paint::Own(2)]),
            Paint::Own(1)
        );
        let almost_the_first = Paint::Chosen(0x27_7fe0);
        assert_eq!(Paint::unlike(&[almost_the_first]), Paint::Own(1));
    }

    #[test]
    fn chosen_colours_can_be_seen() {
        let (white, black) = (rgb(0xFF_FFFF).into(), rgb(0x14_1414).into());
        let contrast = |colour: Hsla, background: Hsla| {
            let (one, other) = (luminance(colour), luminance(background));
            (one.max(other) + 0.05) / (one.min(other) + 0.05)
        };
        for colour in [0xFF_FFFF, 0x00_0000, 0xFF_FF00, 0x00_0080] {
            let paint = Paint::Chosen(colour);
            assert!(contrast(paint.on(white, false), white) >= 3.);
            assert!(contrast(paint.on(black, true), black) >= 3.);
        }
        let own = rgb(0x00_0080).into();
        assert_eq!(readable(own, white, 4.5), own);
    }
}
