// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::Range;

use crate::file::{FirmwareFile, Format, Step};
use crate::names::{Name, find_all, marked, names, start_of};
use crate::radio::{EXTERNAL, INTERNAL, Radio};
use crate::uf2;

/// What the bootloader of an STM32H7 radio looks for when it starts. It then
/// lets the separate memory chip be written over DFU.
pub(crate) const STAY_IN_DFU: &[u8; 4] = b"BDFU";
/// Where it looks for that, in the working memory.
pub(crate) const MESSAGE_PLACE: u32 = 0x2001_fffc;
const WORKING_MEMORY: Range<u32> = 0x2000_0000..0x2002_0000;

/// Why a file must not be written to a radio.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unsuitable {
    #[error("the file doesn't say which radio it is for, so it isn't complete EdgeTX firmware")]
    NoName,
    /// The names in it differ.
    #[error("the file has parts for different radios: {0} and {1}")]
    Mixed(String, String),
    #[error("TX Workshop doesn't know the radio that this file is for: {0}")]
    UnknownRadio(String),
    /// The old v12 has a `.bin`, and the new one with the same name a `.uf2`.
    #[error("firmware for the {board} comes as a .{} file, not as a .{}. This one is for an older radio with the same name, or it was changed", expected.extension(), found.extension())]
    OtherKind {
        board: &'static str,
        expected: Format,
        found: Format,
    },
    #[error("the file is larger than the radio's memory")]
    TooLarge,
    /// The radio's bootloader menu writes such files, but over DFU they would leave
    /// the radio without a bootloader.
    #[error("the file has no bootloader")]
    NoBootloader,
    #[error("the file is damaged or incomplete: {0}")]
    Damaged(&'static str),
}

/// A firmware file that was checked, and the radio that it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Firmware {
    file: FirmwareFile,
    radio: &'static Radio,
    version: String,
}

impl Firmware {
    /// Finds out which radio a file is for. Refuses files with anything that a
    /// release of EdgeTX wouldn't have.
    pub fn check(file: FirmwareFile) -> Result<Firmware, Unsuitable> {
        let mut found = Vec::new();
        if let Some(device) = file.device() {
            found.push(device.to_owned());
        }
        let first = file.parts()[0].bytes();
        found.extend(
            names(start_of(first, 0..first.len()))
                .into_iter()
                .map(|name| name.board),
        );
        let board = found.first().ok_or(Unsuitable::NoName)?;
        let Some(radio) = Radio::for_board(board) else {
            return Err(Unsuitable::UnknownRadio(board.clone()));
        };
        if file.format() != radio.format() {
            return Err(Unsuitable::OtherKind {
                board: radio.board,
                expected: radio.format(),
                found: file.format(),
            });
        }
        let (bootloader, program) = split(&file, radio)?;
        if find_all(start_of(bootloader, 0..bootloader.len()), b"BOOT")
            .next()
            .is_none()
        {
            return Err(Unsuitable::NoBootloader);
        }
        for part in [bootloader, program] {
            let names = names(start_of(part, 0..part.len()));
            if names.is_empty() {
                return Err(Unsuitable::NoName);
            }
            found.extend(names.into_iter().map(|name| name.board));
        }
        // This one is near the end, so it shows that the file isn't cut off.
        let mut ends: Vec<_> = marked(program, "FW").collect();
        if ends.is_empty() {
            return Err(Unsuitable::Damaged("its end is missing"));
        }
        // A copy of the whole memory can have the end of older firmware after it.
        if is_whole(&file, radio) {
            ends.truncate(1);
        }
        found.extend(
            ends.iter()
                .map(|text| text.trim_start_matches("edgetx-").to_owned()),
        );
        if let Some(other) = found.iter().find(|board| *board != radio.board) {
            return Err(Unsuitable::Mixed(radio.board.to_owned(), other.clone()));
        }
        let version = version(program).ok_or(Unsuitable::NoName)?;
        Ok(Firmware {
            file,
            radio,
            version,
        })
    }

    /// Checks a copy that was read from a radio of this kind. That can also be
    /// firmware that isn't EdgeTX's, so it doesn't need to have EdgeTX's names. If
    /// it has some, they have to be this radio's.
    pub fn check_copy(file: FirmwareFile, radio: &'static Radio) -> Result<Firmware, Unsuitable> {
        let start = first_numbers(file.parts()[0].bytes());
        let whole = INTERNAL..radio.firmware().end;
        let starts = |[_, start, ..]: [u32; 4]| start & 1 != 0 && whole.contains(&start);
        let could_run = is_whole(&file, radio) && start.is_some_and(starts);
        match Firmware::check(file.clone()) {
            Ok(firmware) if firmware.radio != radio => {
                let found = firmware.radio.board.to_owned();
                Err(Unsuitable::Mixed(radio.board.to_owned(), found))
            }
            Err(Unsuitable::NoName) if could_run => Ok(Firmware {
                file,
                radio,
                version: String::new(),
            }),
            result => result,
        }
    }

