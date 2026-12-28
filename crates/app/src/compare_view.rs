// SPDX-License-Identifier: GPL-3.0-or-later

//! The Compare models screen: two models side by side, which can be from two
//! cards, and what differs between them.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Entity, IntoElement, ListAlignment, ListState, ParentElement,
    PathPromptOptions, Render, SharedString, Styled, Subscription, Task, Window, div, list,
    prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::Button,
    checkbox::Checkbox,
    h_flex,
    scroll::ScrollableElement,
    select::{Select, SelectEvent},
    tag::Tag,
    v_flex,
};
use tx_workshop_describe::{
    Both, ComparedItem, ComparedModel, ComparedPart, ItemId, ItemKind, ItemName, ModelComparison,
    Outcome, Place,
};
use tx_workshop_model::{Card, Error, Model, ModelEntry, RadioSettings, WidgetTypes};

use crate::document::Document;
use crate::form::{self, Choice, Choices, hint};
use crate::models::shown_name;
use crate::radio_document::RadioDocument;
use crate::workspace::sentence;

const LABEL_WIDTH: f32 = 220.;

/// A row of the comparison.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Part {
        title: String,
        count: usize,
    },
    /// Above things that belong together.
    Group(String),
    Item {
        label: String,
        cells: [String; 2],
        /// Which of the models doesn't have it.
        missing: [bool; 2],
        other_order: bool,
    },
    Setting {
        label: String,
        cells: [String; 2],
        differs: bool,
    },
    Note(String),
}

/// How the numbers of the things that belong together are in both models.
type Group = (Option<u32>, Option<u32>);

fn sides<T>(both: &Both<T>) -> [&T; 2] {
    [&both.first, &both.second]
}

fn ids(item: &ComparedItem) -> [Option<ItemId>; 2] {
    sides(&item.names).map(|name| name.as_ref().map(|name| name.id))
}

fn is_line(item: &ComparedItem) -> bool {
    let kinds = ids(item).into_iter().flatten();
    let mut kinds = kinds.map(|id| id.kind);
    kinds.any(|kind| matches!(kind, ItemKind::Mix | ItemKind::InputLine))
}

fn group(item: &ComparedItem) -> Option<Group> {
    let [first, second] = ids(item).map(|id| id.map(|id| id.number));
    let kind = ids(item).into_iter().flatten().next()?.kind;
    let is_grouped = matches!(
        kind,
        ItemKind::Mix | ItemKind::Input | ItemKind::InputLine | ItemKind::Failsafe
    );
    is_grouped.then_some(match kind {
        ItemKind::Failsafe => (None, None),
        _ => (first, second),
    })
}

fn belongs(a: Group, b: Group) -> bool {
    let same = |a: Option<u32>, b: Option<u32>| a.is_some() && a == b;
    a == b || same(a.0, b.0) || same(a.1, b.1)
}

fn full_name(name: &ItemName) -> String {
    match name.name.trim() {
        "" => name.label.clone(),
        own => format!("{} “{own}”", name.label),
    }
}

/// What to call the group of an item, such as a mix's channel.
fn group_title(item: &ComparedItem) -> String {
    let names = sides(&item.names).into_iter().flatten();
    let names: Vec<_> = names.collect();
    match names.as_slice() {
        [one, ..] if one.id.kind == ItemKind::Failsafe => "Failsafe".into(),
        [one, other] if one.label != other.label => format!("{} and {}", one.label, other.label),
        [one, ..] => one.label.clone(),
        [] => String::new(),
    }
}

/// What to show, with everything or only what differs.
fn lines(comparison: &ModelComparison, all: bool) -> Vec<Line> {
    let mut lines = Vec::new();
    for part in &comparison.parts {
        let before = lines.len();
        let title = part.part.to_string();
        lines.push(Line::Part {
            title: format!("{}{}", title[..1].to_uppercase(), &title[1..]),
            count: part.count(),
        });
        part_lines(part, all, &mut lines);
        if lines.len() == before + 1 {
            lines.pop();
        }
    }
    lines
}

