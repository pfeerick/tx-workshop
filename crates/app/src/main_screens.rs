// SPDX-License-Identifier: GPL-3.0-or-later

//! The Main screens page of the colour radios: a picture of each screen with
//! its places, and what is in them.

use std::sync::{Arc, LazyLock};

use gpui::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Pixels,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::*, px, rgb,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Selectable, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    h_flex, v_flex,
};
use tx_workshop_model::{
    Area, Colour, Error, MAIN_SCREENS, MAX_WIDGET_TEXT_BYTES, MainScreen, Model, Part, RadioType,
    ScreenBar, ScreenEdit, ScreenLayout, ScreenPlan, TopBarEdit, TopBarPlace, Widget, WidgetEdit,
    WidgetSetting, WidgetSettingKind, WidgetValue,
};

use crate::describe::Described;
use crate::document::Document;
use crate::entry_form::{Action, Control, EntryForm, Layout, Tick};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice, hint};
use crate::parts;

/// The settings of a whole screen. Its forms count screens from 0.
pub static SCREEN: Page = Page {
    part: Part::MainScreens,
    id: "main-screen",
    columns: &[],
    heading: |_| String::new(),
    rows: |document| {
        let screens = 0..document.described().main_screens.len() as u8;
        screens.map(row).collect()
    },
    form: screen_form,
    add: None,
};

/// What is in one place. See [`Place::number`].
pub static WIDGET: Page = Page {
    part: Part::MainScreens,
    id: "widget",
    columns: &[],
    heading: |_| String::new(),
    rows: |document| {
        let model = document.described();
        let screens = model.main_screens.iter().enumerate();
        let on_screens = screens.flat_map(|(screen, own)| {
            (0..own.widgets.len()).map(move |place| Place::Screen(screen, place))
        });
        let on_top = (0..model.top_bar.len()).map(Place::TopBar);
        let places = on_screens.chain(on_top);
        places.map(|place| row(place.number())).collect()
    },
    form: widget_form,
    add: None,
};

fn row(number: u8) -> Row {
    Row::setting(number, String::new(), String::new())
}

/// The largest layout has 8 places.
const MOST_PLACES: usize = 8;
const FIRST_ON_TOP: usize = MAIN_SCREENS * MOST_PLACES;

/// Where a widget can be, counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// On the screen with this index.
    Screen(usize, usize),
    TopBar(usize),
}

impl Place {
    /// One number for the form.
    fn number(self) -> u8 {
        let number = match self {
            Place::Screen(screen, place) => screen * MOST_PLACES + place,
            Place::TopBar(place) => FIRST_ON_TOP + place,
        };
        u8::try_from(number).unwrap_or(u8::MAX)
    }

    fn from_number(number: u8) -> Place {
        let number = usize::from(number);
        match number.checked_sub(FIRST_ON_TOP) {
            Some(place) => Place::TopBar(place),
            None => Place::Screen(number / MOST_PLACES, number % MOST_PLACES),
        }
    }

    /// What is there. `None` if there is no such place.
    fn widget(self, model: &Described) -> Option<Option<&Widget>> {
        match self {
            Place::Screen(screen, place) => {
                let screen = model.main_screens.get(screen)?;
                screen.widgets.get(place).map(Option::as_ref)
            }
            Place::TopBar(place) => Some(model.top_bar.get(place)?.widget.as_ref()),
        }
    }

    fn title(self) -> String {
        match self {
            Place::Screen(_, place) => format!("Place {}", place + 1),
            Place::TopBar(place) => format!("Top bar, place {}", place + 1),
        }
    }
}

fn layout_name(layout: Option<ScreenLayout>) -> &'static str {
    layout.map_or("Unknown", ScreenLayout::label)
}

fn value_text(value: &WidgetValue, model: &Described) -> String {
    match value {
        WidgetValue::Number(number) => number.to_string(),
        WidgetValue::Count(number) => number.to_string(),
        WidgetValue::OnOff(on) => if *on { "on" } else { "off" }.into(),
        WidgetValue::Text(text) => format!("“{text}”"),
        WidgetValue::Source(source) => model.names.label(source),
        WidgetValue::Colour(colour) => colour.label(),
        WidgetValue::Unknown => "?".into(),
    }
}

