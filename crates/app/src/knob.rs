// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulated radio's round knobs.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, HitboxBehavior, HoverListenerMode, Hsla, PathBuilder, Pixels,
    Point, ScrollEvent, Window, canvas, div, fill, point, px, size,
};
use gpui_component::{ActiveTheme, tooltip::Tooltip, v_flex};
use tx_workshop_simulator::Analog;

use crate::simulator_panel::{Drag, SimulatorPanel};
use crate::simulator_view::percent;

/// How wide and high a knob is.
pub const KNOB: Pixels = px(40.);
/// It turns by three quarters of a circle, from its lower left to its lower right.
const FIRST_ANGLE: f32 = 135.;
const TURN: f32 = 270.;
/// How far the knob goes for each pixel that the wheel scrolls.
const WHEEL: f32 = 4.;
/// How far a wheel scrolls for each line, if it counts in lines.
const LINE: Pixels = px(24.);

impl SimulatorPanel {
    pub(crate) fn knob(
        &self,
        name: &'static str,
        input: Analog,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let position = self.controls.analog(input);
        let area = self.drag_area(Drag::Turn(input), cx);
        let wheel_area = self.wheel_area(input, cx);
        let theme = cx.theme();
        let dial = dial(position, theme.input, theme.muted, theme.primary);
        let knob = div()
            .id(name)
            .debug_selector(|| name.into())
            .relative()
            .size(KNOB)
            .child(dial)
            .child(area)
            .child(wheel_area)
            // It would cover the value while that changes.
            .when(!self.is_dragged(input), |knob| {
                knob.tooltip(|window, cx| {
                    let help = |_: &mut Window, _: &mut App| {
                        let text = "Drag up or down, or scroll. Double-click for the middle.";
                        div().debug_selector(|| "knob-help".into()).child(text)
                    };
                    Tooltip::element(help).build(window, cx)
                })
            })
            .on_mouse_move(cx.listener(move |this, _, _, _| this.pointed_at = Some(input)))
            // A key on the keyboard doesn't move the mouse away.
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, is_over: &bool, _, _| {
                if !is_over && this.pointed_at == Some(input) {
                    this.pointed_at = None;
                }
            }));
        v_flex()
            .w(KNOB)
            .flex_none()
            .items_center()
            .text_xs()
            .child(name)
            .child(knob)
            .child(
                div()
                    .whitespace_nowrap()
                    .text_color(theme.muted_foreground)
                    .child(percent(position)),
            )
            .into_any_element()
    }

    /// Covers its parent and turns the knob with the scroll wheel.
    fn wheel_area(&self, input: Analog, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let panel = cx.entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    // The panel scrolls too, and that can bring the knob under a
                    // mouse that nobody moved.
                    if phase.capture()
                        && hitbox.should_handle_scroll(window)
                        && panel.read(cx).pointed_at == Some(input)
                    {
                        // Later would be too late, because the panel takes it
                        // right after what is in it.
                        cx.stop_propagation();
                        let up = event.delta.pixel_delta(LINE).y;
                        panel.update(cx, |this, cx| {
                            this.scroll_knob(input, f32::from(up) * WHEEL, cx);
                        });
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// How far a position is around the knob, in degrees from the right and clockwise.
fn angle(position: i16) -> f32 {
    FIRST_ANGLE + TURN * (f32::from(position) + 1024.) / 2048.
}

fn dial(position: i16, line: Hsla, body: Hsla, mark: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let centre = bounds.center();
            let now = angle(position);
            let rim = KNOB / 2. - px(2.);
            arc(centre, rim, FIRST_ANGLE..FIRST_ANGLE + TURN, line, window);
            arc(centre, rim, FIRST_ANGLE..now, mark, window);
            let radius = rim - px(5.);
            let corner = centre - point(radius, radius);
            let circle = Bounds::new(corner, size(radius * 2., radius * 2.));
            window.paint_quad(
                fill(circle, body)
                    .corner_radii(radius)
                    .border_widths(px(1.))
                    .border_color(line),
            );
            let mut path = PathBuilder::stroke(px(2.5));
            path.move_to(around(centre, radius * 0.3, now));
            path.line_to(around(centre, radius - px(2.), now));
            if let Ok(path) = path.build() {
                window.paint_path(path, mark);
            }
        },
    )
    .size_full()
}

/// The place at an angle and a distance from the middle.
fn around(centre: Point<Pixels>, radius: Pixels, angle: f32) -> Point<Pixels> {
    let (down, right) = angle.to_radians().sin_cos();
    centre + point(radius * right, radius * down)
}

fn arc(
    centre: Point<Pixels>,
    radius: Pixels,
    angles: std::ops::Range<f32>,
    colour: Hsla,
    window: &mut Window,
) {
    let span = angles.end - angles.start;
    if span < 1. {
        return;
    }
    let mut path = PathBuilder::stroke(px(3.));
    path.move_to(around(centre, radius, angles.start));
    let end = around(centre, radius, angles.end);
    path.arc_to(point(radius, radius), px(0.), span > 180., true, end);
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_knob_points_up_in_its_middle() {
        let centre = point(px(100.), px(100.));
        let place = |position| {
            let place = around(centre, px(10.), angle(position)) - centre;
            (f32::from(place.x).round(), f32::from(place.y).round())
        };
        assert_eq!(place(0), (0., -10.));
        assert_eq!(place(-1024), (-7., 7.));
        assert_eq!(place(1024), (7., 7.));
    }
}
