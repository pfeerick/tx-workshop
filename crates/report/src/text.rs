// SPDX-License-Identifier: GPL-3.0-or-later

//! Measures text and finds the shapes of its letters.

use std::collections::HashMap;
use std::sync::Arc;

use harfrust::{Direction, FontRef, ShapeOptions, ShaperData, UnicodeBuffer};
use krilla::text::{Font, Glyph as _, GlyphId, KrillaGlyph};
use unicode_bidi::{Level, ParagraphBidiInfo};

const REGULAR: &[u8] = include_bytes!("../fonts/IBMPlexSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../fonts/IBMPlexSans-SemiBold.ttf");

/// From the top of a line to the line that letters stand on, and the height of a
/// line, for text of size 1. They are those of the fonts above.
pub const ASCENT: f32 = 1.025;
pub const LINE: f32 = 1.3;

/// Longer ones are names or versions rather than numbers.
const LONGEST_NUMBER: usize = 9;
/// In letters. Even narrow ones don't fit on a line then, so that long texts
/// don't have to be measured again for each line.
const LONGEST_LINE: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Bold,
}

/// Text that is ready to draw.
#[derive(Clone, Debug)]
pub struct Shaped {
    /// Pieces that each have one font, from left to right.
    pub runs: Vec<Run>,
    /// For text of size 1.
    pub width: f32,
}

#[derive(Clone, Debug)]
pub struct Run {
    /// The place of the font in [`Fonts::font`].
    face: usize,
    pub text: String,
    /// In parts of the text's size.
    pub glyphs: Vec<KrillaGlyph>,
    pub width: f32,
    /// Whether the font has any of it in colours. The pages have it in the colour
    /// of the text around it.
    pub has_colours: bool,
}

/// A part of a letter's outline, which goes on from where the one before it ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move((f32, f32)),
    Line((f32, f32)),
    /// By way of one or two other points.
    Quad((f32, f32), (f32, f32)),
    Cubic((f32, f32), (f32, f32), (f32, f32)),
    Close,
}

type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

struct Face {
    /// `None` for the app's own.
    id: Option<fontdb::ID>,
    bytes: Bytes,
    index: u32,
    shaper: ShaperData,
    font: Font,
    units: f32,
}

impl Face {
    fn new(id: Option<fontdb::ID>, bytes: Bytes, index: u32) -> Option<Face> {
        let font = Font::new(bytes.clone().into(), index)?;
        let shaper = ShaperData::new(&FontRef::from_index((*bytes).as_ref(), index).ok()?);
        Some(Face {
            id,
            units: font.units_per_em(),
            bytes,
            index,
            shaper,
            font,
        })
    }

    fn data(&self) -> &[u8] {
        (*self.bytes).as_ref()
    }

    fn has(&self, letter: char) -> bool {
        can_draw(self.data(), self.index, letter)
    }

    fn shape(&self, face: usize, text: &str, direction: Direction) -> Run {
        let mut run = Run {
            face,
            text: text.to_owned(),
            glyphs: Vec::new(),
            width: 0.,
            has_colours: false,
        };
        // It could be read before.
        let Ok(font) = FontRef::from_index(self.data(), self.index) else {
            return run;
        };
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.set_direction(direction);
        // The script.
        buffer.guess_segment_properties();
        let shaper = self.shaper.shaper(&font).build();
        let shaped = shaper.shape(buffer, ShapeOptions::default());
        let infos = shaped.glyph_infos();
        // Each glyph stands for the text up to the next one, in the order of
        // the text, which can be from right to left.
        let mut starts: Vec<_> = infos.iter().map(|info| info.cluster as usize).collect();
        starts.push(text.len());
        starts.sort_unstable();
        starts.dedup();
        for (info, place) in infos.iter().zip(shaped.glyph_positions()) {
            let start = info.cluster as usize;
            let next = starts.partition_point(|other| *other <= start);
            let end = starts.get(next).copied().unwrap_or(text.len());
            let part = |units: i32| units as f32 / self.units;
            run.width += part(place.x_advance);
            run.glyphs.push(KrillaGlyph::new(
                GlyphId::new(info.glyph_id),
                part(place.x_advance),
                part(place.x_offset),
                part(place.y_offset),
                part(place.y_advance),
                start..end,
                None,
            ));
        }
        // The app's own fonts have none.
        run.has_colours = self.id.is_some()
            && ttf_parser::Face::parse(self.data(), self.index).is_ok_and(|face| {
                let ids = infos
                    .iter()
                    .filter_map(|info| info.glyph_id.try_into().ok());
                ids.map(ttf_parser::GlyphId)
                    .any(|glyph| has_colours(&face, glyph))
            });
        run
    }
}

