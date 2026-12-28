// SPDX-License-Identifier: GPL-3.0-or-later

//! Finds which things of two models belong together. The same telemetry sensor
//! often has another number in another model, and a logical switch that was added
//! at the start moves all the others.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use tx_workshop_model::Part;

use crate::item::{Item, ItemId, ItemKind, Key};

/// The setting that holds a thing's own name.
const NAME: &str = "name";
/// Numbers from here on stand for things that the other model doesn't have.
const UNMATCHED: u32 = 1000;

/// If all settings of two things are the same.
const ALL_ALIKE: u32 = 1000;
/// Two things with other numbers and no names must be this much alike.
const ALIKE: u32 = 650;
/// Decides between things that are nearly as much alike.
const SAME_NUMBER: u32 = 200;
/// An exact copy under another number is better than a similar thing with the
/// same number.
const IDENTICAL: u32 = SAME_NUMBER;
/// See [`Origin`]. It counts for more than all settings together.
const SAME_ORIGIN: u32 = 2 * ALL_ALIKE;
/// Decides between those with the same origin.
const SAME_SENDER: u32 = 100;
/// Counts for more than anything else.
const SAME_NAME: u32 = 2 * SAME_ORIGIN;

/// Something that stays when a person gives a thing another name: what the
/// receiver calls a sensor, or a script's file. The number says which of
/// several receivers sends it.
pub(crate) type Origin = (String, u8);

/// What a model has in all parts that can be read in both models.
#[derive(Clone, Debug, Default)]
pub(crate) struct Contents {
    pub parts: Vec<(Part, Vec<Item>)>,
    pub origins: BTreeMap<(ItemKind, u32), Origin>,
}

/// What tells which thing of the other model is the same one.
#[derive(Clone, Copy)]
struct Signs {
    name: bool,
    settings: bool,
    number: bool,
}

impl Signs {
    /// `None` for things that always go by their number. For a channel, for
    /// example, that is its place on the receiver.
    fn of(kind: ItemKind) -> Option<Signs> {
        let (name, settings, number) = match kind {
            ItemKind::Input
            | ItemKind::Curve
            | ItemKind::FlightMode
            | ItemKind::Timer
            | ItemKind::Script => (true, true, true),
            // What matters is their values, and those are with the flight modes.
            ItemKind::GlobalVariable => (true, false, true),
            // The number only says in which order the radio found them.
            ItemKind::Sensor => (true, true, false),
            ItemKind::LogicalSwitch | ItemKind::SpecialFunction | ItemKind::MainScreen => {
                (false, true, true)
            }
            _ => return None,
        };
        Some(Signs {
            name,
            settings,
            number,
        })
    }
}

/// Something that has to be found in the other model.
struct Thing<'a> {
    number: u32,
    name: String,
    origin: Option<&'a Origin>,
    is_used: bool,
    settings: Settings<'a>,
}

/// Those that aren't at their default, in order.
type Settings<'a> = Vec<(Key, &'a str)>;

impl<'a> Thing<'a> {
    fn all(kind: ItemKind, contents: &'a Contents) -> Vec<Thing<'a>> {
        // An input is known by its lines too.
        let is_line = |item: &Item| (kind, item.id.kind) == (ItemKind::Input, ItemKind::InputLine);
        let mut things: BTreeMap<u32, Thing> = BTreeMap::new();
        for item in contents.parts.iter().flat_map(|(_, items)| items) {
            if item.id.kind != kind && !is_line(item) {
                continue;
            }
            let number = item.id.number;
            if kind == ItemKind::Input && number == 0 {
                // Lines that belong to no input.
                continue;
            }
            let thing = things.entry(number).or_insert_with(|| Thing {
                number,
                name: String::new(),
                origin: contents.origins.get(&(kind, number)),
                is_used: false,
                settings: Vec::new(),
            });
            thing.is_used |= item.is_used;
            if item.id.kind == kind {
                thing.name = item.name.trim().to_lowercase();
                let own = settings(item).into_iter();
                thing
                    .settings
                    .extend(own.filter(|(key, _)| key.name != NAME));
            } else {
                thing.settings.extend(settings(item));
            }
            thing.settings.sort_unstable();
        }
        things.into_values().collect()
    }

    /// How sure it is that the other one is the same. `None` if nothing says so.
    fn score(&self, other: &Thing, kind: ItemKind, signs: Signs) -> Option<u32> {
        let same_number = self.number == other.number;
        // The radio uses FM0 if no other one is on.
        if kind == ItemKind::FlightMode && (self.number == 0 || other.number == 0) {
            return same_number.then_some(u32::MAX);
        }
        let alike = alike(&self.settings, &other.settings);
        let number = if same_number { SAME_NUMBER } else { 0 };
        let score = alike + number + if alike == ALL_ALIKE { IDENTICAL } else { 0 };
        let both_named = signs.name && !self.name.is_empty() && !other.name.is_empty();
        let has_same_name = both_named && self.name == other.name;
        let origins = self.origin.zip(other.origin);
        let origin = origins.filter(|(own, other)| own.0 == other.0);
        if has_same_name || origin.is_some() {
            let name = if has_same_name { SAME_NAME } else { 0 };
            let origin = origin.map_or(0, |(own, other)| match own.1 == other.1 {
                true => SAME_ORIGIN + SAME_SENDER,
                false => SAME_ORIGIN,
            });
            return Some(name + origin + score);
        }
        if signs.number && same_number {
            return Some(score);
        }
        let can_tell = signs.settings && !both_named && self.is_used && other.is_used;
        (can_tell && alike >= ALIKE).then_some(score)
    }
}

fn settings(item: &Item) -> Settings<'_> {
    let changed = (item.settings.iter()).filter(|own| !own.is_default && !own.is_stored);
    let mut settings: Settings = changed.map(|own| (own.key, own.value.as_str())).collect();
    settings.sort_unstable();
    settings
}

