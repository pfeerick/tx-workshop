// SPDX-License-Identifier: GPL-3.0-or-later

//! The numbers that radios give their sources.
//!
//! A model file names its sources, except for those that a mixer script uses.
//! There the radio writes the source's place in its own list, which differs from
//! one type of radio and from one firmware version to another. The lists were
//! read off the simulators of all 49 radios.

use crate::names::{Reading, Source, SourceKind, SwitchLetter};
use crate::radios::RadioType;
use crate::script_file::SCRIPT_OUTPUTS;

/// Sources that this library doesn't offer: more trims than the radio has, and
/// the names of others by what they come after in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OtherSources {
    /// How many trims are in the list.
    pub trims: u8,
    pub after_knobs: &'static [&'static str],
    pub after_max: &'static [&'static str],
    pub after_switches: &'static [&'static str],
    pub after_battery: &'static [&'static str],
}

impl OtherSources {
    pub const NONE: OtherSources = OtherSources {
        trims: 6,
        after_knobs: &[],
        after_max: &[],
        after_switches: &[],
        after_battery: &[],
    };
    pub const EIGHT_TRIMS: OtherSources = OtherSources {
        trims: 8,
        ..OtherSources::NONE
    };
    pub const SPACE_MOUSE: OtherSources = OtherSources {
        after_knobs: &[
            "SPACEMOUSE_A",
            "SPACEMOUSE_B",
            "SPACEMOUSE_C",
            "SPACEMOUSE_D",
            "SPACEMOUSE_E",
            "SPACEMOUSE_F",
        ],
        ..OtherSources::EIGHT_TRIMS
    };
    pub const TILT_AND_SPACE_MOUSE: OtherSources = OtherSources {
        after_knobs: &[
            "TILT_X",
            "TILT_Y",
            "G_FORCE",
            "SPACEMOUSE_A",
            "SPACEMOUSE_B",
            "SPACEMOUSE_C",
            "SPACEMOUSE_D",
            "SPACEMOUSE_E",
            "SPACEMOUSE_F",
        ],
        ..OtherSources::NONE
    };
    /// Most of the newer radios with a colour screen.
    pub const NEWER: OtherSources = OtherSources {
        trims: 8,
        ..OtherSources::TILT_AND_SPACE_MOUSE
    };
}

/// The firmware version of the simulators that the lists come from.
const FIRMWARE: &str = "3.1.0";

/// Whether the numbers in a file from this firmware version are known.
pub(crate) fn has_known_numbers(firmware: &str) -> bool {
    firmware == FIRMWARE
}

const STICK_PLACES: usize = 4;
const SWITCH_PLACES: usize = 20;
/// Of the groups of buttons, GR1 to GR3 have a name.
const NAMED_GROUPS: u8 = 3;

/// The radio's sources from number 0 on. Some numbers belong to nothing.
fn sources(radio: &RadioType) -> Vec<Option<SourceKind>> {
    let mut list = vec![Some(SourceKind::None)];
    let mut add = |kinds: Vec<SourceKind>, places: usize| {
        let end = list.len() + places.max(kinds.len());
        list.extend(kinds.into_iter().map(Some));
        list.resize(end, None);
    };
    let unknown = |names: &[&str]| -> Vec<_> {
        (names
            .iter()
            .map(|name| SourceKind::Unknown((*name).to_owned())))
        .collect()
    };
    let others = &radio.other_sources;

    add((0..32).map(SourceKind::Input).collect(), 0);
    for script in 0..radio.mixer_scripts() {
        let output = |output| SourceKind::ScriptOutput { script, output };
        add((0..SCRIPT_OUTPUTS).map(output).collect(), 0);
    }
    let sticks = radio.sticks.iter().copied();
    add(sticks.map(SourceKind::Stick).collect(), STICK_PLACES);
    let knobs = radio.knobs.iter().map(|place| place.knob);
    let knob_places = if radio.has_colour_screen { 16 } else { 8 };
    add(knobs.map(SourceKind::Knob).collect(), knob_places);
    add(unknown(others.after_knobs), 0);
    add(vec![SourceKind::Min, SourceKind::Max], 0);
    add(unknown(others.after_max), 0);
    add((1..=3).map(SourceKind::Cyclic).collect(), 0);
    add((1..=others.trims).map(SourceKind::Trim).collect(), 0);

    let switches = SwitchLetter::ALL.into_iter();
    let switches = switches.filter(|letter| radio.has_switch(*letter));
    let switches = (switches.map(SourceKind::Switch))
        .chain((1..=radio.buttons).map(SourceKind::Button))
        .chain((1..=radio.flex_switches).map(SourceKind::FlexSwitch))
        .chain(unknown(others.after_switches));
    add(switches.collect(), SWITCH_PLACES);
    // A group for every two buttons.
    let groups = radio.button_count() / 2;
    let names = (1..=groups.min(NAMED_GROUPS)).map(|group| match group {
        1 => SourceKind::ButtonGroup,
        _ => SourceKind::Unknown(format!("GR{group}")),
    });
    add(names.collect(), groups.into());

    add((1..=64).map(SourceKind::LogicalSwitch).collect(), 0);
    add((0..16).map(SourceKind::Trainer).collect(), 0);
    add((0..32).map(SourceKind::Channel).collect(), 0);
    let variables = 0..radio.global_variables;
    add(variables.map(SourceKind::GlobalVariable).collect(), 0);
    add(vec![SourceKind::Battery], 0);
    add(unknown(others.after_battery), 0);
    add(vec![SourceKind::Clock], 0);
    add(unknown(&["TX_GPS"]), 0);
    add((1..=3).map(SourceKind::Timer).collect(), 0);
    let readings = [Reading::Now, Reading::Lowest, Reading::Highest];
    for sensor in 0..radio.sensors {
        let source = |reading| SourceKind::Telemetry { sensor, reading };
        add(readings.map(source).to_vec(), 0);
    }
    list
}

