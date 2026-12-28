// SPDX-License-Identifier: GPL-3.0-or-later

//! What a report says, before it has pages.

use tx_workshop_model::CustomCurve;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The model's name, for example.
    pub title: String,
    /// What the report is about, below the title.
    pub subtitle: String,
    /// Where it comes from, such as the radio and the file.
    pub facts: Vec<Fact>,
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Settings with their titles, under a title of their own if there is one.
    Facts {
        title: String,
        facts: Vec<Fact>,
    },
    Table(Table),
    Curves(Vec<Drawing>),
    Note(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

impl Fact {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Fact {
        Fact {
            label: label.into(),
            value: value.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Above the table. Often empty.
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// Whether it belongs to the thing in the first cell of the row above, so
    /// that this only shows again at the top of a page.
    pub continues: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    /// What the person called it, after the radio's name for it.
    pub name: String,
    /// Of less interest than the others.
    pub is_quiet: bool,
}

impl From<String> for Cell {
    fn from(text: String) -> Cell {
        Cell {
            text,
            ..Cell::default()
        }
    }
}

/// A curve with what is written below it.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub title: Cell,
    pub curve: CustomCurve,
    pub notes: Vec<String>,
}

impl Section {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}
