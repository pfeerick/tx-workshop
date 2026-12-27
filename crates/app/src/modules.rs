// SPDX-License-Identifier: GPL-3.0-or-later

//! The RF modules screen, with what happens when the signal is lost, and the
//! Trainer screen.

use std::rc::Rc;

use tx_workshop_model::{
    Error, FailsafeMode, FailsafePosition, MAX_FAILSAFE_POSITION, Model, Module, ModuleEdit,
    ModuleKind, ModuleSetting, ModuleSetup, ModuleType, MultiProtocol, PPM_DELAYS, PPM_FRAMES,
    Part, ProtocolOption, SettingValues, Switch, SwitchKind, TrainerEdit, TrainerMode,
};

use crate::describe::{self, Described};
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};
use crate::percent;

pub static PAGE: Page = Page {
    part: Part::Transmitter,
    id: "module",
    columns: PAGE_COLUMNS,
    heading: |_| "The modules that send the channels to the model.".into(),
    rows: |document| {
        let mut rows = rows(document);
        rows.retain(|row| row.number != TRAINER);
        rows
    },
    form,
    add: None,
};

pub static TRAINER_PAGE: Page = Page {
    part: Part::Transmitter,
    id: "trainer",
    columns: PAGE_COLUMNS,
    heading: |_| "Flying with a second radio, for a teacher and a student.".into(),
    rows: |document| {
        let mut rows = rows(document);
        rows.retain(|row| row.number == TRAINER);
        rows
    },
    form,
    add: None,
};

const PAGE_COLUMNS: &[(&str, f32)] = &[("Part", 200.), ("Mode", 160.), ("Settings", 0.)];

pub const INTERNAL: u8 = 1;
pub const EXTERNAL: u8 = 2;
pub const TRAINER: u8 = 3;
/// Where the lost signal's positions start, CH1 first.
pub const FIRST_POSITION: u8 = 10;
/// Written for the tests. It goes at the end of a model.
#[cfg(test)]
pub const TEST_MODULES: &str = "\
moduleData:
   1:
      type: TYPE_MULTIMODULE
      subType: 6,0
      channelsStart: 0
      channelsCount: 12
      failsafeMode: CUSTOM
trainerData:
   mode: SLAVE
";

const UNKNOWN: &str = "Unknown";

fn place_label(place: Module) -> &'static str {
    match place {
        Module::Internal => "Internal RF",
        Module::External => "External RF",
    }
}

fn kind_label(kind: &ModuleKind) -> String {
    match kind {
        ModuleKind::Off => "Off".into(),
        ModuleKind::Known(module) => module.label().into(),
        ModuleKind::Unknown(name) => format!("{UNKNOWN} ({name})"),
    }
}

fn failsafe_label(mode: Option<FailsafeMode>) -> &'static str {
    match mode {
        Some(FailsafeMode::NotSet) => "Not set",
        Some(FailsafeMode::Hold) => "Hold",
        Some(FailsafeMode::Custom) => "Custom",
        Some(FailsafeMode::NoPulses) => "No pulses",
        Some(FailsafeMode::Receiver) => "Receiver",
        None => UNKNOWN,
    }
}

fn trainer_label(mode: Option<TrainerMode>) -> &'static str {
    match mode {
        Some(TrainerMode::Off) => "Off",
        Some(TrainerMode::TeacherByCable) => "Master / Jack",
        Some(TrainerMode::StudentByCable) => "Slave / Jack",
        Some(TrainerMode::TeacherBySbusInBay) => "Master / SBUS Module",
        Some(TrainerMode::TeacherByPpmInBay) => "Master / CPPM Module",
        Some(TrainerMode::TeacherBySerialPort) => "Master / Serial",
        Some(TrainerMode::TeacherByBluetooth) => "Master / Bluetooth",
        Some(TrainerMode::StudentByBluetooth) => "Slave / Bluetooth",
        Some(TrainerMode::TeacherByMulti) => "Master / Multi",
        Some(TrainerMode::TeacherByCrossfire) => "Master / CRSF",
        None => UNKNOWN,
    }
}

