// SPDX-License-Identifier: GPL-3.0-or-later

//! The model's picture.

use std::fmt;
use std::fs::File;
use std::io::{Cursor, Read as _};
use std::panic::catch_unwind;
use std::path::Path;
use std::sync::Arc;

use image::{DynamicImage, ImageFormat, ImageReader, Limits};

/// Of the file, in bytes. The radio's own pictures have some 10,000.
const LARGEST_FILE: u64 = 32 << 20;
/// Of a picture's sides, in dots.
const LONGEST_SIDE: u32 = 10_000;
/// What one can need while it is read, in bytes.
const MEMORY: u64 = 256 << 20;
/// Of a JPEG, in dots. Some need several times the memory of the picture.
const LARGEST_JPEG: u64 = 20_000_000;
/// Larger ones are made smaller, as they would only make the report large.
const ENOUGH: u32 = 1_000;

#[derive(Debug, thiserror::Error)]
pub enum PictureError {
    #[error("the picture can't be read: {0}")]
    File(#[from] std::io::Error),
    #[error("the picture's file is too large")]
    TooLarge,
    #[error("the picture can't be read: {0}")]
    Picture(#[from] image::ImageError),
    #[error("this kind of picture can't be read")]
    OtherKind,
    #[error("the picture is damaged")]
    Damaged,
}

/// A picture in a form that all kinds of reports can have.
#[derive(Clone, PartialEq)]
pub struct Picture(Arc<image::RgbaImage>);

impl Picture {
    /// Reads any of the kinds that radios show: PNG, BMP and JPEG. What it is
    /// doesn't depend on the file's name.
    pub fn open(path: &Path) -> Result<Picture, PictureError> {
        // Something else, such as a pipe, could take forever.
        if !std::fs::metadata(path)?.is_file() {
            return Err(PictureError::OtherKind);
        }
        let mut bytes = Vec::new();
        let file = File::open(path)?;
        file.take(LARGEST_FILE + 1).read_to_end(&mut bytes)?;
        Picture::read(&bytes)
    }

    pub fn read(file: &[u8]) -> Result<Picture, PictureError> {
        if file.len() as u64 > LARGEST_FILE {
            return Err(PictureError::TooLarge);
        }
        // Some damaged pictures make the reader panic.
        catch_unwind(|| Picture::decode(file)).unwrap_or(Err(PictureError::Damaged))
    }

    fn decode(file: &[u8]) -> Result<Picture, PictureError> {
        let open = || ImageReader::new(Cursor::new(file)).with_guessed_format();
        let mut reader = open()?;
        let kind = reader.format();
        match kind {
            Some(ImageFormat::Png | ImageFormat::Bmp) => {}
            Some(ImageFormat::Jpeg) => {
                let (width, height) = open()?.into_dimensions()?;
                if u64::from(width) * u64::from(height) > LARGEST_JPEG {
                    return Err(PictureError::TooLarge);
                }
            }
            // The app can read others elsewhere.
            _ => return Err(PictureError::OtherKind),
        }
        let mut limits = Limits::default();
        limits.max_image_width = Some(LONGEST_SIDE);
        limits.max_image_height = Some(LONGEST_SIDE);
        limits.max_alloc = Some(MEMORY);
        reader.limits(limits);
        let mut picture = reader.decode()?;
        let is_large = picture.width().max(picture.height()) > ENOUGH;
        if !picture.color().has_alpha() {
            if is_large {
                picture = picture.thumbnail(ENOUGH, ENOUGH);
            }
            return Ok(Picture(Arc::new(picture.into_rgba8())));
        }
        let mut dots = picture.into_rgba8();
        // Many programs don't fill in how opaque the dots of a BMP are.
        if kind == Some(ImageFormat::Bmp) && dots.pixels().all(|dot| dot.0[3] == 0) {
            dots.pixels_mut().for_each(|dot| dot.0[3] = 0xFF);
        }
        if is_large {
            multiply(&mut dots);
            let small = DynamicImage::ImageRgba8(dots).thumbnail(ENOUGH, ENOUGH);
            dots = small.into_rgba8();
            divide(&mut dots);
        }
        Ok(Picture(Arc::new(dots)))
    }

    #[cfg(test)]
    pub(crate) fn blank(width: u32, height: u32) -> Picture {
        Picture(Arc::new(image::RgbaImage::new(width, height)))
    }

    pub fn width(&self) -> u32 {
        self.0.width()
    }

    pub fn height(&self) -> u32 {
        self.0.height()
    }

    /// Red, green, blue and opacity for each dot, row by row from the top.
    pub fn rgba(&self) -> &[u8] {
        self.0.as_raw()
    }

    /// The largest size within the given one, in points. A dot is at most a
    /// point large.
    pub(crate) fn size_within(&self, width: f32, height: f32) -> (f32, f32) {
        let own = [self.width(), self.height()].map(|side| side.max(1) as f32);
        let scale = (width / own[0]).min(height / own[1]).min(1.);
        (own[0] * scale, own[1] * scale)
    }

    /// As a file of its own. It isn't the file from the card, so that nothing
    /// else that this has gets into the report.
    pub(crate) fn to_png(&self) -> Option<Vec<u8>> {
        let mut file = Cursor::new(Vec::new());
        let picture = DynamicImage::ImageRgba8(self.0.as_ref().clone());
        picture.write_to(&mut file, ImageFormat::Png).ok()?;
        Some(file.into_inner())
    }
}

/// Makes colours as strong as their dots are opaque. Without it, what can't be
/// seen would show when several dots become one.
pub(crate) fn multiply(dots: &mut image::RgbaImage) {
    for dot in dots.pixels_mut() {
        let [colours @ .., opacity] = &mut dot.0;
        for colour in colours {
            *colour = ((u16::from(*colour) * u16::from(*opacity) + 127) / 255) as u8;
        }
    }
}

/// The opposite of [`multiply`].
fn divide(dots: &mut image::RgbaImage) {
    for dot in dots.pixels_mut() {
        let [colours @ .., opacity] = &mut dot.0;
        let opacity = u16::from(*opacity).max(1);
        for colour in colours {
            let whole = (u16::from(*colour) * 255 + opacity / 2) / opacity;
            *colour = whole.min(255) as u8;
        }
    }
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({} x {})", self.width(), self.height())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ColorType, ImageEncoder as _, codecs::bmp::BmpEncoder};

    fn file(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        let picture = image::RgbImage::from_pixel(width, height, image::Rgb([200, 40, 40]));
        picture.write_to(&mut file, format).unwrap();
        file.into_inner()
    }

    #[test]
    fn reads_all_kinds_that_radios_show() {
        for format in [ImageFormat::Png, ImageFormat::Bmp, ImageFormat::Jpeg] {
            let picture = Picture::read(&file(192, 114, format)).unwrap();
            assert_eq!((picture.width(), picture.height()), (192, 114));
            assert_eq!(picture.rgba().len(), 192 * 114 * 4);
            for (own, wanted) in picture.rgba().iter().zip([200_u8, 40, 40, 255]) {
                assert!(own.abs_diff(wanted) < 4, "{format:?}: {own}");
            }
            // Written again, it is the same.
            let again = Picture::read(&picture.to_png().unwrap()).unwrap();
            assert!(again == picture);
        }
    }

    #[test]
    fn reads_grey_pictures_of_radios_without_colour() {
        let mut file = Vec::new();
        let encoder = BmpEncoder::new(&mut file);
        let dots = [0, 255].repeat(64 * 32 / 2);
        encoder
            .write_image(&dots, 64, 32, ColorType::L8.into())
            .unwrap();
        let picture = Picture::read(&file).unwrap();
        assert_eq!(picture.rgba()[..8], [0, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(picture.size_within(132., 78.), (64., 32.));
    }

    #[test]
    fn large_pictures_get_smaller() {
        let picture = Picture::read(&file(3000, 1500, ImageFormat::Jpeg)).unwrap();
        assert_eq!((picture.width(), picture.height()), (1000, 500));
        let picture = Picture::read(&file(5000, 1, ImageFormat::Png)).unwrap();
        assert_eq!((picture.width(), picture.height()), (1000, 1));
        // The black can't be seen, so it doesn't make the white grey.
        let dots = image::RgbaImage::from_fn(2000, 20, |x, _| match x % 2 {
            0 => image::Rgba([255; 4]),
            _ => image::Rgba([0; 4]),
        });
        let mut file = Cursor::new(Vec::new());
        dots.write_to(&mut file, ImageFormat::Png).unwrap();
        let picture = Picture::read(&file.into_inner()).unwrap();
        for [red, _, _, opacity] in picture.rgba().as_chunks::<4>().0 {
            assert!(*red == 255 && (127..=128).contains(opacity));
        }
    }

    #[test]
    fn a_bmp_can_say_nothing_about_opacity() {
        let mut file = Vec::new();
        let encoder = BmpEncoder::new(&mut file);
        let dots = [200, 40, 40, 0].repeat(4);
        (encoder.write_image(&dots, 2, 2, ColorType::Rgba8.into())).unwrap();
        let picture = Picture::read(&file).unwrap();
        assert_eq!(picture.rgba(), [200, 40, 40, 255].repeat(4));
    }

    #[test]
    fn other_and_damaged_files_are_no_pictures() {
        assert!(Picture::read(b"").is_err());
        assert!(Picture::read(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_err());
        assert!(Picture::open(Path::new("there/is/no/such/file.png")).is_err());
        let whole = file(40, 40, ImageFormat::Png);
        assert!(Picture::read(&whole[..whole.len() / 2]).is_err());
        // One that says it has 60,000 dots in both directions.
        let mut huge = file(1, 1, ImageFormat::Bmp);
        huge[18..22].copy_from_slice(&60_000_u32.to_le_bytes());
        huge[22..26].copy_from_slice(&60_000_u32.to_le_bytes());
        assert!(Picture::read(&huge).is_err());
        // Its size is 3 bytes after the mark for it.
        let mut huge = file(8, 8, ImageFormat::Jpeg);
        let size = huge.windows(2).position(|mark| mark == [0xFF, 0xC0]);
        huge[size.unwrap() + 5..][..4].copy_from_slice(&[0x20, 0, 0x20, 0]);
        assert!(matches!(Picture::read(&huge), Err(PictureError::TooLarge)));
        // The reader panics if the colours of a PNG aren't in threes.
        let mut colours = b"\x89PNG\r\n\x1A\n".to_vec();
        colours.extend(b"\0\0\0\x0DIHDR\0\0\0\x01\0\0\0\x01\x08\x03\0\0\0\x28\xCB\x34\xBB");
        colours.extend(b"\0\0\0\x04PLTE\0\xFF\0\xFF\x27\x39\x75\x1A");
        colours.extend(b"\0\0\0\x0AIDAT\x78\x9C\x63\x60\0\0\0\x02\0\x01\x48\xAF\xA4\x71");
        colours.extend(b"\0\0\0\0IEND\xAE\x42\x60\x82");
        assert!(matches!(
            Picture::read(&colours),
            Err(PictureError::Damaged)
        ));
        // A folder, and a kind that radios can't show.
        assert!(Picture::open(Path::new(".")).is_err());
        assert!(matches!(
            Picture::read(b"GIF89a\x01\0\x01\0\0\0\0;"),
            Err(PictureError::OtherKind)
        ));
    }
}
