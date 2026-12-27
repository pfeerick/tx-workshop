// SPDX-License-Identifier: GPL-3.0-or-later

/// A picture of the radio's screen, as the firmware stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub width: u32,
    pub height: u32,
    /// Bits for each dot. 16 on radios with a colour screen.
    pub depth: u32,
    pub pixels: Vec<u8>,
}

impl Screen {
    /// Bytes in a picture. Radios with fewer than 8 bits for each dot put dots
    /// above one another in a byte, so columns are rounded up, not rows.
    pub(crate) fn byte_length(width: u32, height: u32, depth: u32) -> Option<u32> {
        let column = height.checked_mul(depth)?.div_ceil(8);
        width.checked_mul(column).filter(|length| *length > 0)
    }

    /// Red, green, blue and opacity bytes, row by row. `None` if this isn't a
    /// colour screen.
    pub fn to_rgba(&self) -> Option<Vec<u8>> {
        if self.depth != 16 {
            return None;
        }
        let expand = |value: u16, bits: u32| {
            let value = value & ((1 << bits) - 1);
            ((value << (8 - bits)) | (value >> (2 * bits - 8))) as u8
        };
        Some(
            self.pixels
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|pixel| {
                    let pixel = u16::from_le_bytes(*pixel);
                    [
                        expand(pixel >> 11, 5),
                        expand(pixel >> 5, 6),
                        expand(pixel, 5),
                        255,
                    ]
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_use_the_full_range() {
        let screen = Screen {
            width: 4,
            height: 1,
            depth: 16,
            pixels: [0xF800u16, 0x07E0, 0x001F, 0xFFFF]
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect(),
        };
        let expected = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255; 4],
        ];
        assert_eq!(screen.to_rgba().unwrap(), expected.concat());
    }

    #[test]
    fn sizes_match_the_known_radios() {
        assert_eq!(Screen::byte_length(480, 320, 16), Some(307_200));
        assert_eq!(Screen::byte_length(212, 64, 4), Some(6_784));
        assert_eq!(Screen::byte_length(128, 64, 1), Some(1_024));
        assert_eq!(Screen::byte_length(0, 64, 1), None);
        assert_eq!(Screen::byte_length(u32::MAX, u32::MAX, 16), None);
    }
}
