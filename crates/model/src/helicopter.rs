// SPDX-License-Identifier: GPL-3.0-or-later

//! The mix for a helicopter's swashplate. Its results are the sources CYC1 to
//! CYC3, which need mixes of their own to reach a channel.

use std::ops::RangeInclusive;

use crate::codes::codes;
use crate::error::Error;
use crate::item::normal_number;
use crate::names::{Source, SourceKind, Support};
use crate::radios::RadioType;
use crate::section::{Layout, Section, SectionKind};

/// The ring's sizes in percent. 0 is no ring.
pub const SWASH_RINGS: RangeInclusive<i32> = 0..=100;
/// In percent. A negative weight turns the control around.
pub const SWASH_WEIGHTS: RangeInclusive<i32> = -100..=100;

pub(crate) const HELICOPTER_DATA: SectionKind = SectionKind {
    key: "swashR",
    layout: Layout::Settings,
    values: &[
        "type",
        "value",
        "collectiveSource",
        "aileronSource",
        "elevatorSource",
        "collectiveWeight",
        "aileronWeight",
        "elevatorWeight",
    ],
    nested: &[],
    texts: &[],
    amounts: &[],
    written_by_radio: &[],
    normal: |_, text| match text {
        "TYPE_NONE" | "NONE" => None,
        _ => normal_number(text),
    },
};

codes! {
    /// How the servos sit around the swashplate.
    Swashplate {
        /// There is no mix.
        Off = "TYPE_NONE",
        /// Three servos, 120 degrees apart, with one on the elevator's axis.
        Degrees120 = "TYPE_120",
        /// The same, with one on the ailerons' axis.
        Degrees120Turned = "TYPE_120X",
        /// Three servos, 140 degrees apart.
        Degrees140 = "TYPE_140",
        /// Three servos, 90 degrees apart.
        Degrees90 = "TYPE_90",
    }
}

/// What moves the swashplate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwashControl {
    Collective,
    Aileron,
    Elevator,
}

impl SwashControl {
    pub const ALL: [SwashControl; 3] = [
        SwashControl::Collective,
        SwashControl::Aileron,
        SwashControl::Elevator,
    ];

