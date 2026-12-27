// SPDX-License-Identifier: GPL-3.0-or-later

//! The Telemetry screens page of the radios without colour.

use tx_workshop_model::{
    Model, Part, Source, TELEMETRY_LINES, TelemetryBar, TelemetryScreen, TelemetryScreenEdit,
    TelemetryScreenKind,
};

use crate::describe::Described;
use crate::document::Document;
use crate::entry_form::{Control, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};
use crate::number::Format;

pub static PAGE: Page = Page {
    part: Part::TelemetryScreens,
    id: "telemetry-screen",
    columns: &[("Screen", 80.), ("Type", 80.), ("Shows", 0.)],
    heading: |_| "What the radio shows when you leaf through its telemetry screens.".into(),
    rows,
    form,
    add: None,
};

const VALUES: [[&str; 3]; TELEMETRY_LINES] = [
    ["Line 1, left", "Line 1, middle", "Line 1, right"],
    ["Line 2, left", "Line 2, middle", "Line 2, right"],
    ["Line 3, left", "Line 3, middle", "Line 3, right"],
    ["Line 4, left", "Line 4, middle", "Line 4, right"],
];
const BARS: [[&str; 3]; TELEMETRY_LINES] = [
    ["Bar 1", "Left end 1", "Right end 1"],
    ["Bar 2", "Left end 2", "Right end 2"],
    ["Bar 3", "Left end 3", "Right end 3"],
    ["Bar 4", "Left end 4", "Right end 4"],
];

fn kind_name(kind: Option<TelemetryScreenKind>) -> &'static str {
    match kind {
        Some(TelemetryScreenKind::None) => "None",
        Some(TelemetryScreenKind::Values) => "Values",
        Some(TelemetryScreenKind::Bars) => "Bars",
        Some(TelemetryScreenKind::Script) => "Script",
        None => "Unknown",
    }
}

fn contents(screen: &TelemetryScreen, model: &Described) -> String {
    let texts: Vec<_> = match screen {
        TelemetryScreen::Values(lines) => {
            let sources = lines.iter().flatten().filter(|source| !source.is_none());
            sources.map(|source| model.names.label(source)).collect()
        }
        TelemetryScreen::Bars(bars) => {
            let bars = bars.iter().filter(|bar| !bar.source.is_none());
            bars.map(|bar| {
                let format = Format::of_source(&bar.source, model);
                format!(
                    "{} from {} to {}",
                    model.names.label(&bar.source),
                    format.with_unit(bar.left),
                    format.with_unit(bar.right)
                )
            })
            .collect()
        }
        TelemetryScreen::Script(file) if !file.is_empty() => vec![file.clone()],
        _ => Vec::new(),
    };
    match texts.is_empty() {
        true => "---".into(),
        false => texts.join(", "),
    }
}

pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let screens = (1..).zip(&model.telemetry_screens);
    let texts = screens.map(|(number, screen)| {
        let text = match screen {
            TelemetryScreen::None => "None".into(),
            _ => format!("{}: {}", kind_name(screen.kind()), contents(screen, model)),
        };
        (number, format!("Screen {number}"), text)
    });
    texts.collect()
}

