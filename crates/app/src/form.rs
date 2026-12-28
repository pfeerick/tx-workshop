// SPDX-License-Identifier: GPL-3.0-or-later

//! Controls that the forms share.

use std::collections::BTreeMap;

use gpui::{
    AnyElement, App, Context, ElementId, Entity, EventEmitter, Hsla, IntoElement, Length,
    ParentElement, Render, Rgba, SharedString, Styled, Subscription, Window, div, prelude::*, px,
    rgb,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
    button::{Button, ButtonGroup, ButtonVariants},
    checkbox::Checkbox,
    color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect},
    h_flex,
    input::{Input, InputEvent, InputState},
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
    tooltip::Tooltip,
    v_flex,
};
use tx_workshop_model::{
    Amount, CURVES, CustomCurve, FLIGHT_MODES, FileKind, MAX_NAME_BYTES, Model, PartProblem,
    RadioType, Source, SourceKind, SourceNames, Switch, SwitchKind,
};
use tx_workshop_model::{LabelLanguage, MAX_LABEL_BYTES};

use crate::describe;
use crate::document::{Document, Field};

/// An open form should go away.
pub struct Closed;

#[derive(Clone)]
pub struct Choice<T> {
    pub label: SharedString,
    pub value: T,
}

impl<T> Choice<T> {
    pub fn new(label: impl Into<SharedString>, value: T) -> Choice<T> {
        Choice {
            label: label.into(),
            value,
        }
    }
}

impl<T: Clone + PartialEq> SelectItem for Choice<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &T {
        &self.value
    }
}

pub type Choices<T> = Entity<SelectState<SearchableVec<Choice<T>>>>;

pub fn select<T: Clone + PartialEq + 'static>(
    choices: impl IntoIterator<Item = Choice<T>>,
    selected: Option<T>,
    searchable: bool,
    window: &mut Window,
    cx: &mut App,
) -> Choices<T> {
    let choices = SearchableVec::new(choices.into_iter().collect::<Vec<_>>());
    cx.new(|cx| {
        let mut state = SelectState::new(choices, None, window, cx).searchable(searchable);
        if let Some(selected) = selected {
            state.set_selected_value(&selected, window, cx);
        }
        state
    })
}

/// Calls `chosen` when the person chooses something.
pub fn on_choice<E: 'static, T: Clone + PartialEq + 'static>(
    choices: &Choices<T>,
    cx: &mut Context<E>,
    chosen: impl Fn(&mut E, T, &mut Context<E>) + 'static,
) -> Subscription {
    cx.subscribe(choices, move |this, _, event, cx| {
        if let SelectEvent::Confirm(Some(value)) = event {
            chosen(this, value.clone(), cx);
        }
    })
}

/// Adds the current value if it isn't one that the app would offer, so that
/// the control still shows it.
pub fn with_current<T: PartialEq>(
    mut choices: Vec<Choice<T>>,
    current: T,
    label: impl FnOnce() -> String,
) -> Vec<Choice<T>> {
    if !choices.iter().any(|choice| choice.value == current) {
        choices.insert(0, Choice::new(label(), current));
    }
    choices
}

/// A list of the card's files. `none` is what having no file is called. The
/// current one is always there.
pub fn file_choices(
    document: &Document,
    kind: FileKind,
    none: &'static str,
    now: &str,
) -> Vec<Choice<String>> {
    let files = document.files().list(kind);
    let names = files.into_iter().flat_map(|list| list.names.iter());
    let mut choices = vec![Choice::new(none, String::new())];
    choices.extend(names.map(|name| match name.eq_ignore_ascii_case(now) {
        // It is the same file, so the setting can stay as it is written.
        true => Choice::new(now.to_owned(), now.to_owned()),
        false => Choice::new(name.clone(), name.clone()),
    }));
    if !choices.iter().any(|choice| choice.value == now) {
        choices.insert(1, Choice::new(now.to_owned(), now.to_owned()));
    }
    choices
}

