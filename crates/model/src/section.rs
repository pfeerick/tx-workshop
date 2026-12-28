// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of a file that hold numbered entries, such as one for each
//! channel, or a single value.

use std::collections::BTreeSet;

use crate::amount::normal_amount;
use crate::item::{aligned, normal_number};
use crate::part::ProblemKind;
use crate::text::{
    Line, Meaning, Node, Style, encode, find, indent_again, insert_lines, meaning, parse,
    place_for, set_value,
};

/// What a section holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// A single value of its own.
    Value,
    /// Settings, some of which can have settings of their own.
    Settings,
    /// Entries with settings, each with its own number.
    Numbered,
    /// Entries with settings, each with its own name, such as `SA`.
    Named,
}

/// Which section this is, and what the library knows about it.
#[derive(Debug)]
pub(crate) struct SectionKind {
    pub key: &'static str,
    pub layout: Layout,
    /// The settings of the section or of its entries that hold a single value.
    pub values: &'static [&'static str],
    /// The settings of an entry that hold numbered entries of their own, with
    /// the settings that those have.
    pub nested: &'static [(&'static str, &'static [&'static str])],
    /// Those that hold free text. For a value of its own, that is `key`.
    pub texts: &'static [&'static str],
    /// Those that hold a number or a source.
    pub amounts: &'static [&'static str],
    /// Those of an entry that the radio writes itself, by their path. They don't count as a change, and
    /// taking over an entry from another copy leaves them as they are.
    pub written_by_radio: &'static [&'static str],
    /// Gives the usual form of any other value from its path and text, or `None`
    /// if leaving it out means the same.
    pub normal: fn(&str, &str) -> Option<Vec<u8>>,
}

pub(crate) fn plain_number(_: &str, text: &str) -> Option<Vec<u8>> {
    normal_number(text)
}