fn warnings(screen: &TelemetryScreen, document: &Document) -> Vec<String> {
    let scripts = &document.files().telemetry_scripts;
    match screen {
        TelemetryScreen::Script(file)
            if !file.is_empty() && !scripts.iter().any(|own| own.eq_ignore_ascii_case(file)) =>
        {
            vec![format!("The card has no {file}.lua in SCRIPTS/TELEMETRY.")]
        }
        TelemetryScreen::Unknown => {
            vec!["The app doesn't know this type of screen, and neither does the radio.".into()]
        }
        _ => Vec::new(),
    }
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    let summaries = summaries(model).into_iter();
    (model.telemetry_screens.iter().zip(summaries))
        .map(|(screen, (number, title, text))| Row {
            cells: vec![
                title.clone(),
                kind_name(screen.kind()).into(),
                contents(screen, model),
            ],
            warnings: warnings(screen, document),
            used: *screen != TelemetryScreen::None,
            ..Row::setting(number, title, text)
        })
        .collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let index = usize::from(number).wrapping_sub(1);
    let Some(screen) = model.telemetry_screens.get(index) else {
        return Layout::default();
    };
    let radio = document.hardware().radio;
    let set = move |edit: TelemetryScreenEdit| {
        move |model: &mut Model| model.edit_telemetry_screen(index, &edit, radio)
    };
    let mut notes = warnings(screen, document);

    let kinds = TelemetryScreenKind::ALL.iter().copied();
    let kinds = kinds.map(|kind| Choice::new(kind_name(Some(kind)), Some(kind)));
    let kinds = form::with_current(kinds.collect(), screen.kind(), || kind_name(None).into());
    let kind = Control::choose("Type", kinds, &screen.kind(), move |kind| {
        let edit = kind.map(|kind| set(TelemetryScreenEdit::Kind(kind)));
        move |model: &mut Model| edit.map_or(Ok(()), |edit| edit(model))
    });
    let mut rows = vec![vec![kind.medium()]];
    if *screen != TelemetryScreen::None {
        notes.push("Choosing another type empties this screen, as on the radio.".into());
    }

    match screen {
        TelemetryScreen::Values(lines) => {
            for (line, (sources, titles)) in lines.iter().zip(VALUES).enumerate() {
                let last = sources.len() - 1;
                let controls = sources.iter().zip(titles).enumerate();
                let controls = controls.map(|(column, (source, title))| {
                    let edit = move |source| set(TelemetryScreenEdit::Value(line, column, source));
                    let control = Control::plain_source(title, document, source, edit);
                    match column == last {
                        true => control.called(titles[2].to_owned()),
                        false => control,
                    }
                });
                rows.push(controls.collect());
            }
        }
        TelemetryScreen::Bars(bars) => {
            for (place, (bar, titles)) in bars.iter().zip(BARS).enumerate() {
                rows.push(bar_controls(document, bar, titles, move |bar| {
                    set(TelemetryScreenEdit::Bar(place, bar))
                }));
            }
            notes.push(
                "If the left end is higher than the right one, the bar fills the other way.".into(),
            );
        }
        TelemetryScreen::Script(file) => {
            let scripts = document.files().telemetry_scripts.iter();
            let mut scripts: Vec<_> = scripts
                .map(|name| Choice::new(name.clone(), name.clone()))
                .collect();
            if scripts.is_empty() {
                notes.push("The card has no scripts in SCRIPTS/TELEMETRY.".into());
            }
            scripts.insert(0, Choice::new("---", String::new()));
            let scripts = form::with_current(scripts, file.clone(), || file.clone());
            rows[0].push(Control::choose("Script", scripts, file, move |file| {
                set(TelemetryScreenEdit::Script(file))
            }));
        }
        _ => {}
    }
    Layout {
        rows,
        notes,
        ..Layout::default()
    }
}

/// The source of a bar, and the numbers at its ends if it has one.
fn bar_controls<C>(
    document: &Document,
    bar: &TelemetryBar,
    [title, left, right]: [&'static str; 3],
    set: impl Fn(TelemetryBar) -> C + Clone + 'static,
) -> Vec<Control>
where
    C: FnOnce(&mut Model) -> Result<(), tx_workshop_model::Error> + 'static,
{
    let source = {
        let (set, bar) = (set.clone(), bar.clone());
        Control::plain_source(
            title,
            document,
            &bar.source.clone(),
            move |source: Source| {
                let (set, bar) = (set.clone(), bar.clone());
                move |model: &mut Model| {
                    let range = model.telemetry_bar_range(&source);
                    let ends = [bar.left, bar.right];
                    // The numbers of another source can mean something else.
                    let fits = ends[0] != ends[1] && ends.iter().all(|end| range.contains(end));
                    let [left, right] = match fits {
                        true => ends,
                        false => [*range.start(), *range.end()],
                    };
                    set(TelemetryBar {
                        source,
                        left,
                        right,
                    })(model)
                }
            },
        )
    };
    if bar.source.is_none() {
        return vec![source];
    }
    let format = Format::of_source(&bar.source, document.described());
    let range = document.model().telemetry_bar_range(&bar.source);
    let end = |title, number: i32, change: fn(&mut TelemetryBar, i32)| {
        let (set, bar, range) = (set.clone(), bar.clone(), range.clone());
        Control::text(title, format.text(number), format.unit(), move |text| {
            let number = format.parse(text)?;
            if !range.contains(&number) {
                return Err(format!(
                    "Type a number from {} to {}",
                    format.text(*range.start()),
                    format.text(*range.end())
                ));
            }
            let mut bar = bar.clone();
            change(&mut bar, number);
            Ok(set(bar))
        })
    };
    vec![
        source,
        end(left, bar.left, |bar, number| bar.left = number),
        end(right, bar.right, |bar, number| bar.right = number),
    ]
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::Card;

    use super::*;
    use crate::test_card::TestCard;

    #[test]
    fn says_what_each_screen_shows() {
        let card = TestCard::new();
        card.change_radio("board: t15", "board: gx12");
        let screens = "screens:\n   0:\n      type: VALUES\n      u:\n         lines:\n            \
                       0:\n               sources:\n                  0:\n                     \
                       val: Thr\n   2:\n      type: SCRIPT\n      u:\n         script:\n            \
                       file: \"gps\"\n";
        card.write(&format!("{}{screens}", card.read()));
        let settings = Card::open(&card.folder).unwrap().radio_settings().unwrap();
        let document = Document::new(card.model(), &settings);
        let texts: Vec<_> = rows(&document).into_iter().map(|row| row.summary).collect();
        assert_eq!(
            texts,
            [
                "Screen 1: Values: Thr",
                "Screen 2: None",
                "Screen 3: Script: gps",
                "Screen 4: None"
            ]
        );
        assert!(rows(&document)[2].warnings[0].contains("gps.lua"));
    }
}
