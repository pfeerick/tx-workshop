// SPDX-License-Identifier: GPL-3.0-or-later

//! Compares two models, which can be from different cards and radios.

use std::collections::BTreeMap;
use std::sync::Arc;

use tx_workshop_model::{
    Hardware, Model, Part, PartProblem, RadioType, SensorKind, SourceNames, WidgetTypes,
};

use crate::item::{Item, ItemId, ItemKind, Key, Setting};
use crate::matches::{Contents, Matches, Origin};
use crate::{Described, combination, telemetry};

/// What belongs to a thing decides what it is matched with, and the other way
/// round, so that takes a few rounds.
const MOST_ROUNDS: usize = 8;

/// What the first line of a channel is in the words to compare. Then comes what
/// it would be further down.
const SETS: &str = "Sets, otherwise ";

/// One of the models to compare.
#[derive(Clone, Copy)]
pub struct ComparedModel<'a> {
    pub model: &'a Model,
    /// The names in the settings of the model's radio.
    pub names: &'a SourceNames,
    pub hardware: &'a Hardware,
    /// Those on the model's card. `None` for only the radio's own.
    pub widgets: Option<&'a WidgetTypes>,
}

/// Something of each model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Both<T> {
    pub first: T,
    pub second: T,
}

impl<T> Both<T> {
    fn map<U>(self, mut change: impl FnMut(T) -> U) -> Both<U> {
        Both {
            first: change(self.first),
            second: change(self.second),
        }
    }
}

/// How two models differ.
///
/// Things that have a name are compared with the one of the same name in the
/// other model, and logical switches and special functions with the one that is
/// most like it. Everything else goes by its number. So a mix that uses the
/// sensor `RxBt` in both models is the same, whatever number that sensor has.
///
/// This is about the models and not about their cards. It doesn't say if a card
/// lacks a script that the other one has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelComparison {
    /// Every part, in the order of [`Part::ALL`].
    pub parts: Vec<ComparedPart>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparedPart {
    pub part: Part,
    /// Why the part can't be read. If either model has a problem, there are no
    /// items.
    pub problems: Both<Option<PartProblem>>,
    /// Everything that at least one of the models uses, also what is the same.
    pub items: Vec<ComparedItem>,
    /// What else differs although the items don't, as the files call it, such
    /// as `header.bitmap`. This is only known for models of the same radio in
    /// which everything has the same number.
    pub others: Vec<String>,
}

/// A mix, a channel, a sensor and so on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparedItem {
    /// `None` if a model doesn't have it.
    pub names: Both<Option<ItemName>>,
    pub outcome: Outcome,
    pub place: Place,
    /// All of its settings, also those that are the same.
    pub settings: Vec<ComparedSetting>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemName {
    pub id: ItemId,
    /// Such as `CH1`.
    pub label: String,
    /// The one that the person gave it. Can be empty.
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Same,
    Changed,
    /// Only one of the models has it.
    Missing,
    /// Only one of the radios can have it. This leaves out what is as in a new
    /// model.
    NotOnRadio,
}

/// Where a thing is among the others of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Same,
    /// It has another number, which changes nothing in what the radio does.
    OtherNumber,
    /// It comes before or after other ones than in the other model. That can
    /// change what the radio does.
    OtherOrder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparedSetting {
    pub key: Key,
    pub label: String,
    /// `None` if there is no such setting, for example because a logical switch
    /// has another function or the radio lacks the control.
    pub values: Both<Option<Value>>,
    /// The texts of the values can be the same even so. `L01`, for example, can
    /// be another logical switch in the other model.
    pub differs: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub text: String,
    pub is_default: bool,
}