/// The title of a setting, and what a check box for it says.
fn titles(setting: ModuleSetting, setup: &ModuleSetup) -> (&'static str, &'static str) {
    use ModuleSetting as S;
    match setting {
        S::Variant => match setup.module_type() {
            Some(ModuleType::Ppm | ModuleType::Sbus) => ("Telemetry", ""),
            Some(ModuleType::R9mPxx1 | ModuleType::R9mLitePxx1) => ("Region", ""),
            _ => ("Protocol", ""),
        },
        S::Protocol => ("Protocol", ""),
        S::Subtype => ("Subtype", ""),
        S::ProtocolOption => match setup.protocol_option() {
            Some(ProtocolOption::FineTune) => ("RF fine tune", ""),
            Some(ProtocolOption::VideoFrequency) => ("Video frequency", ""),
            Some(ProtocolOption::FixedId) => ("Fixed ID", ""),
            Some(ProtocolOption::ServoRate) => ("Servo update rate", ""),
            Some(ProtocolOption::Telemetry) => ("Telemetry", ""),
            Some(ProtocolOption::RfChannel) => ("RF channel", ""),
            Some(ProtocolOption::Other) | None => ("Option value", ""),
        },
        S::DsmFullThrow => ("Full throw", "Servos can move their full way"),
        S::DsmFastServos => ("Fast servos", "A new position every 11 ms, not 22"),
        S::DsmCloned => ("Cloned", "Uses the number of a cloned transmitter"),
        S::BindOnChannel => ("Bind on channel", "Binds when a channel says so"),
        S::LowPower => ("Low power", "On"),
        S::NoTelemetry => ("Disable telemetry", "On"),
        S::KeepsChannelOrder => ("Disable channel map", "On"),
        S::FrameLength => ("PPM frame", ""),
        S::PulseDelay => ("Pulse", ""),
        S::IsPulsePositive => ("Polarity", "Positive"),
        S::RefreshRate => ("Refresh rate", ""),
        S::IsNotInverted => ("Inversion", "Not inverted"),
        S::Speed => ("Baud rate", ""),
        S::ArmsWithSwitch => ("Arming", "With a switch"),
        S::HasRaw12Bits => ("Raw 12 bits", "On"),
        S::Power => ("RF power", ""),
        S::ReceiverOutput => ("Receiver output", ""),
        S::Transmission => ("Transmission", ""),
        S::Region => ("Region", ""),
        S::SendsAetr => ("Enable AETR", "Sends Ail, Ele, Thr, Rud"),
        S::Antenna => ("Antenna", ""),
    }
}

/// 22.5 ms, and half a millisecond for each step.
fn frame(steps: i32) -> String {
    format!("{} ms", percent::from_tenths(225 + 5 * steps))
}

fn pulse(steps: i32) -> String {
    format!("{} µs", 300 + 50 * steps)
}

/// The number of a setting that isn't a check box, as people read it.
fn number(setting: ModuleSetting, value: i32, setup: &ModuleSetup) -> String {
    match setting {
        ModuleSetting::FrameLength | ModuleSetting::RefreshRate => frame(value),
        ModuleSetting::PulseDelay => pulse(value),
        ModuleSetting::Protocol => {
            let known = u8::try_from(value).ok().and_then(MultiProtocol::find);
            known.map_or(format!("{UNKNOWN} ({value})"), |known| known.name.into())
        }
        ModuleSetting::ProtocolOption
            if setup.protocol_option() == Some(ProtocolOption::ServoRate) =>
        {
            format!("{} Hz", 50 + 5 * value)
        }
        _ => value.to_string(),
    }
}

/// Whether the setting is a number to type. The others have steps with names.
fn is_typed(setting: ModuleSetting, setup: &ModuleSetup) -> bool {
    match setting {
        ModuleSetting::Subtype => true,
        ModuleSetting::ProtocolOption => setup.protocol_option() != Some(ProtocolOption::ServoRate),
        _ => false,
    }
}