/// What a person can miss in a list of files, and why.
pub fn file_notes(document: &Document, kind: FileKind) -> Vec<String> {
    const MOST: usize = 5;
    let files = document.files();
    if files.is_etx() && files.list(kind).is_none() {
        return vec![
            "An .etx file has no tracks or scripts in it, so there are none to choose from here."
                .into(),
        ];
    }
    let Some(list) = files.list(kind) else {
        return vec!["The app couldn't read the card's list of files.".into()];
    };
    let mut notes = Vec::new();
    if list.names.is_empty() {
        notes.push(format!(
            "The {} has no files for this in {}.",
            if files.is_etx() { "file" } else { "card" },
            list.folder
        ));
    }
    if !list.left_out.is_empty() {
        let mut names: Vec<_> = list.left_out.iter().take(MOST).cloned().collect();
        let others = list.left_out.len() - names.len();
        if others > 0 {
            names.push(format!("{others} more"));
        }
        let comma = match kind {
            FileKind::Track | FileKind::FunctionScript | FileKind::LightScript => " or a comma",
            _ => "",
        };
        notes.push(format!(
            "Not in the list: {}. The radio can't use a name that is too long, or that has \
             accented letters{comma}. Give the file another name first.",
            crate::parts::joined(&names)
        ));
    }
    notes
}

pub fn source_choices(document: &Document) -> Vec<Choice<SourceKind>> {
    let names = document.source_names();
    (document
        .model()
        .source_choices(document.hardware())
        .into_iter())
    .map(|source| Choice::new(names.label(&source), source.kind))
    .collect()
}

/// A list to choose a mix's or an input line's source from.
pub fn source_select(
    document: &Document,
    source: &Source,
) -> (Vec<Choice<SourceKind>>, Option<SourceKind>) {
    let current = source.kind.clone();
    let choices = with_current(source_choices(document), current.clone(), || {
        document.source_names().label(&current.clone().into())
    });
    (choices, Some(current))
}

/// The same for the condition.
pub fn switch_select(
    document: &Document,
    switch: &Switch,
) -> (Vec<Choice<SwitchKind>>, Option<SwitchKind>) {
    let choices = switch_list(document, document.switch_choices(), switch);
    (choices, Some(switch.kind.clone()))
}

/// These switches as a list, and the current one if it isn't among them.
pub fn switch_list(
    document: &Document,
    switches: Vec<Switch>,
    switch: &Switch,
) -> Vec<Choice<SwitchKind>> {
    let names = document.source_names();
    let choices = switches.into_iter().map(|switch| {
        let label = match switch.is_none() {
            true => "Always on".into(),
            false => names.switch_label(&switch),
        };
        Choice::new(label, switch.kind)
    });
    let current = switch.kind.clone();
    with_current(choices.collect(), current.clone(), || {
        names.switch_label(&current.into())
    })
}

/// A newly chosen switch. It stays turned round if the radio offers that.
pub fn chosen_switch(kind: SwitchKind, inverted: bool) -> Switch {
    let inverted = inverted && kind.has_opposite();
    Switch { inverted, kind }
}

/// Whether "Not" can't be ticked. One that is ticked can always be unticked.
pub fn is_not_off(switch: &Switch) -> bool {
    !switch.inverted && !switch.kind.has_opposite()
}

/// The model's own curves, by their number.
pub fn curve_select(number: i32, curves: &[CustomCurve]) -> (Vec<Choice<i32>>, Option<i32>) {
    let label = |curve| describe::custom_curve(curve, curves);
    let choices = (0..=CURVES).map(|curve| Choice::new(label(curve), curve));
    let current = number.saturating_abs();
    let choices = with_current(choices.collect(), current, || current.to_string());
    (choices, Some(current))
}

pub fn labelled(title: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> gpui::Div {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(title.into()),
        )
        .child(control)
}

