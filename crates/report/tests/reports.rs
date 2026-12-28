// SPDX-License-Identifier: GPL-3.0-or-later

//! What is in the reports of the made-up models of `crates/describe`.

use jiff::civil::Date;
use tx_workshop_describe::Described;
use tx_workshop_model::{
    Action, Model, OutputEdit, Part, PlainAction, RadioFile, RadioType, SpecialFunctionEdit,
    SwitchKind,
};
use tx_workshop_report::{
    Block, Cell, Choices, Colour, Fact, Paper, Picture, Preview, Report, Row, Section, Table,
    TextSize, model_report, radio_report,
};

const GLIDER: &str = include_str!("../../describe/tests/glider.yml");
const QUAD: &str = include_str!("../../describe/tests/quad.yml");
const RADIO: &str = include_str!("../../describe/tests/radio.yml");

/// Things that someone set, although nothing works with them yet.
const UNUSED: &str = r#"semver: 2.12.0
extendedTrims: 1
extendedLimits: 1
timers:
   0:
      mode: "OFF"
      start: 300
      persistent: 1
inputNames:
   7:
      val: "Gyr"
mixData:
 -
   destCh: 0
   srcRaw: Ail
   weight: 100
   curve:
      type: 3
      value: 4
screenData:
   0:
      LayoutId: "LayoutFoo"
   1:
      LayoutId: "Layout1x1"
      layoutData:
         zones:
            0:
               widgetName: "Outputs"
"#;

/// A red dot.
const PICTURE: &[u8] = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\
\x01\0\x18\0\0\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xff\0";

fn is_pdf(report: &Report, paper: Paper) -> bool {
    let choices = Choices {
        paper,
        ..Choices::default()
    };
    report.to_pdf(&choices).unwrap().starts_with(b"%PDF")
}

fn date() -> Date {
    Date::new(2026, 12, 28).unwrap()
}

fn radio(board: &str) -> RadioFile {
    let text = RADIO.replace("tx16smk3", board);
    RadioFile::from_bytes("RADIO/radio.yml", text.into_bytes())
}

fn report_of(model: &Model, board: &str) -> Report {
    let settings = radio(board).settings();
    let described = Described::new(model, settings.names(), settings.hardware());
    model_report(model, &described, settings.board(), date())
}

fn model(text: &str) -> Model {
    Model::from_bytes("MODELS/model3.yml", text.as_bytes().to_vec())
}

fn section<'a>(report: &'a Report, title: &str) -> &'a Section {
    let mut sections = report.sections.iter();
    let titles = || report.sections.iter().map(|section| &section.title);
    (sections.find(|section| section.title == title))
        .unwrap_or_else(|| panic!("no {title} in {:?}", titles().collect::<Vec<_>>()))
}

fn table(section: &Section, place: usize) -> &Table {
    let tables = section.blocks.iter().filter_map(|block| match block {
        Block::Table(table) => Some(table),
        _ => None,
    });
    tables.into_iter().nth(place).unwrap()
}

fn facts<'a>(section: &'a Section, group: &str) -> &'a [Fact] {
    let mut groups = section.blocks.iter().filter_map(|block| match block {
        Block::Facts { title, facts } if title == group => Some(facts.as_slice()),
        _ => None,
    });
    groups
        .next()
        .unwrap_or_else(|| panic!("no {group} in {section:#?}"))
}

fn value<'a>(facts: &'a [Fact], label: &str) -> &'a str {
    let fact = facts.iter().find(|fact| fact.label == label);
    &fact
        .unwrap_or_else(|| panic!("no {label} in {facts:?}"))
        .value
}

/// The texts of a table on one line for each row.
fn lines(table: &Table) -> Vec<String> {
    let header = table.columns.join(" | ");
    let rows = table.rows.iter().map(|row| {
        let cells = row
            .cells
            .iter()
            .map(|cell| format!("{} {}", cell.text, cell.name));
        let cells: Vec<_> = cells.map(|text| text.trim().to_owned()).collect();
        let sign = if row.continues { "+ " } else { "" };
        format!("{sign}{}", cells.join(" | ")).trim_end().to_owned()
    });
    std::iter::once(header).chain(rows).collect()
}

