// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::Error;
use crate::item::{check_name, normal_number};
use crate::mix::{FLIGHT_MODES, shorten, switch_after_saving};
use crate::names::Switch;
use crate::radios::RadioType;
use crate::section::{Layout, Reader, Section, SectionKind, plain_number};

/// The most trims that a radio has, T1 to T8. The first ones belong to
/// [`RadioType::sticks`], in that order. [`RadioType::trims`] says how many of
/// them a radio has.
pub const TRIMS: usize = 8;
pub const MAX_FLIGHT_MODE_NAME_BYTES: usize = 10;
/// The longest fade, in tenths of a second.
pub const MAX_FADE: u32 = 250;
/// A trim's value goes from minus this to this, or to [`MAX_EXTENDED_TRIM`] if
/// the model has extended trims.
pub const MAX_TRIM: i32 = 128;
pub const MAX_EXTENDED_TRIM: i32 = 512;

pub(crate) const FLIGHT_MODE_DATA: SectionKind = SectionKind {
    key: "flightModeData",
    layout: Layout::Numbered,
    values: &["name", "swtch", "fadeIn", "fadeOut"],
    nested: &[("trim", &["value", "mode"]), ("gvars", &["val"])],
    texts: &["name"],
    amounts: &[],
    written_by_radio: &[],
    normal: |path, text| match path.rsplit('.').next() {
        Some("swtch") if text == "NONE" => None,
        // Without a value, FM0 has 0 and the others use that of FM0, for which
        // the file can also say 1025.
        Some("val") if !path.starts_with("0.") => match text.parse() {
            Ok(1025) => None,
            Ok(number) => Some(i64::to_string(&number).into_bytes()),
            Err(_) => Some(text.as_bytes().to_vec()),
        },
        _ => normal_number(text),
    },
};

pub(crate) const EXTENDED_TRIMS: SectionKind = SectionKind {
    key: "extendedTrims",
    layout: Layout::Value,
    values: &[],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: plain_number,
};

/// Which trim a flight mode uses for a stick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrimUse {
    /// The flight mode's own.
    Own,
    /// That of another flight mode.
    Of(u8),
    /// That of another flight mode, with this one's own value added.
    AddedTo(u8),
    /// None. The trim's buttons work as a three-position switch.
    ThreePosition,
    None,
    /// A number that this library doesn't know, or that makes no sense here.
    Unknown(i32),
}

impl TrimUse {
    fn parse(number: i32, mode: u8) -> TrimUse {
        match (number, u8::try_from(number / 2)) {
            (0..=17, Ok(other)) => match (number % 2 == 0, other == mode) {
                (true, true) => TrimUse::Own,
                (true, false) => TrimUse::Of(other),
                (false, false) => TrimUse::AddedTo(other),
                (false, true) => TrimUse::Unknown(number),
            },
            (18, _) => TrimUse::ThreePosition,
            (31, _) => TrimUse::None,
            _ => TrimUse::Unknown(number),
        }
    }

    /// The number in the file. `None` if the radio doesn't offer this in `mode`.
    /// FM0 can't use the trim of another flight mode.
    fn code(self, mode: u8) -> Option<u8> {
        let is_other = |other| mode != 0 && other != mode && usize::from(other) < FLIGHT_MODES;
        match self {
            TrimUse::Own => Some(2 * mode),
            TrimUse::Of(other) if is_other(other) => Some(2 * other),
            TrimUse::AddedTo(other) if is_other(other) => Some(2 * other + 1),
            TrimUse::ThreePosition => Some(18),
            TrimUse::None => Some(31),
            _ => None,
        }
    }

    /// Everything the radio offers in a flight mode.
    pub fn choices(mode: u8) -> Vec<TrimUse> {
        let others =
            (0..FLIGHT_MODES as u8).flat_map(|other| [TrimUse::Of(other), TrimUse::AddedTo(other)]);
        [TrimUse::Own]
            .into_iter()
            .chain(others)
            .chain([TrimUse::ThreePosition, TrimUse::None])
            .filter(|choice| choice.code(mode).is_some())
            .collect()
    }

