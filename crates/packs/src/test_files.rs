// SPDX-License-Identifier: GPL-3.0-or-later

//! Small zips and cards for tests. Their files were written by hand for this project.
//! Nothing in them comes from EdgeTX's packs.

use std::io::{Cursor, Write};
use std::ops::ControlFlow;
use std::path::Path;

use jiff::civil::{DateTime, datetime};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::pack::Pack;
use crate::plan::OnStep;

/// The date of every file in these zips. A zip counts seconds in twos.
pub const DATE: DateTime = datetime(2026, 5, 4, 3, 2, 6, 0);

/// Names that end in a slash become folders.
pub fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let date = zip::DateTime::from_date_and_time(2026, 5, 4, 3, 2, 6).unwrap();
    let options = SimpleFileOptions::default()
        .last_modified_time(date)
        .unix_permissions(0o644);
    for (name, text) in files {
        if name.ends_with('/') {
            writer.add_directory(*name, options).unwrap();
        } else {
            writer.start_file(*name, options).unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

pub fn pack(files: &[(&str, &str)]) -> Pack {
    Pack::read(zip(files)).unwrap()
}

/// A folder with these files.
pub fn card(files: &[(&str, &str)]) -> tempfile::TempDir {
    let card = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = card.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    card
}

/// Makes a link to a folder. Returns `false` if this computer or its file system
/// has none.
pub fn link(to: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(to, link).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_dir(to, link).is_ok();
}

/// The same for a link to a file.
pub fn link_file(to: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(to, link).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_file(to, link).is_ok();
}

/// For work that isn't cancelled.
pub fn no_steps() -> OnStep<'static> {
    Box::leak(Box::new(|_| ControlFlow::Continue(())))
}

/// Changes a zip into one that a proper program wouldn't write.
pub fn replace_everywhere(bytes: &mut [u8], old: &[u8], new: &[u8]) {
    assert_eq!(old.len(), new.len());
    let places: Vec<_> = (0..=bytes.len() - old.len())
        .filter(|place| bytes[*place..].starts_with(old))
        .collect();
    assert!(!places.is_empty());
    for place in places {
        bytes[place..place + new.len()].copy_from_slice(new);
    }
}