#[test]
fn says_what_it_is_about() {
    let mut own = model(GLIDER);
    let report = report_of(&own, "tx16smk3");
    assert_eq!(report.title, "Ventus 3");
    assert_eq!(value(&report.facts, "Radio"), "RadioMaster TX16S MK3");
    assert_eq!(value(&report.facts, "File"), "model3.yml");
    assert_eq!(value(&report.facts, "Saved by version"), "2.12.0");
    assert_eq!(value(&report.facts, "Report made on"), "28 December 2026");
    assert_eq!(report.file_name("pdf"), "Ventus 3 - Model settings.pdf");

    own.edit_output(0, OutputEdit::Reversed(true)).unwrap();
    let report = report_of(&own, "tx16smk3");
    let file = value(&report.facts, "File");
    assert_eq!(file, "model3.yml, with changes that aren't saved yet");
}

#[test]
fn mixes_go_with_their_channel() {
    let report = report_of(&model(GLIDER), "tx16smk3");
    let lines = lines(table(section(&report, "Mixes"), 0));
    assert_eq!(
        lines[..4],
        [
            "Channel | Combine | Source | Weight | Offset | On when | Curve | Flight modes | Name \
             | Other settings",
            "CH1 AilR |  | I01 Ail | 100% | 0% |  | Diff GV1 Dif |  | AilR |",
            "+ CH1 AilR | Adds | I04 Brk | 45% | -10% | L02 |  | Only in FM2 | Butfly | Delay \
             down: 0.5 s; Slow up: 1.5 s; Slow down: 2 s",
            "CH2 AilL |  | -I01 Ail | 100% | 0% |  |  |  | AilL |",
        ]
    );
}

#[test]
fn columns_without_anything_of_interest_are_left_out() {
    let report = report_of(&model(QUAD), "gx12");
    let mixes = lines(table(section(&report, "Mixes"), 0));
    assert_eq!(mixes[0], "Channel | Source | Weight | Offset | Name");
    let inputs = lines(table(section(&report, "Inputs"), 0));
    assert_eq!(inputs[0], "Input | Source | Weight | Offset");
}

#[test]
fn variables_have_a_column_for_each_flight_mode() {
    let report = report_of(&model(GLIDER), "tx16smk3");
    let variables = lines(table(section(&report, "Global variables"), 0));
    assert_eq!(
        variables,
        [
            "Variable | FM0 Cruise | FM1 Launch | FM2 Landing | Lowest | Highest | Other settings",
            "GV1 Dif | 25% | 40% | 60% | 0% | 100% | Unit: %",
            "GV2 Cam | 0.8 | as in FM0 | as in FM1 | -102.4 | 102.4 | Numbers: One decimal; Show \
             changes",
        ]
    );
}

#[test]
fn curves_are_drawn() {
    let report = report_of(&model(GLIDER), "tx16smk3");
    let [Block::Curves(curves)] = section(&report, "Curves").blocks.as_slice() else {
        panic!("{report:#?}");
    };
    assert_eq!(curves.len(), 3);
    assert_eq!(curves[0].title.text, "CV1");
    assert_eq!(
        curves[0].notes,
        [
            "Standard, 5 points, smooth",
            "-100, -40, 0, 40, 100",
            "Used by I02, CH3 output"
        ]
    );
    assert_eq!(curves[2].notes[2], "Not used by anything");
}

#[test]
fn setup_has_the_same_groups_as_the_app() {
    let report = report_of(&model(GLIDER), "tx16smk3");
    let setup = section(&report, "Model setup");
    let failsafe = facts(setup, "Failsafe positions");
    assert_eq!(value(failsafe, "CH1 AilR"), "50%");
    let checks = facts(setup, "Pre-start checks");
    assert_eq!(value(checks, "Switches"), "SA Mode up, SF Mot down");
    assert_eq!(value(checks, "Pots & sliders"), "On: S1 at -100%");
    assert_eq!(value(facts(setup, "Enabled features"), "Heli"), "Off");
    let timers = lines(table(setup, 0));
    assert_eq!(timers.len(), 3, "{timers:#?}");
}

#[test]
fn unused_parts_are_only_named() {
    let report = report_of(&model(QUAD), "gx12");
    let last = report.sections.last().unwrap();
    assert_eq!(
        last.blocks,
        [Block::Note(
            "Not set up in this model: flight modes, curves, global variables, logical \
             switches, mixer scripts."
                .into()
        )]
    );
    assert!(
        report
            .sections
            .iter()
            .any(|section| section.title == "Telemetry screens")
    );
    assert!(
        !report
            .sections
            .iter()
            .any(|section| section.title == "Main screens")
    );
}