/// The source that a number stands for. One that belongs to nothing on this
/// radio becomes an unknown source, such as `#123`.
pub(crate) fn source_at(number: i16, radio: &RadioType) -> Source {
    let place = number.unsigned_abs();
    let kind = sources(radio).into_iter().nth(place.into()).flatten();
    Source {
        inverted: number < 0,
        kind: kind.unwrap_or_else(|| SourceKind::Unknown(format!("#{place}"))),
    }
}

/// The number of a source, or `None` if this radio doesn't have it.
pub(crate) fn number_of(source: &Source, radio: &RadioType) -> Option<i16> {
    let place = sources(radio)
        .iter()
        .position(|kind| kind.as_ref() == Some(&source.kind));
    let place = i16::try_from(place?).ok()?;
    Some(if source.inverted { -place } else { place })
}

/// What the radio takes an output for if it can't run so many scripts. It goes
/// by the number that the output would have.
pub(crate) fn misread_output(source: &Source, radio: &RadioType) -> Option<Source> {
    let SourceKind::ScriptOutput { script, output } = source.kind else {
        return None;
    };
    let first = number_of(
        &SourceKind::ScriptOutput {
            script: 0,
            output: 0,
        }
        .into(),
        radio,
    )?;
    let place = first + i16::from(script) * i16::from(SCRIPT_OUTPUTS) + i16::from(output);
    let number = if source.inverted { -place } else { place };
    Some(source_at(number, radio))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers of MIN, SA, the first logical switch and the first sensor, as
    /// each radio's simulator has them.
    const SEEN: [([i16; 4], &str); 17] = [
        ([116, 127, 150, 277], "t15"),
        ([116, 130, 153, 286], "tx16smk3"),
        (
            [116, 127, 147, 274],
            "f16 x10 x10express x12s t16 t18 tx16s",
        ),
        ([107, 120, 140, 267], "el18 nb4p nv14 pl18 pl18ev pl18u"),
        ([116, 129, 152, 285], "st16 t15h7 t15pro t22 gx10 gx15 tx15"),
        ([116, 127, 149, 282], "pa01"),
        ([113, 126, 149, 282], "v12 t18h7"),
        ([116, 129, 152, 287], "v15"),
        ([116, 129, 149, 276], "v16"),
        ([116, 129, 149, 282], "c14"),
        ([113, 126, 146, 279], "h17"),
        ([87, 98, 122, 249], "gx12"),
        (
            [87, 98, 118, 245],
            "x7access v14 v14lcd commando8 t12max t14 tpros boxer mt12 pocket tx12mk2 zorro",
        ),
        ([87, 98, 118, 251], "n14"),
        ([87, 98, 118, 245], "x9d+2019 x9e"),
        ([87, 98, 121, 248], "bumblebee tprov2"),
        ([87, 100, 123, 250], "t20 t20v2"),
    ];

    #[test]
    fn sources_have_the_numbers_of_each_radio() {
        let mut checked = 0;
        for (numbers, boards) in SEEN {
            for board in boards.split(' ') {
                let radio = (RadioType::ALL.iter()).find(|radio| radio.board == board);
                let radio = radio.unwrap();
                let names = ["MIN", "SA", "ls(1)", "tele(0)"];
                for (name, number) in names.into_iter().zip(numbers) {
                    let source = Source::parse(name);
                    assert_eq!(number_of(&source, radio), Some(number), "{board} {name}");
                    assert_eq!(source_at(number, radio), source, "{board} {number}");
                }
                // Each sensor has its value now, its lowest and its highest.
                let end = numbers[3] + 3 * i16::from(radio.sensors);
                assert_eq!(sources(radio).len(), end as usize, "{board}");
                checked += 1;
            }
        }
        assert_eq!(checked, RadioType::ALL.len());
    }

    #[test]
    fn some_numbers_and_sources_are_special() {
        let radio = &crate::T15;
        assert_eq!(source_at(0, radio), Source::NONE);
        assert_eq!(number_of(&Source::NONE, radio), Some(0));
        let inverted = Source::parse("!lua(1,0)");
        assert_eq!(number_of(&inverted, radio), Some(-39));
        assert_eq!(source_at(-39, radio), inverted);
        // After the last knob, and after everything.
        assert_eq!(source_at(100, radio), Source::parse("#100"));
        assert_eq!(source_at(i16::MIN, radio), Source::parse("!#32768"));
        assert_eq!(number_of(&Source::parse("SH"), radio), None);
        assert_eq!(number_of(&Source::parse("TX_GPS"), radio), Some(273));

        let misread = |name, radio| misread_output(&Source::parse(name), radio);
        assert_eq!(
            misread("lua(7,0)", &crate::GX12),
            Some(Source::parse("Rud"))
        );
        assert_eq!(
            misread("!lua(7,1)", &crate::GX12),
            Some(Source::parse("!Ele"))
        );
        assert_eq!(misread("Rud", radio), None);
    }
}
