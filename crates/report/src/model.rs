// SPDX-License-Identifier: GPL-3.0-or-later

//! The report of a model.

use jiff::civil::Date;
use tx_workshop_describe::{Described, Item, ItemKind, Setting, curves, global_variables};
use tx_workshop_model::{GlobalValue, GlobalVariable, Model, Part, PartProblem, RadioType};

use crate::content::{Block, Cell, Drawing, Fact, Report, Row, Section, Table};

/// The model as it is in the app, with changes that aren't saved yet.
/// `described` has to be of the same model. `board` is what the radio's settings
/// call the radio, if they are there. See
/// [`RadioSettings::board`](tx_workshop_model::RadioSettings::board).
pub fn model_report(
    model: &Model,
    described: &Described,
    board: Option<&str>,
    date: Date,
) -> Report {
    let writer = Writer { model, described };
    // For other radios, the app uses the names and limits of this one.
    let used = described.radio.name;
    let radio = match board {
        Some(board) if RadioType::for_board(board).is_none() => {
            format!("{board}, shown as if it were the {used}, so some names may be wrong")
        }
        Some(_) => used.into(),
        None => format!("Not known. The names are those of the {used}."),
    };
    let mut facts = vec![Fact::new("Radio", radio)];
    if let Some(file) = model.path().file_name() {
        let file = file.to_string_lossy();
        let text = match model.has_changes() {
            true => format!("{file}, with changes that aren't saved yet"),
            false => file.into_owned(),
        };
        facts.push(Fact::new("File", text));
    }
    if let Some(version) = model.firmware_version() {
        facts.push(Fact::new("Saved by version", version));
    }
    facts.push(Fact::new("Report made on", written(date)));

    let mut sections = vec![writer.setup()];
    let mut unused = Vec::new();
    for (title, part, blocks) in writer.parts() {
        let blocks = match model.problem(part) {
            Some(problem) => vec![Block::Note(format!(
                "This can't be shown, because {problem}."
            ))],
            None => writer.with_unknown_formats(part, blocks),
        };
        match blocks.is_empty() {
            true => unused.push(title),
            false => sections.push(Section {
                title: title.into(),
                blocks,
            }),
        }
    }
    if !unused.is_empty() {
        let unused = unused.join(", ").to_lowercase();
        sections.push(Section {
            title: String::new(),
            blocks: vec![Block::Note(format!("Not set up in this model: {unused}."))],
        });
    }
    Report {
        title: described.setup.name.trim().into(),
        subtitle: "Model settings".into(),
        facts,
        picture: None,
        sections,
    }
}

pub fn written(date: Date) -> String {
    date.strftime("%-d %B %Y").to_string()
}

fn fact(setting: &Setting) -> Fact {
    Fact::new(&setting.label, &setting.value)
}

fn facts(title: impl Into<String>, settings: &[Setting]) -> Block {
    Block::Facts {
        title: title.into(),
        facts: settings.iter().map(fact).collect(),
    }
}

/// A setting with its title. A tick needs no more than that.
fn with_title(setting: &Setting) -> String {
    match setting.value.as_str() {
        "Yes" => setting.label.clone(),
        value => format!("{}: {value}", setting.label),
    }
}

/// Such as `SA up`.
fn in_a_list(setting: &Setting) -> String {
    format!("{} {}", setting.label, setting.value.to_lowercase())
}

/// A column with one of the settings.
struct Column {
    key: &'static str,
    usual: Usual,
}

/// What a column does with values that are as usual.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Usual {
    /// It shows them like any other.
    Shown,
    /// It is only there if a row has another value, and is empty in the others.
    /// This is for settings where that can only mean one thing.
    Empty,
    /// The same, but the others have the value in grey.
    Quiet,
}

const fn fixed(key: &'static str) -> Column {
    let usual = Usual::Shown;
    Column { key, usual }
}

const fn if_used(key: &'static str) -> Column {
    let usual = Usual::Empty;
    Column { key, usual }
}

