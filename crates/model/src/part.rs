// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

/// The parts of a model that can be edited. They are compared, saved and passed
/// between copies one part at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Part {
    Mixes,
    /// The input lines and the inputs' names.
    Inputs,
    /// The settings of the output channels, with their names.
    Outputs,
    /// The curves that the model has of its own, with their points.
    Curves,
    /// The flight modes, with their trims and their values of the global
    /// variables.
    FlightModes,
    /// The global variables' names, limits and so on, but not their values.
    GlobalVariables,
    LogicalSwitches,
    SpecialFunctions,
    Timers,
    /// The model's name and labels, and what applies to the whole model, such as
    /// its trim steps and throttle.
    Setup,
    /// What the radio checks before a flight.
    Checks,
    /// The buttons SW1 and so on, with their groups.
    Buttons,
    /// The telemetry sensors, and the alarms and climb tones that use them.
    Telemetry,
    /// The transmitter modules, what happens when the signal is lost, and the
    /// trainer.
    Transmitter,
    /// The ID that FrSky ACCESS receivers know the radio by. The radio gives it to
    /// a model that has none, so it is apart from the settings of the modules.
    RegistrationId,
    /// The mix for a swashplate.
    Helicopter,
    /// What the radio does on a computer, such as working as a joystick.
    Usb,
    /// The mixer scripts, with what they get for their inputs.
    Scripts,
    /// Which pages the radio shows for the model.
    Pages,
    /// The main screens and the top bar of a colour radio, with their widgets.
    MainScreens,
    /// The telemetry screens of a radio without colour.
    TelemetryScreens,
}

impl Part {
    pub const ALL: [Part; 21] = [
        Part::Mixes,
        Part::Inputs,
        Part::Outputs,
        Part::Curves,
        Part::FlightModes,
        Part::GlobalVariables,
        Part::LogicalSwitches,
        Part::SpecialFunctions,
        Part::Timers,
        Part::Setup,
        Part::Checks,
        Part::Buttons,
        Part::Telemetry,
        Part::Transmitter,
        Part::RegistrationId,
        Part::Helicopter,
        Part::Usb,
        Part::Scripts,
        Part::Pages,
        Part::MainScreens,
        Part::TelemetryScreens,
    ];
}

/// For the middle of a sentence, such as `mixes`.
impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Part::Mixes => "mixes",
            Part::Inputs => "inputs",
            Part::Outputs => "outputs",
            Part::Curves => "curves",
            Part::FlightModes => "flight modes",
            Part::GlobalVariables => "global variables",
            Part::LogicalSwitches => "logical switches",
            Part::SpecialFunctions => "special functions",
            Part::Timers => "timers",
            Part::Setup => "main settings",
            Part::Checks => "checks before flight",
            Part::Buttons => "buttons",
            Part::Telemetry => "telemetry",
            Part::Transmitter => "transmitter settings",
            Part::RegistrationId => "registration ID",
            Part::Helicopter => "helicopter settings",
            Part::Usb => "USB settings",
            Part::Scripts => "mixer scripts",
            Part::Pages => "choice of pages",
            Part::MainScreens => "main screens",
            Part::TelemetryScreens => "telemetry screens",
        })
    }
}

/// Why a part of a model can't be edited. The rest of the model still can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartProblem {
    pub part: Part,
    pub kind: ProblemKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    /// The file has the part more than once.
    Repeated,
    /// The part isn't written as an evenly indented list.
    BadLayout,
    /// A curve has a type or a number of points that makes no sense, so it isn't
    /// clear which points belong to which curve.
    UnknownCurve,
    /// An older version of the radio's software wrote it in another way. The
    /// radio changes that itself the next time it saves the model.
    OlderFormat,
    /// The file is indented with tabs, so its structure is unclear.
    Tabs,
}

impl fmt::Display for PartProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let part = self.part;
        match self.kind {
            ProblemKind::Repeated => write!(f, "the model file has more than one list of {part}"),
            ProblemKind::BadLayout => write!(
                f,
                "the model file's {part} aren't written as an evenly indented list"
            ),
            ProblemKind::UnknownCurve => {
                f.write_str("the model file has a curve that this program doesn't know")
            }
            ProblemKind::OlderFormat => write!(
                f,
                "the model file has its {part} in an older form. Change something in the model on \
                 the radio, and it will save the new form"
            ),
            ProblemKind::Tabs => f.write_str("the model file is indented with tabs"),
        }
    }
}
