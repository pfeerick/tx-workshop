// SPDX-License-Identifier: GPL-3.0-or-later

//! The buttons SW1 and so on, which each model sets up for itself. On the GX12,
//! SA and SD can be set up like them.

use crate::codes::codes;
use crate::error::Error;
use crate::item::check_name;
use crate::mix::shorten;
use crate::names::SwitchLetter;
use crate::radios::RadioType;
use crate::section::{Layout, Reader, Section, SectionKind, plain_number};

pub const MAX_BUTTON_NAME_BYTES: usize = 3;
pub const BUTTON_GROUPS: u8 = 3;

pub(crate) const BUTTON_DATA: SectionKind = SectionKind {
    key: "customSwitches",
    layout: Layout::Named,
    values: &["name", "type", "group", "start", "state"],
    nested: &[],
    texts: &["name"],
    amounts: &[],
    written_by_radio: &["state"],
    normal: |path, text| {
        let is_switch = !path.starts_with("SW");
        let usual = match path.split_once('.') {
            Some((_, "type")) if is_switch => "GLOBAL",
            Some((_, "group")) if is_switch => "0",
            Some((_, "start")) if is_switch => "START_PREVIOUS",
            Some((_, "type")) => "2POS",
            Some((_, "group")) => "1",
            Some(("SW1", "start")) => "START_ON",
            Some((_, "start")) => "START_OFF",
            // Some radios have a color for each button, on and off.
            Some((_, "onColorLuaOverride" | "offColorLuaOverride")) => "OFF",
            Some((_, "onColor.r" | "onColor.g" | "onColor.b")) => "255",
            _ => return plain_number(path, text),
        };
        (text != usual).then(|| text.as_bytes().to_vec())
    },
};
pub(crate) const BUTTON_GROUP_DATA: SectionKind = SectionKind {
    key: "cfsGroupOn",
    layout: Layout::Numbered,
    values: &["v"],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |path, text| {
        let usual = if path == "1.v" { "1" } else { "0" };
        (text != usual).then(|| text.as_bytes().to_vec())
    },
};
/// What older files have instead. The radio changes it when it saves the model.
pub(crate) const OLDER_BUTTONS: &str = "functionSwitchConfig";

codes! {
    /// How a button works.
    ButtonKind {
        /// It does nothing.
        None = "NONE",
        /// Each press turns it on or off.
        TwoPositions = "2POS",
        /// It is on while someone holds it.
        Toggle = "TOGGLE",
        /// As the radio's own settings say. Its group and start mean nothing
        /// then.
        Radio = "GLOBAL",
    }
}

codes! {
    /// Whether a button is on when the radio starts or loads the model. A
    /// [`Toggle`](ButtonKind::Toggle) always starts off.
    ButtonStart {
        Off = "START_OFF",
        On = "START_ON",
        /// As it was before.
        Previous = "START_PREVIOUS",
    }
}

/// Change one with [`Model::edit_button`](crate::Model::edit_button).
///
/// Some settings are `None` if the file has something that this library doesn't
/// know.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Button {
    /// Counted from 1.
    pub number: u8,
    /// The switch that this is, if it isn't one of SW1 and so on. Conditions and
    /// sources use its own name, however it is set up. With
    /// [`ButtonKind::Radio`], it is as the settings say in `switchConfig`.
    pub switch: Option<SwitchLetter>,
    pub name: String,
    pub kind: Option<ButtonKind>,
    /// Pressing a button turns the others in its group off. 0 is no group.
    pub group: Option<u8>,
    pub start: Option<ButtonStart>,
    /// What its light shows while it is on, as `0xRRGGBB`. `None` if the radio
    /// has no such lights.
    pub on_colour: Option<u32>,
    pub off_colour: Option<u32>,
}

pub(crate) const COLOURS: [&str; 2] = ["onColor", "offColor"];
/// Below each colour, with a number up to 255.
pub(crate) const PARTS: [&str; 3] = ["r", "g", "b"];

/// The name in the file.
fn entry(number: u8, switch: Option<SwitchLetter>) -> String {
    switch.map_or_else(|| format!("SW{number}"), |switch| switch.to_string())
}

