// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws the simulator panel.

use gpui::{
    AnyElement, App, Bounds, Context, HitboxBehavior, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, Role, ScrollEvent,
    SharedString, Size, Styled, Window, canvas, div, img, prelude::*, px, relative, size,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonGroup, ButtonVariants},
    h_flex,
    menu::{DropdownMenu, PopupMenuItem},
    scroll::{ScrollableElement, Scrollbar, ScrollbarMode},
    slider::Slider,
    spinner::Spinner,
    switch::Switch as Toggle,
    v_flex,
};
use tx_workshop_model::{self as model, KnobType, RadioType, SwitchLetter};
use tx_workshop_simulator::{Analog, Key, Position, fixed_position, position_of};

use crate::describe::buttons;
use crate::form;
use crate::packs::language_name;
use crate::radio_document;
use crate::simulator_panel::{Drag, PanelEvent, Press, SimulatorPanel, Sync};
use crate::zoom::Zoom;

/// Wide enough for the T15's screen at its own size.
const WIDTH: Pixels = px(514.);
const NARROW_WIDTH: Pixels = px(380.);
/// Below this, the table needs the room more.
const WIDE_WINDOW: Pixels = px(1330.);
/// The most of the window's height that the radio's screen takes.
const SCREEN_PART: f32 = 0.6;
const UPRIGHT_SCREEN_PART: f32 = 0.5;
/// What the controls below a screen that is zoomed in keep of the window.
const SMALLEST_REST: Pixels = px(280.);
/// A scroll bar's width.
const BAR: Pixels = Scrollbar::width();
/// Around the radio's screen.
const BORDERS: Pixels = px(2.);
const PAD: Pixels = px(116.);
const HANDLE: Pixels = px(18.);
/// Knobs and sliders.
const MOST_BETWEEN_STICKS: usize = 4;
/// Scrolling this far turns the radio's wheel by one step.
const WHEEL_STEP: f32 = 24.;

