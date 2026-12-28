// SPDX-License-Identifier: GPL-3.0-or-later

//! The lists of mixes and input lines, as they are in the file.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::amount::{Amount, normal_amount};
use crate::error::Error;
use crate::part::ProblemKind;
use crate::text::{Line, Meaning, Node, Style, encode, meaning, parse, set_value};

/// Which list this is, and what the library knows about it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ListKind {
    pub key: &'static str,
    /// The setting that says which channel or input an item belongs to. The
    /// list is kept in this order.
    pub group: &'static str,
    /// The settings that hold a single value.
    pub values: &'static [&'static str],
}

/// A mix or an input line as its lines in the file.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    /// Identifies it while its model is open, wherever it moves in the list.
    pub id: u64,
    pub lines: Vec<Line>,
}

impl Item {
    pub fn new(lines: Vec<Line>) -> Self {
        Item {
            id: new_id(),
            lines,
        }
    }

    pub fn create(style: &Style, base: usize, settings: &[(&str, &str)]) -> Item {
        let settings: Vec<_> = settings
            .iter()
            .map(|(key, value)| (*key, encode(value, needs_quotes(key))))
            .collect();
        Item::new(style.item(base, &settings))
    }

    fn node(&self) -> Option<Node> {
        parse(&self.lines).into_iter().next()
    }

    pub fn get(&self, key: &str) -> String {
        self.get_at(&[key])
    }

    /// Empty if the setting is missing.
    pub fn get_at(&self, path: &[&str]) -> String {
        let Some(item) = self.node() else {
            return String::new();
        };
        path.iter()
            .try_fold(&item, |node, key| node.child(key))
            .map_or_else(String::new, |node| node.text(&self.lines))
    }

    pub fn number(&self, key: &str) -> i32 {
        self.get(key).parse().unwrap_or(0)
    }

    pub fn amount(&self, key: &str) -> Amount {
        Amount::parse(&self.get(key))
    }

    /// The name of a source or switch.
    pub fn name_or_none(&self, key: &str) -> String {
        match self.get(key) {
            text if text.is_empty() => "NONE".to_owned(),
            text => text,
        }
    }

    pub fn group(&self, kind: &ListKind) -> Option<u32> {
        match self.get(kind.group).as_str() {
            "" => Some(0),
            text => text.parse().ok(),
        }
    }

    pub fn set_group(&mut self, kind: &ListKind, group: u32, style: &Style) {
        if self.group(kind) != Some(group) {
            self.set(&[kind.group], &group.to_string(), style);
        }
    }

    pub fn set(&mut self, path: &[&str], value: &str, style: &Style) {
        let Some(item) = self.node() else { return };
        let was_quoted = path
            .iter()
            .try_fold(&item, |node, key| node.child(key))
            .is_some_and(|node| node.raw(&self.lines).starts_with(b"\""));
        let quoted = was_quoted || path.last().is_some_and(|key| needs_quotes(key));
        let step = style.content - style.dash.min(style.content);
        let value = encode(value, quoted);
        set_value(&mut self.lines, path, value, style, (step, style.nested));
    }

    /// To tell whether two items are the same, however they are written.
    pub fn meaning(&self) -> Meaning {
        let nodes = self.node().map(|item| item.children).unwrap_or_default();
        meaning(&nodes, &self.lines, &|path, value| normal(path, value))
    }
}

pub(crate) fn new_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn needs_quotes(key: &str) -> bool {
    matches!(key, "flightModes" | "name")
}

/// The usual form of an item's value. `None` if leaving it out means the same.
fn normal(path: &str, value: Vec<u8>) -> Option<Vec<u8>> {
    if value.is_empty() {
        return None;
    }
    let Ok(text) = std::str::from_utf8(&value) else {
        return Some(value);
    };
    match path {
        "name" => Some(value),
        "flightModes" if text.bytes().all(|b| b == b'0') => None,
        "flightModes" => Some(value),
        "srcRaw" | "swtch" if text == "NONE" => None,
        "weight" | "offset" | "curve.value" => normal_amount(text),
        _ => normal_number(text),
    }
}

/// Numbers can be written in more than one way. 0 is the same as nothing.
pub(crate) fn normal_number(text: &str) -> Option<Vec<u8>> {
    let text = match text.parse::<i64>() {
        Ok(number) => number.to_string(),
        Err(_) => text.to_owned(),
    };
    (text != "0").then(|| text.into_bytes())
}

/// One of the file's lists, in the order of its groups.
#[derive(Clone, Debug)]
pub(crate) struct List {
    pub kind: &'static ListKind,
    /// As in the file, which can have the groups out of order.
    original: Vec<Line>,
    /// The list's own line, up to the first item.
    heading: Vec<Line>,
    pub items: Vec<Item>,
    saved: Vec<Item>,
    /// Column of the list's own line.
    base: usize,
    pub style: Style,
}

impl List {
    /// Takes a list from the file. `node` is `None` if the file has none.
    pub fn new(kind: &'static ListKind, lines: &[Line], node: Option<&Node>, style: Style) -> List {
        let mut list = List {
            kind,
            original: Vec::new(),
            heading: vec![style.line(format!("{}:", kind.key).into_bytes())],
            items: Vec::new(),
            saved: Vec::new(),
            base: 0,
            style,
        };
        if let Some(node) = node {
            let starts: Vec<usize> = node.children.iter().map(|item| item.line).collect();
            let end = node.last_line() + 1;
            let first = starts.first().copied().unwrap_or(end);
            list.base = node.col;
            list.original = lines[node.line..end].to_vec();
            list.heading = lines[node.line..first].to_vec();
            for (index, &start) in starts.iter().enumerate() {
                let next = starts.get(index + 1).copied().unwrap_or(end);
                list.items.push(Item::new(lines[start..next].to_vec()));
            }
        }
        // Items of the same group keep their order, which matters.
        list.items
            .sort_by_cached_key(|item| item.group(kind).unwrap_or(u32::MAX));
        list.saved = list.items.clone();
        list
    }

