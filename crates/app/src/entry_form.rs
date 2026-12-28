// SPDX-License-Identifier: GPL-3.0-or-later

//! A form for one numbered entry of a model, such as a logical switch.
//!
//! A [`Page`](crate::entry_table::Page) says which controls the form has, from
//! what the model holds now. So after every choice the form is made again.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Focusable, HitboxBehavior, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels,
    Render, SharedString, Styled, Subscription, Window, canvas, div, img, prelude::*, px, rgb,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    color_picker::ColorPickerState,
    h_flex,
    input::{InputEvent, InputState},
    select::{Select, SelectEvent},
    v_flex,
};
use tx_workshop_model::{
    CustomCurve, Error, FileKind, Model, Source, SourceKind, Switch, SwitchKind,
};

use crate::curve_drawing;
use crate::document::{Document, Typing};
use crate::entry_table::Page;
use crate::form::{self, Choice, Choices, Limit, hint, labelled, row};
use crate::previews::{Listen, Previews};
use crate::workspace::sentence;

/// A change to the model.
pub type Change = Box<dyn FnOnce(&mut Model) -> Result<(), Error>>;

fn boxed(change: impl FnOnce(&mut Model) -> Result<(), Error> + 'static) -> Change {
    Box::new(change)
}

const NARROW: Pixels = px(56.);

type Parse = Rc<dyn Fn(&str) -> Result<Change, String>>;
type Pick = Rc<dyn Fn(usize) -> Change>;
type Paint = Rc<dyn Fn(u32) -> Change>;
type Toggle = Rc<dyn Fn(bool) -> Change>;
type ToggleOne = Rc<dyn Fn(usize, bool) -> Change>;

pub enum FormEvent {
    Closed,
    /// There is a new entry with this number, to show instead.
    Added(u8),
}

/// Everything in a form.
#[derive(Default)]
pub struct Layout {
    pub rows: Vec<Vec<Control>>,
    /// Explanations under the controls.
    pub notes: Vec<String>,
    /// Something to notice that can be as it should.
    pub notice: Option<String>,
    /// What is wrong between this entry and others.
    pub conflict: Option<String>,
    pub buttons: Vec<Action>,
    pub drawing: Option<Drawing>,
    /// A picture from the card, at the end of the form.
    pub picture: Option<PathBuf>,
}

/// A drawing of a curve, whose points can be dragged.
pub struct Drawing {
    curve: CustomCurve,
    /// Takes the number of a point, and where to put it in percent.
    move_point: Rc<dyn Fn(usize, i32, i32) -> Change>,
}

impl Drawing {
    pub fn new<C>(
        curve: CustomCurve,
        move_point: impl Fn(usize, i32, i32) -> C + 'static,
    ) -> Drawing
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        Drawing {
            curve,
            move_point: Rc::new(move |point, across, up| boxed(move_point(point, across, up))),
        }
    }
}

/// A button that changes the whole entry.
pub struct Action {
    pub label: &'static str,
    pub help: &'static str,
    pub disabled: bool,
    /// Whether it removes something.
    deletes: bool,
    change: Rc<dyn Fn() -> Change>,
}

impl Action {
    pub fn new<C>(
        label: &'static str,
        help: &'static str,
        disabled: bool,
        change: impl Fn() -> C + 'static,
    ) -> Action
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        Action {
            label,
            help,
            disabled,
            deletes: false,
            change: Rc::new(move || boxed(change())),
        }
    }

    pub fn deleting(mut self) -> Action {
        self.deletes = true;
        self
    }
}

pub struct Control {
    /// Also tells the controls of a form apart.
    title: &'static str,
    /// What to call it instead.
    name: Option<SharedString>,
    kind: Kind,
    /// How wide its list or field is.
    width: Pixels,
    /// A colour to show next to a list, as `0xRRGGBB`.
    swatch: Option<u32>,
    /// What the button next to it plays, and whether it can.
    listen: Option<(Listen, bool)>,
    /// Whether its list has a search field although it is short.
    searchable: bool,
}

#[derive(Clone)]
enum Kind {
    Text {
        text: String,
        unit: &'static str,
        limit: Option<Limit>,
        parse: Parse,
    },
    Choose {
        labels: Vec<SharedString>,
        current: Option<usize>,
        pick: Pick,
        check: Option<Check>,
    },
    Check(Check),
    /// Any colour, as `0xRRGGBB`.
    Colour {
        colour: u32,
        paint: Paint,
    },
    /// Several check boxes for things that have names of their own.
    Ticks {
        ticks: Vec<Tick>,
        toggle: ToggleOne,
    },
    /// A field for the name of something new, which only counts once the person
    /// presses its button.
    Add {
        limit: Limit,
        parse: Parse,
    },
}

#[derive(Clone)]
pub struct Tick {
    pub label: SharedString,
    pub on: bool,
    pub disabled: bool,
}

#[derive(Clone)]
struct Check {
    label: &'static str,
    on: bool,
    disabled: bool,
    toggle: Toggle,
}

fn plain_sources(document: &Document) -> Vec<Choice<Source>> {
    let names = document.source_names();
    let sources = (document.model()).logical_source_choices(document.hardware());
    let sources = sources.into_iter().filter(|source| !source.inverted);
    let choices = sources.map(|source| Choice::new(names.label(&source), source));
    choices.collect()
}

