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