const fn if_any(key: &'static str) -> Column {
    let usual = Usual::Quiet;
    Column { key, usual }
}

const NAME: &str = "name";

/// Items as the rows of a table. Settings that have no column are in the last
/// one, unless they are as usual. `more` gives further texts for that.
fn table(
    first: &str,
    items: &[&Item],
    columns: &[Column],
    more: impl Fn(usize) -> Vec<String>,
) -> Table {
    let titles = columns.iter().filter_map(|column| {
        let settings = || items.iter().filter_map(|item| item.get(column.key));
        let is_there =
            column.usual == Usual::Shown || settings().any(|setting| !setting.is_default);
        // Some sensors have other titles for the same setting. The column is for
        // those that most of them have.
        let count = |title: &str| settings().filter(|other| other.label == title).count();
        let mut title = settings().next()?.label.as_str();
        for setting in settings() {
            if count(&setting.label) > count(title) {
                title = &setting.label;
            }
        }
        is_there.then(|| (column, title.to_owned()))
    });
    let columns: Vec<_> = titles.collect();
    let is_in = |setting: &Setting, (column, title): &(&Column, String)| {
        column.key == setting.key.name && *title == setting.label
    };
    let others = items.iter().enumerate().map(|(place, item)| {
        let settings = item.settings.iter().filter(|setting| {
            let has_column = columns.iter().any(|column| is_in(setting, column));
            !setting.is_default && setting.key.name != NAME && !has_column
        });
        let mut texts: Vec<_> = settings.map(with_title).collect();
        texts.extend(more(place));
        texts.join("; ")
    });
    let others: Vec<_> = others.collect();
    let has_others = others.iter().any(|text| !text.is_empty());

    let mut last = None;
    let rows = items.iter().zip(others).map(|(item, others)| {
        let mut cells = vec![label(item)];
        cells.extend(columns.iter().map(|column| {
            let setting = item.get(column.0.key);
            let Some(setting) = setting.filter(|setting| is_in(setting, column)) else {
                return Cell::default();
            };
            match column.0.usual {
                Usual::Empty if setting.is_default => Cell::default(),
                usual => Cell {
                    is_quiet: usual == Usual::Quiet && setting.is_default,
                    ..setting.value.clone().into()
                },
            }
        }));
        if has_others {
            cells.push(others.into());
        }
        let id = (item.id.kind, item.id.number);
        Row {
            cells,
            continues: last.replace(id) == Some(id),
        }
    });
    let rows = rows.collect();
    let titles = columns.iter().map(|(_, title)| title.clone());
    let mut titles: Vec<_> = std::iter::once(first.into()).chain(titles).collect();
    if has_others {
        titles.push("Other settings".into());
    }
    Table {
        title: String::new(),
        columns: titles,
        rows,
    }
}

fn nothing(_: usize) -> Vec<String> {
    Vec::new()
}

/// The radio's name for the item, and what the person called it.
fn label(item: &Item) -> Cell {
    Cell {
        text: item.label.clone(),
        name: item.name.clone(),
        is_quiet: false,
    }
}

fn of_kind(items: &[Item], kind: ItemKind) -> Vec<&Item> {
    items.iter().filter(|item| item.id.kind == kind).collect()
}

/// Those that do something, and those in which someone set something even so.
fn in_use(items: &[Item], kind: ItemKind) -> Vec<&Item> {
    let mut items = of_kind(items, kind);
    items.retain(|item| {
        let is_set = |setting: &Setting| !setting.is_default && !setting.is_stored;
        item.is_used || item.settings.iter().any(is_set)
    });
    items
}

/// Tables with the special functions of a model or the global ones of a radio.
pub fn functions(items: &[Item]) -> Vec<Block> {
    let used = in_use(items, ItemKind::SpecialFunction);
    if used.is_empty() {
        return Vec::new();
    }
    let columns = [
        fixed("switch"),
        fixed("function"),
        fixed("value"),
        if_used("repeat"),
    ];
    vec![Block::Table(table("Number", &used, &columns, nothing))]
}

