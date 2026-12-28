// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::io::Cursor;

use image::{GrayImage, ImageFormat, Luma};
use tx_workshop_model::RadioType;

/// What the start-up picture of a radio is like. It fills the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Format {
    pub width: u32,
    pub height: u32,
    /// The shade of black. White is 0, and greys are between them. This is 15,
    /// or 1 on radios that have no greys.
    pub black: u8,
}

impl Format {
    /// `None` for a radio with a colour screen, which doesn't have such a
    /// picture in its firmware.
    pub fn of(radio: &RadioType) -> Option<Format> {
        let black = match radio.screen {
            _ if radio.has_colour_screen => return None,
            (128, 64) => 1,
            (212, 64) => 15,
            _ => return None,
        };
        let (width, height) = radio.screen;
        Some(Format {
            width: width.into(),
            height: height.into(),
            black,
        })
    }

    pub fn has_greys(self) -> bool {
        self.black > 1
    }

    pub(crate) fn dots(self) -> usize {
        self.width as usize * self.height as usize
    }

    /// From 0 for black to 255 for white.
    fn light(self, shade: u8) -> u8 {
        let black = u16::from(self.black);
        (255 - (u16::from(shade) * 255 + black / 2) / black) as u8
    }
}

/// A start-up picture.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    format: Format,
    /// The shades, row by row from the top.
    dots: Vec<u8>,
}

