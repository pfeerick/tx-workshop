// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws the simulator panel.

use gpui::{
    AnyElement, App, Bounds, Context, HitboxBehavior, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, Role, ScrollEvent,
    SharedString, Styled, Window, canvas, div, img, prelude::*, px, relative,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonGroup, ButtonVariants},
    h_flex,
    scroll::ScrollableElement,
    spinner::Spinner,
    switch::Switch as Toggle,
    v_flex,
};
use tx_workshop_model::{self as model, RadioType, SwitchLetter};
use tx_workshop_simulator::{Analog, Key, Position};

use crate::simulator_panel::{Drag, PanelEvent, Press, SimulatorPanel, Sync};

/// Wide enough for the T15's screen at its own size.
const WIDTH: Pixels = px(512.);
const NARROW_WIDTH: Pixels = px(380.);
/// Below this, the table needs the room more.
const WIDE_WINDOW: Pixels = px(1180.);
/// The most of the window's height that the radio's screen takes.
const SCREEN_PART: f32 = 0.6;
const PAD: Pixels = px(116.);
const HANDLE: Pixels = px(18.);
/// Scrolling this far turns the radio's wheel by one step.
const WHEEL_STEP: f32 = 24.;

/// The computer's keys for the radio's, while its screen has the focus.
fn key_for(name: &str, radio: &RadioType) -> Option<Key> {
    let key = match name {
        "enter" => Some(Key::ENTER),
        "escape" => Some(Key::EXIT),
        "pagedown" => Some(Key::NEXT_PAGE),
        "pageup" => Some(Key::PREVIOUS_PAGE),
        _ => None,
    }?;
    (radio.keys.iter().any(|(_, number)| *number == key.0)).then_some(key)
}

impl Render for SimulatorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = window.viewport_size().width >= WIDE_WINDOW;
        let room = window.viewport_size();
        let width = match (self.has_own_window, wide) {
            (true, _) => room.width,
            (false, true) => WIDTH,
            (false, false) => NARROW_WIDTH,
        };
        // In a wide window, leave room for the controls below the screen.
        let (across, down) = self.hardware.radio.screen;
        let tallest = room.height * SCREEN_PART;
        let screen_width = (width - px(32.)).min(tallest * (f32::from(across) / f32::from(down)));
        let error = self.error.clone().map(|error| note(error, true, cx));
        let (top, rest) = if self.is_ready(cx) {
            let top = v_flex().gap_3().children(self.sync_note(cx)).child(
                h_flex()
                    .justify_center()
                    .child(self.radio_screen(screen_width, cx)),
            );
            let rest = v_flex()
                .gap_3()
                .child(self.keys(cx))
                .child(self.sticks(cx))
                .child(self.switches(cx))
                .child(self.custom_buttons(cx))
                .child(self.outputs(cx))
                .child(self.module(cx));
            (Some(top), rest)
        } else {
            (None, v_flex().child(self.module_offer(cx)))
        };
        v_flex()
            .w(width)
            .flex_none()
            .h_full()
            .when(!self.has_own_window, |panel| {
                panel.border_l_1().border_color(cx.theme().border)
            })
            .child(self.header(cx))
            // The screen stays in view. It also couldn't use the mouse wheel
            // inside the part that scrolls, which takes the wheel for itself.
            .child(
                v_flex()
                    .flex_none()
                    .px_4()
                    .pb_3()
                    .gap_3()
                    .children(error)
                    .children(top),
            )
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .px_4()
                        .pb_4()
                        .overflow_y_scrollbar()
                        .child(rest),
                ),
            )
    }
}

