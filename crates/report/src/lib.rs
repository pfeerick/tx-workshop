// SPDX-License-Identifier: GPL-3.0-or-later

//! Reports of a model or of the radio's settings as a PDF, to keep or to print.
//!
//! [`model_report`] and [`radio_report`] say what is in one, in the same words
//! as the app's screens, and [`Report::to_pdf`] puts it on pages.

mod content;
mod layout;
mod model;
mod pdf;
mod radio;
mod text;

use crate::text::Fonts;

pub use crate::content::{Block, Cell, Drawing, Fact, Report, Row, Section, Table};
pub use crate::model::model_report;
pub use crate::radio::radio_report;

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

    /// The width and height in points.
    fn size(self) -> (f32, f32) {
        match self {
            Paper::A4 => (595.28, 841.89),
            Paper::Letter => (612., 792.),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("a font can't be put in the PDF")]
    Font,
    #[error("the PDF can't be made: {0}")]
    Pdf(String),
}

impl Report {
    /// The bytes of a PDF file. Takes a few hundredths of a second, or longer if
    /// a name has letters that need another font of the computer.
    pub fn to_pdf(&self, paper: Paper) -> Result<Vec<u8>, Error> {
        match self.to_pdf_with(paper, &mut Fonts::new(true)) {
            // Rather without some letters than not at all.
            Err(Error::Font) => self.to_pdf_with(paper, &mut Fonts::new(false)),
            result => result,
        }
    }

    fn to_pdf_with(&self, paper: Paper, fonts: &mut Fonts) -> Result<Vec<u8>, Error> {
        let layout = layout::lay_out(self, paper, fonts);
        pdf::write(&layout, fonts, &self.full_title(" - "))
    }

    /// A name for the file, such as `Glider - Model settings.pdf`.
    pub fn file_name(&self) -> String {
        // Windows allows the fewest signs.
        let clean = |letter: char| match letter {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            letter if letter.is_control() => '-',
            letter => letter,
        };
        let name: String = self.full_title(" - ").chars().map(clean).collect();
        // A dot at the start hides a file, and many systems allow 255 bytes.
        let name = name.trim_start_matches(['.', ' ']);
        let end = name.floor_char_boundary(200);
        let sign = if is_device(name) { "_" } else { "" };
        format!("{sign}{}.pdf", name[..end].trim_end())
    }

    /// The title and subtitle, or one of them if there is no other.
    fn full_title(&self, between: &str) -> String {
        let titles = [self.title.as_str(), self.subtitle.as_str()];
        let titles: Vec<_> = titles
            .into_iter()
            .filter(|title| !title.is_empty())
            .collect();
        titles.join(between)
    }
}

/// Whether Windows takes a file's name for a device, which goes by what is before
/// the first dot.
fn is_device(name: &str) -> bool {
    let start = name.split('.').next().unwrap_or_default().trim_end();
    let start = start.to_ascii_uppercase();
    let with_number = |device: &str| {
        let number = start.strip_prefix(device);
        number.is_some_and(|number| {
            let mut letters = number.chars();
            letters
                .next()
                .is_some_and(|own| "123456789¹²³".contains(own))
                && letters.next().is_none()
        })
    };
    ["CON", "PRN", "AUX", "NUL"].contains(&start.as_str())
        || with_number("COM")
        || with_number("LPT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_work_everywhere() {
        let name = |title: &str| {
            let report = Report {
                title: title.into(),
                subtitle: "Model settings".into(),
                ..Report::default()
            };
            report.file_name()
        };
        assert_eq!(name("Größe 5"), "Größe 5 - Model settings.pdf");
        assert_eq!(name(""), "Model settings.pdf");
        assert_eq!(name("../a:b?"), "-a-b- - Model settings.pdf");
        assert_eq!(name(&"ü".repeat(300)).len(), 204);
        // Windows wouldn't make a file of these names.
        assert_eq!(name("Aux.1"), "_Aux.1 - Model settings.pdf");
        assert_eq!(name("COM3 .x"), "_COM3 .x - Model settings.pdf");
        assert_eq!(name("Con"), "Con - Model settings.pdf");
        assert_eq!(name("COM10.x"), "COM10.x - Model settings.pdf");
    }
}