impl Button {
    fn read(buttons: &Reader, number: u8, radio: &RadioType) -> Button {
        let switch = radio.button_switch(number);
        let entry = entry(number, switch);
        let text = |key, usual: &str| match buttons.get(&[&entry, key]) {
            text if text.is_empty() => usual.to_owned(),
            text => text,
        };
        let (kind, group, start) = match (switch, number) {
            (Some(_), _) => ("GLOBAL", "0", "START_PREVIOUS"),
            (None, 1) => ("2POS", "1", "START_ON"),
            (None, _) => ("2POS", "1", "START_OFF"),
        };
        let has_colours = radio.has_button_colours()
            || !buttons.get(&[&entry, "onColor", "r"]).is_empty()
            || !buttons.get(&[&entry, "offColor", "r"]).is_empty();
        let colour = |key, usual: u8| {
            let part = |part| match buttons.get(&[&entry, key, part]) {
                text if text.is_empty() => Some(usual),
                text => text.parse().ok(),
            };
            let [red, green, blue] = PARTS.map(part);
            has_colours.then(|| Some(u32::from_be_bytes([0, red?, green?, blue?])))?
        };
        Button {
            on_colour: colour("onColor", 255),
            off_colour: colour("offColor", 0),
            number,
            switch,
            name: text("name", ""),
            kind: ButtonKind::parse(&text("type", kind)),
            group: (text("group", group).parse().ok()).filter(|group| *group <= BUTTON_GROUPS),
            start: ButtonStart::parse(&text("start", start)),
        }
    }

    /// The group that it really works in.
    fn active_group(&self) -> Option<u8> {
        let has_group = matches!(
            self.kind,
            Some(ButtonKind::TwoPositions | ButtonKind::Toggle)
        );
        self.group.filter(|group| has_group && *group != 0)
    }
}

/// One change to one setting of a button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ButtonEdit {
    /// Up to [`MAX_BUTTON_NAME_BYTES`] letters. The radio doesn't show it with
    /// [`ButtonKind::Radio`].
    Name(String),
    Kind(ButtonKind),
    /// 0 for none, or up to [`BUTTON_GROUPS`].
    Group(u8),
    /// Only one button of a group can start on, and either all or none start as
    /// they were. The rest of the group changes with it.
    Start(ButtonStart),
    /// As `0xRRGGBB`.
    OnColour(u32),
    OffColour(u32),
}

pub(crate) fn read(buttons: &Section, radio: &RadioType) -> Vec<Button> {
    let reader = buttons.reader();
    (1..=radio.button_count())
        .map(|number| Button::read(&reader, number, radio))
        .collect()
}

/// For each group from 1 on, whether one of its buttons always stays on.
pub(crate) fn read_groups(groups: &Section) -> [bool; BUTTON_GROUPS as usize] {
    std::array::from_fn(|index| match groups.get(&[&(index + 1).to_string(), "v"]) {
        text if text.is_empty() => index == 0,
        text => text.parse() == Ok(1),
    })
}

const NO_TOGGLE: Error = Error::BadValue(
    "a button that is only on while it is held can't be in a group where one always stays on",
);

