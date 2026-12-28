// SPDX-License-Identifier: GPL-3.0-or-later

//! Which pages the radio shows in words.

use tx_workshop_model::{Page as RadioPage, PageChoice};

use crate::Described;

pub const FEATURES: u8 = 1;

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