fn part_lines(part: &ComparedPart, all: bool, lines: &mut Vec<Line>) {
    let which = ["first", "second"];
    let problems = sides(&part.problems).into_iter().zip(which);
    let problems = problems.filter_map(|(problem, which)| Some(((*problem)?, which)));
    lines.extend(problems.map(|(problem, which)| {
        Line::Note(format!(
            "This wasn't compared, because the app can't read it in the {which} model: {problem}."
        ))
    }));

    let shown = part.items.iter().filter(|item| all || item.differs());
    let shown: Vec<_> = shown.collect();
    // The parts of a group can be apart if only one of the models has some.
    let mut groups: Vec<(Option<Group>, Vec<&ComparedItem>)> = Vec::new();
    for item in shown {
        let own = group(item);
        let old = own.and_then(|own| {
            groups
                .iter_mut()
                .find(|(other, _)| other.is_some_and(|other| belongs(own, other)))
        });
        match old {
            Some((_, items)) => items.push(item),
            None => groups.push((own, vec![item])),
        }
    }
    for (group, items) in groups {
        let has_heading = ids(items[0])
            .iter()
            .flatten()
            .any(|id| id.kind == ItemKind::Input);
        if group.is_some() && !has_heading {
            lines.push(Line::Group(group_title(items[0])));
        }
        for item in items {
            item_lines(item, all, lines);
        }
    }
    if !part.others.is_empty() {
        lines.push(Line::Note(format!(
            "The files also differ in settings that the app doesn't show: {}.",
            crate::parts::joined(&part.others)
        )));
    }
}