fn widget_text(widget: Option<&Widget>, model: &Described) -> String {
    let Some(widget) = widget else {
        return "---".into();
    };
    let values = widget.values.iter().flatten();
    let values: Vec<_> = values.map(|value| value_text(value, model)).collect();
    match values.is_empty() {
        true => widget.name.clone(),
        false => format!("{} ({})", widget.name, values.join(", ")),
    }
}

/// Everything on the page in words, to compare two versions of a model.
pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let screens = (1..).zip(&model.main_screens).map(|(number, screen)| {
        let mut texts = vec![layout_name(screen.layout).to_owned()];
        let bars = ScreenBar::ALL.into_iter();
        texts.extend(
            bars.filter(|bar| is_on(screen, *bar))
                .map(|bar| bar_name(bar).into()),
        );
        let panels = screen.options.panels.iter().filter(|panel| panel.is_on);
        texts.extend(panels.map(|panel| format!("Background {}", panel.colour.label())));
        let widgets = screen.widgets.iter();
        texts.extend(widgets.map(|widget| widget_text(widget.as_ref(), model)));
        if screen.hidden_widgets > 0 {
            texts.push(format!("{} hidden", screen.hidden_widgets));
        }
        (number, format!("Screen {number}"), texts.join(", "))
    });
    let top = model.top_bar.iter().map(|place| {
        let text = widget_text(place.widget.as_ref(), model);
        match place.size {
            1 => text,
            size => format!("{text} over {size} places"),
        }
    });
    let top: Vec<_> = top.collect();
    let top = (!top.is_empty()).then(|| (u8::MAX, "Top bar".into(), top.join(", ")));
    screens.chain(top).collect()
}

fn bar_name(bar: ScreenBar) -> &'static str {
    match bar {
        ScreenBar::TopBar => "Top bar",
        ScreenBar::FlightMode => "Flight mode",
        ScreenBar::Sliders => "Sliders",
        ScreenBar::Trims => "Trims",
        ScreenBar::Mirrored => "Mirror",
    }
}

fn is_on(screen: &MainScreen, bar: ScreenBar) -> bool {
    let options = &screen.options;
    match bar {
        ScreenBar::TopBar => options.top_bar,
        ScreenBar::FlightMode => options.flight_mode,
        ScreenBar::Sliders => options.sliders,
        ScreenBar::Trims => options.trims,
        ScreenBar::Mirrored => options.is_mirrored,
    }
}

const NOT_SHOWN: &str = "The radio doesn't show this screen, because it stops at the first one \
                         with a layout that it doesn't know.";

