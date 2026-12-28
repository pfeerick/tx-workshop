// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads and edits a radio's SD card for TX Workshop.
//!
//! - [`Card`] opens an SD card folder and finds the selected model. It also
//!   creates, copies, deletes and restores models. [`ModelList`] has all of them
//!   with their labels, which [`Card`] renames, deletes and sorts, and
//!   [`ThemeList`] the themes with their screenshots. [`MockScreen`]s show what
//!   a theme looks like on a radio.
//! - [`Model`] reads a model's mixes, inputs, outputs, curves, flight modes,
//!   global variables, logical switches, special functions, timers, main
//!   settings, telemetry, transmitter modules, trainer, helicopter mix, USB
//!   joystick, mixer scripts, which pages the radio shows, main screens and
//!   telemetry screens, edits them, and saves them without touching any other
//!   setting in the file. It also copies lines to other places and models.
//! - [`RadioSettings`] turns `RADIO/radio.yml` into readable text.
//! - [`RadioFile`] changes the settings in that file, and saves them after
//!   trying them in a simulated radio and keeping a copy in [`RadioBackups`].
//!
//! Reading and saving wait for the file to stop changing, so they can block for
//! a few seconds. Call them away from the user interface thread.

mod amount;
mod button;
mod card;
mod card_file;
mod card_models;
mod checksum;
mod codes;
mod colour;
mod copied_lines;
mod curve;
mod custom_curve;
mod error;
mod flight_mode;
mod global_variable;
mod helicopter;
mod input;
mod item;
mod labels;
mod line_uses;
mod logical_switch;
mod lua_text;
mod main_screen;
mod mix;
mod mixer_script;
mod mock_screen;
mod model;
mod model_backup;
mod model_list;
mod module_setup;
mod module_type;
mod multi_protocol;
mod names;
mod new_card;
mod on_card;
mod output;
mod page;
mod part;
mod plain_radio_list;
mod preflight;
mod radio;
mod radio_backup;
mod radio_control;
mod radio_fields;
mod radio_file;
mod radio_list;
mod radio_support;
mod radio_transfer;
mod radio_trial;
mod radios;
mod screen_layout;
mod script_file;
mod section;
mod setup;
mod source_number;
mod special_function;
mod storage;
mod telemetry;
mod telemetry_screen;
mod text;
mod theme;
mod timer;
mod tone;
mod trainer;
mod usb_joystick;
mod widget;