#[test]
fn nothing_that_someone_set_is_left_out() {
    for (text, board) in [(GLIDER, "tx16smk3"), (QUAD, "gx12"), (UNUSED, "tx16smk3")] {
        let model = model(text);
        let settings = radio(board).settings();
        let described = Described::new(&model, settings.names(), settings.hardware());
        let report = report_of(&model, board);
        let report = format!("{report:?}").to_lowercase();
        for item in Part::ALL.into_iter().flat_map(|part| described.items(part)) {
            let set = item.settings.iter().filter(|setting| {
                let is_known = match setting.key.name {
                    // They have shorter words, which another test checks.
                    "variable" => true,
                    // The radio shows none.
                    "labels" => !described.radio.has_labels(),
                    _ => false,
                };
                !setting.is_default && !is_known && !setting.is_stored
            });
            for setting in set {
                let value = match setting.value.as_str() {
                    "Yes" => &setting.label,
                    value => value,
                };
                // Written in the same way as in the text above.
                let quoted = format!("{:?}", value.to_lowercase());
                let is_there = report.contains(quoted.trim_matches('"'));
                assert!(is_there, "{} {}: {value}", item.label, setting.label);
            }
        }
    }
}

#[test]
fn says_which_parts_it_cannot_show() {
    // Nobody can tell which of the two lists the radio takes.
    let text = format!("{GLIDER}\nlogicalSw:\n   0:\n      func: FUNC_AND\n");
    let report = report_of(&model(&text), "tx16smk3");
    let [Block::Note(note)] = section(&report, "Logical switches").blocks.as_slice() else {
        panic!("{report:#?}");
    };
    assert!(
        note.starts_with("This can't be shown, because the model file has more"),
        "{note}"
    );
    // The others are there.
    section(&report, "Special functions");

    // A model with tabs has nothing that can be shown.
    let tabs = GLIDER.replace("   ", "\t");
    let report = report_of(&model(&tabs), "tx16smk3");
    assert!(is_pdf(&report, Paper::A4));
}

#[test]
fn every_radio_has_reports() {
    for radio_type in RadioType::ALL {
        let file = radio(radio_type.board);
        assert_eq!(radio_report(&file, date()).subtitle, radio_type.name);
        for text in [GLIDER, QUAD, UNUSED] {
            let report = report_of(&model(text), radio_type.board);
            assert_eq!(value(&report.facts, "Radio"), radio_type.name);
            let setup = section(&report, "Model setup");
            let name = facts(
                setup,
                if radio_type.has_labels() {
                    "Name and labels"
                } else {
                    "Name"
                },
            );
            let has_picture = name.iter().any(|fact| fact.label == "Picture");
            assert_eq!(has_picture, radio_type.has_model_pictures());
        }
    }
}

#[test]
fn an_empty_model_has_a_report() {
    let report = report_of(&Model::from_bytes("", Vec::new()), "t15");
    assert_eq!(report.title, "");
    for paper in Paper::ALL {
        assert!(is_pdf(&report, paper));
    }
}

#[test]
fn the_radio_has_a_report() {
    let mut file = radio("tx16smk3");
    let report = radio_report(&file, date());
    assert_eq!(report.title, "Radio settings");
    assert_eq!(report.subtitle, "RadioMaster TX16S MK3");
    let titles = |report: &Report| -> Vec<String> {
        report
            .sections
            .iter()
            .map(|section| section.title.clone())
            .collect()
    };
    assert_eq!(titles(&report)[0], "Radio setup");
    assert!(!titles(&report).contains(&"Global functions".to_owned()));

    // Everything that the app shows is somewhere in the report.
    let text = format!("{report:?}");
    for group in file.settings().shown_groups() {
        assert!(text.contains(group.title), "{}", group.title);
        for setting in &group.settings {
            if setting.children.is_empty() {
                assert!(text.contains(&setting.label), "{}", setting.label);
                assert!(text.contains(&setting.value), "{}", setting.label);
            }
            for inside in &setting.children {
                let label = format!("{}: {}", setting.label, inside.label);
                assert!(text.contains(&inside.value), "{label}");
                assert!(text.contains(&format!("{:?}", setting.label)) || setting.label == "Keys");
            }
        }
    }
    let hardware = section(&report, "Hardware");
    let mut tables = hardware.blocks.iter().filter_map(|block| match block {
        Block::Table(table) if table.title == "Switches" => Some(lines(table)),
        _ => None,
    });
    let switches = tables.next().unwrap();
    assert!(
        switches.contains(&"SA | Mode | 3POS".into()),
        "{switches:?}"
    );

    let on = SwitchKind::On.into();
    file.edit_global_function(2, SpecialFunctionEdit::Switch(on))
        .unwrap();
    let vario = Action::Plain(PlainAction::Vario);
    file.edit_global_function(2, SpecialFunctionEdit::Action(vario))
        .unwrap();
    let report = radio_report(&file, date());
    assert_eq!(titles(&report)[1], "Global functions");
    let functions = lines(table(section(&report, "Global functions"), 0));
    assert_eq!(
        functions,
        ["Number | On when | Function | Value", "GF2 | ON | Vario |"]
    );
    assert!(is_pdf(&report, Paper::Letter));
}

