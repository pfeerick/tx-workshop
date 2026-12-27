// SPDX-License-Identifier: GPL-3.0-or-later

//! What the radio checks before a flight, when it starts or loads a model.

use std::fmt;

use crate::codes::codes;
use crate::error::Error;
use crate::item::normal_number;
use crate::names::{Knob, Position, SwitchLetter};
use crate::radios::{Hardware, RadioType, SwitchType};
use crate::section::{Change, Layout, Section, SectionKind, plain_number};
use crate::setup::ReadSetting;

/// A knob's place in a check goes from minus this to this.
pub const KNOB_CHECK_STEPS: i32 = 64;

pub(crate) const NO_THROTTLE_CHECK: SectionKind =
    SectionKind::value("disableThrottleWarning", plain_number);
pub(crate) const HAS_THROTTLE_PLACE: SectionKind =
    SectionKind::value("enableCustomThrottleWarning", plain_number);
pub(crate) const THROTTLE_PLACE: SectionKind =
    SectionKind::value("customThrottleWarningPosition", plain_number);
pub(crate) const SWITCH_CHECKS: SectionKind = SectionKind {
    key: "switchWarning",
    layout: Layout::Named,
    values: &["pos"],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |_, text| match text {
        "none" => None,
        _ => Some(text.as_bytes().to_vec()),
    },
};
/// What older files have instead. The radio changes it when it saves the model.
pub(crate) const OLDER_SWITCH_CHECKS: &str = "switchWarningState";
pub(crate) const KNOB_CHECK_MODE: SectionKind =
    SectionKind::value("potsWarnMode", |_, text| match text {
        "WARN_OFF" => None,
        _ => normal_number(text),
    });
pub(crate) const KNOB_CHECKS: SectionKind = SectionKind::value("potsWarnEnabled", plain_number);
pub(crate) const KNOB_PLACES: SectionKind = SectionKind {
    key: "potsWarnPosition",
    layout: Layout::Numbered,
    values: &["val"],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: plain_number,
};
pub(crate) const CHECKLIST: SectionKind = SectionKind::value("displayChecklist", plain_number);
pub(crate) const CHECKLIST_BOXES: SectionKind =
    SectionKind::value("checklistInteractive", plain_number);

codes! {
    /// Whether the radio checks its knobs and sliders.
    KnobChecks {
        Off = "WARN_OFF",
        On = "WARN_MANUAL",
        /// The radio stores where they are each time it saves the model, and
        /// checks for that.
        Automatic = "WARN_AUTO",
    }
}

/// A switch that the radio can check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckedSwitch {
    Switch(SwitchLetter),
    /// SW1 and so on, counted from 1. Up is off and down is on.
    Button(u8),
}

impl CheckedSwitch {
    fn parse(name: &str) -> Option<CheckedSwitch> {
        if let Some(number) = name.strip_prefix("SW") {
            return number.parse().ok().map(CheckedSwitch::Button);
        }
        let mut letters = SwitchLetter::ALL.into_iter();
        let letter = letters.find(|letter| letter.to_string() == name);
        letter.map(CheckedSwitch::Switch)
    }

    fn is_on(self, radio: &RadioType) -> bool {
        match self {
            CheckedSwitch::Switch(letter) => radio.has_switch(letter),
            CheckedSwitch::Button(number) => (1..=radio.buttons).contains(&number),
        }
    }

    /// The positions that the radio can check for, none if it can't check this
    /// switch.
    pub fn positions(self, hardware: &Hardware) -> &'static [Position] {
        match self {
            CheckedSwitch::Switch(letter) if !hardware.springs_back(letter) => {
                hardware.switch(letter).positions()
            }
            CheckedSwitch::Button(_) if self.is_on(hardware.radio) => {
                SwitchType::TwoPositions.positions()
            }
            _ => &[],
        }
    }
}

/// The name in the file, such as `SA` or `SW1`.
impl fmt::Display for CheckedSwitch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CheckedSwitch::Switch(letter) => letter.fmt(f),
            CheckedSwitch::Button(number) => write!(f, "SW{number}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnobCheck {
    pub knob: Knob,
    pub is_checked: bool,
    /// Where it has to be, from minus [`KNOB_CHECK_STEPS`] to that.
    pub place: i32,
}