    /// The radio that it is for.
    ///
    /// Two kinds of x9e have the same name, and older releases have a separate
    /// file, `x9e-hall`, for the one with hall sticks. Nothing inside the files
    /// tells which it is, so ask the person.
    pub fn radio(&self) -> &'static Radio {
        self.radio
    }

    /// Such as `v3.0.0-rc2 (651ae129)`. Empty for a copy of other firmware.
    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn file(&self) -> &FirmwareFile {
        &self.file
    }

    /// The bootloader and the firmware after it, or for an STM32H7 radio only the
    /// bootloader.
    pub(crate) fn internal(&self) -> &[u8] {
        self.file.parts()[0].bytes()
    }

    /// What goes to the separate memory chip of an STM32H7 radio.
    pub(crate) fn external(&self) -> Option<&[u8]> {
        self.file.parts().get(1).map(|part| part.bytes())
    }

    /// Where its bootloader looks for [`STAY_IN_DFU`].
    pub(crate) fn message_place(&self) -> u32 {
        let mut steps = self.file.steps();
        let place = steps.find_map(|step| match step {
            Step::Restart(restart) => Some(restart.address),
            Step::Write(_) => None,
        });
        place.unwrap_or(MESSAGE_PLACE)
    }

    /// Whether another file puts the same in the radio's memory.
    pub fn is_same_as(&self, other: &FirmwareFile) -> bool {
        self.file.steps().eq(other.steps())
    }

    /// Puts together what was read from an STM32H7 radio, as in EdgeTX's own files.
    pub(crate) fn uf2(
        radio: &'static Radio,
        bootloader: &[u8],
        program: &[u8],
    ) -> Result<Firmware, Unsuitable> {
        let name = first_name(program).ok_or(Unsuitable::NoName)?;
        let version = format!("edgetx-{}", name.version);
        let file = uf2::write(
            &[
                (INTERNAL, bootloader, None),
                (MESSAGE_PLACE, STAY_IN_DFU, Some(INTERNAL)),
                (EXTERNAL, program, None),
            ],
            radio.board,
            &version,
        );
        let damaged = |_| Unsuitable::Damaged("it can't be put together");
        Firmware::check(FirmwareFile::open(file).map_err(damaged)?)
    }
}

/// The first name in a bootloader or firmware.
pub(crate) fn first_name(bytes: &[u8]) -> Option<Name> {
    names(start_of(bytes, 0..bytes.len())).into_iter().next()
}

fn version(program: &[u8]) -> Option<String> {
    let name = first_name(program)?;
    // The name can leave out what follows the numbers.
    let full = marked(program, "VERS").next();
    let full = full.and_then(|text| text.split([' ', '"']).next());
    let (number, commit) = name.version.split_once(' ')?;
    Some(format!("{} {commit}", full.unwrap_or(number)))
}

fn is_whole(file: &FirmwareFile, radio: &Radio) -> bool {
    let whole = INTERNAL..radio.firmware().end;
    file.format() == Format::Bin && file.to_bytes().len() == whole.len()
}

/// The bootloader and the firmware in a file, if they are where they belong.
fn split<'a>(file: &'a FirmwareFile, radio: &Radio) -> Result<(&'a [u8], &'a [u8]), Unsuitable> {
    let bootloader = radio.bootloader();
    let steps: Vec<_> = file.steps().collect();
    if radio.format() == Format::Bin {
        let bytes = file.to_bytes();
        if bytes.len() > (INTERNAL..radio.firmware().end).len() {
            return Err(Unsuitable::TooLarge);
        }
        let parts = bytes.split_at_checked(bootloader.len());
        return parts.ok_or(Unsuitable::Damaged("it is too short"));
    }
    let [
        Step::Write(first),
        Step::Restart(restart),
        Step::Write(second),
    ] = steps[..]
    else {
        return Err(Unsuitable::Damaged("it has other parts than it should"));
    };
    if first.address != Some(bootloader.start) || first.bytes().len() != bootloader.len() {
        return Err(Unsuitable::Damaged("its bootloader has another place"));
    }
    if !WORKING_MEMORY.contains(&restart.address)
        || restart.bytes != STAY_IN_DFU
        || restart.start != bootloader.start
    {
        return Err(Unsuitable::Damaged("it restarts the radio in another way"));
    }
    if second.address != Some(radio.firmware().start) {
        return Err(Unsuitable::Damaged("its firmware has another place"));
    }
    if second.bytes().len() > radio.firmware().len() {
        return Err(Unsuitable::TooLarge);
    }
    // The last block is filled up.
    let length = external_length(second.bytes());
    if length.is_none_or(|length| length.next_multiple_of(256) != second.bytes().len()) {
        return Err(Unsuitable::Damaged("its firmware has another length"));
    }
    Ok((first.bytes(), second.bytes()))
}

fn first_numbers(bytes: &[u8]) -> Option<[u32; 4]> {
    let numbers = bytes.first_chunk::<16>()?.as_chunks::<4>().0;
    Some([0, 1, 2, 3].map(|index| u32::from_le_bytes(numbers[index])))
}

/// How long the firmware in the separate memory chip says that it is, if that
/// makes sense.
pub(crate) fn external_length(bytes: &[u8]) -> Option<usize> {
    let [_, start, length, _] = first_numbers(bytes)?;
    let largest: Range<u32> = Radio::for_board("tx15")?.firmware();
    let is_sound = length > 16
        && length as usize <= largest.len()
        && (EXTERNAL..EXTERNAL + length).contains(&(start & !1));
    is_sound.then_some(length as usize)
}

#[cfg(test)]
mod tests;