impl ModelComparison {
    /// This can take some milliseconds.
    pub fn new(first: ComparedModel, second: ComparedModel) -> ModelComparison {
        let models = Both { first, second };
        let problems = |part| models.map(|own| own.model.problem(part));
        // A part that can't be read looks empty, which says nothing about it.
        let readable = |part: &Part| problems(*part) == Both::default();
        let readable: Vec<_> = Part::ALL.into_iter().filter(readable).collect();
        let sides = Both {
            first: Side::new(first, second),
            second: Side::new(second, first),
        };
        let same = |_, number| number;
        let own = sides.first.contents(&same, &readable);
        let mut other = sides.second.contents(&same, &readable);
        let mut matches = Matches::default();
        for _ in 0..MOST_ROUNDS {
            let found = Matches::find(&own, &other);
            let is_known = found.changes() == matches.changes();
            matches = found;
            if is_known {
                break;
            }
            let renumber = |kind, number| matches.renumber(kind, number);
            other = sides.second.contents(&renumber, &readable);
        }
        let shown = Both {
            first: sides.first.shown(),
            second: sides.second.shown(),
        };
        let radios = models.map(|own| own.hardware.radio);
        let has_one_numbering = radios.first == radios.second && matches.is_plain();
        let mut neutral: BTreeMap<_, _> = (own.parts.into_iter().zip(other.parts))
            .map(|((part, first), (_, second))| (part as usize, Both { first, second }))
            .collect();
        let parts = Part::ALL.into_iter().map(|part| {
            let mut compared = ComparedPart {
                part,
                problems: problems(part),
                items: Vec::new(),
                others: Vec::new(),
            };
            let Some(neutral) = neutral.remove(&(part as usize)) else {
                return compared;
            };
            let partners = matches.partners(&neutral.first, &neutral.second);
            let entries = |shown: &Described, neutral: Vec<Item>| -> Vec<Entry> {
                shown.items(part).into_iter().zip(neutral).collect()
            };
            let items = Both {
                first: entries(&shown.first, neutral.first),
                second: entries(&shown.second, neutral.second),
            };
            compared.items = compare_items(items, &partners, radios);
            if has_one_numbering && !compared.items.iter().any(ComparedItem::differs) {
                compared.others = first.model.different_settings(part, second.model);
                compared.others.retain(|setting| !is_known(setting));
            }
            compared
        });
        ModelComparison {
            parts: parts.collect(),
        }
    }

    /// How many things differ. See [`ComparedPart::count`].
    pub fn count(&self) -> usize {
        self.parts.iter().map(ComparedPart::count).sum()
    }
}

/// Settings that differ in most models, and that nobody chose.
fn is_known(setting: &str) -> bool {
    let path: Vec<_> = setting.split('.').collect();
    match path[..] {
        // The receiver's number is with the module, if that has one.
        ["header", "modelId", ..] => true,
        // What the receiver calls a sensor.
        ["telemetrySensors", _, "id1" | "subId", ..] => true,
        ["telemetrySensors", _, "id2", "instance"] => true,
        _ => false,
    }
}

impl ComparedPart {
    /// How many things differ, as [`ComparedItem::differs`] says. This leaves out
    /// those that are only there because of something else that differs, such as
    /// where each channel goes if only one model has a failsafe of its own.
    pub fn count(&self) -> usize {
        let differing = self.items.iter().filter(|item| item.differs());
        differing.filter(|item| !self.follows(item)).count()
    }

    fn follows(&self, item: &ComparedItem) -> bool {
        let own = item.ids();
        let Some(id) = own.first.xor(own.second) else {
            return false;
        };
        match id.kind {
            ItemKind::Failsafe | ItemKind::UsbChannel | ItemKind::ButtonGroup => true,
            // The input's lines are missing too, if it has any.
            ItemKind::Input => self.items.iter().any(|line| {
                let line = line.ids();
                let line = match own.first {
                    Some(_) => line.first,
                    None => line.second,
                };
                line.is_some_and(|line| {
                    (line.kind, line.number) == (ItemKind::InputLine, id.number)
                })
            }),
            _ => false,
        }
    }
}

impl ComparedItem {
    /// `false` if only its number is another one.
    pub fn differs(&self) -> bool {
        self.outcome != Outcome::Same || self.place == Place::OtherOrder
    }

    fn ids(&self) -> Both<Option<ItemId>> {
        let id = |name: &Option<ItemName>| name.as_ref().map(|name| name.id);
        Both {
            first: id(&self.names.first),
            second: id(&self.names.second),
        }
    }
}

/// One of the models, read with what is known of the scripts on both cards.
struct Side<'a> {
    own: ComparedModel<'a>,
    hardware: Hardware,
    widgets: Arc<WidgetTypes>,
}

