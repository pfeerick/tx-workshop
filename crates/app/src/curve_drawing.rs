// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws a model's own curve.

use gpui::{
    App, Bounds, Corners, Hsla, PathBuilder, Pixels, Point, Styled, Window, canvas, fill, point,
    prelude::*, px, quad, size,
};
use gpui_component::ActiveTheme;
use tx_workshop_model::CustomCurve;

/// How far from a point a press still takes it.
const REACH: f32 = 14.;
/// Room for a point on the edge.
pub const MARGIN: Pixels = px(7.);
const RADIUS: Pixels = px(4.);
/// Pieces that make a rounded line between two points.
const PIECES: u32 = 16;

/// Where on the screen a place on the curve is, both in percent.
fn place((across, up): (f64, f64), area: Bounds<Pixels>) -> Point<Pixels> {
    let part = |percent: f64| (percent as f32 / 100. + 1.) / 2.;
    point(
        area.left() + area.size.width * part(across),
        area.bottom() - area.size.height * part(up),
    )
}

/// The other way round. This can be outside the drawing.
pub fn percent_at(position: Point<Pixels>, area: Bounds<Pixels>) -> (i32, i32) {
    let percent = |part: f32| (part * 200. - 100.).round() as i32;
    (
        percent((position.x - area.left()) / area.size.width),
        percent((area.bottom() - position.y) / area.size.height),
    )
}

/// Where each point of the curve is, in percent.
fn points(curve: &CustomCurve) -> impl Iterator<Item = (f64, f64)> {
    let heights = curve.heights.iter().enumerate();
    heights.map(|(index, height)| (curve.position(index), f64::from(*height)))
}

/// The point that a press at `position` takes.
pub fn point_at(
    curve: &CustomCurve,
    position: Point<Pixels>,
    area: Bounds<Pixels>,
) -> Option<usize> {
    let distances = points(curve).map(|at| {
        let away = place(at, area) - position;
        f32::from(away.x).hypot(f32::from(away.y))
    });
    let near = distances.enumerate().filter(|(_, away)| *away <= REACH);
    let (index, _) = near.min_by(|(_, one), (_, other)| one.total_cmp(other))?;
    Some(index)
}

/// The line as places in percent.
fn line(curve: &CustomCurve) -> Vec<(f64, f64)> {
    let mut line: Vec<(f64, f64)> = Vec::new();
    for (across, up) in points(curve) {
        if let Some((from, _)) = line.last().copied()
            && curve.smooth
        {
            line.extend((1..PIECES).map(|piece| {
                let between = from + (across - from) * f64::from(piece) / f64::from(PIECES);
                (between, curve.height_at(between))
            }));
        }
        line.push((across, up));
    }
    line
}

fn paint(curve: &CustomCurve, area: Bounds<Pixels>, colors: [Hsla; 3], full: bool, w: &mut Window) {
    let [grid, stroke, ground] = colors;
    // The middle of both directions, and the quarters in a large drawing.
    let parts: &[f32] = if full {
        &[0., 0.25, 0.5, 0.75, 1.]
    } else {
        &[0.5]
    };
    for part in parts {
        let thickness = if full && *part == 0.5 { 2. } else { 1. };
        let across = point(area.left(), area.top() + area.size.height * *part);
        w.paint_quad(fill(
            Bounds::new(across, size(area.size.width, px(thickness))),
            grid,
        ));
        let down = point(area.left() + area.size.width * *part, area.top());
        w.paint_quad(fill(
            Bounds::new(down, size(px(thickness), area.size.height)),
            grid,
        ));
    }
    let mut path = PathBuilder::stroke(px(if full { 2. } else { 1.5 }));
    for (index, at) in line(curve).into_iter().enumerate() {
        match index {
            0 => path.move_to(place(at, area)),
            _ => path.line_to(place(at, area)),
        }
    }
    if let Ok(path) = path.build() {
        w.paint_path(path, stroke);
    }
    if full {
        for at in points(curve) {
            let corner = place(at, area) - point(RADIUS, RADIUS);
            w.paint_quad(quad(
                Bounds::new(corner, size(RADIUS * 2., RADIUS * 2.)),
                Corners::all(RADIUS),
                ground,
                px(2.),
                stroke,
                Default::default(),
            ));
        }
    }
}

/// The curve in the space of its parent. `full` adds the points and more of a
/// grid.
pub fn drawing(curve: CustomCurve, full: bool, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let colors = [theme.border, theme.primary, theme.background];
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let area = if full { inside(bounds) } else { bounds };
            paint(&curve, area, colors, full, window);
        },
    )
    .size_full()
}

/// The part of a large drawing from -100% to 100%.
pub fn inside(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    bounds.inset(MARGIN)
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::CustomCurveEdit;

    use super::*;
    use crate::test_card::TestCard;

    #[test]
    fn finds_points_on_the_drawing() {
        let mut model = TestCard::new().model();
        let edit = CustomCurveEdit::Straight(45);
        model.edit_custom_curve(1, edit).unwrap();
        let curve = model.custom_curves().remove(0);
        let area = Bounds::new(point(px(10.), px(20.)), size(px(200.), px(200.)));
        assert_eq!(place((-100., -100.), area), point(px(10.), px(220.)));
        assert_eq!(percent_at(point(px(110.), px(20.)), area), (0, 100));
        assert_eq!(point_at(&curve, point(px(112.), px(125.)), area), Some(2));
        assert_eq!(point_at(&curve, point(px(112.), px(40.)), area), None);
        assert_eq!(line(&curve).len(), 5);
    }
}
