// SPDX-License-Identifier: GPL-3.0-or-later

//! The report of a radio's own settings.

use jiff::civil::Date;
use tx_workshop_describe::global_functions;
use tx_workshop_model::{RadioFile, RadioType, Setting, SettingGroup};

use crate::content::{Block, Cell, Fact, Report, Row, Section, Table};
use crate::model::{functions, written};

const GLOBAL_FUNCTIONS: &str = "Global functions";

/// The settings that the app shows, with changes that aren't saved yet.
pub fn radio_report(file: &RadioFile, date: Date) -> Report {
    let settings = file.settings();
    let radio = settings.board().map(|board| {
        let known = RadioType::for_board(board);
        known.map_or(board.to_owned(), |radio| radio.name.to_owned())
    });
    let mut facts = Vec::new();
    if let Some(name) = file.path().file_name() {
        let name = name.to_string_lossy();
        let text = match file.has_changes() {
            true => format!("{name}, with changes that aren't saved yet"),
            false => name.into_owned(),
        };
        facts.push(Fact::new("File", text));
    }
    if let Some(version) = settings.version() {
        facts.push(Fact::new("Saved by version", version));
    }
    facts.push(Fact::new("Report made on", written(date)));

    let mut sections: Vec<Section> = Vec::new();
    let doubt = if file.is_damaged() {
        Some(
            "The file is damaged: a part of it is missing, or it was changed without a new \
             checksum. So some settings can be wrong or missing here.",
        )
    } else if settings.board().is_none() {
        Some("The file doesn't say which radio it is from, so some settings can be missing here.")
    } else if settings.radio().is_none() {
        Some("The app doesn't know this radio, so some names can be wrong and settings missing.")
    } else {
        None
    };
    let has_table = file.can_edit_global_functions();
    for group in settings.shown_groups() {
        if has_table && group.title == GLOBAL_FUNCTIONS {
            continue;
        }
        let blocks = blocks(group);
        match sections.last_mut().filter(|last| last.title == group.page) {
            Some(section) => section.blocks.extend(blocks),
            None => sections.push(Section {
                title: group.page.into(),
                blocks,
            }),
        }
    }
    let functions = functions(&global_functions(file));
    if has_table && !functions.is_empty() {
        // As in the app: after the first page, which is the radio's setup.
        sections.insert(
            1.min(sections.len()),
            Section {
                title: GLOBAL_FUNCTIONS.into(),
                blocks: functions,
            },
        );
    }
    if let Some(doubt) = doubt {
        let note = Section {
            title: String::new(),
            blocks: vec![Block::Note(doubt.into())],
        };
        sections.insert(0, note);
    }
    Report {
        title: "Radio settings".into(),
        subtitle: radio.unwrap_or_default(),
        facts,
        picture: None,
        sections,
    }
}

/// Plain settings, and tables for those that have the same settings inside.
fn blocks(group: &SettingGroup) -> Vec<Block> {
    let mut blocks = Vec::new();
    add(group.title, &group.settings, &mut blocks);
    blocks
}

fn add(title: &str, settings: &[Setting], blocks: &mut Vec<Block>) {
    let mut facts = Vec::new();
    let mut rows: Vec<&Setting> = Vec::new();
    let mut lists = Vec::new();
    let is_list = |setting: &Setting| !setting.children.is_empty() && colour(setting).is_none();
    let starts_with_rows = settings.first().is_some_and(is_list);
    for setting in settings {
        match setting.children.as_slice() {
            _ if !is_list(setting) => facts.push(Fact::new(&setting.label, value(setting))),
            children if children.iter().any(is_list) => lists.push(setting),
            _ => rows.push(setting),
        }
    }
    // Only the first of the two needs the title.
    let mut own = Vec::new();
    if !rows.is_empty() {
        let title = if starts_with_rows || facts.is_empty() {
            title
        } else {
            ""
        };
        own.push(as_table(title, &rows));
    }
    if !facts.is_empty() {
        let title = if own.is_empty() || !starts_with_rows {
            title
        } else {
            ""
        };
        let title = title.into();
        own.insert(
            if starts_with_rows { own.len() } else { 0 },
            Block::Facts { title, facts },
        );
    }
    blocks.append(&mut own);
    for list in lists {
        // A list that is all there is needs no title of its own.
        let own = match settings.len() {
            1 => title,
            _ => list.label.as_str(),
        };
        add(own, &list.children, blocks);
    }
}

fn as_table(title: &str, settings: &[&Setting]) -> Block {
    // Those that any of the settings has, unless it is empty in all of them.
    let children = || settings.iter().flat_map(|setting| &setting.children);
    let mut columns: Vec<&str> = Vec::new();
    for child in children() {
        if !columns.contains(&child.label.as_str()) {
            columns.push(&child.label);
        }
    }
    columns.retain(|column| {
        let mut same = children().filter(|child| child.label == *column);
        same.any(|child| !value(child).is_empty())
    });
    if let [column] = columns.as_slice() {
        // One thing about each takes less space this way. What a key opens needs
        // no title.
        let is_clear = ["Opens", "Worked by"].contains(column);
        let facts = settings.iter().map(|setting| {
            let mut children = setting.children.iter();
            let child = children.find(|child| child.label == *column);
            let text = child.map_or(String::new(), |child| match is_clear {
                true => value(child),
                false => format!("{column}: {}", value(child)),
            });
            Fact::new(&setting.label, text)
        });
        return Block::Facts {
            title: title.into(),
            facts: facts.collect(),
        };
    }
    let rows = settings.iter().map(|setting| {
        let values = columns.iter().map(|column| {
            let child = setting.children.iter().find(|child| child.label == *column);
            Cell::from(child.map_or(String::new(), value))
        });
        Row {
            cells: std::iter::once(setting.label.clone().into())
                .chain(values)
                .collect(),
            continues: false,
        }
    });
    let columns = std::iter::once("").chain(columns.iter().copied());
    Block::Table(Table {
        title: title.into(),
        rows: rows.collect(),
        columns: columns.map(str::to_owned).collect(),
    })
}

fn value(setting: &Setting) -> String {
    if let Some(colour) = colour(setting) {
        return colour;
    }
    setting.value.clone()
}

/// A colour that is stored as its three parts.
fn colour(setting: &Setting) -> Option<String> {
    let [red, green, blue] = setting.children.as_slice() else {
        return None;
    };
    let parts = [("r", red), ("g", green), ("b", blue)].map(|(key, part)| {
        let number: Option<u8> = part.value.parse().ok();
        number.filter(|_| part.key == key)
    });
    match parts {
        [Some(red), Some(green), Some(blue)] => Some(format!("#{red:02X}{green:02X}{blue:02X}")),
        _ => None,
    }
}
