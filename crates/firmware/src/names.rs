// SPDX-License-Identifier: GPL-3.0-or-later

//! The names that EdgeTX puts in its firmware.

use std::ops::Range;

/// Where to look for the first name, from the start of the bootloader and from
/// the start of the firmware.
pub(crate) const NAME_IS_WITHIN: usize = 1024;

/// What a firmware or bootloader says that it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// The radio's short name, such as `gx12`.
    pub board: String,
    /// Such as `v2.12.6 (651ae129)`. The first one can leave out what follows the
    /// numbers.
    pub version: String,
}

/// Reads all names of the form `edgetx-gx12-3.0.0 (651ae129)`.
pub(crate) fn names(bytes: &[u8]) -> Vec<Name> {
    let starts = find_all(bytes, b"edgetx-");
    starts
        .filter_map(|start| {
            let text = &bytes[start..bytes.len().min(start + 128)];
            let end = text.iter().position(|b| !(b' '..=b'~').contains(b))?;
            parse(str::from_utf8(&text[..end]).ok()?)
        })
        .collect()
}

fn parse(text: &str) -> Option<Name> {
    let (board, version) = text.strip_prefix("edgetx-")?.split_once('-')?;
    let (number, commit) = version.split_once(" (")?;
    let is_board = |c: char| c.is_ascii_alphanumeric() || c == '+';
    let is_name = !board.is_empty()
        && board.chars().all(is_board)
        && !number.is_empty()
        && !number.contains(' ');
    let commit = commit.strip_suffix(')')?;
    let is_commit = commit.len() == 8 && commit.chars().all(|c| c.is_ascii_hexdigit());
    (is_name && is_commit).then(|| Name {
        board: board.to_owned(),
        version: version.to_owned(),
    })
}

/// What a marker such as `FW` or `VERS` says, each time that it is there.
pub(crate) fn marked<'a>(bytes: &'a [u8], marker: &str) -> impl Iterator<Item = &'a str> {
    let marker = [marker.as_bytes(), b"\x1f\x1b: "].concat();
    let starts: Vec<_> = find_all(bytes, &marker).collect();
    starts.into_iter().filter_map(move |start| {
        let text = &bytes[start + marker.len()..];
        let text = &text[..text.len().min(128)];
        let end = text.iter().position(|b| matches!(b, 0 | 0x1e))?;
        str::from_utf8(&text[..end]).ok()
    })
}

/// Whether there is a start-up picture with both ends, as in the firmware of all
/// radios without colour.
pub(crate) fn has_start_picture(program: &[u8]) -> bool {
    find_all(program, b"SPS\0").any(|start| {
        let rest = &program[start + 4..];
        let length = match rest {
            [128, 64, ..] => 1024,
            [212, 64, ..] => 3070,
            _ => return false,
        };
        rest[2..].get(length..length + 4) == Some(b"SPE\0")
    })
}

pub(crate) fn find_all<'a>(bytes: &'a [u8], what: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let windows = bytes.windows(what.len()).enumerate();
    windows.filter_map(move |(index, window)| (window == what).then_some(index))
}

/// The start of a place, as much of it as can hold the first name.
pub(crate) fn start_of(bytes: &[u8], place: Range<usize>) -> &[u8] {
    let end = place.end.min(bytes.len());
    let start = place.start.min(end);
    &bytes[start..end.min(start + NAME_IS_WITHIN)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boards(bytes: &[u8]) -> Vec<String> {
        names(bytes).into_iter().map(|name| name.board).collect()
    }

    #[test]
    fn reads_names() {
        let bytes = b"\x01edgetx-gx12-3.0.0 (651ae129)\0..edgetx-t15-v3.0.0-rc2 (651ae129)\n";
        let names = names(bytes);
        assert_eq!(names[0].board, "gx12");
        assert_eq!(names[0].version, "3.0.0 (651ae129)");
        assert_eq!(names[1].board, "t15");
        assert_eq!(names[1].version, "v3.0.0-rc2 (651ae129)");
        assert_eq!(
            boards(b"edgetx-x9d+2019-2.11.0- (01234567)\0"),
            ["x9d+2019"]
        );
    }

    #[test]
    fn ignores_texts_that_only_look_like_names() {
        for text in [
            "edgetx-user-manual/color-radios\0",
            "edgetx-gx12\0",
            "edgetx--3.0.0 (651ae129)\0",
            "edgetx-gx12- (651ae129)\0",
            "edgetx-gx12-3.0.0 (651ae12)\0",
            "edgetx-gx12-3.0.0 (651ae12z)\0",
            "edgetx-gx12-3.0.0 (651ae129) and more\0",
            // It is cut off.
            "edgetx-gx12-3.0.0 (651ae129)",
        ] {
            assert!(names(text.as_bytes()).is_empty(), "{text}");
        }
    }

    #[test]
    fn reads_markers() {
        let bytes = b"FW\x1f\x1b: edgetx-gx12\x1eVERS\x1f\x1b: v3.0.0-rc2 \"A\"\0VERS\x1f\x1b: cut";
        assert_eq!(marked(bytes, "FW").collect::<Vec<_>>(), ["edgetx-gx12"]);
        assert_eq!(
            marked(bytes, "VERS").collect::<Vec<_>>(),
            ["v3.0.0-rc2 \"A\""]
        );
        assert_eq!(marked(bytes, "DATE").count(), 0);
    }
}