/// What a colour picker works on, for a colour as `0xRRGGBB`.
pub fn colour_state<E: 'static>(
    colour: u32,
    window: &mut Window,
    cx: &mut Context<E>,
    pick: impl Fn(&mut E, u32, &mut Window, &mut Context<E>) + 'static,
) -> (Entity<ColorPickerState>, Subscription) {
    let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(colour)));
    let picked = cx.subscribe_in(&state, window, move |this, state, event, window, cx| {
        let ColorPickerEvent::Change(Some(colour)) = event else {
            return;
        };
        // A light can't be see-through.
        if colour.a < 1. {
            let solid = Hsla { a: 1., ..*colour };
            state.update(cx, |state, cx| state.set_value(solid, window, cx));
        }
        pick(this, number_of(*colour), window, cx);
    });
    (state, picked)
}

/// A colour as `0xRRGGBB`.
pub fn number_of(colour: Hsla) -> u32 {
    let colour = Rgba::from(colour);
    let part = |part: f32| (part.clamp(0., 1.) * 255.).round() as u8;
    u32::from_be_bytes([0, part(colour.r), part(colour.g), part(colour.b)])
}

/// A field that opens a colour picker.
pub fn colour_field(state: &Entity<ColorPickerState>, name: impl Into<SharedString>) -> gpui::Div {
    // A light mixes these best. Black is off.
    const LIGHTS: [u32; 10] = [
        0xFF_0000, 0xFF_8000, 0xFF_FF00, 0x00_FF00, 0x00_FFFF, 0x00_00FF, 0x80_00FF, 0xFF_00FF,
        0xFF_FFFF, 0x00_0000,
    ];
    let lights = LIGHTS.map(|colour| rgb(colour).into()).to_vec();
    let field = ColorSelect::new(state).small().featured_colors(lights);
    div().w(px(132.)).child(field.accessibility_label(name))
}

pub fn hint(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub fn row() -> gpui::Div {
    h_flex().items_start().flex_wrap().gap_x_6().gap_y_3()
}

/// The background of an open form.
pub fn body(cx: &App) -> gpui::Div {
    v_flex().gap_4().px_4().py_4().bg(cx.theme().muted)
}

pub fn field_name(field: Field) -> &'static str {
    match field {
        Field::Weight => "Weight",
        Field::Offset => "Offset",
        Field::DelayUp => "Delay up",
        Field::DelayDown => "Delay down",
        Field::SlowUp => "Slow up",
        Field::SlowDown => "Slow down",
        Field::Name => "Name",
        Field::InputName => "Input's name",
        Field::Curve => "Curve",
        Field::Scale => "Scale",
        Field::Min => "Min",
        Field::Max => "Max",
        Field::Subtrim => "Subtrim",
        Field::Center => "Centre",
    }
}

/// The fields that hold something that isn't in the model, because it isn't
/// valid.
#[derive(Default)]
pub struct Errors(BTreeMap<Field, SharedString>);

impl Errors {
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }

    pub fn has(&self, field: Field) -> bool {
        self.0.contains_key(&field)
    }

    pub fn clear(&mut self, field: Field) {
        self.0.remove(&field);
    }

    /// Notes what came of typing in a field.
    pub fn note(&mut self, field: Field, result: Result<(), String>) {
        match result {
            Ok(()) => self.clear(field),
            Err(error) => {
                self.0.insert(field, error.into());
            }
        }
    }

    pub fn list(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let errors = self.0.iter().map(|(field, error)| {
            div()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(format!("{}: {error}", field_name(*field)))
        });
        self.any()
            .then(|| v_flex().children(errors.collect::<Vec<_>>()))
    }
}

/// What a name can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// So many of the letters that the radio has.
    Radio(usize),
    /// So many letters of any kind, for names that only the app uses.
    Letters(usize),
    /// The name of a label, with the letters of the radio's language.
    Label(LabelLanguage),
}

impl Limit {
    fn allows(self, text: &str) -> bool {
        match self {
            Limit::Radio(longest) => name(text, longest).is_ok(),
            Limit::Letters(longest) => text.chars().count() <= longest,
            Limit::Label(_) => {
                text.len() <= MAX_LABEL_BYTES && text.chars().all(|letter| self.has(letter))
            }
        }
    }