fn item_lines(item: &ComparedItem, all: bool, lines: &mut Vec<Line>) {
    let names = sides(&item.names);
    let name = |name: &ItemName| match name.id.kind {
        // Its label is the group's.
        ItemKind::Mix | ItemKind::InputLine => {
            let number = name.id.line + 1;
            match name.name.trim() {
                "" => format!("Line {number}"),
                own => format!("Line {number} “{own}”"),
            }
        }
        _ => full_name(name),
    };
    let absent = match item.outcome {
        Outcome::NotOnRadio => "Not on this radio",
        _ => "Not in this model",
    };
    let first = names.into_iter().flatten().next();
    let label = match first {
        Some(own) if is_line(item) => format!("Line {}", own.id.line + 1),
        Some(own) => own.label.clone(),
        None => return,
    };
    lines.push(Line::Item {
        label,
        cells: names.map(|own| own.as_ref().map_or_else(|| absent.into(), name)),
        missing: names.map(Option::is_none),
        other_order: item.place == Place::OtherOrder,
    });
    let has_both = names.iter().all(|name| name.is_some());
    for setting in &item.settings {
        let values = sides(&setting.values);
        // What only one model has differs in everything. What a person chose in it
        // says enough.
        let mut own = values.iter().filter_map(|value| value.as_ref());
        let is_shown = match has_both {
            true => setting.differs,
            false => own.any(|value| !value.is_default),
        };
        if !all && !is_shown {
            continue;
        }
        let mut cells = values.map(|value| {
            let text = value.as_ref().map_or("", |value| value.text.as_str());
            match (value, text.is_empty()) {
                (Some(_), true) => "---".to_owned(),
                _ => text.to_owned(),
            }
        });
        if has_both && setting.differs && cells[0] == cells[1] {
            cells[1].push_str(" (another one)");
        }
        lines.push(Line::Setting {
            label: setting.label.clone(),
            cells,
            differs: has_both && setting.differs,
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Pick {
    /// The open model, with the changes that aren't saved.
    Open,
    /// This file on the card.
    File(String),
}

/// What was chosen on both sides, to go on with when another model is opened.
pub struct Chosen([(OtherCard, Option<Pick>); 2]);

/// Another card than the open one, with its models.
type OtherCard = Option<(Card, Vec<ModelEntry>)>;

/// One of the two models to choose.
struct Side {
    other: OtherCard,
    pick: Option<Pick>,
    list: Choices<Pick>,
    _chosen: Subscription,
}

/// A model with all that is needed to describe it.
struct Loaded {
    model: Model,
    settings: RadioSettings,
    widgets: Arc<WidgetTypes>,
}

/// Where to get a model.
enum Source {
    Ready(Box<Loaded>),
    /// From the open card, whose settings are known.
    Own(Card, String, Box<RadioSettings>, Arc<WidgetTypes>),
    Other(Card, String),
}

impl Source {
    fn load(self) -> Result<Loaded, Error> {
        match self {
            Source::Ready(loaded) => Ok(*loaded),
            Source::Own(card, file, settings, widgets) => Ok(Loaded {
                model: card.model_path(&file).and_then(Model::open)?,
                settings: *settings,
                widgets,
            }),
            Source::Other(card, file) => {
                let settings = card.radio_file()?.settings();
                Ok(Loaded {
                    model: card.model_path(&file).and_then(Model::open)?,
                    widgets: Arc::new(card.widget_types(settings.hardware().radio)),
                    settings,
                })
            }
        }
    }
}

fn compare(sources: [Source; 2]) -> Result<ModelComparison, SharedString> {
    let load = |source: Source, which| {
        let loaded = source.load();
        loaded.map_err(|error| {
            let text = format!("The {which} model can't be read. {}", sentence(&error));
            SharedString::from(text)
        })
    };
    let [first, second] = sources;
    let (first, second) = (load(first, "first")?, load(second, "second")?);
    fn borrowed(own: &Loaded) -> ComparedModel<'_> {
        ComparedModel {
            model: &own.model,
            names: own.settings.names(),
            hardware: own.settings.hardware(),
            widgets: Some(&own.widgets),
        }
    }
    Ok(ModelComparison::new(borrowed(&first), borrowed(&second)))
}

pub struct CompareView {
    card: Card,
    radio: Entity<RadioDocument>,
    /// The open model, if it could be read.
    document: Option<Entity<Document>>,
    models: Vec<ModelEntry>,
    sides: [Side; 2],
    all: bool,
    result: Option<Result<ModelComparison, SharedString>>,
    lines: Vec<Line>,
    rows: ListState,
    /// Whether the models may have changed since they were compared. They are
    /// compared again once the screen is in view.
    is_old: bool,
    /// Why another card wasn't opened.
    error: Option<SharedString>,
    work: Option<Task<()>>,
    _observers: Vec<Subscription>,
}

const SELECTORS: [&str; 2] = ["compare-first", "compare-second"];
const NAMES: [&str; 2] = ["First model", "Second model"];

impl CompareView {
    pub fn new(
        card: Card,
        radio: Entity<RadioDocument>,
        document: Option<Entity<Document>>,
        models: Vec<ModelEntry>,
        before: Option<Chosen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CompareView {
        let changed = |this: &mut Self, cx: &mut Context<Self>| {
            this.is_old = true;
            cx.notify();
        };
        let mut observers = vec![cx.observe(&radio, move |this, _, cx| changed(this, cx))];
        if let Some(document) = &document {
            observers.push(cx.observe(document, move |this, _, cx| changed(this, cx)));
        }
        let first = document.is_some().then_some(Pick::Open);
        let chosen = before.map_or([(None, first), (None, None)], |before| before.0);
        let mut place = 0;
        let sides = chosen.map(|(other, pick)| {
            let choices = match &other {
                Some((_, models)) => file_choices(models, None),
                None => own_choices(document.as_ref(), &models, cx),
            };
            let pick = pick.filter(|pick| choices.iter().any(|choice| choice.value == *pick));
            place += 1;
            Side::new(place - 1, other, choices, pick, window, cx)
        });
        CompareView {
            card,
            radio,
            document,
            models,
            sides,
            all: false,
            result: None,
            lines: Vec::new(),
            rows: ListState::new(0, ListAlignment::Top, px(400.)),
            is_old: true,
            error: None,
            work: None,
            _observers: observers,
        }
    }

    pub fn chosen(&self) -> Chosen {
        let [first, second] = &self.sides;
        Chosen([first, second].map(|side| (side.other.clone(), side.pick.clone())))
    }

    /// The card was read again.
    pub fn set_models(
        &mut self,
        models: Vec<ModelEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_other = self.models != models;
        self.models = models;
        self.is_old = true;
        if is_other {
            for place in 0..2 {
                if self.sides[place].other.is_none() {
                    self.fill(place, None, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Makes the list of a side again, and keeps what is chosen if it is still
    /// there.
    fn fill(
        &mut self,
        place: usize,
        other: OtherCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choices = match &other {
            Some((_, models)) => file_choices(models, None),
            None => own_choices(self.document.as_ref(), &self.models, cx),
        };
        let same_card = other.is_none() == self.sides[place].other.is_none();
        let pick = (self.sides[place].pick.clone())
            .filter(|pick| same_card && choices.iter().any(|choice| choice.value == *pick));
        self.sides[place] = Side::new(place, other, choices, pick, window, cx);
        self.is_old = true;
        cx.notify();
    }

    fn source(&self, side: &Side, cx: &Context<Self>) -> Option<Source> {
        let radio = self.radio.read(cx);
        let widgets = radio.files().widgets.clone();
        let settings = radio.settings().clone();
        Some(match (side.pick.clone()?, &side.other) {
            (Pick::File(file), Some((card, _))) => Source::Other(card.clone(), file),
            (Pick::File(file), None) => {
                Source::Own(self.card.clone(), file, Box::new(settings), widgets)
            }
            (Pick::Open, _) => Source::Ready(Box::new(Loaded {
                model: self.document.as_ref()?.read(cx).model().clone(),
                settings,
                widgets,
            })),
        })
    }

    /// Compares the models, away from the screen.
    fn compare(&mut self, cx: &mut Context<Self>) {
        self.is_old = false;
        let sources = [&self.sides[0], &self.sides[1]].map(|side| self.source(side, cx));
        let [Some(first), Some(second)] = sources else {
            self.work = None;
            self.result = None;
            self.show_lines();
            return;
        };
        let work = cx.background_spawn(async move { compare([first, second]) });
        // A newer comparison replaces this one.
        self.work = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.result.as_ref() != Some(&result) {
                    this.result = Some(result);
                    this.show_lines();
                }
                this.work = None;
                cx.notify();
            });
        }));
    }

    fn show_lines(&mut self) {
        let lines = match &self.result {
            Some(Ok(comparison)) => lines(comparison, self.all),
            _ => Vec::new(),
        };
        if self.lines != lines {
            self.lines = lines;
            self.rows.reset(self.lines.len());
        }
    }

    fn swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picks = [1, 0].map(|place: usize| self.sides[place].pick.clone());
        let others = [1, 0].map(|place: usize| self.sides[place].other.take());
        for (place, (pick, other)) in picks.into_iter().zip(others).enumerate() {
            let choices = match &other {
                Some((_, models)) => file_choices(models, None),
                None => own_choices(self.document.as_ref(), &self.models, cx),
            };
            self.sides[place] = Side::new(place, other, choices, pick, window, cx);
        }
        self.is_old = true;
        cx.notify();
    }

    fn choose_card(&mut self, place: usize, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let folder = match chosen.await {
                Ok(Ok(Some(mut folders))) => folders.pop(),
                Ok(Err(error)) => {
                    let text = format!("Couldn't show the folder picker: {error}");
                    return this.update(cx, |this, cx| {
                        this.error = Some(text.into());
                        cx.notify();
                    });
                }
                _ => None,
            };
            let Some(folder) = folder else { return Ok(()) };
            this.update_in(cx, |this, window, cx| {
                this.open_card(place, folder, window, cx);
            })
        })
        .detach_and_log_err(cx);
    }

    /// Chooses from the models of another card.
    pub fn open_card(
        &mut self,
        place: usize,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        let read = cx.background_spawn(async move {
            let card = Card::open(folder)?;
            let models = card.models()?;
            Ok::<_, Error>((card, models))
        });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            this.update_in(cx, |this, window, cx| match read {
                Ok(other) => this.fill(place, Some(other), window, cx),
                Err(error) => {
                    let text = format!("The other card can't be read. {}", sentence(&error));
                    this.error = Some(text.into());
                    cx.notify();
                }
            })
        })
        .detach_and_log_err(cx);
    }

    fn side(&self, place: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let side = &self.sides[place];
        let selector = SELECTORS[place];
        let card = match &side.other {
            Some((card, _)) => card.folder().display().to_string(),
            None if self.radio.read(cx).files().is_etx() => "In this file".into(),
            None => "On this card".into(),
        };
        let has_other = side.other.is_some();
        let own = match self.radio.read(cx).files().is_etx() {
            true => "This file",
            false => "This card",
        };
        let button = Button::new((selector, 1_usize))
            .small()
            .outline()
            .debug_selector(move || format!("{selector}-card"))
            .label(if has_other { own } else { "Another card…" })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.error = None;
                match has_other {
                    true => this.fill(place, None, window, cx),
                    false => this.choose_card(place, window, cx),
                }
            }));
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(300.))
                            .debug_selector(move || selector.into())
                            .child(
                                Select::new(&side.list)
                                    .small()
                                    .w_full()
                                    .placeholder("Choose a model")
                                    .accessibility_label(NAMES[place]),
                            ),
                    )
                    .child(button),
            )
            .child(hint(card, cx).truncate())
    }

    /// What to say above the rows.
    fn outcome(&self) -> SharedString {
        match &self.result {
            Some(Err(error)) => error.clone(),
            Some(Ok(comparison)) => {
                let is_partial = (comparison.parts.iter())
                    .any(|part| part.problems != Both::default() || !part.others.is_empty());
                match comparison.count() {
                    0 if is_partial => "No differences in what the app can compare.".into(),
                    0 => "These models are the same.".into(),
                    1 => "1 difference".into(),
                    count => format!("{count} differences").into(),
                }
            }
            None if self.work.is_some() => "Comparing…".into(),
            None => "Choose two models to see what differs. They can be on two cards, also of \
                     different radios."
                .into(),
        }
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(line) = self.lines.get(index) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let columns = |label: gpui::Div, cells: [gpui::Div; 2]| {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .px_3()
                .py_1()
                .child(label.w(px(LABEL_WIDTH)).flex_none())
                .children(cells.map(|cell| cell.flex_1().min_w_0()))
        };
        match line {
            Line::Part { title, count } => h_flex()
                .w_full()
                .gap_3()
                .px_3()
                .pt_4()
                .pb_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title.clone()),
                )
                .child(div().text_color(muted).child(match count {
                    0 => "The same".into(),
                    1 => "1 difference".into(),
                    count => format!("{count} differences"),
                }))
                .into_any_element(),
            Line::Group(title) => div()
                .w_full()
                .px_3()
                .pt_3()
                .pb_1()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title.clone())
                .into_any_element(),
            Line::Item {
                label,
                cells,
                missing,
                other_order,
            } => {
                let order = other_order.then(|| Tag::secondary().small().child("In another order"));
                let label = h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(label.clone())
                    .children(order);
                let cell = |place: usize| {
                    let cell = div().child(cells[place].clone());
                    cell.when(missing[place], |cell| cell.text_color(muted))
                };
                columns(label, [cell(0), cell(1)])
                    .bg(theme.muted)
                    .border_t_1()
                    .border_color(theme.border)
                    .into_any_element()
            }
            Line::Setting {
                label,
                cells,
                differs,
            } => {
                let label = div().pl_3().text_color(muted).child(label.clone());
                let cell = |place: usize| {
                    let cell = div().child(cells[place].clone());
                    // Also told apart without colours, as the others are thin.
                    cell.when(*differs, |cell| cell.font_weight(gpui::FontWeight::MEDIUM))
                        .when(!*differs, |cell| cell.text_color(muted))
                };
                columns(label, [cell(0), cell(1)])
                    .text_sm()
                    .into_any_element()
            }
            Line::Note(text) => div()
                .w_full()
                .px_3()
                .py_2()
                .child(hint(text.clone(), cx))
                .into_any_element(),
        }
    }
}