fn channel(index: i32, model: &Described) -> String {
    let channel = u32::try_from(index).ok();
    let name = channel.and_then(|channel| {
        let kind = tx_workshop_model::SourceKind::Channel(channel.try_into().ok()?);
        model.names.get(&kind).map(str::to_owned)
    });
    let own = describe::channel(channel);
    match name {
        Some(name) => format!("{own} {name}"),
        None => own,
    }
}

fn channel_range(first: i32, count: i32) -> String {
    format!("CH{} to CH{}", first + 1, first + count)
}

/// Everything about a module that is on, the most important first.
fn details(setup: &ModuleSetup, model: &Described) -> Vec<String> {
    let mut parts = Vec::new();
    let mut others = Vec::new();
    for (setting, values) in setup.settings(&model.hardware) {
        let (title, _) = titles(setting, setup);
        let value = setup.value(setting);
        let text = match (&values, value) {
            (SettingValues::OnOff, Some(0)) => continue,
            (SettingValues::OnOff, Some(_)) => title.to_owned(),
            (SettingValues::Choices(choices), Some(value)) => (choices.iter())
                .find(|(choice, _)| *choice == value)
                .map_or(format!("{title} {UNKNOWN}"), |(_, name)| name.clone()),
            (SettingValues::Range(_), Some(value)) => number(setting, value, setup),
            (_, None) => UNKNOWN.into(),
        };
        match setting {
            ModuleSetting::Variant | ModuleSetting::Protocol | ModuleSetting::Subtype => {
                parts.push(text);
            }
            ModuleSetting::ArmsWithSwitch => {
                let switch = model.names.switch_label(&setup.arming_switch);
                others.push(format!("Arming {switch}"));
            }
            _ if values == SettingValues::OnOff => others.push(text),
            _ => others.push(format!("{title} {text}")),
        }
    }
    parts.push(channel_range(setup.first_channel, setup.channels));
    if setup.receivers().is_some() {
        parts.push(format!("receiver {}", setup.receiver));
    }
    if setup.has_failsafe() {
        parts.push(format!("failsafe {}", failsafe_label(setup.failsafe)));
    }
    parts.extend(others);
    parts
}

fn position_text(position: FailsafePosition) -> String {
    match position {
        FailsafePosition::At(steps) => format!("{}%", percent::from_tenths(tenths(steps))),
        FailsafePosition::Hold => "Hold".into(),
        FailsafePosition::NoPulses => "No pulses".into(),
    }
}

/// Of a percent.
fn tenths(steps: i32) -> i32 {
    (f64::from(steps) * 1000. / f64::from(MAX_FAILSAFE_POSITION)).round() as i32
}

fn steps(tenths: i32) -> i32 {
    (f64::from(tenths) * f64::from(MAX_FAILSAFE_POSITION) / 1000.).round() as i32
}

/// The channels whose own position for a lost signal counts, from 0.
fn custom_channels(model: &Described) -> Vec<i32> {
    let is_sent = |channel: i32| {
        model.modules.iter().any(|setup| {
            let sent = setup.first_channel..setup.first_channel.saturating_add(setup.channels);
            setup.has_failsafe()
                && setup.failsafe == Some(FailsafeMode::Custom)
                && sent.contains(&channel)
        })
    };
    let count = i32::try_from(model.failsafe_positions.len()).unwrap_or(0);
    (0..count).filter(|channel| is_sent(*channel)).collect()
}