    /// What of `text` can still be added to `rest`.
    fn cut(self, text: &str, rest: &str) -> String {
        let room = match self {
            Limit::Radio(longest) => longest.saturating_sub(rest.len()),
            Limit::Letters(longest) => longest.saturating_sub(rest.chars().count()),
            Limit::Label(_) => MAX_LABEL_BYTES.saturating_sub(rest.len()),
        };
        let mut taken = 0;
        let one_line = text
            .trim_matches(['\r', '\n'])
            .replace("\r\n", " ")
            .replace(['\r', '\n', '\t'], " ");
        one_line
            .chars()
            .filter(|letter| self.has(*letter))
            .take_while(|letter| {
                taken += match self {
                    Limit::Letters(_) => 1,
                    // The radio counts bytes.
                    Limit::Radio(_) | Limit::Label(_) => letter.len_utf8(),
                };
                taken <= room
            })
            .collect()
    }

    fn has(self, letter: char) -> bool {
        match self {
            Limit::Radio(_) => (' '..='~').contains(&letter),
            Limit::Letters(_) => !letter.is_control(),
            Limit::Label(language) => language.shows(letter),
        }
    }
}

/// The text of a field. With a limit, the field takes nothing beyond it. A text
/// that is already too long stays until it is edited.
pub fn text_state(
    text: String,
    limit: Option<Limit>,
    window: &mut Window,
    cx: &mut Context<InputState>,
) -> InputState {
    let state = InputState::new(window, cx).default_value(text);
    match limit {
        Some(limit) => state.validate(move |text, _| limit.allows(text)),
        None => state,
    }
}

/// Pastes as much as fits, where the field itself would refuse all of it.
pub fn paste_what_fits(field: Input, input: &Entity<InputState>, limit: Limit) -> Input {
    let input = input.clone();
    field.on_paste(move |clipboard, window, cx| {
        let Some(text) = clipboard.text() else {
            return false;
        };
        input.update(cx, |input, cx| {
            let mut rest = input.value().to_string();
            rest.replace_range(input.selected_range(), "");
            let fits = limit.cut(&text, &rest);
            if !fits.is_empty() {
                input.replace(fits, window, cx);
            }
        });
        true
    })
}

/// The text fields of a form.
pub struct Inputs {
    fields: BTreeMap<Field, Entity<InputState>>,
    /// The longest name that the radio takes in [`Field::Name`].
    longest_name: usize,
    /// The same for [`Field::InputName`].
    longest_input_name: usize,
}

impl Inputs {
    pub fn new(longest_name: usize, radio: &RadioType) -> Inputs {
        Inputs {
            fields: BTreeMap::new(),
            longest_name,
            longest_input_name: radio.input_name_bytes,
        }
    }

    fn limit(&self, field: Field) -> Option<Limit> {
        match field {
            Field::Name => Some(Limit::Radio(self.longest_name)),
            Field::InputName => Some(Limit::Radio(self.longest_input_name)),
            _ => None,
        }
    }

    /// Adds a field. `typed` gets every change of its text.
    pub fn add<E: 'static>(
        &mut self,
        field: Field,
        text: String,
        window: &mut Window,
        cx: &mut Context<E>,
        typed: impl Fn(&mut E, Field, &str, &mut Context<E>) + 'static,
    ) -> Subscription {
        let limit = self.limit(field);
        let input = cx.new(|cx| text_state(text, limit, window, cx));
        self.fields.insert(field, input.clone());
        cx.subscribe(&input, move |this, input, event, cx| {
            if let InputEvent::Change = event {
                let text = input.read(cx).value();
                typed(this, field, &text, cx);
            }
        })
    }

    /// Fills a field without this counting as typing.
    pub fn set(&self, field: Field, text: String, window: &mut Window, cx: &mut App) {
        self.fields[&field].update(cx, |input, cx| input.set_value(text, window, cx));
    }

    pub fn show(&self, field: Field, unit: &'static str, errors: &Errors, cx: &App) -> gpui::Div {
        text_field(
            &self.fields[&field],
            field_name(field),
            unit,
            self.limit(field),
            errors.has(field),
            cx,
        )
    }
}

