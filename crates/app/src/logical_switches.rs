// SPDX-License-Identifier: GPL-3.0-or-later

//! The Logical switches screen.

use tx_workshop_model::{
    Combination, Comparison, Condition, EdgeEnd, LineId, LogicalSwitch, LogicalSwitchEdit, Model,
    Part, RadioType, Source, SourceComparison, SourceKind, Switch, nearest_time,
};

use crate::describe::logical_switches::{condition, function, sign, summary, switch, title};
use crate::describe::{self, Described};
use crate::document::Document;
use crate::entry_form::{Action, Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};
use crate::number::{self, Format};

pub static PAGE: Page = Page {
    part: Part::LogicalSwitches,
    id: "logical-switch",
    columns: &[
        ("Switch", 60.),
        ("Function", 64.),
        ("On when", 0.),
        ("And", 80.),
        ("Delay", 60.),
        ("Duration", 68.),
    ],
    heading,
    rows,
    form,
    add: None,
    line: Some(LineId::LogicalSwitch),
};

fn warnings(logical: &LogicalSwitch, model: &Described) -> Vec<String> {
    let (sources, mut switches) = match &logical.condition {
        Condition::Number { source, .. } => (vec![source], vec![]),
        Condition::Sources { first, second, .. } => (vec![first, second], vec![]),
        Condition::Switches { first, second, .. } => (vec![], vec![first, second]),
        Condition::Sticky { on, off } => (vec![], vec![on, off]),
        Condition::Edge { switch, .. } => (vec![], vec![switch]),
        _ => (vec![], vec![]),
    };
    let mut warnings = Vec::new();
    match &logical.condition {
        Condition::Switches { combination, .. } => {
            let empty = switches.iter().filter(|switch| switch.is_none()).count();
            // An empty switch counts as on.
            let text = match (combination, empty) {
                (Combination::Or, 1..) | (Combination::And, 2) => Some("so this is always on"),
                (Combination::Xor, 2) => Some("so this is never on"),
                _ => None,
            };
            let text = text.map(|text| format!("A switch that isn't chosen counts as on, {text}."));
            warnings.extend(text);
        }
        Condition::Sticky { on, .. } if on.is_none() => {
            warnings.push("Nothing turns this on. Choose a switch.".into());
        }
        Condition::Edge { switch, .. } if switch.is_none() => {
            warnings.push("Choose a switch.".into());
        }
        Condition::Unknown(name) => warnings.push(format!(
            "The app doesn't know the function {name}. If the radio doesn't either, it will clear \
             this switch the next time it saves the model."
        )),
        _ => {}
    }
    if sources.iter().any(|source| source.is_none()) {
        warnings.push("Choose a source.".into());
    }
    switches.push(&logical.and_switch);
    let missing = describe::missing(&sources, &switches, model.radio);
    warnings.extend(form::missing(&missing, model.radio));
    warnings
}

fn heading(document: &Document) -> String {
    let switches = &document.described().logical_switches;
    let used = switches.iter().filter(|switch| switch.is_used()).count();
    format!("{used} of {} logical switches used", switches.len())
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let time = |time| match time {
        0 => "---".to_owned(),
        time => format!("{} s", number::seconds(time)),
    };
    let switches = model.logical_switches.iter();
    switches
        .map(|logical| {
            let title = title(logical.number, model);
            Row {
                conflict: None,
                number: logical.number,
                summary: format!("{title}: {}", summary(logical, model)),
                // By the radio's name first, to find it again there.
                cells: vec![
                    title,
                    sign(&logical.condition, model.radio).into(),
                    condition(&logical.condition, model),
                    switch(&logical.and_switch, model),
                    time(logical.delay),
                    time(logical.duration),
                ],
                tags: match logical.keeps_state {
                    true => vec!["Kept".into()],
                    false => Vec::new(),
                },
                warnings: warnings(logical, model),
                curve: None,
                used: logical.is_used(),
            }
        })
        .collect()
}