/// From 0 to [`ALL_ALIKE`]. Both must be in order.
fn alike(first: &Settings, second: &Settings) -> u32 {
    let total = first.len() + second.len();
    let (mut a, mut b, mut same) = (0, 0, 0);
    while let (Some(x), Some(y)) = (first.get(a), second.get(b)) {
        same += u32::from(x == y);
        a += usize::from(x <= y);
        b += usize::from(y <= x);
    }
    match total {
        0 => ALL_ALIKE,
        total => 2 * same * ALL_ALIKE / total as u32,
    }
}

/// Things that do nothing are all the same, so it doesn't matter that something
/// else moved to their number.
fn pair_unused(pairs: &mut BTreeMap<u32, u32>, first: &[Thing], second: &[Thing]) {
    let paired: BTreeSet<_> = pairs.values().copied().collect();
    let first = first.iter().filter(|thing| !paired.contains(&thing.number));
    let second = second
        .iter()
        .filter(|thing| !pairs.contains_key(&thing.number));
    let unused = |thing: &&Thing| !thing.is_used && thing.settings.is_empty();
    let numbers = (first.filter(unused).map(|thing| thing.number))
        .zip(second.filter(unused).map(|thing| thing.number));
    let new: Vec<_> = numbers.map(|(first, second)| (second, first)).collect();
    pairs.extend(new);
}

