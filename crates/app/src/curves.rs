// SPDX-License-Identifier: GPL-3.0-or-later

//! The Curves screen.

use tx_workshop_model::{
    CURVE_SLOPES, Curve, CustomCurve, CustomCurveEdit, MAX_CURVE_NAME_BYTES, MAX_CURVE_NUMBERS,
    MAX_CURVE_POINTS, MIN_CURVE_POINTS, Model, Part,
};

use crate::describe::{self, Described};
use crate::document::Document;
use crate::entry_form::{Action, Control, Drawing, Layout};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice};

pub static PAGE: Page = Page {
    part: Part::Curves,
    id: "curve",
    columns: &[
        ("Curve", 64.),
        ("Name", 64.),
        ("Type", 200.),
        ("Used by", 0.),
    ],
    heading,
    rows,
    form,
};

/// The titles of a point's controls. They are named as on the radio.
const POINT_TITLES: [(&str, &str); MAX_CURVE_POINTS] = [
    ("X1", "Y1"),
    ("X2", "Y2"),
    ("X3", "Y3"),
    ("X4", "Y4"),
    ("X5", "Y5"),
    ("X6", "Y6"),
    ("X7", "Y7"),
    ("X8", "Y8"),
    ("X9", "Y9"),
    ("X10", "Y10"),
    ("X11", "Y11"),
    ("X12", "Y12"),
    ("X13", "Y13"),
    ("X14", "Y14"),
    ("X15", "Y15"),
    ("X16", "Y16"),
    ("X17", "Y17"),
];
const POINTS_IN_A_ROW: usize = 9;

/// The type and number of points in the radio's words.
fn shape(curve: &CustomCurve) -> String {
    let kind = match curve.positions {
        Some(_) => "Custom",
        None => "Standard",
    };
    let smooth = if curve.smooth { ", smooth" } else { "" };
    format!("{kind}, {} points{smooth}", curve.heights.len())
}

pub fn summary(curve: &CustomCurve) -> String {
    if !curve.is_used() {
        return "Not used".into();
    }
    let points = curve.heights.iter().enumerate();
    let points = points.map(|(index, height)| match &curve.positions {
        Some(positions) => format!("({}, {height})", positions.get(index).unwrap_or(&100)),
        None => height.to_string(),
    });
    let points: Vec<_> = points.collect();
    let mut summary = format!("{}: {}", shape(curve), points.join(", "));
    if !curve.name.is_empty() {
        summary += &format!(", “{}”", curve.name);
    }
    summary
}

/// What uses a curve, such as `I01` and `CH2`.
fn users(number: u8, model: &Described) -> Vec<String> {
    let is_it = |other: i32| other.unsigned_abs() == u32::from(number);
    let has_it = |curve: &Curve| matches!(curve, Curve::Custom(other) if is_it(*other));
    let inputs = (model.inputs.iter())
        .filter(|row| has_it(&row.line.curve))
        .map(|row| describe::input(row.line.input, &model.names));
    let mixes = (model.mixes.iter())
        .filter(|line| has_it(&line.mix.curve))
        .map(|line| format!("{} mix", describe::channel(line.mix.channel)));
    let outputs = (model.outputs.iter())
        .filter(|row| is_it(row.output.curve))
        .map(|row| format!("{} output", describe::channel(Some(row.output.channel))));
    let mut users: Vec<_> = inputs.chain(mixes).chain(outputs).collect();
    users.dedup();
    users
}

/// How many of the numbers that all curves share are taken.
fn numbers_taken(curves: &[CustomCurve]) -> usize {
    let taken = curves.iter().map(|curve| match curve.positions {
        Some(_) => 2 * curve.heights.len() - 2,
        None => curve.heights.len(),
    });
    taken.sum()
}

fn heading(document: &Document) -> String {
    let curves = &document.described().curves;
    let used = curves.iter().filter(|curve| curve.is_used()).count();
    format!(
        "{used} of {} curves used. Together, all curves take {} of the {MAX_CURVE_NUMBERS} numbers \
         that the radio has room for.",
        curves.len(),
        numbers_taken(curves),
    )
}

fn rows(document: &Document) -> Vec<Row> {
    let model = document.described();
    (model.curves.iter())
        .map(|curve| {
            let used = curve.is_used();
            let users = users(curve.number, model);
            let title = format!("CV{}", curve.number);
            let warning = !used && !users.is_empty();
            Row {
                number: curve.number,
                cells: vec![
                    title.clone(),
                    curve.name.clone(),
                    if used { shape(curve) } else { "---".into() },
                    users.join(", "),
                ],
                tags: Vec::new(),
                warnings: warning
                    .then(|| "This curve is flat, so what uses it always gets 0.".into())
                    .into_iter()
                    .collect(),
                used,
                curve: used.then(|| curve.clone()),
                summary: format!("{title}: {}", summary(curve)),
            }
        })
        .collect()
}

fn whole(text: &str) -> Result<i32, String> {
    let number = text.trim().parse().ok();
    number
        .filter(|number| (-100..=100).contains(number))
        .ok_or_else(|| "Type a whole number from -100 to 100".into())
}

/// The changes that put a point as close to a place as it can go.
fn moved(curve: &CustomCurve, point: usize, across: i32, up: i32) -> Vec<CustomCurveEdit> {
    let mut edits = vec![CustomCurveEdit::Height(point, up.clamp(-100, 100))];
    if let Some(positions) = &curve.positions
        && point > 0
        && let (Some(before), Some(after)) = (positions.get(point - 1), positions.get(point + 1))
        && before <= after
    {
        let across = across.clamp(*before, *after);
        edits.push(CustomCurveEdit::Position(point, across));
    }
    edits
}