impl<'a> Side<'a> {
    fn new(own: ComparedModel<'a>, other: ComparedModel) -> Side<'a> {
        let widgets = |of: ComparedModel| match of.widgets {
            Some(widgets) => widgets.clone(),
            None => WidgetTypes::built_in(of.hardware.radio),
        };
        Side {
            own,
            hardware: own.hardware.clone().with_scripts_of(other.hardware),
            widgets: Arc::new(widgets(own).with_types_of(&widgets(other))),
        }
    }

    fn shown(&self) -> Described {
        Described::new(self.own.model, self.own.names, &self.hardware)
            .with_widget_types(self.widgets.clone())
    }

    /// Everything in these parts in words to compare.
    fn contents(&self, renumber: &dyn Fn(ItemKind, u32) -> u32, parts: &[Part]) -> Contents {
        let described = Described::neutral(self.own.model, &self.hardware, renumber)
            .with_widget_types(self.widgets.clone());
        let items = |part: &Part| {
            let mut items = described.items(*part);
            if *part == Part::Mixes {
                for (item, line) in items.iter_mut().zip(&described.mixes) {
                    let mut settings = item.settings.iter_mut();
                    if line.first
                        && let Some(own) = settings.find(|own| own.key.name == "combine")
                    {
                        own.value = format!("{SETS}{}", combination(&line.mix.multiplex));
                    }
                }
            }
            (*part, items)
        };
        Contents {
            parts: parts.iter().map(items).collect(),
            origins: origins(&described).collect(),
        }
    }
}

fn origins(model: &Described) -> impl Iterator<Item = ((ItemKind, u32), Origin)> {
    let sensors = model.sensors.iter().filter_map(|sensor| {
        let origin = match sensor.kind {
            SensorKind::Received {
                id,
                sub_id,
                instance,
                ..
            } => (format!("{id} {sub_id}"), instance),
            SensorKind::Calculated(_) => (telemetry::value(sensor, model), 0),
            _ => return None,
        };
        Some(((ItemKind::Sensor, sensor.number.into()), origin))
    });
    let scripts = model
        .scripts
        .iter()
        .filter(|script| !script.file.is_empty());
    let scripts = scripts.map(|script| {
        let number = u32::from(script.number) + 1;
        let file = script.file.to_ascii_lowercase();
        ((ItemKind::Script, number), (file, 0))
    });
    sensors.chain(scripts)
}

/// An item with the words to show, and the same one with those to compare.
type Entry = (Item, Item);

/// `partners` has, for each of the second model's items, the place of the first
/// model's one.
fn compare_items(
    items: Both<Vec<Entry>>,
    partners: &[Option<usize>],
    radios: Both<&RadioType>,
) -> Vec<ComparedItem> {
    let can_have = |id: ItemId, items: &[Entry], radio: &RadioType| match id.kind {
        // These are listed only if there are any.
        ItemKind::Mix
        | ItemKind::Input
        | ItemKind::InputLine
        | ItemKind::Sensor
        | ItemKind::Failsafe
        | ItemKind::UsbChannel => true,
        ItemKind::ButtonGroup => radio.button_count() > 0,
        ItemKind::MainScreen | ItemKind::TopBar => radio.has_colour_screen,
        _ => items.iter().any(|(item, _)| item.id == id),
    };
    let rows = side_by_side(items.first.len(), partners).into_iter();
    let compared = rows.filter_map(|row| {
        let first = row.first.map(|place| &items.first[place]);
        let second = row.second.map(|place| &items.second[place]);
        let is_possible = match (first, second) {
            (Some(only), None) => can_have(only.0.id, &items.second, radios.second),
            (None, Some(only)) => can_have(only.0.id, &items.first, radios.first),
            _ => true,
        };
        let if_missing = match is_possible {
            true => Outcome::Missing,
            false => Outcome::NotOnRadio,
        };
        compare_item(first, second, if_missing, radios.first == radios.second)
    });
    let mut compared: Vec<_> = compared.collect();
    mark_places(&mut compared);
    compared
}

/// `None` if neither model uses it. `if_missing` is the outcome if one of them
/// doesn't.
fn compare_item(
    first: Option<&Entry>,
    second: Option<&Entry>,
    if_missing: Outcome,
    is_same_radio: bool,
) -> Option<ComparedItem> {
    let is_used = |entry: &&Entry| entry.0.is_used;
    // The radio always lists these, and most of them are empty.
    let can_be_empty = first.or(second).is_some_and(|(item, _)| {
        matches!(
            item.id.kind,
            ItemKind::Curve
                | ItemKind::LogicalSwitch
                | ItemKind::SpecialFunction
                | ItemKind::Timer
                | ItemKind::Script
                | ItemKind::MainScreen
                | ItemKind::TelemetryScreen
        )
    });
    let (first, second) = match (first, second) {
        (Some(a), Some(b)) if can_be_empty && a.0.is_used != b.0.is_used => {
            (Some(a).filter(is_used), Some(b).filter(is_used))
        }
        both => both,
    };
    let settings = compare_settings(first, second, is_same_radio);
    let differs = settings.iter().any(|setting| setting.differs);
    let is_in_use = first.filter(is_used).or(second.filter(is_used)).is_some();
    // Every model has the buttons of its radio, for example.
    if !differs && (!is_in_use || if_missing == Outcome::NotOnRadio) {
        return None;
    }
    let name = |entry: Option<&Entry>| {
        entry.map(|(item, _)| ItemName {
            id: item.id,
            label: item.label.clone(),
            name: item.name.clone(),
        })
    };
    Some(ComparedItem {
        outcome: match (first, second) {
            (Some(_), Some(_)) if differs => Outcome::Changed,
            (Some(_), Some(_)) => Outcome::Same,
            _ => if_missing,
        },
        names: Both {
            first: name(first),
            second: name(second),
        },
        place: Place::Same,
        settings,
    })
}

/// A setting with the words to show, and the same one with those to compare.
type SettingEntry<'a> = (&'a Setting, &'a Setting);

/// Without what only the radio writes.
fn settings(entry: Option<&Entry>) -> Vec<SettingEntry<'_>> {
    let Some((shown, neutral)) = entry else {
        return Vec::new();
    };
    let both = shown.settings.iter().zip(&neutral.settings);
    both.filter(|(shown, _)| !shown.is_stored).collect()
}