/// Each part's number, label, mode and settings.
fn parts(model: &Described) -> Vec<(u8, String, String, String)> {
    let mut parts = Vec::new();
    for (number, setup) in [INTERNAL, EXTERNAL].into_iter().zip(&model.modules) {
        let is_there = setup.place == Module::External
            || setup.kind != ModuleKind::Off
            || !model.hardware.radio.internal_modules().is_empty();
        if is_there {
            let details = match setup.module_type() {
                Some(_) => details(setup, model).join(", "),
                None => String::new(),
            };
            let label = place_label(setup.place).into();
            parts.push((number, label, kind_label(&setup.kind), details));
        }
    }
    for channel_number in custom_channels(model) {
        let index = usize::try_from(channel_number).unwrap_or(0);
        let position = model.failsafe_positions[index];
        parts.push((
            FIRST_POSITION + index as u8,
            format!("Failsafe {}", channel(channel_number, model)),
            position_text(position),
            String::new(),
        ));
    }
    let trainer = &model.trainer;
    let details = match trainer.mode {
        Some(TrainerMode::StudentByCable) => format!(
            "{}, {}, {}{}",
            channel_range(trainer.first_channel, trainer.channels),
            frame(trainer.frame_length),
            pulse(trainer.delay),
            if trainer.is_positive {
                ", positive"
            } else {
                ""
            }
        ),
        _ => String::new(),
    };
    let mode = trainer_label(trainer.mode).into();
    parts.push((TRAINER, "Trainer".into(), mode, details));
    parts
}

pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let parts = parts(model).into_iter();
    parts
        .map(|(number, label, mode, details)| {
            let text = match details.is_empty() {
                true => mode,
                false => format!("{mode}: {details}"),
            };
            (number, label, text)
        })
        .collect()
}

fn setup_of(number: u8, model: &Described) -> Option<&ModuleSetup> {
    match number {
        INTERNAL => Some(&model.modules[0]),
        EXTERNAL => Some(&model.modules[1]),
        _ => None,
    }
}

fn warnings(setup: &ModuleSetup, document: &Document) -> Vec<String> {
    let model = document.described();
    let choices = (document.model()).module_type_choices(setup.place, &model.hardware);
    let is_offered = match &setup.kind {
        ModuleKind::Off => true,
        ModuleKind::Known(module) => choices.contains(module),
        ModuleKind::Unknown(_) => false,
    };
    let mut warnings = Vec::new();
    if !is_offered {
        warnings.push(
            "The radio doesn't offer this type of module with its present settings, so it may \
             not send anything."
                .into(),
        );
    }
    if setup.module_type().is_some() && setup.first_channel.saturating_add(setup.channels) > 32 {
        warnings.push("Its last channel is past CH32.".into());
    }
    warnings
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let parts = parts(model).into_iter().zip(summaries(model));
    parts
        .map(|((number, label, mode, details), (_, _, text))| {
            let setup = setup_of(number, model);
            let is_off = match setup {
                Some(setup) => setup.kind == ModuleKind::Off,
                None => number == TRAINER && model.trainer.mode == Some(TrainerMode::Off),
            };
            Row {
                warnings: setup.map_or_else(Vec::new, |setup| warnings(setup, document)),
                used: !is_off,
                cells: vec![label.clone(), mode, details],
                ..Row::setting(number, label, text)
            }
        })
        .collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    if let Some(setup) = setup_of(number, model) {
        return module_form(setup, document);
    }
    match number.checked_sub(FIRST_POSITION) {
        Some(channel) => position_form(channel, model),
        None => trainer_form(document),
    }
}

/// The lists for the first and the last channel, of 32.
fn channel_controls<C, D>(
    (first, count): (i32, i32),
    firsts: impl Iterator<Item = i32>,
    counts: impl Iterator<Item = i32>,
    model: &Described,
    set_first: impl Fn(i32) -> C + 'static,
    set_count: impl Fn(i32) -> D + 'static,
) -> [Control; 2]
where
    C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
    D: FnOnce(&mut Model) -> Result<(), Error> + 'static,
{
    let last = |count: i32| channel(first.saturating_add(count) - 1, model);
    let firsts = firsts.map(|first| Choice::new(channel(first, model), first));
    let firsts = form::with_current(firsts.collect(), first, || channel(first, model));
    let counts = counts.filter(|count| first.saturating_add(*count) <= 32);
    let counts = counts.map(|count| Choice::new(last(count), count));
    let counts = form::with_current(counts.collect(), count, || last(count));
    [
        Control::choose("First channel", firsts, &first, set_first),
        Control::choose("Last channel", counts, &count, set_count),
    ]
}