/// The setting that an edit changes, and what it becomes.
pub(crate) type Change = (&'static SectionKind, Vec<String>, String);

impl SectionKind {
    /// A setting at the top of the file with a single value.
    pub const fn value(key: &'static str, normal: fn(&str, &str) -> Option<Vec<u8>>) -> Self {
        SectionKind {
            key,
            layout: Layout::Value,
            values: &[],
            nested: &[],
            texts: &[],
            amounts: &[],
            written_by_radio: &[],
            normal,
        }
    }

    /// Whether a setting holds free text. Its name is empty for a section with a
    /// value of its own.
    fn has_text(&self, setting: &str) -> bool {
        let name = if setting.is_empty() {
            self.key
        } else {
            setting
        };
        self.texts.contains(&name)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Section {
    pub kind: &'static SectionKind,
    /// Empty if the file doesn't have the section.
    pub lines: Vec<Line>,
    saved: Vec<Line>,
    style: Style,
    /// How far entries are indented from the section, and settings from their
    /// entry.
    step: usize,
    nested: usize,
}

impl Section {
    /// `nodes` is the whole file, of which `node` is this section.
    pub fn new(
        kind: &'static SectionKind,
        lines: &[Line],
        nodes: &[Node],
        node: Option<&Node>,
        style: Style,
    ) -> Section {
        let below = |node: &Node| {
            let child = node.children.first().filter(|child| !child.is_item())?;
            child.col.checked_sub(node.col)
        };
        let step = (node.and_then(below))
            .or_else(|| nodes.iter().find_map(below))
            .unwrap_or(style.nested);
        let nested = node
            .and_then(|node| node.children.iter().find_map(below))
            .unwrap_or(step);
        let lines = node.map_or_else(Vec::new, |node| {
            lines[node.line..=node.last_line()].to_vec()
        });
        Section {
            kind,
            saved: lines.clone(),
            lines,
            style,
            step,
            nested,
        }
    }

    /// Why a section can't be edited safely, if it can't.
    pub fn problem(kind: &SectionKind, node: &Node) -> Option<ProblemKind> {
        let is_good = match kind.layout {
            Layout::Value => node.children.is_empty(),
            Layout::Settings => {
                let mut settings = node.children.iter();
                node.value.is_none()
                    && aligned(&node.children)
                    && settings.all(|setting| is_setting(setting, kind.values, kind.nested))
            }
            Layout::Numbered | Layout::Named => {
                has_entries(node, kind.layout, kind.values, kind.nested)
            }
        };
        (!is_good).then_some(ProblemKind::BadLayout)
    }

    pub fn has_changes(&self) -> bool {
        self.lines != self.saved
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.lines.clone();
    }

    /// The text at a path below the section, such as `["0", "name"]`. Empty if
    /// it is missing.
    pub fn get(&self, path: &[&str]) -> String {
        self.reader().get(path)
    }

    /// For reading many settings at once.
    pub fn reader(&self) -> Reader<'_> {
        Reader {
            lines: &self.lines,
            root: parse(&self.lines).into_iter().next(),
        }
    }

    pub fn set(&mut self, path: &[&str], value: &str) {
        self.set_bytes(path, value.as_bytes());
    }

    pub fn set_bytes(&mut self, path: &[&str], value: &[u8]) {
        let is_text = self.kind.has_text(path.last().unwrap_or(&""));
        let raw = {
            let reader = self.reader();
            reader.node(path).map(|node| node.raw(&self.lines).to_vec())
        };
        let quoted = is_text || raw.is_some_and(|raw| raw.starts_with(b"\""));
        self.add_heading();
        let value = encode(value, quoted);
        let steps = (self.step, self.nested);
        set_value(&mut self.lines, path, value, &self.style, steps);
    }

    /// Removes the setting at a path and everything below it.
    pub fn remove(&mut self, path: &[&str]) {
        if let Some(node) = self.reader().node(path) {
            let lines = node.line..=node.last_line();
            self.lines.drain(lines);
        }
    }

    /// The same, and then every setting above it that has nothing left.
    pub fn remove_branch(&mut self, path: &[&str]) {
        let mut path = path;
        self.remove(path);
        while let Some((_, above)) = path.split_last()
            && !above.is_empty()
            && self.reader().keys(above).is_empty()
        {
            self.remove(above);
            path = above;
        }
        self.remove_empty_heading();
    }

    /// Takes the setting at a path out, with everything below it.
    pub fn take(&mut self, path: &[&str]) -> Option<Vec<Line>> {
        let reader = self.reader();
        let node = reader.node(path)?;
        let lines = node.line..=node.last_line();
        Some(self.lines.drain(lines).collect())
    }

    /// Puts what [`take`](Self::take) gave back in the same place, or in one like
    /// it, with a new key.
    pub fn put(&mut self, above: &[&str], key: &str, mut added: Vec<Line>) {
        self.add_heading();
        let nodes = parse(&added);
        let (Some(own), reader) = (nodes.first(), self.reader()) else {
            return;
        };
        let Some(place) = reader.node(above).map(|node| place_for(node, key)) else {
            return;
        };
        let end = added[0].text.iter().position(|b| *b == b':');
        added[0]
            .text
            .splice(own.col..end.unwrap_or(own.col), key.bytes());
        insert_lines(&mut self.lines, place, added, &self.style);
    }

    /// Adds an entry with the same settings as another one.
    pub fn copy_entry(&mut self, entry: &str, new: &str) {
        let reader = self.reader();
        let (Some(root), Some(node)) = (reader.root.as_ref(), reader.node(&[entry])) else {
            return;
        };
        let place = place_for(root, new);
        let mut added = self.lines[node.line..=node.last_line()].to_vec();
        let text = &mut added[0].text;
        text.splice(node.col..node.col + entry.len(), new.bytes());
        insert_lines(&mut self.lines, place, added, &self.style);
    }

    fn add_heading(&mut self) {
        if self.lines.is_empty() {
            let text = format!("{}:", self.kind.key);
            self.lines.push(self.style.line(text.into_bytes()));
        }
    }

    pub fn same(&self, other: &Section) -> bool {
        self.meaning() == other.meaning()
    }

    /// Whether `on_disk` still has what this section was read or saved with.
    pub fn is_saved_as(&self, on_disk: &Section) -> bool {
        meaning_of(self.kind, &self.saved) == on_disk.meaning()
    }

    pub fn meaning(&self) -> Meaning {
        meaning_of(self.kind, &self.lines)
    }

    /// Takes over what another copy of the section means. An entry that means
    /// the same is kept as it is written here.
    pub fn replace(&mut self, other: &Section) {
        if self.kind.layout == Layout::Value {
            if !self.same(other) {
                self.set(&[], &other.get(&[]));
            }
            return;
        }
        let entries: BTreeSet<_> = self.entries().into_iter().chain(other.entries()).collect();
        for entry in entries {
            if self.entry_meaning(&entry) != other.entry_meaning(&entry) {
                self.replace_entry(&entry, other);
            }
        }
        self.remove_empty_heading();
    }

    pub fn entries(&self) -> Vec<String> {
        let root = self.reader().root;
        let entries = root.map(|root| root.children).unwrap_or_default();
        entries.into_iter().filter_map(|entry| entry.key).collect()
    }

    pub fn entry_meaning(&self, entry: &str) -> Meaning {
        let all = self.meaning().into_iter();
        all.filter_map(|(path, value)| {
            let rest = path.strip_prefix(entry)?;
            // The entry can also be a setting with a value.
            let own = rest.is_empty() || rest.starts_with('.');
            own.then(|| (rest.trim_start_matches('.').to_owned(), value))
        })
        .collect()
    }

    pub fn remove_entry(&mut self, entry: &str) {
        self.remove(&[entry]);
        self.remove_empty_heading();
    }

    /// The radio leaves an empty section out.
    fn remove_empty_heading(&mut self) {
        if self.has_changes() && self.entries().is_empty() {
            self.lines.clear();
        }
    }

    /// Takes over one entry, or removes it if `other` hasn't got it.
    pub fn replace_entry(&mut self, entry: &str, other: &Section) {
        let written = self.kind.written_by_radio.iter();
        let written: Vec<_> = written
            .map(|key| {
                let path: Vec<_> = [entry].into_iter().chain(key.split('.')).collect();
                let value = self.get(&path);
                (path, value)
            })
            .collect();
        if !self.put_copy(entry, other, entry) {
            return;
        }
        for (path, value) in written {
            if !value.is_empty() && self.get(&path) != value {
                self.set(&path, &value);
            }
        }
    }

    /// Makes an entry a copy of any one of `other`, called `theirs` there. What
    /// the radio stored in that one stays behind.
    pub fn paste_entry(&mut self, entry: &str, other: &Section, theirs: &str) {
        if !self.put_copy(entry, other, theirs) {
            self.remove_empty_heading();
            return;
        }
        for key in self.kind.written_by_radio {
            let path: Vec<_> = [entry].into_iter().chain(key.split('.')).collect();
            if !self.get(&path).is_empty() {
                self.remove_branch(&path);
            }
        }
    }

    /// Puts an entry of `other` in the place of one here. Only removes that if
    /// `other` hasn't got it, and returns whether it has.
    fn put_copy(&mut self, entry: &str, other: &Section, theirs: &str) -> bool {
        let reader = other.reader();
        let place = self.reader().node(&[entry]).map(|node| node.line);
        self.remove(&[entry]);
        let Some(node) = reader.node(&[theirs]) else {
            return false;
        };
        self.add_heading();
        let Some(root) = parse(&self.lines).into_iter().next() else {
            return false;
        };
        let col = root
            .children
            .first()
            .map_or(root.col + self.step, |n| n.col);
        let added = &other.lines[node.line..=node.last_line()];
        let mut added = indent_again(added, col, self.nested, &self.style);
        if entry != theirs
            && let Some(colon) = added[0].text.iter().position(|b| *b == b':')
        {
            added[0].text.splice(col..colon, entry.bytes());
        }
        let place = place.unwrap_or_else(|| place_for(&root, entry));
        insert_lines(&mut self.lines, place, added, &self.style);
        true
    }
}

/// The settings that hold entries of their own, with the settings of those.
type Nested = [(&'static str, &'static [&'static str])];

/// Whether this is a setting that is written as this library expects.
fn is_setting(node: &Node, values: &[&str], nested: &Nested) -> bool {
    let Some(key) = node.key.as_deref() else {
        return false;
    };
    match nested.iter().find(|(own, _)| *own == key) {
        Some((_, values)) => has_entries(node, Layout::Numbered, values, &[]),
        None => node.children.is_empty() || !values.contains(&key),
    }
}

/// Whether a setting holds evenly indented entries, each with its own number or
/// name.
fn has_entries(node: &Node, layout: Layout, values: &[&str], nested: &Nested) -> bool {
    let mut keys = BTreeSet::new();
    let mut is_new = |node: &Node| {
        let key = node.key.as_deref().unwrap_or_default();
        let is_good = match layout {
            Layout::Named => !key.is_empty(),
            _ => key.parse::<u32>().is_ok_and(|n| n.to_string() == key),
        };
        is_good && keys.insert(key.to_owned())
    };
    let mut is_entry = |entry: &Node| {
        is_new(entry)
            && entry.value.is_none()
            && aligned(&entry.children)
            && entry.children.iter().all(|setting| is_setting(setting, values, nested))
            // The last of two equal settings counts, but it isn't clear whether
            // the entries of the first one do too.
            && nested.iter().all(|(own, _)| {
                let same = entry.children.iter().filter(|n| n.key.as_deref() == Some(*own));
                same.count() < 2
            })
    };
    node.value.is_none() && aligned(&node.children) && node.children.iter().all(&mut is_entry)
}

/// Whether every setting is on a line of its own, evenly indented, and there only
/// once, however deep it is.
pub(crate) fn is_even(node: &Node) -> bool {
    let mut keys = BTreeSet::new();
    let is_new = |child: &Node| {
        child
            .key
            .as_ref()
            .is_some_and(|key| keys.insert(key.clone()))
    };
    (node.value.is_none() || node.children.is_empty())
        && aligned(&node.children)
        && node.children.iter().all(is_new)
        && node.children.iter().all(is_even)
}

pub(crate) struct Reader<'a> {
    lines: &'a [Line],
    root: Option<Node>,
}

impl Reader<'_> {
    fn node(&self, path: &[&str]) -> Option<&Node> {
        path.iter()
            .try_fold(self.root.as_ref()?, |node, key| find(&node.children, key))
    }

    pub fn get(&self, path: &[&str]) -> String {
        self.node(path)
            .map_or_else(String::new, |node| node.text(self.lines))
    }

    /// The names of the settings below a path, in the order of the file.
    pub fn keys(&self, path: &[&str]) -> Vec<String> {
        let settings = self.node(path).map_or(&[][..], |node| &node.children);
        settings
            .iter()
            .filter_map(|node| node.key.clone())
            .collect()
    }

    pub fn bytes(&self, path: &[&str]) -> Vec<u8> {
        self.node(path)
            .map_or_else(Vec::new, |node| node.bytes(self.lines))
    }

    /// The last of some settings at a path that has a value, and that value.
    pub fn last_of<'k>(&self, path: &[&str], keys: &[&'k str]) -> Option<(&'k str, String)> {
        let settings = self.node(path)?.children.iter().rev();
        let mut found = settings.filter_map(|node| {
            let key = keys.iter().find(|key| node.key.as_deref() == Some(**key))?;
            Some((*key, node.text(self.lines)))
        });
        found.find(|(_, value)| !value.is_empty())
    }
}

fn meaning_of(kind: &SectionKind, lines: &[Line]) -> Meaning {
    let nodes = parse(lines);
    let Some(root) = nodes.first() else {
        return Meaning::new();
    };
    let normal = |path: &str, value: Vec<u8>| {
        if value.is_empty() {
            return None;
        }
        let key = path.rsplit('.').next().unwrap_or_default();
        let in_entry = path.split_once('.').map_or(path, |(_, rest)| rest);
        if kind.written_by_radio.contains(&in_entry) {
            return None;
        }
        if kind.has_text(key) {
            return Some(value);
        }
        match std::str::from_utf8(&value) {
            Ok(text) if kind.amounts.contains(&key) => normal_amount(text),
            Ok(text) => (kind.normal)(path, text),
            Err(_) => Some(value),
        }
    };
    if kind.layout == Layout::Value {
        let value = normal("", root.bytes(lines));
        return value
            .map(|value| (String::new(), value))
            .into_iter()
            .collect();
    }
    meaning(&root.children, lines, &normal)
}