    /// Whether the flight mode's own value for this trim does anything.
    pub fn uses_value(self) -> bool {
        matches!(self, TrimUse::Own | TrimUse::AddedTo(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlightModeTrim {
    pub uses: TrimUse,
    /// Only counts if [`TrimUse::uses_value`] says so.
    pub value: i32,
}

/// The lowest-numbered flight mode from FM1 whose switch is on is active, or
/// FM0 if there is none. Change one with
/// [`Model::edit_flight_mode`](crate::Model::edit_flight_mode).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FlightMode {
    /// 0 to 8.
    pub number: u8,
    pub name: String,
    /// What selects it. FM0 needs none, and the radio ignores it there.
    pub switch: Switch,
    /// In tenths of a second. A change between modes takes the old mode's fade
    /// out or the new mode's fade in, whichever is longer.
    pub fade_in: i32,
    pub fade_out: i32,
    /// See [`TRIMS`] for their order.
    pub trims: [FlightModeTrim; TRIMS],
}

impl FlightMode {
    pub(crate) fn read(entries: &Reader, number: u8) -> FlightMode {
        let entry = number.to_string();
        let text = |key| entries.get(&[&entry, key]);
        let whole = |key| text(key).parse().unwrap_or(0);
        let trims = std::array::from_fn(|trim| {
            let trim = trim.to_string();
            let whole = |key| {
                let text = entries.get(&[&entry, "trim", &trim, key]);
                text.parse().unwrap_or(0)
            };
            FlightModeTrim {
                uses: TrimUse::parse(whole("mode"), number),
                value: whole("value"),
            }
        });
        FlightMode {
            number,
            name: text("name"),
            switch: match text("swtch") {
                switch if switch.is_empty() => Switch::NONE,
                switch => Switch::parse(&switch),
            },
            fade_in: whole("fadeIn"),
            fade_out: whole("fadeOut"),
            trims,
        }
    }
}

/// One change to one setting of a flight mode. Trims are counted from 0, in
/// the order of [`TRIMS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlightModeEdit {
    /// Up to [`RadioType::flight_mode_name_bytes`] letters.
    Name(String),
    /// Not for FM0.
    Switch(Switch),
    /// Up to [`MAX_FADE`].
    FadeIn(u32),
    /// Up to [`MAX_FADE`].
    FadeOut(u32),
    /// One of [`TrimUse::choices`].
    TrimUse(usize, TrimUse),
    TrimValue(usize, i32),
}

impl FlightModeEdit {
    /// Changes one setting. A value that already means the same is left as it
    /// is written, even if it is out of range.
    pub(crate) fn apply(
        &self,
        modes: &mut Section,
        number: u8,
        extended: bool,
        radio: &RadioType,
    ) -> Result<(), Error> {
        let now = FlightMode::read(&modes.reader(), number);
        let entry = number.to_string();
        let fade = |value: u32, now: i32| {
            let same = i64::from(value) == i64::from(now);
            if !same && value > MAX_FADE {
                return Err(Error::BadValue("a fade must be from 0 to 25 seconds"));
            }
            Ok((value.to_string(), same))
        };
        let trim = |trim: usize| {
            let now = now.trims[..usize::from(radio.trims).min(TRIMS)].get(trim);
            now.ok_or(Error::BadValue("not a trim"))
        };
        let (key, (value, same)) = match self {
            FlightModeEdit::Name(name) => {
                check_name(
                    name,
                    radio.flight_mode_name_bytes,
                    "a flight mode's name is too long for the radio, or has something else than \
                     unaccented letters, digits and symbols",
                )?;
                ("name", (name.clone(), *name == now.name))
            }
            FlightModeEdit::Switch(switch) => {
                if number == 0 {
                    return Err(Error::BadValue("FM0 has no switch"));
                }
                if !switch.is_writable() {
                    return Err(Error::BadValue("not a switch"));
                }
                ("swtch", (switch.to_string(), *switch == now.switch))
            }
            FlightModeEdit::FadeIn(value) => ("fadeIn", fade(*value, now.fade_in)?),
            FlightModeEdit::FadeOut(value) => ("fadeOut", fade(*value, now.fade_out)?),
            FlightModeEdit::TrimUse(index, uses) => {
                if trim(*index)?.uses != *uses {
                    let code = (uses.code(number))
                        .ok_or(Error::BadValue("not a trim for this flight mode"))?;
                    let path = [&entry, "trim", &index.to_string(), "mode"];
                    modes.set(&path, &code.to_string());
                }
                return Ok(());
            }
            FlightModeEdit::TrimValue(index, value) => {
                if trim(*index)?.value != *value {
                    let (furthest, error) = if extended {
                        (MAX_EXTENDED_TRIM, "a trim must be from -512 to 512")
                    } else {
                        (MAX_TRIM, "a trim must be from -128 to 128")
                    };
                    if !(-furthest..=furthest).contains(value) {
                        return Err(Error::BadValue(error));
                    }
                    let path = [&entry, "trim", &index.to_string(), "value"];
                    modes.set(&path, &value.to_string());
                }
                return Ok(());
            }
        };
        if !same {
            modes.set(&[&entry, key], &value);
        }
        Ok(())
    }
}

/// Puts the trims back that the radio dropped because it doesn't have them, in a
/// flight mode that someone changed on the radio.
pub(crate) fn restore_lost_trims(
    sent: &Section,
    saved: &mut Section,
    entry: &str,
    radio: &RadioType,
) {
    for trim in usize::from(radio.trims).min(TRIMS)..TRIMS {
        for key in ["value", "mode"] {
            let path = [entry, "trim", &trim.to_string(), key];
            let given = sent.get(&path);
            if !given.is_empty() && given != saved.get(&path) {
                saved.set(&path, &given);
            }
        }
    }
}

/// Whether `saved` has what the radio makes of a flight mode of `sent` when it
/// saves it without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    number: u8,
    radio: &RadioType,
) -> bool {
    let mut given = FlightMode::read(&sent.reader(), number);
    let view = FlightMode::read(&saved.reader(), number);
    let variables = |section: &Section| {
        let mut meaning = section.entry_meaning(&number.to_string());
        meaning.retain(|path, _| path.starts_with("gvars."));
        meaning
    };
    if !switch_after_saving(&given.switch, &view.switch, radio)
        || variables(sent) != variables(saved)
    {
        return false;
    }
    given.switch = view.switch.clone();
    // The radio drops trims that it doesn't have.
    let used = usize::from(radio.trims).min(TRIMS);
    given.trims[used..].copy_from_slice(&view.trims[used..]);
    shorten(&mut given.name, radio.flight_mode_name_bytes);
    given == view
}