impl Picture {
    /// A white one.
    pub fn new(format: Format) -> Picture {
        Picture {
            format,
            dots: vec![0; format.dots()],
        }
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// `None` outside the picture.
    pub fn dot(&self, x: i32, y: i32) -> Option<u8> {
        self.index(x, y).map(|index| self.dots[index])
    }

    /// Does nothing outside the picture.
    pub(crate) fn set_dot(&mut self, x: i32, y: i32, shade: u8) {
        if let Some(index) = self.index(x, y) {
            self.dots[index] = shade.min(self.format.black);
        }
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        (x < self.format.width && y < self.format.height)
            .then(|| y as usize * self.format.width as usize + x as usize)
    }

    /// Makes black white, and the other way round.
    pub fn invert(&mut self) {
        for dot in &mut self.dots {
            *dot = self.format.black - *dot;
        }
    }

    /// Moves everything. What leaves on one side comes in on the other, so that
    /// nothing is lost.
    pub fn shift(&mut self, right: i32, down: i32) {
        let row = self.format.width as usize;
        let down = down.rem_euclid(self.format.height as i32) as usize;
        self.dots.rotate_right(down * row);
        let right = right.rem_euclid(self.format.width as i32) as usize;
        for row in self.dots.chunks_exact_mut(row) {
            row.rotate_right(right);
        }
    }

    /// Red, green, blue and opacity for each dot, row by row from the top.
    pub fn to_rgba(&self) -> Vec<u8> {
        let lights = self.dots.iter().map(|dot| self.format.light(*dot));
        lights.flat_map(|l| [l, l, l, 255]).collect()
    }

    /// A PNG file, to keep the picture or to change it with another program.
    /// Its dots give the same picture again with [`from_rgba`](Self::from_rgba).
    pub fn to_png(&self) -> Vec<u8> {
        let picture = GrayImage::from_fn(self.format.width, self.format.height, |x, y| {
            Luma([self.format.light(self.dots[self.at(x, y)])])
        });
        let mut file = Cursor::new(Vec::new());
        (picture.write_to(&mut file, ImageFormat::Png))
            .expect("a small grey picture fits in a PNG file");
        file.into_inner()
    }

    fn at(&self, x: u32, y: u32) -> usize {
        y as usize * self.format.width as usize + x as usize
    }

    /// Takes a picture as it is, if it already is one for this radio: with the
    /// same size, and with no other shades. `None` if it has to be converted.
    pub fn from_rgba(format: Format, width: u32, height: u32, rgba: &[u8]) -> Option<Picture> {
        if (width, height) != (format.width, format.height) || rgba.len() != format.dots() * 4 {
            return None;
        }
        let shades: Vec<_> = (0..=format.black)
            .map(|shade| [format.light(shade); 3])
            .collect();
        let dots = rgba.as_chunks::<4>().0.iter();
        let dots = dots
            .map(|[red, green, blue, opacity]| {
                let shade = shades
                    .iter()
                    .position(|own| own == &[*red, *green, *blue])?;
                (*opacity == 255).then_some(shade as u8)
            })
            .collect::<Option<_>>()?;
        Some(Picture { format, dots })
    }
}

impl fmt::Debug for Picture {
    /// Draws it, so that a failed test shows what is wrong.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for row in self.dots.chunks(self.format.width as usize) {
            writeln!(f)?;
            for dot in row {
                match dot {
                    0 => write!(f, ".")?,
                    dot if *dot == self.format.black => write!(f, "#")?,
                    dot => write!(f, "{dot:x}")?,
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Draws a picture from rows of dots, where `#` is black.
    pub fn drawn(rows: &[&str]) -> Picture {
        let format = Format {
            width: rows[0].len() as u32,
            height: rows.len() as u32,
            black: 1,
        };
        let dots = rows.iter().flat_map(|row| row.bytes());
        let dots: Vec<_> = dots.map(|dot| u8::from(dot == b'#')).collect();
        assert_eq!(dots.len(), format.dots());
        Picture { format, dots }
    }

    #[test]
    fn follows_the_radio() {
        let format = |board| Format::of(RadioType::for_board(board).unwrap());
        let expected = |width, black| {
            Some(Format {
                width,
                height: 64,
                black,
            })
        };
        assert_eq!(format("gx12"), expected(128, 1));
        assert_eq!(format("x9d+2019"), expected(212, 15));
        assert_eq!(format("t15"), None);
        let count = |size| {
            let radios = RadioType::ALL.iter();
            let sizes = radios.filter_map(|radio| Format::of(radio));
            sizes.filter(|own| own.width == size).count()
        };
        assert_eq!((count(128), count(212)), (18, 2));
    }

    #[test]
    fn stays_the_same_in_a_file() {
        for (width, black) in [(128, 1), (212, 15)] {
            let mut picture = Picture::new(Format {
                width,
                height: 64,
                black,
            });
            for index in 0..picture.dots.len() {
                picture.dots[index] = (index % 23) as u8 % (black + 1);
            }
            let read = image::load_from_memory(&picture.to_png()).unwrap();
            assert_eq!(read.color(), image::ColorType::L8);
            let (width, height) = (read.width(), read.height());
            let rgba = read.into_rgba8();
            assert_eq!(rgba.as_raw(), &picture.to_rgba());
            let again = Picture::from_rgba(picture.format, width, height, &rgba);
            assert_eq!(again, Some(picture));
        }
    }

    #[test]
    fn takes_only_what_fits_as_it_is() {
        let picture = drawn(&["#.", ".#"]);
        let format = picture.format;
        let rgba = picture.to_rgba();
        let take = |width, height, rgba: &[u8]| Picture::from_rgba(format, width, height, rgba);
        assert_eq!(take(2, 2, &rgba), Some(picture));
        assert_eq!(take(4, 1, &rgba), None);
        assert_eq!(take(2, 2, &rgba[4..]), None);
        for (index, value) in [(0, 1), (5, 254), (3, 254)] {
            let mut rgba = rgba.clone();
            rgba[index] = value;
            assert_eq!(take(2, 2, &rgba), None, "{index}");
        }
    }

    #[test]
    fn inverts_and_moves() {
        let mut picture = drawn(&["##..", "#...", "...."]);
        picture.shift(-1, 1);
        assert_eq!(picture, drawn(&["....", "#..#", "...#"]));
        picture.shift(1, -1);
        picture.shift(8, -300);
        assert_eq!(picture, drawn(&["##..", "#...", "...."]));
        picture.invert();
        assert_eq!(picture, drawn(&["..##", ".###", "####"]));
    }

    #[test]
    fn has_nothing_outside() {
        let mut picture = drawn(&["##", "##"]);
        for (x, y) in [(-1, 0), (0, -1), (2, 0), (0, 2), (i32::MIN, i32::MAX)] {
            assert_eq!(picture.dot(x, y), None);
            picture.set_dot(x, y, 0);
        }
        assert_eq!(picture, drawn(&["##", "##"]));
        picture.set_dot(1, 0, 200);
        assert_eq!(picture.dot(1, 0), Some(1));
    }
}