    /// Why a list can't be edited safely, if it can't.
    pub fn problem(kind: &ListKind, node: &Node) -> Option<ProblemKind> {
        let is_setting = |node: &Node| match node.key.as_deref() {
            Some(key) => node.children.is_empty() || !kind.values.contains(&key),
            None => false,
        };
        let is_item = |item: &Node| {
            item.is_item()
                && item.value.is_none()
                && aligned(&item.children)
                && item.children.iter().all(is_setting)
        };
        let is_list =
            node.value.is_none() && aligned(&node.children) && node.children.iter().all(is_item);
        (!is_list).then_some(ProblemKind::BadLayout)
    }

    pub fn has_changes(&self) -> bool {
        self.items.len() != self.saved.len()
            || (self.items.iter().zip(&self.saved)).any(|(a, b)| a.lines != b.lines)
    }

    pub fn lines(&self) -> Vec<Line> {
        if !self.has_changes() {
            return self.original.clone();
        }
        // The radio leaves an empty list out.
        if self.items.is_empty() {
            return Vec::new();
        }
        let items = self.items.iter().flat_map(|item| &item.lines);
        self.heading.iter().chain(items).cloned().collect()
    }

    pub fn same(&self, other: &List) -> bool {
        same_items(&self.items, &other.items)
    }

    /// Whether `on_disk` still has what this list was read or saved with.
    pub fn is_saved_as(&self, on_disk: &List) -> bool {
        same_items(&self.saved, &on_disk.items)
    }

    /// Takes over another list's items, laid out like this file. An item that
    /// is already here is kept as it is written here.
    pub fn replace(&mut self, other: &List) {
        let mut own: Vec<_> = self.items.iter().map(|i| (i.meaning(), i)).collect();
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for item in &other.items {
            let meaning = item.meaning();
            let mut item = match own.iter().position(|(m, _)| *m == meaning) {
                Some(index) => own.remove(index).1.clone(),
                None => Item {
                    id: item.id,
                    lines: self.style.restyle(self.base, &item.lines),
                },
            };
            // Copies of one model share their identifiers, so two could clash.
            if !seen.insert(item.id) {
                item.id = new_id();
                seen.insert(item.id);
            }
            items.push(item);
        }
        self.items = items;
    }

    /// Gives items the identifiers that equal ones have in `other`.
    pub fn keep_ids(&mut self, other: &List) {
        let mut others: Vec<_> = other.items.iter().map(|i| (i.meaning(), i.id)).collect();
        for item in &mut self.items {
            let meaning = item.meaning();
            if let Some(index) = others.iter().position(|(m, _)| *m == meaning) {
                item.id = others.remove(index).1;
            }
        }
    }

    pub fn mark_saved(&mut self) {
        self.original = self.lines();
        self.saved = self.items.clone();
    }

    pub fn index(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }

    /// Adds an item with these settings to a group. `position` is its place
    /// among the group's items; anything past the end adds it last.
    pub fn add(&mut self, group: u32, position: usize, settings: &[(&str, &str)]) -> u64 {
        let mut item = Item::create(&self.style, self.base, settings);
        item.set_group(self.kind, group, &self.style);
        let id = item.id;
        self.insert(item, group, position);
        id
    }

    /// Adds a copy of an item, which can be of another list, and returns its
    /// identifier. `position` is as for [`add`](Self::add).
    pub fn paste(&mut self, item: &Item, group: u32, position: usize) -> u64 {
        let mut item = Item::new(self.style.restyle(self.base, &item.lines));
        item.set_group(self.kind, group, &self.style);
        let id = item.id;
        self.insert(item, group, position);
        id
    }

    pub fn move_to(&mut self, index: usize, group: u32, position: usize) {
        let mut item = self.items.remove(index);
        item.set_group(self.kind, group, &self.style);
        self.insert(item, group, position);
    }

    fn insert(&mut self, item: Item, group: u32, position: usize) {
        let group_of = |item: &Item| item.group(self.kind).unwrap_or(u32::MAX);
        let start = self.items.partition_point(|i| group_of(i) < group);
        let end = self.items.partition_point(|i| group_of(i) <= group);
        self.items.insert(start + position.min(end - start), item);
    }

    /// Gives back what the radio took from items that nobody changed there.
    pub fn restore(&mut self, sent: &List, is_after_saving: impl Fn(&Item, &Item) -> bool) {
        let mut sent: Vec<_> = sent.items.iter().collect();
        for item in &mut self.items {
            if let Some(index) = (sent.iter()).position(|sent| is_after_saving(sent, item)) {
                item.lines = self.style.restyle(self.base, &sent.remove(index).lines);
            }
        }
    }
}

fn same_items(a: &[Item], b: &[Item]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.meaning() == b.meaning())
}

/// Uneven columns make it unclear what belongs to what.
pub(crate) fn aligned(nodes: &[Node]) -> bool {
    nodes.windows(2).all(|pair| pair[0].col == pair[1].col)
}

pub(crate) fn check_name(name: &str, longest: usize, error: &'static str) -> Result<(), Error> {
    if name.len() <= longest && name.bytes().all(|b| matches!(b, b' '..=b'~')) {
        Ok(())
    } else {
        Err(Error::BadValue(error))
    }
}
