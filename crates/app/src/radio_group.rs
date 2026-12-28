// SPDX-License-Identifier: GPL-3.0-or-later

//! The fields for one group of the radio's settings, such as its sounds. The
//! library says what each setting can be, so they all work in the same way.

use std::collections::BTreeMap;

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement, PromptButton, PromptLevel,
    Render, SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Sizable, WindowExt,
    checkbox::Checkbox,
    color_picker::ColorPickerState,
    h_flex,
    input::{Input, InputEvent, InputState},
    notification::Notification,
    select::{Select, SelectEvent},
    slider::{Slider, SliderEvent, SliderState},
    v_flex,
};
use tx_workshop_model::{RadioControl, RadioNumber, RadioUnit, RadioValue, Setting};

use crate::form::{self, Choice, Choices, Limit, hint, labelled};
use crate::radio_document::RadioDocument;
use crate::workspace::sentence;

type Path = Vec<String>;

/// The most steps of a slider, so that each can be hit. Longer ranges are typed.
const MOST_STEPS: i32 = 161;
const SLIDER_WIDTH: f32 = 240.;

pub struct RadioGroup {
    radio: Entity<RadioDocument>,
    title: &'static str,
    /// Whether settings that can't be changed are left out.
    only_editable: bool,
    search: Search,
    fields: BTreeMap<Path, Field>,
    _observer: Subscription,
}

enum Field {
    Choose {
        choices: Vec<(RadioValue, String)>,
        list: Choices<Option<RadioValue>>,
        _subscription: Subscription,
    },
    Slide {
        number: RadioNumber,
        slider: Entity<SliderState>,
        /// Where the slider is while it is dragged. It is set when it is let go.
        moving: Option<i32>,
        _subscription: Subscription,
    },
    Type {
        input: Entity<InputState>,
        /// What the setting was when the field was filled or last typed in.
        value: Option<RadioValue>,
        error: Option<SharedString>,
        _subscription: Subscription,
    },
    Colour {
        state: Entity<ColorPickerState>,
        /// What the setting was when the field was filled or last picked in.
        colour: Option<u32>,
        _subscription: Subscription,
    },
}

/// The values to choose from, if the setting has a list.
fn choices(control: &RadioControl) -> Option<Vec<(RadioValue, String)>> {
    match control {
        RadioControl::Choices { choices, .. } => Some(
            (choices.iter())
                .map(|choice| {
                    (
                        RadioValue::Choice(choice.code.clone()),
                        choice.label.clone(),
                    )
                })
                .collect(),
        ),
        _ => None,
    }
}

/// Whether to set a number with a slider. Volts are typed, as they have to be
/// exact.
fn slides(number: &RadioNumber) -> bool {
    let steps = (number.limits.end() - number.limits.start()) / number.step.max(1);
    steps < MOST_STEPS && number.unit != RadioUnit::Volts
}

/// The number as it is typed, without its unit.
fn typed(unit: RadioUnit, value: i32) -> String {
    match unit {
        RadioUnit::Volts | RadioUnit::Tenths => format!("{}.{}", value / 10, value % 10),
        _ => value.to_string(),
    }
}

fn unit_name(unit: RadioUnit) -> &'static str {
    match unit {
        RadioUnit::Percent => "%",
        RadioUnit::Volts => "V",
        RadioUnit::Hertz | RadioUnit::AddedHertz => "Hz",
        RadioUnit::Milliseconds => "ms",
        RadioUnit::Seconds => "s",
        RadioUnit::Minutes => "min",
        _ => "",
    }
}

/// What can be typed, such as `3.0 to 12.0`.
fn limits(number: &RadioNumber) -> String {
    let end = |value: &i32| typed(number.unit, *value);
    let limits = format!(
        "{} to {}",
        end(number.limits.start()),
        end(number.limits.end())
    );
    match (number.step, number.unit) {
        (1, RadioUnit::Minutes) => format!("{limits}, 0 for off"),
        (1, _) => limits,
        (step, unit) => format!("{limits}, in steps of {}", typed(unit, step)),
    }
}