fn form(document: &Document, number: u8) -> Layout {
    let curves = &document.described().curves;
    let Some(curve) = curves.iter().find(|curve| curve.number == number) else {
        return Layout::default();
    };
    let set = move |edit| move |model: &mut Model| model.edit_custom_curve(number, edit);
    let points = (MIN_CURVE_POINTS..=MAX_CURVE_POINTS)
        .map(|count| Choice::new(format!("{count} points"), count));
    let chosen = curve.positions.is_some();
    let first = vec![
        Control::text("Name", curve.name.clone(), "", move |text| {
            let name = form::name(text, MAX_CURVE_NAME_BYTES)?;
            Ok(set(CustomCurveEdit::Name(name)))
        }),
        Control::choose(
            "Type",
            vec![
                Choice::new("Standard", false),
                Choice::new("Custom (with X)", true),
            ],
            &chosen,
            move |chosen| set(CustomCurveEdit::ChosenPositions(chosen)),
        ),
        Control::choose(
            "Points",
            points.collect(),
            &curve.heights.len(),
            move |count| set(CustomCurveEdit::Points(count)),
        ),
        Control::check("Line", "Smooth", curve.smooth, move |on| {
            set(CustomCurveEdit::Smooth(on))
        }),
    ];
    let mut slopes = vec![Choice::new("Choose a slope", None)];
    slopes.extend(CURVE_SLOPES.map(|slope| Choice::new(format!("{slope}°"), Some(slope))));
    let preset = Control::choose("Preset", slopes, &None, move |slope: Option<i32>| {
        move |model: &mut Model| match slope {
            Some(slope) => model.edit_custom_curve(number, CustomCurveEdit::Straight(slope)),
            None => Ok(()),
        }
    });

    let mut rows = vec![first];
    let places: Vec<usize> = (0..curve.heights.len()).collect();
    for places in places.chunks(POINTS_IN_A_ROW) {
        if let Some(positions) = &curve.positions {
            let across = places.iter().map(|point| {
                let point = *point;
                let text = positions[point].to_string();
                Control::text(POINT_TITLES[point].0, text, "", move |text| {
                    Ok(set(CustomCurveEdit::Position(point, whole(text)?)))
                })
                .narrow()
            });
            rows.push(across.collect());
        }
        let up = places.iter().map(|point| {
            let point = *point;
            let text = curve.heights[point].to_string();
            Control::text(POINT_TITLES[point].1, text, "", move |text| {
                Ok(set(CustomCurveEdit::Height(point, whole(text)?)))
            })
            .narrow()
        });
        rows.push(up.collect());
    }
    rows.push(vec![preset]);

    let mut notes = vec!["Drag the points in the drawing, or type their values in percent.".into()];
    if chosen {
        notes.push("The first and last point always stay at -100 and 100.".into());
    }
    let shown = curve.clone();
    Layout {
        rows,
        notes,
        buttons: vec![
            Action::new("Mirror", "Turns the line upside down.", false, move || {
                set(CustomCurveEdit::Mirror)
            }),
            Action::new(
                "Clear",
                "Removes everything about this curve. What uses it then gets 0. The others keep \
                 their numbers.",
                !curve.is_used(),
                move || move |model: &mut Model| model.clear_custom_curve(number),
            ),
        ],
        drawing: Some(Drawing::new(curve.clone(), move |point, across, up| {
            let edits = moved(&shown, point, across, up);
            move |model: &mut Model| {
                edits
                    .into_iter()
                    .try_for_each(|edit| model.edit_custom_curve(number, edit))
            }
        })),
    }
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;
    use crate::test_card::TestCard;

    #[test]
    fn describes_curves() {
        let mut model = TestCard::new().model();
        for edit in [
            CustomCurveEdit::Straight(45),
            CustomCurveEdit::Name("Exp".into()),
        ] {
            model.edit_custom_curve(2, edit).unwrap();
        }
        let id = model.mixes()[0].id;
        let curve = tx_workshop_model::MixEdit::Curve(Curve::Custom(-2));
        model.edit_mix(id, curve).unwrap();
        let document = Document::new(model, &RadioSettings::from_bytes(b""));
        let rows = rows(&document);
        assert_eq!(rows[1].cells[..3], ["CV2", "Exp", "Standard, 5 points"]);
        assert!(rows[1].cells[3].ends_with(" mix"));
        assert_eq!(
            rows[1].summary,
            "CV2: Standard, 5 points: -100, -50, 0, 50, 100, “Exp”"
        );
        assert!(!rows[0].used);
        let mix = describe::summary(&document.lines()[0]);
        assert!(mix.contains("Curve CV2 Exp from right to left"), "{mix}");
        assert!(heading(&document).contains("1 of 32 curves used"));
        assert!(heading(&document).contains("take 160 of the 512"));
    }

    #[test]
    fn a_dragged_point_stays_between_its_neighbours() {
        let mut model = TestCard::new().model();
        let edit = CustomCurveEdit::ChosenPositions(true);
        model.edit_custom_curve(1, edit).unwrap();
        for (point, across) in [(0, 30), (1, 90), (2, -400), (4, 0)] {
            let curve = model.custom_curves().remove(0);
            for edit in moved(&curve, point, across, 140) {
                model.edit_custom_curve(1, edit).unwrap();
            }
        }
        let curve = model.custom_curves().remove(0);
        assert_eq!(curve.positions, Some(vec![-100, 0, 0, 50, 100]));
        assert_eq!(curve.heights, [100, 100, 100, 0, 100]);
    }
}