fn screen_form(document: &Document, number: u8) -> Layout {
    let index = usize::from(number);
    let Some(screen) = document.described().main_screens.get(index) else {
        return Layout::default();
    };
    let types = document.files().widgets.clone();
    let set = move |edit: ScreenEdit| {
        let types = types.clone();
        move |model: &mut Model| model.edit_main_screen(index, &edit, &types)
    };
    let mut notes = Vec::new();
    if !screen.is_shown {
        notes.push(NOT_SHOWN.into());
    }

    let layouts = ScreenLayout::ALL.iter().copied();
    let layouts = layouts.map(|layout| Choice::new(layout.label(), Some(layout)));
    let layouts = form::with_current(layouts.collect(), screen.layout, || {
        layout_name(None).into()
    });
    let layout = Control::choose("Layout", layouts, &screen.layout, {
        let set = set.clone();
        move |layout: Option<ScreenLayout>| {
            let edit = layout.map(|layout| set(ScreenEdit::Layout(layout)));
            move |model: &mut Model| edit.map_or(Ok(()), |edit| edit(model))
        }
    });
    let mut rows = vec![vec![layout.medium()]];
    if let Some(layout) = screen.layout {
        let ticks = ScreenBar::ALL.into_iter().map(|bar| {
            let on = is_on(screen, bar);
            let fits = match bar {
                ScreenBar::Mirrored => layout.can_be_mirrored(),
                _ => layout.has_bars(),
            };
            Tick {
                label: bar_name(bar).into(),
                on,
                disabled: !fits && !on,
            }
        });
        let set_bar = set.clone();
        rows[0].push(Control::ticks("Show", ticks.collect(), move |label, on| {
            let bar = ScreenBar::ALL
                .into_iter()
                .find(|bar| bar_name(*bar) == label);
            let edit = bar.map(|bar| set_bar(ScreenEdit::Show(bar, on)));
            move |model: &mut Model| edit.map_or(Ok(()), |edit| edit(model))
        }));
    }

    const PANELS: [[&str; 3]; 2] = [
        ["Background", "Background colour", "Own background colour"],
        ["Right background", "Right colour", "Own right colour"],
    ];
    for (panel, (own, [title, colour, mixed])) in
        screen.options.panels.iter().zip(PANELS).enumerate()
    {
        let turn = set.clone();
        let mut controls = vec![Control::check(title, "On", own.is_on, move |on| {
            turn(ScreenEdit::PanelOn(panel, on))
        })];
        if own.is_on {
            let set = set.clone();
            controls.extend(colour_controls(
                document,
                [colour, mixed],
                own.colour,
                move |colour| set(ScreenEdit::PanelColour(panel, colour)),
            ));
        }
        rows.push(controls);
    }

    let mut buttons = Vec::new();
    if screen.hidden_widgets > 0 {
        notes.push(format!(
            "{} no longer fit in this layout, so the radio doesn't show them. They come back with \
             a larger layout.",
            match screen.hidden_widgets {
                1 => "1 widget does".to_owned(),
                count => format!("{count} widgets"),
            }
        ));
        buttons.push(
            Action::new(
                "Remove hidden widgets",
                "Removes the widgets that don't fit in this layout.",
                false,
                move || set(ScreenEdit::RemoveHidden),
            )
            .deleting(),
        );
    }
    Layout {
        rows,
        notes,
        buttons,
        ..Layout::default()
    }
}

/// The controls of a widget's settings go by these, because scripts name theirs
/// as they like. The second is for a colour that isn't in the list.
static SETTINGS: LazyLock<Vec<[&'static str; 2]>> = LazyLock::new(|| {
    let title = |text: String| -> &'static str { text.leak() };
    (1..=50)
        .map(|number| {
            [
                title(format!("Setting {number}")),
                title(format!("Colour {number}")),
            ]
        })
        .collect()
});