fn compare_settings(
    first: Option<&Entry>,
    second: Option<&Entry>,
    is_same_radio: bool,
) -> Vec<ComparedSetting> {
    let (first, second) = (settings(first), settings(second));
    let is_partner = |(_, own): &SettingEntry, (_, other): &SettingEntry| {
        match own.key.name {
            // Radios have other knobs and trims with the same number.
            "knob" | "trim" => own.key.name == other.key.name && own.label == other.label,
            _ => own.key == other.key,
        }
    };
    let partners: Vec<_> = (second.iter())
        .map(|own| first.iter().position(|other| is_partner(own, other)))
        .collect();
    let rows = side_by_side(first.len(), &partners).into_iter();
    rows.filter_map(|row| {
        let first = row.first.map(|place| first[place]);
        let second = row.second.map(|place| second[place]);
        let (any, _) = first.or(second)?;
        let value = |(setting, _): SettingEntry| Value {
            text: setting.value.clone(),
            is_default: setting.is_default,
        };
        Some(ComparedSetting {
            key: any.key,
            label: any.label.clone(),
            differs: match (first, second) {
                (Some((_, first)), Some((_, second))) => {
                    // The usual source for the throttle has two names, for example.
                    let is_usual = !is_same_radio && first.is_default && second.is_default;
                    !is_usual && !is_same(&first.value, &second.value)
                }
                _ => !any.is_default,
            },
            values: Both {
                first: first.map(value),
                second: second.map(value),
            },
        })
    })
    .collect()
}

/// How the first line of a channel would combine makes no difference. If the
/// line is the first one in only one of the models, the file still has the same.
fn is_same(first: &str, second: &str) -> bool {
    match (first.strip_prefix(SETS), second.strip_prefix(SETS)) {
        (Some(_), Some(_)) => true,
        (first_line, second_line) => first_line.unwrap_or(first) == second_line.unwrap_or(second),
    }
}
/// Puts what only the second side has after what comes before it there.
/// `partners` has the place in the first list for everything in the second.
fn side_by_side(first: usize, partners: &[Option<usize>]) -> Vec<Both<Option<usize>>> {
    let only_first = |place| Both {
        first: Some(place),
        second: None,
    };
    let mut rows: Vec<_> = (0..first).map(only_first).collect();
    let mut next = 0;
    for (place, partner) in partners.iter().enumerate() {
        let row = match partner {
            Some(partner) => rows.iter().position(|row| row.first == Some(*partner)),
            None => None,
        };
        let row = row.unwrap_or_else(|| {
            rows.insert(next, Both::default());
            next
        });
        rows[row].second = Some(place);
        next = row + 1;
    }
    rows
}