/// Change them with [`Model::edit_check`](crate::Model::edit_check).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PreflightChecks {
    pub throttle: bool,
    /// Whether the throttle is checked for `throttle_place` instead of idle.
    pub has_throttle_place: bool,
    /// From -100 to 100.
    pub throttle_place: i32,
    /// The switches that the radio can check, each with where it has to be.
    /// `None` if it isn't checked.
    pub switches: Vec<(CheckedSwitch, Option<Position>)>,
    /// `None` if the file has something that this library doesn't know.
    pub knob_checks: Option<KnobChecks>,
    /// The knobs that the radio has.
    pub knobs: Vec<KnobCheck>,
    /// Whether the radio shows the model's checklist, a text file next to it.
    pub shows_checklist: bool,
    /// Whether a line of it that starts with `=` is a box to tick.
    pub has_boxes: bool,
}

fn position_code(position: Option<Position>) -> &'static str {
    match position {
        None => "none",
        Some(Position::Up) => "up",
        Some(Position::Middle) => "mid",
        Some(Position::Down) => "down",
    }
}

fn read_position(text: &str) -> Option<Position> {
    let mut positions = [Position::Up, Position::Middle, Position::Down].into_iter();
    positions.find(|position| position_code(Some(*position)) == text)
}

impl PreflightChecks {
    pub(crate) fn read(get: ReadSetting, hardware: &Hardware) -> PreflightChecks {
        let whole = |kind| get(kind, &[]).parse().unwrap_or(0_i32);
        let checked = whole(&KNOB_CHECKS);
        let switches = SwitchLetter::ALL.into_iter().map(CheckedSwitch::Switch);
        let buttons = (1..=hardware.radio.buttons).map(CheckedSwitch::Button);
        PreflightChecks {
            throttle: whole(&NO_THROTTLE_CHECK) != 1,
            has_throttle_place: whole(&HAS_THROTTLE_PLACE) == 1,
            throttle_place: whole(&THROTTLE_PLACE),
            switches: (switches.chain(buttons))
                .filter(|switch| !switch.positions(hardware).is_empty())
                .map(|switch| {
                    let position = get(&SWITCH_CHECKS, &[&switch.to_string(), "pos"]);
                    (switch, read_position(&position))
                })
                .collect(),
            knob_checks: match get(&KNOB_CHECK_MODE, &[]).as_str() {
                "" => Some(KnobChecks::Off),
                text => KnobChecks::parse(text),
            },
            knobs: (hardware.knobs())
                .map(|(number, place)| KnobCheck {
                    knob: place.knob,
                    is_checked: checked & (1 << number) != 0,
                    place: (get(&KNOB_PLACES, &[&number.to_string(), "val"]).parse()).unwrap_or(0),
                })
                .collect(),
            shows_checklist: whole(&CHECKLIST) == 1,
            has_boxes: whole(&CHECKLIST_BOXES) == 1,
        }
    }
}

/// One change to the checks before a flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckEdit {
    Throttle(bool),
    HasThrottlePlace(bool),
    /// From -100 to 100.
    ThrottlePlace(i32),
    /// Where a switch has to be, one of [`CheckedSwitch::positions`]. `None`
    /// doesn't check it.
    Switch(CheckedSwitch, Option<Position>),
    KnobChecks(KnobChecks),
    Knob(Knob, bool),
    /// Where a knob has to be. The radio decides that itself with
    /// [`KnobChecks::Automatic`].
    KnobPlace(Knob, i32),
    ShowsChecklist(bool),
    HasBoxes(bool),
}

