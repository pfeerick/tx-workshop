// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::ops::Range;

use crate::uf2::{self, BLOCK, Block, Purpose};

/// No radio has a memory this large.
const LARGEST: usize = 64 * 1024 * 1024;

/// Why a file can't be used as firmware.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BadFile {
    #[error("the file is empty")]
    Empty,
    #[error("the file is too large to be firmware")]
    TooLarge,
    /// A zip can hold the firmware for many radios.
    #[error("this is a zip. Unpack it first, and choose the file for your radio")]
    Zip,
    #[error("this isn't a .bin or .uf2 file with firmware")]
    OtherKind,
    #[error("the file is damaged or incomplete: {0}")]
    Damaged(String),
}

/// Why a file can't be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CannotReplace {
    #[error("the firmware doesn't have this place")]
    NoSuchPlace,
    #[error("the new bytes must be as many as the old ones")]
    OtherLength,
    /// It would no longer fit, and this library can't make it anew.
    #[error("the file has a checksum that TX Workshop can't renew")]
    HasChecksum,
}

/// The kind of file that firmware is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// The bytes of the memory, and nothing else.
    Bin,
    /// Blocks that each say where their bytes go.
    Uf2,
}

impl Format {
    /// The end of the file's name, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Bin => "bin",
            Format::Uf2 => "uf2",
        }
    }
}

/// Bytes that belong together in a radio's memory, without a gap.
#[derive(Clone, PartialEq, Eq)]
pub struct Part {
    /// Where they start. `None` if the file doesn't say, as a `.bin` doesn't.
    pub address: Option<u32>,
    bytes: Vec<u8>,
    /// Where they are in the file. Each piece follows the one before it.
    pieces: Vec<Range<usize>>,
}

impl Part {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Leaves out the bytes.
impl fmt::Debug for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Part")
            .field("address", &self.address.map(|a| format!("{a:#010x}")))
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// The radio has to start again before the parts that follow. After that, other
/// memory can be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Restart {
    /// Where these bytes go in the working memory first. They tell the program
    /// that starts then what to do.
    pub address: u32,
    pub bytes: Vec<u8>,
    /// Where the radio starts.
    pub start: u32,
}