/// Finds what has another number, and what comes in another order.
fn mark_places(items: &mut [ComparedItem]) {
    // By what the order counts in.
    let mut groups: BTreeMap<_, Vec<(ItemId, ItemId, usize)>> = BTreeMap::new();
    for (place, item) in items.iter_mut().enumerate() {
        let ids = item.ids();
        let Some((first, second)) = ids.first.zip(ids.second) else {
            continue;
        };
        if first.number != second.number && first.kind != ItemKind::InputLine {
            item.place = Place::OtherNumber;
        }
        let group = match first.kind {
            ItemKind::Mix | ItemKind::InputLine => (first.kind, first.number),
            // The first flight mode that is on counts, and the last special
            // function. The screens follow each other.
            ItemKind::FlightMode | ItemKind::SpecialFunction | ItemKind::MainScreen => {
                (first.kind, 0)
            }
            _ => continue,
        };
        let group = groups.entry(group).or_default();
        group.push((first, second, place));
    }
    for mut group in groups.into_values() {
        group.sort_unstable();
        let seconds = group.iter().map(|(_, second, place)| {
            let is_same = items[*place].outcome == Outcome::Same;
            (*second, is_same)
        });
        let moved = out_of_order(&seconds.collect::<Vec<_>>());
        for ((.., place), moved) in group.into_iter().zip(moved) {
            if moved {
                items[place].place = Place::OtherOrder;
            }
        }
    }
}

/// The fewest that have to move to put the others in order. If there is a
/// choice, those that are to stay do.
fn out_of_order<T: Ord>(list: &[(T, bool)]) -> Vec<bool> {
    // The best row that is in order, up to each place: how many there are, how
    // many of those are to stay, and which one comes before.
    let mut best: Vec<(usize, usize, Option<usize>)> = Vec::new();
    for (place, (own, stays)) in list.iter().enumerate() {
        let before = (0..place).filter(|before| list[*before].0 < *own);
        let before = before.max_by_key(|before| (best[*before].0, best[*before].1));
        let (count, staying) = before.map_or((0, 0), |before| (best[before].0, best[before].1));
        best.push((count + 1, staying + usize::from(*stays), before));
    }
    let mut moved = vec![true; list.len()];
    let mut next = (0..list.len()).max_by_key(|place| (best[*place].0, best[*place].1));
    while let Some(place) = next {
        moved[place] = false;
        next = best[place].2;
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_as_few_as_possible() {
        let moved = |list: &[u8], stay: &[u8]| -> Vec<u8> {
            let marked: Vec<_> = list.iter().map(|own| (*own, stay.contains(own))).collect();
            let moved = list.iter().zip(out_of_order(&marked));
            moved
                .filter(|(_, moved)| *moved)
                .map(|own| *own.0)
                .collect()
        };
        assert_eq!(moved(&[], &[]), []);
        assert_eq!(moved(&[1, 3, 7], &[]), []);
        assert_eq!(moved(&[5, 1, 2, 3], &[5]), [5]);
        assert_eq!(moved(&[1, 4, 2, 3, 5], &[]), [4]);
        assert_eq!(moved(&[2, 1], &[1]), [2]);
        assert_eq!(moved(&[2, 1], &[2]), [1]);
    }

    #[test]
    fn puts_two_lists_next_to_each_other() {
        let rows = |first, partners: &[Option<usize>]| -> Vec<_> {
            let rows = side_by_side(first, partners).into_iter();
            rows.map(|row| (row.first, row.second)).collect()
        };
        assert_eq!(rows(0, &[]), []);
        assert_eq!(
            rows(2, &[None, Some(0), None]),
            [
                (None, Some(0)),
                (Some(0), Some(1)),
                (None, Some(2)),
                (Some(1), None)
            ]
        );
        assert_eq!(
            rows(3, &[Some(2), Some(0), None]),
            [
                (Some(0), Some(1)),
                (None, Some(2)),
                (Some(1), None),
                (Some(2), Some(0)),
            ]
        );
    }
}
