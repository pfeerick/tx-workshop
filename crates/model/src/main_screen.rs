// SPDX-License-Identifier: GPL-3.0-or-later

//! The main screens and the top bar of a colour radio, with their widgets.

use crate::colour::Colour;
use crate::error::Error;
use crate::radios::RadioType;
use crate::screen_layout::ScreenLayout;
use crate::section::{Layout, Reader, Section, SectionKind};
use crate::widget::{Widget, WidgetEdit, WidgetTypes, WidgetValue, read_values, write_value};

/// The most main screens that a model can have.
pub const MAIN_SCREENS: usize = 10;
/// The most places of a screen that the radio keeps, whatever its layout is.
const MOST_PLACES: usize = 10;
/// The most options of a layout.
const MOST_OPTIONS: usize = 10;

pub(crate) const SCREEN_DATA: SectionKind = SectionKind {
    key: "screenData",
    layout: Layout::Numbered,
    values: &["LayoutId"],
    texts: TEXTS,
    ..WIDGETS
};
pub(crate) const TOP_BAR_DATA: SectionKind = SectionKind {
    key: "topbarData",
    layout: Layout::Settings,
    nested: &[("zones", &["widgetName"])],
    texts: TEXTS,
    ..WIDGETS
};
pub(crate) const TOP_BAR_SIZES: SectionKind = SectionKind {
    key: "topbarWidgetWidth",
    layout: Layout::Numbered,
    values: &["val"],
    ..WIDGETS
};

/// The main screen that was showing last, counted from 0. The radio writes this
/// itself, so another number is no change.
pub(crate) const LAST_SHOWN: SectionKind = SectionKind::value("view", |_, _| None);

const TEXTS: &[&str] = &["widgetName", "stringValue"];
const WIDGETS: SectionKind = SectionKind::value("", normal);

/// Nothing is left out, because what a missing setting means depends on the
/// widget.
fn normal(path: &str, text: &str) -> Option<Vec<u8>> {
    let text = match path.rsplit('.').next() {
        Some("color") => Colour::parse(text).map(|colour| colour.to_string()),
        Some("LayoutId") => ScreenLayout::read(text).map(|layout| layout.code().to_owned()),
        _ => text.parse().ok().map(|number: i64| number.to_string()),
    }
    .unwrap_or_else(|| text.to_owned());
    Some(text.into_bytes())
}

/// One of the main screens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MainScreen {
    /// `None` for one that this library doesn't know. The radio doesn't know it
    /// either.
    pub layout: Option<ScreenLayout>,
    pub options: ScreenOptions,
    /// What is in each place of the layout.
    pub widgets: Vec<Option<Widget>>,
    /// How many widgets are left from a layout with more places. The radio keeps
    /// them, but doesn't show them.
    pub hidden_widgets: usize,
    /// Whether the radio shows the screen. It stops at the first one that it
    /// can't show.
    pub is_shown: bool,
}

/// What a main screen has around and behind its widgets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenOptions {
    pub top_bar: bool,
    pub flight_mode: bool,
    /// The knobs and sliders.
    pub sliders: bool,
    pub trims: bool,
    /// Whether left and right are changed over.
    pub is_mirrored: bool,
    /// The backgrounds that the layout has, from left to right. See
    /// [`ScreenLayout::panels`].
    pub panels: Vec<Panel>,
}

/// The background of a part of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub is_on: bool,
    pub colour: Colour,
}

/// Something to turn on or off for a whole main screen. The order is that of the
/// file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenBar {
    TopBar,
    FlightMode,
    /// The knobs and sliders.
    Sliders,
    Trims,
    /// Changes left and right over.
    Mirrored,
}

impl ScreenBar {
    pub const ALL: [ScreenBar; 5] = [
        ScreenBar::TopBar,
        ScreenBar::FlightMode,
        ScreenBar::Sliders,
        ScreenBar::Trims,
        ScreenBar::Mirrored,
    ];
}

/// How many options every layout has.
const BARS: usize = ScreenBar::ALL.len();

/// Changes one thing about a main screen.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScreenEdit {
    /// The widgets stay in the same order. Those that don't fit any more are
    /// kept, but not shown.
    Layout(ScreenLayout),
    Show(ScreenBar, bool),
    /// Turns a background, counted from 0, on or off.
    PanelOn(usize, bool),
    PanelColour(usize, Colour),
    /// Changes what is in a place of the layout, counted from 0.
    Widget(usize, WidgetEdit),
    /// Changes over what is in two places.
    Swap(usize, usize),
    /// Removes [`MainScreen::hidden_widgets`].
    RemoveHidden,
}