impl Side {
    fn new(
        place: usize,
        other: OtherCard,
        choices: Vec<Choice<Pick>>,
        pick: Option<Pick>,
        window: &mut Window,
        cx: &mut Context<CompareView>,
    ) -> Side {
        let list = form::select(choices, pick.clone(), true, window, cx);
        let chosen = cx.subscribe(&list, move |this: &mut CompareView, _, event, cx| {
            if let SelectEvent::Confirm(Some(pick)) = event {
                this.sides[place].pick = Some(pick.clone());
                this.is_old = true;
                cx.notify();
            }
        });
        Side {
            other,
            pick,
            list,
            _chosen: chosen,
        }
    }
}

/// `open` is the file that is open here.
fn file_choices(models: &[ModelEntry], open: Option<&str>) -> Vec<Choice<Pick>> {
    let name_of = |entry: &ModelEntry| shown_name(entry).to_owned();
    let choices = models.iter().map(|entry| {
        let mut name = name_of(entry);
        if models.iter().filter(|other| name_of(other) == name).count() > 1 {
            name = format!("{name} ({})", entry.file);
        }
        if open == Some(entry.file.as_str()) {
            name.push_str(" (as saved)");
        }
        Choice::new(name, Pick::File(entry.file.clone()))
    });
    choices.collect()
}

