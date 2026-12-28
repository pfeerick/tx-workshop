// SPDX-License-Identifier: GPL-3.0-or-later

//! Reports of a model or of the radio's settings, to keep or to print.
//!
//! [`model_report`] and [`radio_report`] say what is in one, in the same words
//! as the app's screens, and [`Report::to_pdf`] puts it on pages.

mod choices;
mod content;
mod layout;
mod model;
mod pdf;
mod picture;
mod radio;
mod text;

use crate::pdf::NotWritten;
use crate::text::Fonts;

pub use crate::choices::{Choices, Colour, Paper, TextSize};
pub use crate::content::{Block, Cell, Drawing, Fact, Report, Row, Section, Table};
pub use crate::model::model_report;
pub use crate::picture::{Picture, PictureError};
pub use crate::radio::radio_report;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the PDF can't be made: {0}")]
    Pdf(String),
}

impl Report {
    /// The bytes of a PDF file. Takes a few hundredths of a second, or longer if
    /// a name has letters that need another font of the computer.
    pub fn to_pdf(&self, choices: &Choices) -> Result<Vec<u8>, Error> {
        self.to_pdf_with(choices, &mut Fonts::new(true))
    }

    fn to_pdf_with(&self, choices: &Choices, fonts: &mut Fonts) -> Result<Vec<u8>, Error> {
        let report = self.chosen(choices);
        let title = self.full_title(" - ");
        loop {
            let layout = layout::lay_out(&report, choices, fonts);
            return match pdf::write(&layout, fonts, &title) {
                // Another one may have the letters. If not, they are boxes, which
                // is better than no PDF.
                Err(NotWritten::Font(font)) if fonts.leave_out(&font) => continue,
                Err(NotWritten::Font(_)) => Err(Error::Pdf("a font".into())),
                Err(NotWritten::Other(error)) => Err(Error::Pdf(error)),
                Ok(pdf) => Ok(pdf),
            };
        }
    }

    /// A name for the file, such as `Glider - Model settings.pdf` with the
    /// extension `pdf`.
    pub fn file_name(&self, extension: &str) -> String {
        // Windows allows the fewest signs. Those that can't be seen and that turn
        // text around could make it look like another kind of file.
        let clean = |letter: char| match letter {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => '-',
            letter if letter.is_control() => '-',
            letter => letter,
        };
        let name: String = self.full_title(" - ").chars().map(clean).collect();
        // A dot at the start hides a file, and many systems allow 255 bytes.
        let name = name.trim_start_matches(['.', ' ']);
        let name = name[..name.floor_char_boundary(200)].trim_end_matches(['.', ' ']);
        let name = if name.is_empty() { "Report" } else { name };
        let sign = if is_device(name) { "_" } else { "" };
        format!("{sign}{name}.{extension}")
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
            report.file_name("pdf")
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
        // This would look like "Model settings - xfdp.exe".
        assert_eq!(name("\u{202E}exe.fdp"), "-exe.fdp - Model settings.pdf");
        let empty = Report {
            title: " ..".into(),
            ..Report::default()
        };
        assert_eq!(empty.file_name("html"), "Report.html");
    }

    #[test]
    fn letters_can_need_a_font_of_the_computer() {
        use crate::text::made_up::{Kind, LETTER, fonts};
        let report = Report {
            title: LETTER.into(),
            ..Report::default()
        };
        let made = |kinds: &[Kind]| {
            let pdf = report.to_pdf_with(&Choices::default(), &mut fonts(kinds));
            String::from_utf8_lossy(&pdf.expect("a PDF")).into_owned()
        };
        // One for the letter, and one for the page number.
        let fonts = |pdf: &str| pdf.matches("/FontFile").count();
        assert_eq!(fonts(&made(&[Kind::Plain])), 2);
        // One that is damaged isn't used, and another one is found.
        assert_eq!(fonts(&made(&[Kind::Damaged, Kind::Plain])), 2);
        // The letter has the colour of the text.
        assert!(!made(&[Kind::Coloured]).contains("/Type3"));
    }
}
