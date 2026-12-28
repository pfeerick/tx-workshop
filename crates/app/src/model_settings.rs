// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of Model setup that are a single group of settings each: the name,
//! the trims, the throttle and the others.

use std::rc::Rc;

use tx_workshop_model::{
    FileKind, Model, ModelSetup, Part, SetupEdit, SourceKind, Stick, StickFilter, TrimDisplay,
    TrimStep, label_fits, throttle_source_choices,
};

use crate::describe::Described;
use crate::describe::model_settings::{
    GENERAL, OTHER, THROTTLE, TRIMS, UNKNOWN, stick, summaries, trim_step,
};
use crate::document::Document;
use crate::entry_form::{Control, Layout, Tick};
use crate::entry_table::{Page, Row};
use crate::form::{self, Choice, Limit};
use crate::workspace::sentence;

const fn page(
    id: &'static str,
    heading: fn(&Document) -> String,
    rows: fn(&Document) -> Vec<Row>,
) -> Page {
    Page {
        part: Part::Setup,
        id,
        columns: &[("Settings", 120.), ("Now", 0.)],
        heading,
        rows,
        form,
        add: None,
        line: None,
    }
}

pub static NAME: Page = page(
    "name",
    |_| "How the radio lists the model.".into(),
    |document| rows(document, GENERAL),
);
pub static TRIM: Page = page(
    "trim",
    |_| "How the trim buttons work.".into(),
    |document| rows(document, TRIMS),
);
pub static THROTTLES: Page = page(
    "throttle",
    |_| "What the throttle is, and how its trim works.".into(),
    |document| rows(document, THROTTLE),
);
pub static OTHERS: Page = page(
    "other",
    |_| "The sticks' filter and beeps.".into(),
    |document| rows(document, OTHER),
);

#[cfg(test)]
pub const PAGES: [(&Page, u8); 4] = [
    (&NAME, GENERAL),
    (&TRIM, TRIMS),
    (&THROTTLES, THROTTLE),
    (&OTHERS, OTHER),
];

fn rows(document: &Document, group: u8) -> Vec<Row> {
    let rows = summaries(document.described()).into_iter();
    rows.filter(|(number, ..)| *number == group)
        .map(|(number, label, text)| Row::setting(number, label.into(), text))
        .collect()
}

fn form(document: &Document, number: u8) -> Layout {
    let model = document.described();
    let setup = &model.setup;
    match number {
        GENERAL => general(document),
        TRIMS => trims(model),
        THROTTLE => throttle(document, setup),
        OTHER => other(model),
        _ => Layout::default(),
    }
}

fn general(document: &Document) -> Layout {
    let model = document.described();
    let radio = model.radio;
    let set = move |edit| move |model: &mut Model| model.edit_setup(edit, radio);
    let name = Control::name(
        "Name",
        &model.setup.name,
        radio.model_name_bytes,
        move |name| set(SetupEdit::Name(name)),
    );
    let mut first = vec![name.medium()];
    let mut picture_notes = Vec::new();
    let mut picture = None;
    if radio.has_model_pictures() {
        let kind = FileKind::Picture;
        let own = &model.setup.picture;
        let change = move |picture| set(SetupEdit::Picture(picture));
        first.push(Control::file(
            "Picture", document, kind, "None", own, change,
        ));
        picture_notes = form::file_notes(document, kind);
        picture_notes.extend(document.files().missing(kind, own));
        picture = document.files().picture(own);
    }
    if !radio.has_labels() {
        return Layout {
            rows: vec![first],
            notes: picture_notes,
            picture,
            ..Layout::default()
        };
    }
    let own = &model.setup.labels;
    let mut labels = document.card_labels().to_vec();
    labels.extend(
        own.iter()
            .filter(|label| !labels.contains(label))
            .cloned()
            .collect::<Vec<_>>(),
    );
    let ticks = labels.into_iter().map(|label| {
        let on = own.contains(&label);
        Tick {
            on,
            disabled: !on && !label_fits(own, &label),
            label: label.into(),
        }
    });
    let ticks: Vec<_> = ticks.collect();
    let is_full = ticks.iter().any(|tick| tick.disabled);
    let mut rows = vec![first];
    if !ticks.is_empty() {
        rows.push(vec![Control::ticks("Labels", ticks, move |label, on| {
            set(SetupEdit::Label(label.to_owned(), on))
        })]);
    }
    let language = document.label_language();
    let new = Control::add("New label", Limit::Label(language), move |label| {
        (language.check_label(label)).map_err(|error| sentence(&error).to_string())?;
        Ok(set(SetupEdit::Label(label.to_owned(), true)))
    });
    rows.push(vec![new.medium()]);
    let mut notes = vec![
        "The radio's list of models can show only those with a label. Rename, sort and delete \
         labels on the Manage models screen."
            .to_owned(),
    ];
    if is_full {
        notes.push("A model has no room for more labels, or not for ones that long.".into());
    }
    notes.extend(picture_notes);
    Layout {
        rows,
        notes,
        picture,
        ..Layout::default()
    }
}

