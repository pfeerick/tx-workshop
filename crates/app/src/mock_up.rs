// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws one of the radio's screens in the colours of a theme.

use std::sync::Arc;

use gpui::{
    BorderStyle, Bounds, ContentMask, FontWeight, Hsla, IntoElement, PathBuilder, Pixels,
    RenderImage, Styled, TextAlign, TextRun, Window, canvas, point, px, quad, rgb, size,
};
use tx_workshop_model::{self as model, Area, MockScreen, MockShape, RadioType, ThemeColours};

/// How large a mock-up is that fits into this space.
pub fn size_in(radio: &RadioType, width: Pixels, height: Pixels) -> gpui::Size<Pixels> {
    let (across, down) = (f32::from(radio.screen.0), f32::from(radio.screen.1));
    let scale = (f32::from(width) / across).min(f32::from(height) / down);
    size(px(across * scale), px(down * scale))
}

/// `background` is the theme's picture for the main screen.
pub fn mock_up(
    radio: &'static RadioType,
    screen: MockScreen,
    colours: ThemeColours,
    background: Option<Arc<RenderImage>>,
    place: gpui::Size<Pixels>,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            // A list of them can be long, and most are out of sight.
            if !bounds.intersects(&window.content_mask().bounds) {
                return;
            }
            let mask = ContentMask { bounds };
            window.with_content_mask(Some(mask), |window| {
                let scale = bounds.size.width / px(f32::from(radio.screen.0));
                for shape in radio.mock_screen(screen, &colours) {
                    paint(shape, bounds, scale, background.as_ref(), window, cx);
                }
            });
        },
    )
    .flex_none()
    .w(place.width)
    .h(place.height)
}

fn paint(
    shape: MockShape,
    bounds: Bounds<Pixels>,
    scale: f32,
    background: Option<&Arc<RenderImage>>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let long = |length: u16| px(f32::from(length) * scale);
    let place = |area: Area| {
        let corner = bounds.origin + point(long(area.x), long(area.y));
        Bounds::new(corner, size(long(area.width), long(area.height)))
    };
    let colour = |colour: u32| Hsla::from(rgb(colour));
    match shape {
        MockShape::Background { area, colour: own } => {
            let area = place(area);
            window.paint_quad(gpui::fill(area, colour(own)));
            if let Some(picture) = background {
                // From the corner in its own size, as on the radio.
                let dots = picture.size(0);
                let own_size = size(
                    px(dots.width.0 as f32 * scale),
                    px(dots.height.0 as f32 * scale),
                );
                let whole = Bounds::new(area.origin, own_size);
                let mask = ContentMask { bounds: area };
                window.with_content_mask(Some(mask), |window| {
                    // Without it, there is the colour.
                    let _ =
                        window.paint_image(whole, whole, px(0.).into(), picture.clone(), 0, false);
                });
            }
        }
        MockShape::Box {
            area,
            fill,
            border,
            corner,
        } => {
            let clear = gpui::transparent_black();
            let (width, edge) = border.map_or((px(0.), clear), |(width, own)| {
                // It would vanish in a small one.
                (long(width).max(px(0.5)), colour(own))
            });
            window.paint_quad(quad(
                place(area),
                long(corner),
                fill.map_or(clear, colour),
                width,
                edge,
                BorderStyle::Solid,
            ));
        }
        MockShape::Polygon {
            points,
            colour: own,
        } => {
            let mut path = PathBuilder::fill();
            for (index, (x, y)) in points.into_iter().enumerate() {
                let at = bounds.origin + point(long(x), long(y));
                match index {
                    0 => path.move_to(at),
                    _ => path.line_to(at),
                }
            }
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, colour(own));
            }
        }
        MockShape::Text {
            area,
            text,
            align,
            size,
            is_bold,
            colour: own,
        } => {
            let area = place(area);
            let mut font = window.text_style().font();
            font.weight = match is_bold {
                true => FontWeight::BOLD,
                false => FontWeight::NORMAL,
            };
            let run = TextRun {
                len: text.len(),
                font,
                color: colour(own),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let height = long(size) * 1.25;
            let line = window
                .text_system()
                .shape_line(text.into(), long(size), &[run], None);
            let left = match align {
                model::TextAlign::Left => px(0.),
                model::TextAlign::Middle => (area.size.width - line.width()) / 2.,
                model::TextAlign::Right => area.size.width - line.width(),
            };
            let at = area.origin + point(left, (area.size.height - height) / 2.);
            // Nothing is lost but the text of a mock-up.
            let _ = line.paint(at, height, TextAlign::Left, None, window, cx);
        }
    }
}