/// One condition for each function, with as much as possible of the current one.
fn choices(now: &Condition, model: &Model, radio: &RadioType) -> Vec<Choice<Condition>> {
    let (first, second, number) = match now {
        Condition::Number { source, number, .. } => (source.clone(), Source::NONE, *number),
        Condition::Sources { first, second, .. } => (first.clone(), second.clone(), 0),
        _ => (Source::NONE, Source::NONE, 0),
    };
    let (one, other) = match now {
        Condition::Switches { first, second, .. } => (first.clone(), second.clone()),
        Condition::Sticky { on, off } => (on.clone(), off.clone()),
        Condition::Edge { switch, .. } => (switch.clone(), Switch::NONE),
        _ => (Switch::NONE, Switch::NONE),
    };
    let numbers = Comparison::ALL
        .iter()
        .map(|comparison| with_number(model, *comparison, first.clone(), number));
    let sources = SourceComparison::ALL
        .iter()
        .map(|comparison| Condition::Sources {
            comparison: *comparison,
            first: first.clone(),
            second: second.clone(),
        });
    let switches = Combination::ALL
        .iter()
        .map(|combination| Condition::Switches {
            combination: *combination,
            first: one.clone(),
            second: other.clone(),
        });
    // In the order of the radio's own list.
    let (plain, changes): (Vec<_>, Vec<_>) = numbers.partition(|condition| {
        !matches!(
            condition,
            Condition::Number {
                comparison: Comparison::Change | Comparison::AbsoluteChange,
                ..
            }
        )
    });
    let mut all = vec![Condition::None];
    all.extend(plain);
    all.extend(switches);
    all.push(Condition::Edge {
        switch: one.clone(),
        start: 0,
        end: EdgeEnd::Before(5),
    });
    all.extend(sources);
    all.extend(changes);
    all.push(Condition::Timer { on: 5, off: 5 });
    all.push(Condition::Sticky {
        on: one.clone(),
        off: other.clone(),
    });
    let mut choices: Vec<_> = (all.into_iter())
        .map(|condition| {
            let name = function(&condition, radio);
            // The current function must be the current condition.
            match name == function(now, radio) {
                true => Choice::new(name, now.clone()),
                false => Choice::new(name, condition),
            }
        })
        .collect();
    choices = form::with_current(choices, now.clone(), || function(now, radio));
    choices
}