fn parse_number(text: &str, number: &RadioNumber) -> Result<i32, String> {
    let text = text.trim();
    let value = match number.unit {
        RadioUnit::Volts | RadioUnit::Tenths => {
            let (whole, tenths) = text.split_once(['.', ',']).unwrap_or((text, "0"));
            let is_digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
            let tenths = if tenths.is_empty() { "0" } else { tenths };
            (tenths.len() == 1 && is_digits(whole) && is_digits(tenths))
                .then(|| format!("{whole}{tenths}").parse().ok())
                .flatten()
        }
        _ => text.parse().ok(),
    };
    value
        .filter(|value: &i32| number.limits.contains(value))
        .filter(|value| (value - number.limits.start()) % number.step == 0)
        .ok_or_else(|| format!("Type a number from {}", limits(number)))
}

/// What a typed text sets.
fn parse(text: &str, control: &RadioControl) -> Result<RadioValue, String> {
    match control {
        RadioControl::Number(number) => parse_number(text, number).map(RadioValue::Number),
        RadioControl::Text { max_bytes, .. } => form::name(text, *max_bytes).map(RadioValue::Text),
        _ => Err("This can't be typed".into()),
    }
}

fn has_control(setting: &Setting) -> bool {
    setting.control.is_some() || setting.children.iter().any(has_control)
}

/// The settings inside another one on one line, or `None` if they have some of
/// their own.
fn on_one_line(setting: &Setting) -> Option<String> {
    let children = &setting.children;
    if children.is_empty() || children.iter().any(|child| !child.children.is_empty()) {
        return None;
    }
    if let [child] = children.as_slice() {
        return Some(match child.value.is_empty() {
            true => "---".into(),
            false => child.value.clone(),
        });
    }
    let children = children.iter().filter(|child| !child.value.is_empty());
    let parts = children.map(|child| format!("{} {}", child.label, child.value));
    Some(parts.collect::<Vec<_>>().join(", "))
}

pub fn summary(settings: &[Setting]) -> String {
    let is_simple = settings.iter().all(|setting| setting.children.is_empty());
    let parts = settings.iter().map(|setting| {
        if setting.children.is_empty() {
            return format!("{} {}", setting.label, setting.value);
        }
        let inside = on_one_line(setting).unwrap_or_else(|| summary(&setting.children));
        format!("{}: {inside}", setting.label)
    });
    let parts: Vec<_> = parts.collect();
    parts.join(if is_simple { ", " } else { "; " })
}

/// What a person looks for among the settings.
#[derive(Clone, Default, PartialEq)]
pub struct Search(Vec<String>);

impl Search {
    pub fn new(text: &str) -> Search {
        Search(text.split_whitespace().map(str::to_lowercase).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Takes away the words that `name` has.
    pub fn without(&self, name: &str) -> Search {
        let name = name.to_lowercase();
        let rest = self.0.iter().filter(|word| !name.contains(*word));
        Search(rest.cloned().collect())
    }

    /// Whether the names of a setting, or of one inside it, have every word.
    fn finds(&self, setting: &Setting) -> bool {
        let rest = self.without(&setting.label);
        rest.is_empty() || setting.children.iter().any(|child| rest.finds(child))
    }

    pub fn finds_any(&self, settings: &[Setting]) -> bool {
        self.is_empty() || settings.iter().any(|setting| self.finds(setting))
    }
}

impl RadioGroup {
    /// Shows only the settings that it finds.
    pub fn search(&mut self, search: Search, cx: &mut Context<Self>) {
        if self.search != search {
            self.search = search;
            cx.notify();
        }
    }

    pub fn new(
        radio: Entity<RadioDocument>,
        title: &'static str,
        cx: &mut Context<Self>,
    ) -> RadioGroup {
        let observer = cx.observe(&radio, |_, _, cx| cx.notify());
        RadioGroup {
            radio,
            title,
            only_editable: false,
            search: Search::default(),
            fields: BTreeMap::new(),
            _observer: observer,
        }
    }

    /// For a screen that isn't about the radio's settings.
    pub fn only_editable(mut self) -> RadioGroup {
        self.only_editable = true;
        self
    }

    pub fn settings<'a>(&self, cx: &'a App) -> &'a [Setting] {
        let groups = self.radio.read(cx).settings().shown_groups();
        let group = groups.iter().find(|group| group.title == self.title);
        group.map_or(&[], |group| &group.settings)
    }

    /// Whether any of them can be changed.
    pub fn has_some(&self, cx: &App) -> bool {
        self.settings(cx).iter().any(has_control)
    }

