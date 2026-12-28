// SPDX-License-Identifier: GPL-3.0-or-later

//! The first line of a log, which names its columns.

use std::ops::Range;

use crate::column::Kind;

const MODEL_STICKS: [&str; 4] = ["Rud", "Ele", "Thr", "Ail"];
/// Firmware 2.8 and 2.9 wrote the sticks in its own language. These are the
/// others, from Czech to Swedish as the specification has them.
const TRANSLATED_STICKS: [[&str; 4]; 8] = [
    ["Smě", "Výš", "Pln", "Kři"],
    ["Sid", "Høj", "Gas", "Kræ"],
    ["Dir", "Prf", "Gaz", "Ail"],
    ["Sei", "Höh", "Gas", "Que"],
    ["Dir", "Ele", "Mot", "Ale"],
    ["SK", "SW", "Gaz", "Lot"],
    ["Lem", "Pfd", "Mot", "Ail"],
    ["Rod", "Hjd", "Gas", "Ske"],
];
const CAR_STICKS: [&str; 2] = ["ST", "TH"];
const LOGICAL_SWITCHES: &str = "LSW";

/// The columns are always in this order: the date and time, the telemetry, the
/// controls, the logical switches, the channels and the battery. The radio
/// leaves out what it doesn't have.
pub struct Heading {
    pub names: Vec<Name>,
    /// How many columns the date and time take.
    pub telemetry_start: usize,
    /// Sticks, knobs and switches. Starts where it ends if there are none.
    pub controls: Range<usize>,
    /// How many of the controls are sticks and knobs.
    pub movable: usize,
    pub logical_switches: Option<usize>,
}

pub struct Name {
    /// As it is in the file, such as `RxBt(V)`.
    pub written: String,
    pub name: String,
    pub unit: String,
    pub kind: Kind,
}

impl Heading {
    /// `None` if this isn't a line of headings.
    pub fn parse(line: &str) -> Option<Heading> {
        // Unlike in the lines below it, quotes have no meaning here.
        let written: Vec<&str> = line.split(',').collect();
        let telemetry_start = match written[..] {
            ["Date", "Time", _, ..] => 2,
            ["Time", _, ..] => 1,
            _ => return None,
        };
        // Sensors come first and can have any name, so this looks from the end.
        let logical_switches = written.iter().rposition(|name| *name == LOGICAL_SWITCHES);
        let controls_end = logical_switches.unwrap_or(written.len());
        let before = &written[telemetry_start..controls_end.max(telemetry_start)];
        let find = |sticks: &[&str]| {
            let start = before.windows(sticks.len()).rposition(|w| w == sticks)?;
            Some((telemetry_start + start, sticks.len()))
        };
        let translated = || TRANSLATED_STICKS.iter().find_map(|sticks| find(sticks));
        let sticks = find(&MODEL_STICKS)
            .or_else(translated)
            .or_else(|| find(&CAR_STICKS));
        let (start, sticks) = sticks.unwrap_or((controls_end, 0));
        let after_sticks = &written[(start + sticks).min(controls_end)..controls_end];
        // SA is the first switch of every radio, unless someone gave it a name.
        let first_switch = after_sticks.iter().position(|name| *name == "SA");
        let known = || after_sticks.iter().take_while(|name| is_knob(name)).count();
        let knobs = first_switch.unwrap_or_else(known);
        let controls = start..controls_end;
        let kind = |index: usize, name: &str, unit: &str| match () {
            () if (start..start + sticks).contains(&index) => Kind::Stick,
            () if controls.contains(&index) && index < start + sticks + knobs => Kind::Knob,
            () if controls.contains(&index) => match numbered(name, "SW") {
                Some(_) => Kind::Button,
                None => Kind::Switch,
            },
            () if index < controls_end && logical_switches.is_some() => Kind::Telemetry,
            () => match numbered(name, "CH") {
                Some(number) if unit == "us" => Kind::Channel(number),
                _ if name == "TxBat" => Kind::Battery,
                _ => Kind::Telemetry,
            },
        };
        let names = written.iter().enumerate().map(|(index, written)| {
            let (name, unit) = split_unit(written);
            Name {
                written: (*written).to_owned(),
                name: name.to_owned(),
                unit: spelled_out(unit).to_owned(),
                kind: kind(index, name, unit),
            }
        });
        Some(Heading {
            names: names.collect(),
            telemetry_start,
            movable: sticks + knobs,
            logical_switches,
            controls,
        })
    }

    pub fn telemetry(&self) -> Range<usize> {
        self.telemetry_start..self.controls.start
    }

    /// How many columns there are from the logical switches on. Only their place
    /// from the end is certain, because sensors can come and go.
    pub fn tail(&self) -> Option<usize> {
        Some(self.names.len() - self.logical_switches?)
    }
}

