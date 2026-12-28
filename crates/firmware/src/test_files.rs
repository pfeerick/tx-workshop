// SPDX-License-Identifier: GPL-3.0-or-later

//! Makes UF2 files for the tests, by the rules of
//! <https://github.com/microsoft/uf2>. No bytes come from real firmware.

/// One block, before it has its place in a file.
#[derive(Clone, Default)]
pub struct TestBlock {
    pub flags: u32,
    pub address: u32,
    pub data: Vec<u8>,
    pub tags: Vec<(u32, Vec<u8>)>,
}

pub fn memory(address: u32, data: &[u8]) -> TestBlock {
    TestBlock {
        address,
        data: data.to_vec(),
        ..TestBlock::default()
    }
}

pub fn restart(address: u32, data: &[u8], start: u32) -> TestBlock {
    TestBlock {
        flags: 1,
        ..memory(address, data).with(0xe6_0835, &start.to_le_bytes())
    }
}

/// Blocks of 256 bytes for a run of memory.
pub fn run(address: u32, bytes: &[u8]) -> Vec<TestBlock> {
    let pieces = bytes.chunks(256).enumerate();
    pieces
        .map(|(index, piece)| memory(address + 256 * index as u32, piece))
        .collect()
}

impl TestBlock {
    pub fn with(mut self, tag: u32, value: &[u8]) -> TestBlock {
        self.tags.push((tag, value.to_vec()));
        self
    }

    pub fn named(self, device: &str, version: &str) -> TestBlock {
        self.with(0x65_0d9d, device.as_bytes())
            .with(0x9f_c7bc, version.as_bytes())
    }

    fn write(&self, number: u32, total: u32) -> [u8; 512] {
        let has_tags = if self.tags.is_empty() { 0 } else { 0x8000 };
        let numbers = [
            0x0a32_4655,
            0x9e5d_5157,
            self.flags | has_tags,
            self.address,
            self.data.len() as u32,
            number,
            total,
            0,
        ];
        let mut block: Vec<u8> = numbers.into_iter().flat_map(u32::to_le_bytes).collect();
        block.extend(&self.data);
        for (tag, value) in &self.tags {
            block.extend((tag << 8 | (value.len() + 4) as u32).to_le_bytes());
            block.extend(value);
            block.resize(block.len().next_multiple_of(4), 0);
        }
        block.resize(508, 0);
        block.extend(0x0ab1_6f30u32.to_le_bytes());
        block.try_into().unwrap()
    }
}

pub fn uf2(blocks: &[TestBlock]) -> Vec<u8> {
    let total = blocks.len() as u32;
    let blocks = blocks.iter().zip(0..);
    blocks
        .flat_map(|(block, number)| block.write(number, total))
        .collect()
}

/// Bytes that follow no pattern, the same for each `seed`. They never have
/// anything in them that could be taken for a name.
fn noise(seed: u32, length: usize) -> Vec<u8> {
    let mut state = seed | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    };
    (0..length).map(|_| next()).collect()
}

/// Made-up firmware for one radio, with the names where EdgeTX has them.
#[derive(Clone, Copy)]
pub struct TestFirmware {
    pub board: &'static str,
    pub version: &'static str,
    /// Makes the rest differ.
    pub seed: u32,
    /// Of the part after the bootloader.
    pub length: usize,
}

impl TestFirmware {
    pub fn new(board: &'static str) -> TestFirmware {
        TestFirmware {
            board,
            version: "2.12.6",
            seed: 7,
            length: 150_001,
        }
    }

    fn put(bytes: &mut [u8], at: usize, text: &str) {
        bytes[at..at + text.len()].copy_from_slice(text.as_bytes());
    }

    fn name(&self) -> String {
        format!("edgetx-{}-{} (0123abcd)\0", self.board, self.version)
    }

    pub fn bootloader(&self, length: usize) -> Vec<u8> {
        let mut bytes = noise(self.seed, length);
        bytes[..8].copy_from_slice(&[0, 0, 2, 0x20, 0x01, 0x02, 0, 0x08]);
        TestFirmware::put(&mut bytes, 0x100, "BOOT10");
        TestFirmware::put(&mut bytes, 0x1a0, &self.name());
        bytes
    }

    /// The part after the bootloader. `start` is where it goes.
    pub fn program(&self, start: u32) -> Vec<u8> {
        let mut bytes = noise(self.seed + 1000, self.length);
        let numbers = [
            0x2002_0000,
            start + 0x401,
            self.length as u32,
            start + 0x190,
        ];
        for (index, number) in numbers.into_iter().enumerate() {
            bytes[4 * index..4 * index + 4].copy_from_slice(&number.to_le_bytes());
        }
        TestFirmware::put(&mut bytes, 0x190, &self.name());
        let end = format!(
            "FW\x1f\x1b: edgetx-{}\x1eVERS\x1f\x1b: v{}-rc1\x1e",
            self.board, self.version
        );
        let at = bytes.len() - 200;
        TestFirmware::put(&mut bytes, at, &end);
        // Only radios without colour have a picture, but it does no harm in others.
        let picture = bytes.len() - 200 - 1100;
        TestFirmware::put(&mut bytes, picture, "SPS\0");
        bytes[picture + 4..picture + 6].copy_from_slice(&[128, 64]);
        TestFirmware::put(&mut bytes, picture + 6 + 1024, "SPE\0");
        bytes
    }

    pub fn bin(&self, bootloader: usize) -> Vec<u8> {
        let mut bytes = self.bootloader(bootloader);
        bytes.extend(self.program(0x0800_0000 + bootloader as u32));
        bytes
    }

    pub fn uf2_blocks(&self) -> Vec<TestBlock> {
        let mut program = self.program(0x9000_0000);
        program.resize(program.len().next_multiple_of(256), 0xff);
        let mut blocks = run(0x0800_0000, &self.bootloader(0x1_0000));
        blocks.push(restart(0x2001_fffc, b"BDFU", 0x0800_0000));
        blocks.extend(run(0x9000_0000, &program));
        let version = format!("edgetx-{} (0123abcd)", self.version);
        for block in &mut blocks {
            // The names come before the restart.
            let restart = std::mem::take(&mut block.tags);
            *block = block.clone().named(self.board, &version);
            block.tags.extend(restart);
        }
        blocks
    }

    pub fn uf2(&self) -> Vec<u8> {
        uf2(&self.uf2_blocks())
    }
}