#[test]
fn what_nothing_uses_yet_is_there_too() {
    let report = report_of(&model(UNUSED), "tx16smk3");
    let setup = section(&report, "Model setup");
    let trims = facts(setup, "Trims");
    assert_eq!(value(trims, "Extended trims"), "Yes, up to 512");
    let timers = lines(table(setup, 0));
    assert_eq!(timers.len(), 2);
    assert!(timers[1].starts_with("Timer 1 | OFF | 5:00"), "{timers:?}");
    let inputs = lines(table(section(&report, "Inputs"), 0));
    assert_eq!(inputs[1], "I08 Gyr | Has only a name so far");
    let limits = facts(section(&report, "Outputs"), "");
    assert_eq!(value(limits, "Extended limits"), "Yes, up to 150%");
    let [Block::Curves(curves)] = section(&report, "Curves").blocks.as_slice() else {
        panic!("{report:#?}");
    };
    assert_eq!(curves[0].notes[2], "Used by CH1 mix");
    let screens = section(&report, "Main screens");
    assert!(matches!(&screens.blocks[0], Block::Note(note) if note.contains("stops at")));
    assert_eq!(value(facts(screens, "Screen 2"), "Widget 1"), "Outputs");
}

#[test]
fn values_that_are_not_known_are_not_shown() {
    // Two lists, of which nobody can tell which one the radio takes.
    let twice = |list: &str| {
        let text = format!("{GLIDER}\n{list}");
        report_of(&model(&text), "tx16smk3")
    };
    let has_note = |section: &Section, text: &str| {
        (section.blocks.iter())
            .any(|block| matches!(block, Block::Note(note) if note.contains(text)))
    };

    let report = twice("flightModeData:\n   0:\n      name: \"A\"\n");
    let variables = section(&report, "Global variables");
    assert!(has_note(variables, "stored with the flight modes"));
    assert_eq!(
        lines(table(variables, 0))[..2],
        [
            "Variable | Lowest | Highest | Other settings",
            "GV1 Dif | 0% | 100% | Unit: %"
        ]
    );

    let report = twice("mixData:\n -\n   destCh: 0\n   srcRaw: Ail\n");
    let [Block::Curves(curves)] = section(&report, "Curves").blocks.as_slice() else {
        panic!("{report:#?}");
    };
    assert!(
        curves[1]
            .notes
            .iter()
            .all(|note| !note.contains("Not used"))
    );

    let report = twice("swashR:\n   type: TYPE_120\nswashR:\n   type: TYPE_120\n");
    assert!(has_note(section(&report, "Model setup"), "The helicopter"));

    let report = twice("telemetrySensors:\n   0:\n      label: \"A\"\n");
    let switches = section(&report, "Logical switches");
    assert!(has_note(switches, "without their decimals"));
}

