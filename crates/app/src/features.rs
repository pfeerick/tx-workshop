// SPDX-License-Identifier: GPL-3.0-or-later

//! The Enabled features screen: which pages the radio shows for the model.

use tx_workshop_model::{Model, Page as RadioPage, PageChoice, Part, Swashplate};

use crate::describe::Described;
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};

pub static PAGE: Page = Page {
    part: Part::Pages,
    id: "features",
    columns: &[("Settings", 140.), ("Now", 0.)],
    heading: |_| "Which pages the radio shows while this model is selected.".into(),
    rows,
    form,
    add: None,
};

const FEATURES: u8 = 1;

pub fn page_name(page: RadioPage) -> &'static str {
    match page {
        RadioPage::Helicopter => "Heli",
        RadioPage::FlightModes => "Flight modes",
        RadioPage::Curves => "Curves",
        RadioPage::GlobalVariables => "Global variables",
        RadioPage::LogicalSwitches => "Logical switches",
        RadioPage::SpecialFunctions => "Special functions",
        RadioPage::Scripts => "Custom scripts",
        RadioPage::Telemetry => "Telemetry",
        RadioPage::Themes => "Themes",
        RadioPage::GlobalFunctions => "Global functions",
        RadioPage::Trainer => "Trainer",
    }
}

pub fn summaries(model: &Described) -> Vec<(u8, &'static str, String)> {
    let pages = model.pages.iter().filter_map(|(page, choice)| {
        let choice = match choice {
            PageChoice::Radio => return None,
            PageChoice::Show => "on",
            PageChoice::Hide => "off",
        };
        Some(format!("{} {choice}", page_name(*page)))
    });
    let pages: Vec<_> = pages.collect();
    let text = match pages.is_empty() {
        true => "All as in the radio's own settings".into(),
        false => pages.join(", "),
    };
    vec![(FEATURES, "Enabled features", text)]
}

/// The pages whose settings have no effect because they are hidden.
fn stopped(document: &Document) -> Vec<&'static str> {
    let model = document.described();
    let pages = model.pages.iter().map(|(page, _)| *page);
    let pages = pages.filter(|page| page.stops_when_hidden() && document.is_hidden(*page));
    let pages = pages.filter(|page| match page {
        RadioPage::Helicopter => model.helicopter.swashplate != Some(Swashplate::Off),
        RadioPage::SpecialFunctions => !model.special_functions.is_empty(),
        _ => true,
    });
    pages.map(page_name).collect()
}

fn warnings(document: &Document) -> Vec<String> {
    let stopped = stopped(document);
    match stopped.is_empty() {
        true => Vec::new(),
        false => vec![format!(
            "These don't work with this model, because they are off: {}.",
            stopped.join(", ")
        )],
    }
}

fn rows(document: &Document) -> Vec<Row> {
    let rows = summaries(document.described()).into_iter();
    rows.map(|(number, label, text)| Row {
        warnings: warnings(document),
        ..Row::setting(number, label.into(), text)
    })
    .collect()
}

fn form(document: &Document, _: u8) -> Layout {
    let model = document.described();
    let lists = model.pages.iter().map(|(page, choice)| {
        let page = *page;
        let radio = match document.radio_hides(page) {
            true => "Global (Off)",
            false => "Global (On)",
        };
        let choices = vec![
            Choice::new(radio, PageChoice::Radio),
            Choice::new("On", PageChoice::Show),
            Choice::new("Off", PageChoice::Hide),
        ];
        let list = Control::choose(page_name(page), choices, choice, move |choice| {
            move |model: &mut Model| model.set_page(page, choice)
        });
        vec![list.medium()]
    });
    let stopping = model.pages.iter().map(|(page, _)| *page);
    let stopping = stopping.filter(|page| page.stops_when_hidden());
    let stopping: Vec<_> = stopping.map(|page| page_name(page).to_owned()).collect();
    Layout {
        rows: form::side_by_side(lists.collect(), 4),
        notes: [
            "Off only hides a page, and what is set up there keeps working.".into(),
            format!(
                "Turning off {} also stops what is set up there.",
                crate::parts::joined(&stopping).replace(" and ", " or ")
            ),
            "This app shows all pages, also those that are off.".into(),
        ]
        .into_iter()
        .chain(warnings(document))
        .collect(),
        ..Layout::default()
    }
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;
    use crate::test_card::TestCard;

    #[test]
    fn warns_about_what_stops() {
        let card = TestCard::new();
        let document = |model: &str, radio: &[u8]| {
            let own = card.read();
            card.write(&format!("{own}{model}"));
            let settings = RadioSettings::from_bytes(radio);
            let document = Document::new(card.model(), &settings);
            card.write(&own);
            let row = rows(&document).remove(0);
            (row.summary, row.warnings.concat())
        };
        let hidden = b"board: t15\nmodelHeliDisabled: 1\nradioGFDisabled: 1\n";
        let (text, warning) = document("", hidden);
        assert_eq!(text, "Enabled features: All as in the radio's own settings");
        assert!(warning.ends_with("off: Global functions."), "{warning}");
        let (text, warning) = document("radioGFDisabled: ON\nmodelFMDisabled: OFF\n", hidden);
        assert_eq!(
            text,
            "Enabled features: Flight modes off, Global functions on"
        );
        assert_eq!(warning, "");
    }
}