/// Compares with the nearest number that the source allows.
fn with_number(model: &Model, comparison: Comparison, source: Source, number: i32) -> Condition {
    let range = model.comparison_range(comparison, &source);
    Condition::Number {
        comparison,
        number: number.clamp(*range.start(), *range.end()),
        source,
    }
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let index = usize::from(number).checked_sub(1);
    let Some(logical) = index.and_then(|index| model.logical_switches.get(index)) else {
        return Layout::default();
    };
    let set = move |edit| move |model: &mut Model| model.edit_logical_switch(number, edit);
    let become_ = move |condition| set(LogicalSwitchEdit::Condition(condition));
    let time = |title, tenths: u32, make: Box<dyn Fn(u32) -> Condition>| {
        let text = number::seconds(i32::try_from(tenths).unwrap_or(i32::MAX));
        Control::text(title, text, "s", move |text| {
            Ok(become_(make(number::to_tenths(text)?)))
        })
    };
    let mut notes = Vec::new();
    let now = &logical.condition;
    let mut rows = vec![vec![
        Control::choose(
            "Function",
            choices(now, document.model(), document.hardware().radio),
            now,
            become_,
        )
        .wide(),
    ]];
    match now.clone() {
        Condition::Number {
            comparison,
            source,
            number,
        } => {
            let format = Format::of_source(&source, model);
            let range = document.model().comparison_range(comparison, &source);
            notes.push(format!(
                "The number can go from {} to {}.",
                format.with_unit(*range.start()),
                format.with_unit(*range.end())
            ));
            if matches!(source.kind, SourceKind::Trim(_)) {
                notes.push("A trim counts in steps, and 128 steps are 100%.".into());
            }
            if comparison == Comparison::Change {
                notes.push("A number below 0 means downwards.".into());
            }
            let from = source.clone();
            rows.push(vec![
                Control::source("Source", document, &source, move |source| {
                    move |model: &mut Model| {
                        let condition = with_number(model, comparison, source, number);
                        become_(condition)(model)
                    }
                }),
                Control::text("Number", format.text(number), format.unit(), move |text| {
                    let number = format.parse(text)?;
                    if !range.contains(&number) {
                        return Err("It is outside what this source can be".to_owned());
                    }
                    Ok(become_(Condition::Number {
                        comparison,
                        source: from.clone(),
                        number,
                    }))
                }),
            ]);
        }
        Condition::Sources {
            comparison,
            first,
            second,
        } => {
            let (one, other) = (first.clone(), second.clone());
            rows.push(vec![
                Control::source("First source", document, &first, move |first| {
                    let second = other.clone();
                    become_(Condition::Sources {
                        comparison,
                        first,
                        second,
                    })
                }),
                Control::source("Second source", document, &second, move |second| {
                    let first = one.clone();
                    become_(Condition::Sources {
                        comparison,
                        first,
                        second,
                    })
                }),
            ]);
        }
        Condition::Switches {
            combination,
            first,
            second,
        } => {
            let (one, other) = (first.clone(), second.clone());
            rows.push(vec![
                Control::switch("First switch", document, "None", &first, move |first| {
                    let second = other.clone();
                    become_(Condition::Switches {
                        combination,
                        first,
                        second,
                    })
                }),
                Control::switch("Second switch", document, "None", &second, move |second| {
                    let first = one.clone();
                    become_(Condition::Switches {
                        combination,
                        first,
                        second,
                    })
                }),
            ]);
        }
        Condition::Sticky { on, off } => {
            let (now_on, now_off) = (on.clone(), off.clone());
            rows.push(vec![
                Control::switch("Turned on by", document, "None", &on, move |on| {
                    let off = now_off.clone();
                    become_(Condition::Sticky { on, off })
                }),
                Control::switch("Turned off by", document, "None", &off, move |off| {
                    let on = now_on.clone();
                    become_(Condition::Sticky { on, off })
                }),
                Control::check(
                    "When the radio restarts",
                    "Keep its state",
                    logical.keeps_state,
                    move |on| set(LogicalSwitchEdit::KeepsState(on)),
                ),
            ]);
        }
        Condition::Edge { switch, start, end } => {
            let start_now = nearest_time(start);
            let ends = [
                ("Released before a time", {
                    let longest = match end {
                        EdgeEnd::Before(end) => end,
                        _ => nearest_time(start_now + 5),
                    };
                    EdgeEnd::Before(longest)
                }),
                ("Released at any time", EdgeEnd::Never),
                ("Not released yet", EdgeEnd::AtOnce),
            ];
            let ends = ends.map(|(label, end)| Choice::new(label, end)).to_vec();
            let from = switch.clone();
            let mut times = vec![
                Control::choose("Pulse when", ends, &end, {
                    let switch = switch.clone();
                    move |end| {
                        let switch = switch.clone();
                        become_(Condition::Edge { switch, start, end })
                    }
                }),
                time(
                    "On for at least",
                    start,
                    Box::new({
                        let switch = switch.clone();
                        move |start| Condition::Edge {
                            switch: switch.clone(),
                            start,
                            end,
                        }
                    }),
                ),
            ];
            if let EdgeEnd::Before(longest) = end {
                times.push(time(
                    "And at most",
                    longest,
                    Box::new(move |end| Condition::Edge {
                        switch: from.clone(),
                        start,
                        end: EdgeEnd::Before(end),
                    }),
                ));
            }
            rows.push(vec![Control::switch(
                "Switch",
                document,
                "None",
                &switch,
                move |switch| become_(Condition::Edge { switch, start, end }),
            )]);
            rows.push(times);
        }
        Condition::Timer { on, off } => rows.push(vec![
            time(
                "Time on",
                on,
                Box::new(move |on| Condition::Timer { on, off }),
            ),
            time(
                "Time off",
                off,
                Box::new(move |off| Condition::Timer { on, off }),
            ),
        ]),
        _ => {}
    }
    if logical.is_used() {
        let seconds = |title, tenths, edit: fn(u32) -> LogicalSwitchEdit| {
            Control::text(title, number::seconds(tenths), "s", move |text| {
                Ok(set(edit(number::to_tenths(text)?)))
            })
        };
        let mut more = vec![Control::switch(
            "Only while",
            document,
            "Always",
            &logical.and_switch,
            move |switch| set(LogicalSwitchEdit::AndSwitch(switch)),
        )];
        // The radio doesn't use a delay for a pulse.
        if !matches!(now, Condition::Edge { .. }) {
            more.push(seconds("Delay", logical.delay, LogicalSwitchEdit::Delay));
        }
        more.push(seconds(
            "Duration",
            logical.duration,
            LogicalSwitchEdit::Duration,
        ));
        rows.push(more);
        notes.push("It goes off again after the duration. 0 is no limit.".into());
    }
    notes.extend(warnings(logical, model));
    Layout {
        picture: None,
        notice: None,
        conflict: None,
        rows,
        notes,
        drawing: None,
        buttons: vec![Action::new(
            "Clear",
            "Removes everything about this switch. The others keep their numbers.",
            !logical.is_used(),
            move || move |model: &mut Model| model.clear_logical_switch(number),
        )],
    }
}