struct Writer<'a> {
    model: &'a Model,
    described: &'a Described,
}

impl Writer<'_> {
    fn items(&self, part: Part) -> Vec<Item> {
        self.described.items(part)
    }

    /// Why some of these parts can't be read.
    fn problem(&self, parts: &[Part]) -> Option<PartProblem> {
        parts.iter().find_map(|part| self.model.problem(*part))
    }

    /// With a note if numbers in the part belong to something that can't be read,
    /// which knows how to write them.
    fn with_unknown_formats(&self, part: Part, mut blocks: Vec<Block>) -> Vec<Block> {
        let compared = [
            Part::LogicalSwitches,
            Part::SpecialFunctions,
            Part::TelemetryScreens,
        ];
        if blocks.is_empty() || !compared.contains(&part) {
            return blocks;
        }
        for (other, what) in [
            (Part::GlobalVariables, "global variables"),
            (Part::Telemetry, "sensors"),
        ] {
            if self.model.problem(other).is_some() {
                let note = format!(
                    "Numbers for {what} are as in the file, without their decimals and unit, \
                     because the {what} can't be read."
                );
                blocks.insert(0, Block::Note(note));
            }
        }
        blocks
    }

    /// The parts with a page of their own, in the order of the app's list.
    fn parts(&self) -> Vec<(&'static str, Part, Vec<Block>)> {
        let mut parts = vec![
            ("Flight modes", Part::FlightModes, self.flight_modes()),
            ("Inputs", Part::Inputs, self.inputs()),
            ("Mixes", Part::Mixes, self.mixes()),
            ("Outputs", Part::Outputs, self.outputs()),
            ("Curves", Part::Curves, self.curves()),
            (
                "Global variables",
                Part::GlobalVariables,
                self.global_variables(),
            ),
            (
                "Logical switches",
                Part::LogicalSwitches,
                self.logical_switches(),
            ),
            (
                "Special functions",
                Part::SpecialFunctions,
                functions(&self.items(Part::SpecialFunctions)),
            ),
        ];
        if self.described.radio.mixer_scripts() > 0 {
            parts.push(("Mixer scripts", Part::Scripts, self.scripts()));
        }
        parts.push(("Telemetry", Part::Telemetry, self.telemetry()));
        parts.push(match self.described.radio.has_colour_screen {
            true => (
                "Main screens",
                Part::MainScreens,
                self.screens(Part::MainScreens),
            ),
            false => (
                "Telemetry screens",
                Part::TelemetryScreens,
                self.screens(Part::TelemetryScreens),
            ),
        });
        parts
    }

    /// Everything on the page Model setup, in the same order.
    fn setup(&self) -> Section {
        let radio = self.described.radio;
        let items = self.items(Part::Setup);
        let [general, trims, throttle, other] = items.as_slice() else {
            return Section::default();
        };
        let mut blocks = Vec::new();
        let mut add = |part: Part, more: Vec<Block>| {
            let Some(problem) = self.model.problem(part) else {
                blocks.extend(more);
                return;
            };
            let note = Block::Note(format!("The {part} can't be shown, because {problem}."));
            if !blocks.contains(&note) {
                blocks.push(note);
            }
        };
        let (title, own) = match radio.has_labels() {
            true => ("Name and labels", general.settings.clone()),
            false => {
                let own = general.settings.iter();
                let own = own.filter(|setting| setting.key.name != "labels");
                ("Name", own.cloned().collect())
            }
        };
        add(Part::Setup, vec![facts(title, &own)]);
        add(Part::Transmitter, self.transmitter());
        add(Part::Timers, self.timers());
        add(Part::Checks, self.checks());
        let mut trims = trims.settings.clone();
        // On this page too, although the file has it with the flight modes.
        if self.model.problem(Part::FlightModes).is_none() {
            let items = self.items(Part::FlightModes);
            let limits = of_kind(&items, ItemKind::TrimLimits);
            trims.extend(limits.into_iter().flat_map(|item| item.settings.clone()));
        }
        add(Part::Setup, vec![facts("Trims", &trims)]);
        if radio.button_count() > 0 {
            add(Part::Buttons, self.buttons());
        }
        add(Part::Setup, vec![facts("Throttle", &throttle.settings)]);
        add(Part::Pages, self.pages());
        add(Part::Usb, self.usb());
        add(Part::Setup, vec![facts("Other", &other.settings)]);
        if radio.has_helicopter {
            let items = self.items(Part::Helicopter);
            let heli = in_use(&items, ItemKind::Helicopter);
            let heli = heli.iter().map(|item| facts("Heli", &item.settings));
            add(Part::Helicopter, heli.collect());
        }
        Section {
            title: "Model setup".into(),
            blocks,
        }
    }

    fn transmitter(&self) -> Vec<Block> {
        let items = self.items(Part::Transmitter);
        let modules = of_kind(&items, ItemKind::Module);
        let mut blocks: Vec<_> = modules
            .iter()
            .map(|module| facts(&module.label, &module.settings))
            .collect();
        let positions = of_kind(&items, ItemKind::Failsafe);
        if !positions.is_empty() {
            let positions = positions.iter().map(|item| {
                let place = item.settings.first().map_or("", |setting| &setting.value);
                Fact::new(self.channel(item), place)
            });
            blocks.push(Block::Facts {
                title: "Failsafe positions".into(),
                facts: positions.collect(),
            });
        }
        let trainer = of_kind(&items, ItemKind::Trainer);
        blocks.extend(trainer.iter().map(|item| facts("Trainer", &item.settings)));
        blocks
    }

    /// A channel with its name from the outputs.
    fn channel(&self, item: &Item) -> String {
        let outputs = &self.described.outputs;
        let output = outputs
            .iter()
            .find(|row| row.output.channel + 1 == item.id.number);
        let name = output.map_or("", |row| row.output.name.trim());
        format!("{} {name}", item.label).trim_end().into()
    }

    fn timers(&self) -> Vec<Block> {
        let items = self.items(Part::Timers);
        let used = in_use(&items, ItemKind::Timer);
        if used.is_empty() {
            return vec![Block::Facts {
                title: "Timers".into(),
                facts: vec![Fact::new("Mode", "All off")],
            }];
        }
        let columns = [
            fixed("mode"),
            if_used("switch"),
            fixed("start"),
            if_any("direction"),
            if_used("countdown"),
            if_used("persistent"),
        ];
        vec![Block::Table(Table {
            title: "Timers".into(),
            ..table("Timer", &used, &columns, nothing)
        })]
    }

    fn checks(&self) -> Vec<Block> {
        let items = self.items(Part::Checks);
        let mut facts = Vec::new();
        for item in &items {
            let checked = item.settings.iter().filter(|setting| !setting.is_default);
            match item.label.as_str() {
                // One fact for all of them, because there can be many.
                "Switches" => {
                    let texts: Vec<_> = checked.map(in_a_list).collect();
                    facts.push(Fact::new(
                        &item.label,
                        match texts.is_empty() {
                            true => "Not checked".into(),
                            false => texts.join(", "),
                        },
                    ));
                }
                "Pots & sliders" => {
                    let mode = item.settings.first().map_or("", |setting| &setting.value);
                    let places: Vec<_> = (checked.filter(|setting| setting.key.name == "knob"))
                        .map(in_a_list)
                        .collect();
                    let text = match places.is_empty() {
                        true => mode.into(),
                        false => format!("{mode}: {}", places.join(", ")),
                    };
                    facts.push(Fact::new(&item.label, text));
                }
                _ => facts.extend(item.settings.iter().map(fact)),
            }
        }
        vec![Block::Facts {
            title: "Pre-start checks".into(),
            facts,
        }]
    }

    fn buttons(&self) -> Vec<Block> {
        let items = self.items(Part::Buttons);
        let buttons = of_kind(&items, ItemKind::Button);
        let columns = [
            fixed("type"),
            fixed("group"),
            fixed("start"),
            if_any("on colour"),
            if_any("off colour"),
        ];
        let mut blocks = vec![Block::Table(Table {
            title: "Customizable switches".into(),
            ..table("Switch", &buttons, &columns, nothing)
        })];
        let groups = of_kind(&items, ItemKind::ButtonGroup);
        blocks.extend((groups.iter()).map(|group| facts(&group.label, &group.settings)));
        blocks
    }

    fn pages(&self) -> Vec<Block> {
        let items = self.items(Part::Pages);
        let own = items.iter().flat_map(|item| &item.settings);
        let own: Vec<_> = own.filter(|setting| !setting.is_default).collect();
        let mut facts: Vec<_> = own.iter().map(|setting| fact(setting)).collect();
        if facts.is_empty() {
            facts.push(Fact::new("All pages", "As in the radio's settings"));
        }
        vec![Block::Facts {
            title: "Enabled features".into(),
            facts,
        }]
    }

    fn usb(&self) -> Vec<Block> {
        let items = self.items(Part::Usb);
        let mut blocks: Vec<_> = of_kind(&items, ItemKind::Usb)
            .iter()
            .map(|item| facts(&item.label, &item.settings))
            .collect();
        let channels = in_use(&items, ItemKind::UsbChannel);
        if !channels.is_empty() {
            let roles = channels.iter().map(|item| {
                let text = |key| item.get(key).map_or("", |setting| setting.value.as_str());
                let inverted = match text("inverted") {
                    "Yes" => ", inverted",
                    _ => "",
                };
                Fact::new(self.channel(item), format!("{}{inverted}", text("role")))
            });
            blocks.push(Block::Facts {
                title: "On the computer".into(),
                facts: roles.collect(),
            });
        }
        blocks
    }

    fn flight_modes(&self) -> Vec<Block> {
        let items = self.items(Part::FlightModes);
        let modes = of_kind(&items, ItemKind::FlightMode);
        // The variables have a table of their own.
        let own = |item: &&Item| {
            let own = item
                .settings
                .iter()
                .filter(|own| own.key.name != "variable");
            own.filter(|setting| !setting.is_default).count() > 0
        };
        let used: Vec<_> = (modes.iter())
            .filter(|item| item.id.number == 0 || own(item))
            .map(|item| Item {
                settings: (item.settings.iter())
                    .filter(|setting| !matches!(setting.key.name, "variable" | "trim"))
                    .cloned()
                    .collect(),
                ..(**item).clone()
            })
            .collect();
        if used.len() < 2 && !modes.first().is_some_and(own) {
            return Vec::new();
        }
        let used: Vec<_> = used.iter().collect();
        let columns = [if_used("switch"), fixed("fade in"), fixed("fade out")];
        let mut blocks = vec![Block::Table(table("Flight mode", &used, &columns, nothing))];

        let trims = |item: &Item| -> Vec<Setting> {
            let trims = item.settings.iter();
            let trims = trims.filter(|setting| setting.key.name == "trim");
            trims.cloned().collect()
        };
        let shown = (modes.iter()).filter(|item| used.iter().any(|used| used.id == item.id));
        let shown: Vec<_> = shown.map(|item| (label(item), trims(item))).collect();
        let is_plain = |(_, trims): &(_, Vec<Setting>)| trims.iter().all(|trim| trim.is_default);
        if !shown.iter().all(is_plain) {
            let titles = shown.first().into_iter().flat_map(|(_, trims)| trims);
            let titles = titles.map(|trim| trim.label.clone());
            let rows = shown.iter().map(|(label, trims)| {
                let values = trims.iter().map(|trim| Cell {
                    text: trim.value.clone(),
                    is_quiet: trim.is_default,
                    ..Cell::default()
                });
                Row {
                    cells: std::iter::once(label.clone()).chain(values).collect(),
                    continues: false,
                }
            });
            blocks.push(Block::Table(Table {
                title: "Trims".into(),
                columns: std::iter::once("Flight mode".into())
                    .chain(titles)
                    .collect(),
                rows: rows.collect(),
            }));
        }
        blocks
    }

    fn inputs(&self) -> Vec<Block> {
        let items = self.items(Part::Inputs);
        let names = of_kind(&items, ItemKind::Input);
        // With the input's name. The line's own has a column.
        let mut lines: Vec<_> = of_kind(&items, ItemKind::InputLine)
            .into_iter()
            .map(|line| {
                let own = names.iter().find(|input| input.id.number == line.id.number);
                Item {
                    name: own.map_or(String::new(), |own| own.name.clone()),
                    ..line.clone()
                }
            })
            .collect();
        // One that only has a name has a row for that.
        for input in names {
            let number = input.id.number;
            let has_lines = lines.iter().any(|line| line.id.number == number);
            if !has_lines && !input.name.is_empty() {
                let next = lines.iter().position(|line| line.id.number > number);
                let empty = Item {
                    settings: Vec::new(),
                    ..input.clone()
                };
                lines.insert(next.unwrap_or(lines.len()), empty);
            }
        }
        if lines.is_empty() {
            return Vec::new();
        }
        let lines: Vec<_> = lines.iter().collect();
        let columns = [
            fixed("source"),
            fixed("weight"),
            fixed("offset"),
            if_used("switch"),
            if_used("side"),
            if_used("curve"),
            if_used("flight modes"),
            if_any("trim"),
            if_used(NAME),
        ];
        let radio = self.described.radio;
        let more = |place: usize| {
            let line: &Item = lines[place];
            if line.id.kind == ItemKind::Input {
                return vec!["Has only a name so far".into()];
            }
            let row = (self.described.inputs.iter())
                .filter(|row| {
                    let input = row.line.input.map_or(0, |input| input.saturating_add(1));
                    input == line.id.number
                })
                .nth(line.id.line as usize);
            let mut texts = Vec::new();
            if let Some(row) = row {
                texts.extend(missing(&row.line.missing_on(radio), radio.short_name));
                if row.never_reached {
                    texts.push("Never used, because a line above it always applies first".into());
                }
            }
            texts
        };
        vec![Block::Table(table("Input", &lines, &columns, more))]
    }

    fn mixes(&self) -> Vec<Block> {
        let items = self.items(Part::Mixes);
        if items.is_empty() {
            return Vec::new();
        }
        // With the channel's name. The mix's own has a column.
        let outputs = &self.described.outputs;
        let lines: Vec<_> = items
            .iter()
            .map(|mix| {
                let output = outputs
                    .iter()
                    .find(|row| row.output.channel + 1 == mix.id.number);
                Item {
                    name: output.map_or(String::new(), |row| row.output.name.trim().into()),
                    ..mix.clone()
                }
            })
            .collect();
        let lines: Vec<_> = lines.iter().collect();
        let columns = [
            if_used("combine"),
            fixed("source"),
            fixed("weight"),
            fixed("offset"),
            if_used("switch"),
            if_used("curve"),
            if_used("flight modes"),
            if_used(NAME),
        ];
        let radio = self.described.radio;
        // The items are in the order of the lines.
        let more = |place: usize| {
            let line = &self.described.mixes[place];
            let mut texts = Vec::from_iter(missing(&line.mix.missing_on(radio), radio.short_name));
            if line.unreached {
                texts.push(
                    "Never reached, because the radio stops at a mix above that has no source"
                        .into(),
                );
            }
            texts
        };
        let mut table = table("Channel", &lines, &columns, more);
        self.write_adds(&mut table, &lines);
        vec![Block::Table(table)]
    }

    /// How a mix goes together with those above it is only of interest if there
    /// are some, but then also if it is as usual.
    fn write_adds(&self, table: &mut Table, lines: &[&Item]) {
        let Some(title) = lines.first().and_then(|line| line.get("combine")) else {
            return;
        };
        if !table.rows.iter().any(|row| row.continues) {
            return;
        }
        let place = 1;
        if table.columns.get(place) != Some(&title.label) {
            table.columns.insert(place, title.label.clone());
            for row in &mut table.rows {
                row.cells.insert(place, Cell::default());
            }
        }
        for (row, line) in table.rows.iter_mut().zip(lines) {
            let combine = line.get("combine").filter(|_| row.continues);
            row.cells[place] = combine
                .map_or(String::new(), |own| own.value.clone())
                .into();
        }
    }

    fn outputs(&self) -> Vec<Block> {
        let items = self.items(Part::Outputs);
        let used = in_use(&items, ItemKind::Output);
        let limits = of_kind(&items, ItemKind::OutputLimits);
        let is_as_usual = |item: &&Item| item.settings.iter().all(|setting| setting.is_default);
        if used.is_empty() && limits.iter().all(is_as_usual) {
            return Vec::new();
        }
        let columns = [
            fixed("min"),
            fixed("max"),
            fixed("subtrim"),
            fixed("direction"),
            if_used("curve"),
            if_any("centre"),
        ];
        let radio = self.described.radio;
        let more = |place: usize| {
            let number = used[place].id.number;
            let row = (self.described.outputs.iter()).find(|row| row.output.channel + 1 == number);
            let names = row.map_or(Vec::new(), |row| row.output.missing_on(radio));
            Vec::from_iter(missing(&names, radio.short_name))
        };
        let mut blocks: Vec<_> = limits
            .iter()
            .map(|item| facts("", &item.settings))
            .collect();
        if !used.is_empty() {
            blocks.push(Block::Table(table("Channel", &used, &columns, more)));
        }
        blocks
    }

    fn curves(&self) -> Vec<Block> {
        let items = self.items(Part::Curves);
        // Something can also use a curve that is still flat.
        let curves = self.described.curves.iter();
        let curves = curves.map(|curve| (curve, curves::users(curve.number, self.described)));
        let used = curves.filter(|(curve, users)| curve.is_used() || !users.is_empty());
        let is_sure = self
            .problem(&[Part::Inputs, Part::Mixes, Part::Outputs])
            .is_none();
        let drawings = used.map(|(curve, users)| {
            let item = items
                .iter()
                .find(|item| item.id.number == u32::from(curve.number));
            let points = item.and_then(|item| item.get("points"));
            let mut notes = vec![curves::shape(curve)];
            notes.extend(points.map(|points| points.value.clone()));
            if !users.is_empty() {
                notes.push(format!("Used by {}", users.join(", ")));
            } else if is_sure {
                notes.push("Not used by anything".into());
            }
            Drawing {
                title: Cell {
                    text: format!("CV{}", curve.number),
                    name: curve.name.trim().into(),
                    is_quiet: false,
                },
                curve: curve.clone(),
                notes,
            }
        });
        let drawings: Vec<_> = drawings.collect();
        match drawings.is_empty() {
            true => Vec::new(),
            false => vec![Block::Curves(drawings)],
        }
    }

    /// The variables with their value in each flight mode that has its own.
    fn global_variables(&self) -> Vec<Block> {
        let items = self.items(Part::GlobalVariables);
        let used = in_use(&items, ItemKind::GlobalVariable);
        let columns = [if_any("min"), if_any("max")];
        if let Some(problem) = self.model.problem(Part::FlightModes) {
            let note = format!(
                "The values can't be shown, because they are stored with the flight modes and \
                 {problem}."
            );
            let table = Block::Table(table("Variable", &used, &columns, nothing));
            return match used.is_empty() {
                true => vec![Block::Note(note)],
                false => vec![Block::Note(note), table],
            };
        }
        if used.is_empty() {
            return Vec::new();
        }
        let variables = &self.described.variables;
        let has_own = |mode: usize| {
            mode == 0
                || variables.iter().any(|variable| {
                    let value = variable.values.get(mode);
                    value.is_some_and(|value| *value != GlobalValue::Of(0))
                })
        };
        let is_named = |mode: usize| {
            let mode = self.described.flight_modes.get(mode);
            mode.is_some_and(|mode| !mode.name.trim().is_empty() || !mode.switch.is_none())
        };
        let modes = 0..self.described.flight_modes.len();
        let modes: Vec<_> = modes
            .filter(|mode| has_own(*mode) || is_named(*mode))
            .collect();
        let mut table = table("Variable", &used, &columns, nothing);
        for (index, mode) in modes.iter().enumerate() {
            let name = self.described.flight_modes[*mode].name.trim();
            let title = format!("FM{mode} {name}");
            table.columns.insert(index + 1, title.trim_end().into());
            for (row, item) in table.rows.iter_mut().zip(&used) {
                let variable = (variables.iter())
                    .find(|variable| u32::from(variable.number) + 1 == item.id.number);
                let cell = variable.map_or(Cell::default(), |variable| value_in(variable, *mode));
                row.cells.insert(index + 1, cell);
            }
        }
        vec![Block::Table(table)]
    }

    fn logical_switches(&self) -> Vec<Block> {
        let items = self.items(Part::LogicalSwitches);
        let used = in_use(&items, ItemKind::LogicalSwitch);
        if used.is_empty() {
            return Vec::new();
        }
        let columns = [
            fixed("function"),
            fixed("condition"),
            if_used("and"),
            if_used("delay"),
            if_used("duration"),
        ];
        vec![Block::Table(table("Switch", &used, &columns, nothing))]
    }

    fn scripts(&self) -> Vec<Block> {
        let items = self.items(Part::Scripts);
        let used = in_use(&items, ItemKind::Script);
        used.iter()
            .map(|item| facts(&item.label, &item.settings))
            .collect()
    }

    fn telemetry(&self) -> Vec<Block> {
        let items = self.items(Part::Telemetry);
        let sensors = of_kind(&items, ItemKind::Sensor);
        let mut blocks = Vec::new();
        if !sensors.is_empty() {
            let columns = [
                fixed("value"),
                fixed("unit"),
                fixed("precision"),
                if_used("ratio"),
                if_used("offset"),
            ];
            blocks.push(Block::Table(table("Sensor", &sensors, &columns, nothing)));
        }
        let groups = of_kind(&items, ItemKind::Telemetry);
        blocks.extend((groups.iter()).map(|group| facts(&group.label, &group.settings)));
        blocks
    }

    fn screens(&self, part: Part) -> Vec<Block> {
        let items = self.items(part);
        let mut blocks = Vec::new();
        let mut is_noted = false;
        for item in &items {
            // The others are empty telemetry screens, or an empty top bar.
            if !item.is_used && item.id.kind != ItemKind::MainScreen {
                continue;
            }
            if !item.is_used && !is_noted {
                is_noted = true;
                let note = "The radio doesn't show the next screens, because it stops at the \
                            first one with a layout that it doesn't know.";
                blocks.push(Block::Note(note.into()));
            }
            blocks.push(facts(&item.label, &item.settings));
        }
        blocks
    }
}

fn value_in(variable: &GlobalVariable, mode: usize) -> Cell {
    let value = variable.values.get(mode).copied();
    Cell {
        text: value.map_or(String::new(), |value| {
            global_variables::value(variable, value)
        }),
        is_quiet: matches!(value, Some(GlobalValue::Of(_))),
        ..Cell::default()
    }
}

fn missing(names: &[String], radio: &str) -> Option<String> {
    (!names.is_empty()).then(|| format!("The {radio} doesn't have {}", names.join(" or ")))
}
