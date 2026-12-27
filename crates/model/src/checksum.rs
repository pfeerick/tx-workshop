// SPDX-License-Identifier: GPL-3.0-or-later

//! The `checksum` in the first line of `radio.yml`.

const FIRST: &[u8] = b"checksum: ";
const NOT_EDITED: &[u8] = b"\nmanuallyEdited: 0";

/// Whether the first line has the checksum of everything after it. `None` if it
/// has none, or 0, which says nothing.
pub(crate) fn fits(file: &[u8]) -> Option<bool> {
    let end = file.iter().position(|b| *b == b'\n').unwrap_or(file.len());
    let (line, rest) = file.split_at(end);
    let number = line.strip_prefix(FIRST)?.trim_ascii();
    let number = str::from_utf8(number).ok()?.parse::<u16>().ok();
    let is_right = |rest: &[u8]| number == Some(checksum(rest.get(1..).unwrap_or_default()));
    (number != Some(0)).then(|| is_right(rest) || as_if_edited(rest).is_some_and(|r| is_right(&r)))
}

/// Up to 2.12.5, a radio makes the checksum before it says that the file is no
/// longer edited by hand.
fn as_if_edited(rest: &[u8]) -> Option<Vec<u8>> {
    let mut lines = rest.windows(NOT_EDITED.len());
    let start = lines.position(|part| part == NOT_EDITED)?;
    let mut rest = rest.to_vec();
    rest[start + NOT_EDITED.len() - 1] = b'1';
    Some(rest)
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
            assert_eq!(fits(text.replace("t15", "t16").as_bytes()), Some(false));
        }
    }
}
