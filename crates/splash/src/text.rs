// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes on a start-up picture, with letters that can be read at any size.

use std::collections::{BTreeSet, HashMap};
use std::ops::RangeInclusive;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, Target};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::picture::{Format, Picture};

/// The font of the reports, which has its licence beside it.
const REGULAR: &[u8] = include_bytes!("../../report/fonts/IBMPlexSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../report/fonts/IBMPlexSans-SemiBold.ttf");
/// How high its capital letters are, if the font's size is 1.
const CAPITALS: f32 = 0.698;

/// Something to write on a picture, in one line.
///
/// [`Editor::write`](crate::Editor::write) shows it there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// Spaces at both ends don't count.
    pub words: String,
    /// How high capital letters are, in dots. One of [`Text::HEIGHTS`].
    pub height: u8,
    pub is_bold: bool,
    /// 0 is white, and [`Format::black`] is black.
    pub shade: u8,
    /// Whether the letters have an edge, one dot wide, that is white around dark
    /// ones and black around light ones. With it, they can be read on any picture.
    pub has_edge: bool,
}

impl Text {
    /// Smaller letters can't be read.
    pub const HEIGHTS: RangeInclusive<u8> = 6..=64;

    /// How wide the text is, and how high its capital letters are. Accents, the
    /// upper part of an l, the lower part of a g and the edge can be outside. From
    /// 31 dots on, round letters are one dot higher and lower than others, as in
    /// print.
    pub fn size(&self) -> (u32, u32) {
        let end = self.dots().iter().map(|(x, _)| x + 1).max();
        (end.unwrap_or(0) as u32, self.height().into())
    }

    /// Where the text has to start to be in the middle of the picture.
    pub fn middle(&self, format: Format) -> (i32, i32) {
        let (width, height) = self.size();
        let start = |all: u32, own: u32| (all as i32 - own as i32) / 2;
        (start(format.width, width), start(format.height, height))
    }

    /// The characters that can't be written. They are left out.
    pub fn missing(&self) -> Vec<char> {
        let font = font(self.is_bold);
        let mut missing: Vec<char> = (self.words.chars())
            .filter(|letter| !letter.is_whitespace() && glyph(&font, *letter).is_none())
            .collect();
        missing.sort_unstable();
        missing.dedup();
        missing
    }

    fn height(&self) -> u8 {
        let (least, most) = (*Self::HEIGHTS.start(), *Self::HEIGHTS.end());
        self.height.clamp(least, most)
    }

    /// The dots of all letters, counted from the upper left corner of the first
    /// one, if it is a capital.
    fn dots(&self) -> Vec<(i32, i32)> {
        let height = i32::from(self.height());
        let brush = Brush::new(self.is_bold, height);
        let mut letters = HashMap::new();
        let (mut dots, mut start) = (Vec::new(), 0);
        for letter in self.words.trim().chars() {
            if letter.is_whitespace() {
                start += (2 * height + 3) / 5;
                continue;
            }
            let letter = letters.entry(letter).or_insert_with(|| brush.draw(letter));
            if let Some(end) = letter.iter().map(|(x, _)| x + 1).max() {
                dots.extend(letter.iter().map(|(x, y)| (start + x, *y)));
                // The same space between all, so that they never touch.
                start += end + 1 + (height - 1) / 9;
            }
        }
        dots
    }

    /// Writes with the upper left corner of the first capital letter at a place,
    /// which can be outside the picture.
    pub(crate) fn draw(&self, picture: &mut Picture, x: i32, y: i32) {
        let dots = self.dots();
        let black = picture.format().black;
        let mut set = |(across, down): (i32, i32), shade| {
            picture.set_dot(x.saturating_add(across), y.saturating_add(down), shade);
        };
        if self.has_edge {
            let edge = if self.shade > black / 2 { 0 } else { black };
            for &(x, y) in &dots {
                let around = (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| (x, y)));
                around.for_each(|place| set(place, edge));
            }
        }
        dots.into_iter().for_each(|place| set(place, self.shade));
    }
}

fn font(is_bold: bool) -> FontRef<'static> {
    let font = if is_bold { BOLD } else { REGULAR };
    FontRef::new(font).expect("it is a sound font")
}

/// `None` if the font doesn't have it, or if it has to be put on top of the letter
/// before.
fn glyph(font: &FontRef, letter: char) -> Option<GlyphId> {
    let is_mark = ('\u{300}'..'\u{370}').contains(&letter);
    font.charmap().map(letter).filter(|_| !is_mark)
}

