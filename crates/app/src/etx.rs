// SPDX-License-Identifier: GPL-3.0-or-later

//! An open `.etx` file. Its models and settings are in a working folder, which
//! the rest of the app edits like a card. Saving writes the whole file.

use std::path::{Path, PathBuf};

use gpui::{SharedString, Task};
use tx_workshop_etx::{EXTENSION, EtxFile};

pub struct OpenFile {
    pub file: EtxFile,
    /// Whether the working folder has something that the file doesn't. Changes
    /// in the app's screens come on top of that.
    pub is_changed: bool,
    /// Finds out whether it is.
    pub check: Option<Task<()>>,
}

impl OpenFile {
    pub fn new(file: EtxFile) -> OpenFile {
        OpenFile {
            is_changed: file.path().is_none(),
            file,
            check: None,
        }
    }

    pub fn name(&self) -> SharedString {
        let name = self.file.path().and_then(Path::file_name);
        name.map_or_else(
            || "New .etx file".into(),
            |name| name.to_string_lossy().into_owned().into(),
        )
    }
}

pub fn is_etx(path: &Path) -> bool {
    let ending = path.extension();
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case(EXTENSION)) && path.is_file()
}

/// A name for a new file, from the name of a transmitter.
pub fn file_name(transmitter: &str) -> String {
    let clean = |letter: char| match letter {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
        letter if letter.is_control() => '-',
        letter => letter,
    };
    let name: String = transmitter.chars().take(60).map(clean).collect();
    let name = match name.trim().trim_start_matches('.') {
        "" => "Models",
        name => name,
    };
    format!("{name}.{EXTENSION}")
}

/// What is different in a file that was opened or made.
pub struct Differences {
    pub text: String,
    /// Whether the text stays until the person closes it.
    pub stays: bool,
}

impl Differences {
    /// `None` if there are none.
    pub fn of(file: &EtxFile) -> Result<Option<Differences>, tx_workshop_etx::Error> {
        let (left_out, renamed) = (file.left_out(), file.renamed_pictures());
        let text = describe(left_out, renamed, &file.missing_pictures()?);
        Ok(text.map(|text| Differences {
            text,
            // Most files have no pictures in them.
            stays: !left_out.is_empty() || !renamed.is_empty(),
        }))
    }
}

fn describe(
    left_out: &[String],
    renamed: &[(String, String)],
    pictures: &[String],
) -> Option<String> {
    const MOST: usize = 5;
    let some = |names: &[String]| {
        let mut some: Vec<_> = names.iter().take(MOST).cloned().collect();
        if names.len() > MOST {
            some.push(format!("{} more", names.len() - MOST));
        }
        crate::parts::joined(&some)
    };
    let mut notes = Vec::new();
    if !left_out.is_empty() {
        notes.push(format!(
            "Left out, because there is nothing in them: {}.",
            some(left_out)
        ));
    }
    if !renamed.is_empty() {
        let names = renamed
            .iter()
            .map(|(old, new)| format!("{old} is now {new}"));
        notes.push(format!(
            "A card can't have two pictures with names that differ only in capitals, so the app \
             gave some another name, also in the models: {}.",
            some(&names.collect::<Vec<_>>())
        ));
    }
    if !pictures.is_empty() {
        notes.push(format!(
            "Pictures of models that aren't in the file: {}. That is normal. The radio finds them \
             if its card has them.",
            some(pictures)
        ));
    }
    (!notes.is_empty()).then(|| notes.join(" "))
}

/// The file's place, or where it will be.
pub fn place(file: &EtxFile) -> String {
    let path = file.path().map(PathBuf::from);
    path.map_or_else(|| "Not saved yet".into(), |path| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_new_files() {
        assert_eq!(file_name("Jumper T15"), "Jumper T15.etx");
        assert_eq!(file_name("a/b: c"), "a-b- c.etx");
        assert_eq!(file_name(" .. "), "Models.etx");
    }

    #[test]
    fn says_what_is_missing() {
        assert_eq!(describe(&[], &[], &[]), None);
        let names: Vec<_> = (1..=7).map(|number| format!("{number}.png")).collect();
        let renamed = [("Jet.png".to_owned(), "Jet-2.png".to_owned())];
        let text = describe(&["model3.yml".into()], &renamed, &names).unwrap();
        assert!(text.contains("model3.yml. A card"), "{text}");
        assert!(text.contains("Jet.png is now Jet-2.png."), "{text}");
        assert!(text.contains("5.png and 2 more"), "{text}");
    }
}