/// A list of colours, and a field for one that isn't in it.
fn colour_controls<C>(
    document: &Document,
    [title, mixed]: [&'static str; 2],
    colour: Colour,
    set: impl Fn(Colour) -> C + Clone + 'static,
) -> Vec<Control>
where
    C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
{
    let looks = colour.in_theme(&document.files().theme);
    let choices = Colour::theme_choices().chain(Colour::fixed_choices());
    let mut choices: Vec<_> = choices
        .map(|colour| Choice::new(colour.label(), colour))
        .collect();
    // This stands for all of them.
    let own = match colour {
        Colour::Mixed(_) => colour,
        Colour::Own(_) => Colour::Mixed(looks),
    };
    choices.push(Choice::new("Own colour", own));
    let choices = form::with_current(choices, colour, || colour.label());
    let list = Control::choose(title, choices, &colour, set.clone());
    let mut controls = vec![list.with_swatch(looks)];
    if let Colour::Mixed(_) = colour {
        let field = Control::text(mixed, colour.label(), "", move |text| {
            let digits = text.trim().trim_start_matches('#');
            let is_good = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
            let number = is_good
                .then(|| u32::from_str_radix(digits, 16).ok())
                .flatten();
            let number = number.ok_or("Type a colour as 6 digits, such as #FF8000")?;
            Ok(set(Colour::Mixed(number)))
        });
        controls.push(field.called("Red, green and blue".into()));
    }
    controls
}

fn setting_controls<C>(
    document: &Document,
    index: usize,
    setting: &WidgetSetting,
    value: WidgetValue,
    notes: &mut Vec<String>,
    set: impl Fn(WidgetValue) -> C + Clone + 'static,
) -> Vec<Control>
where
    C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
{
    let Some([title, mixed]) = SETTINGS.get(index).copied() else {
        return Vec::new();
    };
    let limits =
        |lowest: String, highest: String| format!("{}: from {lowest} to {highest}.", setting.name);
    let mut controls = match (&setting.kind, value) {
        (WidgetSettingKind::Number { lowest, highest }, WidgetValue::Number(number)) => {
            notes.push(limits(lowest.to_string(), highest.to_string()));
            let range = *lowest..=*highest;
            vec![Control::text(title, number.to_string(), "", move |text| {
                Ok(set(WidgetValue::Number(form::whole_number(text, &range)?)))
            })]
        }
        (WidgetSettingKind::Slider { lowest, highest }, WidgetValue::Count(number)) => {
            notes.push(limits(lowest.to_string(), highest.to_string()));
            let range = *lowest..=*highest;
            vec![Control::text(title, number.to_string(), "", move |text| {
                let number = text.trim().parse().ok();
                let number = number.filter(|number| range.contains(number));
                let number = number.ok_or_else(|| {
                    format!(
                        "Type a whole number from {} to {}",
                        range.start(),
                        range.end()
                    )
                })?;
                Ok(set(WidgetValue::Count(number)))
            })]
        }
        (WidgetSettingKind::OnOff, WidgetValue::OnOff(on)) => {
            vec![Control::check(title, "On", on, move |on| {
                set(WidgetValue::OnOff(on))
            })]
        }
        (WidgetSettingKind::Text, WidgetValue::Text(text)) => {
            let set = move |text| set(WidgetValue::Text(text));
            vec![Control::name(title, &text, MAX_WIDGET_TEXT_BYTES, set).medium()]
        }
        (WidgetSettingKind::File { folder }, WidgetValue::Text(file)) => {
            let names = document.files().names_in(folder).into_iter();
            let names = names.filter(|name| form::name(name, MAX_WIDGET_TEXT_BYTES).is_ok());
            let mut choices = vec![Choice::new("---", String::new())];
            choices.extend(names.map(|name| Choice::new(name.clone(), name)));
            let choices = form::with_current(choices, file.clone(), || file.clone());
            vec![Control::choose(title, choices, &file, move |file| {
                set(WidgetValue::Text(file))
            })]
        }
        (WidgetSettingKind::Source, WidgetValue::Source(source)) => {
            vec![Control::plain_source(
                title,
                document,
                &source,
                move |source| set(WidgetValue::Source(source)),
            )]
        }
        (WidgetSettingKind::Colour, WidgetValue::Colour(colour)) => {
            colour_controls(document, [title, mixed], colour, move |colour| {
                set(WidgetValue::Colour(colour))
            })
        }
        (WidgetSettingKind::Switch, _) => {
            notes.push(format!(
                "{} is a switch. The app can't change it, so choose it on the simulated radio.",
                setting.name
            ));
            Vec::new()
        }
        (kind, WidgetValue::Count(number)) => {
            let choices = kind.choices().into_iter();
            let choices = choices.map(|(number, name)| Choice::new(name, number));
            let choices =
                form::with_current(choices.collect(), number, || format!("Unknown ({number})"));
            // Choosing what it is now changes nothing, even if it isn't valid.
            vec![Control::choose(title, choices, &number, move |number| {
                set(WidgetValue::Count(number))
            })]
        }
        _ => {
            notes.push(format!("The app can't read {}.", setting.name));
            Vec::new()
        }
    };
    if !controls.is_empty() {
        let first = controls.remove(0).called(setting.name.clone());
        controls.insert(0, first);
    }
    controls
}

/// The largest size that a place in the top bar can have.
fn most_places(top_bar: &[TopBarPlace], place: usize, radio: &RadioType) -> u8 {
    let taken = top_bar.iter().enumerate();
    let taken = taken.filter(|(index, own)| *index != place && own.widget.is_some());
    let taken = taken.map(|(_, own)| own.size).fold(0, u8::saturating_add);
    let own = top_bar.get(place).map_or(1, |own| own.size);
    radio.top_bar_places().saturating_sub(taken).max(own)
}

fn widget_form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let place = Place::from_number(number);
    let Some(widget) = place.widget(model) else {
        return Layout::default();
    };
    let files = document.files();
    let types = &files.widgets;
    let edit = {
        let types = types.clone();
        move |edit: WidgetEdit| {
            let types = types.clone();
            move |model: &mut Model| match place {
                Place::Screen(screen, place) => {
                    model.edit_main_screen(screen, &ScreenEdit::Widget(place, edit), &types)
                }
                Place::TopBar(place) => {
                    model.edit_top_bar(&TopBarEdit::Widget(place, edit), &types)
                }
            }
        }
    };
    let mut notes = Vec::new();

    let (known, unclear): (Vec<_>, Vec<_>) =
        types.all().iter().partition(|own| own.settings.is_some());
    let mut choices = vec![Choice::new("---", None)];
    let own = known.into_iter();
    choices.extend(own.map(|own| Choice::new(own.title.clone(), Some(own.name.clone()))));
    let now = widget.map(|widget| widget.name.clone());
    let choices = form::with_current(choices, now.clone(), || {
        let name = now.clone().unwrap_or_default();
        types.find(&name).map_or(name, |own| own.title.clone())
    });
    let list = Control::choose("Widget", choices, &now, {
        let (edit, now) = (edit.clone(), now.clone());
        move |name: Option<String>| {
            let change = (name != now).then(|| {
                edit(match name {
                    Some(name) => WidgetEdit::Choose(name),
                    None => WidgetEdit::Remove,
                })
            });
            move |model: &mut Model| change.map_or(Ok(()), |change| change(model))
        }
    });
    let mut rows = vec![vec![list]];

    if let Place::TopBar(index) = place
        && let Some(own) = model.top_bar.get(index)
    {
        let most = most_places(&model.top_bar, index, document.hardware().radio);
        let sizes = (1..=most).map(|size| match size {
            1 => Choice::new("1 place", size),
            _ => Choice::new(format!("{size} places"), size),
        });
        let types = types.clone();
        let size = Control::choose("Size", sizes.collect(), &own.size, move |size| {
            let types = types.clone();
            move |model: &mut Model| model.edit_top_bar(&TopBarEdit::Size(index, size), &types)
        });
        rows[0].push(size.medium());
        notes.push("The top bar is the same on every screen of this model that shows it.".into());
    }

    if let Some(widget) = widget {
        match types.settings(widget) {
            Some(settings) => {
                let mut controls = Vec::new();
                for (index, (setting, value)) in settings.into_iter().enumerate() {
                    let edit = edit.clone();
                    controls.push(setting_controls(
                        document,
                        index,
                        setting,
                        value,
                        &mut notes,
                        move |value| edit(WidgetEdit::Set(index, value)),
                    ));
                }
                controls.retain(|group| !group.is_empty());
                rows.extend(form::side_by_side(controls, 2));
            }
            None => notes.push(
                "The app doesn't know the settings of this widget. It keeps them as they are. You \
                 can set it up on the simulated radio."
                    .into(),
            ),
        }
    } else {
        let mut others: Vec<_> = unclear.iter().map(|own| own.title.clone()).collect();
        others.extend(types.unread_folders().iter().cloned());
        if !others.is_empty() {
            notes.push(format!(
                "The app can't read the script of {}. You can choose it on the simulated radio.",
                parts::joined(&others)
            ));
        }
    }
    Layout {
        rows,
        notes,
        ..Layout::default()
    }
}

