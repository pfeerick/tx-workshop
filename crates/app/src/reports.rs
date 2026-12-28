// SPDX-License-Identifier: GPL-3.0-or-later

//! Saves and prints reports of a model or of the radio's settings.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fs, io};

use tx_workshop_report::{Choices, Report};

/// How long the files for printing stay. Whatever shows one may still read it.
const KEPT: Duration = Duration::from_hours(24);

/// What to make a report of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Model,
    Radio,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The file that the person chose.
    File(PathBuf),
    /// Below this folder, for the program that prints it.
    Print(PathBuf),
}

/// What kind of file to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    WebPage,
}

impl Kind {
    pub fn ending(self) -> &'static str {
        match self {
            Kind::Pdf => "pdf",
            Kind::WebPage => "html",
        }
    }
}

/// Makes the file and says where it is. `style` is the person's own style sheet,
/// for web pages. Call it on a background thread.
pub fn write(
    report: &Report,
    choices: &Choices,
    kind: Kind,
    style: Option<&Path>,
    target: Target,
) -> Result<PathBuf, String> {
    let bytes = match kind {
        Kind::Pdf => report.to_pdf(choices).map_err(|error| error.to_string())?,
        Kind::WebPage => {
            let style = style.map_or_else(|| Ok(String::new()), fs::read_to_string);
            let style = style.map_err(|error| format!("the style sheet can't be read: {error}"))?;
            report.to_web_page(choices, &style).into_bytes()
        }
    };
    let ending = kind.ending();
    let written = match target {
        Target::File(file) => {
            let file = with_ending(file, ending);
            fs::write(&file, bytes).map(|()| file)
        }
        Target::Print(folder) => write_to_print(&folder, &report.file_name(ending), &bytes),
    };
    written.map_err(|error| error.to_string())
}

/// Adds the ending if it was left out, unless that is another file, as nobody was
/// asked about that one.
pub fn with_ending(file: PathBuf, usual: &str) -> PathBuf {
    let has_ending = |file: &Path| {
        let ending = file.extension();
        ending.is_some_and(|ending| ending.eq_ignore_ascii_case(usual))
    };
    if has_ending(&file) {
        return file;
    }
    let mut longer = file.clone().into_os_string();
    longer.push(".");
    longer.push(usual);
    let longer = PathBuf::from(longer);
    if longer.exists() { file } else { longer }
}

/// Puts the file in a folder of its own, as an older one may still be open.
fn write_to_print(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    remove_old(folder);
    fs::create_dir_all(folder)?;
    let mut number = 1;
    let own = loop {
        let own = folder.join(number.to_string());
        match fs::create_dir(&own) {
            Ok(()) => break own,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(error),
        }
    };
    let file = own.join(name);
    fs::write(&file, bytes)?;
    Ok(file)
}

fn remove_old(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let changed = entry.metadata().and_then(|data| data.modified());
        let age = changed.ok().and_then(|then| {
            let now = SystemTime::now();
            now.duration_since(then).ok()
        });
        if age.is_some_and(|age| age > KEPT) {
            // It may still be open. Then it goes another time.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_files_apart() {
        let folder = crate::session::tests::own_folder();
        let first = write_to_print(&folder.join("print"), "a.pdf", b"1").unwrap();
        let second = write_to_print(&folder.join("print"), "a.pdf", b"2").unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read(first).unwrap(), b"1");

        assert_eq!(
            with_ending(folder.join("b.PDF"), "pdf"),
            folder.join("b.PDF")
        );
        assert_eq!(
            with_ending(folder.join("v1.2"), "pdf"),
            folder.join("v1.2.pdf")
        );
        fs::write(folder.join("v1.2.pdf"), "").unwrap();
        assert_eq!(with_ending(folder.join("v1.2"), "pdf"), folder.join("v1.2"));
        fs::remove_dir_all(folder).unwrap();
    }
}
