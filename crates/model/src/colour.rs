// SPDX-License-Identifier: GPL-3.0-or-later

//! The colours of widgets, and the themes that they can follow.

use std::fmt;

use crate::text::{as_radio_reads, find, parse, split_lines};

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
    /// Reads a theme's file. Gives the theme's name too, as the radio reads it.
    /// Colours that the file doesn't have are those of the built-in theme.
    pub(crate) fn read(bytes: &[u8]) -> (Option<Vec<u8>>, ThemeColours) {
        let lines = split_lines(bytes);
        let nodes = parse(&lines);
        let name = find(&nodes, "summary").and_then(|summary| {
            let name = summary.child("name")?;
            let start = name.value.as_ref()?.start;
            as_radio_reads(&lines[name.line].text[start..])
        });
        let mut colours = ThemeColours::default();
        if let Some(own) = find(&nodes, "colors") {
            for ((name, ..), colour) in THEME.iter().zip(&mut colours.0) {
                let text = own.child_text(&lines, name).unwrap_or_default();
                if let Some(read) = mixed(&text).or_else(|| in_parts(&text)) {
                    *colour = read;
                }
            }
        }
        (name, colours)
    }
}

/// Reads `RGB(160,160,160)`.
fn in_parts(text: &str) -> Option<u32> {
    let parts = text.strip_prefix("RGB(")?.strip_suffix(')')?.split(',');
    let parts: Option<Vec<u8>> = parts.map(|part| part.trim().parse().ok()).collect();
    let [red, green, blue] = parts?[..] else {
        return None;
    };
    Some(u32::from_be_bytes([0, red, green, blue]))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn reads_a_theme() {
        let text = "---\nsummary:\n  name: Mine\n  author: Me\ncolors:\n  PRIMARY1: 0xA0A0A0\n  \
                    PRIMARY2: RGB(1, 2,255)\n  FOCUS: blue\n  EDIT: RGB(1,2)\n";
        let (name, theme) = ThemeColours::read(text.as_bytes());
        assert_eq!(name.unwrap(), b"Mine");
        assert_eq!(Colour::Own(0).in_theme(&theme), 0xA0A0A0);
        assert_eq!(Colour::Own(1).in_theme(&theme), 0x0102FF);
        let usual = ThemeColours::default();
        for colour in [2, 6, 7, 13, 14, 33, 34, 255].map(Colour::Own) {
            assert_eq!(colour.in_theme(&theme), colour.in_theme(&usual));
        }
        assert_eq!(Colour::Own(33).in_theme(&theme), 0xC000C0);
        assert_eq!(Colour::Own(34).in_theme(&theme), 0xFFFFFF);
        assert!(Colour::Own(13).follows_theme() && !Colour::Own(14).follows_theme());
        assert_eq!(ThemeColours::read(b""), (None, usual));
    }
}