/// A place in the top bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopBarPlace {
    /// How many of the usual places it takes up. All sizes together are at most
    /// [`RadioType::top_bar_places`].
    pub size: u8,
    pub widget: Option<Widget>,
}

/// Changes one thing about the top bar.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TopBarEdit {
    /// Makes a place, counted from 0, larger or smaller. A larger one takes the
    /// room of empty places, first of those after it. A smaller one leaves empty
    /// places behind.
    Size(usize, u8),
    /// Changes what is in a place.
    Widget(usize, WidgetEdit),
    /// Changes over what is in two places. Their sizes stay.
    Swap(usize, usize),
}

fn is_on(value: Option<&Option<WidgetValue>>) -> bool {
    matches!(value, Some(Some(WidgetValue::OnOff(true))))
}

fn zones(entry: &str) -> [&str; 3] {
    [entry, "layoutData", "zones"]
}

fn options(entry: &str) -> [&str; 3] {
    [entry, "layoutData", "options"]
}

/// The screens' entries in the order of their numbers.
fn entries(screens: &Section) -> Vec<String> {
    let mut entries = screens.entries();
    entries.sort_by_key(|entry| entry.parse().unwrap_or(u32::MAX));
    entries
}

/// Reads every screen in the file. The radio gives a model without any its usual
/// one.
pub(crate) fn read(screens: &Section) -> Vec<MainScreen> {
    if screens.lines.is_empty() {
        let mut usual = screens.clone();
        return match write_new(&mut usual, "0", ScreenLayout::TwoAndOne) {
            Ok(()) => read(&usual),
            Err(_) => Vec::new(),
        };
    }
    let reader = screens.reader();
    let mut is_shown = true;
    let entries = entries(screens).into_iter().enumerate();
    let read = |(index, entry): (usize, String)| {
        let screen = MainScreen::read(&reader, &entry);
        is_shown &= screen.layout.is_some() && entry == index.to_string() && index < MAIN_SCREENS;
        MainScreen { is_shown, ..screen }
    };
    entries.map(read).collect()
}

impl MainScreen {
    fn read(screens: &Reader, entry: &str) -> MainScreen {
        let layout = ScreenLayout::read(&screens.get(&[entry, "LayoutId"]));
        let values = read_values(screens, &options(entry), MOST_OPTIONS);
        let bar = |bar: ScreenBar| is_on(values.get(bar as usize));
        let panel = |index: usize| Panel {
            is_on: is_on(values.get(BARS + 2 * index)),
            colour: match values.get(BARS + 2 * index + 1) {
                Some(Some(WidgetValue::Colour(colour))) => *colour,
                _ => Colour::Own(0),
            },
        };
        let zones = zones(entry);
        let widget =
            |place: usize| Widget::read(screens, &[&zones[..], &[&place.to_string()]].concat());
        let places = layout.map_or(0, ScreenLayout::places);
        MainScreen {
            layout,
            options: ScreenOptions {
                top_bar: bar(ScreenBar::TopBar),
                flight_mode: bar(ScreenBar::FlightMode),
                sliders: bar(ScreenBar::Sliders),
                trims: bar(ScreenBar::Trims),
                is_mirrored: bar(ScreenBar::Mirrored),
                panels: (0..layout.map_or(0, ScreenLayout::panels))
                    .map(panel)
                    .collect(),
            },
            widgets: (0..places).map(widget).collect(),
            hidden_widgets: (places..MOST_PLACES)
                .filter(|place| widget(*place).is_some())
                .count(),
            is_shown: true,
        }
    }
}

/// Writes the options that a layout has on a new screen.
fn write_options(screens: &mut Section, entry: &str, layout: ScreenLayout) -> Result<(), Error> {
    for bar in ScreenBar::ALL {
        let is_on = layout.has_bars() && bar != ScreenBar::Mirrored;
        let value = WidgetValue::OnOff(is_on);
        write_value(screens, &options(entry), bar as usize, &value)?;
    }
    write_panels(screens, entry, layout)
}

