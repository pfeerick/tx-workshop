// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulated radio's trims: two buttons for each, with a mark between them
//! that shows where it is in the active flight mode.

use gpui::{
    AnyElement, Axis, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    SharedString, Styled, div, prelude::*, px, relative,
};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use tx_workshop_model::TrimUse;
use tx_workshop_simulator::TrimButton;

use crate::simulator_panel::{Press, SimulatorPanel};

/// How thick a trim is, next to a stick or below it.
pub const THICKNESS: Pixels = px(22.);
/// The mark that shows where the trim is.
const MARK: Pixels = px(4.);

/// The trims that belong to the sticks, or to a car's wheel and trigger. The
/// others have no place of their own.
pub fn beside_sticks(is_car: bool) -> u8 {
    if is_car { 2 } else { 4 }
}

impl SimulatorPanel {
    /// Where a trim is, in its own steps. `None` if the active flight mode doesn't
    /// use it, which the radio itself reports as 0.
    fn trim_value(&self, trim: u8) -> Option<i16> {
        let value = self.live.trims.get(usize::from(trim)).copied()?;
        let place = (self.hardware.radio).trim_in_model(trim, self.stick_mode);
        let uses = |mode: u8| {
            let mode = self.flight_modes.get(usize::from(mode))?;
            Some(mode.trims.get(place?)?.uses)
        };
        let mut used = self.live.flight_mode.and_then(uses);
        // Two flight modes can use each other's, so don't follow them forever.
        for _ in &self.flight_modes {
            if let Some(TrimUse::Of(other)) = used {
                used = uses(other);
            }
        }
        match used {
            Some(TrimUse::None | TrimUse::ThreePosition) => None,
            _ => Some(value),
        }
    }

    pub(crate) fn trim_text(&self, trim: u8) -> String {
        match self.trim_value(trim) {
            Some(0) => "0".into(),
            Some(value) => format!("{value:+}"),
            None => "–".into(),
        }
    }

    /// A trim as long as its parent, counted from 0. `name` says what it is for,
    /// to people who can't see its place.
    pub(crate) fn trim(
        &self,
        trim: u8,
        name: &str,
        axis: Axis,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_across = axis == Axis::Horizontal;
        let (lower, raise) = match is_across {
            true => (
                (IconName::ChevronLeft, "left"),
                (IconName::ChevronRight, "right"),
            ),
            false => ((IconName::ChevronDown, "down"), (IconName::ChevronUp, "up")),
        };
        let button = |up: bool, (icon, way): (IconName, &str), cx: &mut Context<Self>| {
            let theme = cx.theme();
            let (radius, border, ring) = (theme.radius, theme.input, theme.ring);
            let press = Press::Trim(TrimButton { trim, up });
            let down = self.is_pressed(press);
            let label = SharedString::from(format!("{name} {way}"));
            let selector = format!("trim-{}-{}", trim + 1, if up { "up" } else { "down" });
            let button = div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(|| selector)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(THICKNESS)
                .rounded(radius)
                .border_1()
                .border_color(border)
                .when(down, |button| button.border_color(ring).opacity(0.7))
                .when(!self.is_on(), |button| button.opacity(0.5))
                .child(Icon::new(icon).xsmall());
            self.holdable(button, label, press, cx).into_any_element()
        };
        let lower = button(false, lower, cx);
        let raise = button(true, raise, cx);

        let theme = cx.theme();
        let range = f32::from(self.live.trim_range.max(1));
        let mark = self.trim_value(trim).map(|value| {
            let part = (f32::from(value) / range).clamp(-1., 1.) / 2. + 0.5;
            let mark = div().absolute().rounded_full().bg(theme.primary);
            // The margins keep it inside at both ends.
            match is_across {
                true => (mark.h_full().w(MARK))
                    .left(relative(part))
                    .ml(-MARK * part),
                false => (mark.w_full().h(MARK))
                    .top(relative(1. - part))
                    .mt(-MARK * (1. - part)),
            }
        });
        let middle = div().absolute().bg(theme.border);
        let track = div()
            .relative()
            .flex_1()
            .rounded(theme.radius)
            .bg(theme.muted)
            .child(match is_across {
                true => middle.left(relative(0.5)).h_full().w(px(1.)),
                false => middle.top(relative(0.5)).w_full().h(px(1.)),
            })
            .children(mark);
        let all = match is_across {
            true => (h_flex().w_full().h(THICKNESS))
                .child(lower)
                .child(track.h(px(10.)))
                .child(raise),
            false => (v_flex().h_full().w(THICKNESS))
                .items_center()
                .child(raise)
                .child(track.w(px(10.)))
                .child(lower),
        };
        all.id(("trim", usize::from(trim)))
            .role(Role::Group)
            .aria_label(format!("{name}, {}", self.trim_text(trim)))
            .gap(px(3.))
            .into_any_element()
    }

    /// Those that don't belong to a stick, as many as there are.
    pub(crate) fn other_trims(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let radio = self.hardware.radio;
        let trims = beside_sticks(radio.is_for_cars())..radio.trims;
        let trims: Vec<_> = trims
            .map(|trim| {
                let name = format!("T{}", trim + 1);
                let value = div()
                    .w(px(32.))
                    .flex_none()
                    .text_right()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.trim_text(trim));
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(div().w(px(16.)).flex_none().child(name.clone()))
                    .child(div().flex_1().min_w_0().child(self.trim(
                        trim,
                        &name,
                        Axis::Horizontal,
                        cx,
                    )))
                    .child(value)
            })
            .collect();
        let grid = div().grid().grid_cols(2).gap_x_4().gap_y_2();
        (!trims.is_empty()).then(|| grid.children(trims))
    }
}
