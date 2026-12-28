// SPDX-License-Identifier: GPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2025 rs_dfu contributors
// Adapted from rs-dfu 0.7.4, under the MIT licence in ../LICENSE-rs-dfu.

use std::ops::Range;

/// One kind of memory in a radio, as the radio describes it itself in DFU mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Memory {
    /// In the radio's words, such as `Internal Flash`, with single spaces.
    pub name: String,
    /// By address.
    pub(crate) blocks: Vec<Blocks>,
}

/// Blocks of the same size that follow each other. Memory is erased by the block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Blocks {
    pub place: Range<u32>,
    pub size: u32,
    pub can_read: bool,
    pub can_erase: bool,
    pub can_write: bool,
}

impl Memory {
    /// Reads a description such as `@Internal Flash /0x08000000/04*016Kg,01*064Kg`.
    pub(crate) fn parse(text: &str) -> Option<Memory> {
        let (name, places) = text.split_once("/0x")?;
        let mut blocks = Vec::new();
        // There can be more than one place: `/address/blocks/address/blocks`.
        for place in places.split("/0x") {
            let (address, list) = place.split_once('/')?;
            let mut start = u32::from_str_radix(address, 16).ok()?;
            for group in list.trim_end_matches('/').split(',') {
                let (count, size) = group.trim().split_once('*')?;
                let count: u32 = count.trim().parse().ok()?;
                let digits = size.find(|c: char| !c.is_ascii_digit())?;
                let (size, unit) = size.split_at(digits);
                let unit = unit.trim_start().as_bytes();
                let (times, kind) = match *unit {
                    [b'K', kind] => (1024, kind),
                    [b'M', kind] => (1024 * 1024, kind),
                    [b'B', kind] | [kind] => (1, kind),
                    _ => return None,
                };
                if !(b'a'..=b'g').contains(&kind) {
                    return None;
                }
                let size = size.parse::<u32>().ok()?.checked_mul(times)?;
                let end = start.checked_add(count.checked_mul(size)?)?;
                if size == 0 {
                    return None;
                }
                if count > 0 {
                    blocks.push(Blocks {
                        place: start..end,
                        size,
                        can_read: kind & 1 != 0,
                        can_erase: kind & 2 != 0,
                        can_write: kind & 4 != 0,
                    });
                }
                start = end;
            }
        }
        blocks.sort_by_key(|blocks| blocks.place.start);
        let overlap = (blocks.windows(2)).any(|pair| pair[1].place.start < pair[0].place.end);
        (!blocks.is_empty() && !overlap).then(|| Memory {
            name: (name.trim_start_matches('@').split_whitespace())
                .collect::<Vec<_>>()
                .join(" "),
            blocks,
        })
    }

    /// The groups of blocks that make up a place, if they do so without a gap.
    fn covering(&self, place: &Range<u32>) -> Option<&[Blocks]> {
        let first = (self.blocks.iter()).position(|blocks| blocks.place.contains(&place.start))?;
        let mut end = self.blocks[first].place.start;
        for (index, blocks) in self.blocks.iter().enumerate().skip(first) {
            if blocks.place.start != end {
                return None;
            }
            end = blocks.place.end;
            if place.end <= end {
                return Some(&self.blocks[first..=index]);
            }
        }
        None
    }

    pub(crate) fn can_read(&self, place: &Range<u32>) -> bool {
        let blocks = self.covering(place);
        blocks.is_some_and(|blocks| blocks.iter().all(|blocks| blocks.can_read))
    }

    pub(crate) fn can_write(&self, place: &Range<u32>) -> bool {
        self.to_erase(place).is_some()
    }

    /// The blocks to erase before writing a place. `None` if it can't be written.
    pub(crate) fn to_erase(&self, place: &Range<u32>) -> Option<Vec<Range<u32>>> {
        let groups = self.covering(place)?;
        if !groups
            .iter()
            .all(|group| group.can_erase && group.can_write)
        {
            return None;
        }
        let blocks = groups.iter().flat_map(|group| {
            let starts = group.place.clone().step_by(group.size as usize);
            starts.map(|start| start..start + group.size)
        });
        Some(
            blocks
                .filter(|block| block.start < place.end && place.start < block.end)
                .collect(),
        )
    }