/// Writes those options of a layout that only some have, unless they are there.
fn write_panels(screens: &mut Section, entry: &str, layout: ScreenLayout) -> Result<(), Error> {
    let path = options(entry);
    let now = read_values(&screens.reader(), &path, MOST_OPTIONS);
    for index in BARS..BARS + 2 * layout.panels() {
        let value = match (index - BARS) % 2 {
            0 => WidgetValue::OnOff(false),
            _ => WidgetValue::Colour(Colour::Own(0)),
        };
        if now.get(index).is_none_or(Option::is_none) {
            write_value(screens, &path, index, &value)?;
        }
    }
    Ok(())
}

fn write_new(screens: &mut Section, entry: &str, layout: ScreenLayout) -> Result<(), Error> {
    screens.set(&[entry, "LayoutId"], layout.code());
    write_options(screens, entry, layout)
}

/// Writes down the screen that the radio would make for a model without any, and
/// gives the entry of a screen counted from 0.
fn entry_of(screens: &mut Section, index: usize) -> Result<String, Error> {
    if screens.lines.is_empty() {
        write_new(screens, "0", ScreenLayout::TwoAndOne)?;
    }
    let mut entries = entries(screens).into_iter();
    entries
        .nth(index)
        .ok_or(Error::BadValue("the model doesn't have this main screen"))
}

/// Adds a screen after the others.
pub(crate) fn add(screens: &mut Section, layout: ScreenLayout) -> Result<usize, Error> {
    entry_of(screens, 0)?;
    let entries = entries(screens);
    if entries.len() >= MAIN_SCREENS {
        return Err(Error::BadValue("a model can have up to 10 main screens"));
    }
    arrange(screens, &entries);
    write_new(screens, &entries.len().to_string(), layout)?;
    Ok(entries.len())
}

/// `last_shown` goes on meaning the same screen, or the last one if that is gone.
pub(crate) fn remove(
    screens: &mut Section,
    last_shown: &mut Section,
    index: usize,
) -> Result<(), Error> {
    entry_of(screens, index)?;
    let mut entries = entries(screens);
    if entries.len() == 1 {
        return Err(Error::BadValue("a model needs at least one main screen"));
    }
    entries.remove(index);
    arrange(screens, &entries);
    if let Ok(shown) = last_shown.get(&[]).parse::<usize>()
        && (shown > index || shown >= entries.len())
    {
        let shown = (shown - 1).min(entries.len() - 1);
        last_shown.set(&[], &shown.to_string());
    }
    Ok(())
}

pub(crate) fn move_to(screens: &mut Section, from: usize, to: usize) -> Result<(), Error> {
    entry_of(screens, from.max(to))?;
    let mut entries = entries(screens);
    let entry = entries.remove(from);
    entries.insert(to, entry);
    arrange(screens, &entries);
    Ok(())
}

/// Puts the entries in this order, numbered without gaps, and drops the others.
fn arrange(screens: &mut Section, order: &[String]) {
    renumber(screens, &[], |entry| {
        order.iter().position(|own| own == entry)
    });
}

/// Changes over what is in two places below a path.
fn swap(section: &mut Section, above: &[&str], a: usize, b: usize) {
    renumber(section, above, |key| match key.parse() {
        Ok(place) if place == a => Some(b),
        Ok(place) if place == b => Some(a),
        place => place.ok(),
    });
}

/// Gives the settings below a path new numbers, or removes them.
fn renumber(section: &mut Section, above: &[&str], number: impl Fn(&str) -> Option<usize>) {
    let mut taken = Vec::new();
    for key in section.reader().keys(above) {
        let new = number(&key).map(|number| number.to_string());
        if new.as_ref() != Some(&key)
            && let Some(lines) = section.take(&[above, &[&key]].concat())
        {
            taken.extend(new.map(|new| (new, lines)));
        }
    }
    for (new, lines) in taken {
        section.put(above, &new, lines);
    }
}

