// SPDX-License-Identifier: GPL-3.0-or-later

//! The `checksum` in the first line of `radio.yml`.

const FIRST: &[u8] = b"checksum: ";
const NOT_EDITED: &[u8] = b"manuallyEdited: 0";

/// Whether the first line has the checksum of everything after it. `None` if it
/// has none, or 0, which says nothing.
pub(crate) fn fits(file: &[u8]) -> Option<bool> {
    let (number, rest) = parts(file)?;
    (number != Some(0)).then(|| number == Some(checksum(rest)) || fits_as_if_edited(file))
}

/// Whether the checksum fits only if the file still says that it was edited by
/// hand. Up to 2.12.5, a radio makes the checksum before it changes that. Newer
/// firmware refuses such a file.
pub(crate) fn fits_as_if_edited(file: &[u8]) -> bool {
    let Some((Some(number @ 1..), rest)) = parts(file) else {
        return false;
    };
    let is_there = |place: &usize| {
        rest[*place..].starts_with(NOT_EDITED) && (*place == 0 || rest[*place - 1] == b'\n')
    };
    let Some(place) = (0..rest.len()).find(is_there) else {
        return false;
    };
    let mut edited = rest.to_vec();
    edited[place + NOT_EDITED.len() - 1] = b'1';
    number != checksum(rest) && number == checksum(&edited)
}

/// Gives a new file a checksum of its own if the old one had one that fits. If
/// not, the new one stays as it is: a radio accepts a file without a checksum.
pub(crate) fn renewed(old: &[u8], new: Vec<u8>) -> Vec<u8> {
    let is_right = fits(&new) == Some(true) && !fits_as_if_edited(&new);
    if fits(old) != Some(true) || is_right {
        return new;
    }
    let rest = parts(&new).map_or(&*new, |(_, rest)| rest);
    let line = rest.split(|b| *b == b'\n').next().unwrap_or_default();
    let ending: &[u8] = if line.ends_with(b"\r") {
        b"\r\n"
    } else {
        b"\n"
    };
    let number = checksum(rest).to_string();
    [FIRST, number.as_bytes(), ending, rest].concat()
}

/// The number in the first line, if it is one, and everything after that line.
fn parts(file: &[u8]) -> Option<(Option<u16>, &[u8])> {
    let end = file.iter().position(|b| *b == b'\n').unwrap_or(file.len());
    let number = file[..end].strip_prefix(FIRST)?.trim_ascii();
    let number = str::from_utf8(number).ok()?.parse().ok();
    Some((number, file.get(end + 1..).unwrap_or_default()))
}

/// The CRC-16 with the polynomial 0x1021, starting from 0xFFFF.
fn checksum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |crc: u16, byte| {
        (0..8).fold(crc ^ (u16::from(*byte) << 8), |crc, _| {
            let shifted = crc << 1;
            if crc & 0x8000 == 0 {
                shifted
            } else {
                shifted ^ 0x1021
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_file_that_was_cut_short() {
        // The usual text to check a CRC with.
        assert_eq!(checksum(b"123456789"), 0x29B1);
        let whole = b"checksum: 10673\r\n123456789";
        assert_eq!(fits(whole), Some(true));
        assert_eq!(fits(&whole[..whole.len() - 1]), Some(false));
        assert_eq!(fits(b"checksum: "), Some(false));
        assert_eq!(fits(b"checksum: 99999\n"), Some(false));
        assert_eq!(fits(b"board: t15\n"), None);
        assert_eq!(fits(b"checksum: 0\nboard: t15\n"), None);
    }

    #[test]
    fn knows_a_file_that_was_edited_by_hand_before() {
        let edited = b"semver: 2.11.0\r\nmanuallyEdited: 1\r\nboard: t15\r\n";
        let first = format!("checksum: {}\r\n", checksum(edited)).into_bytes();
        let text = String::from_utf8([&first[..], edited].concat()).unwrap();
        for (now, expected) in [("1", true), ("0", true), ("2", false)] {
            let text = text.replace("Edited: 1", &format!("Edited: {now}"));
            assert_eq!(fits(text.as_bytes()), Some(expected), "{now}");
            assert_eq!(fits_as_if_edited(text.as_bytes()), now == "0");
            assert_eq!(fits(text.replace("t15", "t16").as_bytes()), Some(false));
        }
    }

    #[test]
    fn a_new_file_gets_its_own_checksum() {
        let old = b"checksum: 10673\n123456789";
        let renewed = |old: &[u8], new: &[u8]| renewed(old, new.to_vec());
        for new in ["board: t15\n", "board: t15\r\n", "board"] {
            let file = renewed(old, new.as_bytes());
            let ending = if new.contains('\r') { "\r\n" } else { "\n" };
            let expected = format!("checksum: {}{ending}{new}", checksum(new.as_bytes()));
            assert_eq!(file, expected.as_bytes());
            assert!(fits(&file) == Some(true) && !fits_as_if_edited(&file));
            assert_eq!(renewed(old, &file), file);
        }
        assert_eq!(renewed(old, old), old);
        for old in ["123", "checksum: 0\n123", "checksum: 1\n123"] {
            assert_eq!(renewed(old.as_bytes(), b"board: t15\n"), b"board: t15\n");
        }

        // One that only older firmware accepts gets another one.
        let edited = b"manuallyEdited: 1\nboard: t15\n";
        let old = format!(
            "checksum: {}\nmanuallyEdited: 0\nboard: t15\n",
            checksum(edited)
        );
        assert!(fits_as_if_edited(old.as_bytes()));
        let file = renewed(old.as_bytes(), old.as_bytes());
        assert!(fits(&file) == Some(true) && !fits_as_if_edited(&file));
        assert!(file.ends_with(b"\nmanuallyEdited: 0\nboard: t15\n"));
        assert_eq!(file.iter().filter(|b| **b == b'\n').count(), 3);
    }
}