    /// Changes a setting, after a question if that can go wrong in the air.
    pub(crate) fn set(
        &mut self,
        path: Path,
        value: RadioValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = self.radio.read(cx).settings();
        let Some(setting) = settings.setting(&path) else {
            return;
        };
        let Some(caution) = setting.caution else {
            self.set_now(path, value, window, cx);
            return;
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Change “{}”?", setting.label),
            Some(caution),
            &[PromptButton::ok("Change"), PromptButton::cancel("Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                if answer == Ok(0) {
                    this.set_now(path, value, window, cx);
                } else {
                    // Its list shows what was chosen, so make it again.
                    this.fields.remove(&path);
                    cx.notify();
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Makes this file the model that the radio starts with, like the list does.
    pub fn select_model(&mut self, file: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = self.radio.read(cx).file().clone();
        if let Err(error) = changed.select_model(file) {
            let error = Notification::error(sentence(&error));
            window.push_notification(error, cx);
            return;
        }
        let new = changed.settings();
        let change = self.settings(cx).iter().find_map(|setting| {
            let value = |setting: &Setting| setting.control.as_ref()?.value();
            let new = value(new.setting(&setting.path)?)?;
            (value(setting).as_ref() != Some(&new)).then(|| (setting.path.clone(), new))
        });
        if let Some((path, value)) = change {
            self.set(path, value, window, cx);
        }
    }

    fn set_now(
        &mut self,
        path: Path,
        value: RadioValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.apply(&path, &value, cx) {
            self.fields.remove(&path);
            window.push_notification(Notification::error(error), cx);
            cx.notify();
        }
    }

    fn apply(
        &mut self,
        path: &[String],
        value: &RadioValue,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        self.radio.update(cx, |radio, cx| {
            cx.notify();
            radio.set(path, value).map_err(|error| sentence(&error))
        })
    }

    fn type_in(&mut self, path: &Path, text: &str, cx: &mut Context<Self>) {
        let settings = self.radio.read(cx).settings();
        let control = settings.setting(path).and_then(|s| s.control.clone());
        let Some(control) = control else { return };
        let result = parse(text, &control).map_err(SharedString::from);
        let result = result.and_then(|value| {
            self.apply(path, &value, cx)?;
            Ok(value)
        });
        if let Some(Field::Type { value, error, .. }) = self.fields.get_mut(path) {
            match result {
                Ok(new) => (*value, *error) = (Some(new), None),
                Err(new) => *error = Some(new),
            }
        }
        cx.notify();
    }

    /// Makes the fields that aren't there yet, and again those whose setting was
    /// changed elsewhere.
    fn prepare(&mut self, setting: &Setting, window: &mut Window, cx: &mut Context<Self>) {
        for child in &setting.children {
            self.prepare(child, window, cx);
        }
        let path = setting.path.clone();
        let Some(control) = &setting.control else {
            self.fields.remove(&path);
            return;
        };
        if matches!(control, RadioControl::OnOff(_)) {
            return;
        }
        let now = control.value();
        if let Some(new) = choices(control) {
            if let Some(Field::Choose { choices, list, .. }) = self.fields.get(&path)
                && *choices == new
                && list.read(cx).selected_value() == Some(&now)
            {
                return;
            }
            let options = new
                .iter()
                .map(|(value, label)| Choice::new(label.clone(), Some(value.clone())));
            let options =
                form::with_current(options.collect(), now.clone(), || setting.value.clone());
            let searchable = options.len() > 9;
            let list = form::select(options, Some(now), searchable, window, cx);
            let subscription = cx.subscribe_in(&list, window, {
                let path = path.clone();
                move |this, _, event, window, cx| {
                    if let SelectEvent::Confirm(Some(Some(value))) = event {
                        this.set(path.clone(), value.clone(), window, cx);
                    }
                }
            });
            let field = Field::Choose {
                choices: new,
                list,
                _subscription: subscription,
            };
            self.fields.insert(path, field);
            return;
        }
        if let RadioControl::Colour(colour) = control {
            self.prepare_colour(path, *colour, window, cx);
            return;
        }
        if let RadioControl::Number(number) = control
            && slides(number)
        {
            self.prepare_slider(path, number, window, cx);
            return;
        }
        if let Some(Field::Type { value, .. }) = self.fields.get(&path)
            && *value == now
        {
            return;
        }
        let (text, limit) = match control {
            RadioControl::Number(number) => {
                let text = number.value.map(|value| typed(number.unit, value));
                (text.unwrap_or_else(|| setting.value.clone()), None)
            }
            RadioControl::Text { value, max_bytes } => {
                (value.clone(), Some(Limit::Radio(*max_bytes)))
            }
            _ => return,
        };
        let input = cx.new(|cx| form::text_state(text, limit, window, cx));
        let subscription = cx.subscribe(&input, {
            let path = path.clone();
            move |this, input, event, cx| {
                if let InputEvent::Change = event {
                    let text = input.read(cx).value();
                    this.type_in(&path, &text, cx);
                }
            }
        });
        let field = Field::Type {
            input,
            value: now,
            error: None,
            _subscription: subscription,
        };
        self.fields.insert(path, field);
    }

    fn prepare_colour(
        &mut self,
        path: Path,
        now: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Field::Colour { colour, .. }) = self.fields.get(&path)
            && *colour == now
        {
            return;
        }
        let pick = {
            let path = path.clone();
            move |this: &mut Self, new, window: &mut Window, cx: &mut Context<Self>| {
                // The picker stays open while the colour follows the mouse.
                if let Some(Field::Colour { colour, .. }) = this.fields.get_mut(&path) {
                    *colour = Some(new);
                }
                this.set(path.clone(), RadioValue::Colour(new), window, cx);
            }
        };
        let (state, subscription) = form::colour_state(now.unwrap_or(0), window, cx, pick);
        let field = Field::Colour {
            state,
            colour: now,
            _subscription: subscription,
        };
        self.fields.insert(path, field);
    }

    fn prepare_slider(
        &mut self,
        path: Path,
        new: &RadioNumber,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (low, high) = (*new.limits.start() as f32, *new.limits.end() as f32);
        let value = new.value.map_or(low, |value| value as f32);
        if let Some(Field::Slide {
            number,
            slider,
            moving,
            ..
        }) = self.fields.get_mut(&path)
        {
            // The same slider goes on, so that it stays in the hand or in reach
            // of the keyboard.
            if *number != *new && moving.is_none() {
                *number = new.clone();
                slider.update(cx, |slider, cx| {
                    slider.set_min(low, window, cx);
                    slider.set_max(high, window, cx);
                    slider.set_step(new.step as f32, window, cx);
                    slider.set_value(value, window, cx);
                });
            }
            return;
        }
        let slider = cx.new(|_| {
            let slider = SliderState::new().min(low).max(high);
            slider.step(new.step as f32).default_value(value)
        });
        let subscription = cx.subscribe_in(&slider, window, {
            let path = path.clone();
            move |this, _, event, window, cx| {
                let (SliderEvent::Change(to) | SliderEvent::Release(to)) = event;
                let to = to.end().round() as i32;
                let is_done = matches!(event, SliderEvent::Release(_));
                if let Some(Field::Slide { moving, .. }) = this.fields.get_mut(&path) {
                    *moving = (!is_done).then_some(to);
                }
                if is_done {
                    this.set(path.clone(), RadioValue::Number(to), window, cx);
                }
                cx.notify();
            }
        });
        let field = Field::Slide {
            number: new.clone(),
            slider,
            moving: None,
            _subscription: subscription,
        };
        self.fields.insert(path, field);
    }

    /// The control for a setting, or its value if it can't be changed. `name`
    /// says which one it is where that isn't clear from its label.
    fn control(&self, setting: &Setting, name: String, cx: &mut Context<Self>) -> AnyElement {
        let path = setting.path.clone();
        let id = SharedString::from(format!("radio-{}", path.join(".")));
        let selector = id.to_string();
        let area = div().debug_selector(move || selector);
        let text = |text: String| {
            let empty = text.is_empty();
            let text = if empty { "---".to_owned() } else { text };
            let muted = cx.theme().muted_foreground;
            div()
                .min_h_6()
                .when(empty, |div| div.text_color(muted))
                .child(text)
        };
        let Some(control) = &setting.control else {
            return area.child(text(setting.value.clone())).into_any_element();
        };
        if let RadioControl::OnOff(on) = control {
            let odd = on.is_none().then(|| setting.value.clone());
            let check = Checkbox::new(id)
                .small()
                .label("On")
                .accessibility_label(name)
                .checked(*on == Some(true))
                .on_click(cx.listener(move |this, on: &bool, window, cx| {
                    this.set(path.clone(), RadioValue::OnOff(*on), window, cx);
                }));
            let row = h_flex().min_h_6().gap_2().child(check);
            return area.child(row.children(odd.map(text))).into_any_element();
        }
        match self.fields.get(&path) {
            // There is nothing to choose.
            Some(Field::Choose { choices, .. }) if matches!(choices.as_slice(), [(only, _)] if Some(only) == control.value().as_ref()) =>
            {
                let more = (path[0] == "flexSwitches")
                    .then(|| hint("First set the type of a pot to Switch", cx));
                let row = h_flex().gap_4().child(text(setting.value.clone()));
                area.child(row.children(more)).into_any_element()
            }
            Some(Field::Choose { choices, list, .. }) => {
                let longest = choices.iter().map(|(_, label)| label.chars().count()).max();
                let width = match longest.unwrap_or(0) {
                    0..=12 => 132.,
                    // As wide as the column.
                    _ if self.only_editable => 184.,
                    13..=24 => 200.,
                    _ => 280.,
                };
                area.child(
                    Select::new(list)
                        .small()
                        .w(px(width))
                        .accessibility_label(name),
                )
                .into_any_element()
            }
            // There is only one number to choose.
            Some(Field::Slide { number, .. })
                if number.limits.start() == number.limits.end()
                    && number.value == Some(*number.limits.start()) =>
            {
                area.child(text(setting.value.clone())).into_any_element()
            }
            Some(Field::Slide {
                number,
                slider,
                moving,
                ..
            }) => {
                let value = moving.map(|value| number.unit.text(value));
                let slider = Slider::new(slider).accessibility_label(name);
                let ends = match number.unit {
                    RadioUnit::Mix(_) => ["Colour 1", "Colour 2"].map(Some),
                    _ => [None, None],
                };
                let [low, high] = ends.map(|end| end.map(|end| hint(end, cx).flex_none()));
                area.child(
                    h_flex()
                        .min_h_6()
                        .gap_4()
                        .children(low)
                        .child(div().w(px(SLIDER_WIDTH)).flex_none().child(slider))
                        .children(high)
                        .child(text(value.unwrap_or_else(|| setting.value.clone()))),
                )
                .into_any_element()
            }
            Some(Field::Type { input, error, .. }) => {
                let (unit, more, limit) = match control {
                    RadioControl::Number(number) => (unit_name(number.unit), limits(number), None),
                    RadioControl::Text { max_bytes, .. } => {
                        ("", String::new(), Some(Limit::Radio(*max_bytes)))
                    }
                    _ => ("", String::new(), None),
                };
                let field = Input::new(input)
                    .small()
                    .w(px(92.))
                    .aria_label(name)
                    .when_some(limit, |field, limit| {
                        form::paste_what_fits(field, input, limit)
                    })
                    .when(!unit.is_empty(), |field| field.suffix(hint(unit, cx)))
                    .when(error.is_some(), |field| {
                        field.border_color(cx.theme().danger)
                    });
                let more = match error {
                    Some(error) => hint(error.clone(), cx).text_color(cx.theme().danger),
                    None => hint(more, cx),
                };
                // The number is in steps, which say little.
                let meaning = match control {
                    RadioControl::Number(number) => (number.value)
                        .filter(|_| matches!(number.unit, RadioUnit::Correction(_)))
                        .map(|value| text(number.unit.text(value))),
                    _ => None,
                };
                // A question would come at the first letter.
                let caution = setting.caution.map(|caution| hint(caution, cx));
                let row = h_flex().gap_2().child(field).children(meaning).child(more);
                area.child(v_flex().gap_1().child(row).children(caution))
                    .into_any_element()
            }
            Some(Field::Colour { state, colour, .. }) => {
                let odd = colour.is_none().then(|| text(setting.value.clone()));
                let row = h_flex().gap_2().child(form::colour_field(state, name));
                area.child(row.children(odd)).into_any_element()
            }
            None => area.child(text(setting.value.clone())).into_any_element(),
        }
    }

    /// Adds a row for the setting, and one for each group nested in it.
    fn add_rows(
        &self,
        setting: &Setting,
        depth: u8,
        rows: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let (nested, simple): (Vec<_>, Vec<_>) =
            (setting.children.iter()).partition(|child| !child.children.is_empty());
        let name = |child: &Setting| format!("{}: {}", setting.label, child.label);
        let line = on_one_line(setting).filter(|_| !has_control(setting));
        let content = match (line, simple.as_slice()) {
            (Some(line), _) => div().child(line).into_any_element(),
            (None, _) if setting.children.is_empty() => {
                self.control(setting, setting.label.clone(), cx)
            }
            (None, [only]) if nested.is_empty() => self.control(only, name(only), cx),
            (None, simple) => {
                let controls = simple.iter().map(|child| {
                    let control = self.control(child, name(child), cx);
                    labelled(child.label.clone(), control, cx)
                });
                let controls: Vec<_> = controls.collect();
                form::row().children(controls).into_any_element()
            }
        };
        let muted = cx.theme().muted_foreground;
        let row = h_flex()
            .items_start()
            .gap_4()
            .py_1p5()
            .pl(px(24.))
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .w(px(170.))
                    .flex_none()
                    .pl(px(18.) * f32::from(depth))
                    .when(depth > 0, |label| label.text_color(muted))
                    .child(setting.label.clone()),
            )
            .child(div().flex_1().min_w_0().child(content));
        rows.push(row.into_any_element());
        for child in nested {
            self.add_rows(child, depth + 1, rows, cx);
        }
    }
}

impl Render for RadioGroup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut settings = self.settings(cx).to_vec();
        if self.only_editable {
            settings.retain(has_control);
        }
        settings.retain(|setting| self.search.finds(setting));
        let mut rows = Vec::new();
        for setting in &settings {
            self.prepare(setting, window, cx);
            if self.only_editable {
                // This goes in a narrow column.
                let control = self.control(setting, setting.label.clone(), cx);
                rows.push(labelled(setting.label.clone(), control, cx).into_any_element());
            } else {
                self.add_rows(setting, 0, &mut rows, cx);
            }
        }
        v_flex()
            .when(self.only_editable, |list| list.gap_2())
            .children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tx_workshop_model::RadioSettings;

    #[test]
    fn sums_up_settings() {
        let text = b"beepMode: mode_all\nspeakerVolume: 9\nownerRegistrationID: abc\n\
                     switchConfig:\n  SA:\n    type: 3POS\n    \
                     name: \"\"\n  SF:\n    type: TOGGLE\n    name: Trn\n";
        let settings = RadioSettings::from_bytes(text);
        let summaries = settings
            .groups()
            .iter()
            .map(|group| summary(&group.settings));
        assert_eq!(
            summaries.collect::<Vec<_>>(),
            [
                "Mode All, Volume 9 of 23",
                "Owner ID abc",
                "SA: Type 3POS; SF: Type Toggle, Name Trn"
            ]
        );
    }

    #[test]
    fn finds_settings() {
        let text = b"speakerVolume: 9\nbeepVolume: 1\nswitchConfig:\n  SA:\n    type: 3POS\n    \
                     name: Gear\n  SF:\n    type: TOGGLE\n    name: Trn\n";
        let settings = RadioSettings::from_bytes(text);
        let found = |text| {
            let search = Search::new(text);
            let settings = settings.groups().iter().flat_map(|group| &group.settings);
            let found = settings.filter(|setting| search.finds(setting));
            found.map(|setting| &*setting.label).collect::<Vec<_>>()
        };
        assert_eq!(found("VOLUME"), ["Volume", "Beep volume"]);
        assert_eq!(found(" volume  be"), ["Beep volume"]);
        assert_eq!(found("type"), ["SA", "SF"]);
        assert_eq!(found("sf type"), ["SF"]);
        // Only names count.
        assert_eq!(found("gear"), [""; 0]);
        assert_eq!(found("").len(), 4);
        assert!(
            !Search::new("switches sa")
                .without("Switches")
                .finds_any(&[])
        );
        assert!(Search::new("switches").without("Switches").finds_any(&[]));
    }

    #[test]
    fn reads_typed_numbers() {
        let number = |limits, step, unit| RadioNumber {
            value: None,
            limits,
            step,
            unit,
        };
        let volts = number(30..=120, 1, RadioUnit::Volts);
        for (text, value) in [("5.7", 57), ("5,7", 57), ("6", 60), (" 12.0 ", 120)] {
            assert_eq!(parse_number(text, &volts), Ok(value));
        }
        for text in ["", "2.9", "5.75", "-5", "a"] {
            let error = Err("Type a number from 3.0 to 12.0".into());
            assert_eq!(parse_number(text, &volts), error, "{text}");
        }
        let times = number(0..=50, 1, RadioUnit::Tenths);
        assert_eq!(parse_number("1.0", &times), Ok(10));
        assert_eq!(typed(RadioUnit::Tenths, 10), "1.0");
        let hertz = number(300..=1100, 10, RadioUnit::Hertz);
        assert_eq!(parse_number("310", &hertz), Ok(310));
        let error = Err("Type a number from 300 to 1100, in steps of 10".into());
        assert_eq!(parse_number("315", &hertz), error);
    }
}