pub(crate) fn edit(
    screens: &mut Section,
    index: usize,
    edit: &ScreenEdit,
    types: &WidgetTypes,
) -> Result<(), Error> {
    let entry = entry_of(screens, index)?;
    let now = MainScreen::read(&screens.reader(), &entry);
    let path = options(&entry);
    if let ScreenEdit::Layout(layout) = edit {
        if now.layout == Some(*layout) {
            return Ok(());
        }
        screens.set(&[&entry, "LayoutId"], layout.code());
        // The radio has no settings for the bars of one of these.
        let had_bars = now.layout.is_some_and(ScreenLayout::has_bars);
        return if had_bars && layout.has_bars() {
            write_panels(screens, &entry, *layout)
        } else {
            write_options(screens, &entry, *layout)
        };
    }
    let layout = now.layout.ok_or(Error::BadValue(
        "this screen's layout isn't known. Choose another one first",
    ))?;
    let check_place = |place: usize| match place < layout.places() {
        true => Ok(()),
        false => Err(Error::BadValue("the layout doesn't have this place")),
    };
    let check_panel = |panel: usize| match panel < layout.panels() {
        true => Ok(()),
        false => Err(Error::BadValue("the layout doesn't have this background")),
    };
    match edit {
        ScreenEdit::Layout(_) => {}
        ScreenEdit::Show(bar, on) => {
            if *on && !layout.has_bars() {
                return Err(Error::BadValue("this layout always fills the screen"));
            }
            write_value(screens, &path, *bar as usize, &WidgetValue::OnOff(*on))?;
        }
        ScreenEdit::PanelOn(panel, on) => {
            check_panel(*panel)?;
            write_value(screens, &path, BARS + 2 * panel, &WidgetValue::OnOff(*on))?;
        }
        ScreenEdit::PanelColour(panel, colour) => {
            check_panel(*panel)?;
            let value = WidgetValue::Colour(*colour);
            write_value(screens, &path, BARS + 2 * panel + 1, &value)?;
        }
        ScreenEdit::Widget(place, edit) => {
            check_place(*place)?;
            let place = place.to_string();
            edit.apply(screens, &[&zones(&entry)[..], &[&place]].concat(), types)?;
        }
        ScreenEdit::Swap(a, b) => {
            check_place(*a.max(b))?;
            if a != b {
                swap(screens, &zones(&entry), *a, *b);
            }
        }
        ScreenEdit::RemoveHidden => {
            let zones = zones(&entry);
            for key in screens.reader().keys(&zones) {
                if key
                    .parse()
                    .is_ok_and(|place: usize| place >= layout.places())
                {
                    screens.remove_branch(&[&zones[..], &[&key]].concat());
                }
            }
        }
    }
    Ok(())
}

/// The places of the top bar that there is room for.
pub(crate) fn read_top_bar(
    widgets: &Section,
    sizes: &Section,
    radio: &RadioType,
) -> Vec<TopBarPlace> {
    let reader = widgets.reader();
    let mut room = radio.top_bar_places();
    let mut places = Vec::new();
    for index in 0..radio.top_bar_places() {
        let entry = index.to_string();
        let size = match sizes.get(&[&entry, "val"]).as_str() {
            // Without any sizes, the radio makes all of them 1.
            "" if sizes.lines.is_empty() => 1,
            // It doesn't show one without a size.
            "" => break,
            size => size.parse().unwrap_or(1).max(1),
        };
        if room == 0 {
            break;
        }
        places.push(TopBarPlace {
            size: size.min(room),
            widget: Widget::read(&reader, &["zones", &entry]),
        });
        room -= size.min(room);
    }
    places
}

pub(crate) fn edit_top_bar(
    widgets: &mut Section,
    sizes: &mut Section,
    edit: &TopBarEdit,
    types: &WidgetTypes,
) -> Result<(), Error> {
    let places = read_top_bar(widgets, sizes, types.radio);
    let check = |place: usize| match place < places.len() {
        true => Ok(()),
        false => Err(Error::BadValue("the top bar doesn't have this place")),
    };
    match edit {
        TopBarEdit::Widget(place, edit) => {
            check(*place)?;
            edit.apply(widgets, &["zones", &place.to_string()], types)
        }
        TopBarEdit::Swap(a, b) => {
            check(*a.max(b))?;
            if a != b {
                swap(widgets, &["zones"], *a, *b);
            }
            Ok(())
        }
        TopBarEdit::Size(place, size) => {
            check(*place)?;
            if places[*place].size == *size {
                return Ok(());
            }
            let all = resize(&places, *place, *size, types.radio.top_bar_places())?;
            renumber(widgets, &["zones"], |key| {
                let place = key.parse().ok()?;
                all.iter().position(|(own, _)| *own == Some(place))
            });
            for key in sizes.entries() {
                if key.parse().is_ok_and(|index: usize| index >= all.len()) {
                    sizes.remove_entry(&key);
                }
            }
            for (index, (_, size)) in all.iter().enumerate() {
                let path = [&index.to_string(), "val"];
                let size = size.to_string();
                if sizes.get(&path) != size {
                    sizes.set(&path, &size);
                }
            }
            Ok(())
        }
    }
}

