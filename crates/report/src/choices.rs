// SPDX-License-Identifier: GPL-3.0-or-later

//! What a person can choose about a report.

use std::collections::BTreeSet;
use std::fmt;

use crate::content::{Fact, Report, Section};

/// The size of the pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Paper {
    #[default]
    A4,
    /// Usual in North America.
    Letter,
}

impl Paper {
    pub const ALL: [Paper; 2] = [Paper::A4, Paper::Letter];

    pub fn name(self) -> &'static str {
        match self {
            Paper::A4 => "A4",
            Paper::Letter => "Letter",
        }
    }

    /// The width and height in points. A point is 1/72 of an inch.
    pub fn size(self) -> (f32, f32) {
        match self {
            Paper::A4 => (595.28, 841.89),
            Paper::Letter => (612., 792.),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSize {
    Small,
    #[default]
    Normal,
    Large,
}

impl TextSize {
    pub const ALL: [TextSize; 3] = [TextSize::Small, TextSize::Normal, TextSize::Large];

    pub fn name(self) -> &'static str {
        match self {
            TextSize::Small => "Small",
            TextSize::Normal => "Normal",
            TextSize::Large => "Large",
        }
    }

    /// How large everything on a page is, compared with the normal size.
    pub(crate) fn scale(self) -> f32 {
        match self {
            TextSize::Small => 0.85,
            TextSize::Normal => 1.,
            TextSize::Large => 1.2,
        }
    }
}

/// Red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour(pub u8, pub u8, pub u8);

impl Colour {
    /// Some that are easy to read on white paper.
    pub const NAMED: [(&'static str, Colour); 6] = [
        ("Blue", Colour(0x1D, 0x4E, 0x89)),
        ("Green", Colour(0x1E, 0x6B, 0x45)),
        ("Red", Colour(0xA3, 0x2A, 0x2A)),
        ("Purple", Colour(0x5B, 0x3A, 0x8C)),
        ("Orange", Colour(0xA8, 0x4A, 0x0C)),
        ("Black", Colour(0x1F, 0x29, 0x33)),
    ];

    /// A colour as it is written in a web page, such as `#1d4e89`.
    pub fn read(text: &str) -> Option<Colour> {
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
        // `from_str_radix` would also take a plus.
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let [_, red, green, blue] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
        Some(Colour(red, green, blue))
    }
}

impl Default for Colour {
    fn default() -> Colour {
        Colour::NAMED[0].1
    }
}

/// As [`Colour::read`] reads it.
impl fmt::Display for Colour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Colour(red, green, blue) = self;
        write!(f, "#{red:02x}{green:02x}{blue:02x}")
    }
}

/// How a report looks and what is in it. The same choices are good for every
/// report, so the app can keep them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    pub paper: Paper,
    pub text_size: TextSize,
    /// Of titles and curves.
    pub colour: Colour,
    /// Whether a model's picture is shown, if the report has it.
    pub picture: bool,
    /// The sections that aren't shown, by their titles in
    /// [`Report::section_titles`]. Those are always one line.
    pub left_out: BTreeSet<String>,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            paper: Paper::default(),
            text_size: TextSize::default(),
            colour: Colour::default(),
            picture: true,
            left_out: BTreeSet::new(),
        }
    }
}

/// For the app to keep, a line for each choice. [`Choices::read`] reads it.
impl fmt::Display for Choices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "paper {}", self.paper.name())?;
        writeln!(f, "text-size {}", self.text_size.name())?;
        writeln!(f, "colour {}", self.colour)?;
        writeln!(f, "picture {}", if self.picture { "yes" } else { "no" })?;
        for title in &self.left_out {
            writeln!(f, "leave-out {title}")?;
        }
        Ok(())
    }
}

impl Choices {
    /// Choices that were kept as text. Those that aren't there, or make no sense,
    /// are as in [`Choices::default`].
    pub fn read(text: &str) -> Choices {
        let mut choices = Choices::default();
        for (choice, value) in text.lines().filter_map(|line| line.split_once(' ')) {
            let value = value.trim();
            match choice {
                "paper" => {
                    let mut all = Paper::ALL.into_iter();
                    let paper = all.find(|paper| paper.name() == value);
                    choices.paper = paper.unwrap_or_default();
                }
                "text-size" => {
                    let mut all = TextSize::ALL.into_iter();
                    let size = all.find(|size| size.name() == value);
                    choices.text_size = size.unwrap_or_default();
                }
                "colour" => choices.colour = Colour::read(value).unwrap_or_default(),
                "picture" => choices.picture = value != "no",
                "leave-out" if !value.is_empty() => {
                    choices.left_out.insert(value.to_owned());
                }
                _ => {}
            }
        }
        choices
    }
}

impl Report {
    /// The titles of the sections that a person can leave out.
    pub fn section_titles(&self) -> impl Iterator<Item = &str> {
        let titles = self.sections.iter().map(|section| section.title.as_str());
        titles.filter(|title| !title.is_empty())
    }

    /// What is left of it. It says at the top which sections aren't there, so that
    /// nobody takes them for unused.
    pub(crate) fn chosen(&self, choices: &Choices) -> Report {
        let mut report = self.clone();
        let is_left_out = |section: &Section| choices.left_out.contains(&section.title);
        let left_out: Vec<_> = report
            .sections
            .extract_if(.., |section| is_left_out(section))
            .map(|section| section.title)
            .collect();
        if !left_out.is_empty() {
            let facts = &mut report.facts;
            facts.push(Fact::new("Left out here", left_out.join(", ")));
        }
        report.picture = report.picture.filter(|_| choices.picture);
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_can_be_kept_as_text() {
        let choices = Choices {
            paper: Paper::Letter,
            text_size: TextSize::Large,
            colour: Colour(1, 0xAB, 0xFF),
            picture: false,
            left_out: ["Global variables", "Curves"].map(String::from).into(),
        };
        assert_eq!(
            choices.to_string(),
            "paper Letter\ntext-size Large\ncolour #01abff\npicture no\n\
             leave-out Curves\nleave-out Global variables\n"
        );
        assert_eq!(Choices::read(&choices.to_string()), choices);
        assert_eq!(
            Choices::read(&Choices::default().to_string()),
            Choices::default()
        );
    }

    #[test]
    fn text_that_makes_no_sense_changes_nothing() {
        let text = "paper A0\ntext-size\ncolour #+12345\npicture\nleave-out \nnew thing\n\0";
        assert_eq!(Choices::read(text), Choices::default());
        for text in ["", "#", "1d4e89", "#1d4e8", "#1d4e890", "#1d4e8é"] {
            assert_eq!(Colour::read(text), None, "{text}");
        }
    }
}