pub use amount::Amount;
pub use button::{
    BUTTON_GROUPS, Button, ButtonEdit, ButtonKind, ButtonStart, MAX_BUTTON_NAME_BYTES,
};
pub use card::{Card, ModelEntry};
pub use card_file::{FileKind, FileList};
pub use card_models::{ModelCopy, NewModel, checklist_names};
pub use colour::{Colour, ThemeColours};
pub use copied_lines::{
    CopiedLines, LineId, LineKind, PasteNote, PasteOutcome, PastePlace, Pasted,
};
pub use curve::{CURVES, Curve, CurveFunction};
pub use custom_curve::{
    CURVE_SLOPES, CustomCurve, CustomCurveEdit, MAX_CURVE_NAME_BYTES, MAX_CURVE_NUMBERS,
    MAX_CURVE_POINTS, MIN_CURVE_POINTS,
};
pub use error::Error;
pub use flight_mode::{
    FlightMode, FlightModeEdit, FlightModeTrim, MAX_EXTENDED_TRIM, MAX_FADE,
    MAX_FLIGHT_MODE_NAME_BYTES, MAX_TRIM, TRIMS, TrimUse,
};
pub use global_variable::{
    GlobalValue, GlobalVariable, GlobalVariableEdit, MAX_GLOBAL_VALUE,
    MAX_GLOBAL_VARIABLE_NAME_BYTES,
};
pub use helicopter::{
    Helicopter, HelicopterEdit, SWASH_RINGS, SWASH_WEIGHTS, SwashControl, SwashInput, Swashplate,
};
pub use input::{
    INPUTS, InputEdit, InputLine, InputLineId, InputTrim, MAX_INPUT_LINES, MAX_INPUT_NAME_BYTES,
    MAX_INPUT_PERCENT, MAX_SCALE, Side,
};
pub use labels::{LabelLanguage, MAX_LABEL_BYTES, label_fits};
pub use line_uses::NoteKind;
pub use logical_switch::{
    Combination, Comparison, Condition, EdgeEnd, LOGICAL_SWITCHES, LogicalSwitch,
    LogicalSwitchEdit, MAX_EDGE_END, MAX_LOGICAL_TIME, SourceComparison, nearest_time,
};
pub use main_screen::{
    MAIN_SCREENS, MainScreen, Panel, ScreenBar, ScreenEdit, ScreenOptions, TopBarEdit, TopBarPlace,
};
pub use mix::{
    FLIGHT_MODES, MAX_NAME_BYTES, MAX_PERCENT, MAX_TIME, Mix, MixEdit, MixId, Multiplex, TimeUnit,
};
pub use mixer_script::{
    MAX_SCRIPT_LINKS, MAX_SCRIPT_NAME_BYTES, MixerScript, MixerScriptEdit, ScriptInput,
    ScriptState, ScriptValue,
};
pub use mock_screen::{MockScreen, MockShape, TextAlign};
pub use model::{
    CHANNELS, DiskState, MAX_MIXES, MAX_REGISTRATION_ID_BYTES, Model, Overwrite, SaveOutcome,
};
pub use model_backup::{CopiedModel, CopyState, ModelBackup};
pub use model_list::{LabelMatch, ModelList, ModelOrder, have_same_labels};
pub use module_setup::{
    FailsafeMode, FailsafePosition, MAX_FAILSAFE_POSITION, ModuleEdit, ModuleKind, ModuleSetting,
    ModuleSetup, SettingValues,
};
pub use module_type::{Access, Bluetooth, ModuleBay, ModuleSupport, ModuleType, SpeedOrder};
pub use multi_protocol::{MultiProtocol, ProtocolOption};
pub use names::{
    Knob, Numbered, Position, Reading, Source, SourceKind, SourceNames, Stick, Support, Switch,
    SwitchKind, SwitchLetter, TrimButton,
};
pub use new_card::NewCard;
pub use output::{
    DEFAULT_CENTER, Limit, MAX_CENTER_SHIFT, MAX_EXTENDED_LIMIT, MAX_LIMIT, MAX_SUBTRIM, Output,
    OutputEdit,
};
pub use page::{Page, PageChoice};
pub use part::{Part, PartProblem, ProblemKind};
pub use preflight::{
    CheckEdit, CheckedSwitch, KNOB_CHECK_STEPS, KnobCheck, KnobChecks, PreflightChecks,
};
pub use radio::{RadioSettings, STICK_MODES, Setting, SettingGroup};
pub use radio_backup::{Keep, RadioBackup, RadioBackups, RadioCopy};
pub use radio_control::{RadioChoice, RadioControl, RadioNumber, RadioUnit, RadioValue};
pub use radio_file::{
    ModelsOwnerId, ModelsWithoutId, RadioChange, RadioDifference, RadioDiskState, RadioFile,
    RadioSaveOutcome,
};
pub use radio_transfer::RadioContents;
pub use radio_trial::RadioTrial;
pub use radios::{GX12, Hardware, KnobPlace, KnobType, RadioType, SwitchType, T15, TX16S_MK3};
pub use screen_layout::{Area, ScreenLayout, ScreenPlan};
pub use script_file::{
    MAX_SCRIPT_FILE_BYTES, SCRIPT_INPUTS, SCRIPT_OUTPUTS, ScriptField, ScriptFieldKind, ScriptFile,
    ScriptForm,
};
pub use setup::{
    ModelSetup, SetupEdit, StickFilter, TrimDisplay, TrimStep, throttle_source_choices,
};
pub use special_function::{
    Action, Adjustment, MAX_FILE_NAME_BYTES, MAX_HAPTIC_PATTERN, MAX_LOG_INTERVAL, MAX_REPEAT,
    MAX_TIMER, Module, PlainAction, Repeat, ResetTarget, SPECIAL_FUNCTIONS, Sound, SpecialFunction,
    SpecialFunctionEdit, TrainerControl,
};
pub use storage::{is_blank, read_all_settled};
pub use telemetry::{
    BatteryCell, CLIMB_CENTERS, CLIMB_SPEEDS, COMBINED_SOURCES, Calculation, ClimbTones,
    MAX_PRECISION, MAX_SENSOR_NAME_BYTES, MAX_SENSOR_NUMBER, MAX_SIGNAL_ALARM, Sensor,
    SensorCombination, SensorEdit, SensorKind, SensorSource, TelemetryEdit, TelemetrySetup, Unit,
};
pub use telemetry_screen::{
    MAX_TELEMETRY_SCRIPT_BYTES, TELEMETRY_LINES, TELEMETRY_SCREENS, TelemetryBar, TelemetryScreen,
    TelemetryScreenEdit, TelemetryScreenKind,
};
pub use theme::{CardTheme, MAX_THEME_FOLDER_BYTES, Theme, ThemeList, ThemePictures, ThemeProblem};
pub use timer::{
    COUNTDOWN_STARTS, CountdownSound, MAX_TIMER_START, TIMERS, Timer, TimerEdit, TimerMemory,
    TimerMode,
};
pub use tone::Tone;
pub use trainer::{PPM_DELAYS, PPM_FRAMES, Trainer, TrainerEdit, TrainerMode};
pub use usb_joystick::{
    ControlAxis, JOYSTICK_BUTTONS, JOYSTICK_CHANNELS, JoystickAxis, JoystickChannel,
    JoystickCircles, JoystickKind, JoystickPress, JoystickRole, MAX_JOYSTICK_POSITIONS, UsbEdit,
    UsbMode, UsbSetup,
};
pub use widget::{
    MAX_WIDGET_TEXT_BYTES, Widget, WidgetEdit, WidgetSetting, WidgetSettingKind, WidgetType,
    WidgetTypes, WidgetValue,
};
