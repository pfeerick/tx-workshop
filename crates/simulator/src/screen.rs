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

    /// Red, green, blue and opacity bytes, row by row. Radios without a colour
    /// screen get dark dots on white. `None` for a depth that no radio has.
    pub fn to_rgba(&self) -> Option<Vec<u8>> {
        match self.depth {
            16 => Some(self.colours()),
            1 | 4 => self.greys(),
            _ => None,
        }
    }

    fn colours(&self) -> Vec<u8> {
        let expand = |value: u16, bits: u32| {
            let value = value & ((1 << bits) - 1);
            ((value << (8 - bits)) | (value >> (2 * bits - 8))) as u8
        };
        let pixels = self.pixels.as_chunks::<2>().0.iter();
        pixels
            .flat_map(|pixel| {
                let pixel = u16::from_le_bytes(*pixel);
                [
                    expand(pixel >> 11, 5),
                    expand(pixel >> 5, 6),
                    expand(pixel, 5),
                    255,
                ]
            })
            .collect()
    }

    /// Each byte has dots that are above one another, the highest in its lowest
    /// bits. All bits set is black.
    fn greys(&self) -> Option<Vec<u8>> {
        let in_byte = 8 / self.depth;
        let black = (1u8 << self.depth) - 1;
        let mut out = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        for y in 0..self.height {
            let row = (y / in_byte * self.width) as usize;
            let bytes = self.pixels.get(row..row + self.width as usize)?;
            for byte in bytes {
                let dot = (byte >> (y % in_byte * self.depth)) & black;
                let grey = 255 - dot * (255 / black);
                out.extend([grey, grey, grey, 255]);
            }
        }
        Some(out)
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
    fn dots_are_above_one_another() {
        let greys = |depth, pixels: &[u8]| {
            let screen = Screen {
                width: 2,
                height: 8 / depth,
                depth,
                pixels: pixels.to_vec(),
            };
            let rgba = screen.to_rgba().unwrap();
            assert!(rgba.as_chunks::<4>().0.iter().all(|dot| dot[3] == 255));
            rgba.iter().step_by(4).copied().collect::<Vec<_>>()
        };
        let mut expected = [255; 16];
        // The left column's top dot, and the right one's third and last.
        for dot in [0, 5, 15] {
            expected[dot] = 0;
        }
        assert_eq!(greys(1, &[0b1, 0b1000_0100]), expected);
        assert_eq!(greys(4, &[0x0F, 0xF1]), [0, 238, 255, 0]);
    }

    #[test]
    fn a_short_picture_is_none() {
        let screen = Screen {
            width: 2,
            height: 16,
            depth: 1,
            pixels: vec![0; 3],
        };
        assert_eq!(screen.to_rgba(), None);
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