pub fn text_field(
    input: &Entity<InputState>,
    title: &'static str,
    unit: &'static str,
    limit: Option<Limit>,
    error: bool,
    cx: &App,
) -> gpui::Div {
    text_field_of_width(px(92.), input, title, unit, limit, error, cx)
}

pub fn text_field_of_width(
    width: impl Into<Length> + Clone,
    input: &Entity<InputState>,
    title: &'static str,
    unit: &'static str,
    limit: Option<Limit>,
    error: bool,
    cx: &App,
) -> gpui::Div {
    div()
        .w(width)
        .flex_none()
        .debug_selector(move || format!("field-{title}"))
        .child(
            Input::new(input)
                .small()
                .w_full()
                .aria_label(title)
                .when_some(limit, |field, limit| paste_what_fits(field, input, limit))
                .when(!unit.is_empty(), |input| {
                    input.suffix(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(unit),
                    )
                })
                .when(error, |input| input.border_color(cx.theme().danger)),
        )
}

/// A percentage, or a source to take it from.
pub struct ValueField {
    field: Field,
    /// `None` while it is a percentage.
    source: Option<Source>,
    choice: Choices<Option<SourceKind>>,
    input: Entity<InputState>,
    error: bool,
    _subscriptions: [Subscription; 2],
}

pub enum ValueEvent {
    Typed(SharedString),
    Source(Source),
}

impl EventEmitter<ValueEvent> for ValueField {}

impl ValueField {
    /// `text` is the percentage, or the one to start from when `source` gives
    /// way to one.
    pub fn new(
        field: Field,
        text: String,
        source: Option<&Source>,
        sources: &[Choice<SourceKind>],
        names: &SourceNames,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<ValueField> {
        let mut choices = vec![Choice::new("Percentage", None)];
        let sources = sources.iter().filter(|c| c.value != SourceKind::None);
        choices.extend(sources.map(|c| Choice::new(c.label.clone(), Some(c.value.clone()))));
        let current = source.map(|source| source.kind.clone());
        let choices = with_current(choices, current.clone(), || {
            (current.clone()).map_or_else(String::new, |kind| names.label(&kind.into()))
        });
        let choice = select(choices, Some(current), true, window, cx);
        let source = source.cloned();
        cx.new(|cx| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
            let typed = cx.subscribe(&input, |_, input, event, cx| {
                if let InputEvent::Change = event {
                    cx.emit(ValueEvent::Typed(input.read(cx).value()));
                }
            });
            let chosen = on_choice(&choice, cx, |this: &mut ValueField, kind, cx| {
                match kind {
                    None => {
                        this.source = None;
                        cx.emit(ValueEvent::Typed(this.input.read(cx).value()));
                    }
                    Some(kind) => {
                        let inverted = this.source.as_ref().is_some_and(|source| source.inverted);
                        this.choose(Source { inverted, kind }, cx);
                    }
                }
                cx.notify();
            });
            ValueField {
                field,
                source,
                choice,
                input,
                error: false,
                _subscriptions: [typed, chosen],
            }
        })
    }

    /// What it holds. An invalid text counts as 0.
    pub fn value(&self, cx: &App) -> Amount {
        match &self.source {
            Some(source) => Amount::Source(source.clone()),
            None => whole_percent(&self.input.read(cx).value(), 100).unwrap_or(Amount::Percent(0)),
        }
    }

    fn choose(&mut self, source: Source, cx: &mut Context<Self>) {
        self.source = Some(source.clone());
        cx.emit(ValueEvent::Source(source));
        cx.notify();
    }

    pub fn set_error(&mut self, error: bool, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }
}

impl Render for ValueField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = field_name(self.field);
        h_flex()
            .gap_2()
            .child(
                Select::new(&self.choice)
                    .small()
                    .w(px(130.))
                    .accessibility_label(title),
            )
            .map(|row| match &self.source {
                None => row.child(text_field(&self.input, title, "%", None, self.error, cx)),
                Some(source) => row.child(
                    Checkbox::new("invert")
                        .small()
                        .label("Invert")
                        .checked(source.inverted)
                        .on_click(cx.listener(|this, inverted: &bool, _, cx| {
                            if let Some(mut source) = this.source.clone() {
                                source.inverted = *inverted;
                                this.choose(source, cx);
                            }
                        })),
                ),
            })
    }
}