fn module_form(setup: &ModuleSetup, document: &Document) -> Layout {
    let model = document.described();
    let place = setup.place;
    let hardware = Rc::new(model.hardware.clone());
    let set = move |edit| {
        let hardware = hardware.clone();
        move |model: &mut Model| model.edit_module(place, edit, &hardware)
    };

    let types = (document.model()).module_type_choices(place, &model.hardware);
    let mut kinds = vec![Choice::new("Off", ModuleKind::Off)];
    kinds.extend(types.into_iter().map(|module| {
        let kind = ModuleKind::Known(module);
        Choice::new(kind_label(&kind), kind)
    }));
    let kinds = form::with_current(kinds, setup.kind.clone(), || kind_label(&setup.kind));
    let mut first = vec![Control::choose("Mode", kinds, &setup.kind, {
        let set = set.clone();
        move |kind| {
            let change = match kind {
                ModuleKind::Off => Some(set(ModuleEdit::Type(None))),
                ModuleKind::Known(module) => Some(set(ModuleEdit::Type(Some(module)))),
                // Only there if it is the present one.
                ModuleKind::Unknown(_) => None,
            };
            move |model: &mut Model| change.map_or(Ok(()), |change| change(model))
        }
    })];
    let mut notes = Vec::new();
    if setup.module_type().is_none() {
        if place == Module::Internal {
            notes.push("Which module is built in is one of the radio's settings.".into());
        }
        return Layout {
            rows: vec![first],
            notes,
            ..Layout::default()
        };
    }

    let mut lists = Vec::new();
    let mut checks = Vec::new();
    for (setting, values) in setup.settings(&model.hardware) {
        let control = setting_control(setting, &values, setup, set.clone());
        match (setting, &values) {
            (ModuleSetting::Variant | ModuleSetting::Protocol | ModuleSetting::Subtype, _) => {
                first.push(control);
            }
            (ModuleSetting::ArmsWithSwitch, _) => {
                checks.push(control);
                if setup.value(setting) == Some(1) {
                    checks.push(arming_control(&setup.arming_switch, document, set.clone()));
                }
                notes.push("Arming with a switch needs ExpressLRS 4.0 or later.".into());
            }
            (ModuleSetting::Antenna, _) => {
                lists.push(control);
                notes.push(
                    "Connect an antenna before you choose External. Transmitting without one can \
                     damage the module."
                        .into(),
                );
            }
            (_, SettingValues::OnOff) => checks.push(control),
            _ => lists.push(control),
        }
    }

    let mut channels = Vec::new();
    let counts = setup.channel_counts();
    let is_fixed = counts.start() == counts.end();
    let [first_channel, last_channel] = channel_controls(
        (setup.first_channel, setup.channels),
        setup.first_channels(),
        counts,
        model,
        {
            let set = set.clone();
            move |first| set(ModuleEdit::FirstChannel(first))
        },
        {
            let set = set.clone();
            move |count| set(ModuleEdit::Channels(count))
        },
    );
    channels.push(first_channel);
    if is_fixed {
        notes.push(format!("It always sends {} channels.", setup.channels));
    } else {
        channels.push(last_channel);
    }

    let mut link = Vec::new();
    if let Some(receivers) = setup.receivers() {
        let set = set.clone();
        let text = setup.receiver.to_string();
        link.push(Control::text("Receiver number", text, "", move |text| {
            Ok(set(ModuleEdit::Receiver(whole(text, &receivers)?)))
        }));
        notes.push(
            "Give each model its own receiver number, so that a receiver only listens to its \
             own model."
                .into(),
        );
    }
    if setup.has_failsafe() {
        let modes = FailsafeMode::ALL.iter().map(|mode| Some(*mode));
        let modes = modes.map(|mode| Choice::new(failsafe_label(mode), mode));
        let modes = form::with_current(modes.collect(), setup.failsafe, || UNKNOWN.into());
        let set = set.clone();
        link.push(Control::choose(
            "Failsafe mode",
            modes,
            &setup.failsafe,
            move |mode| set(ModuleEdit::Failsafe(mode.unwrap_or(FailsafeMode::NotSet))),
        ));
        notes.push(match setup.failsafe {
            Some(FailsafeMode::Custom) => {
                "Failsafe: each channel goes to its own position, set below, when the signal is \
                 lost."
                    .into()
            }
            Some(FailsafeMode::NotSet) => "Failsafe isn't set, so the radio warns about it.".into(),
            _ => "Failsafe is what the receiver does when the signal is lost.".into(),
        });
    }
    if !setup.registered_receivers.is_empty() {
        let receivers = setup.registered_receivers.join(", ");
        notes.push(format!("Registered receivers: {receivers}."));
    }

    let mut rows = vec![first, channels, link, lists];
    for some in in_rows(checks) {
        rows.push(some);
    }
    rows.retain(|row| !row.is_empty());
    Layout {
        rows,
        notes,
        ..Layout::default()
    }
}

