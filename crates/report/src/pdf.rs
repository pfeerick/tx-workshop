// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes pages as a PDF.

use krilla::Document;
use krilla::color::rgb;
use krilla::destination::XyzDestination;
use krilla::error::KrillaError;
use krilla::geom::{Path, PathBuilder, Point, Rect};
use krilla::metadata::Metadata;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::surface::Surface;

use crate::Error;
use crate::layout::{Colour, Layout, Mark};
use crate::text::Fonts;

/// How far the ends of a quarter circle's curve go on straight, for a radius of 1.
const ROUND: f32 = 0.5523;

fn colour(Colour(red, green, blue): Colour) -> rgb::Color {
    rgb::Color::new(red, green, blue)
}

fn dot(x: f32, y: f32, radius: f32) -> Option<Path> {
    let far = radius * ROUND;
    let mut path = PathBuilder::new();
    path.move_to(x + radius, y);
    path.cubic_to(x + radius, y + far, x + far, y + radius, x, y + radius);
    path.cubic_to(x - far, y + radius, x - radius, y + far, x - radius, y);
    path.cubic_to(x - radius, y - far, x - far, y - radius, x, y - radius);
    path.cubic_to(x + far, y - radius, x + radius, y - far, x + radius, y);
    path.close();
    path.finish()
}

fn draw(mark: &Mark, fonts: &Fonts, surface: &mut Surface) {
    let fill = |surface: &mut Surface, of: Colour| {
        surface.set_stroke(None);
        surface.set_fill(Some(Fill {
            paint: colour(of).into(),
            ..Fill::default()
        }));
    };
    let path = match mark {
        Mark::Text {
            text,
            x,
            y,
            size,
            colour,
        } => {
            fill(surface, *colour);
            let mut x = *x;
            for run in &text.runs {
                let start = Point::from_xy(x, *y);
                let font = fonts.font(run).clone();
                surface.draw_glyphs(start, &run.glyphs, font, &run.text, *size, false);
                x += run.width * size;
            }
            return;
        }
        Mark::Box {
            x,
            y,
            width,
            height,
            colour,
        } => {
            fill(surface, *colour);
            let mut path = PathBuilder::new();
            if let Some(rect) = Rect::from_xywh(*x, *y, *width, *height) {
                path.push_rect(rect);
            }
            path.finish()
        }
        Mark::Dot {
            x,
            y,
            radius,
            colour,
        } => {
            fill(surface, *colour);
            dot(*x, *y, *radius)
        }
        Mark::Line {
            points,
            width,
            colour: of,
        } => {
            surface.set_fill(None);
            surface.set_stroke(Some(Stroke {
                paint: colour(*of).into(),
                width: *width,
                ..Stroke::default()
            }));
            let mut path = PathBuilder::new();
            for (place, (x, y)) in points.iter().enumerate() {
                match place {
                    0 => path.move_to(*x, *y),
                    _ => path.line_to(*x, *y),
                }
            }
            path.finish()
        }
    };
    if let Some(path) = path {
        surface.draw_path(&path);
    }
}

pub fn write(layout: &Layout, fonts: &Fonts, title: &str) -> Result<Vec<u8>, Error> {
    let settings =
        PageSettings::from_wh(layout.width, layout.height).ok_or(Error::Pdf("page size".into()))?;
    let mut document = Document::new();
    for marks in &layout.pages {
        let mut page = document.start_page_with(settings.clone());
        let mut surface = page.surface();
        for mark in marks {
            draw(mark, fonts, &mut surface);
        }
        surface.finish();
        page.finish();
    }
    let mut outline = Outline::new();
    for bookmark in &layout.bookmarks {
        // A little above the title.
        let place = Point::from_xy(0., (bookmark.y - 8.).max(0.));
        let place = XyzDestination::new(bookmark.page, place);
        outline.push_child(OutlineNode::new(bookmark.title.clone(), place));
    }
    document.set_outline(outline);
    let program = format!("TX Workshop {}", env!("CARGO_PKG_VERSION"));
    document.set_metadata(
        Metadata::new()
            .title(title.to_owned())
            .language("en".into())
            .creator(program),
    );
    document.finish().map_err(|error| match error {
        KrillaError::Font(..) => Error::Font,
        error => Error::Pdf(error.to_string()),
    })
}