impl Control {
    /// A text field. `parse` says what a text asks for, or why it isn't valid.
    pub fn text<C>(
        title: &'static str,
        text: String,
        unit: &'static str,
        parse: impl Fn(&str) -> Result<C, String> + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let parse: Parse = Rc::new(move |text| parse(text).map(boxed));
        let kind = Kind::Text {
            text,
            unit,
            limit: None,
            parse,
        };
        Control::new(title, kind)
    }

    /// A field for a name of up to `longest` of the radio's letters.
    pub fn name<C>(
        title: &'static str,
        name: &str,
        longest: usize,
        change: impl Fn(String) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let parse = move |text: &str| form::name(text, longest).map(&change);
        let mut control = Control::text(title, name.to_owned(), "", parse);
        if let Kind::Text { limit, .. } = &mut control.kind {
            *limit = Some(Limit::Radio(longest));
        }
        control
    }

    /// A list. If `current` isn't in it, the list shows nothing.
    fn new(title: &'static str, kind: Kind) -> Control {
        let width = match kind {
            Kind::Text { .. } => px(92.),
            _ => px(180.),
        };
        Control {
            title,
            name: None,
            kind,
            width,
            swatch: None,
            listen: None,
            searchable: false,
        }
    }

    /// Adds a button to hear what is chosen.
    pub fn set_listen(&mut self, listen: Listen, is_there: bool) {
        self.listen = Some((listen, is_there));
    }

    pub fn with_swatch(mut self, colour: u32) -> Control {
        self.swatch = Some(colour);
        self
    }

    /// Shows a name that isn't known beforehand in place of the title.
    pub fn called(mut self, name: String) -> Control {
        self.name = Some(name.into());
        self
    }

    fn label(&self) -> SharedString {
        self.name.clone().unwrap_or_else(|| self.title.into())
    }

    /// Gives a list room for long texts.
    pub fn wide(mut self) -> Control {
        self.width = px(340.);
        self
    }

    /// For names, and for one of several short lists next to each other.
    pub fn medium(mut self) -> Control {
        self.width = px(136.);
        self
    }

    /// For one of many small numbers next to each other.
    pub fn narrow(mut self) -> Control {
        self.width = NARROW;
        self
    }

