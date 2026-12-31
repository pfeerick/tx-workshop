// SPDX-License-Identifier: GPL-3.0-or-later

//! A model's name and labels, and what applies to the whole model.

use crate::card_file::FileKind;
use crate::codes::codes;
use crate::error::Error;
use crate::item::{check_name, normal_number};
use crate::labels;
use crate::mix::shorten;
use crate::names::{Source, SourceKind, Stick, Support};
use crate::radios::{Hardware, RadioType};
use crate::section::{Change, Layout, Section, SectionKind, plain_number};

pub(crate) const HEADER: SectionKind = SectionKind {
    key: "header",
    layout: Layout::Settings,
    values: &["name", "bitmap", "labels"],
    nested: &[("modelId", &["val"])],
    texts: &["name", "bitmap", "labels"],
    amounts: &[],
    written_by_radio: &[],
    normal: plain_number,
};
pub(crate) const TRIM_STEP: SectionKind = SectionKind::value("trimInc", plain_number);
pub(crate) const TRIM_DISPLAY: SectionKind = SectionKind::value("displayTrims", plain_number);
pub(crate) const THROTTLE_REVERSED: SectionKind =
    SectionKind::value("throttleReversed", plain_number);
pub(crate) const THROTTLE_SOURCE: SectionKind =
    SectionKind::value("thrTraceSrc", |_, text| match text {
        "Thr" => None,
        _ => normal_number(text),
    });
pub(crate) const IDLE_TRIM: SectionKind = SectionKind::value("thrTrim", plain_number);
pub(crate) const THROTTLE_TRIM: SectionKind = SectionKind::value("thrTrimSw", plain_number);
pub(crate) const STICK_FILTER: SectionKind =
    SectionKind::value("jitterFilter", |_, text| match text {
        "GLOBAL" => None,
        _ => normal_number(text),
    });
pub(crate) const CENTER_BEEPS: SectionKind = SectionKind::value("beepANACenter", plain_number);

codes! {
    /// How far one click of a trim button goes. At its normal limits, a trim has
    /// 128 steps each way.
    TrimStep {
        /// It starts at 1 and grows as the trim moves away from the middle.
        Exponential = "-2",
        /// 1 step.
        ExtraFine = "-1",
        /// 2 steps.
        Fine = "0",
        /// 4 steps.
        Medium = "1",
        /// 8 steps.
        Coarse = "2",
    }
}

codes! {
    /// When the main screen shows the trims' values.
    TrimDisplay {
        Never = "0",
        /// For a moment after a change.
        AfterChange = "1",
        Always = "2",
    }
}

codes! {
    /// Whether the radio smooths the sticks and knobs.
    StickFilter {
        /// As the radio's own settings say.
        Radio = "GLOBAL",
        Off = "OFF",
        On = "ON",
    }
}

/// The trims in the order of their numbers in `thrTrimSw`.
const THROTTLE_TRIMS: [Stick; 4] = [
    Stick::Throttle,
    Stick::Elevator,
    Stick::Rudder,
    Stick::Aileron,
];

/// Change it with [`Model::edit_setup`](crate::Model::edit_setup).
///
/// Some settings are `None` if the file has something that this library doesn't
/// know.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelSetup {
    pub name: String,
    /// The file in the card's `IMAGES`, or empty. Radios with colour want its
    /// extension too. See [`FileKind::Picture`].
    pub picture: String,
    /// The labels that the radio's list of models has it under, in the order of
    /// the file. See [`ModelList`](crate::ModelList).
    pub labels: Vec<String>,
    pub trim_step: Option<TrimStep>,
    pub trim_display: Option<TrimDisplay>,
    /// Whether trims can go up to 512 instead of 128.
    pub extended_trims: bool,
    /// Whether the throttle stick works the other way round.
    pub throttle_reversed: bool,
    /// What counts as the throttle for timers and the check before flight.
    pub throttle_source: Source,
    /// Whether the trim of `throttle_trim` only moves the idle end of its stick.
    pub trims_idle_only: bool,
    /// The stick whose trim `trims_idle_only` is for, normally the throttle. Each
    /// trim stays with its stick. To trim the throttle with the elevator's trim,
    /// their inputs have to take each other's trim as well.
    pub throttle_trim: Option<Stick>,
    pub stick_filter: Option<StickFilter>,
    /// The sticks and knobs that beep as they pass the middle, of those that the
    /// radio has.
    pub center_beeps: Vec<SourceKind>,
}

/// The whole of each setting that a [`ModelSetup`] is read from.
pub(crate) type ReadSetting<'a> = &'a dyn Fn(&SectionKind, &[&str]) -> String;