/// Draws letters of one font in one size.
struct Brush {
    font: FontRef<'static>,
    /// Moves the parts of letters to whole dots, so that all lines are equally
    /// wide and small letters stay clear.
    hints: HintingInstance,
    height: i32,
    /// Whether to make lines one dot wider.
    is_wider: bool,
}

impl Brush {
    /// For capital letters that are `height` dots high.
    fn new(is_bold: bool, height: i32) -> Brush {
        let font = font(is_bold);
        let options = HintingOptions {
            engine: Engine::Interpreter,
            target: Target::Mono,
        };
        let size = Size::new(height as f32 / CAPITALS);
        let outlines = font.outline_glyphs();
        let hints = HintingInstance::new(&outlines, size, LocationRef::default(), options);
        let mut brush = Brush {
            font,
            hints: hints.expect("the font has hints"),
            height,
            is_wider: false,
        };
        // In some small sizes, bold lines would have only as many dots as others.
        brush.is_wider = is_bold && brush.line() <= Brush::new(false, height).line();
        brush
    }

    /// How wide its lines are.
    fn line(&self) -> usize {
        let middle = self.height / 2;
        let dots = self.draw('l').into_iter();
        dots.filter(|(_, y)| *y == middle).count()
    }

    /// The dots of a letter, starting at its left end. None if it can't be drawn.
    fn draw(&self, letter: char) -> Vec<(i32, i32)> {
        let Some(glyph) = glyph(&self.font, letter) else {
            return Vec::new();
        };
        let mut outline = Outline::default();
        let outlines = self.font.outline_glyphs();
        let settings = DrawSettings::hinted(&self.hints, false);
        let drawn = (outlines.get(glyph)).map(|glyph| glyph.draw(settings, &mut outline));
        let dots = match drawn {
            Some(Ok(_)) => outline.dots(),
            _ => return Vec::new(),
        };
        let first = dots.iter().map(|(x, _)| *x).min().unwrap_or(0);
        // In the font, letters stand on 0 and go up.
        let place = |(x, y)| (x - first, self.height - 1 - y);
        let mut dots: BTreeSet<_> = dots.into_iter().map(place).collect();
        if self.is_wider {
            // Without closing the gap between two of them.
            let right = dots.iter().filter(|(x, y)| !dots.contains(&(x + 2, *y)));
            let right: Vec<_> = right.map(|(x, y)| (x + 1, *y)).collect();
            dots.extend(right);
        }
        dots.into_iter().collect()
    }
}

/// The outline of a letter, made of straight lines.
#[derive(Default)]
struct Outline {
    lines: Vec<[[f32; 2]; 2]>,
    start: [f32; 2],
    last: [f32; 2],
}

impl Outline {
    /// The dots inside, with no gaps where a line is narrower than a dot.
    fn dots(&self) -> BTreeSet<(i32, i32)> {
        let mut dots = BTreeSet::new();
        for axis in [0, 1] {
            let place = |across, along| match axis {
                0 => (along, across),
                _ => (across, along),
            };
            let ends = self.lines.iter().flatten().map(|end| end[1 - axis]);
            let first = ends.clone().fold(0., f32::min).floor() as i32;
            let last = ends.fold(0., f32::max).ceil() as i32;
            for row in first..last {
                for (start, end) in self.inside(axis, row as f32 + 0.5) {
                    // Only the tip of a corner, which can be next to the letter.
                    if end - start < 0.01 {
                        continue;
                    }
                    // From the first dot whose middle is inside to the last.
                    let first = (start - 0.5).ceil() as i32;
                    let last = (end - 0.5).ceil() as i32 - 1;
                    if first <= last {
                        // The columns only find the same ones again.
                        if axis == 0 {
                            dots.extend((first..=last).map(|along| place(row, along)));
                        }
                        continue;
                    }
                    // Narrower than a dot, so there can be a gap.
                    let is_there = |along| dots.contains(&place(row, along));
                    if !is_there(first) && !is_there(last) {
                        dots.insert(place(row, ((start + end) / 2.).floor() as i32));
                    }
                }
            }
        }
        dots
    }