/// What typing `text` as a whole percentage asks for.
pub fn whole_percent(text: &str, furthest: i32) -> Result<Amount, String> {
    (text.trim().parse::<i32>().ok())
        .filter(|percent| (-furthest..=furthest).contains(percent))
        .map(Amount::Percent)
        .ok_or_else(|| format!("Type a whole number from -{furthest} to {furthest}"))
}

/// Reads a number that is typed.
pub fn whole_number(text: &str, range: &std::ops::RangeInclusive<i32>) -> Result<i32, String> {
    let number = text.trim().parse().ok();
    number
        .filter(|number| range.contains(number))
        .ok_or_else(|| {
            let (lowest, highest) = (range.start(), range.end());
            format!("Type a whole number from {lowest} to {highest}")
        })
}

/// The percentage in a field for an amount, and the source if it has one.
pub fn amount_parts(amount: &Amount, otherwise: i32) -> (String, Option<&Source>) {
    match amount {
        Amount::Percent(percent) => (percent.to_string(), None),
        Amount::Source(source) => (otherwise.to_string(), Some(source)),
    }
}

/// Checks a typed name. The radio has no other letters.
pub fn name(text: &str, longest: usize) -> Result<String, String> {
    if text.len() > longest || !text.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return Err(format!(
            "Use up to {longest} unaccented letters, digits and symbols"
        ));
    }
    Ok(text.to_owned())
}

pub fn line_name(text: &str) -> Result<String, String> {
    name(text, MAX_NAME_BYTES)
}

/// A list with a check box next to it that turns the choice around.
#[allow(clippy::too_many_arguments)]
pub fn select_with_check<T: Clone + PartialEq + 'static>(
    title: &'static str,
    choices: &Choices<T>,
    check: &'static str,
    checked: bool,
    disabled: bool,
    changed: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> gpui::Div {
    labelled(
        title,
        h_flex()
            .gap_2()
            .child(
                Select::new(choices)
                    .small()
                    .w(px(160.))
                    .accessibility_label(title),
            )
            .child(
                Checkbox::new(SharedString::from(format!("{check}-{title}")))
                    .small()
                    .label(check)
                    .checked(checked)
                    .disabled(disabled)
                    .on_click(changed),
            ),
        cx,
    )
}

/// One of the model's own curves, and whether to read it the other way round.
pub fn curve_controls(
    curve: &Choices<i32>,
    backwards: bool,
    disabled: bool,
    changed: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    h_flex()
        .gap_2()
        .child(
            Select::new(curve)
                .small()
                .w(px(96.))
                .accessibility_label("Curve number"),
        )
        .child(
            Checkbox::new("backwards")
                .small()
                .label("Right to left")
                .checked(backwards)
                .disabled(disabled)
                .on_click(changed),
        )
}

/// Buttons of which one is on.
pub fn one_of<E: 'static, T: Clone + PartialEq + 'static>(
    id: &'static str,
    ways: Vec<(SharedString, T)>,
    current: &T,
    cx: &Context<E>,
    chosen: impl Fn(&mut E, T, &mut Context<E>) + 'static,
) -> ButtonGroup {
    let buttons = ways.iter().map(|(label, way)| {
        Button::new(label.clone())
            .label(label.clone())
            .selected(way == current)
    });
    let buttons: Vec<_> = buttons.collect();
    let form = cx.entity().downgrade();
    let chosen = std::rc::Rc::new(chosen);
    ButtonGroup::new(id)
        .outline()
        .small()
        .children(buttons)
        .on_click(move |selected: &Vec<usize>, _, cx| {
            if let Some((_, way)) = selected.first().and_then(|index| ways.get(*index)) {
                let _ = form.update(cx, |this, cx| chosen(this, way.clone(), cx));
            }
        })
}

