// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws the pages of the PDF as pictures, to look at them before that is saved
//! or printed.

use image::RgbaImage;
use image::imageops::{self, FilterType};
use tiny_skia::{
    Color, FillRule, FilterQuality, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    PremultipliedColorU8, Rect, Stroke, Transform,
};

use crate::choices::Colour;
use crate::layout::{Layout, Mark};
use crate::picture::{Picture, multiply};
use crate::text::{Fonts, Shaped, Step};

/// The most dots of a page, which take 256 MB.
const MOST_DOTS: u64 = 64_000_000;

/// The pages of a report with a person's choices.
pub struct Preview {
    pub(crate) layout: Layout,
    pub(crate) fonts: Fonts,
}

/// A page as it is on paper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageImage {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and opacity for each dot, row by row from the top. All of
    /// it is opaque.
    pub rgba: Vec<u8>,
}

/// The first page and place of a section.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionPlace<'a> {
    pub title: &'a str,
    pub page: usize,
    /// In points from the top of the page.
    pub y: f32,
}

impl Preview {
    pub fn pages(&self) -> usize {
        self.layout.pages.len()
    }

    /// The width and height of the pages in points.
    pub fn page_size(&self) -> (f32, f32) {
        (self.layout.width, self.layout.height)
    }

    /// Where the sections start, for going to one.
    pub fn sections(&self) -> impl Iterator<Item = SectionPlace<'_>> {
        let bookmarks = self.layout.bookmarks.iter();
        bookmarks.map(|bookmark| SectionPlace {
            title: &bookmark.title,
            page: bookmark.page,
            y: bookmark.y,
        })
    }

    /// Draws a page with `scale` dots for each point. `None` if there is no such
    /// page, or if it would be too large.
    pub fn draw(&self, page: usize, scale: f32) -> Option<PageImage> {
        let marks = self.layout.pages.get(page)?;
        let dots = |points: f32| (points * scale).round() as u32;
        let (width, height) = self.page_size();
        let (across, down) = (dots(width), dots(height));
        if u64::from(across) * u64::from(down) > MOST_DOTS {
            return None;
        }
        let mut canvas = Canvas {
            page: Pixmap::new(across, down)?,
            scale,
            place: Transform::from_scale(scale, scale),
            fonts: &self.fonts,
        };
        canvas.page.fill(Color::WHITE);
        for mark in marks {
            canvas.draw(mark);
        }
        Some(PageImage {
            width: canvas.page.width(),
            height: canvas.page.height(),
            rgba: canvas.page.take(),
        })
    }
}

struct Canvas<'a> {
    page: Pixmap,
    /// Dots for each point.
    scale: f32,
    place: Transform,
    fonts: &'a Fonts,
}

fn paint(Colour(red, green, blue): Colour) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(red, green, blue, 0xFF);
    paint
}

impl Canvas<'_> {
    fn draw(&mut self, mark: &Mark) {
        match mark {
            Mark::Text {
                text,
                x,
                y,
                size,
                colour,
            } => self.text(text, (*x, *y), *size, *colour),
            Mark::Box {
                x,
                y,
                width,
                height,
                colour,
            } => {
                let mut top = y * self.scale;
                let mut height = height * self.scale;
                // Lines are on whole dots, or they would all look different.
                if height < 1.5 {
                    top = top.round().min(self.page.height() as f32 - 1.);
                    height = 1.;
                }
                let (left, width) = (x * self.scale, width * self.scale);
                if let Some(rect) = Rect::from_xywh(left, top, width, height) {
                    let place = Transform::identity();
                    self.page.fill_rect(rect, &paint(*colour), place, None);
                }
            }
            Mark::Dot {
                x,
                y,
                radius,
                colour,
            } => {
                if let Some(path) = PathBuilder::from_circle(*x, *y, *radius) {
                    let paint = paint(*colour);
                    let rule = FillRule::Winding;
                    self.page.fill_path(&path, &paint, rule, self.place, None);
                }
            }
            Mark::Picture {
                picture,
                x,
                y,
                width,
                height,
            } => self.picture(picture, (*x, *y), (*width, *height)),
            Mark::Line {
                points,
                width,
                colour,
            } => {
                let mut path = PathBuilder::new();
                for (at, (x, y)) in points.iter().enumerate() {
                    match at {
                        0 => path.move_to(*x, *y),
                        _ => path.line_to(*x, *y),
                    }
                }
                let stroke = Stroke {
                    width: *width,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                if let Some(path) = path.finish() {
                    let paint = paint(*colour);
                    self.page
                        .stroke_path(&path, &paint, &stroke, self.place, None);
                }
            }
        }
    }

    fn picture(&mut self, picture: &Picture, (x, y): (f32, f32), (width, height): (f32, f32)) {
        let dots = picture.rgba().to_vec();
        let Some(mut dots) = RgbaImage::from_raw(picture.width(), picture.height(), dots) else {
            return;
        };
        multiply(&mut dots);
        // At least one dot, or a thin one would be lost.
        let (width, height) = ((width * self.scale).max(1.), (height * self.scale).max(1.));
        let across = (width.ceil() as u32).min(dots.width());
        let down = (height.ceil() as u32).min(dots.height());
        if (across, down) != dots.dimensions() {
            dots = imageops::resize(&dots, across, down, FilterType::Triangle);
        }
        let Some(mut own) = Pixmap::new(across, down) else {
            return;
        };
        for (to, from) in own.pixels_mut().iter_mut().zip(dots.pixels()) {
            let [red, green, blue, opacity] = from.0;
            // Rounding can make a colour stronger than its opacity.
            let part = |colour: u8| colour.min(opacity);
            let dot = PremultipliedColorU8::from_rgba(part(red), part(green), part(blue), opacity);
            *to = dot.unwrap_or(PremultipliedColorU8::TRANSPARENT);
        }
        let place = Transform::from_translate(x * self.scale, y * self.scale)
            .pre_scale(width / across as f32, height / down as f32);
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        self.page
            .draw_pixmap(0, 0, own.as_ref(), &paint, place, None);
    }

    fn text(&mut self, text: &Shaped, (x, y): (f32, f32), size: f32, colour: Colour) {
        let paint = paint(colour);
        let mut x = x;
        for run in &text.runs {
            for steps in self.fonts.outlines(run, size, (x, y)) {
                if let Some(path) = letter(&steps) {
                    let rule = FillRule::Winding;
                    self.page.fill_path(&path, &paint, rule, self.place, None);
                }
            }
            x += run.width * size;
        }
    }
}