/// The new places, each with its number until now, if it isn't new, and its size.
fn resize(
    places: &[TopBarPlace],
    place: usize,
    size: u8,
    room: u8,
) -> Result<Vec<(Option<usize>, u8)>, Error> {
    let mut all: Vec<_> = (places.iter().enumerate())
        .map(|(index, own)| (Some(index), own.size))
        .collect();
    let now = all[place].1;
    if size == 0 {
        return Err(Error::BadValue("a place must have a size of 1 or more"));
    }
    all[place].1 = size;
    let taken = |all: &[(_, u8)]| all.iter().map(|(_, size)| u32::from(*size)).sum::<u32>();
    if size < now {
        all.splice(place + 1..place + 1, (size..now).map(|_| (None, 1)));
    } else {
        // Empty places after it, then the room at the end, then empty ones before.
        let mut missing = u32::from(size - now);
        let take = |own: &mut (Option<usize>, u8), missing: &mut u32| {
            let is_empty = own.0.is_some_and(|index| places[index].widget.is_none());
            if is_empty {
                let given = u32::from(own.1).min(*missing);
                own.1 -= given as u8;
                *missing -= given;
            }
        };
        all[place + 1..]
            .iter_mut()
            .for_each(|own| take(own, &mut missing));
        let free = u32::from(room).saturating_sub(places.iter().map(|p| u32::from(p.size)).sum());
        missing = missing.saturating_sub(free);
        all[..place]
            .iter_mut()
            .rev()
            .for_each(|own| take(own, &mut missing));
        if missing > 0 {
            return Err(Error::BadValue("the top bar doesn't have enough room"));
        }
        all.retain(|(_, size)| *size > 0);
    }
    let free = u32::from(room).saturating_sub(taken(&all));
    all.extend((0..free).map(|_| (None, 1)));
    Ok(all)
}

/// Whether `saved` has only what the radio adds to a model that lacks this
/// section.
pub(crate) fn is_added_by_radio(sent: &Section, saved: &Section) -> bool {
    let entries = saved.entries();
    sent.lines.is_empty()
        && if saved.kind.key == SCREEN_DATA.key {
            read(saved) == read(sent)
        } else {
            saved.kind.key == TOP_BAR_SIZES.key
                && entries
                    .iter()
                    .all(|entry| saved.get(&[entry, "val"]) == "1")
        }
}

/// Whether `saved` has what the radio makes of an entry of these sections when it
/// saves it without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    let number = entry.parse::<usize>();
    if sent.kind.key == TOP_BAR_SIZES.key {
        let is_beyond = number.is_ok_and(|n| n >= radio.top_bar_places().into());
        return match (
            sent.get(&[entry, "val"]).as_str(),
            saved.get(&[entry, "val"]).as_str(),
        ) {
            (_, "") => is_beyond,
            ("0" | "", saved) => saved == "1",
            _ => false,
        };
    }
    let (sent, saved) = (sent.reader(), saved.reader());
    if saved.keys(&[]).iter().all(|other| other != entry) {
        return number.is_ok_and(|number| number >= MAIN_SCREENS);
    }
    let is_same_place = |above: &[&str], most: usize| {
        (0..most).all(|place| {
            let read = |section| Widget::read(section, &[above, &[&place.to_string()]].concat());
            match (read(&sent), read(&saved)) {
                (None, None) => true,
                (Some(sent), Some(saved)) => sent.is_after_saving(&saved, radio),
                _ => false,
            }
        })
    };
    if number.is_err() {
        return is_same_place(&["zones"], radio.top_bar_places().into());
    }
    let layout = |section: &Reader| section.get(&[entry, "LayoutId"]);
    let (given, kept) = (
        MainScreen::read(&sent, entry),
        MainScreen::read(&saved, entry),
    );
    (layout(&sent) == layout(&saved) || (given.layout.is_some() && given.layout == kept.layout))
        && has_same_options(&given.options, &kept.options)
        && is_same_place(&zones(entry), MOST_PLACES)
}

fn has_same_options(sent: &ScreenOptions, saved: &ScreenOptions) -> bool {
    let rounded = |options: &ScreenOptions| {
        let mut options = options.clone();
        for panel in &mut options.panels {
            panel.colour = panel.colour.rounded();
        }
        options
    };
    rounded(sent) == rounded(saved)
}