/// Takes the pairs with the highest scores first, and everything only once.
fn best_pairs(mut candidates: Vec<(u32, u32, u32)>) -> BTreeMap<u32, u32> {
    // The same whichever model is the first one.
    candidates.sort_by_key(|(score, a, b)| (Reverse(*score), a.abs_diff(*b), *a.min(b), *a));
    let mut firsts = BTreeSet::new();
    let mut pairs = BTreeMap::new();
    for (_, first, second) in candidates {
        if !firsts.contains(&first) && !pairs.contains_key(&second) {
            firsts.insert(first);
            pairs.insert(second, first);
        }
    }
    pairs
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Matched {
    /// Every number in the first model and in the second.
    first: BTreeSet<u32>,
    second: BTreeSet<u32>,
    /// By the number in the second model, the one in the first.
    pairs: BTreeMap<u32, u32>,
}

/// Which things have which numbers in the two models.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Matches(BTreeMap<ItemKind, Matched>);

impl Matches {
    pub fn find(first: &Contents, second: &Contents) -> Matches {
        let items = [first, second].into_iter().flat_map(|side| &side.parts);
        let kinds: BTreeSet<ItemKind> = items
            .flat_map(|(_, items)| items.iter().map(|item| item.id.kind))
            .collect();
        let matched = kinds.into_iter().filter_map(|kind| {
            let signs = Signs::of(kind)?;
            let (first, second) = (Thing::all(kind, first), Thing::all(kind, second));
            let candidates = first.iter().flat_map(|a| {
                second.iter().filter_map(move |b| {
                    let score = a.score(b, kind, signs)?;
                    Some((score, a.number, b.number))
                })
            });
            let numbers = |things: &[Thing]| things.iter().map(|thing| thing.number).collect();
            let mut pairs = best_pairs(candidates.collect());
            if signs.number && kind != ItemKind::Input {
                pair_unused(&mut pairs, &first, &second);
            }
            let matched = Matched {
                pairs,
                first: numbers(&first),
                second: numbers(&second),
            };
            Some((kind, matched))
        });
        Matches(matched.collect())
    }

    /// The number in the first model of something that has `number` in the
    /// second. From [`UNMATCHED`] on if the first model doesn't have it.
    pub fn renumber(&self, kind: ItemKind, number: u32) -> u32 {
        let Some(matched) = self.0.get(&kind) else {
            return number;
        };
        match matched.pairs.get(&number) {
            Some(first) => *first,
            // Then it is missing in both, as far as anyone can tell.
            None if !matched.first.contains(&number) && !matched.second.contains(&number) => number,
            None => UNMATCHED + number,
        }
    }

    /// What [`Matches::renumber`] changes.
    pub fn changes(&self) -> Vec<(ItemKind, u32, u32)> {
        let numbers = self.0.iter().flat_map(|(kind, matched)| {
            let all = matched.first.union(&matched.second);
            all.map(|number| (*kind, *number, self.renumber(*kind, *number)))
        });
        numbers.filter(|(_, old, new)| old != new).collect()
    }

    /// Whether everything that is in both models has the same number.
    pub fn is_plain(&self) -> bool {
        let mut pairs = self.0.values().flat_map(|matched| &matched.pairs);
        pairs.all(|(second, first)| first == second)
    }

    /// For every item of the second model, the place in `first` of the one that
    /// it belongs to.
    pub fn partners(&self, first: &[Item], second: &[Item]) -> Vec<Option<usize>> {
        let places: BTreeMap<ItemId, usize> = (first.iter().enumerate())
            .map(|(place, item)| (item.id, place))
            .collect();
        let mut groups = BTreeMap::new();
        let partners = second.iter().map(|item| {
            let ItemId { kind, number, line } = item.id;
            let own = self.renumber(kind, number);
            match kind {
                // Lines count from the top of their channel or input.
                ItemKind::Mix | ItemKind::InputLine => {
                    let number = match kind {
                        ItemKind::InputLine => self.renumber(ItemKind::Input, number),
                        _ => own,
                    };
                    let pairs = groups.entry((kind, item.id.number)).or_insert_with(|| {
                        let theirs = lines(second, kind, item.id.number);
                        match_lines(&lines(first, kind, number), &theirs)
                    });
                    let line = *pairs.get(&line)?;
                    places.get(&ItemId { kind, number, line }).copied()
                }
                // Another radio can have another one with this number.
                ItemKind::Button => (first.iter())
                    .position(|other| other.id.kind == kind && other.label == item.label),
                _ => {
                    let number = own;
                    places.get(&ItemId { kind, number, line }).copied()
                }
            }
        });
        partners.collect()
    }
}

fn lines(items: &[Item], kind: ItemKind, number: u32) -> Vec<&Item> {
    let own = items
        .iter()
        .filter(|item| (item.id.kind, item.id.number) == (kind, number));
    own.collect()
}

/// For each line that is in both, its place in the second model and in the first.
fn match_lines(first: &[&Item], second: &[&Item]) -> BTreeMap<u32, u32> {
    let candidates = first.iter().flat_map(|a| {
        let own = settings(a);
        second
            .iter()
            .map(move |b| (alike(&own, &settings(b)), a.id.line, b.id.line))
    });
    best_pairs(candidates.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Setting;

    /// Settings are written as `name value`, and one without a value is at its
    /// default.
    fn item(kind: ItemKind, number: u32, name: &str, settings: &[&'static str]) -> Item {
        let settings = settings.iter().map(|text| {
            let (key, value) = text.split_once(' ').unwrap_or((text, ""));
            Setting {
                key: Key {
                    name: key,
                    number: 0,
                },
                label: key.to_owned(),
                value: value.to_owned(),
                is_default: value.is_empty(),
                is_stored: false,
            }
        });
        Item {
            id: ItemId {
                kind,
                number,
                line: 0,
            },
            label: number.to_string(),
            name: name.to_owned(),
            is_used: !name.is_empty() || !settings.clone().all(|setting| setting.is_default),
            settings: settings.collect(),
        }
    }

    fn contents(items: Vec<Item>) -> Contents {
        Contents {
            parts: vec![(Part::Mixes, items)],
            origins: BTreeMap::new(),
        }
    }

    /// The pairs of numbers, that of the first model first.
    fn pairs(first: Vec<Item>, second: Vec<Item>) -> Vec<(u32, u32)> {
        let kind = first[0].id.kind;
        let [first, second] = [first, second].map(contents);
        let pairs = |first, second| {
            let matches = Matches::find(first, second);
            let pairs = matches.0[&kind].pairs.clone();
            pairs.into_iter().map(|(b, a)| (a, b))
        };
        let mut found: Vec<_> = pairs(&first, &second).collect();
        found.sort_unstable();
        // Nothing depends on which model is the first one.
        let mut turned: Vec<_> = pairs(&second, &first).map(|(a, b)| (b, a)).collect();
        turned.sort_unstable();
        assert_eq!(found, turned);
        found
    }

    #[test]
    fn a_name_counts_for_more_than_a_number() {
        let sensor = |number, name| item(ItemKind::Sensor, number, name, &["unit V"]);
        let first = vec![sensor(1, "RSSI"), sensor(2, "RxBt"), sensor(3, "Alt")];
        let second = vec![sensor(1, "RxBt"), sensor(2, "GPS"), sensor(5, "rssi")];
        assert_eq!(pairs(first, second), [(1, 5), (2, 1)]);
    }

    #[test]
    fn things_without_the_same_name_go_by_their_number() {
        let variable = |number, name| item(ItemKind::GlobalVariable, number, name, &[]);
        let first = vec![variable(1, "Rat"), variable(2, "Exp"), variable(3, "")];
        let second = vec![variable(1, "Flp"), variable(2, "Rat"), variable(3, "")];
        assert_eq!(pairs(first, second), [(1, 2), (3, 3)]);
        let first = vec![variable(1, "Rat"), variable(2, "Exp")];
        let second = vec![variable(1, "Flp"), variable(2, "Exp")];
        assert_eq!(pairs(first, second), [(1, 1), (2, 2)]);
    }

    #[test]
    fn finds_logical_switches_that_moved() {
        let switch = |number, settings| item(ItemKind::LogicalSwitch, number, "", settings);
        let base = [
            &["function a>x", "source I01", "number 50"][..],
            &["function AND", "first SA", "second SB"],
            &["function a>x", "source I02", "number 0"],
        ];
        let first = vec![
            switch(1, base[0]),
            switch(2, base[1]),
            switch(3, base[2]),
            switch(4, &[]),
            switch(5, &[]),
        ];
        let second = vec![
            switch(1, &["function OR", "first SC", "second SD"]),
            switch(2, &["function a>x", "source I01", "number 60"]),
            switch(3, base[1]),
            switch(4, base[2]),
            switch(5, &[]),
        ];
        let found = pairs(first, second);
        assert_eq!(found, [(1, 2), (2, 3), (3, 4), (5, 5)]);

        // One was copied, and the first of the two then changed.
        let old = [
            "function AND",
            "first SA",
            "second SB",
            "delay 1",
            "keeps Yes",
        ];
        let first = vec![switch(1, &old), switch(2, &[])];
        let second = vec![switch(1, &old[..4]), switch(2, &old)];
        assert_eq!(pairs(first, second), [(1, 2)]);
    }

    #[test]
    fn the_first_flight_mode_stays_the_first() {
        let mode = |number, name| item(ItemKind::FlightMode, number, name, &[]);
        let first = vec![mode(0, "Cruise"), mode(1, "Land"), mode(2, "")];
        let second = vec![mode(0, "Land"), mode(1, "Cruise"), mode(2, "Land")];
        assert_eq!(pairs(first, second), [(0, 0), (1, 2)]);
    }

    #[test]
    fn an_input_is_known_by_its_lines() {
        let name = |number, name| item(ItemKind::Input, number, name, &[]);
        let line = |number, settings| item(ItemKind::InputLine, number, "", settings);
        let first = vec![
            name(1, "Thr"),
            line(1, &["source Thr", "weight 90%"]),
            line(2, &["source Ail", "weight 80%"]),
        ];
        let second = vec![
            line(1, &["source Ail", "weight 80%"]),
            line(3, &["source Thr", "weight 90%"]),
        ];
        assert_eq!(pairs(first, second), [(1, 3), (2, 1)]);
    }

    #[test]
    fn numbers_that_only_one_model_has_stay_apart() {
        let sensor = |number, name| item(ItemKind::Sensor, number, name, &[]);
        let first = contents(vec![sensor(1, "RSSI"), sensor(2, "Alt")]);
        let second = contents(vec![sensor(1, "GPS"), sensor(3, "RSSI")]);
        let matches = Matches::find(&first, &second);
        let renumber = |number| matches.renumber(ItemKind::Sensor, number);
        assert_eq!([1, 2, 3, 4].map(renumber), [1001, 1002, 1, 4]);
        assert_eq!(matches.renumber(ItemKind::Output, 5), 5);
        assert!(!matches.is_plain());
        let changes = [(1, 1001), (2, 1002), (3, 1)];
        assert_eq!(
            matches.changes(),
            changes.map(|(old, new)| (ItemKind::Sensor, old, new))
        );
    }
}