/// How large the picture of the radio's screen is at most.
const PREVIEW: (f32, f32) = (400., 320.);

/// A widget that is being dragged to another place.
#[derive(Clone)]
struct Dragged {
    place: Place,
    title: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_xs()
            .child(self.title.clone())
    }
}

pub struct MainScreens {
    document: Entity<Document>,
    /// The screen that shows, counted from 0.
    screen: usize,
    place: Place,
    /// Where the chosen place of the top bar starts, in places of size 1.
    /// Another size can give it another number.
    start: u8,
    forms: Option<(Entity<EntryForm>, Entity<EntryForm>)>,
    _observer: Subscription,
}

/// Where each place of the top bar starts.
fn starts(top_bar: &[TopBarPlace]) -> impl Iterator<Item = u8> {
    top_bar.iter().scan(0_u8, |next, place| {
        let start = *next;
        *next = next.saturating_add(place.size);
        Some(start)
    })
}

impl MainScreens {
    pub fn new(
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MainScreens {
        let observer = cx.observe_in(&document, window, |this, _, window, cx| {
            this.follow(window, cx);
            cx.notify();
        });
        MainScreens {
            document,
            screen: 0,
            place: Place::Screen(0, 0),
            start: 0,
            forms: None,
            _observer: observer,
        }
    }

    pub fn has_errors(&self, cx: &App) -> bool {
        (self.forms.as_ref()).is_some_and(|(screen, widget)| {
            screen.read(cx).has_errors() || widget.read(cx).has_errors()
        })
    }

    /// The chosen place, or another one if it is gone.
    fn place_now(&self, cx: &App) -> Place {
        let model = self.document.read(cx).described();
        let place = match self.place {
            Place::TopBar(_) => {
                let before = starts(&model.top_bar).filter(|start| *start <= self.start);
                Place::TopBar(before.count().saturating_sub(1))
            }
            place => place,
        };
        match place.widget(model) {
            Some(_) => place,
            None => Place::Screen(self.screen, 0),
        }
    }

    /// Keeps to the same screen and place after a change.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.document.read(cx).described().main_screens.len();
        if self.screen >= count {
            self.choose_screen(count.saturating_sub(1), window, cx);
        } else if self.place_now(cx) != self.place {
            self.choose(self.place_now(cx), window, cx);
        }
    }