/// What writing a file consists of, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step<'a> {
    Write(&'a Part),
    Restart(&'a Restart),
}

/// An opened firmware file. Saving it gives the same file, with only the changes
/// from [`replace`](FirmwareFile::replace).
#[derive(Clone, PartialEq, Eq)]
pub struct FirmwareFile {
    format: Format,
    file: Vec<u8>,
    parts: Vec<Part>,
    /// Each with the number of parts before it.
    restarts: Vec<(usize, Restart)>,
    device: Option<String>,
    version: Option<String>,
    has_checksum: bool,
    /// Whether every block is like those in EdgeTX's own files.
    has_only_usual_blocks: bool,
}

impl fmt::Debug for FirmwareFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FirmwareFile")
            .field("format", &self.format)
            .field("parts", &self.parts)
            .field("restarts", &self.restarts)
            .field("device", &self.device)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl FirmwareFile {
    /// Reads a `.bin` or `.uf2` file, whatever its name is.
    /// [`Firmware::check`](crate::Firmware::check) says whether it suits a radio.
    pub fn open(file: Vec<u8>) -> Result<FirmwareFile, BadFile> {
        if file.is_empty() {
            return Err(BadFile::Empty);
        }
        if file.len() > LARGEST {
            return Err(BadFile::TooLarge);
        }
        if uf2::starts_like_uf2(&file) {
            return FirmwareFile::open_uf2(file);
        }
        // Files that are easily mistaken for firmware.
        match file[..file.len().min(5)] {
            [b'P', b'K', 3, 4, ..] => return Err(BadFile::Zip),
            // Programs, texts with hexadecimal numbers, web pages and DfuSe.
            [0x7f, b'E', b'L', b'F', ..]
            | [b':' | b'<', ..]
            | [b'D', b'f', b'u', b'S', b'e', ..] => return Err(BadFile::OtherKind),
            _ => (),
        }
        Ok(FirmwareFile::from_memory(None, file))
    }

    /// Firmware that was read from one place in a radio's memory.
    pub(crate) fn from_radio(address: u32, bytes: Vec<u8>) -> FirmwareFile {
        FirmwareFile::from_memory(Some(address), bytes)
    }

    fn from_memory(address: Option<u32>, file: Vec<u8>) -> FirmwareFile {
        let whole = 0..file.len();
        FirmwareFile {
            format: Format::Bin,
            parts: vec![Part {
                address,
                bytes: file.clone(),
                pieces: vec![whole],
            }],
            file,
            restarts: Vec::new(),
            device: None,
            version: None,
            has_checksum: false,
            has_only_usual_blocks: true,
        }
    }

    fn open_uf2(file: Vec<u8>) -> Result<FirmwareFile, BadFile> {
        let (blocks, rest) = file.as_chunks::<BLOCK>();
        if !rest.is_empty() {
            return Err(BadFile::Damaged("the last block is incomplete".into()));
        }
        let mut parts: Vec<Part> = Vec::new();
        let mut restarts: Vec<(usize, Restart)> = Vec::new();
        let mut device = None;
        let mut version = None;
        let mut has_checksum = false;
        let mut has_only_usual_blocks = true;
        for (index, bytes) in blocks.iter().enumerate() {
            let wrong = |why: &str| BadFile::Damaged(format!("block {}: {why}", index + 1));
            let block = Block::read(bytes).map_err(wrong)?;
            if block.total as usize != blocks.len() {
                let why = format!(
                    "it should have {} blocks, not {}",
                    block.total,
                    blocks.len()
                );
                return Err(BadFile::Damaged(why));
            }
            if block.number as usize != index {
                return Err(wrong("it is in the wrong place"));
            }
            for (known, new) in [(&mut device, block.device), (&mut version, block.version)] {
                let new = new.map(str::to_owned);
                if known.is_some() && new.is_some() && *known != new {
                    return Err(wrong("it belongs to other firmware"));
                }
                *known = known.take().or(new);
            }
            has_checksum |= block.has_checksum;
            has_only_usual_blocks &= block.is_usual;
            let data = &bytes[block.data.clone()];
            let place = index * BLOCK + block.data.start..index * BLOCK + block.data.end;
            match block.purpose {
                Purpose::Other => (),
                Purpose::Memory if data.is_empty() => (),
                Purpose::Restart(start) => {
                    let restart = Restart {
                        address: block.address,
                        bytes: data.to_vec(),
                        start,
                    };
                    restarts.push((parts.len(), restart));
                }
                Purpose::Memory => {
                    // Parts from before a restart are complete.
                    let first = restarts.last().map_or(0, |(before, _)| *before);
                    match parts[first..].last_mut() {
                        Some(part) if part.end() == Some(block.address) => {
                            part.bytes.extend_from_slice(data);
                            part.pieces.push(place);
                        }
                        _ => parts.push(Part {
                            address: Some(block.address),
                            bytes: data.to_vec(),
                            pieces: vec![place],
                        }),
                    }
                }
            }
        }
        let file = FirmwareFile {
            format: Format::Uf2,
            file,
            parts,
            restarts,
            device,
            version,
            has_checksum,
            has_only_usual_blocks,
        };
        if file.parts.is_empty() {
            return Err(BadFile::Damaged("it has nothing for the memory".into()));
        }
        if file.stages().any(overlap) {
            let why = "two parts are for the same place".into();
            return Err(BadFile::Damaged(why));
        }
        Ok(file)
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// What the file says that it is for, in its own words. A `.bin` says
    /// nothing here.
    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// The version, as the file says it. A `.bin` says nothing here.
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    pub(crate) fn has_only_usual_blocks(&self) -> bool {
        self.has_only_usual_blocks
    }

    /// Never empty. A `.bin` has one part.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The parts, and the restarts between them.
    pub(crate) fn steps(&self) -> impl Iterator<Item = Step<'_>> {
        let mut restarts = self.restarts.iter().peekable();
        let mut parts = self.parts.iter().enumerate().peekable();
        std::iter::from_fn(move || {
            let next = parts.peek().map_or(self.parts.len(), |(index, _)| *index);
            if let Some((_, restart)) = restarts.next_if(|(before, _)| *before <= next) {
                return Some(Step::Restart(restart));
            }
            parts.next().map(|(_, part)| Step::Write(part))
        })
    }

    /// The parts that are written without a restart between them.
    fn stages(&self) -> impl Iterator<Item = &[Part]> {
        let ends = (self.restarts.iter().map(|(before, _)| *before)).chain([self.parts.len()]);
        ends.scan(0, |start, end| {
            Some(&self.parts[std::mem::replace(start, end)..end])
        })
    }

    /// Puts other bytes at a place in a part, such as another picture. Everything
    /// else stays as it is.
    pub fn replace(
        &mut self,
        part: usize,
        place: Range<usize>,
        new: &[u8],
    ) -> Result<(), CannotReplace> {
        let part = (self.parts.get_mut(part)).ok_or(CannotReplace::NoSuchPlace)?;
        let old = (part.bytes.get_mut(place.clone())).ok_or(CannotReplace::NoSuchPlace)?;
        if old.len() != new.len() {
            return Err(CannotReplace::OtherLength);
        }
        if old == new {
            return Ok(());
        }
        if self.has_checksum {
            return Err(CannotReplace::HasChecksum);
        }
        old.copy_from_slice(new);
        let mut piece_start = 0;
        for piece in &part.pieces {
            let piece_end = piece_start + piece.len();
            let (start, end) = (place.start.max(piece_start), place.end.min(piece_end));
            if start < end {
                let in_file = piece.start + start - piece_start..piece.start + end - piece_start;
                self.file[in_file].copy_from_slice(&part.bytes[start..end]);
            }
            piece_start = piece_end;
        }
        Ok(())
    }

    /// The whole file, to save it. In the format that it was opened in.
    pub fn to_bytes(&self) -> &[u8] {
        &self.file
    }
}

impl Part {
    fn end(&self) -> Option<u32> {
        self.address?.checked_add(self.bytes.len() as u32)
    }
}

fn overlap(parts: &[Part]) -> bool {
    let mut places: Vec<_> = (parts.iter())
        .filter_map(|part| Some((part.address?, part.end()?)))
        .collect();
    places.sort_unstable();
    places.windows(2).any(|pair| pair[1].0 < pair[0].1)
}

#[cfg(test)]
mod tests;