fn trims(model: &Described) -> Layout {
    let (radio, setup) = (model.radio, &model.setup);
    let set = move |edit| move |model: &mut Model| model.edit_setup(edit, radio);
    let steps = TrimStep::ALL.iter();
    let steps = steps.map(|step| Choice::new(trim_step(*step), Some(*step)));
    let steps = form::with_current(steps.collect(), setup.trim_step, || UNKNOWN.into());
    let displays = [
        (TrimDisplay::Never, "No"),
        (TrimDisplay::AfterChange, "Change (for a moment)"),
        (TrimDisplay::Always, "Yes"),
    ];
    let displays = displays.map(|(display, label)| Choice::new(label, Some(display)));
    let displays = form::with_current(displays.into(), setup.trim_display, || UNKNOWN.into());
    Layout {
        rows: vec![vec![
            Control::choose("Trim step", steps, &setup.trim_step, move |step| {
                set(SetupEdit::TrimStep(step.unwrap_or(TrimStep::Fine)))
            }),
            Control::choose(
                "Display trims",
                displays,
                &setup.trim_display,
                move |display| {
                    set(SetupEdit::TrimDisplay(
                        display.unwrap_or(TrimDisplay::Never),
                    ))
                },
            ),
            Control::check(
                "Extended trims",
                "Up to 512 instead of 128",
                setup.extended_trims,
                move |on| set(SetupEdit::ExtendedTrims(on)),
            ),
        ]],
        notes: vec!["The trims themselves are on the Flight modes screen.".into()],
        ..Layout::default()
    }
}

fn throttle(document: &Document, setup: &ModelSetup) -> Layout {
    let model = document.described();
    let radio = model.radio;
    let set = move |edit| move |model: &mut Model| model.edit_setup(edit, radio);
    let sources = throttle_source_choices(document.hardware()).into_iter();
    let sources = sources.map(|source| Choice::new(model.names.label(&source), source));
    let current = setup.throttle_source.clone();
    let sources = form::with_current(sources.collect(), current.clone(), || {
        model.names.label(&current)
    });
    let mut controls = vec![
        Control::choose("Source", sources, &setup.throttle_source, move |source| {
            set(SetupEdit::ThrottleSource(source))
        }),
        Control::check("Reverse", "Reverse", setup.throttle_reversed, move |on| {
            set(SetupEdit::ThrottleReversed(on))
        }),
        Control::check(
            "Trim idle only",
            "Only move the idle end",
            setup.trims_idle_only,
            move |on| set(SetupEdit::TrimsIdleOnly(on)),
        ),
    ];
    // A radio for cars has no other sticks to swap with.
    if radio.sticks.contains(&Stick::Throttle) {
        let trims = radio.sticks.iter();
        let trims = trims.map(|each| Choice::new(stick(*each), Some(*each)));
        let trims = form::with_current(trims.collect(), setup.throttle_trim, || UNKNOWN.into());
        controls.push(Control::choose(
            "Trim switch",
            trims,
            &setup.throttle_trim,
            move |trim| set(SetupEdit::ThrottleTrim(trim.unwrap_or(Stick::Throttle))),
        ));
    }
    Layout {
        rows: form::side_by_side(controls.into_iter().map(|each| vec![each]).collect(), 3),
        notes: vec![
            "The source is what timers and the pre-start check take for the throttle.".into(),
        ],
        ..Layout::default()
    }
}

fn other(model: &Described) -> Layout {
    let (radio, setup) = (model.radio, &model.setup);
    let set = Rc::new(move |edit| move |model: &mut Model| model.edit_setup(edit, radio));
    let filters = [
        (StickFilter::Radio, "Global (as the radio is set)"),
        (StickFilter::Off, "Off"),
        (StickFilter::On, "On"),
    ];
    let filters = filters.map(|(filter, label)| Choice::new(label, Some(filter)));
    let filters = form::with_current(filters.into(), setup.stick_filter, || UNKNOWN.into());
    let filter = {
        let set = set.clone();
        Control::choose("ADC filter", filters, &setup.stick_filter, move |filter| {
            set(SetupEdit::StickFilter(filter.unwrap_or(StickFilter::Radio)))
        })
        .wide()
    };
    let sticks = radio.sticks.iter();
    let sticks = sticks.map(|each| (stick(*each), SourceKind::Stick(*each)));
    let knobs = model.hardware.knobs();
    let knobs = knobs.map(|(_, place)| (place.label, SourceKind::Knob(place.knob)));
    let beeps = sticks.chain(knobs).map(|(title, control)| {
        let on = setup.center_beeps.contains(&control);
        let set = set.clone();
        Control::check(title, "Beep in the middle", on, move |on| {
            set(SetupEdit::CenterBeep(control.clone(), on))
        })
    });
    let mut rows = vec![vec![filter]];
    rows.extend(form::side_by_side(
        beeps.map(|beep| vec![beep]).collect(),
        4,
    ));
    Layout {
        rows,
        notes: vec!["The filter smooths the sticks and knobs.".into()],
        ..Layout::default()
    }
}