    /// The settings for its source and its weight.
    fn keys(self) -> [&'static str; 2] {
        match self {
            SwashControl::Collective => ["collectiveSource", "collectiveWeight"],
            SwashControl::Aileron => ["aileronSource", "aileronWeight"],
            SwashControl::Elevator => ["elevatorSource", "elevatorWeight"],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwashInput {
    pub control: SwashControl,
    /// May be no source.
    pub source: Source,
    /// In [`SWASH_WEIGHTS`].
    pub weight: i32,
}

/// Change it with [`Model::edit_helicopter`](crate::Model::edit_helicopter).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Helicopter {
    /// `None` if the file has one that this library doesn't know. The radio
    /// turns it off.
    pub swashplate: Option<Swashplate>,
    /// How far the elevator and the ailerons can go together, in
    /// [`SWASH_RINGS`].
    pub ring: i32,
    /// In the order of [`SwashControl::ALL`].
    pub inputs: [SwashInput; 3],
}

impl Helicopter {
    pub(crate) fn read(section: &Section) -> Helicopter {
        let reader = section.reader();
        let number = |key| reader.get(&[key]).parse().unwrap_or(0);
        Helicopter {
            swashplate: match reader.get(&["type"]).as_str() {
                "" => Some(Swashplate::Off),
                text => Swashplate::parse(text),
            },
            ring: number("value"),
            inputs: SwashControl::ALL.map(|control| {
                let [source, weight] = control.keys();
                SwashInput {
                    control,
                    source: match reader.get(&[source]) {
                        text if text.is_empty() => SourceKind::None.into(),
                        text => Source::parse(&text),
                    },
                    weight: number(weight),
                }
            }),
        }
    }

    /// Whether the radio forgets the rest of the settings when it saves the
    /// model: without a swashplate and a ring, it leaves them all out.
    pub fn is_forgotten(&self) -> bool {
        matches!(self.swashplate, None | Some(Swashplate::Off)) && self.ring == 0
    }

    /// The controls whose source the radio misreads, so warn about them. It
    /// would use another source, or none.
    pub fn misread_controls(&self, radio: &RadioType) -> Vec<SwashControl> {
        let inputs = self.inputs.iter();
        let misread = inputs.filter(|input| !takes(&input.source, radio));
        misread.map(|input| input.control).collect()
    }
}

/// How many channels a radio can take into the mix, from CH1 on. It has little
/// room to store this source, and takes a higher channel for an input. Even its
/// own page offers those. Measured in the simulators of all radios.
fn channels(radio: &RadioType) -> u8 {
    match radio.board {
        "tx16smk3" => 23,
        "gx10" | "gx15" | "st16" | "t15h7" | "t15pro" | "t22" | "tx15" | "v15" => 24,
        "t15" => 26,
        "c14" | "pa01" | "t18h7" | "v12" | "v16" => 27,
        "f16" | "t16" | "t18" | "tx16s" | "x10" | "x10express" | "x12s" => 29,
        "h17" => 30,
        _ => 32,
    }
}

/// Whether the radio really uses this source in the mix.
pub(crate) fn takes(source: &Source, radio: &RadioType) -> bool {
    !source.inverted
        && source.support(radio) == Support::Available
        && match source.kind {
            SourceKind::Channel(channel) => channel < channels(radio),
            SourceKind::GlobalVariable(_)
            | SourceKind::Timer(_)
            | SourceKind::Battery
            | SourceKind::Clock
            | SourceKind::Telemetry { .. } => false,
            _ => true,
        }
}

/// One change to the helicopter mix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelicopterEdit {
    /// Turning it on for the first time also sets the weights to 100%, or
    /// nothing would move.
    Swashplate(Swashplate),
    /// In [`SWASH_RINGS`].
    Ring(i32),
    /// One of
    /// [`Model::swash_source_choices`](crate::Model::swash_source_choices).
    Source(SwashControl, Source),
    /// In [`SWASH_WEIGHTS`].
    Weight(SwashControl, i32),
}

impl HelicopterEdit {
    pub(crate) fn apply(&self, section: &mut Section, radio: &RadioType) -> Result<(), Error> {
        if !radio.has_helicopter && *self != HelicopterEdit::Swashplate(Swashplate::Off) {
            return Err(Error::BadValue("this radio has no helicopter mix"));
        }
        let now = Helicopter::read(section);
        let input = |control| now.inputs.iter().find(|input| input.control == control);
        let (key, value) = match self {
            HelicopterEdit::Swashplate(swashplate) => {
                if now.swashplate == Some(*swashplate) {
                    return Ok(());
                }
                let is_new = section.entries().is_empty();
                section.set(&["type"], swashplate.code());
                if is_new {
                    for control in SwashControl::ALL {
                        let [source, weight] = control.keys();
                        section.set(&[source], "NONE");
                        section.set(&[weight], "100");
                    }
                }
                return Ok(());
            }
            HelicopterEdit::Ring(ring) => {
                if now.ring == *ring {
                    return Ok(());
                }
                if !SWASH_RINGS.contains(ring) {
                    return Err(Error::BadValue("the ring must be from 0 to 100"));
                }
                ("value", ring.to_string())
            }
            HelicopterEdit::Source(control, source) => {
                if input(*control).is_some_and(|input| input.source == *source) {
                    return Ok(());
                }
                if !takes(source, radio) {
                    return Err(Error::BadValue(
                        "the radio can't use this source in its helicopter mix",
                    ));
                }
                (control.keys()[0], source.to_string())
            }
            HelicopterEdit::Weight(control, weight) => {
                if input(*control).is_some_and(|input| input.weight == *weight) {
                    return Ok(());
                }
                if !SWASH_WEIGHTS.contains(weight) {
                    return Err(Error::BadValue("a weight must be from -100 to 100"));
                }
                (control.keys()[1], weight.to_string())
            }
        };
        section.set(&[key], &value);
        Ok(())
    }
}

/// Whether `saved` has what the radio makes of a setting when it saves it
/// without anyone having changed it.
pub(crate) fn is_after_saving(
    sent: &Section,
    saved: &Section,
    setting: &str,
    radio: &RadioType,
) -> bool {
    let given = Helicopter::read(sent);
    if given.is_forgotten() {
        return Helicopter::read(saved).is_forgotten();
    }
    if setting == "type" {
        let now = Helicopter::read(saved).swashplate;
        return given.swashplate.is_none() && now == Some(Swashplate::Off);
    }
    if setting == "value" {
        return !SWASH_RINGS.contains(&given.ring);
    }
    given.inputs.iter().any(|input| {
        let [source, weight] = input.control.keys();
        (setting == source && !takes(&input.source, radio))
            || (setting == weight && !SWASH_WEIGHTS.contains(&input.weight))
    })
}