    fn choose_screen(&mut self, screen: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = screen;
        if let Place::Screen(..) = self.place {
            self.place = Place::Screen(screen, 0);
        }
        self.make_forms(window, cx);
    }

    fn choose(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.place = place;
        if let Place::TopBar(index) = place {
            let top_bar = &self.document.read(cx).described().top_bar;
            self.start = starts(top_bar).nth(index).unwrap_or_default();
        }
        match &mut self.forms {
            // The other form keeps what was typed.
            Some((_, widget)) => {
                *widget = form_of(&self.document, &WIDGET, place.number(), window, cx);
                cx.notify();
            }
            None => self.make_forms(window, cx),
        }
    }

    fn make_forms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let screen = u8::try_from(self.screen).unwrap_or(u8::MAX);
        self.forms = Some((
            form_of(&self.document, &SCREEN, screen, window, cx),
            form_of(&self.document, &WIDGET, self.place.number(), window, cx),
        ));
        cx.notify();
    }

    /// Fills the forms again after the model changed outside them.
    pub fn refresh_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.forms.is_some() {
            self.show(window, cx);
        }
    }

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.document.read(cx).described().main_screens.len();
        self.screen = self.screen.min(count.saturating_sub(1));
        self.place = self.place_now(cx);
        self.make_forms(window, cx);
    }

    /// Makes a change with one of the page's own buttons, then shows a screen.
    fn change(
        &mut self,
        change: impl FnOnce(&mut Model) -> Result<usize, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.document.update(cx, |document, cx| {
            cx.notify();
            document.edit(change)
        });
        match result {
            Ok(screen) => self.choose_screen(screen, window, cx),
            // The buttons are disabled when these can't work.
            Err(error) => eprintln!("Could not change the main screens: {error}"),
        }
    }

    fn swap(&mut self, from: Place, to: Place, window: &mut Window, cx: &mut Context<Self>) {
        let types = self.document.read(cx).files().widgets.clone();
        let screen = self.screen;
        self.change(
            move |model| {
                match (from, to) {
                    (Place::Screen(one, from), Place::Screen(other, to)) if one == other => {
                        model.edit_main_screen(one, &ScreenEdit::Swap(from, to), &types)?;
                    }
                    (Place::TopBar(from), Place::TopBar(to)) => {
                        model.edit_top_bar(&TopBarEdit::Swap(from, to), &types)?;
                    }
                    _ => {}
                }
                Ok(screen)
            },
            window,
            cx,
        );
        self.choose(to, window, cx);
    }

    /// The screens to choose from, and what to do with them.
    fn strip(&self, screens: &[MainScreen], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (screen, count) = (self.screen, screens.len());
        let tabs = screens.iter().enumerate().map(|(index, own)| {
            let warning =
                (!own.is_shown).then(|| form::sign(("screen-warning", index), NOT_SHOWN, cx));
            let button = Button::new(("main-screen", index))
                .small()
                .outline()
                .label(format!("Screen {}", index + 1))
                .selected(index == screen)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_screen(index, window, cx);
                }));
            h_flex()
                .gap_1()
                .debug_selector(move || format!("main-screen-{index}"))
                .child(button)
                .children(warning)
        });
        let tabs: Vec<_> = tabs.collect();
        let step = |id: &'static str, icon, help, to: Option<usize>| {
            Button::new(id)
                .small()
                .ghost()
                .icon(icon)
                .tooltip(help)
                .disabled(to.is_none())
                .debug_selector(move || id.into())
                .on_click(cx.listener(move |this, _, window, cx| {
                    let Some(to) = to else { return };
                    let from = this.screen;
                    let change = move |model: &mut Model| {
                        model.move_main_screen(from, to)?;
                        Ok(to)
                    };
                    this.change(change, window, cx);
                }))
        };
        let later = (screen + 1 < count).then_some(screen + 1);
        let earlier = step(
            "screen-earlier",
            IconName::ArrowLeft,
            "Move this screen to the left",
            screen.checked_sub(1),
        );
        let later = step(
            "screen-later",
            IconName::ArrowRight,
            "Move this screen to the right",
            later,
        );
        let add = Button::new("add-screen")
            .small()
            .outline()
            .icon(IconName::Plus)
            .label("Add screen")
            .debug_selector(|| "add-screen".into())
            .disabled(count >= MAIN_SCREENS)
            .on_click(cx.listener(|this, _, window, cx| {
                let add = |model: &mut Model| model.add_main_screen(ScreenLayout::TwoByTwo);
                this.change(add, window, cx);
            }));
        let remove = Button::new("remove-screen")
            .small()
            .outline()
            .label("Remove screen")
            .debug_selector(|| "remove-screen".into())
            .disabled(count < 2)
            .on_click(cx.listener(|this, _, window, cx| {
                let screen = this.screen;
                let remove = move |model: &mut Model| {
                    model.remove_main_screen(screen)?;
                    Ok(screen.saturating_sub(1))
                };
                this.change(remove, window, cx);
            }));
        h_flex()
            .flex_none()
            .flex_wrap()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(tabs)
            .child(earlier)
            .child(later)
            .child(div().flex_1())
            .child(add)
            .child(remove)
    }

    /// The radio's screen, with every place where it is on the radio.
    fn preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let document = self.document.read(cx);
        let model = document.described();
        let Some(screen) = model.main_screens.get(self.screen) else {
            return div().into_any_element();
        };
        let files = document.files();
        let (types, theme) = (Arc::clone(&files.widgets), files.theme.clone());
        let hardware = document.hardware();
        let plan = ScreenPlan::new(screen.layout, &screen.options, hardware);
        let (width, height) = (f32::from(plan.size.0), f32::from(plan.size.1));
        let scale = (PREVIEW.0 / width).min(PREVIEW.1 / height);
        let at = move |area: &Area| {
            let size = |pixels: u16| px(f32::from(pixels) * scale);
            div()
                .absolute()
                .left(size(area.x))
                .top(size(area.y))
                .w(size(area.width))
                .h(size(area.height))
        };
        let title = |widget: Option<&Widget>| -> SharedString {
            widget.map_or("---".into(), |widget| {
                let own = types.find(&widget.name);
                own.map_or(widget.name.clone(), |own| own.title.clone())
                    .into()
            })
        };
        let widgets = screen.widgets.iter().zip(&plan.places).enumerate();
        let mut places: Vec<_> = widgets
            .map(|(index, (widget, area))| {
                let place = Place::Screen(self.screen, index);
                (place, *area, title(widget.as_ref()), widget.is_some())
            })
            .collect();
        if plan.top_bar.is_some() {
            let areas = (hardware.radio).top_bar_areas(model.top_bar.iter().map(|own| own.size));
            let widgets = model.top_bar.iter().zip(areas).enumerate();
            places.extend(widgets.map(|(index, (own, area))| {
                let widget = own.widget.as_ref();
                (Place::TopBar(index), area, title(widget), widget.is_some())
            }));
        }
        let panels = screen.options.panels.iter().zip(&plan.panels);
        let panels = panels.filter(|(panel, _)| panel.is_on);
        let panels: Vec<_> = panels
            .map(|(panel, area)| at(area).bg(rgb(panel.colour.in_theme(&theme))))
            .collect();

        let muted = cx.theme().muted_foreground;
        let bars = plan.trims.iter().chain(&plan.sliders).map(|area| {
            let line = at(area).p_0p5();
            line.child(div().size_full().rounded_sm().bg(muted.opacity(0.25)))
        });
        let flight_mode = plan.flight_mode.iter().map(|area| {
            at(area)
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child("FM0")
        });
        let top_bar = plan
            .top_bar
            .iter()
            .map(|area| at(area).bg(muted.opacity(0.15)));
        let places = places.into_iter().map(|(place, area, title, is_used)| {
            let selected = place == self.place;
            let number = place.number();
            let label = format!("{}: {title}", place.title());
            let ring = cx.theme().primary;
            let drop = cx.theme().accent;
            let inside = div()
                .id(("place", usize::from(number)))
                .debug_selector(move || format!("place-{number}"))
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .rounded_sm()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background.opacity(0.85))
                .when(!is_used, |place| place.text_color(muted))
                .when(selected, |place| place.border_2().border_color(ring))
                .cursor_pointer()
                .tab_index(0)
                .aria_label(SharedString::from(label))
                .aria_selected(selected)
                .hover(|place| place.bg(drop))
                .focus_visible(|place| place.bg(drop))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose(place, window, cx);
                }))
                .when(is_used, |own| {
                    let title = title.clone();
                    own.on_drag(Dragged { place, title }, |dragged, _, _, cx| {
                        let dragged = dragged.clone();
                        cx.new(|_| dragged)
                    })
                })
                .can_drop(move |dragged, _, _| {
                    let dragged = dragged.downcast_ref::<Dragged>();
                    dragged.is_some_and(|dragged| {
                        matches!(dragged.place, Place::TopBar(_))
                            == matches!(place, Place::TopBar(_))
                    })
                })
                .drag_over::<Dragged>(move |style, _, _, _| style.bg(drop))
                .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                    this.swap(dragged.place, place, window, cx);
                }))
                .child(div().px_0p5().truncate().child(title));
            at(&area).p(px(1.)).child(inside)
        });
        let places: Vec<_> = places.collect();
        div()
            .relative()
            .flex_none()
            .w(px(width * scale))
            .h(px(height * scale))
            .overflow_hidden()
            .rounded_sm()
            .bg(cx.theme().secondary)
            .text_size(px(10.))
            .children(panels)
            .children(top_bar)
            .children(bars)
            .children(flight_mode)
            .children(places)
            .into_any_element()
    }
}