fn letter(steps: &[Step]) -> Option<Path> {
    let mut path = PathBuilder::new();
    for step in steps {
        match *step {
            Step::Move((x, y)) => path.move_to(x, y),
            Step::Line((x, y)) => path.line_to(x, y),
            Step::Quad((x1, y1), (x, y)) => path.quad_to(x1, y1, x, y),
            Step::Cubic((x1, y1), (x2, y2), (x, y)) => path.cubic_to(x1, y1, x2, y2, x, y),
            Step::Close => path.close(),
        }
    }
    path.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(marks: Vec<Mark>) -> Preview {
        Preview {
            layout: Layout {
                width: 100.,
                height: 100.,
                pages: vec![marks],
                bookmarks: Vec::new(),
            },
            fonts: Fonts::new(false),
        }
    }

    /// How dark the dots of a column are, from the top.
    fn column(image: &PageImage, x: u32) -> Vec<u8> {
        let row = image.width as usize * 4;
        let rows = image.rgba.chunks(row);
        rows.map(|row| 255 - row[x as usize * 4]).collect()
    }

    #[test]
    fn all_lines_look_the_same_at_every_size() {
        let lines = (1..=10).map(|place| Mark::Box {
            x: 0.,
            y: place as f32 * 9.7,
            width: 100.,
            height: 0.4,
            colour: Colour(0, 0, 0),
        });
        let preview = page(lines.collect());
        for scale in [0.25, 0.5, 1., 1.25, 2., 3.] {
            let image = preview.draw(0, scale).unwrap();
            let mut dots = column(&image, image.width / 2);
            dots.retain(|dark| *dark > 0);
            assert_eq!(dots, [255; 10], "{scale}");
        }
    }

    #[test]
    fn large_pictures_get_smaller_without_losing_lines() {
        let mark = |width: u32, height: u32, size: (f32, f32)| {
            // Every eighth row is black.
            let dots = RgbaImage::from_fn(width, height, |_, y| match y % 8 {
                0 => image::Rgba([0, 0, 0, 255]),
                _ => image::Rgba([255; 4]),
            });
            let mut file = std::io::Cursor::new(Vec::new());
            dots.write_to(&mut file, image::ImageFormat::Png).unwrap();
            Mark::Picture {
                picture: Picture::read(&file.into_inner()).unwrap(),
                x: 10.,
                y: 10.,
                width: size.0,
                height: size.1,
            }
        };
        let image = page(vec![mark(800, 800, (80., 80.))]).draw(0, 1.).unwrap();
        let dots = column(&image, 50);
        let inside = &dots[12..88];
        assert!(
            inside.iter().all(|dark| (15..50).contains(dark)),
            "{dots:?}"
        );
        // One that is thinner than a dot is still there.
        let image = page(vec![mark(1, 800, (0.1, 80.))]).draw(0, 1.).unwrap();
        assert!(column(&image, 10)[20] > 0);
    }

    #[test]
    fn a_page_cant_be_too_large() {
        let preview = page(Vec::new());
        assert!(preview.draw(0, 20.).is_some());
        for scale in [100., 3e5, 1e30, f32::NAN, f32::INFINITY, 0., -1.] {
            assert!(preview.draw(0, scale).is_none(), "{scale}");
        }
        assert!(preview.draw(1, 1.).is_none());
    }
}
