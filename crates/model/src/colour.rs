// SPDX-License-Identifier: GPL-3.0-or-later

//! The colours of widgets, and the themes that they can follow.

use std::fmt;

use crate::text::{Line, Node, as_radio_reads, find};

/// A colour as a widget has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    /// One of the radio's own. The first ones follow the theme.
    Own(u8),
    /// `0xRRGGBB`. The radio keeps only the highest bits of each part.
    Mixed(u32),
}

/// How many colours follow the theme. The radio doesn't offer the last one,
/// which only scripts can change.
const THEME_COLOURS: usize = 14;

/// What a theme's file calls its colours, what this library calls them, and
/// what they are in the built-in theme.
const THEME: [(&str, &str, u32); THEME_COLOURS] = [
    ("PRIMARY1", "Primary 1", 0x000000),
    ("PRIMARY2", "Primary 2", 0xFFFFFF),
    ("PRIMARY3", "Primary 3", 0x0C3F66),
    ("SECONDARY1", "Secondary 1", 0x125E99),
    ("SECONDARY2", "Secondary 2", 0xB6E0F2),
    ("SECONDARY3", "Secondary 3", 0xE4EEF2),
    ("FOCUS", "Focus", 0x14A1E5),
    ("EDIT", "Edit", 0x009909),
    ("ACTIVE", "Active", 0xFFDE00),
    ("WARNING", "Warning", 0xE00000),
    ("DISABLED", "Disabled", 0x8C8C8C),
    ("QM_BG", "Quick menu background", 0x000000),
    ("QM_FG", "Quick menu text", 0xFFFFFF),
    ("", "Set by scripts", 0xAA5500),
];

/// The colours after those, which are the same in every theme. Scripts use the
/// first name.
const FIXED: [(&str, &str, u32); 20] = [
    ("BLACK", "Black", 0x000000),
    ("WHITE", "White", 0xFFFFFF),
    ("LIGHTWHITE", "Off-white", 0xEAEAEA),
    ("LIGHTGREY", "Light grey", 0xC0C0C0),
    ("GREY", "Dark grey", 0x404040),
    ("DARKGREY", "Grey", 0x606060),
    ("RED", "Red", 0xFF0000),
    ("DARKRED", "Dark red", 0xA00000),
    ("LIGHTRED", "Light red", 0xFF9999),
    ("GREEN", "Green", 0x00FF00),
    ("DARKGREEN", "Dark green", 0x00A000),
    ("BRIGHTGREEN", "Bright green", 0x00B43C),
    ("BLUE", "Blue", 0x0000FF),
    ("DARKBLUE", "Dark blue", 0x0000A0),
    ("CYAN", "Cyan", 0x00FFFF),
    ("YELLOW", "Yellow", 0xFFFF00),
    ("LIGHTBROWN", "Light brown", 0x9C6D20),
    ("DARKBROWN", "Dark brown", 0x6A4810),
    ("ORANGE", "Orange", 0xE5641E),
    ("MAGENTA", "Magenta", 0xC000C0),
];

impl Colour {
    /// The theme's colour behind the main screens, if there is no picture. It is
    /// called Secondary 3.
    pub const BACKGROUND: Colour = Colour::Own(5);

    /// The theme's colours that the radio offers.
    pub fn theme_choices() -> impl Iterator<Item = Colour> {
        (0..THEME_COLOURS as u8 - 1).map(Colour::Own)
    }

    /// The colours that the radio offers beside those, which don't change with
    /// the theme.
    pub fn fixed_choices() -> impl Iterator<Item = Colour> {
        (THEME_COLOURS as u8..).take(FIXED.len()).map(Colour::Own)
    }

    pub(crate) fn parse(text: &str) -> Option<Colour> {
        if let Some(number) = text.strip_prefix("COLIDX") {
            return number.parse().ok().map(Colour::Own);
        }
        mixed(text).map(Colour::Mixed)
    }

    /// The colour that a script calls by this name.
    pub(crate) fn in_script(name: &str) -> Option<Colour> {
        let place = |names: &[(&str, &str, u32)], name: &str| {
            let place = names
                .iter()
                .position(|(own, ..)| *own == name && !name.is_empty())?;
            u8::try_from(place).ok()
        };
        match name.strip_prefix("COLOR_THEME_") {
            // Scripts have no names for the quick menu's.
            Some(name) if name.starts_with("QM_") => None,
            Some(name) => place(&THEME, name).map(Colour::Own),
            None => place(&FIXED, name).map(|n| Colour::Own(n + THEME_COLOURS as u8)),
        }
    }

    /// The colour that the radio makes of this one when it saves it.
    pub fn rounded(self) -> Colour {
        match self {
            Colour::Own(_) => self,
            Colour::Mixed(colour) => Colour::Mixed(colour & 0xF8_FC_F8),
        }
    }

