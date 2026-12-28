// SPDX-License-Identifier: GPL-3.0-or-later

//! Measures text and finds the shapes of its letters.

use std::collections::HashMap;
use std::sync::Arc;

use harfrust::{Direction, FontRef, ShapeOptions, ShaperData, UnicodeBuffer};
use krilla::text::{Font, GlyphId, KrillaGlyph};
use unicode_bidi::{Level, ParagraphBidiInfo};

const REGULAR: &[u8] = include_bytes!("../fonts/IBMPlexSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../fonts/IBMPlexSans-SemiBold.ttf");

/// From the top of a line to the line that letters stand on, and the height of a
/// line, for text of size 1. They are those of the fonts above.
pub const ASCENT: f32 = 1.025;
pub const LINE: f32 = 1.3;

/// Longer ones are names or versions rather than numbers.
const LONGEST_NUMBER: usize = 9;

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
}

type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

struct Face {
    bytes: Bytes,
    index: u32,
    shaper: ShaperData,
    font: Font,
    units: f32,
}

impl Face {
    fn new(bytes: Bytes, index: u32) -> Option<Face> {
        let font = Font::new(bytes.clone().into(), index)?;
        let shaper = ShaperData::new(&FontRef::from_index((*bytes).as_ref(), index).ok()?);
        Some(Face {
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
        run
    }
}

/// Whether it is an accent that goes on top of the letter before it.
fn is_accent(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}')
}

/// Whether a font has a letter, and as an outline and not only as a picture.
fn can_draw(bytes: &[u8], index: u32, letter: char) -> bool {
    struct Nothing;
    impl ttf_parser::OutlineBuilder for Nothing {
        fn move_to(&mut self, _: f32, _: f32) {}
        fn line_to(&mut self, _: f32, _: f32) {}
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
        fn close(&mut self) {}
    }
    let Ok(face) = ttf_parser::Face::parse(bytes, index) else {
        return false;
    };
    (face.glyph_index(letter)).is_some_and(|glyph| {
        letter.is_whitespace() || face.outline_glyph(glyph, &mut Nothing).is_some()
    })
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
    /// Which font to take, by its place in `faces`.
    found: HashMap<(Weight, char), usize>,
    widths: HashMap<(Weight, String), f32>,
}

impl Fonts {
    pub fn new(uses_computer: bool) -> Fonts {
        let own = [REGULAR, BOLD].map(|bytes| Face::new(Arc::new(bytes), 0));
        Fonts {
            faces: own.into_iter().flatten().collect(),
            computer: None,
            uses_computer,
            found: HashMap::new(),
            widths: HashMap::new(),
        }
    }

    pub fn font(&self, run: &Run) -> &Font {
        &self.faces[run.face].font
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
        faces.sort_by_key(|face| {
            let is_slanted = face.style != fontdb::Style::Normal;
            let is_wide = face.stretch != fontdb::Stretch::Normal;
            (is_slanted, is_wide, face.weight.0.abs_diff(400))
        });
        faces.into_iter().find_map(|face| {
            let read = |bytes: &[u8], index: u32| {
                let is_good = can_draw(bytes, index, letter)
                    && can_embed(bytes, index)
                    && !has_only_placeholders(bytes, index);
                is_good.then(|| Face::new(Arc::new(bytes.to_vec()), index))
            };
            fonts.with_face_data(face.id, read)??
        })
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
                if self.width(&longer, weight) <= width {
                    line = longer;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                let mut rest = word;
                while self.width(rest, weight) > width {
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

    /// Where to break a word that is too long, preferably after a sign such as
    /// the ones in the names of files.
    fn part_of_word(&mut self, word: &str, weight: Weight, width: f32) -> usize {
        let ends = word
            .char_indices()
            .map(|(at, letter)| at + letter.len_utf8());
        let mut fitting = 0;
        let mut after_sign = 0;
        for end in ends {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_the_signs_that_reports_use() {
        let fonts = Fonts::new(false);
        for face in &fonts.faces {
            for letter in "Aé ↑↓→Δ≥≤µ“”’–—×|·•°±äÄñßøčŻЖяΩ²~!<>#%&".chars()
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
