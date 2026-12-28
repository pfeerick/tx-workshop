// SPDX-License-Identifier: GPL-3.0-or-later

//! Which pages the radio's menus show for a model.

use crate::codes::codes;
use crate::item::normal_number;
use crate::radios::RadioType;
use crate::section::SectionKind;

/// The radio reads anything else, such as the numbers in older files, as
/// `GLOBAL`.
fn normal(_: &str, text: &str) -> Option<Vec<u8>> {
    matches!(text, "ON" | "OFF").then(|| text.as_bytes().to_vec())
}

pub(crate) const HELICOPTER: SectionKind = SectionKind::value("modelHeliDisabled", normal);
pub(crate) const FLIGHT_MODES: SectionKind = SectionKind::value("modelFMDisabled", normal);
pub(crate) const CURVES: SectionKind = SectionKind::value("modelCurvesDisabled", normal);
pub(crate) const GLOBAL_VARIABLES: SectionKind = SectionKind::value("modelGVDisabled", normal);
pub(crate) const LOGICAL_SWITCHES: SectionKind = SectionKind::value("modelLSDisabled", normal);
pub(crate) const SPECIAL_FUNCTIONS: SectionKind = SectionKind::value("modelSFDisabled", normal);
pub(crate) const SCRIPTS: SectionKind = SectionKind::value("modelCustomScriptsDisabled", normal);
pub(crate) const TELEMETRY: SectionKind = SectionKind::value("modelTelemetryDisabled", normal);
pub(crate) const THEMES: SectionKind = SectionKind::value("radioThemesDisabled", normal);
pub(crate) const GLOBAL_FUNCTIONS: SectionKind = SectionKind::value("radioGFDisabled", normal);
/// Older files have `1` here for [`GLOBAL_FUNCTIONS`] `OFF`.
pub(crate) const NO_GLOBAL_FUNCTIONS: SectionKind =
    SectionKind::value("noGlobalFunctions", |_, text| normal_number(text));
pub(crate) const TRAINER: SectionKind = SectionKind::value("radioTrainerDisabled", normal);

/// A page that a model can show or hide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Helicopter,
    FlightModes,
    Curves,
    GlobalVariables,
    LogicalSwitches,
    SpecialFunctions,
    Scripts,
    Telemetry,
    /// The radio's own page, as are those below.
    Themes,
    GlobalFunctions,
    Trainer,
}

impl Page {
    pub const ALL: [Page; 11] = [
        Page::Helicopter,
        Page::FlightModes,
        Page::Curves,
        Page::GlobalVariables,
        Page::LogicalSwitches,
        Page::SpecialFunctions,
        Page::Scripts,
        Page::Telemetry,
        Page::Themes,
        Page::GlobalFunctions,
        Page::Trainer,
    ];

    pub(crate) fn setting(self) -> &'static SectionKind {
        match self {
            Page::Helicopter => &HELICOPTER,
            Page::FlightModes => &FLIGHT_MODES,
            Page::Curves => &CURVES,
            Page::GlobalVariables => &GLOBAL_VARIABLES,
            Page::LogicalSwitches => &LOGICAL_SWITCHES,
            Page::SpecialFunctions => &SPECIAL_FUNCTIONS,
            Page::Scripts => &SCRIPTS,
            Page::Telemetry => &TELEMETRY,
            Page::Themes => &THEMES,
            Page::GlobalFunctions => &GLOBAL_FUNCTIONS,
            Page::Trainer => &TRAINER,
        }
    }

    /// Whether a radio has this page, so that there is something to choose.
    pub fn is_on(self, radio: &RadioType) -> bool {
        match self {
            Page::Helicopter => radio.has_helicopter,
            Page::Themes => radio.has_colour_screen,
            _ => true,
        }
    }

    /// Whether hiding the page also stops what is on it, so warn about it. The
    /// others keep working.
    pub fn stops_when_hidden(self) -> bool {
        matches!(
            self,
            Page::Helicopter | Page::SpecialFunctions | Page::GlobalFunctions
        )
    }
}

codes! {
    PageChoice {
        /// As the radio's own settings say. See
        /// [`RadioSettings::hides`](crate::RadioSettings::hides).
        Radio = "GLOBAL",
        /// The setting has the name of the opposite, but this is what it does.
        Show = "ON",
        Hide = "OFF",
    }
}

impl PageChoice {
    pub(crate) fn read(text: &str) -> PageChoice {
        PageChoice::parse(text).unwrap_or(PageChoice::Radio)
    }

    pub(crate) fn text(self) -> &'static str {
        self.code()
    }
}