impl CheckEdit {
    /// Which setting to change and to what. `None` if it already means that.
    pub(crate) fn change(
        &self,
        get: ReadSetting,
        hardware: &Hardware,
    ) -> Result<Option<Change>, Error> {
        let now = PreflightChecks::read(get, hardware);
        let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
        let find = |knob: Knob| {
            let number = hardware.knobs().find(|(_, place)| place.knob == knob);
            let check = now.knobs.iter().find(|check| check.knob == knob);
            (number.map(|(number, _)| number).zip(check))
                .ok_or(Error::BadValue("the radio doesn't have this knob"))
        };
        let top = Vec::new();
        let (kind, path, value, same): (&'static SectionKind, _, _, _) = match self {
            CheckEdit::Throttle(on) => (&NO_THROTTLE_CHECK, top, flag(!on), *on == now.throttle),
            CheckEdit::HasThrottlePlace(on) => {
                let same = *on == now.has_throttle_place;
                (&HAS_THROTTLE_PLACE, top, flag(*on), same)
            }
            CheckEdit::ThrottlePlace(place) => {
                let same = *place == now.throttle_place;
                if !same && !(-100..=100).contains(place) {
                    return Err(Error::BadValue(
                        "the throttle's place must be from -100 to 100",
                    ));
                }
                (&THROTTLE_PLACE, top, place.to_string(), same)
            }
            CheckEdit::Switch(switch, position) => {
                let path = vec![switch.to_string(), "pos".to_owned()];
                let same = read_position(&get(&SWITCH_CHECKS, &[&path[0], "pos"])) == *position;
                let positions = switch.positions(hardware);
                if !same && !position.is_none_or(|position| positions.contains(&position)) {
                    return Err(Error::BadValue(
                        "the radio can't check this switch for this position",
                    ));
                }
                let value = position_code(*position).to_owned();
                (&SWITCH_CHECKS, path, value, same)
            }
            CheckEdit::KnobChecks(mode) => {
                let same = Some(*mode) == now.knob_checks;
                (&KNOB_CHECK_MODE, top, mode.code().to_owned(), same)
            }
            CheckEdit::Knob(knob, on) => {
                let (number, check) = find(*knob)?;
                let bits = get(&KNOB_CHECKS, &[]).parse().unwrap_or(0_i32);
                let bits = if *on {
                    bits | 1 << number
                } else {
                    bits & !(1 << number)
                };
                (&KNOB_CHECKS, top, bits.to_string(), *on == check.is_checked)
            }
            CheckEdit::KnobPlace(knob, place) => {
                let (number, check) = find(*knob)?;
                let same = *place == check.place;
                if !same && now.knob_checks == Some(KnobChecks::Automatic) {
                    return Err(Error::BadValue(
                        "the radio stores the knobs' places itself in this model",
                    ));
                }
                if !same && !(-KNOB_CHECK_STEPS..=KNOB_CHECK_STEPS).contains(place) {
                    return Err(Error::BadValue("a knob's place must be from -64 to 64"));
                }
                let path = vec![number.to_string(), "val".to_owned()];
                (&KNOB_PLACES, path, place.to_string(), same)
            }
            CheckEdit::ShowsChecklist(on) => {
                (&CHECKLIST, top, flag(*on), *on == now.shows_checklist)
            }
            CheckEdit::HasBoxes(on) => (&CHECKLIST_BOXES, top, flag(*on), *on == now.has_boxes),
        };
        Ok((!same).then_some((kind, path, value)))
    }
}

/// Puts the switches that the radio doesn't have last. It leaves out every
/// switch that comes after such a one.
pub(crate) fn put_missing_last(checks: &mut Section, radio: &RadioType) {
    let original = checks.clone();
    let entries = original.entries();
    let (missing, known): (Vec<_>, Vec<_>) =
        (entries.iter()).partition(|entry| is_missing(entry, radio));
    let is_sorted = entries.iter().eq(known.iter().chain(&missing).copied());
    if !is_sorted {
        for entry in missing {
            checks.remove_entry(entry);
            checks.replace_entry(entry, &original);
        }
    }
}

fn is_missing(name: &str, radio: &RadioType) -> bool {
    !CheckedSwitch::parse(name).is_some_and(|switch| switch.is_on(radio))
}

/// Whether the radio lost the check of a switch by saving the model.
pub(crate) fn is_lost(sent: &Section, saved: &Section, switch: &str, radio: &RadioType) -> bool {
    let entries = sent.entries();
    let up_to = entries.iter().position(|entry| entry == switch);
    let before = &entries[..=up_to.unwrap_or(0)];
    saved.get(&[switch, "pos"]).is_empty() && before.iter().any(|entry| is_missing(entry, radio))
}
