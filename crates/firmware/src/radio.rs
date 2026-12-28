// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::Range;

use crate::file::Format;
use crate::memory::Memory;

const KB: u32 = 1024;
const MB: u32 = 1024 * KB;

/// Where the memory in the processor starts.
pub(crate) const INTERNAL: u32 = 0x0800_0000;
/// Where the separate memory chip of an STM32H7 radio starts.
pub(crate) const EXTERNAL: u32 = 0x9000_0000;

/// A radio, as far as its firmware goes.
#[derive(Debug, PartialEq, Eq)]
pub struct Radio {
    /// Its short name in EdgeTX, such as `gx12`.
    pub board: &'static str,
    pub processor: Processor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processor {
    /// An STM32F407 with 512 KB.
    F4Small,
    /// An STM32F407 with 1 MB.
    F4,
    /// An STM32F429 with 2 MB.
    F4Large,
    /// An STM32H562 with 2 MB.
    H5,
    /// An STM32H750, which has only the bootloader. The firmware is in a separate
    /// memory chip.
    H7,
}

macro_rules! radios {
    ($($processor:ident: $($board:literal)*;)*) => {
        &[$($(Radio { board: $board, processor: Processor::$processor }),*),*]
    };
}

impl Radio {
    /// Every radio with a simulator.
    pub const ALL: &'static [Radio] = radios! {
        F4: "gx12" "boxer" "bumblebee" "mt12" "t12max" "t14" "t20v2" "tpros" "v14" "v14lcd";
        F4Small: "commando8" "pocket" "t20" "tprov2" "tx12mk2" "x7access" "x9d+2019" "x9e" "zorro";
        F4Large: "el18" "f16" "nb4p" "nv14" "pl18" "pl18ev" "pl18u" "t15" "t16" "t18" "tx16s"
            "v16" "x10" "x10express" "x12s";
        H5: "n14";
        H7: "c14" "gx10" "gx15" "h17" "pa01" "st16" "t15h7" "t15pro" "t18h7" "t22" "tx15"
            "tx16smk3" "v12" "v15";
    };

    pub fn for_board(board: &str) -> Option<&'static Radio> {
        Radio::ALL.iter().find(|radio| radio.board == board)
    }

    /// The kind of file that it takes.
    pub fn format(&self) -> Format {
        match self.processor {
            Processor::H7 => Format::Uf2,
            _ => Format::Bin,
        }
    }

    /// Whether its bootloader can show a drive that takes UF2 files. All radios
    /// have DFU.
    pub fn has_uf2_drive(&self) -> bool {
        self.processor == Processor::H7
    }

    /// Whether its firmware has a start-up picture inside, as for all radios
    /// without colour.
    pub(crate) fn has_start_picture(&self) -> bool {
        matches!(
            self.processor,
            Processor::F4Small | Processor::F4 | Processor::H5
        )
    }

    pub(crate) fn bootloader(&self) -> Range<u32> {
        let size = match self.processor {
            Processor::F4Small | Processor::F4 => 32 * KB,
            Processor::F4Large => 128 * KB,
            Processor::H5 | Processor::H7 => 64 * KB,
        };
        INTERNAL..INTERNAL + size
    }

    /// Where the firmware can be, without the bootloader.
    pub(crate) fn firmware(&self) -> Range<u32> {
        let size = match self.processor {
            Processor::F4Small => 512 * KB,
            Processor::F4 => MB,
            Processor::F4Large | Processor::H5 => 2 * MB,
            // What fits beside the bootloader on the UF2 drive.
            Processor::H7 => return EXTERNAL..EXTERNAL + 8126 * KB,
        };
        self.bootloader().end..INTERNAL + size
    }

    /// Whether a processor that describes its memory like this can be in the
    /// radio. This doesn't say more, because many radios have the same one.
    pub(crate) fn fits(&self, memory: &Memory) -> bool {
        // The memory's size isn't enough. Smaller ones claim to have more.
        let first = memory.blocks[0].size;
        let has_all = memory.can_write(&(INTERNAL..self.bootloader().end));
        let size = memory.place().len();
        has_all
            && match self.processor {
                Processor::F4Small => first == 16 * KB && size <= MB as usize,
                Processor::F4 => first == 16 * KB && size == MB as usize,
                Processor::F4Large => first == 16 * KB && size == 2 * MB as usize,
                // How it describes its memory isn't known.
                Processor::H5 => first != 16 * KB && first != 128 * KB,
                Processor::H7 => first == 128 * KB,
            }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use tx_workshop_model::RadioType;

    use super::*;
    use crate::test_device::{F4, F4_LARGE, H7};

    #[test]
    fn knows_every_radio_once() {
        let known: BTreeSet<_> = Radio::ALL.iter().map(|radio| radio.board).collect();
        let all: BTreeSet<_> = RadioType::ALL.iter().map(|radio| radio.board).collect();
        assert_eq!(known, all);
        assert_eq!(Radio::ALL.len(), all.len());
        let with_drive = Radio::ALL.iter().filter(|radio| radio.has_uf2_drive());
        assert_eq!(with_drive.count(), 14);
        for radio in RadioType::ALL {
            let has_picture = Radio::for_board(radio.board).unwrap().has_start_picture();
            assert_eq!(has_picture, !radio.has_colour_screen, "{}", radio.board);
        }
    }

    #[test]
    fn tells_processors_apart() {
        let fitting = |text| {
            let memory = Memory::parse(text).unwrap();
            let radios = ["pocket", "gx12", "tx16s", "tx15"].into_iter();
            let radios = radios.filter(|board| Radio::for_board(board).unwrap().fits(&memory));
            radios.collect::<Vec<_>>()
        };
        assert_eq!(fitting(F4), ["pocket", "gx12"]);
        assert_eq!(fitting(F4_LARGE), ["tx16s"]);
        assert_eq!(fitting(H7), ["tx15"]);
        assert_eq!(
            fitting("@Internal Flash /0x08000000/04*016Kg,01*064Kg,03*128Kg"),
            ["pocket"]
        );
        let other = "@External Flash   /0x90000000/128*064Kg";
        assert!(fitting(other).is_empty());
        assert!(
            !Radio::for_board("n14")
                .unwrap()
                .fits(&Memory::parse(other).unwrap())
        );
    }
}