pub fn flight_modes<E: 'static>(
    modes: [bool; FLIGHT_MODES],
    cx: &mut Context<E>,
    changed: impl Fn(&mut E, [bool; FLIGHT_MODES], &mut Context<E>) + Clone + 'static,
) -> gpui::Div {
    let buttons = modes.iter().enumerate().map(|(mode, on)| {
        let changed = changed.clone();
        Button::new(("flight-mode", mode))
            .xsmall()
            .label(format!("FM{mode}"))
            .map(|button| {
                if *on {
                    button.primary()
                } else {
                    button.outline()
                }
            })
            .toggled(*on)
            .on_click(cx.listener(move |this, _, _, cx| {
                let mut modes = modes;
                modes[mode] = !modes[mode];
                changed(this, modes, cx);
            }))
    });
    let buttons: Vec<_> = buttons.collect();
    labelled(
        "Works in flight modes",
        h_flex().h_6().gap_1().children(buttons),
        cx,
    )
}

/// The buttons under the form of a mix or an input line.
#[derive(Clone, Copy)]
pub enum Action {
    MoveUp,
    MoveDown,
    Delete,
    Done,
}

/// `place` is that of the line in its group, with how many there are, if it can
/// move.
pub fn line_actions<E: 'static>(
    delete: &'static str,
    place: Option<(usize, usize)>,
    cx: &mut Context<E>,
    act: impl Fn(&mut E, Action, &mut Context<E>) + Clone + 'static,
) -> gpui::Div {
    let button = |id: &'static str, label: &'static str, action: Action| {
        let act = act.clone();
        Button::new(id)
            .small()
            .label(label)
            .on_click(cx.listener(move |this, _, _, cx| act(this, action, cx)))
    };
    h_flex()
        .gap_2()
        .pt_1()
        .child(
            button("move-up", "Move up", Action::MoveUp)
                .outline()
                .disabled(place.is_none_or(|(position, _)| position == 0)),
        )
        .child(
            button("move-down", "Move down", Action::MoveDown)
                .outline()
                .disabled(place.is_none_or(|(position, count)| position + 1 >= count)),
        )
        .child(button("delete", delete, Action::Delete).danger())
        .child(div().flex_1())
        .child(button("done", "Done", Action::Done))
}

/// Where a line goes with a step up or down, if it can.
pub fn step((position, count): (usize, usize), down: bool) -> Option<usize> {
    if down {
        (position + 1 < count).then_some(position + 1)
    } else {
        position.checked_sub(1)
    }
}

/// Makes a change that the controls only offer if the library accepts it.
pub fn edit<T>(
    document: &Entity<Document>,
    cx: &mut App,
    change: impl FnOnce(&mut Model) -> Result<T, tx_workshop_model::Error>,
) -> Option<T> {
    document.update(cx, |document, cx| {
        cx.notify();
        document
            .edit(change)
            .inspect_err(|error| eprintln!("Could not change the model: {error}"))
            .ok()
    })
}

/// A sign on a row that won't do what it seems to.
pub fn sign(id: impl Into<ElementId>, text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let text = text.into();
    div()
        .id(id)
        .flex_none()
        .child(
            Icon::new(IconName::TriangleAlert)
                .small()
                .text_color(cx.theme().warning),
        )
        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        .into_any_element()
}

/// Something that stands out, but can be as it should.
pub fn notice(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    let icon = Icon::new(IconName::TriangleAlert).small();
    let icon = icon.text_color(cx.theme().warning);
    h_flex()
        .gap_1()
        .text_sm()
        .child(div().flex_none().child(icon))
        .child(div().min_w_0().child(text.into()))
}

/// Says that things get in each other's way, for all to see.
pub fn conflict(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    let icon = Icon::new(IconName::TriangleAlert).small();
    h_flex()
        .gap_1()
        .text_sm()
        .text_color(cx.theme().danger)
        .child(div().flex_none().child(icon))
        .child(div().min_w_0().child(text.into()))
}