    /// What it looks like, as `0xRRGGBB`.
    pub fn in_theme(self, theme: &ThemeColours) -> u32 {
        match self {
            Colour::Mixed(colour) => colour & 0xFF_FF_FF,
            Colour::Own(number) => {
                let number = usize::from(number);
                let fixed = || Some(FIXED.get(number.checked_sub(THEME_COLOURS)?)?.2);
                let colour = theme.0.get(number).copied().or_else(fixed);
                // The radio shows any other as white.
                colour.unwrap_or(0xFF_FF_FF)
            }
        }
    }

    /// Whether it changes with the theme.
    pub fn follows_theme(self) -> bool {
        matches!(self, Colour::Own(number) if usize::from(number) < THEME_COLOURS)
    }

    pub fn label(self) -> String {
        let names = THEME.iter().chain(&FIXED);
        match self {
            Colour::Mixed(colour) => format!("#{:06X}", colour & 0xFF_FF_FF),
            Colour::Own(number) => match names.map(|(_, name, _)| *name).nth(number.into()) {
                Some(name) => name.to_owned(),
                None => format!("Colour {number}"),
            },
        }
    }
}

/// Writes the colour as it is in a file.
impl fmt::Display for Colour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.rounded() {
            Colour::Own(number) => write!(f, "COLIDX{number}"),
            Colour::Mixed(colour) => write!(f, "0x{:06X}", colour & 0xFF_FF_FF),
        }
    }
}

/// Reads `0xRRGGBB`.
fn mixed(text: &str) -> Option<u32> {
    let digits = text.strip_prefix("0x").or(text.strip_prefix("0X"))?;
    let is_good = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    is_good.then(|| u32::from_str_radix(digits, 16).ok())?
}

/// The colours of a theme, for a preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeColours([u32; THEME_COLOURS]);

/// Those of the theme that is built into the radio.
impl Default for ThemeColours {
    fn default() -> Self {
        ThemeColours(THEME.map(|(.., colour)| colour))
    }
}

impl ThemeColours {
    /// Takes them from a theme's file, as the radio does. Colours that the file
    /// doesn't have are those of the built-in theme.
    pub(crate) fn read(lines: &[Line], nodes: &[Node]) -> ThemeColours {
        let mut colours = ThemeColours::default();
        let Some(own) = find(nodes, "colors") else {
            return colours;
        };
        for ((name, ..), colour) in THEME.iter().zip(&mut colours.0) {
            let node = own.child(name).filter(|_| !name.is_empty());
            let value = node.and_then(|node| Some((node.line, node.value.as_ref()?.start)));
            if let Some((line, start)) = value {
                let text = as_radio_reads(&lines[line].text[start..]);
                // The radio takes black for anything that it can't read.
                *colour = text.and_then(|text| in_theme_file(&text)).unwrap_or(0);
            }
        }
        colours
    }
}

/// Reads `0xA0A0A0` or `RGB(160,160,160)` as the radio does. Only the first form
/// can have a comment behind it.
fn in_theme_file(text: &[u8]) -> Option<u32> {
    if let Some(digits) = text.strip_prefix(b"0x").or(text.strip_prefix(b"0X")) {
        let digits = digits.iter().map_while(|b| char::from(*b).to_digit(16));
        // If there are more than six, the last ones count.
        return Some(digits.fold(0_u32, |colour, digit| (colour << 4) | digit) & 0xFF_FF_FF);
    }
    let parts = text.strip_prefix(b"RGB(")?.strip_suffix(b")")?;
    let parts: Option<Vec<u8>> = parts.split(|b| *b == b',').map(part).collect();
    let [red, green, blue] = parts?[..] else {
        return None;
    };
    Some(u32::from_be_bytes([0, red, green, blue]))
}

