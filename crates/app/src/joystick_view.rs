// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws the choice of what the simulated radio is controlled with, and how a
//! joystick is set up.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString,
    Styled, WeakEntity, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};
use tx_workshop_joystick::{
    Axis, AxisControl, AxisUse, Button as JoystickButton, ButtonControl, Joystick, JoystickKind,
};
use tx_workshop_model::SourceKind;
use tx_workshop_simulator::{Analog, Switch, TrimButton};

use crate::describe::buttons;
use crate::joystick::SetUp;
use crate::live_values::bar;
use crate::simulator_panel::SimulatorPanel;
use crate::simulator_view::{heading, note};
use crate::trims::beside_sticks;

/// Some joysticks don't say where they are before that.
const MOVE_SOMETHING: &str = "Move something on it to start.";

/// What the caption, the "Set up" button and the edges take beside the joystick's
/// name.
const BESIDE_CHOICE: Pixels = px(212.);

/// What to choose from in a menu: a heading, or a control with its name.
enum Choice<T> {
    Heading(&'static str),
    Control(SharedString, T),
}

type Choose<T> = Rc<dyn Fn(&mut SimulatorPanel, T, &mut Context<SimulatorPanel>)>;

impl SimulatorPanel {
    /// Chooses the mouse or a joystick, and shows how that is set up.
    pub(crate) fn control_with(
        &self,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let input = &self.joystick;
        let (label, tooltip) = match &input.chosen {
            Some(joystick) => (short_joystick_name(joystick), Some(joystick.name.clone())),
            None => ("Mouse".into(), None),
        };
        let (this, chosen) = (cx.weak_entity(), input.chosen.clone());
        let mut joysticks = input.connected.clone();
        if let Some(chosen) = &chosen
            && !joysticks.iter().any(|joystick| joystick.id == chosen.id)
        {
            joysticks.push(chosen.clone());
        }
        let refused = input.refused.iter().map(|joystick| joystick.name.clone());
        // One that is chosen is in the list already.
        let is_other = |name: &String| chosen.as_ref().is_none_or(|it| it.name != *name);
        let refused: Vec<_> = refused.filter(is_other).collect();
        let choice = Button::new("control-with")
            .debug_selector(|| "control-with".into())
            .small()
            .outline()
            .max_w(width - BESIDE_CHOICE)
            .when_some(tooltip, |button, name| button.tooltip(name))
            .accessibility_label(format!("Control with {label}"))
            .child(div().min_w_0().truncate().child(label))
            .dropdown_caret(true)
            // Without this, a screen reader can't press the button.
            .on_click(|_, _, _| {})
            .dropdown_menu(move |menu, _, _| {
                let item = |name: SharedString, joystick, is_chosen| {
                    let this = this.clone();
                    let item = PopupMenuItem::new(name).checked(is_chosen);
                    item.on_click(move |_, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.choose_joystick(Clone::clone(&joystick), cx);
                        });
                    })
                };
                let mut menu = menu.item(item("Mouse".into(), None, chosen.is_none()));
                for joystick in &joysticks {
                    let is_chosen = chosen.as_ref().is_some_and(|it| it.id == joystick.id);
                    let name = SharedString::from(joystick.name.clone());
                    menu = menu.item(item(name, Some(joystick.clone()), is_chosen));
                }
                for name in &refused {
                    let text = format!("{name} can't be read");
                    menu = menu.item(PopupMenuItem::new(text).disabled(true));
                }
                if joysticks.is_empty() && refused.is_empty() {
                    // An open menu doesn't change when something is connected.
                    for text in [
                        "Connect a joystick, or a radio as a USB joystick,",
                        "then open this menu again",
                    ] {
                        menu = menu.item(PopupMenuItem::new(text).disabled(true));
                    }
                }
                menu
            });
        let is_open = input.set_up.is_some();
        let set_up = input.chosen.is_some().then(|| {
            Button::new("set-up-joystick")
                .debug_selector(|| "set-up-joystick".into())
                .small()
                .outline()
                .label("Set up")
                .selected(is_open)
                .on_click(cx.listener(move |this, _, _, cx| match is_open {
                    true => {
                        this.cancel_set_up(cx);
                        this.close_set_up(cx);
                    }
                    false => this.show_set_up(cx),
                }))
        });
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(heading("Control with", cx))
                    .child(h_flex().flex_1().child(choice))
                    .children(set_up),
            )
            .children(input.refused.iter().enumerate().map(|(index, joystick)| {
                let reason = plain_reason(&joystick.reason);
                let text = format!("{} can't be read: {reason}", joystick.name);
                small_text(gpui::text!(id = ("refused", index), text), cx)
                    .debug_selector(|| "refused-joystick".into())
            }))
            .children(self.joystick_note(cx))
            .children(self.set_up(cx))
    }

    /// Why the chosen joystick doesn't move the radio, if there is a reason.
    fn joystick_note(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let input = &self.joystick;
        input.chosen.as_ref()?;
        let text = if self.is_chosen_refused() {
            // The note above says why.
            return None;
        } else if !input.is_connected() {
            "It isn't connected. Plug it in to go on."
        } else if input.state.is_none() && !input.is_asking() {
            MOVE_SOMETHING
        } else if input.needs_set_up && input.set_up.is_none() {
            "It isn't set up for this radio yet. Press Set up to say what it does."
        } else {
            return None;
        };
        let note = small_text(gpui::text!(text), cx);
        Some(note.debug_selector(|| "joystick-note".into()))
    }

    /// Whether the joystick that is chosen is connected, but can't be read.
    fn is_chosen_refused(&self) -> bool {
        let input = &self.joystick;
        let mut refused = input.refused.iter();
        (input.chosen.as_ref()).is_some_and(|chosen| {
            !input.is_connected() && refused.any(|joystick| joystick.name == chosen.name)
        })
    }

    /// Why some of its axes are missing, if they are.
    fn hidden_axes_note(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let joystick = self.joystick.chosen.as_ref()?;
        if joystick.hidden_axes == 0 {
            return None;
        }
        let hidden = joystick.hidden_axes;
        let text = format!("Linux hides {hidden} more of its axes. The README says how to allow");
        let text = match joystick.kind {
            JoystickKind::Radio => format!("{text} them."),
            // The rule there is for radios.
            _ => {
                let mut numbers = joystick.id.splitn(3, ':');
                let numbers = [numbers.next()?, numbers.next()?].map(|it| it.get(..4));
                let [vendor, product] = [numbers[0]?, numbers[1]?];
                format!("{text} them. The two numbers of this one are {vendor} and {product}.")
            }
        };
        let note = small_text(gpui::text!(text), cx);
        Some(note.debug_selector(|| "hidden-axes".into()))
    }

    fn set_up(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let content = match self.joystick.set_up.as_ref()? {
            SetUp::All { pressed } => self.set_up_all(pressed, cx),
            SetUp::Sticks { at, listener, .. } => {
                let (all, is_listening) = (self.asked_sticks(), listener.is_listening());
                let (input, way) = all[*at];
                let title = format!(
                    "{} of {}: {way} ({})",
                    at + 1,
                    all.len(),
                    self.short_name(input)
                );
                let text = match is_listening {
                    true => "Move what should do this as far as it goes.",
                    false => "Let go of everything.",
                };
                self.question(title.into(), text, None, cx)
            }
            SetUp::Ends { calibration, .. } => self.question(
                "How far everything goes".into(),
                match calibration {
                    Some(_) => {
                        "Move all sticks, sliders and knobs to both of their ends. Then let go, \
                         and press Done."
                    }
                    None => "Let go of everything.",
                },
                Some(
                    Button::new("take-ends")
                        .debug_selector(|| "take-ends".into())
                        .small()
                        .primary()
                        .label("Done")
                        .disabled(calibration.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.take_ends(cx))),
                ),
                cx,
            ),
        };
        let theme = cx.theme();
        let frame = v_flex()
            .debug_selector(|| "set-up".into())
            .gap_2()
            .p_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .child(content);
        Some(frame.into_any_element())
    }

    fn question(
        &self,
        title: SharedString,
        text: &'static str,
        done: Option<Button>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let skip = Button::new("skip")
            .debug_selector(|| "skip-question".into())
            .small()
            .outline()
            .label("Skip")
            .on_click(cx.listener(|this, _, _, cx| this.skip_question(cx)));
        let cancel = Button::new("cancel-set-up")
            .debug_selector(|| "cancel-set-up".into())
            .small()
            .ghost()
            .label("Cancel")
            .on_click(cx.listener(|this, _, _, cx| this.cancel_set_up(cx)));
        // Some say nothing before they are moved.
        let text = match self.joystick.state {
            Some(_) => text,
            None => MOVE_SOMETHING,
        };
        let axes = self.joystick.chosen.iter().flat_map(|it| &it.axes);
        let axes: Vec<_> = axes
            .map(|axis| {
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(axis_name(*axis))
                    .child(bar(place(self.joystick.axis(*axis)), cx).flex_1())
            })
            .collect();
        v_flex()
            .gap_2()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(gpui::text!(title)),
            )
            .child(gpui::text!(text))
            .children(self.hidden_axes_note(cx))
            .child(v_flex().gap_1().children(axes))
            .child(h_flex().gap_2().children(done).child(skip).child(cancel))
            .into_any_element()
    }

    /// Everything on the joystick, with what it does.
    fn set_up_all(&self, pressed: &[JoystickButton], cx: &mut Context<Self>) -> AnyElement {
        let input = &self.joystick;
        let Some(joystick) = &input.chosen else {
            return div().into_any_element();
        };
        let axes: Vec<_> = (joystick.axes.iter().enumerate())
            .map(|(number, axis)| self.axis_row(number, *axis, cx))
            .collect();
        let is_shown = |button: &&JoystickButton| {
            input.assignments.button(**button).is_some() || pressed.contains(*button)
        };
        let buttons = joystick.buttons.iter().enumerate();
        let buttons: Vec<_> = buttons
            .filter(|(_, button)| is_shown(button))
            .map(|(number, button)| self.button_row(number, *button, cx))
            .collect();
        let (radio_note, buttons_note) = match joystick.kind {
            JoystickKind::Radio => (
                Some(
                    "A connected radio sends the channels of the model that is selected on it, \
                     not its sticks.",
                ),
                "Channels 9 to 32 usually count as buttons. If that model has a switch on one of \
                 them, flip it to choose what it does.",
            ),
            _ => (
                None,
                "Press a button on the joystick to choose what it does.",
            ),
        };
        let ask = Button::new("ask-for-sticks")
            .debug_selector(|| "ask-for-sticks".into())
            .small()
            .outline()
            .label("Ask me step by step")
            .disabled(joystick.axes.is_empty() || !input.is_connected())
            .on_click(cx.listener(|this, _, _, cx| this.ask_for_sticks(cx)));
        let reset = Button::new("reset-joystick")
            .debug_selector(|| "reset-joystick".into())
            .small()
            .ghost()
            .label("Reset")
            .tooltip("Forget what was set up here for this type of radio")
            .disabled(input.assignments == self.usual_assignments())
            .on_click(cx.listener(|this, _, window, cx| this.ask_to_reset(window, cx)));
        let close = Button::new("close-set-up")
            .debug_selector(|| "close-set-up".into())
            .small()
            .ghost()
            .label("Close")
            .on_click(cx.listener(|this, _, _, cx| this.close_set_up(cx)));
        v_flex()
            .gap_2()
            .children(input.not_saved.clone().map(|text| note(text, true, cx)))
            .children(radio_note.map(|text| small_text(gpui::text!(text), cx)))
            .children(self.hidden_axes_note(cx))
            .child(v_flex().gap_1().children(axes))
            .when(!joystick.buttons.is_empty(), |all| {
                all.child(small_text(gpui::text!(buttons_note), cx))
            })
            .child(v_flex().gap_1().children(buttons))
            .child(h_flex().gap_2().child(ask).child(reset).child(close))
            .into_any_element()
    }

    fn axis_row(&self, number: usize, axis: Axis, cx: &mut Context<Self>) -> AnyElement {
        let usage = self.joystick.assignments.axis(axis);
        let position = self.joystick.axis(axis).map(|raw| usage.position(raw));
        let label = match usage.control {
            // The menu has more room for its name.
            Some(AxisControl::Analog(input)) => self.short_name(input).into(),
            Some(AxisControl::Switch(switch)) => self.name_of_switch(switch),
            None => "Nothing".into(),
        };
        let mut choices = vec![Choice::Control("Nothing".into(), None)];
        let hardware = &self.hardware;
        let has_knob = |knob: u8| {
            hardware
                .knobs()
                .any(|(number, _)| number == usize::from(knob))
        };
        for input in self.controls.inputs() {
            if !matches!(input, Analog::Knob(knob) if !has_knob(knob)) {
                let control = Some(AxisControl::Analog(input));
                choices.push(Choice::Control(self.name_of(input), control));
            }
        }
        choices.push(Choice::Heading("Switches"));
        for (switch, name) in self.numbered_switches() {
            choices.push(Choice::Control(name, Some(AxisControl::Switch(switch))));
        }
        let choose = move |this: &mut Self, control, cx: &mut Context<Self>| {
            this.assign_axis(axis, AxisUse { control, ..usage }, cx);
        };
        let id = format!("axis-{number}");
        let menu = menu(
            &id,
            axis.to_string(),
            (label, px(136.)),
            choices,
            usage.control,
            choose,
            cx,
        );
        let reverse = Button::new(SharedString::from(format!("reverse-{number}")))
            .debug_selector(|| format!("reverse-{number}"))
            .xsmall()
            .outline()
            .label("Reverse")
            .accessibility_label(format!("Reverse {axis}"))
            .selected(usage.is_reversed)
            .toggled(usage.is_reversed)
            .disabled(usage.control.is_none())
            .on_click(cx.listener(move |this, _, _, cx| {
                let is_reversed = !usage.is_reversed;
                this.assign_axis(
                    axis,
                    AxisUse {
                        is_reversed,
                        ..usage
                    },
                    cx,
                );
            }));
        h_flex()
            .gap_2()
            .text_xs()
            .child(axis_name(axis))
            .child(bar(place(position), cx).w(px(36.)).flex_none())
            .child(menu)
            .child(reverse)
            .into_any_element()
    }

    fn button_row(
        &self,
        number: usize,
        button: JoystickButton,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let control = self.joystick.assignments.button(button);
        let label = control.map_or("Nothing".into(), |control| self.name_of_action(control));
        let mut choices = vec![Choice::Control("Nothing".into(), None)];
        let mut add = |control| {
            choices.push(Choice::Control(self.name_of_action(control), Some(control)));
        };
        let radio = self.hardware.radio;
        // Switches that can be a button too are among the switches.
        for number in (1..=radio.button_count()).filter(|n| radio.button_switch(*n).is_none()) {
            add(ButtonControl::Button(number - 1));
        }
        let trims = (0..radio.trims).flat_map(|trim| [false, true].map(|up| (trim, up)));
        for (trim, up) in trims {
            add(ButtonControl::Trim(TrimButton { trim, up }));
        }
        // The names say what happens too, because a screen reader leaves out the
        // headings.
        let mut add = |heading, action: fn(Switch) -> ButtonControl| {
            choices.push(Choice::Heading(heading));
            for (switch, _) in self.numbered_switches() {
                let control = action(switch);
                choices.push(Choice::Control(self.name_of_action(control), Some(control)));
            }
        };
        add("Down while it is pressed", ButtonControl::Hold);
        add("Next position with each press", ButtonControl::Step);
        let choose = move |this: &mut Self, control, cx: &mut Context<Self>| {
            this.assign_button(button, control, cx);
        };
        let id = format!("button-{number}");
        let menu = menu(
            &id,
            button.to_string(),
            (label, px(236.)),
            choices,
            control,
            choose,
            cx,
        );
        let is_down = self.joystick.is_pressed(button);
        let theme = cx.theme();
        let name = div()
            .w(px(80.))
            .flex_none()
            .px_1()
            .rounded(theme.radius)
            .when(is_down, |name| {
                name.bg(theme.primary).text_color(theme.primary_foreground)
            })
            .child(button.to_string());
        h_flex()
            .gap_2()
            .text_xs()
            .child(name)
            .child(menu)
            .into_any_element()
    }

    /// The switches that the radio is set to have, by the simulator's numbers.
    fn numbered_switches(&self) -> impl Iterator<Item = (Switch, SharedString)> {
        let switches = self.hardware.switches();
        switches.filter_map(|switch| Some((self.numbered(switch)?, switch.to_string().into())))
    }

    /// What a stick controls, such as `Rud`.
    fn short_name(&self, input: Analog) -> String {
        match input {
            Analog::Steering => "Steering".into(),
            Analog::Trigger => "Throttle".into(),
            Analog::Knob(knob) => {
                let knobs = self.hardware.radio.knobs;
                knobs
                    .get(usize::from(knob))
                    .map_or(String::new(), |knob| knob.label.into())
            }
            _ => self
                .stick_of(input)
                .map_or(String::new(), |stick| SourceKind::Stick(stick).to_string()),
        }
    }

    fn name_of(&self, input: Analog) -> SharedString {
        let name = self.short_name(input);
        match input {
            Analog::LeftStickAcross => format!("{name}, left stick across"),
            Analog::LeftStickUp => format!("{name}, left stick up"),
            Analog::RightStickUp => format!("{name}, right stick up"),
            Analog::RightStickAcross => format!("{name}, right stick across"),
            _ => name,
        }
        .into()
    }

    fn name_of_switch(&self, switch: Switch) -> SharedString {
        let mut switches = self.numbered_switches();
        let name = switches.find_map(|(number, name)| (number == switch).then_some(name));
        name.unwrap_or_else(|| "A switch that is turned off".into())
    }

    fn name_of_action(&self, control: ButtonControl) -> SharedString {
        let radio = self.hardware.radio;
        match control {
            ButtonControl::Hold(switch) => {
                format!("{} down while pressed", self.name_of_switch(switch))
            }
            ButtonControl::Step(switch) => {
                format!("{} to its next position", self.name_of_switch(switch))
            }
            ButtonControl::Button(index) => buttons::label(index + 1, radio),
            ButtonControl::Trim(TrimButton { trim, up }) => {
                let mut inputs = self.controls.inputs();
                let input = inputs.find(|input| input.trim() == Some(trim));
                let is_up_and_down =
                    matches!(input, Some(Analog::LeftStickUp | Analog::RightStickUp));
                let way = match (is_up_and_down, up) {
                    (true, true) => "up",
                    (true, false) => "down",
                    (false, true) => "right",
                    (false, false) => "left",
                };
                let name = match input {
                    Some(input) if trim < beside_sticks(radio.is_for_cars()) => {
                        format!("{} trim", self.short_name(input))
                    }
                    _ => format!("T{}", trim + 1),
                };
                format!("{name} {way}")
            }
        }
        .into()
    }
}