fn form_of(
    document: &Entity<Document>,
    page: &'static Page,
    number: u8,
    window: &mut Window,
    cx: &mut Context<MainScreens>,
) -> Entity<EntryForm> {
    let document = document.clone();
    cx.new(|cx| {
        let mut form = EntryForm::new(document, page, number, window, cx);
        form.set_alone(true);
        form
    })
}

const LEFT_WIDTH: Pixels = px(PREVIEW.0 + 24.);

impl Render for MainScreens {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.read(cx);
        if let Some(problem) = document.model().problem(Part::MainScreens) {
            return form::problem(problem, cx);
        }
        let screens = document.described().main_screens.clone();
        let shows_top_bar = screens.get(self.screen).is_some_and(|screen| {
            screen.options.top_bar && screen.layout.is_none_or(ScreenLayout::has_bars)
        });
        let (screen_form, widget_form) = self.forms.clone().unzip();
        let heading = |text: String| div().px_3().pt_2().font_semibold().child(text);
        let mut help = "Click a place to choose what it shows, or drag a widget onto another \
                        place to swap them."
            .to_owned();
        if !shows_top_bar {
            help += " Turn on the top bar to set up what is in it.";
        }
        let strip = self.strip(&screens, cx).into_any_element();
        let preview = self.preview(cx);
        v_flex().size_full().child(strip).child(
            v_flex()
                .id("main-screens")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    h_flex()
                        .items_start()
                        .child(
                            v_flex()
                                .flex_none()
                                .w(LEFT_WIDTH)
                                .p_3()
                                .gap_2()
                                .child(preview)
                                .child(hint(help, cx)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(heading(self.place.title()))
                                .children(widget_form),
                        ),
                )
                .child(heading(format!("Screen {}", self.screen + 1)))
                .children(screen_form),
        )
    }
}