impl ModelSetup {
    pub(crate) fn read(
        get: ReadSetting,
        labels: Vec<String>,
        extended_trims: bool,
        radio: &RadioType,
    ) -> ModelSetup {
        let or_zero = |kind| match get(kind, &[]) {
            text if text.is_empty() => "0".to_owned(),
            text => text,
        };
        let is_on = |kind| get(kind, &[]).parse() == Ok(1);
        let beeps = get(&CENTER_BEEPS, &[]).parse().unwrap_or(0_u32);
        ModelSetup {
            name: get(&HEADER, &["name"]),
            // Older files fill a short name up with these.
            picture: get(&HEADER, &["bitmap"]).trim_end_matches('\0').to_owned(),
            labels,
            trim_step: TrimStep::parse(&or_zero(&TRIM_STEP)),
            trim_display: TrimDisplay::parse(&or_zero(&TRIM_DISPLAY)),
            extended_trims,
            throttle_reversed: is_on(&THROTTLE_REVERSED),
            throttle_source: match get(&THROTTLE_SOURCE, &[]) {
                text if text.is_empty() => SourceKind::Stick(radio.throttle()).into(),
                text => Source::parse(&text),
            },
            trims_idle_only: is_on(&IDLE_TRIM),
            throttle_trim: (or_zero(&THROTTLE_TRIM).parse().ok())
                .and_then(|number: usize| THROTTLE_TRIMS.get(number).copied()),
            stick_filter: match get(&STICK_FILTER, &[]).as_str() {
                "" => Some(StickFilter::Radio),
                text => StickFilter::parse(text),
            },
            center_beeps: beeping(radio)
                .filter(|(_, bit)| beeps & bit != 0)
                .map(|(control, _)| control)
                .collect(),
        }
    }
}

/// The controls that can beep in the middle, each with its bit in the file.
fn beeping(radio: &RadioType) -> impl Iterator<Item = (SourceKind, u32)> {
    let sticks = radio.sticks.iter().copied().map(SourceKind::Stick);
    let knobs = radio.knobs.iter().map(|place| SourceKind::Knob(place.knob));
    let bits = (0..u32::BITS).map(|bit| 1 << bit);
    sticks.chain(knobs).zip(bits)
}

/// The sources that can count as the throttle: the stick, the knobs and the
/// channels.
pub fn throttle_source_choices(hardware: &Hardware) -> Vec<Source> {
    let knobs = hardware
        .knobs()
        .map(|(_, place)| SourceKind::Knob(place.knob));
    ([SourceKind::Stick(hardware.radio.throttle())].into_iter())
        .chain(knobs)
        .chain((0..32).map(SourceKind::Channel))
        .map(Source::from)
        .collect()
}

/// One change to a model's setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupEdit {
    /// Up to [`RadioType::model_name_bytes`] letters.
    Name(String),
    /// One of the names in the card's [`FileList`](crate::FileList), or empty for
    /// none. Fails if [`RadioType::has_model_pictures`] says no.
    Picture(String),
    /// Whether the model has a label. The radio adds one that it doesn't know
    /// yet to its list. Fails if [`label_fits`](crate::label_fits) says no. Check
    /// a name that a person typed with [`LabelLanguage`](crate::LabelLanguage).
    Label(String, bool),
    /// All of the model's labels.
    Labels(Vec<String>),
    TrimStep(TrimStep),
    TrimDisplay(TrimDisplay),
    /// Changes [`Part::FlightModes`](crate::Part::FlightModes), which the trims
    /// belong to. Trims that are already beyond 128 stay as they are.
    ExtendedTrims(bool),
    ThrottleReversed(bool),
    /// One of [`throttle_source_choices`].
    ThrottleSource(Source),
    TrimsIdleOnly(bool),
    ThrottleTrim(Stick),
    StickFilter(StickFilter),
    /// Whether a stick or knob beeps as it passes the middle.
    CenterBeep(SourceKind, bool),
}

