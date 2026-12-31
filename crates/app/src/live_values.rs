// SPDX-License-Identifier: GPL-3.0-or-later

//! What the simulated radio works out: its channels before and after their
//! limits, its logical switches and its global variables.

use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};
use gpui_component::{ActiveTheme, Sizable, button::ButtonGroup, h_flex, tooltip::Tooltip, v_flex};
use tx_workshop_model::{Condition, LogicalSwitch};
use tx_workshop_simulator::LiveVariable;

use crate::describe::number::Format;
use crate::describe::{Described, flight_modes, global_variables, logical_switches};
use crate::form;
use crate::simulator_panel::SimulatorPanel;
use crate::simulator_view::{heading, percent};

/// How far the bars of channels go to each side, for 150%.
const FURTHEST: f32 = 1536.;

/// The values that a narrow panel shows one kind of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Channels,
    LogicalSwitches,
    Variables,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Channels, Kind::LogicalSwitches, Kind::Variables];

    fn label(self) -> &'static str {
        match self {
            Kind::Channels => "Channels",
            Kind::LogicalSwitches => "Logical switches",
            Kind::Variables => "Variables",
        }
    }
}

fn text(variable: LiveVariable) -> String {
    let unit = if variable.is_percentage { "%" } else { "" };
    let format = match variable.decimals {
        0 => Format::Whole(unit),
        decimals => Format::Decimals(decimals, unit),
    };
    format.with_unit(variable.value.into())
}

/// Where a channel is in its bar, from 0 to 1.
fn place(value: i16) -> f32 {
    0.5 + (f32::from(value) / FURTHEST).clamp(-1., 1.) / 2.
}

fn is_set_up(switch: &LogicalSwitch) -> bool {
    switch.condition != Condition::None
}

impl SimulatorPanel {
    /// One kind of value at a time, for a narrow panel.
    pub(crate) fn live_values(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let kinds = Kind::ALL.map(|kind| (kind.label().into(), kind));
        let choose = |this: &mut Self, kind, cx: &mut Context<Self>| {
            this.live_kind = kind;
            cx.notify();
        };
        let tabs: ButtonGroup =
            form::one_of("live-values", kinds.into(), &self.live_kind, cx, choose);
        let tabs = tabs.xsmall().compact();
        v_flex()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(h_flex().child(tabs))
            .child(self.values_of(self.live_kind, cx))
    }

    /// All of them below each other, for next to the radio in a wide window.
    pub(crate) fn all_live_values(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mode = self.flight_mode_label(cx);
        v_flex().gap_4().children(Kind::ALL.map(|kind| {
            let title = match (kind, &mode) {
                (Kind::Variables, Some(mode)) => format!("Variables in {mode}"),
                _ => kind.label().to_owned(),
            };
            v_flex()
                .gap_2()
                .child(heading(title, cx))
                .child(self.values_of(kind, cx))
        }))
    }

    fn values_of(&self, kind: Kind, cx: &App) -> AnyElement {
        match kind {
            Kind::Channels => self.channel_values(cx).into_any_element(),
            Kind::LogicalSwitches => self.logical_switch_values(cx).into_any_element(),
            Kind::Variables => self.variable_values(cx).into_any_element(),
        }
    }

    /// The active flight mode by both of its names. `None` while the radio is
    /// off, or if its module can't tell.
    pub(crate) fn flight_mode_label(&self, cx: &App) -> Option<String> {
        let mode = self.live.flight_mode?;
        Some(match self.described(cx) {
            Some(model) => flight_modes::label(&model.flight_modes, mode),
            None => format!("FM{mode}"),
        })
    }