/// Reads one of the three numbers in brackets. Like in many programming
/// languages, `0x80` and `0200` are other ways to write 128.
fn part(text: &[u8]) -> Option<u8> {
    let text = str::from_utf8(text).ok()?.trim_start();
    let (is_negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let hex = text.strip_prefix("0x").or(text.strip_prefix("0X"));
    let (base, digits) = match (hex, text.strip_prefix('0')) {
        (Some(digits), _) => (16, digits),
        (None, Some(digits)) if !digits.is_empty() => (8, digits),
        _ => (10, text),
    };
    if digits.is_empty() {
        return None;
    }
    let number = digits.chars().try_fold(0_i32, |number, digit| {
        let digit = digit.to_digit(base)?;
        Some(
            number
                .saturating_mul(base as i32)
                .saturating_add(digit as i32),
        )
    })?;
    // The radio keeps only the lowest bits of a number that is too large.
    Some((if is_negative { -number } else { number }) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{parse, split_lines};

    #[test]
    fn reads_and_writes_colours() {
        for (text, colour) in [
            ("COLIDX5", Colour::Own(5)),
            ("COLIDX40", Colour::Own(40)),
            ("0xF04030", Colour::Mixed(0xF04030)),
        ] {
            assert_eq!(Colour::parse(text), Some(colour));
            assert_eq!(colour.to_string(), text);
        }
        assert_eq!(Colour::Mixed(0x123456).to_string(), "0x103450");
        for text in [
            "",
            "COLIDX",
            "COLIDX300",
            "COLIDX-1",
            "0x12",
            "0x1234567",
            "0x+12345",
            "RED",
        ] {
            assert_eq!(Colour::parse(text), None, "{text}");
        }
        assert_eq!(Colour::theme_choices().count(), 13);
        assert_eq!(Colour::fixed_choices().next(), Some(Colour::Own(14)));
        assert_eq!(Colour::fixed_choices().last(), Some(Colour::Own(33)));
        assert_eq!(Colour::Own(20).label(), "Red");
        assert_eq!(Colour::Mixed(0xABCDEF).label(), "#ABCDEF");
        assert_eq!(Colour::Own(99).label(), "Colour 99");
    }

    #[test]
    fn knows_the_names_in_scripts() {
        assert_eq!(Colour::in_script("BLACK"), Some(Colour::Own(14)));
        assert_eq!(Colour::in_script("MAGENTA"), Some(Colour::Own(33)));
        assert_eq!(Colour::in_script("COLOR_THEME_FOCUS"), Some(Colour::Own(6)));
        for name in [
            "",
            "COLOR_THEME_",
            "COLOR_THEME_RED",
            "COLOR_THEME_QM_BG",
            "FOCUS",
        ] {
            assert_eq!(Colour::in_script(name), None, "{name}");
        }
    }

    #[test]
    fn reads_the_colours_of_a_theme() {
        let read = |text: &str| {
            let lines = split_lines(text.as_bytes());
            ThemeColours::read(&lines, &parse(&lines))
        };
        let theme = read(
            "---\nsummary:\n  name: Mine\ncolors:\n  PRIMARY1: 0xA0A0A0 # grey\n  \
             PRIMARY2: RGB(1, 2,255)\n  FOCUS: blue\n  EDIT:\n  other: 0x123456\n",
        );
        assert_eq!(Colour::Own(0).in_theme(&theme), 0xA0A0A0);
        assert_eq!(Colour::Own(1).in_theme(&theme), 0x0102FF);
        assert_eq!(Colour::Own(6).in_theme(&theme), 0);
        let usual = ThemeColours::default();
        for colour in [2, 7, 13, 14, 33, 34, 255].map(Colour::Own) {
            assert_eq!(colour.in_theme(&theme), colour.in_theme(&usual));
        }
        assert_eq!(Colour::Own(33).in_theme(&theme), 0xC000C0);
        assert_eq!(Colour::Own(34).in_theme(&theme), 0xFFFFFF);
        assert!(Colour::Own(13).follows_theme() && !Colour::Own(14).follows_theme());
        assert_eq!(read(""), usual);
    }

    /// All of these were tried in the simulated T15.
    #[test]
    fn reads_a_themes_colours_as_the_radio_does() {
        for (text, colour) in [
            ("0x0000AA", 0x0000AA),
            ("0X0000aa", 0x0000AA),
            ("0x0000AA # text", 0x0000AA),
            ("0x0000AA#text", 0x0000AA),
            ("0x0000AAzz", 0x0000AA),
            ("0x0A8", 0x0000A8),
            ("0xFFFFF", 0x0FFFFF),
            ("0xFF0000AA", 0x0000AA),
            ("0x12345678900000AA", 0x0000AA),
            ("0xZZ", 0),
            ("RGB(0,0,170)", 0x0000AA),
            ("RGB(0, 0, 170)", 0x0000AA),
            ("RGB(0x00, 0X00, 0xAA)", 0x0000AA),
            ("RGB(0,0,+170)", 0x0000AA),
            ("RGB(0,0,017)", 0x00000F),
            ("RGB(0,0,300)", 0x00002C),
            ("RGB(-1,0,170)", 0xFF00AA),
            ("RGB(0,0,99999999999)", 0x0000FF),
        ] {
            assert_eq!(in_theme_file(text.as_bytes()), Some(colour), "{text}");
        }
        for text in [
            "0000AA",
            "#0000AA",
            "'0x0000AA'",
            "-0x0000AA",
            "170",
            "blue",
            "rgb(0,0,170)",
            "RGB (0,0,170)",
            "RGB(0,0,170) # text",
            "RGB(0,0,170)  ",
            "RGB( 0 , 0 ,170 )",
            "RGB(0,0,170",
            "RGB(0,170)",
            "RGB(0,0,170,3)",
            "RGB(,,170)",
            "RGB(0,0,170x)",
            "RGB(0,0,AA)",
        ] {
            assert_eq!(in_theme_file(text.as_bytes()), None, "{text}");
        }
    }
}