/// Check boxes with long texts, three in a row.
fn in_rows(mut controls: Vec<Control>) -> Vec<Vec<Control>> {
    let mut rows = Vec::new();
    while !controls.is_empty() {
        let rest = controls.split_off(controls.len().min(3));
        rows.push(controls);
        controls = rest;
    }
    rows
}

fn whole(text: &str, range: &std::ops::RangeInclusive<i32>) -> Result<i32, String> {
    let number = text.trim().parse().ok();
    number
        .filter(|number| range.contains(number))
        .ok_or_else(|| {
            let (lowest, highest) = (range.start(), range.end());
            format!("Type a whole number from {lowest} to {highest}")
        })
}

fn setting_control<C>(
    setting: ModuleSetting,
    values: &SettingValues,
    setup: &ModuleSetup,
    set: impl Fn(ModuleEdit) -> C + 'static,
) -> Control
where
    C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
{
    let (title, label) = titles(setting, setup);
    let now = setup.value(setting);
    let pick = move |value: i32| set(ModuleEdit::Setting(setting, value));
    let choices: Vec<_> = match values {
        SettingValues::OnOff => {
            return Control::check(title, label, now.is_some_and(|now| now != 0), move |on| {
                pick(on.into())
            });
        }
        SettingValues::Choices(choices) => (choices.iter())
            .map(|(value, name)| Choice::new(name.clone(), *value))
            .collect(),
        SettingValues::Range(range) if is_typed(setting, setup) => {
            let range = range.clone();
            let text = now.map(|now| now.to_string()).unwrap_or_default();
            return Control::text(title, text, "", move |text| Ok(pick(whole(text, &range)?)));
        }
        SettingValues::Range(range) => (range.clone())
            .filter(|value| {
                // The radio knows no names for the others.
                setting != ModuleSetting::Protocol
                    || u8::try_from(*value).is_ok_and(|n| MultiProtocol::find(n).is_some())
            })
            .map(|value| Choice::new(number(setting, value, setup), value))
            .collect(),
    };
    // Something that isn't offered is out of reach of every choice.
    let present = now.unwrap_or(i32::MIN);
    let choices = form::with_current(choices, present, || match now {
        Some(now) if matches!(values, SettingValues::Range(_)) => number(setting, now, setup),
        _ => UNKNOWN.into(),
    });
    let pick = Rc::new(pick);
    Control::choose(title, choices, &present, move |value| {
        let pick = pick.clone();
        move |model: &mut Model| match value == present {
            true => Ok(()),
            false => pick(value)(model),
        }
    })
}

