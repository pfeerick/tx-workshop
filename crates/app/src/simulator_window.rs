// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulated radio in a window of its own.

use gpui::{Context, Entity, IntoElement, Render, Window, div, prelude::*};
use gpui_component::ActiveTheme as _;

use crate::simulator_panel::SimulatorPanel;
use crate::window_place::{Keeper, Which};

pub struct SimulatorWindow {
    panel: Entity<SimulatorPanel>,
    _place: Entity<Keeper>,
}

impl SimulatorWindow {
    pub fn new(
        panel: Entity<SimulatorPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SimulatorWindow {
        SimulatorWindow {
            panel,
            _place: cx.new(|cx| Keeper::new(Which::Simulator, window, cx)),
        }
    }
}

impl Render for SimulatorWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.panel.clone())
    }
}