    pub fn choose<T, C>(
        title: &'static str,
        choices: Vec<Choice<T>>,
        current: &T,
        pick: impl Fn(T) -> C + 'static,
    ) -> Control
    where
        T: Clone + PartialEq + 'static,
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let current = choices.iter().position(|choice| choice.value == *current);
        let labels = choices.iter().map(|choice| choice.label.clone()).collect();
        let kind = Kind::Choose {
            labels,
            current,
            pick: Rc::new(move |index| boxed(pick(choices[index].value.clone()))),
            check: None,
        };
        Control::new(title, kind)
    }

    /// A list of the card's files. `none` is what having no file is called.
    pub fn file<C>(
        title: &'static str,
        document: &Document,
        kind: FileKind,
        none: &'static str,
        now: &str,
        change: impl Fn(String) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let choices = form::file_choices(document, kind, none, now);
        let mut control = Control::choose(title, choices, &now.to_owned(), change);
        control.searchable = true;
        control
    }

    pub fn check<C>(
        title: &'static str,
        label: &'static str,
        on: bool,
        toggle: impl Fn(bool) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let kind = Kind::Check(Check {
            label,
            on,
            disabled: false,
            toggle: Rc::new(move |on| boxed(toggle(on))),
        });
        Control::new(title, kind)
    }

    pub fn colour<C>(
        title: &'static str,
        colour: u32,
        paint: impl Fn(u32) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let paint: Paint = Rc::new(move |colour| boxed(paint(colour)));
        Control::new(title, Kind::Colour { colour, paint })
    }

    pub fn ticks<C>(
        title: &'static str,
        ticks: Vec<Tick>,
        toggle: impl Fn(&str, bool) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let labels: Vec<_> = ticks.iter().map(|tick| tick.label.clone()).collect();
        let kind = Kind::Ticks {
            ticks,
            toggle: Rc::new(move |index, on| boxed(toggle(&labels[index], on))),
        };
        Control::new(title, kind)
    }

    pub fn add<C>(
        title: &'static str,
        limit: Limit,
        parse: impl Fn(&str) -> Result<C, String> + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let kind = Kind::Add {
            limit,
            parse: Rc::new(move |text| parse(text).map(boxed)),
        };
        Control::new(title, kind)
    }

    pub fn with_check<C>(
        mut self,
        label: &'static str,
        on: bool,
        disabled: bool,
        toggle: impl Fn(bool) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        if let Kind::Choose { check, .. } = &mut self.kind {
            *check = Some(Check {
                label,
                on,
                disabled,
                toggle: Rc::new(move |on| boxed(toggle(on))),
            });
        }
        self
    }

    /// Takes a choice off the list.
    pub fn leave_out(&mut self, label: &str) {
        if let Kind::Choose {
            labels,
            current,
            pick,
            ..
        } = &mut self.kind
            && let Some(place) = labels.iter().position(|other| other.as_ref() == label)
        {
            labels.remove(place);
            let old = move |index: usize| index + usize::from(index >= place);
            *current = (0..labels.len()).find(|index| Some(old(*index)) == *current);
            let all = pick.clone();
            *pick = Rc::new(move |index| all(old(index)));
        }
    }

    /// A list of sources, which can be inverted.
    pub fn source<C>(
        title: &'static str,
        document: &Document,
        source: &Source,
        change: impl Fn(Source) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let names = document.source_names();
        let sources = (document.model()).logical_source_choices(document.hardware());
        let choices = sources
            .into_iter()
            .map(|source| Choice::new(names.label(&source), source.kind));
        let Source { inverted, kind } = source.clone();
        let choices = form::with_current(choices.collect(), kind.clone(), || {
            names.label(&kind.clone().into())
        });
        let change = Rc::new(change);
        let pick = {
            let change = change.clone();
            move |kind: SourceKind| {
                let inverted = inverted && kind != SourceKind::None;
                change(Source { inverted, kind })
            }
        };
        let is_none = kind == SourceKind::None;
        Control::choose(title, choices, &kind.clone(), pick).with_check(
            "Invert",
            inverted,
            is_none,
            move |inverted| {
                let kind = kind.clone();
                change(Source { inverted, kind })
            },
        )
    }

    /// A list of sources for something that can't have an inverted one.
    pub fn plain_source<C>(
        title: &'static str,
        document: &Document,
        source: &Source,
        change: impl Fn(Source) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let label = || document.source_names().label(source);
        let choices = form::with_current(plain_sources(document), source.clone(), label);
        Control::choose(title, choices, source, change)
    }

    /// A list of sources in place of something that isn't one, with this label.
    pub fn new_source<C>(
        title: &'static str,
        document: &Document,
        now: String,
        change: impl Fn(Source) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let sources = plain_sources(document).into_iter();
        let mut choices = vec![Choice::new(now, None)];
        choices.extend(sources.map(|choice| Choice {
            label: choice.label,
            value: Some(choice.value),
        }));
        Control::choose(title, choices, &None, move |source: Option<Source>| {
            let change = source.map(&change);
            move |model: &mut Model| change.map_or(Ok(()), |change| change(model))
        })
    }

    /// A list of switches. `none` is what having no switch is called.
    pub fn switch<C>(
        title: &'static str,
        document: &Document,
        none: &'static str,
        switch: &Switch,
        change: impl Fn(Switch) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let switches = document.switch_choices();
        Control::switch_among(title, document, switches, none, switch, change)
    }

    /// The same for what turns a special or global function on.
    pub fn function_switch<C>(
        title: &'static str,
        document: &Document,
        none: &'static str,
        switch: &Switch,
        change: impl Fn(Switch) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let switches = document.function_switch_choices();
        Control::switch_among(title, document, switches, none, switch, change)
    }

    fn switch_among<C>(
        title: &'static str,
        document: &Document,
        switches: Vec<Switch>,
        none: &'static str,
        switch: &Switch,
        change: impl Fn(Switch) -> C + 'static,
    ) -> Control
    where
        C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    {
        let mut choices = form::switch_list(document, switches, switch);
        for choice in &mut choices {
            if choice.value == SwitchKind::None {
                choice.label = none.into();
            }
        }
        let Switch { inverted, kind } = switch.clone();
        let change = Rc::new(change);
        let pick = {
            let change = change.clone();
            move |kind: SwitchKind| change(form::chosen_switch(kind, inverted))
        };
        let is_off = form::is_not_off(switch);
        Control::choose(title, choices, &kind.clone(), pick).with_check(
            "Not",
            inverted,
            is_off,
            move |inverted| {
                let kind = kind.clone();
                change(Switch { inverted, kind })
            },
        )
    }
}

/// What a control keeps while the form is open.
enum State {
    Text(Entity<InputState>),
    Choose(Choices<usize>),
    Colour(Entity<ColorPickerState>),
    Check,
}

pub struct EntryForm {
    document: Entity<Document>,
    page: &'static Page,
    number: u8,
    /// Whether it is all that its section shows, so that it stays open.
    alone: bool,
    layout: Layout,
    states: BTreeMap<&'static str, State>,
    /// The fields that hold something that isn't in the model, because it isn't
    /// valid.
    errors: BTreeMap<&'static str, SharedString>,
    /// Why the last choice changed nothing.
    refused: Option<SharedString>,
    /// The point of the drawing that the mouse holds, counted from 0.
    held: Option<usize>,
    subscriptions: Vec<Subscription>,
    _previews: Option<Subscription>,
    _closing: Subscription,
}

impl EventEmitter<FormEvent> for EntryForm {}