fn arming_control<C>(
    now: &Switch,
    document: &Document,
    set: impl Fn(ModuleEdit) -> C + 'static,
) -> Control
where
    C: FnOnce(&mut Model) -> Result<(), Error> + 'static,
{
    let model = document.described();
    let names = &model.names;
    let switches = document.model().arming_switch_choices(&model.hardware);
    let mut choices = vec![Choice::new("---", SwitchKind::None)];
    let switches = switches.into_iter().map(|switch| switch.kind);
    let switches = switches.filter(|kind| *kind != SwitchKind::None);
    choices.extend(switches.map(|kind| {
        let label = names.switch_label(&kind.clone().into());
        Choice::new(label, kind)
    }));
    let Switch { inverted, kind } = now.clone();
    let choices = form::with_current(choices, kind.clone(), || {
        names.switch_label(&kind.clone().into())
    });
    let is_none = kind == SwitchKind::None;
    let set = Rc::new(move |switch| set(ModuleEdit::ArmingSwitch(switch)));
    Control::choose("Arming switch", choices, &kind.clone(), {
        let set = set.clone();
        move |kind: SwitchKind| {
            let inverted = inverted && kind != SwitchKind::None;
            set(Switch { inverted, kind })
        }
    })
    .with_check("Not", inverted, is_none, move |inverted| {
        let kind = kind.clone();
        set(Switch { inverted, kind })
    })
}

fn position_form(index: u8, model: &Described) -> Layout {
    let Some(now) = model.failsafe_positions.get(usize::from(index)).copied() else {
        return Layout::default();
    };
    let set = move |position| {
        move |model: &mut Model| model.set_failsafe_position(index.into(), position)
    };
    let place = match now {
        FailsafePosition::At(_) => now,
        _ => FailsafePosition::At(0),
    };
    let choices = vec![
        Choice::new("Position", place),
        Choice::new("Hold", FailsafePosition::Hold),
        Choice::new("No pulses", FailsafePosition::NoPulses),
    ];
    let mut controls = vec![Control::choose(
        "When the signal is lost",
        choices,
        &now,
        set,
    )];
    if let FailsafePosition::At(steps_now) = now {
        let text = percent::from_tenths(tenths(steps_now));
        controls.push(Control::text("Position", text, "%", move |text| {
            let tenths = percent::to_tenths(text)?;
            match (-1000..=1000).contains(&tenths) {
                true => Ok(set(FailsafePosition::At(steps(tenths)))),
                false => Err("Type a percentage from -100 to 100".into()),
            }
        }));
    }
    Layout {
        rows: vec![controls],
        ..Layout::default()
    }
}