fn own_choices(
    document: Option<&Entity<Document>>,
    models: &[ModelEntry],
    cx: &Context<CompareView>,
) -> Vec<Choice<Pick>> {
    let Some(document) = document else {
        return file_choices(models, None);
    };
    let model = document.read(cx).model();
    let file = model.path().file_name().map(|file| file.to_string_lossy());
    let name = match model.name() {
        name if name.is_empty() => "No name".into(),
        name => name,
    };
    let mut choices = vec![Choice::new(format!("{name} (open here)"), Pick::Open)];
    choices.extend(file_choices(models, file.as_deref()));
    choices
}

impl Render for CompareView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_old {
            self.compare(cx);
        }
        let border = cx.theme().border;
        let danger = cx.theme().danger;
        let failed = matches!(self.result, Some(Err(_)));
        let can_swap = self.sides.iter().any(|side| side.pick.is_some());
        let head = h_flex()
            .items_start()
            .gap_4()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(border)
            .child(
                v_flex()
                    .w(px(LABEL_WIDTH))
                    .flex_none()
                    .gap_2()
                    .child(
                        div().debug_selector(|| "compare-all".into()).child(
                            Checkbox::new("compare-all")
                                .small()
                                .label("Also show what is the same")
                                .checked(self.all)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.all = *on;
                                    this.show_lines();
                                    cx.notify();
                                })),
                        ),
                    )
                    .child(
                        h_flex().child(
                            Button::new("compare-swap")
                                .small()
                                .outline()
                                .debug_selector(|| "compare-swap".into())
                                .label("Swap")
                                .accessibility_label("Swap the two models")
                                .disabled(!can_swap)
                                .on_click(cx.listener(|this, _, window, cx| this.swap(window, cx))),
                        ),
                    ),
            )
            .child(self.side(0, cx))
            .child(self.side(1, cx));
        let this = cx.entity();
        v_flex()
            .size_full()
            .child(head)
            .children(self.error.clone().map(|error| {
                div()
                    .px_3()
                    .pt_2()
                    .text_sm()
                    .text_color(danger)
                    .child(error)
            }))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .when(failed, |text| text.text_color(danger))
                    .child(self.outcome()),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        list(self.rows.clone(), move |index, _, cx| {
                            this.update(cx, |this, cx| this.row(index, cx))
                        })
                        .size_full(),
                    )
                    .vertical_scrollbar(&self.rows),
            )
    }
}

#[cfg(test)]
impl CompareView {
    /// The rows as text, one on each line.
    pub fn text(&self) -> String {
        let lines = self.lines.iter().map(|line| match line {
            Line::Part { title, count } => format!("# {title}: {count}"),
            Line::Group(title) => format!("## {title}"),
            Line::Item { label, cells, .. } => {
                format!("{label} | {} | {}", cells[0], cells[1])
            }
            Line::Setting { label, cells, .. } => {
                format!("  {label} | {} | {}", cells[0], cells[1])
            }
            Line::Note(text) => format!("({text})"),
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    pub fn outcome_text(&self) -> SharedString {
        self.outcome()
    }

    /// Chooses a file on the card of this side.
    pub fn choose(&mut self, place: usize, file: &str, cx: &mut Context<Self>) {
        self.sides[place].pick = Some(Pick::File(file.to_owned()));
        self.is_old = true;
        cx.notify();
    }
}
