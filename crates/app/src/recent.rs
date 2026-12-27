// SPDX-License-Identifier: GPL-3.0-or-later

//! The card folders that were opened last, newest first. They are kept in a
//! text file with one folder on each line.

use std::fs;
use std::io::{ErrorKind, Result};
use std::path::{Path, PathBuf};

const MOST: usize = 10;

/// A folder that was opened before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub folder: PathBuf,
    /// `false` if it isn't there now, for example because the card isn't
    /// plugged in.
    pub found: bool,
}

/// Reads the list and looks for each folder. That can take a while for a folder
/// on another computer.
pub fn look(list: &Path) -> Vec<Recent> {
    let look = |folder: PathBuf| Recent {
        found: folder.is_dir(),
        folder,
    };
    read(list).into_iter().map(look).collect()
}

/// Puts a folder at the top of the list.
pub fn add(list: &Path, folder: &Path) -> Result<()> {
    let folder = std::path::absolute(folder)?;
    let as_line = |folder: &Path| {
        let line = folder.to_str().filter(|text| !text.contains(['\n', '\r']));
        line.map(|text| format!("{text}\n"))
    };
    let Some(first) = as_line(&folder) else {
        return Ok(());
    };
    // Another copy of the app may have added to it, so read it again.
    let others = read(list).into_iter().filter(|other| *other != folder);
    let others: String = others
        .take(MOST - 1)
        .filter_map(|other| as_line(&other))
        .collect();
    if let Some(parent) = list.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(list, first + &others)
}

pub fn clear(list: &Path) -> Result<()> {
    match fs::remove_file(list) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn read(list: &Path) -> Vec<PathBuf> {
    let text = fs::read_to_string(list).unwrap_or_default();
    text.lines()
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::own_folder;

    #[test]
    fn keeps_the_newest_folders_once_each() {
        let place = own_folder();
        let list = place.join("new/recent.txt");
        assert!(look(&list).is_empty());
        clear(&list).unwrap();

        let card = place.join("a card é");
        fs::create_dir(&card).unwrap();
        add(&list, &card).unwrap();
        for number in 0..MOST - 1 {
            add(&list, &place.join(number.to_string())).unwrap();
        }
        let recent = look(&list);
        assert_eq!(recent.len(), MOST);
        assert_eq!(recent[0].folder, place.join("8"));
        assert!(!recent[0].found);
        assert_eq!(recent[MOST - 1].folder, card);
        assert!(recent[MOST - 1].found);

        add(&list, &card).unwrap();
        assert_eq!(look(&list)[0].folder, card);
        assert_eq!(look(&list).len(), MOST);
        add(&list, &place.join("one more")).unwrap();
        assert_eq!(look(&list).len(), MOST);
        clear(&list).unwrap();
        assert!(look(&list).is_empty());
        let _ = fs::remove_dir_all(place);
    }
}