/// Says that the radio lacks what a row names.
pub fn missing(names: &[String], radio: &RadioType) -> Option<String> {
    (!names.is_empty()).then(|| {
        format!(
            "The {} doesn't have {}. The radio will replace that the next time it saves this \
             model.",
            radio.short_name,
            names.join(" or ")
        )
    })
}

/// Stands in for a table that can't be shown.
pub fn problem(problem: PartProblem, cx: &App) -> gpui::Div {
    v_flex()
        .p_6()
        .gap_1()
        .child(format!(
            "This model's {} can't be shown or edited.",
            problem.part
        ))
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "The app isn't sure how to read them: {problem}. The file is left as it is."
                )),
        )
}

/// A source in a row: its own name, and the one that the person gave it.
pub fn source_cell(source: &Source, own: &str, given: Option<&str>, cx: &App) -> gpui::Div {
    let muted = cx.theme().muted_foreground;
    let none = source.is_none();
    h_flex()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .when(given.is_some(), |cell| cell.flex_none())
                .truncate()
                .map(|cell| match none {
                    true => cell.text_color(muted),
                    false => cell.font_weight(gpui::FontWeight::MEDIUM),
                })
                .child(if none {
                    "---".to_owned()
                } else {
                    own.to_owned()
                }),
        )
        .children(given.map(|name| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(muted)
                .child(name.to_owned())
        }))
}

/// The name of an input or channel, over the one that the person gave it.
pub fn group_name(own: String, given: Option<String>, cx: &App) -> gpui::Div {
    v_flex()
        .min_w_0()
        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(own))
        .children(given.map(|name| {
            div()
                .truncate()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(name)
        }))
}

/// A percentage as a bar that starts in the middle and is full at 100% either
/// way.
pub fn bar(percent: i32, cx: &App) -> gpui::Div {
    let length = percent.unsigned_abs().min(100) as f32 / 200.;
    let start = if percent < 0 { 0.5 - length } else { 0.5 };
    div()
        .relative()
        .h(px(3.))
        .w_full()
        .rounded_full()
        .bg(cx.theme().border)
        .child(
            div()
                .absolute()
                .h_full()
                .left(gpui::relative(start))
                .w(gpui::relative(length))
                .bg(cx.theme().primary),
        )
}
/// Puts groups of controls next to each other, so many in a row.
pub fn side_by_side<T>(groups: Vec<Vec<T>>, count: usize) -> Vec<Vec<T>> {
    let mut rows: Vec<Vec<T>> = Vec::new();
    for (index, group) in groups.into_iter().enumerate() {
        match rows.last_mut() {
            Some(row) if index % count != 0 => row.extend(group),
            _ => rows.push(group),
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_stay_the_same() {
        for step in 0..4096 {
            let colour = step * 4099 % 0x100_0000;
            assert_eq!(number_of(rgb(colour).into()), colour);
        }
    }

    #[test]
    fn only_some_switches_have_an_opposite() {
        assert!(chosen_switch(SwitchKind::Trainer, true).inverted);
        for kind in [SwitchKind::On, SwitchKind::Once, SwitchKind::None] {
            assert!(!chosen_switch(kind.clone(), true).inverted);
            let old = |inverted| Switch {
                inverted,
                kind: kind.clone(),
            };
            assert!(is_not_off(&old(false)) && !is_not_off(&old(true)));
        }
    }

    #[test]
    fn a_paste_is_cut_to_fit() {
        let radio = Limit::Radio(6);
        assert_eq!(radio.cut("Aileron", ""), "Ailero");
        let label = Limit::Label(LabelLanguage::default());
        assert_eq!(label.cut("Käse 收 éééééé", ""), "Käse  éééé");
        assert_eq!(radio.cut("Größe\n", "ab"), "Gre");
        assert_eq!(radio.cut("one\r\ntwo", ""), "one tw");
        assert_eq!(radio.cut("more", "Rudder"), "");
        // One that is too long already.
        assert_eq!(radio.cut("more", "Rudder left"), "");
        assert_eq!(Limit::Letters(3).cut("Größe", "x"), "Gr");
    }
}