/// `Bat%(%)` is `Bat%` in `%`.
fn split_unit(written: &str) -> (&str, &str) {
    let parts = written.strip_suffix(')').and_then(|w| w.rsplit_once('('));
    parts.unwrap_or((written, ""))
}

/// The radio shortens some units, and not the same way in every version and
/// language.
fn spelled_out(unit: &str) -> &str {
    match unit {
        "us" | "uS" => "µs",
        "mS" => "ms",
        "kmh" | "km/" => "km/h",
        "@" => "°",
        "@C" => "°C",
        "@F" => "°F",
        "f/s" => "ft/s",
        "fOz" => "fl oz",
        "mlm" => "ml/min",
        // Ukrainian firmware cuts a letter in half there.
        _ if unit.ends_with(char::REPLACEMENT_CHARACTER) => "kts",
        _ => unit,
    }
}

/// The number in a name such as `CH12`.
fn numbered(name: &str, letters: &str) -> Option<u8> {
    let digits = name.strip_prefix(letters)?;
    let is_number = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    is_number.then(|| digits.parse().ok())?
}

/// Knobs have the radio's names, also if a person gave them others. Firmware 2.8
/// and 2.9 used those that are printed on the radio, such as S1 or LS. Switches
/// can be called that too, so only the values tell then.
fn is_knob(name: &str) -> bool {
    let is_numbered = |letters| numbered(name, letters).is_some();
    is_numbered("P") || is_numbered("SL") || is_numbered("EXT") || matches!(name, "JSx" | "JSy")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_the_columns_into_kinds() {
        let line = "Date,Time,Rud,SA(V),LSW,Date,Alt(kmh),Rud,Ele,Thr,Ail,P1,SL2,JSx,SA,Arm,SW2,LSW,\
                    CH1(us),CH32(us),TxBat(V)";
        let heading = Heading::parse(line).unwrap();
        let kinds: Vec<Kind> = heading.names.iter().map(|name| name.kind).collect();
        assert_eq!(kinds[2..7], [Kind::Telemetry; 5]);
        assert_eq!(kinds[7..11], [Kind::Stick; 4]);
        assert_eq!(kinds[11..14], [Kind::Knob; 3]);
        assert_eq!(kinds[14..17], [Kind::Switch, Kind::Switch, Kind::Button]);
        let tail = [Kind::Channel(1), Kind::Channel(32), Kind::Battery];
        assert_eq!(kinds[18..], tail);
        assert_eq!(
            (heading.telemetry(), heading.controls.clone()),
            (2..7, 7..17)
        );
        assert_eq!((heading.movable, heading.tail()), (7, Some(4)));
        let name = &heading.names[6];
        assert_eq!((&*name.name, &*name.unit), ("Alt", "km/h"));
    }

    #[test]
    fn reads_the_headings_of_cars_and_of_radios_without_a_clock() {
        let heading = Heading::parse("Time,ST,TH,P1,SA,LSW,CH1(us),TxBat(V)").unwrap();
        assert_eq!((heading.telemetry(), heading.controls), (1..1, 1..5));
        let odd = Heading::parse("Time,LSW").unwrap();
        assert_eq!((odd.telemetry(), odd.controls), (1..1, 1..1));
        for other in [
            "",
            "Time",
            "Date,Time",
            "Name,Time,RxBt(V)",
            "2026-12-28,05:41:07,1",
        ] {
            assert!(Heading::parse(other).is_none(), "{other}");
        }
    }

    #[test]
    fn reads_the_headings_of_older_firmware() {
        for sticks in TRANSLATED_STICKS {
            let line = format!(
                "Date,Time,RxBt(V),{},S1,6P,LS,Arm,LSW,CH1(us)",
                sticks.join(",")
            );
            let heading = Heading::parse(&line).unwrap();
            assert_eq!((heading.telemetry(), heading.controls), (2..3, 3..11));
            assert!(heading.names[3..7].iter().all(|n| n.kind == Kind::Stick));
        }
        let line = "Date,Time,Rud,Ele,Thr,Ail,S1,6P,LS,SA,SB,LSW,CH1(us)";
        let heading = Heading::parse(line).unwrap();
        assert_eq!(heading.movable, 7);
        assert_eq!(heading.names[8].kind, Kind::Knob);
        assert_eq!(heading.names[9].kind, Kind::Switch);
    }

    #[test]
    fn spells_out_units() {
        for (short, long) in [("km/", "km/h"), ("@C", "°C"), ("uS", "µs"), ("V", "V")] {
            assert_eq!(spelled_out(short), long);
        }
    }

    #[test]
    fn takes_only_the_last_brackets_for_the_unit() {
        assert_eq!(split_unit("(V)(V)"), ("(V)", "V"));
        assert_eq!(split_unit("U30()"), ("U30", ""));
        assert_eq!(split_unit("a)"), ("a)", ""));
        assert_eq!(split_unit("Sats"), ("Sats", ""));
    }
}