#[test]
fn sensors_can_have_other_titles_for_a_setting() {
    let text = "semver: 2.12.0\ntelemetrySensors:\n   0:\n      type: TYPE_CUSTOM\n      label: \
                \"RPM\"\n      unit: 18\n      cfg:\n         custom:\n            ratio: 14\n            \
                offset: 2\n   1:\n      type: TYPE_CUSTOM\n      label: \"RxBt\"\n      unit: 1\n      \
                cfg:\n         custom:\n            ratio: 132\n            offset: 5\n   2:\n      \
                type: TYPE_CUSTOM\n      label: \"Volt\"\n      unit: 1\n";
    let report = report_of(&model(text), "tx16smk3");
    let sensors = lines(table(section(&report, "Telemetry"), 0));
    assert_eq!(
        sensors[0],
        "Sensor | Value | Unit | Decimals | Ratio | Offset | Other settings"
    );
    assert!(
        sensors[1].ends_with("|  |  | Blades: 14; Multiplier: 2"),
        "{sensors:?}"
    );
    assert!(sensors[2].ends_with("| 132 | 5 |"), "{sensors:?}");
}

#[test]
fn says_if_the_radio_is_not_known() {
    let own = model(QUAD);
    let settings = radio("x20").settings();
    let described = Described::new(&own, settings.names(), settings.hardware());
    let radio_of = |board| {
        let report = model_report(&own, &described, board, date());
        value(&report.facts, "Radio").to_owned()
    };
    assert!(radio_of(Some("x20")).starts_with("x20, shown as if it were the Jumper T15"));
    assert!(radio_of(None).starts_with("Not known"));

    let first = |file: &RadioFile| radio_report(file, date()).sections[0].blocks[0].clone();
    let says = |block: Block, text: &str| matches!(block, Block::Note(note) if note.contains(text));
    let file = radio("x20");
    assert!(says(first(&file), "doesn't know this radio"));
    // What is the only setting of a stick keeps its title.
    let report = radio_report(&file, date());
    let sticks = facts(section(&report, "Hardware"), "Axis");
    assert_eq!(value(sticks, "LH"), "Name: Yaw");

    let text = format!("checksum: 1\n{RADIO}");
    let file = RadioFile::from_bytes("RADIO/radio.yml", text.into_bytes());
    assert!(file.is_damaged());
    assert!(says(first(&file), "is damaged"));
    assert!(!says(first(&radio("tx16smk3")), ""));
}

#[test]
fn a_person_can_choose_what_is_in_a_report() {
    let mut report = report_of(&model(GLIDER), "tx16smk3");
    report.picture = Some(Picture::read(PICTURE).unwrap());
    let titles: Vec<_> = report.section_titles().collect();
    assert_eq!(titles[..3], ["Model setup", "Flight modes", "Inputs"]);
    assert!(!titles.contains(&""));

    let all = report.to_web_page(&Choices::default(), "");
    let has = |page: &str, text: &str| page.contains(text);
    assert!(has(&all, "<h2>Mixes</h2>") && has(&all, "<img ") && !has(&all, "Left out here"));
    let choices = Choices {
        picture: false,
        left_out: ["Mixes", "Curves", "Something of another report"]
            .map(String::from)
            .into(),
        ..Choices::default()
    };
    let part = report.to_web_page(&choices, "");
    assert!(!has(&part, "<h2>Mixes</h2>") && !has(&part, "<h2>Curves</h2>"));
    assert!(has(&part, "<h2>Inputs</h2>") && !has(&part, "<img "));
    assert!(has(&part, "<dt>Left out here</dt><dd>Mixes, Curves</dd>"));

    let sections = |preview: &Preview| -> Vec<String> {
        (preview.sections())
            .map(|section| section.title.to_owned())
            .collect()
    };
    let whole = report.preview(&Choices::default());
    assert_eq!(sections(&whole), titles);
    let part = report.preview(&choices);
    assert_eq!(sections(&part).len(), titles.len() - 2);
}

#[test]
fn a_pdf_has_what_a_person_chose() {
    let mut report = report_of(&model(GLIDER), "tx16smk3");
    report.picture = Some(Picture::read(PICTURE).unwrap());
    let has = |choices: &Choices| {
        let pdf = report.to_pdf(choices).unwrap();
        let pdf = String::from_utf8_lossy(&pdf);
        // A picture, and the titles for going to a section.
        ["/Subtype/Image", "/Title(Mixes)", "/Title(Inputs)"].map(|part| pdf.contains(part))
    };
    assert_eq!(has(&Choices::default()), [true; 3]);
    let choices = Choices {
        picture: false,
        left_out: ["Mixes".to_owned()].into(),
        ..Choices::default()
    };
    assert_eq!(has(&choices), [false, false, true]);
}