impl EntryForm {
    pub fn new(
        document: Entity<Document>,
        page: &'static Page,
        number: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> EntryForm {
        let previews = Previews::of_app(cx);
        let closing = cx.entity_id();
        let closing = cx.on_release(move |_, cx| {
            if let Some(previews) = Previews::of_app(cx) {
                previews.update(cx, |previews, cx| previews.keep_only(closing, None, cx));
            }
        });
        let mut this = EntryForm {
            document,
            page,
            number,
            alone: false,
            layout: Layout::default(),
            states: BTreeMap::new(),
            errors: BTreeMap::new(),
            refused: None,
            held: None,
            subscriptions: Vec::new(),
            _previews: previews.map(|all| cx.observe(&all, |_, _, cx| cx.notify())),
            _closing: closing,
        };
        this.fill(window, cx);
        this
    }

    pub fn set_alone(&mut self, alone: bool) {
        self.alone = alone;
    }

    pub fn number(&self) -> u8 {
        self.number
    }

    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    /// Makes every control again from what the model holds.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.layout = (self.page.form)(self.document.read(cx), self.number);
        self.errors.clear();
        self.states.clear();
        self.subscriptions.clear();
        for control in self.layout.rows.iter().flatten() {
            let title = control.title;
            let state = match &control.kind {
                Kind::Text { text, limit, .. } => {
                    let (text, limit) = (text.clone(), *limit);
                    let input = cx.new(|cx| form::text_state(text, limit, window, cx));
                    let typed = cx.subscribe(&input, move |this, input, event, cx| {
                        if let InputEvent::Change = event {
                            let text = input.read(cx).value();
                            this.type_in(title, &text, cx);
                        }
                    });
                    self.subscriptions.push(typed);
                    State::Text(input)
                }
                Kind::Choose {
                    labels, current, ..
                } => {
                    let searchable = control.searchable || labels.len() > 9;
                    let choices = labels.iter().cloned().enumerate();
                    let choices = choices.map(|(index, label)| Choice::new(label, index));
                    let list = form::select(choices, *current, searchable, window, cx);
                    let chosen =
                        cx.subscribe_in(&list, window, move |this, _, event, window, cx| {
                            if let SelectEvent::Confirm(Some(index)) = event
                                && let Some(Kind::Choose { pick, .. }) = this.kind(title)
                            {
                                this.change(title, pick(*index), window, cx);
                            }
                        });
                    self.subscriptions.push(chosen);
                    State::Choose(list)
                }
                Kind::Add { limit, .. } => {
                    let limit = Some(*limit);
                    let input = cx.new(|cx| form::text_state(String::new(), limit, window, cx));
                    let entered =
                        cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                            if let InputEvent::PressEnter { .. } = event {
                                this.add(title, window, cx);
                            }
                        });
                    self.subscriptions.push(entered);
                    State::Text(input)
                }
                Kind::Colour { colour, .. } => {
                    let (state, picked) = form::colour_state(
                        *colour,
                        window,
                        cx,
                        move |this: &mut Self, to, _, cx| {
                            this.paint(title, to, cx);
                        },
                    );
                    self.subscriptions.push(picked);
                    State::Colour(state)
                }
                Kind::Check(_) | Kind::Ticks { .. } => State::Check,
            };
            self.states.insert(title, state);
        }
        // The button must not stop something else than it would play.
        if let Some(previews) = Previews::of_app(cx) {
            let (owner, listen) = (cx.entity_id(), self.listen());
            previews.update(cx, |previews, cx| {
                previews.keep_only(owner, listen.map(|(listen, _)| listen), cx);
            });
        }
        cx.notify();
    }

    fn listen(&self) -> Option<&(Listen, bool)> {
        let mut controls = self.layout.rows.iter().flatten();
        controls.find_map(|control| control.listen.as_ref())
    }

    /// The button to hear what is chosen, or to stop that.
    fn listen_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let (listen, is_there) = self.listen()?.clone();
        let previews = Previews::of_app(cx)?;
        let owner = cx.entity_id();
        let is_playing = previews.read(cx).is_playing(owner);
        let (label, help) = match is_playing {
            true => ("Stop", "Stops the preview"),
            false => ("Preview", "Plays it once on this computer"),
        };
        let button = Button::new("preview")
            .small()
            .outline()
            .debug_selector(|| "preview".into())
            .label(label)
            .tooltip(help)
            .disabled(!is_there && !is_playing);
        Some(button.on_click(cx.listener(move |this, _, _, cx| {
            let document = this.document.read(cx);
            let settings = document.settings().clone();
            let card = document.files().card().cloned();
            let listen = listen.clone();
            previews.update(cx, |previews, cx| match is_playing {
                true => previews.stop(cx),
                false => previews.play(owner, listen, card, &settings, cx),
            });
        })))
    }

    /// Why a person doesn't hear the preview.
    fn listen_problem(&self, cx: &mut Context<Self>) -> Option<SharedString> {
        let owner = cx.entity_id();
        let previews = Previews::of_app(cx)?;
        let previews = previews.read(cx);
        let is_silent = previews.is_playing(owner) && previews.is_silent();
        let silent = "The volume next to the simulated radio is at 0%, so you can't hear this.";
        previews.problem(owner).or(is_silent.then(|| silent.into()))
    }

    fn kind(&self, title: &str) -> Option<Kind> {
        let mut controls = self.layout.rows.iter().flatten();
        let control = controls.find(|control| control.title == title)?;
        Some(control.kind.clone())
    }

    fn type_in(&mut self, title: &'static str, text: &str, cx: &mut Context<Self>) {
        let Some(Kind::Text { parse, .. }) = self.kind(title) else {
            return;
        };
        let typing = Typing::Entry(self.page.part, self.number, title);
        let result = self.document.update(cx, |document, cx| {
            cx.notify();
            document.type_text(typing, parse(text))
        });
        match result {
            Ok(()) => self.errors.remove(title),
            Err(error) => self.errors.insert(title, error.into()),
        };
        self.refused = None;
        // The other controls must start from the new value. Typing doesn't
        // change which controls there are, so they can stay.
        self.layout = (self.page.form)(self.document.read(cx), self.number);
        cx.notify();
    }

    /// Like typing, as the colour can follow the mouse.
    fn paint(&mut self, title: &'static str, colour: u32, cx: &mut Context<Self>) {
        let Some(Kind::Colour { paint, .. }) = self.kind(title) else {
            return;
        };
        let typing = Typing::Entry(self.page.part, self.number, title);
        let result = self.document.update(cx, |document, cx| {
            cx.notify();
            document.type_text(typing, Ok(paint(colour)))
        });
        self.refused = result.err().map(SharedString::from);
        self.layout = (self.page.form)(self.document.read(cx), self.number);
        cx.notify();
    }

    /// Puts the held point of the drawing at a place in percent.
    fn drag(&mut self, (across, up): (i32, i32), window: &mut Window, cx: &mut Context<Self>) {
        let (Some(point), Some(drawing)) = (self.held, &self.layout.drawing) else {
            return;
        };
        let change = (drawing.move_point)(point, across, up);
        let typing = Typing::Entry(self.page.part, self.number, "drawing");
        let result = self.document.update(cx, |document, cx| {
            cx.notify();
            document.type_text(typing, Ok(change))
        });
        self.refused = result.err().map(SharedString::from);
        self.layout = (self.page.form)(self.document.read(cx), self.number);
        for control in self.layout.rows.iter().flatten() {
            if let (Kind::Text { text, .. }, Some(State::Text(input))) =
                (&control.kind, self.states.get(control.title))
                && input.read(cx).value() != text.as_str()
            {
                let text = text.clone();
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                self.errors.remove(control.title);
            }
        }
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.held = None;
        (self.document).update(cx, |document, _| document.stop_typing());
    }

    fn drawing(&self, drawing: &Drawing, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let form = cx.entity();
        let curve = drawing.curve.clone();
        let mouse = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let area = curve_drawing::inside(bounds);
                window.on_mouse_event({
                    let form = form.clone();
                    move |event: &MouseDownEvent, phase, window, cx| {
                        if phase.bubble()
                            && event.button == MouseButton::Left
                            && hitbox.is_hovered(window)
                        {
                            let held = curve_drawing::point_at(&curve, event.position, area);
                            form.update(cx, |this, _| this.held = held);
                        }
                    }
                });
                window.on_mouse_event({
                    let form = form.clone();
                    move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase.capture() && form.read(cx).held.is_some() {
                            let place = curve_drawing::percent_at(event.position, area);
                            form.update(cx, |this, cx| {
                                // The release can happen outside the window.
                                if event.pressed_button == Some(MouseButton::Left) {
                                    this.drag(place, window, cx);
                                } else {
                                    this.let_go(cx);
                                }
                            });
                        }
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture()
                        && event.button == MouseButton::Left
                        && form.read(cx).held.is_some()
                    {
                        form.update(cx, |this, cx| this.let_go(cx));
                    }
                });
            },
        );
        div()
            .relative()
            .size(px(240.))
            .flex_none()
            .debug_selector(|| "drawing".into())
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(curve_drawing::drawing(drawing.curve.clone(), true, cx))
            .child(mouse.absolute().top_0().left_0().size_full())
    }

    /// Makes a change that isn't typed. `title` is the control that it came
    /// from.
    fn change(
        &mut self,
        title: &'static str,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.document.update(cx, |document, cx| {
            cx.notify();
            document.edit(change)
        });
        self.fill(window, cx);
        self.refused = result.err().map(|error| sentence(&error));
        // The list that was used is a new one now. Keep the keyboard on it.
        if let Some(State::Choose(list)) = self.states.get(title) {
            let focus = list.focus_handle(cx);
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
    }

    /// Adds what is typed in the field with this title.
    fn add(&mut self, title: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(Kind::Add { parse, .. }), Some(State::Text(input))) =
            (self.kind(title), self.states.get(title))
        else {
            return;
        };
        let text = input.read(cx).value().trim().to_owned();
        match parse(&text) {
            Ok(change) => {
                self.change(title, change, window, cx);
                let refused = self.refused.is_some();
                if let Some(State::Text(input)) = self.states.get(title) {
                    input.update(cx, |input, cx| {
                        if refused {
                            input.set_value(text, window, cx);
                        }
                        // For the next one.
                        input.focus(window, cx);
                    });
                }
            }
            // The rest of the model can still be saved.
            Err(error) => {
                self.refused = Some(error.into());
                cx.notify();
            }
        }
    }

    /// Makes the change of a button, which can remove the entry or add another.
    fn act(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.page;
        let numbers = |this: &Self, cx: &App| -> Vec<u8> {
            let rows = (page.rows)(this.document.read(cx));
            rows.iter().map(|row| row.number).collect()
        };
        let before = numbers(self, cx);
        self.change("", change, window, cx);
        let after = numbers(self, cx);
        if let Some(new) = after.iter().find(|number| !before.contains(number)) {
            cx.emit(FormEvent::Added(*new));
        } else if !after.contains(&self.number) {
            cx.emit(FormEvent::Closed);
        }
    }

    fn checkbox(&self, title: &'static str, check: &Check, cx: &mut Context<Self>) -> Checkbox {
        let toggle = check.toggle.clone();
        Checkbox::new(SharedString::from(format!("{}-{title}", check.label)))
            .small()
            .label(check.label)
            .checked(check.on)
            .disabled(check.disabled)
            .on_click(cx.listener(move |this, on: &bool, window, cx| {
                this.change(title, toggle(*on), window, cx);
            }))
    }

    fn control(&self, control: &Control, cx: &mut Context<Self>) -> Option<AnyElement> {
        let title = control.title;
        let element = match (&control.kind, self.states.get(title)?) {
            (Kind::Text { unit, limit, .. }, State::Text(input)) => {
                let error = self.errors.contains_key(title);
                form::text_field_of_width(control.width, input, title, unit, *limit, error, cx)
                    .into_any_element()
            }
            (Kind::Choose { check, .. }, State::Choose(list)) => h_flex()
                .gap_2()
                .debug_selector(move || format!("choice-{title}"))
                .child(
                    Select::new(list)
                        .small()
                        .w(control.width)
                        .accessibility_label(title),
                )
                .children(control.swatch.map(|colour| {
                    let square = div().size_5().flex_none().rounded_sm().border_1();
                    square.border_color(cx.theme().border).bg(rgb(colour))
                }))
                .children(check.as_ref().map(|check| self.checkbox(title, check, cx)))
                .children(match control.listen {
                    Some(_) => self.listen_button(cx),
                    None => None,
                })
                .into_any_element(),
            (Kind::Colour { .. }, State::Colour(state)) => form::colour_field(state, title)
                .debug_selector(move || format!("colour-{title}"))
                .into_any_element(),
            (Kind::Check(check), State::Check) => h_flex()
                .h_6()
                .debug_selector(move || format!("check-{title}"))
                .child(self.checkbox(title, check, cx))
                .into_any_element(),
            (Kind::Ticks { ticks, toggle }, State::Check) => {
                let boxes = ticks.iter().enumerate().map(|(index, tick)| {
                    let toggle = toggle.clone();
                    let label = tick.label.clone();
                    let check = Checkbox::new((title, index))
                        .small()
                        .label(label.clone())
                        .checked(tick.on)
                        .disabled(tick.disabled)
                        .on_click(cx.listener(move |this, on: &bool, window, cx| {
                            this.change(title, toggle(index, *on), window, cx);
                        }));
                    div()
                        .debug_selector(move || format!("tick-{label}"))
                        .child(check)
                });
                h_flex()
                    .flex_wrap()
                    .gap_x_4()
                    .gap_y_2()
                    .min_h_6()
                    .children(boxes)
                    .into_any_element()
            }
            (Kind::Add { limit, .. }, State::Text(input)) => h_flex()
                .gap_2()
                .child(form::text_field_of_width(
                    control.width,
                    input,
                    title,
                    "",
                    Some(*limit),
                    false,
                    cx,
                ))
                .child(
                    Button::new(SharedString::from(format!("add-{title}")))
                        .small()
                        .outline()
                        .label("Add")
                        .debug_selector(move || format!("add-{title}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.add(title, window, cx);
                        })),
                )
                .into_any_element(),
            _ => return None,
        };
        Some(labelled(control.label(), element, cx).into_any_element())
    }
}