    fn channel_values(&self, cx: &App) -> impl IntoElement + use<> {
        let used = self.used_channels(cx);
        if used.is_empty() {
            return form::hint("No channel has a mix.", cx);
        }
        let theme = cx.theme();
        let (is_on, has_mixer) = (self.is_on(), !self.live.mixes.is_empty());
        let words = |value: Option<i16>| match value {
            Some(value) if is_on => percent(value),
            _ => "–".into(),
        };
        let number = |value: Option<i16>, id: String| {
            let text = words(value);
            div()
                .debug_selector(|| id)
                .w(px(44.))
                .flex_none()
                .text_right()
                .child(text)
        };
        let bars: Vec<_> = (used.into_iter())
            .map(|channel| {
                let output = self.live.channels.get(channel).copied();
                let mixer = self.live.mixes.get(channel).copied();
                let name = format!("CH{}", channel + 1);
                let to = place(output.unwrap_or(0));
                let bar = div()
                    .relative()
                    .flex_1()
                    .h(px(12.))
                    .child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .w_full()
                            .h(px(8.))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(theme.muted)
                            .child(
                                div()
                                    .absolute()
                                    .h_full()
                                    .left(relative(to.min(0.5)))
                                    .w(relative((to - 0.5).abs()))
                                    .bg(theme.primary),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .left(relative(0.5))
                                    .h_full()
                                    .w(px(1.))
                                    .bg(theme.muted_foreground),
                            ),
                    )
                    .children(mixer.map(|mixer| {
                        div()
                            .absolute()
                            .h_full()
                            .left(relative(place(mixer)))
                            // So that it stays inside at both ends.
                            .ml(px(-2. * place(mixer)))
                            .w(px(2.))
                            .bg(theme.warning)
                    }));
                let text = match has_mixer {
                    true => format!("{name}: mixer {}, output {}", words(mixer), words(output)),
                    false => format!("{name}: output {}", words(output)),
                };
                h_flex()
                    .id(SharedString::from(name.clone()))
                    .role(Role::Label)
                    .aria_value(text)
                    .gap_2()
                    .text_xs()
                    .child(div().w(px(36.)).flex_none().child(name.clone()))
                    .child(bar)
                    .when(has_mixer, |row| {
                        let number = number(mixer, format!("mixer-{name}"));
                        row.child(number.text_color(theme.muted_foreground))
                    })
                    .child(number(output, format!("output-{name}")))
            })
            .collect();
        let title = |text: &'static str| div().w(px(44.)).flex_none().text_right().child(text);
        v_flex()
            .gap_1()
            .when(has_mixer, |list| {
                let mark = div().w(px(2.)).h(px(10.)).bg(theme.warning);
                list.child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(mark)
                        .child(title("Mixer"))
                        .child(title("Output")),
                )
            })
            .children(bars)
    }

    fn logical_switch_values(&self, cx: &App) -> impl IntoElement + use<> {
        // Counted from 1.
        let on = |number: u8| {
            let index = usize::from(number).checked_sub(1)?;
            self.live.logical_switches.get(index).copied()
        };
        let shown: Vec<(u8, String, Option<SharedString>)> = match self.described(cx) {
            // The radio can have one that the table no longer has.
            Some(model) => (model.logical_switches.iter())
                .filter(|switch| is_set_up(switch) || on(switch.number) == Some(true))
                .map(|switch| {
                    let title = logical_switches::title(switch.number, model);
                    let summary = logical_switches::summary(switch, model);
                    (switch.number, title, Some(summary.into()))
                })
                .collect(),
            None => (1..=self.live.logical_switches.len() as u8)
                .filter(|number| on(*number) == Some(true))
                .map(|number| (number, format!("L{number:02}"), None))
                .collect(),
        };
        if shown.is_empty() {
            return form::hint(
                match self.other_model {
                    Some(_) => "No logical switch is on.",
                    None => "No logical switch is set up.",
                },
                cx,
            );
        }
        let theme = cx.theme();
        let chips = shown.into_iter().map(|(number, name, summary)| {
            let is_on = on(number);
            let state = match is_on {
                Some(true) => "on",
                Some(false) => "off",
                None => "not known",
            };
            let text = match &summary {
                Some(summary) => format!("{name} {state}, {summary}"),
                None => format!("{name} {state}"),
            };
            div()
                .id(SharedString::from(format!("logical-{name}")))
                .debug_selector(|| format!("logical-{name}-{state}"))
                .role(Role::Label)
                // The name of a text is its value.
                .aria_value(text)
                .w(px(40.))
                .text_center()
                .text_xs()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.input)
                .when(is_on == Some(true), |chip| {
                    chip.bg(theme.primary).text_color(theme.primary_foreground)
                })
                .when(is_on.is_none(), |chip| chip.opacity(0.5))
                .when_some(summary, |chip, summary| {
                    chip.tooltip(move |window, cx| Tooltip::new(summary.clone()).build(window, cx))
                })
                .child(name)
        });
        h_flex()
            .flex_wrap()
            .gap_1()
            .children(chips.collect::<Vec<_>>())
    }

    fn variable_values(&self, cx: &App) -> impl IntoElement + use<> {
        let values = &self.live.global_variables;
        let now = |number: usize| values.get(number).copied();
        let is_set = |number: usize| now(number).is_some_and(|now| now.value != 0);
        let shown: Vec<(usize, String)> = match self.described(cx) {
            Some(model) => (model.variables.iter())
                .map(|variable| (variable, usize::from(variable.number)))
                .filter(|(variable, number)| global_variables::is_used(variable) || is_set(*number))
                .map(|(variable, number)| (number, variable.name.clone()))
                .collect(),
            None => (0..values.len())
                .filter(|number| is_set(*number))
                .map(|number| (number, String::new()))
                .collect(),
        };
        let rows: Vec<_> = (shown.into_iter())
            .map(|(number, name)| {
                let title = format!("GV{}", number + 1);
                let value = match now(number) {
                    Some(now) => text(now),
                    None => "–".into(),
                };
                let words = match name.as_str() {
                    "" => format!("{title}: {value}"),
                    name => format!("{title} {name}: {value}"),
                };
                h_flex()
                    .id(SharedString::from(title.clone()))
                    .role(Role::Label)
                    .aria_value(words)
                    .gap_2()
                    .text_xs()
                    .child(div().w(px(36.)).flex_none().child(title.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    )
                    .child(
                        div()
                            .debug_selector(|| format!("value-{title}"))
                            .child(value),
                    )
            })
            .collect();
        if rows.is_empty() {
            return form::hint("No global variable has a name or a value.", cx);
        }
        v_flex().gap_1().children(rows)
    }

    /// The table's model, unless the radio runs another one.
    fn described<'a>(&self, cx: &'a App) -> Option<&'a Described> {
        let document = self.document().filter(|_| self.other_model.is_none())?;
        Some(document.read(cx).described())
    }
}
