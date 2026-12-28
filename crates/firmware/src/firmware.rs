// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::Range;

use crate::file::{FirmwareFile, Format, Part, Step};
use crate::names::{Name, find_all, has_start_picture, marked, names, start_of};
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
    /// Such as a copy of a radio's memory from while it had only a part of its
    /// firmware, with the rest of older firmware behind it.
    #[error("the firmware in it is incomplete, like after an update that was interrupted")]
    Incomplete,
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
    ///
    /// A `.bin` has no length or checksum, so this can't always tell when its end is
    /// missing. Files from a [`FirmwareStore`](crate::FirmwareStore) are complete.
    /// For others, show how large they are.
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
        // A radio's UF2 drive can write blocks that this library would leave out.
        if !file.has_only_usual_blocks() {
            return Err(Unsuitable::Damaged("it has other blocks than it should"));
        }
        let (bootloader, program) = split(&file, radio)?;
        if find_all(start_of(bootloader, 0..bootloader.len()), b"BOOT")
            .next()
            .is_none()
        {
            return Err(Unsuitable::NoBootloader);
        }
        let names = names(start_of(bootloader, 0..bootloader.len()));
        if names.is_empty() {
            return Err(Unsuitable::NoName);
        }
        found.extend(names.into_iter().map(|name| name.board));
        only_for(radio, found.iter().map(String::as_str))?;
        let version = check_program(program, radio, is_whole(&file, radio))?;
        Ok(Firmware {
            file,
            radio,
            version,
        })
    }

    /// Checks a copy that was read from a radio of this kind. That can also be
    /// firmware that isn't EdgeTX's, so it doesn't need to have EdgeTX's names. If
    /// it has some, they have to be this radio's.
    ///
    /// This refuses copies from after a write by this library that wasn't finished.
    /// After one by another program, or by the radio itself, it can miss that a part
    /// is missing or from another build with the same number.
    pub fn check_copy(file: FirmwareFile, radio: &'static Radio) -> Result<Firmware, Unsuitable> {
        if file.format() == Format::Bin && !is_whole(&file, radio) {
            return Err(Unsuitable::Damaged("it isn't the radio's whole memory"));
        }
        match Firmware::check(file.clone()) {
            Ok(firmware) => {
                only_for(radio, [firmware.radio.board])?;
                Ok(firmware)
            }
            Err(Unsuitable::NoName | Unsuitable::NoBootloader) if is_whole(&file, radio) => {
                let version = check_other_firmware(&file, radio)?;
                Ok(Firmware {
                    file,
                    radio,
                    version,
                })
            }
            error => error,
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

    /// Whether the radio that a copy was read from had this firmware. What the copy
    /// has after the end of the firmware doesn't matter.
    pub fn is_in(&self, copy: &FirmwareFile) -> bool {
        let mut copied = copy.steps();
        let is_in = self.file.steps().all(|step| match (step, copied.next()) {
            (Step::Write(part), Some(Step::Write(copy))) => {
                // A `.bin` doesn't say where it goes.
                let place = |part: &Part| part.address.unwrap_or(INTERNAL);
                place(part) == place(copy) && copy.bytes().starts_with(part.bytes())
            }
            (Step::Restart(restart), Some(Step::Restart(copy))) => restart == copy,
            _ => false,
        });
        is_in && copied.next().is_none()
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

/// Refuses names of other radios.
fn only_for<'a>(
    radio: &Radio,
    boards: impl IntoIterator<Item = &'a str>,
) -> Result<(), Unsuitable> {
    match boards.into_iter().find(|board| *board != radio.board) {
        Some(other) => Err(Unsuitable::Mixed(radio.board.to_owned(), other.to_owned())),
        None => Ok(()),
    }
}

/// Checks EdgeTX's firmware without its bootloader, and gives the version.
/// `is_copy` if older firmware can be behind it.
fn check_program(program: &[u8], radio: &Radio, is_copy: bool) -> Result<String, Unsuitable> {
    let names = names(start_of(program, 0..program.len()));
    if names.is_empty() {
        return Err(Unsuitable::NoName);
    }
    only_for(radio, names.iter().map(|name| &name.board[..]))?;
    // These are in the last part of the firmware.
    let mut ends: Vec<_> = marked(program, "FW").collect();
    if ends.is_empty() {
        return Err(Unsuitable::Damaged("its end is missing"));
    }
    if is_copy {
        ends.truncate(1);
    }
    only_for(
        radio,
        ends.iter().map(|text| text.trim_start_matches("edgetx-")),
    )?;
    if radio.has_start_picture() && !has_start_picture(program) {
        return Err(Unsuitable::Damaged("its start-up picture is missing"));
    }
    if !is_of_one_version(program) {
        return Err(Unsuitable::Incomplete);
    }
    version(program).ok_or(Unsuitable::NoName)
}

/// Checks firmware that isn't EdgeTX's, or only in part. Gives the version if the
/// firmware after the bootloader is EdgeTX's.
fn check_other_firmware(file: &FirmwareFile, radio: &Radio) -> Result<String, Unsuitable> {
    let (bootloader, program) = split(file, radio)?;
    let whole = INTERNAL..radio.firmware().end;
    let starts_in = |bytes: &[u8], place: &Range<u32>| {
        first_numbers(bytes).is_some_and(|[_, start, ..]| start & 1 != 0 && place.contains(&start))
    };
    if !starts_in(bootloader, &whole) {
        return Err(Unsuitable::Incomplete);
    }
    let name = first_name(bootloader);
    only_for(radio, name.iter().map(|name| &name.board[..]))?;
    if first_name(program).is_some() {
        return check_program(program, radio, true);
    }
    // EdgeTX's bootloader has to find something to start.
    if name.is_some() && !starts_in(program, &radio.firmware()) {
        return Err(Unsuitable::Incomplete);
    }
    Ok(String::new())
}

/// Whether the name at the start of firmware and the version near its end belong
/// together.
fn is_of_one_version(program: &[u8]) -> bool {
    let name = first_name(program);
    let number = name
        .as_ref()
        .and_then(|name| name.version.split(' ').next());
    let full = marked(program, "VERS").next();
    // The one at the start can leave out what follows the numbers.
    let number = number.map(|number| number.trim_start_matches('v').trim_end_matches('-'));
    match (number, full) {
        (Some(number), Some(full)) => full.trim_start_matches('v').starts_with(number),
        _ => false,
    }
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