/// Like a [`hint`](crate::form::hint), but a screen reader reads it too.
fn small_text(text: gpui::Text, cx: &App) -> gpui::Div {
    let colour = cx.theme().muted_foreground;
    div().text_xs().text_color(colour).child(text)
}

/// What a radio calls itself always ends the same.
fn short_joystick_name(joystick: &Joystick) -> SharedString {
    let name = &*joystick.name;
    let short = name.strip_suffix(" Joystick");
    let short = short.filter(|_| joystick.kind == JoystickKind::Radio);
    short.unwrap_or(name).to_owned().into()
}

/// Only the last part says something to a person, for example in "hid_open_path:
/// failed to open the device: (0xE00002E2) (iokit/common) not permitted".
fn plain_reason(reason: &str) -> &str {
    reason.rsplit_once(") ").map_or(reason, |(_, plain)| plain)
}

fn axis_name(axis: Axis) -> gpui::Div {
    let name = div().w(px(68.)).flex_none();
    name.truncate().child(axis.to_string())
}

/// Where a position is, from 0 to 1.
fn place(position: Option<i16>) -> f32 {
    (f32::from(position.unwrap_or(0)) + 1024.) / 2048.
}

/// A menu that says what is chosen, for something on the joystick. The label comes
/// with the most width that there is for it.
fn menu<T: Clone + PartialEq + 'static>(
    id: &str,
    of: String,
    (label, widest): (SharedString, Pixels),
    choices: Vec<Choice<T>>,
    now: T,
    choose: impl Fn(&mut SimulatorPanel, T, &mut Context<SimulatorPanel>) + 'static,
    cx: &Context<SimulatorPanel>,
) -> AnyElement {
    let this: WeakEntity<SimulatorPanel> = cx.weak_entity();
    let (choices, choose): (_, Choose<T>) = (Rc::new(choices), Rc::new(choose));
    let selector = id.to_owned();
    let button = Button::new(SharedString::from(id.to_owned()))
        .debug_selector(|| selector)
        .xsmall()
        .outline()
        .max_w(widest)
        .accessibility_label(format!("{of}: {label}"))
        .child(div().min_w_0().truncate().child(label))
        .dropdown_caret(true)
        // Without this, a screen reader can't press the button.
        .on_click(|_, _, _| {})
        .dropdown_menu(move |menu, _, _| {
            let menu = menu.scrollable(true).max_h(px(320.));
            choices.iter().fold(menu, |menu, choice| match choice {
                Choice::Heading(text) => menu.separator().label(*text),
                Choice::Control(name, control) => {
                    let (this, choose) = (this.clone(), choose.clone());
                    let item = PopupMenuItem::new(name.clone()).checked(*control == now);
                    let control = control.clone();
                    menu.item(item.on_click(move |_, _, cx| {
                        let _ = this.update(cx, |this, cx| choose(this, control.clone(), cx));
                    }))
                }
            })
        });
    let menu = h_flex().flex_1().min_w_0().child(button);
    menu.into_any_element()
}