impl Render for EntryForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = Vec::new();
        for controls in &self.layout.rows {
            let mut controls_shown = Vec::new();
            for control in controls {
                controls_shown.extend(self.control(control, cx));
            }
            // Many small ones belong together.
            let narrow = controls.iter().all(|control| control.width == NARROW);
            let row = row().when(narrow, |row| row.gap_x_2());
            rows.push(row.children(controls_shown));
        }
        let notes = self.layout.notes.iter().map(|note| hint(note.clone(), cx));
        let notes: Vec<_> = notes.collect();
        let errors = (self.errors.iter())
            .map(|(title, error)| {
                let mut controls = self.layout.rows.iter().flatten();
                let control = controls.find(|control| control.title == *title);
                let title = control.map_or((*title).into(), Control::label);
                SharedString::from(format!("{title}: {error}"))
            })
            .chain(self.refused.clone())
            .chain(self.listen_problem(cx));
        let errors: Vec<_> = errors
            .map(|error| div().text_sm().text_color(cx.theme().danger).child(error))
            .collect();
        let mut buttons = Vec::new();
        for action in &self.layout.buttons {
            let change = action.change.clone();
            let button = Button::new(action.label)
                .small()
                .map(|button| match action.deletes {
                    true => button.danger(),
                    false => button.outline(),
                })
                .debug_selector(|| format!("action-{}", action.label))
                .label(action.label)
                .tooltip(action.help)
                .disabled(action.disabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(change(), window, cx);
                }));
            buttons.push(button);
        }
        let controls = v_flex()
            .gap_4()
            .children(rows)
            .children(
                self.layout
                    .conflict
                    .clone()
                    .map(|text| form::conflict(text, cx)),
            )
            .children((self.layout.notice.clone()).map(|text| form::notice(text, cx)))
            .when(!notes.is_empty(), |body| {
                body.child(v_flex().gap_1().children(notes))
            })
            .children(errors);
        let drawing = (self.layout.drawing.as_ref()).map(|drawing| self.drawing(drawing, cx));
        let picture = self.layout.picture.clone().map(|file| {
            img(file)
                .debug_selector(|| "picture".into())
                .w(px(192.))
                .h(px(114.))
                .flex_none()
                .object_fit(ObjectFit::Contain)
                .with_fallback(|| {
                    div()
                        .text_xs()
                        .child("The app can't show this picture.")
                        .into_any_element()
                })
        });
        form::body(cx)
            .child(
                h_flex()
                    .items_start()
                    .gap_6()
                    .child(controls.flex_1().min_w_0())
                    .children(drawing)
                    .children(picture),
            )
            .when(!self.alone || !buttons.is_empty(), |body| {
                let done = (!self.alone).then(|| {
                    Button::new("done")
                        .small()
                        .label("Done")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(FormEvent::Closed)))
                });
                body.child(
                    h_flex()
                        .gap_2()
                        .pt_1()
                        .children(buttons)
                        .child(div().flex_1())
                        .children(done),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::{Card, Part};

    use super::*;
    use crate::card_files::CardFiles;
    use crate::describe::modules as words;
    use crate::test_card::TestCard;
    use crate::{
        buttons, checks, curves, features, flight_modes, global_variables, heli, logical_switches,
        main_screens, mixer_scripts, model_settings, modules, special_functions, telemetry,
        telemetry_screens, timers, usb,
    };

    fn layout(document: &Document, page: &Page, number: u8) -> Layout {
        let layout = (page.form)(document, number);
        let mut titles: Vec<_> = (layout.rows.iter().flatten())
            .map(|control| control.title)
            .collect();
        let count = titles.len();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), count, "two controls have one title");
        layout
    }

    /// Every choice that a form offers for an entry. Of lists that are longer than
    /// `most`, it takes some.
    fn changes(layout: &Layout, most: usize) -> Vec<(String, Change)> {
        let mut changes = Vec::new();
        for control in layout.rows.iter().flatten() {
            let title = control.title;
            match &control.kind {
                Kind::Text { text, parse, .. } => {
                    let change = parse(text).unwrap_or_else(|e| panic!("{title} {text}: {e}"));
                    changes.push((format!("{title}: {text}"), change));
                }
                Kind::Choose {
                    labels,
                    current,
                    pick,
                    check,
                } => {
                    assert!(current.is_some(), "{title} shows nothing");
                    // The items of long lists are alike.
                    let count = labels.len();
                    let some = (0..count).filter(|i| count <= most || *i < 3 || i % 19 == 0);
                    changes.extend(some.map(|i| (format!("{title}: {}", labels[i]), pick(i))));
                    if let Some(check) = check.as_ref().filter(|check| !check.disabled) {
                        changes.push((format!("{title}: {}", check.label), (check.toggle)(true)));
                    }
                }
                Kind::Check(check) => {
                    changes.push((format!("{title}: on"), (check.toggle)(true)));
                    changes.push((format!("{title}: off"), (check.toggle)(false)));
                }
                Kind::Colour { paint, .. } => {
                    changes.push((format!("{title}: orange"), paint(0xFF_80_00)));
                }
                Kind::Ticks { ticks, toggle } => {
                    for (index, tick) in ticks.iter().enumerate().filter(|(_, t)| !t.disabled) {
                        for on in [true, false] {
                            let name = format!("{title}: {} {on}", tick.label);
                            changes.push((name, toggle(index, on)));
                        }
                    }
                }
                Kind::Add { parse, .. } => {
                    changes.push((format!("{title}: New"), parse("New").unwrap()));
                }
            }
        }
        changes
    }

    /// Forms must only offer what the library takes, also after a choice that
    /// brings other controls.
    fn check_everything_offered(page: &Page) {
        check_offered_for(page, 1);
    }

    fn check_offered_for(page: &Page, number: u8) {
        check_offered_on(&TestCard::new(), page, number);
    }

    fn check_offered_on(card: &TestCard, page: &Page, number: u8) {
        // Between them, these offer everything.
        const BOARDS: [&str; 7] = [
            "t15",
            "tx16smk3\nkeyLockEnabled: 1",
            "nb4p",
            "pl18",
            "gx12",
            "mt12",
            "x9d+2019",
        ];
        for file in [
            "SOUNDS/en/hello.wav",
            "SCRIPTS/FUNCTIONS/lamp.lua",
            "SCRIPTS/RGBLED/lights.lua",
            "SCRIPTS/TELEMETRY/gps.lua",
            "IMAGES/jet.png",
            "IMAGES/jet.bmp",
        ] {
            let file = card.folder.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        for board in BOARDS {
            let radio = card.folder.join("RADIO/radio.yml");
            std::fs::write(radio, format!("board: {board}\n")).unwrap();
            let settings = Card::open(&card.folder).unwrap().radio_settings().unwrap();
            let radio = settings.radio().unwrap();
            if page.part == Part::Helicopter && !radio.has_helicopter {
                // Model setup leaves it out.
                continue;
            }
            let mut first = Document::new(card.model(), &settings);
            let opened = Card::open(&card.folder).unwrap();
            first.set_files(CardFiles::read(&opened, &settings));
            for (name, change) in changes(&layout(&first, page, number), 40) {
                let mut chosen = first.clone();
                (chosen.edit(change)).unwrap_or_else(|e| panic!("{name}: {e}"));
                for (then, change) in changes(&layout(&chosen, page, number), 12) {
                    let mut document = chosen.clone();
                    (document.edit(change)).unwrap_or_else(|e| panic!("{name}, {then}: {e}"));
                    layout(&document, page, number);
                    assert!(
                        (page.rows)(&document)
                            .iter()
                            .any(|row| row.number == number)
                    );
                }
            }
        }
    }

    // One test for each page, so that they run at the same time.

    #[test]
    fn everything_offered_for_curves_can_be_chosen() {
        check_everything_offered(&curves::PAGE);
    }

    #[test]
    fn everything_offered_for_flight_modes_can_be_chosen() {
        check_everything_offered(&flight_modes::PAGE);
    }

    #[test]
    fn everything_offered_for_global_variables_can_be_chosen() {
        check_everything_offered(&global_variables::PAGE);
    }

    #[test]
    fn everything_offered_for_logical_switches_can_be_chosen() {
        check_everything_offered(&logical_switches::PAGE);
    }

    #[test]
    fn everything_offered_for_timers_can_be_chosen() {
        check_everything_offered(&timers::PAGE);
    }

    #[test]
    fn everything_offered_for_settings_can_be_chosen() {
        for (page, number) in model_settings::PAGES {
            check_offered_for(page, number);
        }
        for number in checks::NUMBERS {
            check_offered_for(&checks::PAGE, number);
        }
    }

    #[test]
    fn everything_offered_for_buttons_can_be_chosen() {
        for number in buttons::NUMBERS {
            check_offered_for(&buttons::PAGE, number);
        }
    }

    #[test]
    fn everything_offered_for_the_internal_module_can_be_chosen() {
        check_offered_for(&modules::PAGE, words::INTERNAL);
        check_offered_for(&modules::TRAINER_PAGE, words::TRAINER);
    }

    #[test]
    fn everything_offered_for_the_external_module_can_be_chosen() {
        check_offered_for(&modules::PAGE, words::EXTERNAL);
    }

    #[test]
    fn everything_offered_for_a_multi_protocol_module_can_be_chosen() {
        let card = TestCard::new();
        card.write(&format!("{}{}", card.read(), modules::TEST_MODULES));
        check_offered_on(&card, &modules::PAGE, words::EXTERNAL);
        check_offered_on(&card, &modules::TRAINER_PAGE, words::TRAINER);
        // DSM has no positions for a lost signal, but this one has.
        card.write(&card.read().replace("subType: 6,0", "subType: 15,0"));
        check_offered_on(&card, &modules::PAGE, words::FIRST_POSITION);
    }

    #[test]
    fn everything_offered_for_the_last_settings_can_be_chosen() {
        let card = TestCard::new();
        card.write(&format!("{}{}", card.read(), usb::TEST_JOYSTICK));
        for number in usb::NUMBERS {
            check_offered_on(&card, &usb::PAGE, number);
        }
        check_everything_offered(&heli::PAGE);
        check_everything_offered(&features::PAGE);
    }

    #[test]
    fn everything_offered_for_telemetry_can_be_chosen() {
        let card = TestCard::new();
        card.write(&format!("{}{}", card.read(), telemetry::TEST_SENSORS));
        for number in telemetry::NUMBERS {
            check_offered_on(&card, &telemetry::PAGE, number);
        }
    }

    #[test]
    fn everything_offered_for_main_screens_can_be_chosen() {
        check_offered_for(&main_screens::SCREEN, 0);
    }

    #[test]
    fn everything_offered_for_widgets_can_be_chosen() {
        let card = TestCard::new();
        card.add_widgets();
        check_offered_on(&card, &main_screens::WIDGET, 0);
    }

    #[test]
    fn everything_offered_for_the_top_bar_can_be_chosen() {
        check_offered_for(&main_screens::WIDGET, 80);
    }

    #[test]
    fn everything_offered_for_telemetry_screens_can_be_chosen() {
        let card = TestCard::new();
        card.add_widgets();
        check_offered_on(&card, &telemetry_screens::PAGE, 1);
    }

    #[test]
    fn everything_offered_for_mixer_scripts_can_be_chosen() {
        let card = TestCard::new();
        card.add_scripts();
        check_offered_on(&card, &mixer_scripts::PAGE, 1);
        check_offered_on(&card, &mixer_scripts::PAGE, 2);
    }

    #[test]
    fn everything_offered_for_special_functions_can_be_chosen() {
        check_everything_offered(&special_functions::PAGE);
    }
}