/// How much of a screen of this size there is room for, and whether that needs
/// scroll bars across and down.
fn part_shown(size: Size<Pixels>, room: Size<Pixels>) -> (Size<Pixels>, bool, bool) {
    // Fitting a screen rounds its size.
    let exceeds = |size: Pixels, room: Pixels| size > room + px(0.5);
    let bar = |shown: bool| if shown { BAR } else { px(0.) };
    let across = exceeds(size.width, room.width);
    let down = exceeds(size.height, room.height - bar(across));
    let across = across || exceeds(size.width, room.width - bar(down));
    let rest = gpui::size(room.width - bar(down), room.height - bar(across));
    (size.min(&rest), across, down)
}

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
        let dots = self.hardware.radio.screen;
        let zoom = self.zoom();
        let part = if dots.1 > dots.0 {
            UPRIGHT_SCREEN_PART
        } else {
            SCREEN_PART
        };
        let tallest = match zoom {
            Zoom::Fit => room.height * part,
            // Someone who wants it large can do with less of the rest.
            Zoom::Times(_) => (room.height * part).max(room.height - SMALLEST_REST),
        };
        let screen_room = size(width - px(32.) - BORDERS, tallest - BORDERS);
        let screen_size = zoom.size(dots, screen_room);
        let scale = screen_size.width / px(f32::from(dots.0)) * window.scale_factor();
        self.sharpen(scale, cx);
        let error = self.error.clone().map(|error| note(error, true, cx));
        let (top, rest) = if self.is_ready(cx) {
            let top = v_flex()
                .gap_3()
                .children(self.sync_note(cx))
                .children(self.settings_note(cx))
                .child(h_flex().justify_center().child(self.radio_screen(
                    screen_size,
                    screen_room,
                    cx,
                )));
            let rest = v_flex()
                .gap_3()
                .children(self.keys(cx))
                .child(self.sound(cx))
                .child(self.sticks(cx))
                .child(self.switches(cx))
                .children(self.custom_buttons(cx))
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
            // A narrow panel has no room for both.
            .child(div().flex_1().min_w_0().map(|title| {
                match self.work(cx) {
                    Some(busy) => title.child(
                        h_flex()
                            .gap_2()
                            .text_color(cx.theme().muted_foreground)
                            .child(Spinner::new().xsmall())
                            .child(div().min_w_0().truncate().child(format!("{busy}…"))),
                    ),
                    None => title
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Simulated radio"),
                }
            }))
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
            .when(self.is_ready(cx), |header| header.child(self.zoom_menu(cx)))
            .child(self.move_button(cx))
    }

    /// How large to show the radio's screen.
    fn zoom_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, now) = (cx.weak_entity(), self.zoom());
        Button::new("zoom")
            .debug_selector(|| "zoom".into())
            .small()
            .ghost()
            .label(now.label())
            .accessibility_label("Zoom")
            .tooltip("How large the radio's screen is")
            .dropdown_caret(true)
            // Without this, a screen reader can't press the button.
            .on_click(|_, _, _| {})
            .dropdown_menu(move |menu, _, _| {
                Zoom::ALL.into_iter().fold(menu, |menu, zoom| {
                    let this = this.clone();
                    let item = PopupMenuItem::new(zoom.label()).checked(zoom == now);
                    menu.item(item.on_click(move |_, _, cx| {
                        let _ = this.update(cx, |this, cx| this.set_zoom(zoom, cx));
                    }))
                })
            })
    }

    /// How loud the radio is on this computer.
    fn sound(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = self.volume.is_muted();
        let (icon, label) = match muted {
            true => ("icons/volume-x.svg", "Turn the sound on"),
            false => ("icons/volume-2.svg", "Turn the sound off"),
        };
        let text = match muted {
            true => "Off".to_owned(),
            false => format!("{}%", self.volume.percent()),
        };
        let mute = Button::new("mute")
            .debug_selector(|| "mute".into())
            .small()
            .ghost()
            .icon(Icon::empty().path(icon))
            .accessibility_label(label)
            .tooltip(label)
            .on_click(cx.listener(move |this, _, _, cx| this.mute(!muted, cx)));
        let slider = Slider::new(&self.volume_slider)
            .accessibility_label("Volume on this computer")
            .disabled(muted);
        let note = self.no_sound.clone();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(mute)
                    .child(
                        div()
                            .w(px(140.))
                            .debug_selector(|| "volume".into())
                            .child(slider),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(text),
                    ),
            )
            .children(note.map(|note| form::hint(note, cx)))
            .children(self.missing_voice().map(|language| {
                h_flex()
                    .gap_2()
                    .debug_selector(|| "missing-voice".into())
                    .child(div().flex_1().min_w_0().child(form::hint(
                        format!(
                            "The radio can't speak, because it has no {} voice.",
                            language_name(language)
                        ),
                        cx,
                    )))
                    .child(
                        Button::new("get-voice")
                            .small()
                            .outline()
                            .label("Get a voice")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PanelEvent::ShowPacks))),
                    )
            }))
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
        let row = |text: SharedString, buttons| question(text, buttons, cx);
        let changed = match self.changed.as_str() {
            "" => "The model was changed on the radio".to_owned(),
            changed => format!("The {changed} were changed on the radio"),
        };
        match self.sync {
            Sync::Same if self.has_new_settings || !self.changed_settings.is_empty() => None,
            Sync::Same => Some(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("The radio has the same settings as the tables.")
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

    /// Says how the radio's own settings compare with those in the app.
    fn settings_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.busy.is_some() {
            return None;
        }
        if !self.changed_settings.is_empty() {
            let names = radio_document::names(&self.changed_settings);
            let both = self
                .changed_settings
                .iter()
                .any(|change| change.is_conflict);
            let more = match both {
                true => {
                    " Using them replaces what you changed here, or what would get the same use as \
                     another, such as two ports."
                }
                false => "",
            };
            let text = format!("The radio's settings were changed on the radio: {names}.{more}");
            let buttons = vec![
                Button::new("use-settings")
                    .small()
                    .primary()
                    .label("Use in the app")
                    .debug_selector(|| "use-settings".into())
                    .on_click(cx.listener(|this, _, _, cx| this.use_settings(cx))),
                Button::new("discard-settings")
                    .small()
                    .outline()
                    .label("Discard")
                    .on_click(cx.listener(|this, _, _, cx| this.discard_settings(cx))),
            ];
            return Some(question(text.into(), buttons, cx));
        }
        if self.has_damaged_settings && self.is_on() {
            let text = "The simulated radio left its settings damaged, probably because it stopped \
                        while it wrote them. So the app can't tell what was changed there. It gets \
                        the settings from the app when it restarts.";
            let restart = Button::new("restart-damaged")
                .small()
                .primary()
                .label("Restart the radio")
                .debug_selector(|| "restart-damaged".into())
                .on_click(cx.listener(|_, _, _, cx| cx.emit(PanelEvent::Send)));
            return Some(question(text.into(), vec![restart], cx));
        }
        // Sending the table's changes sends these too.
        if !self.is_on() || !self.has_new_settings || self.sync == Sync::TableChanged {
            return None;
        }
        let text = "The simulated radio doesn't have your changes to the radio's settings yet. It \
                    only reads them when it starts.";
        let restart = Button::new("restart")
            .small()
            .primary()
            .label("Restart the radio")
            .debug_selector(|| "restart".into())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PanelEvent::Send)));
        Some(question(text.into(), vec![restart], cx))
    }

    /// The radio's screen, in a part that scrolls if there isn't room for it.
    fn radio_screen(
        &self,
        size: Size<Pixels>,
        room: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let screen = self.whole_screen(size, cx);
        let (shown, across, down) = part_shown(size, room);
        if !across && !down {
            return screen.into_any_element();
        }
        // The mouse wheel turns the radio's wheel, so the bars are always there.
        v_flex()
            .child(
                h_flex()
                    .child(
                        div()
                            .id("screen-part")
                            .debug_selector(|| "screen-part".into())
                            .w(shown.width + BORDERS)
                            .h(shown.height + BORDERS)
                            .overflow_scroll()
                            .track_scroll(&self.scroll)
                            .child(screen),
                    )
                    .when(down, |row| {
                        let bar = Scrollbar::vertical(&self.scroll);
                        row.child(
                            (div().relative().w(BAR).h(shown.height + BORDERS))
                                .child(bar.viewport_from_layout().mode(ScrollbarMode::Always)),
                        )
                    }),
            )
            .when(across, |column| {
                let bar = Scrollbar::horizontal(&self.scroll);
                column.child(
                    (div().relative().h(BAR).w(shown.width + BORDERS))
                        .child(bar.viewport_from_layout().mode(ScrollbarMode::Always)),
                )
            })
            .into_any_element()
    }

    fn whole_screen(&self, size: Size<Pixels>, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = div()
            .id("radio-screen")
            .debug_selector(|| "radio-screen".into())
            .relative()
            .flex_none()
            .w(size.width + BORDERS)
            .h(size.height + BORDERS)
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
            // The others don't feel touches.
            .children(
                (self.hardware.radio.has_colour_screen).then(|| self.drag_area(Drag::Screen, cx)),
            )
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

    fn keys(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        // Those without keys have only their touch screen.
        if self.hardware.radio.keys.is_empty() {
            return None;
        }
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
        let keys: Vec<_> = (self.hardware.radio.keys.iter())
            .map(|(label, key)| self.hold_button((*label).into(), Press::Key(Key(*key)), false, cx))
            .collect();
        Some(
            h_flex()
                .flex_wrap()
                .gap_1()
                .children(keys)
                .child(back)
                .child(forward),
        )
    }

    /// A button that stays down for as long as the mouse does, for long presses.
    fn hold_button(
        &self,
        label: SharedString,
        press: Press,
        lit: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let down = self.is_pressed(press);
        div()
            .id(label.clone())
            .debug_selector(|| format!("press-{label}"))
            .role(Role::Button)
            .aria_label(label.clone())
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
        let mut knobs: Vec<_> = (self.hardware.knobs())
            .map(|(number, place)| {
                let knob = number as u8;
                match self.hardware.knob_type(number) {
                    KnobType::SixPositions => self
                        .fixed_positions(place.label, knob, cx)
                        .into_any_element(),
                    _ => self
                        .slider(place.label, Analog::Knob(knob), cx)
                        .into_any_element(),
                }
            })
            .collect();
        let is_car = self.hardware.radio.is_for_cars();
        let hold = Toggle::new("hold-sticks")
            .small()
            .label(if is_car {
                "Hold wheel and trigger"
            } else {
                "Hold sticks"
            })
            .checked(self.hold_sticks)
            .on_change(cx.listener(|this, hold: &bool, _, cx| {
                this.set_hold_sticks(*hold, cx);
            }));
        let grid = |sliders: Vec<AnyElement>| {
            let grid = div().grid().grid_cols(2).gap_x_4().gap_y_3();
            grid.children(sliders)
        };
        if is_car {
            let wheel = self.slider("Steering", Analog::Steering, cx);
            let trigger = self.slider("Throttle", Analog::Trigger, cx);
            let mut sliders = vec![wheel.into_any_element(), trigger.into_any_element()];
            sliders.append(&mut knobs);
            return v_flex().gap_3().child(grid(sliders)).child(hold);
        }
        // More would make the space between the sticks much taller than they are.
        let below = if knobs.len() > MOST_BETWEEN_STICKS {
            std::mem::take(&mut knobs)
        } else {
            Vec::new()
        };
        let sticks = h_flex()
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
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .children(knobs)
                    .child(hold),
            )
            .child(self.stick(
                Drag::RightStick,
                [Analog::RightStickAcross, Analog::RightStickUp],
                names[1],
                cx,
            ));
        v_flex()
            .gap_3()
            .child(sticks)
            .when(!below.is_empty(), |all| all.child(grid(below)))
    }

    /// A knob with six fixed positions.
    fn fixed_positions(
        &self,
        name: &'static str,
        number: u8,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        const LABELS: [&str; 6] = ["1", "2", "3", "4", "5", "6"];
        let input = Analog::Knob(number);
        let now = position_of(self.controls.analog(input));
        let panel = cx.entity().downgrade();
        v_flex().gap_1().text_xs().child(name).child(
            ButtonGroup::new(SharedString::from(format!("knob-{name}")))
                .outline()
                .compact()
                .xsmall()
                .children((0..).zip(LABELS).map(|(position, label)| {
                    Button::new(label)
                        .label(label)
                        .accessibility_label(format!("{name} {label}"))
                        .debug_selector(|| format!("{name}-{label}"))
                        .selected(now == position)
                }))
                .on_click(move |selected: &Vec<usize>, _, cx| {
                    if let Some(position) = selected.first() {
                        let turned = fixed_position(*position as u8);
                        let _ = panel.update(cx, |this, cx| {
                            this.set_analog(input, turned);
                            cx.notify();
                        });
                    }
                }),
        )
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

    fn slider(
        &self,
        name: &'static str,
        input: Analog,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let position = self.controls.analog(input);
        let area = self.drag_area(Drag::Slider(input), cx);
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
        let radio = self.hardware.radio;
        let buttons = self.shown_buttons(cx).into_iter();
        let buttons: Vec<_> = buttons.filter_map(|n| radio.button_switch(n)).collect();
        let switches = self.hardware.switches();
        let switches: Vec<_> = switches.filter(|each| !buttons.contains(each)).collect();
        let count = switches.len();
        h_flex()
            .items_start()
            .flex_wrap()
            .gap_2()
            // A few would end up far apart.
            .when(count < 5, |row| row.gap_6())
            .when(count >= 5, |row| row.justify_between())
            .children(
                (switches.into_iter())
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

    fn custom_buttons(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let buttons = self.shown_buttons(cx).into_iter().map(|number| {
            let name = buttons::label(number, self.hardware.radio);
            // The simulator counts from 0.
            let index = number - 1;
            let lit = self.buttons.get(usize::from(index)) == Some(&true);
            self.hold_button(name.into(), Press::Button(index), lit, cx)
        });
        let buttons: Vec<_> = buttons.collect();
        (!buttons.is_empty()).then(|| h_flex().gap_1().children(buttons))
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

fn question(text: SharedString, buttons: Vec<Button>, cx: &App) -> AnyElement {
    v_flex()
        .gap_2()
        .p_2()
        .rounded(cx.theme().radius)
        .bg(cx.theme().accent)
        .child(text)
        .child(h_flex().gap_2().children(buttons))
        .into_any_element()
}
