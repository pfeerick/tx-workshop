// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2025 rs_dfu contributors
// The restart tag and its meaning come from rs-dfu 0.7.4, which is under the MIT
// licence in ../LICENSE-rs-dfu.

//! The blocks of a UF2 file, as in <https://github.com/microsoft/uf2>. Each one
//! says by itself where its bytes go, so a file can fill several parts of a
//! radio's memory.

use std::ops::Range;

pub(crate) const BLOCK: usize = 512;
const HEADER: usize = 32;
/// The last bytes of a block, after its data, are a fixed number.
const DATA_END: usize = BLOCK - 4;

const FIRST_MAGIC: u32 = 0x0a32_4655;
const SECOND_MAGIC: u32 = 0x9e5d_5157;
const LAST_MAGIC: u32 = 0x0ab1_6f30;

const NOT_MAIN_MEMORY: u32 = 0x0000_0001;
const FILE_CONTAINER: u32 = 0x0000_1000;
const HAS_MD5: u32 = 0x0000_4000;
const HAS_TAGS: u32 = 0x0000_8000;

const VERSION: u32 = 0x9f_c7bc;
const DEVICE: u32 = 0x65_0d9d;
const SHA2: u32 = 0xb4_6db0;
/// Not in the UF2 specification: after the block is in memory, the radio has to
/// start again from the address in this tag.
const RESTART: u32 = 0xe6_0835;

/// What a block is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Goes into the radio's lasting memory.
    Memory,
    /// Goes into the radio's working memory. Then the radio starts again from
    /// this address.
    Restart(u32),
    /// Notes for programs. Nothing that a radio stores.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block<'a> {
    pub purpose: Purpose,
    pub address: u32,
    /// Where the bytes for the radio are in the block.
    pub data: Range<usize>,
    pub number: u32,
    pub total: u32,
    /// What it says that the firmware is for.
    pub device: Option<&'a str>,
    pub version: Option<&'a str>,
    /// Whether it has a checksum over more than itself.
    pub has_checksum: bool,
    /// Whether it is like the blocks in EdgeTX's own files: with a note of what it
    /// is for, and with bytes for the memory or a restart, but nothing else.
    pub is_usual: bool,
}

fn number(bytes: &[u8], at: usize) -> u32 {
    let mut four = [0; 4];
    four.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(four)
}

/// Whether a file starts like a UF2 file. [`Block::read`] says if it is a sound
/// one.
pub(crate) fn starts_like_uf2(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && number(bytes, 0) == FIRST_MAGIC && number(bytes, 4) == SECOND_MAGIC
}

impl<'a> Block<'a> {
    /// Reads one block, or says what is wrong with it.
    pub fn read(block: &'a [u8; BLOCK]) -> Result<Block<'a>, &'static str> {
        if !starts_like_uf2(block) || number(block, DATA_END) != LAST_MAGIC {
            return Err("it isn't a UF2 block");
        }
        let flags = number(block, 8);
        let address = number(block, 12);
        let length = number(block, 16) as usize;
        if length > DATA_END - HEADER {
            return Err("it is longer than it can be");
        }
        if !length.is_multiple_of(4) || !address.is_multiple_of(4) {
            return Err("its length or address isn't a multiple of 4");
        }
        if address.checked_add(length as u32).is_none() {
            return Err("it goes past the end of the memory");
        }
        let data = HEADER..HEADER + length;
        let mut read = Block {
            purpose: Purpose::Memory,
            address,
            data,
            number: number(block, 20),
            total: number(block, 24),
            device: None,
            version: None,
            has_checksum: flags & HAS_MD5 != 0,
            is_usual: false,
        };
        let mut restart = None;
        if flags & HAS_TAGS != 0 {
            for tag in tags(&block[read.data.end..DATA_END])? {
                let text = || std::str::from_utf8(tag.1).map_err(|_| "it has unreadable text");
                match tag.0 {
                    DEVICE => read.device = Some(text()?),
                    VERSION => read.version = Some(text()?),
                    SHA2 => read.has_checksum = true,
                    RESTART if tag.1.len() == 4 => restart = Some(number(tag.1, 0)),
                    RESTART => return Err("its restart address is damaged"),
                    _ => (),
                }
            }
        }
        let is_memory = flags & (NOT_MAIN_MEMORY | FILE_CONTAINER) == 0;
        read.purpose = match restart {
            Some(_) if is_memory => return Err("it is for the memory and for a restart"),
            Some(_) if flags & FILE_CONTAINER != 0 => return Err("it is a file and a restart"),
            Some(_) if length == 0 => return Err("it has nothing to restart with"),
            Some(address) => Purpose::Restart(address),
            None if is_memory => Purpose::Memory,
            None => Purpose::Other,
        };
        let has_usual_form = match read.purpose {
            Purpose::Memory => flags == HAS_TAGS && length == PIECE,
            Purpose::Restart(_) => flags == HAS_TAGS | NOT_MAIN_MEMORY,
            Purpose::Other => false,
        };
        read.is_usual = has_usual_form && read.device.is_some() && !read.has_checksum;
        Ok(read)
    }
}

/// The tags after a block's data, with their numbers.
fn tags(mut bytes: &[u8]) -> Result<Vec<(u32, &[u8])>, &'static str> {
    let mut tags = Vec::new();
    while bytes.len() >= 4 {
        let start = number(bytes, 0);
        if start == 0 {
            break;
        }
        // The length counts these four bytes, but not what fills it up to a
        // multiple of 4.
        let length = (start & 0xff) as usize;
        if !(4..=bytes.len()).contains(&length) {
            return Err("it has a damaged tag");
        }
        tags.push((start >> 8, &bytes[4..length]));
        bytes = &bytes[length.next_multiple_of(4).min(bytes.len())..];
    }
    Ok(tags)
}

/// How many bytes for the memory EdgeTX's files have in each block.
const PIECE: usize = 256;

/// Makes a file in the way that EdgeTX's are made. Each part has its address, its
/// bytes, and for a restart where the radio starts then. The last block of a part
/// is filled up like erased memory.
pub(crate) fn write(parts: &[(u32, &[u8], Option<u32>)], device: &str, version: &str) -> Vec<u8> {
    let total: usize = parts.iter().map(|part| part.1.len().div_ceil(PIECE)).sum();
    let mut file = Vec::with_capacity(total * BLOCK);
    let mut index = 0u32;
    for (start, bytes, restart) in parts {
        for (piece, bytes) in bytes.chunks(PIECE).enumerate() {
            let length = match restart {
                Some(_) => bytes.len(),
                None => PIECE,
            };
            let flags = HAS_TAGS | restart.map_or(0, |_| NOT_MAIN_MEMORY);
            let address = start + (piece * PIECE) as u32;
            let first = [FIRST_MAGIC, SECOND_MAGIC, flags, address];
            let second = [length as u32, index, total as u32, 0];
            let block = file.len();
            file.extend(first.into_iter().chain(second).flat_map(u32::to_le_bytes));
            file.extend_from_slice(bytes);
            file.resize(block + HEADER + length, 0xff);
            let mut tag = |kind: u32, content: &[u8]| {
                file.extend((kind << 8 | (content.len() + 4) as u32).to_le_bytes());
                file.extend_from_slice(content);
                file.resize(file.len().next_multiple_of(4), 0);
            };
            tag(DEVICE, device.as_bytes());
            tag(VERSION, version.as_bytes());
            if let Some(start) = restart {
                tag(RESTART, &start.to_le_bytes());
            }
            file.resize(block + DATA_END, 0);
            file.extend(LAST_MAGIC.to_le_bytes());
            index += 1;
        }
    }
    file
}
