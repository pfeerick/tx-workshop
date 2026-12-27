// SPDX-License-Identifier: GPL-3.0-or-later

//! The `checksum` in the first line of `radio.yml`. How it is made was worked out
//! from files that the simulated radios saved.

const FIRST: &[u8] = b"checksum: ";

/// Whether the first line has the checksum of everything after it. `None` if it
/// has none.
pub(crate) fn fits(file: &[u8]) -> Option<bool> {
    let end = file.iter().position(|b| *b == b'\n').unwrap_or(file.len());
    let (line, rest) = file.split_at(end);
    let number = line.strip_prefix(FIRST)?.trim_ascii();
    let number = str::from_utf8(number).ok()?.parse().ok();
    Some(number == Some(checksum(rest.get(1..).unwrap_or_default())))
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
    }
}