#[test]
fn both_reports_have_other_titles() {
    // So that leaving out a section of one doesn't change the other.
    let model = report_of(&model(GLIDER), "tx16smk3");
    let radio = radio_report(&radio("tx16smk3"), date());
    for title in radio.section_titles() {
        assert!(model.section_titles().all(|own| own != title), "{title}");
    }
}

#[test]
fn the_preview_shows_the_pages() {
    let mut report = report_of(&model(GLIDER), "tx16smk3");
    report.picture = Some(Picture::read(PICTURE).unwrap());
    let colour = Colour(1, 200, 3);
    let choices = Choices {
        colour,
        text_size: TextSize::Large,
        paper: Paper::Letter,
        ..Choices::default()
    };
    let preview = report.preview(&choices);
    assert!(preview.pages() > 3);
    assert_eq!(preview.page_size(), (612., 792.));
    let page = preview.draw(0, 1.5).unwrap();
    assert_eq!((page.width, page.height), (918, 1188));
    assert_eq!(page.rgba.len(), 918 * 1188 * 4);
    let dots = page.rgba.as_chunks::<4>().0;
    assert!(dots.iter().all(|dot| dot[3] == 255));
    // The paper, the line below a title and the picture.
    for dot in [[255; 4], [1, 200, 3, 255], [255, 0, 0, 255]] {
        assert!(dots.contains(&dot), "{dot:?}");
    }
    assert!(preview.draw(preview.pages(), 1.).is_none());
    assert!(preview.draw(0, 0.).is_none());
    assert!(preview.draw(0, f32::NAN).is_none());

    // The app makes it away from its screens.
    fn can_move<T: Send + Sync>(_: &T) {}
    can_move(&preview);
    can_move(&report);
}

#[test]
fn names_are_only_text_in_a_web_page() {
    let bad = r#"</style></script><script>alert(1)</script><img src=x onerror=alert(1)>"&'\u{0}"#;
    let cell = Cell {
        text: bad.into(),
        name: bad.into(),
        is_quiet: true,
    };
    let table = Table {
        title: bad.into(),
        columns: vec![bad.into(); 2],
        rows: vec![Row {
            cells: vec![cell; 2],
            continues: false,
        }],
    };
    let curves = report_of(&model(GLIDER), "tx16smk3");
    let [Block::Curves(drawings)] = section(&curves, "Curves").blocks.as_slice() else {
        panic!("{curves:?}");
    };
    let mut drawing = drawings[0].clone();
    drawing.title.text = bad.into();
    drawing.notes = vec![bad.into()];
    let facts = vec![Fact::new(bad, bad)];
    let report = Report {
        title: bad.into(),
        subtitle: bad.into(),
        facts: facts.clone(),
        picture: None,
        sections: vec![Section {
            title: bad.into(),
            blocks: vec![
                Block::Note(bad.into()),
                Block::Facts {
                    title: bad.into(),
                    facts,
                },
                Block::Table(table),
                Block::Curves(vec![drawing]),
            ],
        }],
    };
    let page = report.to_web_page(&Choices::default(), "p { color: red } </style><b>");
    let count = |text: &str| page.matches(text).count();
    assert_eq!([count("<script"), count("<img")], [0, 0]);
    assert_eq!([count("<style>"), count("</style>")], [2, 2]);
    assert_eq!(count("&lt;script&gt;alert(1)&lt;/script&gt;"), 20);
    assert!(page.contains("<section id=\"style-script-script-alert-1-"));
    assert!(!page.contains('\0'));
    // Every quote is one of the page's own.
    let body = &page[page.find("<body>").unwrap()..];
    for mark in body.split(['<', '>']).skip(1).step_by(2) {
        assert!(mark.matches('"').count() % 2 == 0, "{mark}");
        assert!(!mark.contains("alert(1)"), "{mark}");
    }
    let policy = page.find("Content-Security-Policy").unwrap();
    assert!(policy < page.find("<title>").unwrap());
}

#[test]
fn every_section_has_an_own_name_in_a_web_page() {
    for report in [
        report_of(&model(GLIDER), "tx16smk3"),
        radio_report(&radio("tx16smk3"), date()),
    ] {
        let page = report.to_web_page(&Choices::default(), "");
        for title in report.section_titles() {
            let name = title.to_lowercase().replace(' ', "-");
            let own = format!("<section id=\"{name}\">\n<h2>{title}</h2>");
            assert_eq!(page.matches(&own).count(), 1, "{own}");
        }
    }
}