fn trainer_form(document: &Document) -> Layout {
    let model = document.described();
    let trainer = &model.trainer;
    let hardware = Rc::new(model.hardware.clone());
    let set = move |edit| {
        let hardware = hardware.clone();
        move |model: &mut Model| model.edit_trainer(edit, &hardware)
    };
    let modes = document.model().trainer_mode_choices(&model.hardware);
    let modes = modes.into_iter().map(Some);
    let modes = modes.map(|mode| Choice::new(trainer_label(mode), mode));
    let modes = form::with_current(modes.collect(), trainer.mode, || {
        trainer_label(trainer.mode).into()
    });
    let mut rows = vec![vec![Control::choose("Mode", modes, &trainer.mode, {
        let set = set.clone();
        move |mode| set(TrainerEdit::Mode(mode.unwrap_or(TrainerMode::Off)))
    })]];
    if trainer.mode == Some(TrainerMode::StudentByCable) {
        let channels = channel_controls(
            (trainer.first_channel, trainer.channels),
            0..=(32 - trainer.channels).max(0),
            4..=16,
            model,
            {
                let set = set.clone();
                move |first| set(TrainerEdit::FirstChannel(first))
            },
            {
                let set = set.clone();
                move |count| set(TrainerEdit::Channels(count))
            },
        );
        rows.push(channels.into());
        let steps = |range: std::ops::RangeInclusive<i32>, now: i32, name: fn(i32) -> String| {
            let choices = range.map(|steps| Choice::new(name(steps), steps));
            form::with_current(choices.collect(), now, || name(now))
        };
        let (length, delay) = (trainer.frame_length, trainer.delay);
        rows.push(vec![
            Control::choose("PPM frame", steps(PPM_FRAMES, length, frame), &length, {
                let set = set.clone();
                move |length| set(TrainerEdit::FrameLength(length))
            })
            .medium(),
            Control::choose("Pulse", steps(PPM_DELAYS, delay, pulse), &delay, {
                let set = set.clone();
                move |delay| set(TrainerEdit::Delay(delay))
            })
            .medium(),
            Control::check("Polarity", "Positive", trainer.is_positive, move |on| {
                set(TrainerEdit::IsPositive(on))
            }),
        ]);
    }
    let is_teacher = !matches!(
        trainer.mode,
        Some(TrainerMode::Off | TrainerMode::StudentByCable | TrainerMode::StudentByBluetooth)
    );
    let mut notes = vec![
        "Master is the radio that is connected to the model, and slave the other one.".to_owned(),
    ];
    if is_teacher {
        notes.push("A Trainer special function hands the sticks over to the other radio.".into());
    }
    if trainer.mode.is_some_and(TrainerMode::uses_bay) {
        notes.push("This uses the module bay, so no external module can be on.".into());
    }
    Layout {
        rows,
        notes,
        ..Layout::default()
    }
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;
    use crate::test_card::TestCard;

    fn document() -> Document {
        let settings = RadioSettings::from_bytes(b"board: t15\ninternalModule: TYPE_CROSSFIRE\n");
        Document::new(TestCard::new().model(), &settings)
    }

    fn texts(document: &Document) -> Vec<String> {
        rows(document).into_iter().map(|row| row.summary).collect()
    }

    fn edit(document: &mut Document, place: Module, edit: ModuleEdit) {
        let hardware = document.hardware().clone();
        document
            .edit(|model| model.edit_module(place, edit, &hardware))
            .unwrap();
    }

    #[test]
    fn describes_modules_and_the_trainer() {
        let mut document = document();
        assert_eq!(
            texts(&document),
            ["Internal RF: Off", "External RF: Off", "Trainer: Off"]
        );
        let internal = ModuleEdit::Type(Some(ModuleType::Crossfire));
        edit(&mut document, Module::Internal, internal);
        edit(&mut document, Module::Internal, ModuleEdit::Receiver(12));
        let external = ModuleEdit::Type(Some(ModuleType::XjtPxx1));
        edit(&mut document, Module::External, external);
        edit(&mut document, Module::External, ModuleEdit::Channels(8));
        let failsafe = ModuleEdit::Failsafe(FailsafeMode::Custom);
        edit(&mut document, Module::External, failsafe);
        for (channel, position) in [
            (0, FailsafePosition::At(-1024)),
            (1, FailsafePosition::Hold),
        ] {
            document
                .edit(|model| model.set_failsafe_position(channel, position))
                .unwrap();
        }
        let texts = texts(&document);
        assert_eq!(texts.len(), 11, "{texts:?}");
        assert_eq!(texts[0], "Internal RF: CRSF: CH1 to CH16, receiver 12");
        assert_eq!(
            texts[1],
            "External RF: XJT: D16, CH1 to CH8, receiver 0, failsafe Custom"
        );
        assert_eq!(texts[2], "Failsafe CH1: -100%");
        assert_eq!(texts[3], "Failsafe CH2: Hold");
        assert_eq!(texts[4], "Failsafe CH3: 0%");
        assert!(rows(&document).iter().all(|row| row.warnings.is_empty()));
    }

    #[test]
    fn positions_come_back_as_typed() {
        for typed in -1000..=1000 {
            assert_eq!(tenths(steps(typed)), typed);
        }
    }

    #[test]
    fn names_steps() {
        assert_eq!(frame(0), "22.5 ms");
        assert_eq!(frame(-31), "7 ms");
        assert_eq!(pulse(-4), "100 µs");
    }
}