    /// The parts of a row, or of a column for `axis` 1, that are inside.
    fn inside(&self, axis: usize, at: f32) -> Vec<(f32, f32)> {
        let mut edges = Vec::new();
        for [from, to] in &self.lines {
            let (one, other) = (from[1 - axis], to[1 - axis]);
            if (one <= at) != (other <= at) {
                let part = (at - one) / (other - one);
                let place = from[axis] + (to[axis] - from[axis]) * part;
                edges.push((place, if one <= at { 1 } else { -1 }));
            }
        }
        edges.sort_by(|one, other| one.0.total_cmp(&other.0));
        // Parts of a letter can cover one another, so it counts how many there are.
        let (mut inside, mut depth, mut start) = (Vec::new(), 0, 0.);
        for (place, step) in edges {
            if depth == 0 {
                start = place;
            }
            depth += step;
            if depth == 0 {
                inside.push((start, place));
            }
        }
        inside
    }

    fn curve(&mut self, place: impl Fn(f32) -> [f32; 2]) {
        const LINES: u8 = 8;
        for step in 1..=LINES {
            let [x, y] = place(f32::from(step) / f32::from(LINES));
            self.line_to(x, y);
        }
    }
}

impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = [x, y];
        self.last = [x, y];
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.lines.push([self.last, [x, y]]);
        self.last = [x, y];
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ends = [self.last, [x1, y1], [x, y]];
        self.curve(|part| {
            let rest = 1. - part;
            let parts = [rest * rest, 2. * rest * part, part * part];
            [0, 1].map(|axis| (0..3).map(|end| ends[end][axis] * parts[end]).sum())
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ends = [self.last, [x1, y1], [x2, y2], [x, y]];
        self.curve(|part| {
            let rest = 1. - part;
            let parts = [
                rest * rest * rest,
                3. * rest * rest * part,
                3. * rest * part * part,
                part * part * part,
            ];
            [0, 1].map(|axis| (0..4).map(|end| ends[end][axis] * parts[end]).sum())
        });
    }

    fn close(&mut self) {
        let [x, y] = self.start;
        self.line_to(x, y);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const GX12: Format = Format {
        width: 128,
        height: 64,
        black: 1,
    };

    fn text(words: &str, height: u8) -> Text {
        Text {
            words: words.to_owned(),
            height,
            is_bold: false,
            shade: 1,
            has_edge: false,
        }
    }

    /// What was written, without what is empty around it.
    fn drawn(text: &Text) -> Vec<String> {
        let dots = text.dots();
        let rows = dots.iter().map(|(_, y)| *y);
        let rows = rows.clone().min().unwrap()..=rows.max().unwrap();
        let row = |y| {
            let dot = |x| if dots.contains(&(x, y)) { '#' } else { '.' };
            (0..text.size().0 as i32).map(dot).collect()
        };
        rows.map(row).collect()
    }

    #[test]
    fn small_letters_are_clear() {
        let rows = drawn(&text("VK4 Peg", 7));
        let clear = [
            "#....#.#..##....##.....####.............",
            ".#..#..#.#.....#.#.....#...#...........#",
            ".#..#..#.#.....#.#.....#...#..###...###.",
            ".#..#..###....#..#.....####..#...#.#...#",
            "..##...#.#....#..#.....#.....#####..###.",
            "..##...#..#..######....#.....#...#..#...",
            "..##...#...#.....#.....#......###...####",
            "...................................#...#",
            "....................................####",
        ];
        assert_eq!(rows, clear);
    }

    #[test]
    fn a_place_is_the_corner_of_the_first_capital() {
        let own = text("Hg", 9);
        let mut picture = Picture::new(GX12);
        own.draw(&mut picture, 20, 30);
        let dots = (0..64).flat_map(|y| (0..128).map(move |x| (x, y)));
        let black: Vec<_> = dots
            .filter(|(x, y)| picture.dot(*x, *y) == Some(1))
            .collect();
        assert_eq!(black[0], (20, 30));
        let mut wanted = own.dots();
        wanted.sort_by_key(|(x, y)| (*y, *x));
        let wanted: Vec<_> = wanted.iter().map(|(x, y)| (x + 20, y + 30)).collect();
        assert_eq!(black, wanted);

        let (width, height) = own.size();
        assert_eq!(
            black.iter().map(|(x, _)| x).max(),
            Some(&(19 + width as i32))
        );
        let (x, y) = own.middle(GX12);
        assert!((2 * x + width as i32 - 128).abs() <= 1);
        assert!((2 * y + height as i32 - 64).abs() <= 1);
        // Too wide for the screen, so both ends are cut off.
        assert!(text(&"wide ".repeat(20), 20).middle(GX12).0 < 0);
    }

    #[test]
    fn an_edge_keeps_letters_clear() {
        for (shade, edge) in [(1, 0), (0, 1)] {
            let own = Text {
                shade,
                has_edge: true,
                ..text("i", 12)
            };
            // On a picture that has the shade of the letter.
            let mut picture = Picture::new(GX12);
            if shade == 1 {
                picture.invert();
            }
            own.draw(&mut picture, 50, 20);
            let dots = own.dots();
            for (x, y) in &dots {
                assert_eq!(picture.dot(50 + x, 20 + y), Some(shade));
                for (x, y) in [(x - 1, *y), (x + 1, *y), (*x, y - 1), (*x, y + 1)] {
                    let wanted = if dots.contains(&(x, y)) { shade } else { edge };
                    assert_eq!(picture.dot(50 + x, 20 + y), Some(wanted));
                }
            }
            assert_eq!(picture.dot(40, 20), Some(shade));
        }
    }

    #[test]
    fn strange_words_do_no_harm() {
        assert_eq!(text("", 20).size(), (0, 20));
        assert_eq!(text(" \t\n", 20).size(), (0, 20));
        assert_eq!(text("  a b ", 20).dots(), text("a b", 20).dots());
        assert_eq!(text("a b", 20).missing(), []);
        let own = text("A\u{1F600}B中\u{301}中", 20);
        assert_eq!(own.missing(), ['\u{301}', '中', '\u{1F600}']);
        assert_eq!(own.size(), text("AB", 20).size());
        let mut picture = Picture::new(GX12);
        for place in [i32::MIN, -5, 200, i32::MAX] {
            let own = Text {
                has_edge: true,
                ..text("Äg", 64)
            };
            own.draw(&mut picture, place, place);
        }
    }

    #[test]
    fn letters_have_the_height_that_was_chosen() {
        for height in Text::HEIGHTS {
            for is_bold in [false, true] {
                let brush = Brush::new(is_bold, height.into());
                let is_round = |letter| "0235689CGJOQSU".contains(letter);
                for letter in ('0'..='9').chain('A'..='Z') {
                    if letter == 'Q' || height > 30 && is_round(letter) {
                        continue;
                    }
                    let rows = brush.draw(letter).into_iter().map(|(_, y)| y);
                    assert_eq!(rows.clone().min(), Some(0), "{letter} {height} {is_bold}");
                    assert_eq!(rows.max(), Some(i32::from(height) - 1), "{letter} {height}");
                }
            }
        }
        assert_eq!(text("H", 0).size(), text("H", 6).size());
        assert_eq!(text("H", 255).size(), text("H", 64).size());
    }

    #[test]
    fn bold_letters_are_bolder() {
        for height in Text::HEIGHTS {
            let [usual, bold] = [false, true].map(|bold| Brush::new(bold, height.into()));
            assert!(bold.line() > usual.line(), "{height}");
            // The two dots above it stay apart.
            if height > 7 {
                let dots = bold.draw('Ä');
                let top = dots.iter().map(|(_, y)| *y).min().unwrap();
                let row: Vec<_> = dots.iter().filter(|(_, y)| *y == top).collect();
                let is_next = |two: &[&(i32, i32)]| two[1].0 == two[0].0 + 1;
                assert!(!row.windows(2).all(is_next), "{height}");
            }
        }
    }

    #[test]
    fn no_two_letters_look_the_same() {
        let letters = ('0'..='9').chain('A'..='Z').chain('a'..='z');
        for height in Text::HEIGHTS.filter(|height| *height < 16 || height % 16 == 0) {
            for is_bold in [false, true] {
                let brush = Brush::new(is_bold, height.into());
                let mut all = HashMap::new();
                for letter in letters.clone().chain("+-.,:/@#&!?ÄÖÜäöüßéñçøŁłЖя".chars())
                {
                    let dots = brush.draw(letter);
                    assert!(!dots.is_empty(), "{letter} {height}");
                    if let Some(other) = all.insert(dots, letter) {
                        panic!("{other} and {letter} with {height} dots, bold: {is_bold}");
                    }
                }
            }
        }
    }
}