struct Outline {
    start: (f32, f32),
    unit: f32,
    steps: Vec<Step>,
}

impl Outline {
    /// A font's heights go up.
    fn place(&self, x: f32, y: f32) -> (f32, f32) {
        (self.start.0 + x * self.unit, self.start.1 - y * self.unit)
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.steps.push(Step::Move(self.place(x, y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.steps.push(Step::Line(self.place(x, y)));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let step = Step::Quad(self.place(x1, y1), self.place(x, y));
        self.steps.push(step);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let step = Step::Cubic(self.place(x1, y1), self.place(x2, y2), self.place(x, y));
        self.steps.push(step);
    }

    fn close(&mut self) {
        self.steps.push(Step::Close);
    }
}

/// Whether it is an accent that goes on top of the letter before it.
fn is_accent(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}')
}

/// Adds up twice the area within each closed line of an outline, with straight
/// lines between its points.
#[derive(Default)]
struct Area {
    start: (f32, f32),
    last: (f32, f32),
    own: f32,
    all: f32,
}

impl ttf_parser::OutlineBuilder for Area {
    fn move_to(&mut self, x: f32, y: f32) {
        (self.start, self.last, self.own) = ((x, y), (x, y), 0.);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.own += self.last.0 * y - x * self.last.1;
        self.last = (x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.line_to(x1, y1);
        self.line_to(x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.line_to(x1, y1);
        self.quad_to(x2, y2, x, y);
    }

    fn close(&mut self) {
        self.line_to(self.start.0, self.start.1);
        self.all += self.own.abs();
    }
}

/// Whether a font has a letter, and as an outline and not only as a picture. The
/// emoji of a Mac have an outline too, but it is a line with nothing in it.
fn can_draw(bytes: &[u8], index: u32, letter: char) -> bool {
    let Ok(face) = ttf_parser::Face::parse(bytes, index) else {
        return false;
    };
    (face.glyph_index(letter)).is_some_and(|glyph| {
        let mut area = Area::default();
        letter.is_whitespace() || (face.outline_glyph(glyph, &mut area).is_some() && area.all > 0.)
    })
}

/// Whether a letter has layers of colours or a picture besides its outline.
fn has_colours(face: &ttf_parser::Face, glyph: ttf_parser::GlyphId) -> bool {
    face.is_color_glyph(glyph)
        || face.glyph_svg_image(glyph).is_some()
        || face.glyph_raster_image(glyph, u16::MAX).is_some()
}

/// The same for a letter that a font has.
fn has_letter_in_colours(bytes: &[u8], index: u32, letter: char) -> bool {
    ttf_parser::Face::parse(bytes, index)
        .is_ok_and(|face| (face.glyph_index(letter)).is_some_and(|glyph| has_colours(&face, glyph)))
}

/// Whether a font allows a document to have the part of it that it uses.
fn can_embed(bytes: &[u8], index: u32) -> bool {
    use ttf_parser::Permissions;
    ttf_parser::Face::parse(bytes, index).is_ok_and(|face| {
        !matches!(face.permissions(), Some(Permissions::Restricted))
            && face.is_subsetting_allowed()
            && face.is_outline_embedding_allowed()
    })
}

/// Whether a font only has placeholders, as one on every Mac does. It has them
/// even for numbers that stand for no letter.
fn has_only_placeholders(bytes: &[u8], index: u32) -> bool {
    let face = ttf_parser::Face::parse(bytes, index);
    face.is_ok_and(|face| face.glyph_index('\u{378}').is_some())
}

/// Whether it is a number, with its sign and unit, which has to stay on one line.
pub fn is_number(word: &str) -> bool {
    let sign = word.trim_start_matches(['-', '+', '−']);
    sign.starts_with(|letter: char| letter.is_ascii_digit())
        && word.chars().count() <= LONGEST_NUMBER
}

/// The app's own fonts, and those of the computer for letters that they lack.
pub struct Fonts {
    faces: Vec<Face>,
    /// `None` until a letter needs it.
    computer: Option<fontdb::Database>,
    uses_computer: bool,
    /// Those of the computer's that can't be used.
    left_out: Vec<fontdb::ID>,
    /// Which font to take, by its place in `faces`.
    found: HashMap<(Weight, char), usize>,
    widths: HashMap<(Weight, String), f32>,
}

impl Fonts {
    pub fn new(uses_computer: bool) -> Fonts {
        let own = [REGULAR, BOLD].map(|bytes| Face::new(None, Arc::new(bytes), 0));
        Fonts {
            faces: own.into_iter().flatten().collect(),
            computer: None,
            uses_computer,
            left_out: Vec::new(),
            found: HashMap::new(),
            widths: HashMap::new(),
        }
    }

    /// Whether something needs a font of the computer.
    pub fn use_others(&self) -> bool {
        self.faces.iter().any(|face| face.id.is_some())
    }

    /// Doesn't use a font of the computer any more. What was shaped before has to
    /// be shaped again. `false` if it is none of them.
    pub fn leave_out(&mut self, font: &Font) -> bool {
        let face = self.faces.iter().find(|face| face.font == *font);
        let Some(id) = face.and_then(|face| face.id) else {
            return false;
        };
        self.left_out.push(id);
        self.faces.retain(|face| face.id.is_none());
        self.found.clear();
        self.widths.clear();
        true
    }

    pub fn font(&self, run: &Run) -> &Font {
        &self.faces[run.face].font
    }

    /// The shapes of a run's letters on a page, if the run starts at `start`.
    pub fn outlines(&self, run: &Run, size: f32, start: (f32, f32)) -> Vec<Vec<Step>> {
        let face = &self.faces[run.face];
        let Ok(face) = ttf_parser::Face::parse(face.data(), face.index) else {
            return Vec::new();
        };
        let unit = size / f32::from(face.units_per_em());
        let (mut across, y) = start;
        let glyphs = run.glyphs.iter().map(|glyph| {
            let mut outline = Outline {
                start: (across + glyph.x_offset(size), y - glyph.y_offset(size)),
                unit,
                steps: Vec::new(),
            };
            across += glyph.x_advance(size);
            if let Ok(id) = u16::try_from(glyph.glyph_id().to_u32()) {
                face.outline_glyph(ttf_parser::GlyphId(id), &mut outline);
            }
            outline.steps
        });
        glyphs.collect()
    }

    /// The first font that has this letter, starting with the one for `weight`.
    /// If there is none, that one shows a box.
    fn face_for(&mut self, letter: char, weight: Weight) -> usize {
        if let Some(face) = self.found.get(&(weight, letter)) {
            return *face;
        }
        let own = weight as usize;
        // The app's two fonts have the same letters.
        let others = 2..self.faces.len();
        let known = std::iter::once(own).chain(others);
        let known = known.into_iter().find(|face| self.faces[*face].has(letter));
        let face = known.or_else(|| {
            let face = self.face_of_computer(letter)?;
            self.faces.push(face);
            Some(self.faces.len() - 1)
        });
        let face = face.unwrap_or(own);
        self.found.insert((weight, letter), face);
        face
    }

    fn face_of_computer(&mut self, letter: char) -> Option<Face> {
        if !self.uses_computer {
            return None;
        }
        let fonts = self.computer.get_or_insert_with(|| {
            let mut fonts = fontdb::Database::new();
            fonts.load_system_fonts();
            fonts
        });
        // Plain ones first.
        let mut faces: Vec<_> = fonts.faces().collect();
        faces.retain(|face| !self.left_out.contains(&face.id));
        faces.sort_by_key(|face| {
            let is_slanted = face.style != fontdb::Style::Normal;
            let is_wide = face.stretch != fontdb::Stretch::Normal;
            (is_slanted, is_wide, face.weight.0.abs_diff(400))
        });
        let mut in_colours = None;
        let plain = faces.into_iter().find_map(|face| {
            let read = |bytes: &[u8], index: u32| {
                let is_good = can_draw(bytes, index, letter)
                    && can_embed(bytes, index)
                    && !has_only_placeholders(bytes, index);
                let is_plain = !has_letter_in_colours(bytes, index, letter);
                if !is_good || !(is_plain || in_colours.is_none()) {
                    return None;
                }
                let own = Face::new(Some(face.id), Arc::new(bytes.to_vec()), index);
                match is_plain {
                    true => own,
                    // For when there is no other.
                    false => {
                        in_colours = own;
                        None
                    }
                }
            };
            fonts.with_face_data(face.id, read)?
        });
        plain.or(in_colours)
    }

    /// Text for one line. Names can have parts that go from right to left.
    pub fn shape(&mut self, text: &str, weight: Weight) -> Shaped {
        let clean = |letter: char| if letter.is_control() { ' ' } else { letter };
        let text: String = text.chars().map(clean).collect();
        if text.is_empty() {
            return Shaped {
                runs: Vec::new(),
                width: 0.,
            };
        }
        let info = ParagraphBidiInfo::new(&text, Some(Level::ltr()));
        let (levels, parts) = info.visual_runs(0..text.len());
        let mut runs = Vec::new();
        for part in parts {
            let is_from_right = levels[part.start].is_rtl();
            let direction = match is_from_right {
                true => Direction::RightToLeft,
                false => Direction::LeftToRight,
            };
            let mut pieces = self.pieces(&text[part], weight);
            if is_from_right {
                pieces.reverse();
            }
            let pieces = pieces.into_iter();
            runs.extend(pieces.map(|(face, text)| self.faces[face].shape(face, &text, direction)));
        }
        Shaped {
            width: runs.iter().map(|run| run.width).sum(),
            runs,
        }
    }

    /// Divides text into parts that each have one font.
    fn pieces(&mut self, text: &str, weight: Weight) -> Vec<(usize, String)> {
        let mut pieces: Vec<(usize, String)> = Vec::new();
        for letter in text.chars() {
            // Spaces and accents go with what is before them.
            let stays = letter.is_whitespace() || is_accent(letter);
            if let Some((face, piece)) = pieces.last_mut()
                && stays
                && self.faces[*face].has(letter)
            {
                piece.push(letter);
                continue;
            }
            let face = self.face_for(letter, weight);
            match pieces.last_mut() {
                Some((last, piece)) if *last == face => piece.push(letter),
                _ => pieces.push((face, letter.into())),
            }
        }
        pieces
    }

    /// The width of text of size 1.
    pub fn width(&mut self, text: &str, weight: Weight) -> f32 {
        // Most texts are there many times.
        let key = (weight, text.to_owned());
        if let Some(width) = self.widths.get(&key) {
            return *width;
        }
        let width = self.shape(text, weight).width;
        self.widths.insert(key, width);
        width
    }

    /// The width of the longest word.
    pub fn longest_word(&mut self, text: &str, weight: Weight) -> f32 {
        let words = text.split_whitespace();
        words.fold(0., |longest, word| self.width(word, weight).max(longest))
    }

    /// Lines that are at most `width` wide, for text of size 1. There is always
    /// at least one.
    pub fn wrap(&mut self, text: &str, weight: Weight, width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut line = String::new();
            for word in paragraph.split_whitespace() {
                let longer = match line.is_empty() {
                    true => word.to_owned(),
                    false => format!("{line} {word}"),
                };
                if self.fits(&longer, weight, width) {
                    line = longer;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                let mut rest = word;
                while !self.fits(rest, weight, width) {
                    let end = self.part_of_word(rest, weight, width);
                    if end == rest.len() {
                        break;
                    }
                    lines.push(rest[..end].to_owned());
                    rest = &rest[end..];
                }
                rest.clone_into(&mut line);
            }
            lines.push(line);
        }
        lines
    }

    fn fits(&mut self, line: &str, weight: Weight, width: f32) -> bool {
        line.chars().nth(LONGEST_LINE).is_none() && self.width(line, weight) <= width
    }

    /// Where to break a word that is too long, preferably after a sign such as
    /// the ones in the names of files.
    fn part_of_word(&mut self, word: &str, weight: Weight, width: f32) -> usize {
        let ends = word
            .char_indices()
            .map(|(at, letter)| at + letter.len_utf8());
        let mut fitting = 0;
        let mut after_sign = 0;
        for end in ends.take(LONGEST_LINE) {
            // Something has to go on each line.
            if fitting > 0 && self.width(&word[..end], weight) > width {
                break;
            }
            fitting = end;
            // The minus of a control that is turned around stays with it.
            let signs = ['/', '\\', '_', '-', ',', '.', ';', ':'];
            if end > 1 && word[..end].ends_with(signs) {
                after_sign = end;
            }
        }
        match after_sign > 0 && !is_number(word) {
            true => after_sign,
            false => fitting,
        }
    }
}

/// Fonts for the tests, instead of what the computer happens to have.
#[cfg(test)]
pub mod made_up {
    use std::collections::BTreeMap;

    use super::{Fonts, REGULAR};

    /// The only letter in them, which the app's own fonts lack.
    pub const LETTER: char = '\u{5D0}';

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Kind {
        Plain,
        /// Can be read and drawn, but not put in a PDF.
        Damaged,
        /// Has the letter in red too.
        Coloured,
    }

    /// The app's font with other tables.
    fn font(kind: Kind) -> Vec<u8> {
        let number = |at: usize| {
            let bytes = REGULAR[at..at + 4].try_into();
            u32::from_be_bytes(bytes.expect("four bytes")) as usize
        };
        let count = usize::from(REGULAR[5]);
        let tables = (0..count).map(|place| {
            let entry = 12 + place * 16;
            let start = number(entry + 8);
            let bytes = REGULAR[start..start + number(entry + 12)].to_vec();
            (REGULAR[entry..entry + 4].to_vec(), bytes)
        });
        let mut tables: BTreeMap<Vec<u8>, Vec<u8>> = tables.collect();
        let glyph = ttf_parser::Face::parse(REGULAR, 0)
            .ok()
            .and_then(|face| face.glyph_index('A'))
            .expect("a glyph")
            .0
            .to_be_bytes();
        let letter = (LETTER as u32).to_be_bytes();
        let letters = [
            &[0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12][..],
            &[0, 12, 0, 0, 0, 0, 0, 28, 0, 0, 0, 0, 0, 0, 0, 1],
            &letter,
            &letter,
            &[0, 0],
            &glyph,
        ];
        tables.insert(b"cmap".to_vec(), letters.concat());
        for joined in [b"GSUB", b"GPOS", b"GDEF"] {
            tables.remove(&joined[..]);
        }
        match kind {
            Kind::Plain => {}
            Kind::Damaged => {
                let widths = tables.get_mut(&b"hmtx"[..]).expect("widths");
                widths.truncate(4);
            }
            Kind::Coloured => {
                let layers = [
                    &[0, 0, 0, 1, 0, 0, 0, 14, 0, 0, 0, 20, 0, 1][..],
                    &glyph,
                    &[0, 0, 0, 1],
                    &glyph,
                    &[0, 0],
                ];
                tables.insert(b"COLR".to_vec(), layers.concat());
                let red = [0, 0, 0, 1, 0, 1, 0, 1, 0, 0, 0, 14, 0, 0, 0, 0, 0xFF, 0xFF];
                tables.insert(b"CPAL".to_vec(), red.to_vec());
            }
        }
        let mut file = REGULAR[..4].to_vec();
        file.extend((tables.len() as u16).to_be_bytes());
        file.extend([0; 6]);
        let mut start = 12 + tables.len() * 16;
        for (name, bytes) in &tables {
            file.extend(name);
            file.extend([0; 4]);
            for number in [start, bytes.len()] {
                file.extend((number as u32).to_be_bytes());
            }
            start += bytes.len().next_multiple_of(4);
        }
        for bytes in tables.values() {
            file.extend(bytes);
            file.resize(file.len().next_multiple_of(4), 0);
        }
        file
    }

    /// As on a computer that has only these.
    pub fn fonts(kinds: &[Kind]) -> Fonts {
        let mut computer = fontdb::Database::new();
        for kind in kinds {
            computer.load_font_data(font(*kind));
        }
        assert_eq!(computer.len(), kinds.len());
        Fonts {
            computer: Some(computer),
            ..Fonts::new(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_letter_in_colours_only_if_there_is_no_other() {
        use made_up::{Kind, LETTER};
        let has_colours = |kinds: &[Kind]| {
            let shaped = made_up::fonts(kinds).shape(&LETTER.to_string(), Weight::Regular);
            assert_eq!(shaped.runs[0].face, 2);
            shaped.runs[0].has_colours
        };
        assert!(has_colours(&[Kind::Coloured]));
        assert!(!has_colours(&[Kind::Coloured, Kind::Plain]));
        assert!(!has_colours(&[Kind::Plain, Kind::Coloured]));
    }

    #[test]
    fn a_line_with_nothing_in_it_is_no_letter() {
        use ttf_parser::OutlineBuilder as _;
        let area = |points: &[(f32, f32)]| {
            let mut area = Area::default();
            area.move_to(0., 0.);
            for (x, y) in points {
                area.line_to(*x, *y);
            }
            area.close();
            area.all
        };
        assert_eq!(area(&[(800., 800.)]), 0.);
        assert_eq!(area(&[(0., 10.), (10., 0.)]), 100.);
    }

    #[test]
    fn has_the_signs_that_reports_use() {
        let fonts = Fonts::new(false);
        for face in &fonts.faces {
            for letter in "Aé ↑↓→Δ≥≤µ“”’…–—×|·•°±äÄñßøčŻЖяΩ²~!<>#%&".chars()
            {
                assert!(face.has(letter), "{letter}");
            }
        }
    }

    #[test]
    fn breaks_lines_at_spaces_and_in_long_words() {
        let mut fonts = Fonts::new(false);
        let wide = fonts.width("Elevator to flaps", Weight::Regular);
        assert!(wide < fonts.width("Elevator to flaps", Weight::Bold));
        let lines = fonts.wrap("Elevator to flaps mix", Weight::Regular, wide + 0.01);
        assert_eq!(lines, ["Elevator to flaps", "mix"]);
        assert_eq!(fonts.wrap("", Weight::Regular, wide), [""]);
        assert_eq!(
            fonts.wrap("one\ntwo", Weight::Regular, wide),
            ["one", "two"]
        );

        let path = "/SOUNDS/en/elevator_to_flaps.wav";
        let lines = fonts.wrap(path, Weight::Regular, wide);
        assert!(lines.len() > 1);
        assert_eq!(lines.concat(), path);
        assert!(lines[0].ends_with(['/', '_']), "{lines:?}");
        // A minus alone at the end of a line gets lost.
        let width = fonts.width("-796", Weight::Regular) + 0.01;
        let lines = fonts.wrap("-796%", Weight::Regular, width);
        assert_eq!(lines, ["-796", "%"]);
        let lines = fonts.wrap("-Rudder", Weight::Regular, width);
        assert!(lines[0].starts_with("-R"), "{lines:?}");
        // Even if not one letter fits.
        assert_eq!(fonts.wrap("AB", Weight::Regular, 0.1), ["A", "B"]);
    }

    #[test]
    fn orders_text_from_right_to_left() {
        let mut fonts = Fonts::new(false);
        // The app's fonts have no Hebrew, but the order is the same.
        let shaped = fonts.shape("A \u{5D0}\u{5D1} \u{5D2} B", Weight::Regular);
        let texts: Vec<_> = shaped.runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(texts, ["A ", "\u{5D0}\u{5D1} \u{5D2}", " B"]);
        let first = shaped.runs[1].glyphs[0].text_range.clone();
        assert_eq!(&shaped.runs[1].text[first], "\u{5D2}");
    }

    #[test]
    fn glyphs_stand_for_their_part_of_the_text() {
        let mut fonts = Fonts::new(false);
        let shaped = fonts.shape("Größe 1\t2", Weight::Regular);
        let [run] = shaped.runs.as_slice() else {
            panic!("{shaped:?}");
        };
        assert_eq!(run.text, "Größe 1 2");
        assert!(fonts.shape("", Weight::Regular).runs.is_empty());
        let mut parts = run
            .glyphs
            .iter()
            .map(|glyph| &run.text[glyph.text_range.clone()]);
        assert_eq!(parts.next(), Some("G"));
        assert_eq!(parts.collect::<String>(), "röße 1 2");
    }
}
