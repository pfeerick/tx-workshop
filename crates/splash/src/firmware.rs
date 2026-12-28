// SPDX-License-Identifier: GPL-3.0-or-later

//! The start-up picture as a part of the firmware.
//!
//! All of this comes from the specification, under "Start-up picture on bw
//! radios".

use std::ops::Range;

use tx_workshop_firmware::{CannotReplace, FirmwareFile, Part};

use crate::picture::{Format, Picture};

const START: &[u8] = b"SPS\0";
const END: &[u8] = b"SPE\0";
/// How many bytes there are for a picture with greys, which is compressed.
const ROOM_WITH_GREYS: usize = 3_070;

/// Why the picture in a firmware file can't be read or replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotFound {
    #[error("there is no start-up picture in this firmware that TX Workshop can change")]
    None,
    /// A copy of a radio's memory can have a part of older firmware at its end.
    #[error(
        "this firmware has more than one start-up picture, perhaps from an older version. \
         Use a file that was downloaded instead"
    )]
    Several,
    #[error("the start-up picture in this firmware is for a radio with another screen")]
    OtherScreen,
    #[error("the start-up picture in this firmware is damaged")]
    Damaged,
}

/// Why a picture can't be in a firmware file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CannotStore {
    /// Only pictures for radios with greys can be too large, because their size
    /// depends on what is on them.
    #[error(
        "the picture has too much detail: it needs {needed} bytes, and there is room for {room}. \
         Use fewer greys, or larger areas of one shade"
    )]
    TooLarge { needed: usize, room: usize },
    /// By chance, it looks like the start or the end of a picture.
    #[error("this picture can't be told from the rest of the firmware. Change some of its dots")]
    LooksLikeMark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CannotWrite {
    #[error(transparent)]
    NotFound(#[from] NotFound),
    #[error(transparent)]
    CannotStore(#[from] CannotStore),
    #[error(transparent)]
    CannotReplace(#[from] CannotReplace),
}

/// Reads the start-up picture of a radio from its firmware.
///
/// Check first that the file is for this radio: this only checks that it has
/// one picture of the right size.
pub fn read_picture(file: &FirmwareFile, format: Format) -> Result<Picture, NotFound> {
    find(file, format).map(|(_, _, picture)| picture)
}

/// Puts a picture in the place of the one in the firmware. Nothing else in the
/// file changes. If this fails, nothing does.
pub fn write_picture(file: &mut FirmwareFile, picture: &Picture) -> Result<(), CannotWrite> {
    let stored = picture.to_stored()?;
    let (part, place, _) = find(file, picture.format())?;
    file.replace(part, place, &stored)?;
    Ok(())
}

/// The number of the part that has the picture, and where in it the picture is,
/// without the marks and the size around it.
fn find(file: &FirmwareFile, format: Format) -> Result<(usize, Range<usize>, Picture), NotFound> {
    let parts = file.parts().iter().map(Part::bytes).enumerate();
    let mut starts = parts.flat_map(|(number, bytes)| {
        let windows = bytes.windows(START.len()).enumerate();
        let starts = windows.filter(|(_, window)| *window == START);
        starts.map(move |(start, _)| (number, bytes, start + START.len()))
    });
    let (number, bytes, size) = starts.next().ok_or(NotFound::None)?;
    if starts.next().is_some() {
        return Err(NotFound::Several);
    }
    let start = size + 2;
    let [width, height] = bytes.get(size..start).ok_or(NotFound::None)? else {
        return Err(NotFound::None);
    };
    if (u32::from(*width), u32::from(*height)) != (format.width, format.height) {
        return Err(NotFound::OtherScreen);
    }
    let place = start..start + room(format);
    match bytes.get(place.end..place.end + END.len()) {
        Some(END) => {}
        _ => return Err(NotFound::None),
    }
    let picture = Picture::from_stored(format, &bytes[place.clone()]).ok_or(NotFound::Damaged)?;
    Ok((number, place, picture))
}

/// How many bytes there are for a picture.
fn room(format: Format) -> usize {
    match format.has_greys() {
        true => ROOM_WITH_GREYS,
        false => format.dots() / 8,
    }
}

impl Picture {
    /// Whether it can be in a firmware file. Fast enough to ask after each
    /// change, so that a person sees at once when it gets too large.
    pub fn check(&self) -> Result<(), CannotStore> {
        self.to_stored().map(|_| ())
    }

    /// The bytes that the firmware has for it, with zeros at the end if it
    /// needs fewer.
    fn to_stored(&self) -> Result<Vec<u8>, CannotStore> {
        let format = self.format();
        let mut bytes = self.packed();
        if format.has_greys() {
            bytes = compress(&bytes);
        }
        let room = room(format);
        if bytes.len() > room {
            return Err(CannotStore::TooLarge {
                needed: bytes.len(),
                room,
            });
        }
        bytes.resize(room, 0);
        // It couldn't be found again.
        let mut windows = bytes.windows(START.len());
        if windows.any(|window| window == START || window == END) {
            return Err(CannotStore::LooksLikeMark);
        }
        Ok(bytes)
    }

    fn from_stored(format: Format, bytes: &[u8]) -> Option<Picture> {
        match format.has_greys() {
            true => Picture::from_packed(format, &decompress(bytes, format.dots() / 2)?),
            false => Picture::from_packed(format, bytes),
        }
    }

    /// Each byte has some dots that are above one another, with the highest in
    /// its lowest bits. The bytes go from left to right, and then down.
    fn packed(&self) -> Vec<u8> {
        let Format { width, height, .. } = self.format();
        let (bits, in_byte) = self.format().packing();
        let mut bytes = Vec::new();
        for top in (0..height).step_by(in_byte as usize) {
            for x in 0..width {
                let dots = (0..in_byte).map(|below| {
                    let dot = self.dot(x as i32, (top + below) as i32);
                    dot.unwrap_or(0) << (below * bits)
                });
                bytes.push(dots.fold(0, |byte, dot| byte | dot));
            }
        }
        bytes
    }

    fn from_packed(format: Format, bytes: &[u8]) -> Option<Picture> {
        let (bits, in_byte) = format.packing();
        let mut picture = Picture::new(format);
        for y in 0..format.height {
            for x in 0..format.width {
                let byte = bytes.get((y / in_byte * format.width + x) as usize)?;
                let dot = (byte >> (y % in_byte * bits)) & format.black;
                picture.set_dot(x as i32, y as i32, dot);
            }
        }
        Some(picture)
    }
}

impl Format {
    /// The bits of a dot, and the dots in a byte.
    fn packing(self) -> (u32, u32) {
        let bits = if self.has_greys() { 4 } else { 1 };
        (bits, 8 / bits)
    }
}

/// Writes two equal bytes as these two and how many more of them follow.
fn compress(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while let [byte, after @ ..] = rest {
        out.push(*byte);
        rest = after;
        if let [next, after @ ..] = rest
            && next == byte
        {
            let more = after.iter().take(255).take_while(|next| *next == byte);
            let more = more.count();
            out.extend([*byte, more as u8]);
            rest = &after[more..];
        }
    }
    out
}

/// The opposite of [`compress`]. What comes after `length` bytes is only there
/// to fill the room. `None` if the bytes aren't right.
fn decompress(bytes: &[u8], length: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(length);
    let mut rest = bytes.iter();
    while out.len() < length {
        let byte = *rest.next()?;
        out.push(byte);
        if out.len() < length && rest.as_slice().first() == Some(&byte) {
            rest.next();
            out.push(byte);
            let more = usize::from(*rest.next()?);
            out.extend(std::iter::repeat_n(byte, more));
        }
    }
    (out.len() == length).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Format = Format {
        width: 128,
        height: 64,
        black: 1,
    };
    const GREYS: Format = Format {
        width: 212,
        height: 64,
        black: 15,
    };

    fn picture(format: Format, dot: impl Fn(i32, i32) -> u8) -> Picture {
        let mut picture = Picture::new(format);
        for y in 0..format.height as i32 {
            for x in 0..format.width as i32 {
                picture.set_dot(x, y, dot(x, y));
            }
        }
        picture
    }

    /// Not really random, but without a pattern.
    fn noise(x: i32, y: i32) -> u32 {
        let mut value = (x * 7919 + y * 104_729 + 1) as u32;
        for _ in 0..3 {
            value ^= value << 13;
            value ^= value >> 17;
            value ^= value << 5;
        }
        value >> 8
    }

    /// Bytes that belong to no radio, with what is around a picture as the
    /// specification has it.
    fn firmware(format: Format, stored: &[u8]) -> Vec<u8> {
        let other = |count| (0..count).map(|index| noise(index, 99) as u8);
        let mut bytes: Vec<u8> = other(5_001).collect();
        bytes.extend(START);
        bytes.extend([format.width as u8, format.height as u8]);
        bytes.extend(stored);
        bytes.extend(END);
        bytes.extend(other(3_000));
        bytes
    }

    fn open(bytes: &[u8]) -> FirmwareFile {
        FirmwareFile::open(bytes.to_vec()).unwrap()
    }

    #[test]
    fn dots_are_where_the_specification_says() {
        // The byte is (y / 8) * 128 + x, and the bit is y % 8.
        let stored = picture(PLAIN, |x, y| u8::from((x, y) == (5, 19))).to_stored();
        let mut expected = vec![0; 1_024];
        expected[2 * 128 + 5] = 1 << 3;
        assert_eq!(stored, Ok(expected));
        // The byte is (y / 2) * 212 + x, and the low half has the upper dot.
        let greys = picture(GREYS, |x, y| match (x, y) {
            (7, 10) => 3,
            (7, 11) => 12,
            _ => 0,
        });
        let packed = greys.packed();
        assert_eq!(packed.len(), 6_784);
        assert_eq!(packed[5 * 212 + 7], 0xC3);
        assert_eq!(packed.iter().filter(|byte| **byte != 0).count(), 1);
    }

    #[test]
    fn compresses_as_the_specification_says() {
        assert_eq!(compress(&[7, 7, 7, 7, 9]), [7, 7, 2, 9]);
        assert_eq!(compress(&[7, 7]), [7, 7, 0]);
        assert_eq!(compress(&[7]), [7]);
        assert_eq!(compress(&[5; 257]), [5, 5, 255]);
        assert_eq!(compress(&[5; 258]), [5, 5, 255, 5]);
        assert_eq!(compress(&[5; 260]), [5, 5, 255, 5, 5, 1]);
        assert_eq!(compress(&Picture::new(GREYS).packed()).len(), 81);
        assert_eq!(Picture::new(GREYS).to_stored().unwrap().len(), 3_070);
    }

    #[test]
    fn decompresses_only_what_is_right() {
        for length in [1, 2, 3, 256, 257, 258, 259, 514, 515, 600] {
            for run in [1, 2, 3, 200, 600] {
                let bytes: Vec<_> = (0..length).map(|index| (index / run) as u8).collect();
                let mut short = compress(&bytes);
                assert_eq!(decompress(&short, length).as_ref(), Some(&bytes));
                short.extend([0; 9]);
                assert_eq!(decompress(&short, length), Some(bytes));
            }
        }
        // It ends too early, or goes on for too long.
        assert_eq!(decompress(&[], 1), None);
        assert_eq!(decompress(&[7, 7], 3), None);
        assert_eq!(decompress(&[7, 7, 2], 5), None);
        assert_eq!(decompress(&[7, 7, 2], 3), None);
    }

    #[test]
    fn only_the_picture_changes() {
        for (format, room) in [(PLAIN, 1_024), (GREYS, 3_070)] {
            let shade = |on: bool| if on { format.black } else { 0 };
            let old = picture(format, |x, y| shade(x / 9 % 2 == y / 5 % 2));
            let new = picture(format, |x, y| {
                shade((x - 60).pow(2) + (y - 30).pow(2) < 700) / 3
            });
            let before = firmware(format, &old.to_stored().unwrap());
            let mut file = open(&before);
            assert_eq!(read_picture(&file, format), Ok(old.clone()));

            write_picture(&mut file, &new).unwrap();
            assert_eq!(read_picture(&file, format), Ok(new.clone()));
            let after = file.to_bytes();
            let place = 5_007..5_007 + room;
            assert_eq!(after.len(), before.len());
            assert_eq!(after[..place.start], before[..place.start]);
            assert_eq!(after[place.end..], before[place.end..]);
            assert_eq!(after[place], new.to_stored().unwrap());
            // Another program may leave something behind a shorter picture.
            if format.has_greys() {
                let mut file = before.clone();
                file[5_006 + room] = 9;
                assert_eq!(read_picture(&open(&file), format), Ok(old.clone()));
            }

            write_picture(&mut file, &old).unwrap();
            assert_eq!(file.to_bytes(), before);
        }
    }

    #[test]
    fn any_picture_without_greys_fits() {
        for seed in 0..20 {
            let own = picture(PLAIN, |x, y| (noise(x + 500 * seed, y) & 1) as u8);
            let mut file = open(&firmware(PLAIN, &[0; 1_024]));
            write_picture(&mut file, &own).unwrap();
            assert_eq!(read_picture(&file, PLAIN), Ok(own));
        }
    }

    #[test]
    fn too_much_detail_is_refused() {
        let own = picture(GREYS, |x, y| (noise(x, y) & 15) as u8);
        let Err(CannotStore::TooLarge {
            needed,
            room: 3_070,
        }) = own.check()
        else {
            panic!("it can't fit");
        };
        assert!(needed > 6_000);
        let before = firmware(GREYS, &Picture::new(GREYS).to_stored().unwrap());
        let mut file = open(&before);
        assert_eq!(
            write_picture(&mut file, &own),
            Err(own.check().unwrap_err().into())
        );
        assert_eq!(file.to_bytes(), before);
        // As much as there is room for.
        let part = |dots| {
            picture(GREYS, |x, y| {
                if y * 212 + x < dots {
                    own_dot(&own, x, y)
                } else {
                    0
                }
            })
        };
        let most = (0..212 * 64)
            .rev()
            .step_by(106)
            .map(part)
            .find(|own| own.check().is_ok());
        write_picture(&mut file, &most.unwrap()).unwrap();
    }

    fn own_dot(picture: &Picture, x: i32, y: i32) -> u8 {
        picture.dot(x, y).unwrap()
    }

    #[test]
    fn uncertain_places_are_refused() {
        let stored = Picture::new(PLAIN).to_stored().unwrap();
        let good = firmware(PLAIN, &stored);
        let read = |bytes: &[u8], format| read_picture(&open(bytes), format).map(|_| ());
        assert_eq!(read(&good, PLAIN), Ok(()));
        assert_eq!(read(&good, GREYS), Err(NotFound::OtherScreen));

        let without_marks = [&good[..5_000], &good[5_010..]].concat();
        assert_eq!(read(&without_marks, PLAIN), Err(NotFound::None));
        assert_eq!(
            read(&[&good[..], &good[..]].concat(), PLAIN),
            Err(NotFound::Several)
        );
        // Also if the second one can't be a picture.
        assert_eq!(
            read(&[&good[..], START].concat(), PLAIN),
            Err(NotFound::Several)
        );
        // The end is missing, or not where it should be.
        for length in 5_001..=5_007 + 1_024 + 3 {
            assert_eq!(
                read(&good[..length], PLAIN),
                Err(NotFound::None),
                "{length}"
            );
        }
        for shift in [&stored[1..], &[&stored[..], &[0]].concat()] {
            assert_eq!(read(&firmware(PLAIN, shift), PLAIN), Err(NotFound::None));
        }
        // What is there isn't compressed as it should be.
        let damaged = firmware(GREYS, &[0xFF; 3_070]);
        assert_eq!(read(&damaged, GREYS), Err(NotFound::Damaged));

        let mut file = open(&without_marks);
        assert_eq!(
            write_picture(&mut file, &Picture::new(PLAIN)),
            Err(NotFound::None.into())
        );
        assert_eq!(file.to_bytes(), without_marks);
    }

    #[test]
    fn a_picture_that_looks_like_a_mark_is_refused() {
        for mark in [START, END] {
            for (place, fits) in [(0, false), (77, false), (1_020, false), (1_021, true)] {
                let mut bytes = vec![0; 1_024];
                let part = mark.len().min(1_024 - place);
                bytes[place..place + part].copy_from_slice(&mark[..part]);
                let own = Picture::from_packed(PLAIN, &bytes).unwrap();
                let expected = if fits {
                    Ok(())
                } else {
                    Err(CannotStore::LooksLikeMark)
                };
                assert_eq!(own.check(), expected, "{place}");
            }
        }
    }

    /// No radio with such a picture has them now, but the file may be one.
    #[test]
    fn finds_the_picture_in_files_with_parts() {
        let own = picture(PLAIN, |x, y| u8::from(x > y));
        let mut bytes = firmware(PLAIN, &own.to_stored().unwrap());
        bytes.resize(bytes.len().next_multiple_of(256), 0);
        let blocks = [(0x0800_0000_u32, vec![0; 512]), (0x0900_0000, bytes)];
        let blocks: Vec<_> = blocks
            .iter()
            .flat_map(|(address, bytes)| {
                let blocks = bytes.chunks(256).enumerate();
                blocks.map(move |(number, bytes)| (address + 256 * number as u32, bytes))
            })
            .collect();
        let mut file = Vec::new();
        for (number, (address, bytes)) in blocks.iter().enumerate() {
            let [length, number, all] = [bytes.len(), number, blocks.len()].map(|n| n as u32);
            let head = [
                0x0A32_4655,
                0x9E5D_5157,
                0,
                *address,
                length,
                number,
                all,
                0,
            ];
            file.extend(head.into_iter().flat_map(u32::to_le_bytes));
            file.extend(*bytes);
            file.resize(file.len().next_multiple_of(512) - 4, 0);
            file.extend(0x0AB1_6F30_u32.to_le_bytes());
        }
        let mut file = open(&file);
        assert_eq!(file.parts().len(), 2);
        assert_eq!(read_picture(&file, PLAIN).as_ref(), Ok(&own));
        write_picture(&mut file, &Picture::new(PLAIN)).unwrap();
        let again = open(file.to_bytes());
        assert_eq!(read_picture(&again, PLAIN), Ok(Picture::new(PLAIN)));
    }
}