impl SetupEdit {
    /// Which setting to change and to what. `None` if it already means that.
    /// Labels and [`SetupEdit::ExtendedTrims`] aren't handled here.
    pub(crate) fn change(
        &self,
        get: ReadSetting,
        radio: &RadioType,
    ) -> Result<Option<Change>, Error> {
        let now = ModelSetup::read(get, Vec::new(), false, radio);
        let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
        let top = Vec::new();
        let (kind, path, value, same): (&'static SectionKind, _, _, _) = match self {
            SetupEdit::Name(name) => {
                let same = *name == now.name;
                if !same {
                    check_name(
                        name,
                        radio.model_name_bytes,
                        "a model's name is too long for the radio, or has something else than \
                         unaccented letters, digits and symbols",
                    )?;
                }
                (&HEADER, vec!["name".to_owned()], name.clone(), same)
            }
            SetupEdit::Picture(picture) => {
                let same = *picture == now.picture;
                let is_good = picture.is_empty() || FileKind::Picture.allows(picture, radio);
                if !same && !is_good {
                    return Err(Error::BadValue(match radio.has_model_pictures() {
                        false => "this radio doesn't show a model's picture",
                        true if radio.has_colour_screen => {
                            "a picture needs a name of up to 14 unaccented letters, digits and \
                             symbols, which ends in .png, .bmp, .jpg or .jpeg"
                        }
                        true => {
                            "a picture needs a name of up to 10 unaccented letters, digits and \
                             symbols, without .bmp at the end"
                        }
                    }));
                }
                (&HEADER, vec!["bitmap".to_owned()], picture.clone(), same)
            }
            SetupEdit::TrimStep(step) => {
                let same = Some(*step) == now.trim_step;
                (&TRIM_STEP, top, step.code().to_owned(), same)
            }
            SetupEdit::TrimDisplay(display) => {
                let same = Some(*display) == now.trim_display;
                (&TRIM_DISPLAY, top, display.code().to_owned(), same)
            }
            SetupEdit::Label(..) | SetupEdit::Labels(_) | SetupEdit::ExtendedTrims(_) => {
                return Ok(None);
            }
            SetupEdit::ThrottleReversed(on) => {
                let same = *on == now.throttle_reversed;
                (&THROTTLE_REVERSED, top, flag(*on), same)
            }
            SetupEdit::ThrottleSource(source) => {
                let same = *source == now.throttle_source;
                let is_good = !source.inverted
                    && match &source.kind {
                        SourceKind::Stick(stick) => *stick == radio.throttle(),
                        SourceKind::Knob(knob) => radio.knob(*knob).is_some(),
                        SourceKind::Channel(channel) => *channel < 32,
                        _ => false,
                    };
                if !same && !is_good {
                    return Err(Error::BadValue(
                        "only the throttle stick, a knob or a channel can count as the throttle",
                    ));
                }
                (&THROTTLE_SOURCE, top, source.to_string(), same)
            }
            SetupEdit::TrimsIdleOnly(on) => {
                (&IDLE_TRIM, top, flag(*on), *on == now.trims_idle_only)
            }
            SetupEdit::ThrottleTrim(stick) => {
                let number = THROTTLE_TRIMS.iter().position(|other| other == stick);
                let same = Some(*stick) == now.throttle_trim;
                (&THROTTLE_TRIM, top, number.unwrap_or(0).to_string(), same)
            }
            SetupEdit::StickFilter(filter) => {
                let same = Some(*filter) == now.stick_filter;
                (&STICK_FILTER, top, filter.code().to_owned(), same)
            }
            SetupEdit::CenterBeep(control, on) => {
                let (_, bit) = (beeping(radio).find(|(other, _)| other == control))
                    .ok_or(Error::BadValue("the radio doesn't have this stick or knob"))?;
                let bits = get(&CENTER_BEEPS, &[]).parse().unwrap_or(0_u32);
                let bits = if *on { bits | bit } else { bits & !bit };
                let same = now.center_beeps.contains(control) == *on;
                (&CENTER_BEEPS, top, bits.to_string(), same)
            }
        };
        Ok((!same).then_some((kind, path, value)))
    }
}

/// Whether `saved` has what the radio makes of a setting of the header when it
/// saves it without anyone having changed it.
pub(crate) fn is_header_after_saving(
    sent: &Section,
    saved: &Section,
    setting: &str,
    radio: &RadioType,
) -> bool {
    match setting {
        "name" => {
            let mut name = sent.get(&["name"]);
            shorten(&mut name, radio.model_name_bytes);
            name == saved.get(&["name"])
        }
        // Radios without colour leave these out, also if the file had them. The
        // others save only the labels that they have room for.
        "labels" | "bitmap" if !saved.entries().iter().any(|entry| entry == setting) => true,
        "bitmap" => {
            let mut picture = sent.get(&["bitmap"]);
            shorten(&mut picture, radio.picture_name_bytes());
            picture == saved.get(&["bitmap"])
        }
        "labels" => {
            let [sent, saved] = [sent, saved].map(|header| header.reader().bytes(&["labels"]));
            labels::read(&sent) == labels::read(&saved)
        }
        _ => false,
    }
}

/// The same for what counts as the throttle.
pub(crate) fn is_throttle_after_saving(sent: &Section, saved: &Section, radio: &RadioType) -> bool {
    Source::parse(&sent.get(&[])).support(radio) != Support::Available && saved.get(&[]) == "Thr"
}