    /// All of it, from the first address to the last. Can have gaps.
    pub(crate) fn place(&self) -> Range<u32> {
        let first = self.blocks.first().map_or(0, |blocks| blocks.place.start);
        first..self.blocks.last().map_or(first, |blocks| blocks.place.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(text: &str) -> Memory {
        Memory::parse(text).unwrap()
    }

    fn starts(memory: &Memory, place: Range<u32>) -> Vec<u32> {
        let blocks = memory.to_erase(&place).unwrap();
        blocks.iter().map(|block| block.start).collect()
    }

    #[test]
    fn reads_descriptions() {
        let flash = memory("@Internal Flash  /0x08000000/04*016Kg,01*064Kg,07*128Kg");
        assert_eq!(flash.name, "Internal Flash");
        assert_eq!(flash.place(), 0x0800_0000..0x0810_0000);
        let sizes: Vec<_> = flash.blocks.iter().map(|blocks| blocks.size).collect();
        assert_eq!(sizes, [0x4000, 0x1_0000, 0x2_0000]);

        let bytes = memory("@Option Bytes   /0x5200201C/01*128 e");
        assert_eq!(bytes.place(), 0x5200_201c..0x5200_209c);
        assert!(bytes.can_read(&(0x5200_201c..0x5200_209c)));
        assert_eq!(bytes.to_erase(&(0x5200_201c..0x5200_2020)), None);
    }

    #[test]
    fn reads_several_places() {
        let flash = memory("@Flash /0x1000/2*1Kg/0x8000/1*1Kg");
        assert_eq!(flash.place(), 0x1000..0x8400);
        assert!(flash.can_read(&(0x1400..0x1800)));
        assert!(!flash.can_read(&(0x1400..0x8100)));
        assert!(!flash.can_read(&(0x1800..0x1804)));
    }

    #[test]
    fn refuses_what_it_cannot_understand() {
        for text in [
            "",
            "DFU",
            "@Flash /0x08000000/",
            "@Flash /0xzz/1*1Kg",
            "@Flash /0x08000000/01*000Kg",
            "@Flash /0x08000000/01*016Kz",
            "@Flash /0x08000000/01*016Kg,rubbish",
            "@Flash /0x08000000/00*016Kg",
            "@Flash /0xFFFF0000/02*064Kg",
            "@Flash /0x08000000/9999*9999Mg",
            "@Flash /0x1000/2*1Kg/0x1400/1*1Kg",
        ] {
            assert_eq!(Memory::parse(text), None, "{text}");
        }
    }

    #[test]
    fn erases_every_block_that_a_place_touches() {
        let flash = memory("@Internal Flash /0x08000000/04*016Kg,01*064Kg,07*128Kg");
        assert_eq!(starts(&flash, 0x0800_0000..0x0800_4000), [0x0800_0000]);
        assert_eq!(
            starts(&flash, 0x0800_7fff..0x0802_0001),
            [
                0x0800_4000,
                0x0800_8000,
                0x0800_c000,
                0x0801_0000,
                0x0802_0000
            ]
        );
    }

    #[test]
    fn writes_only_where_all_blocks_allow_it() {
        let flash = memory("@Flash /0x08000000/01*008Kg,01*008Ka,01*008Kg");
        assert_eq!(flash.to_erase(&(0x0800_0000..0x0800_2001)), None);
        assert_eq!(starts(&flash, 0x0800_4000..0x0800_6000), [0x0800_4000]);
        // Past the end, and before the start.
        assert_eq!(flash.to_erase(&(0x0800_4000..0x0800_6001)), None);
        assert_eq!(flash.to_erase(&(0x07ff_ffff..0x0800_1000)), None);
    }
}