/// Changes one setting. A value that already means the same is left as it is
/// written.
pub(crate) fn edit(
    buttons: &mut Section,
    groups: &Section,
    number: u8,
    edit: &ButtonEdit,
    radio: &RadioType,
) -> Result<(), Error> {
    let before = read(buttons, radio);
    let index = usize::from(number).wrapping_sub(1);
    let now = before.get(index);
    let now = now.ok_or(Error::BadValue("the radio doesn't have this button"))?;
    let mut after = before.clone();
    let button = &mut after[index];
    match edit {
        ButtonEdit::Name(name) => {
            if *name != now.name {
                check_name(
                    name,
                    MAX_BUTTON_NAME_BYTES,
                    "a button's name can have up to 3 unaccented letters, digits and symbols",
                )?;
            }
            button.name.clone_from(name);
        }
        ButtonEdit::Kind(kind) => button.kind = Some(*kind),
        ButtonEdit::Group(group) => {
            if *group > BUTTON_GROUPS {
                return Err(Error::BadValue("a button's group must be from 1 to 3"));
            }
            button.group = Some(*group);
        }
        ButtonEdit::Start(start) => button.start = Some(*start),
        ButtonEdit::OnColour(colour) | ButtonEdit::OffColour(colour) => {
            if now.on_colour.is_none() && now.off_colour.is_none() || *colour > 0xFF_FFFF {
                return Err(Error::BadValue("the radio doesn't have this colour"));
            }
            match edit {
                ButtonEdit::OnColour(_) => button.on_colour = Some(*colour),
                _ => button.off_colour = Some(*colour),
            }
        }
    }
    if after == before {
        return Ok(());
    }
    if let Some(group) = after[index].active_group() {
        let always_on = read_groups(groups)[usize::from(group) - 1];
        if always_on && after[index].kind == Some(ButtonKind::Toggle) {
            return Err(NO_TOGGLE);
        }
        let others =
            |button: &Button| button.number != number && button.active_group() == Some(group);
        if matches!(edit, ButtonEdit::Start(_)) {
            let start = after[index].start;
            for other in after.iter_mut().filter(|button| others(button)) {
                match (start, other.start) {
                    (Some(ButtonStart::Previous), _) => other.start = start,
                    (Some(ButtonStart::Off), Some(ButtonStart::On | ButtonStart::Off)) => {}
                    _ => other.start = Some(ButtonStart::Off),
                }
            }
        } else if now.active_group() != Some(group) {
            // It has to fit in with those that are there already.
            let starts: Vec<_> = after
                .iter()
                .filter(|b| others(b))
                .map(|b| b.start)
                .collect();
            let start = &mut after[index].start;
            if starts.contains(&Some(ButtonStart::Previous)) {
                *start = Some(ButtonStart::Previous);
            } else if starts.contains(&Some(ButtonStart::On))
                || (!starts.is_empty() && *start == Some(ButtonStart::Previous))
            {
                *start = Some(ButtonStart::Off);
            }
        }
    }
    for (before, after) in before.iter().zip(&after) {
        let entry = entry(after.number, after.switch);
        let code = |button: &Button| {
            [
                ("name", Some(button.name.clone())),
                ("type", button.kind.map(|kind| kind.code().to_owned())),
                ("group", button.group.map(|group| group.to_string())),
                ("start", button.start.map(|start| start.code().to_owned())),
            ]
        };
        for (old, (key, new)) in code(before).into_iter().zip(code(after)) {
            if let Some(new) = new
                && old.1.as_ref() != Some(&new)
            {
                buttons.set(&[&entry, key], &new);
            }
        }
        let colours = |button: &Button| [button.on_colour, button.off_colour];
        for ((key, old), new) in COLOURS.into_iter().zip(colours(before)).zip(colours(after)) {
            if let Some(new) = new
                && old != Some(new)
            {
                for (part, value) in PARTS.into_iter().zip(&new.to_be_bytes()[1..]) {
                    buttons.set(&[&entry, key, part], &value.to_string());
                }
            }
        }
    }
    Ok(())
}

/// Says whether one button of a group, counted from 1, always stays on.
pub(crate) fn set_always_on(
    buttons: &Section,
    groups: &mut Section,
    group: u8,
    on: bool,
    radio: &RadioType,
) -> Result<(), Error> {
    if !(1..=BUTTON_GROUPS).contains(&group) {
        return Err(Error::BadValue("a button's group must be from 1 to 3"));
    }
    if read_groups(groups)[usize::from(group) - 1] == on {
        return Ok(());
    }
    let is_toggle = |button: &Button| {
        button.active_group() == Some(group) && button.kind == Some(ButtonKind::Toggle)
    };
    if on && read(buttons, radio).iter().any(is_toggle) {
        return Err(NO_TOGGLE);
    }
    groups.set(&[&group.to_string(), "v"], if on { "1" } else { "0" });
    Ok(())
}

/// Whether `saved` has what the radio makes of a button of `sent` when it saves
/// it without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    entry: &str,
    radio: &RadioType,
) -> bool {
    let mut numbers = 1..=radio.button_count();
    let is_entry = |number: &u8| self::entry(*number, radio.button_switch(*number)) == entry;
    let Some(number) = numbers.find(is_entry) else {
        return false;
    };
    let mut given = Button::read(&sent.reader(), number, radio);
    let view = Button::read(&saved.reader(), number, radio);
    shorten(&mut given.name, MAX_BUTTON_NAME_BYTES);
    // This is what it makes of settings that it doesn't know.
    given.group = given.group.or(Some(1));
    given.kind = given.kind.or(Some(ButtonKind::None));
    given.start = given.start.or(Some(ButtonStart::Off));
    given == view
}