impl SimulatorPanel {
    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_on = self.is_on();
        let label = if is_on { "Switch off" } else { "Switch on" };
        h_flex()
            .flex_none()
            .gap_2()
            .px_4()
            .py_2()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Simulated radio"),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .children(self.work(cx).map(|busy| {
                        h_flex()
                            .gap_2()
                            .child(Spinner::new().xsmall())
                            .child(format!("{busy}…"))
                    })),
            )
            .when(self.is_ready(cx), |header| {
                let button = Button::new("power").small().label(label);
                let button = if is_on {
                    button.outline()
                } else {
                    button.primary()
                };
                header.child(
                    button
                        .disabled(
                            self.work(cx).is_some()
                                || !self.has_model()
                                || self.has_radio_changes(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.is_on() {
                                this.stop(cx);
                            } else {
                                this.start(cx);
                            }
                        })),
                )
            })
            .child(self.move_button(cx))
    }

    /// Moves the panel to its own window, or back.
    fn move_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (icon, label, event) = if self.has_own_window {
            let label = "Put it back in the main window";
            ("icons/picture-in-picture-2.svg", label, PanelEvent::PutBack)
        } else {
            let label = "Show it in its own window";
            (
                "icons/square-arrow-out-up-right.svg",
                label,
                PanelEvent::PopOut,
            )
        };
        Button::new("move-simulator")
            .debug_selector(|| "move-simulator".into())
            .small()
            .ghost()
            .icon(Icon::empty().path(icon))
            .accessibility_label(label)
            .tooltip(label)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
    }

    /// What to do before a radio of this type can be simulated.
    fn module_offer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_known {
            return v_flex().child("The app can't simulate this radio yet.");
        }
        let radio = self.hardware.radio;
        let simulators = self.simulators.read(cx);
        let busy = simulators.busy(radio).is_some();
        let error = simulators.error(radio).map(|error| note(error, true, cx));
        v_flex()
            .gap_3()
            .children(error)
            .child(format!(
                "To simulate the radio, the app needs EdgeTX's simulator module for the {}. It is \
                 the radio's real firmware. The EdgeTX project makes it, under the GPL version 2, \
                 and it isn't part of TX Workshop.",
                radio.name
            ))
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("The download is 5 to 7 MB, from sim.edgetx.org."),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("download-module")
                            .small()
                            .primary()
                            .label("Download module")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.simulators
                                    .update(cx, |simulators, cx| simulators.download(radio, cx));
                            })),
                    )
                    .child(
                        Button::new("choose-module")
                            .small()
                            .outline()
                            .label("Choose a file")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.simulators.update(cx, |simulators, cx| {
                                    simulators.choose(radio, window, cx);
                                });
                            })),
                    ),
            )
    }

    fn module(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let installed = self.simulators.read(cx).installed(self.hardware.radio);
        v_flex()
            .pt_3()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(heading("Simulator module", cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .children(installed.map(|installed| installed.to_string())),
                    )
                    .child(
                        Button::new("show-simulators")
                            .small()
                            .outline()
                            .label("Manage simulators")
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(PanelEvent::ShowSimulators)),
                            ),
                    ),
            )
    }

    /// Says how the table and the radio compare, with what can be done about it.
    fn sync_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let busy = self.busy.is_some();
        if let Some(other) = &self.other_model {
            return Some(
                note(
                    format!(
                        "The radio now runs another model ({other}). Changes there don't reach \
                         the table. To go back, switch the radio off and on."
                    ),
                    false,
                    cx,
                )
                .into_any_element(),
            );
        }
        let has_changes = self.has_radio_changes();
        if busy || !(self.is_on() || has_changes) {
            return None;
        }
        let row = |text: SharedString, buttons: Vec<Button>| {
            v_flex()
                .gap_2()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().accent)
                .child(text)
                .child(h_flex().gap_2().children(buttons))
                .into_any_element()
        };
        let changed = match self.changed.as_str() {
            "" => "The model was changed on the radio".to_owned(),
            changed => format!("The {changed} were changed on the radio"),
        };
        match self.sync {
            Sync::Same => Some(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("The radio has the same mixes, inputs and outputs as the table.")
                    .into_any_element(),
            ),
            Sync::NotEditable => Some(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("The radio runs the model as it is on the card.")
                    .into_any_element(),
            ),
            Sync::TableChanged => Some(row(
                "The table has changes that the radio doesn't have yet. Sending them restarts \
                 the radio."
                    .into(),
                vec![
                    Button::new("send")
                        .small()
                        .primary()
                        .label("Send to radio")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(PanelEvent::Send))),
                ],
            )),
            Sync::RadioChanged => Some(row(
                format!("{changed}.").into(),
                vec![
                    Button::new("use")
                        .small()
                        .primary()
                        .label("Use in table")
                        .on_click(cx.listener(|this, _, _, cx| this.ask_to_use(cx))),
                    Button::new("discard")
                        .small()
                        .outline()
                        .label("Discard")
                        .on_click(cx.listener(|this, _, _, cx| this.discard_radio_changes(cx))),
                ],
            )),
            Sync::BothChanged => Some(row(
                format!("{changed}, and the table has changes of its own.").into(),
                vec![
                    Button::new("compare")
                        .small()
                        .primary()
                        .label("Compare")
                        .on_click(cx.listener(|this, _, _, cx| this.ask_to_compare(cx))),
                ],
            )),
        }
    }

    fn radio_screen(&self, width: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let (dots_across, dots_down) = self.hardware.radio.screen;
        let height = width * (f32::from(dots_down) / f32::from(dots_across));
        let screen = div()
            .id("radio-screen")
            .debug_selector(|| "radio-screen".into())
            .relative()
            .w(width)
            .h(height)
            .rounded(px(4.))
            .overflow_hidden()
            .bg(gpui::black())
            .border_1()
            .border_color(cx.theme().border)
            .role(Role::Image)
            .aria_label("The radio's screen")
            .track_focus(&self.focus)
            .focus(|style| style.border_color(cx.theme().ring));
        let Some(picture) = self.picture.clone() else {
            return screen
                .flex()
                .items_center()
                .justify_center()
                .text_color(gpui::white().opacity(0.6))
                .child(if self.has_model() {
                    "Off"
                } else {
                    "Open a card with a model to switch the radio on."
                });
        };
        screen
            .child(img(picture).size_full())
            .child(self.drag_area(Drag::Screen, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                // Scrolling down gives negative numbers.
                this.scrolled -= f32::from(event.delta.pixel_delta(px(WHEEL_STEP)).y);
                let steps = (this.scrolled / WHEEL_STEP).trunc();
                this.scrolled -= steps * WHEEL_STEP;
                this.scroll(steps as i32);
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let name = event.keystroke.key.as_str();
                match (key_for(name, self.hardware.radio), name) {
                    (Some(key), _) => this.press(Press::Key(key), cx),
                    (None, "up" | "left") => this.scroll(-1),
                    (None, "down" | "right") => this.scroll(1),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _, cx| {
                if let Some(key) = key_for(&event.keystroke.key, self.hardware.radio) {
                    this.release(Press::Key(key), cx);
                }
            }))
    }

    fn keys(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let wheel = |id: &'static str, label: &'static str, steps: i32| {
            Button::new(id)
                .small()
                .outline()
                .label(label)
                .disabled(!self.is_on())
                .on_click(cx.listener(move |this, _, _, _| this.scroll(steps)))
        };
        let (back, forward) = (
            wheel("wheel-back", "Wheel −", -1),
            wheel("wheel-forward", "Wheel +", 1),
        );
        h_flex()
            .flex_wrap()
            .gap_1()
            .children(
                (self.hardware.radio.keys.iter())
                    .map(|(label, key)| self.hold_button(label, Press::Key(Key(*key)), false, cx)),
            )
            .child(back)
            .child(forward)
    }

    /// A button that stays down for as long as the mouse does, for long presses.
    fn hold_button(
        &self,
        label: &'static str,
        press: Press,
        lit: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let down = self.is_pressed(press);
        div()
            .id(label)
            .debug_selector(|| format!("press-{label}"))
            .role(Role::Button)
            .aria_label(label)
            .px_2()
            .py_1()
            .min_w(px(40.))
            .text_center()
            .text_xs()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.input)
            .when(lit, |button| {
                button
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground)
            })
            .when(down, |button| button.border_color(theme.ring).opacity(0.7))
            .when(!self.is_on(), |button| button.opacity(0.5))
            .child(label)
            .tab_index(0)
            .focus_visible({
                let ring = theme.ring;
                move |style| style.border_color(ring)
            })
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.press(press, cx);
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(move |this, event: &gpui::KeyUpEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.release(press, cx);
                }
            }))
            // From a screen reader, which can't hold a button down.
            .on_a11y_action(gpui::AccessibleAction::Click, {
                let panel = cx.entity().downgrade();
                move |_, _, cx| {
                    let _ = panel.update(cx, |this, cx| {
                        this.press(press, cx);
                        this.release(press, cx);
                    });
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.press(press, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.release(press, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.release(press, cx)),
            )
    }

    fn sticks(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // What the sticks control: across and up on the left, then on the right.
        let names = match self.stick_mode {
            0 => [["Rud", "Ele"], ["Ail", "Thr"]],
            2 => [["Ail", "Ele"], ["Rud", "Thr"]],
            3 => [["Ail", "Thr"], ["Rud", "Ele"]],
            _ => [["Rud", "Thr"], ["Ail", "Ele"]],
        };
        let knobs: Vec<_> = (self.hardware.knobs())
            .map(|(number, place)| self.knob(place.label, number as u8, cx))
            .collect();
        h_flex()
            .items_start()
            .justify_between()
            .gap_3()
            .child(self.stick(
                Drag::LeftStick,
                [Analog::LeftStickAcross, Analog::LeftStickUp],
                names[0],
                cx,
            ))
            .child(
                v_flex().flex_1().min_w_0().gap_3().children(knobs).child(
                    Toggle::new("hold-sticks")
                        .small()
                        .label("Hold sticks")
                        .checked(self.hold_sticks)
                        .on_change(cx.listener(|this, hold: &bool, _, cx| {
                            this.set_hold_sticks(*hold, cx);
                        })),
                ),
            )
            .child(self.stick(
                Drag::RightStick,
                [Analog::RightStickAcross, Analog::RightStickUp],
                names[1],
                cx,
            ))
    }

    fn stick(
        &self,
        drag: Drag,
        inputs: [Analog; 2],
        names: [&str; 2],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let [across, up] = inputs.map(|input| self.controls.analog(input));
        let place = |value: i16| (f32::from(value) + 1024.) / 2048.;
        let area = self.drag_area(drag, cx);
        let theme = cx.theme();
        let line = theme.border;
        v_flex()
            .flex_none()
            .items_center()
            .gap_1()
            .child(
                div()
                    .debug_selector(|| format!("{drag:?}"))
                    .relative()
                    .size(PAD)
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.input)
                    .bg(theme.muted)
                    .child(
                        div()
                            .absolute()
                            .left(relative(0.5))
                            .h_full()
                            .w(px(1.))
                            .bg(line),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(relative(0.5))
                            .w_full()
                            .h(px(1.))
                            .bg(line),
                    )
                    .child(
                        div()
                            .absolute()
                            .left((PAD - HANDLE) * place(across))
                            .top((PAD - HANDLE) * (1. - place(up)))
                            .size(HANDLE)
                            .rounded_full()
                            .bg(theme.primary),
                    )
                    .child(area),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} {}, {} {}",
                        names[0],
                        percent(across),
                        names[1],
                        percent(up)
                    )),
            )
    }

    fn knob(
        &self,
        name: &'static str,
        number: u8,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let position = self.controls.analog(Analog::Knob(number));
        let area = self.drag_area(Drag::Knob(number), cx);
        let theme = cx.theme();
        v_flex()
            .gap_1()
            .child(
                h_flex().justify_between().text_xs().child(name).child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(percent(position)),
                ),
            )
            .child(
                div()
                    .debug_selector(|| name.into())
                    .relative()
                    .h(px(14.))
                    .w_full()
                    .rounded_full()
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.input)
                    .bg(theme.muted)
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative((f32::from(position) + 1024.) / 2048.))
                            .bg(theme.primary),
                    )
                    .child(area),
            )
    }

    /// Covers its parent and follows the mouse from a press on it until the
    /// release, also outside it.
    fn drag_area(&self, what: Drag, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let panel = cx.entity();
        let part = |position: gpui::Point<Pixels>, bounds: Bounds<Pixels>| {
            let from = position - bounds.origin;
            (from.x / bounds.size.width, from.y / bounds.size.height)
        };
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                window.on_mouse_event({
                    let panel = panel.clone();
                    move |event: &MouseDownEvent, phase, window, cx| {
                        if phase.bubble()
                            && event.button == MouseButton::Left
                            && hitbox.is_hovered(window)
                        {
                            let (x, y) = part(event.position, bounds);
                            panel.update(cx, |this, cx| this.drag_to(what, x, y, cx));
                        }
                    }
                });
                window.on_mouse_event({
                    let panel = panel.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() && panel.read(cx).is_dragging(what) {
                            let (x, y) = part(event.position, bounds);
                            panel.update(cx, |this, cx| {
                                // The release can happen outside the window.
                                if event.pressed_button == Some(MouseButton::Left) {
                                    this.drag_to(what, x, y, cx);
                                } else {
                                    this.end_drag(cx);
                                }
                            });
                        }
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture()
                        && event.button == MouseButton::Left
                        && panel.read(cx).is_dragging(what)
                    {
                        panel.update(cx, |this, cx| this.end_drag(cx));
                    }
                });
            },
        )
        // Without a place, it would come after what its parent already shows.
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn switches(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().items_start().justify_between().children(
            (self.hardware.switches())
                .map(|switch| self.switch(switch, cx))
                .collect::<Vec<_>>(),
        )
    }

    fn switch(&self, switch: SwitchLetter, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let positions = (self.hardware.switch(switch).positions().iter()).map(|at| match at {
            model::Position::Up => ("↑", Position::Up),
            model::Position::Middle => ("–", Position::Middle),
            model::Position::Down => ("↓", Position::Down),
        });
        let positions: Vec<_> = positions.collect();
        let now = self.switch_position(switch);
        let name = switch.to_string();
        let springs_back = self.hardware.springs_back(switch);
        let held = self.is_held(switch);
        let panel = cx.entity().downgrade();
        let control = ButtonGroup::new(SharedString::from(format!("switch-{name}")))
            .outline()
            .compact()
            .xsmall()
            .layout(gpui::Axis::Vertical)
            .children(positions.iter().map(|(label, position)| {
                let button = Button::new(*label)
                    .label(*label)
                    .accessibility_label(format!("{name} {position:?}"))
                    .debug_selector(|| format!("{name}-{position:?}"))
                    .selected(now == *position);
                if springs_back && !held {
                    momentary(button, switch, *position, cx)
                } else {
                    button
                }
            }))
            .when(!springs_back || held, |group| {
                group.on_click(move |selected: &Vec<usize>, _, cx| {
                    if let Some((_, position)) = selected.first().and_then(|at| positions.get(*at))
                    {
                        let _ = panel.update(cx, |this, cx| this.set_switch(switch, *position, cx));
                    }
                })
            });
        let lock = springs_back.then(|| {
            let icon = match held {
                true => "icons/lock.svg",
                false => "icons/lock-open.svg",
            };
            Button::new(SharedString::from(format!("hold-{name}")))
                .icon(Icon::empty().path(icon))
                .xsmall()
                .ghost()
                .selected(held)
                .toggled(held)
                .accessibility_label(format!("Hold {name}"))
                .debug_selector(|| format!("hold-{name}"))
                .tooltip(match held {
                    true => format!("{name} stays where you put it. Click to let it spring back."),
                    false => format!("{name} springs back up. Click to make it stay."),
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_held(switch, !held, cx)))
        });
        v_flex()
            .items_center()
            .gap_1()
            .child(div().text_xs().child(name))
            .child(control)
            .children(lock)
    }

    fn custom_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        const NAMES: [&str; 6] = ["SW1", "SW2", "SW3", "SW4", "SW5", "SW6"];
        h_flex()
            .gap_1()
            .children((0..).zip(NAMES).map(|(number, name)| {
                let lit = self.buttons.get(usize::from(number)) == Some(&true);
                self.hold_button(name, Press::Button(number), lit, cx)
            }))
    }

    fn outputs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let used = self.used_channels(cx);
        let theme = cx.theme();
        let is_on = self.is_on();
        let bars = used.iter().map(|&channel| {
            let value = self.channels.get(channel).copied().unwrap_or(0);
            // Up to 150% to each side of the middle.
            let part = (f32::from(value) / 1536.).clamp(-1., 1.) / 2.;
            h_flex()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .w(px(36.))
                        .flex_none()
                        .child(format!("CH{}", channel + 1)),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .h(px(8.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(theme.muted)
                        .when(is_on, |bar| {
                            bar.child(
                                div()
                                    .absolute()
                                    .h_full()
                                    .left(relative(0.5 + part.min(0.)))
                                    .w(relative(part.abs()))
                                    .bg(theme.primary),
                            )
                        })
                        .child(
                            div()
                                .absolute()
                                .left(relative(0.5))
                                .h_full()
                                .w(px(1.))
                                .bg(theme.muted_foreground),
                        ),
                )
                .child(div().w(px(48.)).flex_none().text_right().child(if is_on {
                    percent(value)
                } else {
                    "–".into()
                }))
        });
        let bars: Vec<_> = bars.collect();
        v_flex()
            .gap_1()
            .child(heading("Channel outputs", cx))
            .when(bars.is_empty(), |list| {
                list.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("No channel has a mix."),
                )
            })
            .children(bars)
    }
}

fn heading(text: &'static str, cx: &App) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

fn note(text: impl Into<SharedString>, is_error: bool, cx: &App) -> gpui::Div {
    let color = if is_error {
        cx.theme().danger
    } else {
        cx.theme().warning
    };
    div()
        .p_2()
        .rounded(cx.theme().radius)
        .bg(color.opacity(0.12))
        .child(text.into())
}

fn percent(value: i16) -> String {
    format!("{:.0}%", f32::from(value) / 10.24)
}

/// Makes a button hold a switch in a position only while it is pressed.
fn momentary(
    button: Button,
    switch: SwitchLetter,
    position: Position,
    cx: &mut Context<SimulatorPanel>,
) -> Button {
    button
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.press_switch(switch, position, cx)),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.release_switch(switch, cx)),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.release_switch(switch, cx)),
        )
        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                this.press_switch(switch, position, cx);
                cx.stop_propagation();
            }
        }))
        .on_key_up(cx.listener(move |this, event: &gpui::KeyUpEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                this.release_switch(switch, cx);
            }
        }))
        // A screen reader's click presses and lets go of the mouse, but only if
        // the button says that it takes clicks.
        .on_click(|_, _, _| {})
}
