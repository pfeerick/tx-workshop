// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws the simulator panel.

use gpui::{
    AnyElement, App, Axis, Context, Div, HitboxBehavior, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render, Role,
    ScrollEvent, SharedString, Size, Stateful, Styled, Window, black, canvas, div, img, prelude::*,
    px, relative, rgb, size, white,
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
use tx_workshop_simulator::{Analog, Key, LiveButton, Position, fixed_position, position_of};

use crate::describe::buttons;
use crate::form;
use crate::knob::KNOB;
use crate::packs::language_name;
use crate::radio_document;
use crate::simulator_panel::{Drag, Holder, PanelEvent, Press, SimulatorPanel, Sync};
use crate::trims::THICKNESS;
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
/// A line that can have a small button.
const NOTE: Pixels = px(22.);
const HANDLE: Pixels = px(18.);
/// Of a stick with its trim and captions.
const STICK_HEIGHT: Pixels = px(186.);
/// Between a stick and its trims.
const TRIM_GAP: Pixels = px(4.);
/// In a panel narrower than this, there is little room between the sticks.
const ROOM_BETWEEN_STICKS: Pixels = px(496.);
/// On both sides of the panel.
const PADDING: Pixels = px(16.);
const SMALLEST_BUTTON: f32 = 40.;
/// Between buttons, or knobs.
const SMALL_GAP: f32 = 4.;
/// Two buttons or knobs next to each other.
const ROOM_FOR_KNOBS: Pixels = px(2. * SMALLEST_BUTTON + SMALL_GAP);
/// What a knob with six fixed positions takes, and what holds the sticks.
const ROOM_FOR_POSITIONS: Pixels = px(150.);
const ROOM_FOR_HOLD: Pixels = px(110.);
/// The simulator's own window shows all live values next to the radio from this
/// width on.
const ROOM_FOR_LIVE_VALUES: Pixels = px(900.);
const LIVE_VALUES_WIDTH: Pixels = px(360.);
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

/// How the space between the sticks is used.
struct Between {
    has_room: bool,
    gap: Pixels,
    /// How wide an upright slider is.
    slider: Pixels,
    /// Whether the sliders stand beside the sticks.
    are_upright: bool,
    /// How much is left for the rest.
    centre: Pixels,
}

impl Between {
    fn new(width: Pixels, sliders: usize, has_buttons: bool) -> Self {
        let has_room = width >= ROOM_BETWEEN_STICKS;
        let (gap, slider) = match has_room {
            true => (px(12.), px(30.)),
            false => (TRIM_GAP, px(26.)),
        };
        let stick = PAD + TRIM_GAP + THICKNESS;
        let all = width - PADDING * 2. - (stick + gap) * 2.;
        let rest = all - (slider + gap) * sliders as f32;
        let are_upright = match has_buttons {
            true => has_room && rest >= ROOM_FOR_KNOBS,
            // Without anything between them, there is one gap less.
            false => rest >= px(0.) - gap,
        };
        Self {
            has_room,
            gap,
            slider,
            are_upright,
            centre: if are_upright { rest } else { all },
        }
    }
}

fn is_round(kind: KnobType) -> bool {
    matches!(kind, KnobType::Knob | KnobType::KnobWithCentre)
}

fn knob_row(knobs: Vec<AnyElement>) -> Option<impl IntoElement> {
    let row = h_flex().flex_wrap().justify_around().gap(px(SMALL_GAP));
    (!knobs.is_empty()).then(|| row.children(knobs))
}

impl Render for SimulatorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = window.viewport_size().width >= WIDE_WINDOW;
        let room = window.viewport_size();
        let is_ready = self.is_ready(cx);
        let has_all_values = is_ready && self.has_own_window && room.width >= ROOM_FOR_LIVE_VALUES;
        let width = match (self.has_own_window, wide) {
            (true, _) if has_all_values => room.width - LIVE_VALUES_WIDTH,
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
        let screen_room = size(width - PADDING * 2. - BORDERS, tallest - BORDERS);
        let screen_size = zoom.size(dots, screen_room);
        let scale = screen_size.width / px(f32::from(dots.0)) * window.scale_factor();
        self.sharpen(scale, cx);
        self.look_for_joysticks(cx);
        let error = self.error.clone().map(|error| note(error, true, cx));
        let (top, rest) = if is_ready {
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
                .child(self.flight_mode(cx))
                .child(self.control_with(width, cx))
                .child(self.sticks(width, cx))
                .child(self.switches(cx))
                .when(!has_all_values, |rest| rest.child(self.live_values(cx)))
                .child(self.module(cx));
            (Some(top), rest)
        } else {
            (None, v_flex().child(self.module_offer(cx)))
        };
        let radio = v_flex()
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
            );
        let values = has_all_values.then(|| {
            div()
                .w(LIVE_VALUES_WIDTH)
                .flex_none()
                .h_full()
                .border_l_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex()
                        .size_full()
                        .p_4()
                        .overflow_y_scrollbar()
                        .child(self.all_live_values(cx)),
                )
        });
        h_flex()
            .track_focus(&self.inside)
            // Also of a control that no longer has the focus.
            .on_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, cx| {
                this.release_all(Holder::Keyboard, cx);
            }))
            .h_full()
            .flex_none()
            .items_stretch()
            .child(radio)
            .children(values)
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
        let has_trims = !self.moved_trims.is_empty();
        let row = |text: SharedString, buttons| question(text, buttons, cx);
        let changed = match self.changed.as_str() {
            "" => "The model was changed on the radio".to_owned(),
            changed => format!("The {changed} were changed on the radio"),
        };
        match self.sync {
            Sync::Same if self.has_new_settings || !self.changed_settings.is_empty() => None,
            Sync::Same => Some(
                h_flex()
                    .h(NOTE)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(match has_trims {
                        true => "Only trims are different on the radio.",
                        false => "The radio has the same settings as the tables.",
                    })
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

    /// Offers the trims that were moved on the radio.
    fn trims_note(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let is_shown = !self.moved_trims.is_empty() && self.busy.is_none();
        is_shown.then(|| {
            h_flex()
                .debug_selector(|| "moved-trims".into())
                .flex_none()
                .gap_2()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Trims were moved")
                .child(
                    Button::new("use-trims")
                        .debug_selector(|| "use-trims".into())
                        .xsmall()
                        .outline()
                        .label("Use in table")
                        .on_click(cx.listener(|this, _, _, cx| this.ask_to_use_trims(cx))),
                )
        })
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
                    (Some(key), _) => this.press(Press::Key(key), Holder::Keyboard, cx),
                    (None, "up" | "left") => this.scroll(-1),
                    (None, "down" | "right") => this.scroll(1),
                    _ => return,
                }
                cx.stop_propagation();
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
            .map(|(label, key)| self.hold_button((*label).into(), Press::Key(Key(*key)), None, cx))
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
        light: Option<LiveButton>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let is_on = light.is_some_and(|light| light.is_on);
        // Others only have a light that is on or off.
        let has_colours = self.hardware.radio.has_button_colours();
        let colour = light.and_then(|light| light.colour).filter(|_| has_colours);
        let name = match (light, is_on) {
            (None, _) => label.clone(),
            (_, true) => format!("{label}, on").into(),
            (_, false) => format!("{label}, off").into(),
        };
        let down = self.is_pressed(press);
        let button = div()
            .id(label.clone())
            .debug_selector(|| format!("press-{label}"))
            .px_2()
            .py_1()
            .min_w(px(SMALLEST_BUTTON))
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.input)
            .map(|button| match colour {
                Some(colour) => {
                    let (fill, text) = match colour {
                        0 => (theme.muted, theme.foreground),
                        colour => (rgb(colour).into(), text_on(colour)),
                    };
                    // What it shows can be the same on and off, so a line inside
                    // tells which.
                    let line = div().absolute().inset(px(1.)).rounded(theme.radius);
                    let line = line.border_1().border_color(text);
                    (button.bg(fill).text_color(text)).when(is_on, |all| all.relative().child(line))
                }
                None if is_on => button
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground),
                None => button,
            })
            .when(down, |button| button.border_color(theme.ring).opacity(0.7))
            .when(!self.is_on(), |button| button.opacity(0.5))
            .child(label);
        self.holdable(button, name, press, cx)
    }

    /// Makes something a button that stays down for as long as the mouse or the
    /// key on it does.
    pub(crate) fn holdable(
        &self,
        button: Stateful<Div>,
        name: SharedString,
        press: Press,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ring = cx.theme().ring;
        button
            .role(Role::Button)
            .aria_label(name)
            .tab_index(0)
            .focus_visible(move |style| style.border_color(ring))
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.press(press, Holder::Keyboard, cx);
                    cx.stop_propagation();
                }
            }))
            // From a screen reader, which can't hold a button down.
            .on_a11y_action(gpui::AccessibleAction::Click, {
                let panel = cx.entity().downgrade();
                move |_, _, cx| {
                    let _ = panel.update(cx, |this, cx| {
                        this.press(press, Holder::Keyboard, cx);
                        this.release(press, Holder::Keyboard, cx);
                    });
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.press(press, Holder::Mouse, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.release(press, Holder::Mouse, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.release(press, Holder::Mouse, cx)),
            )
    }

    /// The trims and variables that are shown are those of this mode. Moved trims
    /// are offered in the same line, so that the trims below stay where they are.
    fn flight_mode(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mode = self.flight_mode_label(cx).unwrap_or_else(|| "–".into());
        let mode = h_flex()
            .id("flight-mode")
            .role(Role::Label)
            .aria_value(format!("Flight mode: {mode}"))
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(div().flex_none().child(heading("Flight mode", cx)))
            .child(
                div()
                    .debug_selector(|| "active-mode".into())
                    .min_w_0()
                    .truncate()
                    .child(mode),
            );
        h_flex()
            .h(NOTE)
            .gap_2()
            .child(mode)
            .children(self.trims_note(cx))
    }

    fn sticks(&self, width: Pixels, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // What the sticks control: across and up on the left, then on the right.
        let names = match self.stick_mode {
            0 => [["Rud", "Ele"], ["Ail", "Thr"]],
            2 => [["Ail", "Ele"], ["Rud", "Thr"]],
            3 => [["Ail", "Thr"], ["Rud", "Ele"]],
            _ => [["Rud", "Thr"], ["Ail", "Ele"]],
        };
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
            let controls = [
                ("Steering", Analog::Steering),
                ("Throttle", Analog::Trigger),
            ];
            let mut sliders: Vec<_> = (0..)
                .zip(controls)
                .map(|(trim, (name, input))| {
                    let label = format!("{name} trim");
                    v_flex()
                        .gap_1()
                        .child(self.slider(name, input, cx))
                        .child(self.trim(trim, &label, Axis::Horizontal, cx))
                        .child(form::hint(format!("Trim {}", self.trim_text(trim)), cx))
                        .into_any_element()
                })
                .collect();
            sliders.extend(self.knobs(|kind| !is_round(kind), cx));
            return v_flex()
                .gap_3()
                .child(grid(sliders))
                .children(knob_row(self.knobs(is_round, cx)))
                .children(self.other_trims(cx))
                .children(self.custom_buttons(3, cx))
                .child(hold);
        }
        let is_slider = |kind| kind == KnobType::Slider;
        let has_buttons = !self.shown_buttons(cx).is_empty();
        let sliders = self.knobs_that(is_slider).count();
        let Between {
            has_room,
            gap,
            slider: slider_width,
            are_upright,
            centre,
        } = Between::new(width, sliders, has_buttons);
        let mut upright = [Vec::new(), Vec::new()];
        if are_upright {
            // The first one on the left, the second one on the right, and so on.
            for (index, (knob, name)) in self.knobs_that(is_slider).enumerate() {
                let slider = self.upright_slider(name, Analog::Knob(knob), slider_width, cx);
                upright[index % 2].push(slider);
            }
        }
        let [left, mut right] = upright;
        // Those that are nearest to the stick come first.
        right.reverse();
        // More would make the space between the sticks much taller than they are.
        let rows = match (has_buttons, has_room) {
            (true, true) => 1.,
            (true, false) => 0.,
            (false, _) => 2.,
        };
        let in_a_row = ((centre + px(SMALL_GAP)) / (KNOB + px(SMALL_GAP))).floor();
        let knobs = self.knobs(is_round, cx);
        let (knobs, knobs_below) = match knobs.len() as f32 <= in_a_row.max(0.) * rows {
            true => (knobs, Vec::new()),
            false => (Vec::new(), knobs),
        };
        // One with six positions is wide.
        let has_place = !has_buttons && centre >= ROOM_FOR_POSITIONS;
        let is_between = |kind| has_place && kind == KnobType::SixPositions;
        let positions = self.knobs(is_between, cx);
        let is_below =
            |kind| !(is_round(kind) || is_between(kind) || are_upright && is_slider(kind));
        let below = self.knobs(is_below, cx);
        let columns = match (has_room, centre >= px(3. * SMALLEST_BUTTON) + px(8.)) {
            (true, true) => 3,
            (true, false) => 2,
            (false, _) => 1,
        };
        let buttons = self.custom_buttons(columns, cx);
        let (hold_between, hold_below) = match has_room && centre >= ROOM_FOR_HOLD {
            true => (Some(hold), None),
            false => (None, Some(hold)),
        };
        let sticks = h_flex()
            .items_start()
            .justify_between()
            .gap(gap)
            .child(self.stick(
                Drag::LeftStick,
                [Analog::LeftStickAcross, Analog::LeftStickUp],
                names[0],
                cx,
            ))
            .children(left)
            .children((centre >= px(0.)).then(|| {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .children(knob_row(knobs))
                    .children(positions)
                    .children(buttons)
                    .children(hold_between)
            }))
            .children(right)
            .child(self.stick(
                Drag::RightStick,
                [Analog::RightStickAcross, Analog::RightStickUp],
                names[1],
                cx,
            ));
        v_flex()
            .gap_3()
            .child(sticks)
            .children(self.other_trims(cx))
            .children(knob_row(knobs_below))
            .when(!below.is_empty(), |all| all.child(grid(below)))
            .children(hold_below)
    }

    /// The simulator's numbers and the names of the knobs and sliders of some
    /// kinds.
    fn knobs_that(
        &self,
        is_wanted: impl Fn(KnobType) -> bool,
    ) -> impl Iterator<Item = (u8, &'static str)> {
        let knobs = self.hardware.knobs();
        let knobs = knobs.filter(move |(number, _)| is_wanted(self.hardware.knob_type(*number)));
        knobs.map(|(number, place)| (number as u8, place.label))
    }

    fn knobs(
        &self,
        is_wanted: impl Fn(KnobType) -> bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let knobs = self.knobs_that(is_wanted).map(|(knob, name)| {
            match self.hardware.knob_type(knob.into()) {
                KnobType::SixPositions => self.fixed_positions(name, knob, cx).into_any_element(),
                kind if is_round(kind) => self.knob(name, Analog::Knob(knob), cx),
                _ => self.slider(name, Analog::Knob(knob), cx).into_any_element(),
            }
        });
        knobs.collect()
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
        // T1 is left across, T2 left up, T3 right up and T4 right across.
        let is_left = drag == Drag::LeftStick;
        let (trim_across, trim_up) = if is_left { (0, 1) } else { (3, 2) };
        let side = if is_left { "Left" } else { "Right" };
        let label = |way| format!("{side} stick {way}, trim");
        let across_trim = self.trim(trim_across, &label("across"), Axis::Horizontal, cx);
        let up_trim = self.trim(trim_up, &label("up and down"), Axis::Vertical, cx);
        let area = self.drag_area(drag, cx);
        let theme = cx.theme();
        let line = theme.border;
        let pad = div()
            .debug_selector(|| format!("{drag:?}"))
            .relative()
            .flex_none()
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
            .child(area);
        let up_trim = div().h(PAD).flex_none().child(up_trim);
        // On the side of the other stick, as on most radios.
        let beside = match is_left {
            true => h_flex().child(pad).child(up_trim),
            false => h_flex().child(up_trim).child(pad),
        };
        let caption = |text: String| {
            div()
                // Wide enough for all values, so that nothing below moves.
                .w(PAD + TRIM_GAP + THICKNESS)
                .whitespace_nowrap()
                .text_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let [first, second] = names;
        v_flex()
            .flex_none()
            .gap(TRIM_GAP)
            .when(!is_left, |all| all.items_end())
            .child(beside.gap(TRIM_GAP))
            .child(div().w(PAD).child(across_trim))
            .child(caption(format!(
                "{first} {}, {second} {}",
                percent(across),
                percent(up)
            )))
            .child(caption(format!(
                "Trims {}, {}",
                self.trim_text(trim_across),
                self.trim_text(trim_up)
            )))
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

    /// One that stands beside a stick and is as high as that, as on most radios.
    fn upright_slider(
        &self,
        name: &'static str,
        input: Analog,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let position = self.controls.analog(input);
        let area = self.drag_area(Drag::Upright(input), cx);
        let theme = cx.theme();
        let track = div()
            .debug_selector(|| name.into())
            .relative()
            .h(PAD)
            .w(px(14.))
            .rounded_full()
            .overflow_hidden()
            .border_1()
            .border_color(theme.input)
            .bg(theme.muted)
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .rounded_full()
                    .h(relative((f32::from(position) + 1024.) / 2048.))
                    .bg(theme.primary),
            )
            .child(area);
        v_flex()
            .w(width)
            .flex_none()
            .items_center()
            .gap(TRIM_GAP)
            .text_xs()
            .child(track)
            .child(name)
            .child(
                div()
                    .whitespace_nowrap()
                    .text_color(theme.muted_foreground)
                    // The narrow one has just enough room for the number.
                    .child(match width < px(30.) {
                        true => percent(position).replace('%', ""),
                        false => percent(position),
                    }),
            )
            .into_any_element()
    }

    /// Covers its parent and follows the mouse from a press on it until the
    /// release, also outside it.
    pub(crate) fn drag_area(&self, what: Drag, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let panel = cx.entity();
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
                            panel.update(cx, |this, cx| this.begin_drag(what, bounds, event, cx));
                        }
                    }
                });
                window.on_mouse_event({
                    let panel = panel.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() && panel.read(cx).is_dragging(what) {
                            panel.update(cx, |this, cx| {
                                // The release can happen outside the window.
                                if event.pressed_button == Some(MouseButton::Left) {
                                    this.drag_on(what, bounds, event.position, cx);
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

    /// The buttons that each model sets up for itself. One column of them is as
    /// high as a stick with its trim and captions.
    fn custom_buttons(&self, columns: u16, cx: &mut Context<Self>) -> Option<AnyElement> {
        let buttons = self.shown_buttons(cx).into_iter().map(|number| {
            let name = buttons::label(number, self.hardware.radio);
            // The simulator counts from 0.
            let index = number - 1;
            let light = self.live.buttons.get(usize::from(index)).copied();
            self.hold_button(name.into(), Press::Button(index), light, cx)
        });
        let buttons: Vec<_> = buttons.collect();
        if buttons.is_empty() {
            return None;
        }
        Some(match columns {
            2.. => (div().grid().grid_cols(columns).gap_1())
                .children(buttons)
                .into_any_element(),
            _ => {
                let gaps = px(3.) * (buttons.len() - 1) as f32;
                let height = (STICK_HEIGHT - gaps) / buttons.len() as f32;
                let buttons = buttons.into_iter();
                let buttons = buttons.map(|button| button.h(height.min(px(28.))).py_0());
                (v_flex().gap(px(3.)).children(buttons)).into_any_element()
            }
        })
    }
}

pub(crate) fn heading(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub(crate) fn note(text: impl Into<SharedString>, is_error: bool, cx: &App) -> gpui::Div {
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

/// Black or white, whichever is easier to read on a colour, by the formula for
/// contrast in the W3C's guidelines (WCAG 2).
fn text_on(colour: u32) -> Hsla {
    let [_, red, green, blue] = colour.to_be_bytes();
    let part = |part: u8| {
        let part = f32::from(part) / 255.;
        match part <= 0.04045 {
            true => part / 12.92,
            false => ((part + 0.055) / 1.055).powf(2.4),
        }
    };
    let luminance = 0.2126 * part(red) + 0.7152 * part(green) + 0.0722 * part(blue);
    // Where both have the same contrast.
    if luminance > 0.179 { black() } else { white() }
}

pub(crate) fn percent(value: i16) -> String {
    // As a whole number, because there is a -0 otherwise.
    format!("{}%", (f32::from(value) / 10.24).round() as i32)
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
            cx.listener(move |this, _, _, cx| {
                this.press_switch(switch, position, Holder::Mouse, cx)
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.release_switch(switch, Holder::Mouse, cx)),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| this.release_switch(switch, Holder::Mouse, cx)),
        )
        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                this.press_switch(switch, position, Holder::Keyboard, cx);
                cx.stop_propagation();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_less_than_zero_but_not_a_whole_percent() {
        let values = [-1024, -6, -4, 0, 4, 6, 1536];
        let shown = ["-100%", "-1%", "0%", "0%", "0%", "1%", "150%"];
        assert_eq!(values.map(percent), shown);
    }

    #[test]
    fn a_lit_button_can_be_read() {
        for colour in [0xFF_FFFF, 0xFF_8000, 0x00_FF00, 0xFF_0000, 0x80_80FF] {
            assert_eq!(text_on(colour), black(), "{colour:06X}");
        }
        for colour in [0x00_0000, 0x00_0040, 0x00_00FF, 0x80_0000, 0x00_6000] {
            assert_eq!(text_on(colour), white(), "{colour:06X}");
        }
    }
}
