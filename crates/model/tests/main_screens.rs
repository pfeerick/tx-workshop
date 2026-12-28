// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use std::fs;

use tx_workshop_model::*;

const MODEL: &str = r#"semver: 3.1.0
screenData:
   0:
      LayoutId: Layout1x2
      layoutData:
         zones:
            0:
               widgetName: "Text"
               widgetData:
                  options:
                     0:
                        type: String
                        value:
                           stringValue: "Hello"
                     1:
                        type: Color
                        value:
                           color: COLIDX3
            1:
               widgetName: "Ours"
               widgetData:
                  options:
                     0:
                        type: Signed
                        value:
                           signedValue: -5
                     1:
                        type: Source
                        value:
                           source: tele(2)
         options:
            0:
               type: Bool
               value:
                  boolValue: 1
            1:
               type: Bool
               value:
                  boolValue: 0
            2:
               type: Bool
               value:
                  boolValue: 1
            3:
               type: Bool
               value:
                  boolValue: 1
            4:
               type: Bool
               value:
                  boolValue: 0
   1:
      LayoutId: Layout1x1
topbarData:
   zones:
      1:
         widgetName: "Timer"
         widgetData:
            options:
               0:
                  type: Unsigned
                  value:
                     unsignedValue: 2
      5:
         widgetName: "Date Time"
topbarWidgetWidth:
   0:
      val: 1
   1:
      val: 2
   2:
      val: 1
   3:
      val: 1
   4:
      val: 1
view: 0
futureSetting: 5
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn built_in() -> WidgetTypes {
    WidgetTypes::built_in(&T15)
}

fn choose(name: &str) -> WidgetEdit {
    WidgetEdit::Choose(name.to_owned())
}

/// The names of the widgets on a screen, with `-` for an empty place.
fn names(widgets: &[Option<Widget>]) -> Vec<&str> {
    let names = widgets.iter().map(Option::as_ref);
    names.map(|own| own.map_or("-", |own| &own.name)).collect()
}

fn top_bar(model: &Model) -> Vec<(u8, String)> {
    let places = model.top_bar(&T15).into_iter();
    let name = |widget: Option<Widget>| widget.map_or("-".to_owned(), |own| own.name);
    places.map(|own| (own.size, name(own.widget))).collect()
}

#[test]
fn reads_the_screens() {
    let model = model(MODEL);
    let screens = model.main_screens();
    assert_eq!(screens.len(), 2);
    let first = &screens[0];
    assert_eq!(first.layout, Some(ScreenLayout::TwoRows));
    let expected = ScreenOptions {
        top_bar: true,
        sliders: true,
        trims: true,
        ..Default::default()
    };
    assert_eq!(first.options, expected);
    assert_eq!(names(&first.widgets), ["Text", "Ours"]);
    assert!(first.is_shown && screens[1].is_shown);
    assert_eq!(first.hidden_widgets, 0);
    let sensor = SourceKind::Telemetry {
        sensor: 2,
        reading: Reading::Now,
    };
    assert_eq!(
        first.widgets[1].as_ref().unwrap().values,
        [
            Some(WidgetValue::Number(-5)),
            Some(WidgetValue::Source(sensor.into())),
        ]
    );
    // Options that are missing are off.
    assert_eq!(screens[1].options, ScreenOptions::default());
    assert_eq!(names(&screens[1].widgets), ["-"]);

    let types = built_in();
    let settings = types.settings(first.widgets[0].as_ref().unwrap()).unwrap();
    let read: Vec<_> = settings
        .iter()
        .map(|(setting, value)| (setting.name.as_str(), value.clone()))
        .collect();
    let expected = [
        ("Text", WidgetValue::Text("Hello".to_owned())),
        ("Color", WidgetValue::Colour(Colour::Own(3))),
        ("Size", WidgetValue::Count(0)),
        ("Shadow", WidgetValue::OnOff(false)),
        ("Alignment", WidgetValue::Count(0)),
    ];
    assert_eq!(read, expected);
    assert_eq!(
        types.settings(first.widgets[1].as_ref().unwrap()),
        None,
        "nothing says what this one has"
    );
    assert_eq!(model.sensor_uses(3), [Part::MainScreens]);
}

#[test]
fn knows_which_screens_the_radio_shows() {
    let shown = |text: &str| -> Vec<bool> {
        let screens = model(text).main_screens().into_iter();
        screens.map(|screen| screen.is_shown).collect()
    };
    assert_eq!(
        shown(&MODEL.replace("   1:\n      L", "   3:\n      L")),
        [true, false]
    );
    assert_eq!(
        shown(&MODEL.replace("Layout1x2", "LayoutNew")),
        [false, false]
    );
    assert_eq!(
        shown(&MODEL.replace("Layout1x2", "Layout6x1")),
        [true, true]
    );

    // What the radio makes for a model without any.
    let screens = model("semver: 3.1.0\n").main_screens();
    assert_eq!(screens.len(), 1);
    assert_eq!(screens[0].layout, Some(ScreenLayout::TwoAndOne));
    let options = &screens[0].options;
    assert!(options.top_bar && options.flight_mode && options.sliders && options.trims);
    assert!(!options.is_mirrored);
}

#[test]
fn edits_only_what_was_asked() {
    let types = built_in();
    let mut model = model(MODEL);
    let mut edit = |edit| model.edit_main_screen(0, &edit, &types).unwrap();
    edit(ScreenEdit::Show(ScreenBar::FlightMode, true));
    edit(ScreenEdit::Show(ScreenBar::TopBar, true));
    let label = WidgetValue::Text("Say \"hi\"".to_owned());
    edit(ScreenEdit::Widget(0, WidgetEdit::Set(0, label)));
    let expected = MODEL
        .replace("boolValue: 0\n            2", "boolValue: 1\n            2")
        .replace(r#""Hello""#, r#""Say \x22hi\x22""#);
    // The settings that the file lacked are written with it.
    let added = "                     2:
                        type: Unsigned
                        value: 
                           unsignedValue: 0
                     3:
                        type: Bool
                        value: 
                           boolValue: 0
                     4:
                        type: Unsigned
                        value: 
                           unsignedValue: 0
";
    let expected = expected.replacen(
        "color: COLIDX3\n",
        &format!("color: COLIDX3\n{}", added.replace(": \n", ":\n")),
        1,
    );
    assert_eq!(text(&model), expected);
    assert_eq!(model.changed_parts(), [Part::MainScreens]);
}

#[test]
fn changes_the_layout() {
    let types = built_in();
    let mut model = model(MODEL);
    let mut edit = |edit| model.edit_main_screen(0, &edit, &types);
    edit(ScreenEdit::Layout(ScreenLayout::TwoByFour)).unwrap();
    edit(ScreenEdit::Widget(6, choose("Gauge"))).unwrap();
    edit(ScreenEdit::Swap(1, 7)).unwrap();
    edit(ScreenEdit::PanelOn(1, true)).unwrap();
    edit(ScreenEdit::PanelColour(1, Colour::Mixed(0x123456))).unwrap();
    assert!(edit(ScreenEdit::PanelOn(2, true)).is_err());
    assert!(edit(ScreenEdit::Swap(1, 8)).is_err());
    assert!(edit(ScreenEdit::Widget(8, choose("Gauge"))).is_err());
    let screen = &model.main_screens()[0];
    let expected = ["Text", "-", "-", "-", "-", "-", "Gauge", "Ours"];
    assert_eq!(names(&screen.widgets), expected);
    let panels = [(false, Colour::Own(0)), (true, Colour::Mixed(0x103450))];
    let panels = panels.map(|(is_on, colour)| Panel { is_on, colour });
    assert_eq!(screen.options.panels, panels);
    assert!(screen.options.top_bar && !screen.options.flight_mode);

    // Widgets that don't fit are kept until someone removes them.
    let mut edit = |edit| model.edit_main_screen(0, &edit, &types).unwrap();
    edit(ScreenEdit::Layout(ScreenLayout::App));
    let screen = &model.main_screens()[0];
    assert_eq!(names(&screen.widgets), ["Text"]);
    assert_eq!(screen.hidden_widgets, 2);
    assert_eq!(screen.options, ScreenOptions::default());
    let bar = ScreenEdit::Show(ScreenBar::Trims, true);
    assert!(model.edit_main_screen(0, &bar, &types).is_err());
    let mut edit = |edit| model.edit_main_screen(0, &edit, &types).unwrap();
    edit(ScreenEdit::RemoveHidden);
    edit(ScreenEdit::Layout(ScreenLayout::TwoByTwo));
    let screen = &model.main_screens()[0];
    assert_eq!(names(&screen.widgets), ["Text", "-", "-", "-"]);
    assert_eq!(screen.hidden_widgets, 0);
    assert!(screen.options.top_bar && screen.options.trims);
}

#[test]
fn edits_a_model_without_screens() {
    let types = built_in();
    let mut new = model("semver: 3.1.0\n");
    let place = ScreenEdit::Widget(2, choose("Timer"));
    new.edit_main_screen(0, &place, &types).unwrap();
    let screens = new.main_screens();
    assert_eq!(screens[0].layout, Some(ScreenLayout::TwoAndOne));
    assert_eq!(names(&screens[0].widgets), ["-", "-", "Timer"]);
    assert!(new.edit_main_screen(1, &place, &types).is_err());
    let remove = ScreenEdit::Widget(2, WidgetEdit::Remove);
    new.edit_main_screen(0, &remove, &types).unwrap();
    assert!(!text(&new).contains("zones"));
}

#[test]
fn adds_moves_and_removes_screens() {
    // A screen that comes after a gap closes up.
    let mut model = model(&MODEL.replace("   1:\n      L", "   3:\n      L"));
    assert_eq!(model.add_main_screen(ScreenLayout::Full).unwrap(), 2);
    let types = built_in();
    let gauge = ScreenEdit::Widget(0, choose("Gauge"));
    model.edit_main_screen(2, &gauge, &types).unwrap();
    let seen = |model: &Model| -> Vec<String> {
        let screens = model.main_screens();
        assert!(screens.iter().all(|screen| screen.is_shown));
        screens
            .iter()
            .map(|s| names(&s.widgets).join(" "))
            .collect()
    };
    assert_eq!(seen(&model), ["Text Ours", "-", "Gauge"]);
    model.move_main_screen(2, 0).unwrap();
    assert_eq!(seen(&model), ["Gauge", "Text Ours", "-"]);
    model.move_main_screen(0, 1).unwrap();
    assert_eq!(seen(&model), ["Text Ours", "Gauge", "-"]);
    model.remove_main_screen(1).unwrap();
    assert_eq!(seen(&model), ["Text Ours", "-"]);
    let original = self::model(MODEL);
    assert!(model.has_same_part(Part::MainScreens, &original));
    assert!(model.move_main_screen(0, 2).is_err());
    assert!(model.remove_main_screen(2).is_err());
    model.remove_main_screen(0).unwrap();
    assert!(model.remove_main_screen(0).is_err());
    for _ in 1..MAIN_SCREENS {
        model.add_main_screen(ScreenLayout::Full).unwrap();
    }
    assert!(model.add_main_screen(ScreenLayout::Full).is_err());
}

#[test]
fn a_model_still_opens_on_the_same_screen_after_one_is_removed() {
    let three = "screenData:\n   0:\n      LayoutId: Layout1x1\n   1:\n      LayoutId: \
                 Layout2x1\n   2:\n      LayoutId: Layout1x2\n";
    for (shown, removed, expected) in [
        (0, 0, 0),
        (0, 2, 0),
        (1, 0, 0),
        (1, 1, 1),
        (1, 2, 1),
        (2, 0, 1),
        (2, 2, 1),
        // More than there are, which the radio takes for the last one.
        (7, 0, 1),
    ] {
        let mut model = model(&format!("view: {shown}\n{three}"));
        model.remove_main_screen(removed).unwrap();
        let text = String::from_utf8(model.to_bytes()).unwrap();
        let expected = format!("view: {expected}\nscreenData:\n");
        assert!(text.starts_with(&expected), "{shown} {removed} {text}");
    }
    // The radio writes it whenever someone goes to another screen.
    let other = model(&format!("view: 2\n{three}"));
    assert!(other.has_same_part(Part::MainScreens, &model(&format!("view: 0\n{three}"))));
    let mut without = model(three);
    without.remove_main_screen(0).unwrap();
    assert!(
        !String::from_utf8(without.to_bytes())
            .unwrap()
            .contains("view")
    );
}

#[test]
fn checks_the_settings_of_a_widget() {
    let types = built_in();
    let mut model = model(MODEL);
    let mut set = |place, index, value| {
        let edit = ScreenEdit::Widget(place, WidgetEdit::Set(index, value));
        model.edit_main_screen(0, &edit, &types)
    };
    let source = |name: &str| WidgetValue::Source(Source::parse(name));
    for (index, value) in [
        (0, WidgetValue::Text("é".to_owned())),
        (0, WidgetValue::Text("a".repeat(256))),
        (0, WidgetValue::Count(1)),
        (1, WidgetValue::Unknown),
        (2, WidgetValue::Count(8)),
        (3, WidgetValue::Count(1)),
        (4, WidgetValue::Count(3)),
        (5, WidgetValue::Count(0)),
    ] {
        assert!(set(0, index, value.clone()).is_err(), "{index} {value:?}");
    }
    set(0, 0, WidgetValue::Text("a".repeat(255))).unwrap();
    // Nothing is known about this one.
    assert!(set(1, 0, WidgetValue::Number(4)).is_err());
    let gauge = ScreenEdit::Widget(1, choose("Gauge"));
    model.edit_main_screen(0, &gauge, &types).unwrap();
    let mut set = |index, value| {
        let edit = ScreenEdit::Widget(1, WidgetEdit::Set(index, value));
        model.edit_main_screen(0, &edit, &types)
    };
    assert!(set(0, source("!ch(0)")).is_err());
    assert!(set(1, WidgetValue::Number(-1025)).is_err());
    set(0, source("ch(0)")).unwrap();
    set(1, WidgetValue::Number(0)).unwrap();
    let mut screens = model.main_screens();
    let gauge = screens[0].widgets[1].take().unwrap();
    let expected = [
        source("ch(0)"),
        WidgetValue::Number(0),
        WidgetValue::Number(1024),
        WidgetValue::Colour(Colour::Own(9)),
    ];
    assert_eq!(gauge.values, expected.map(Some));
    let unknown = ScreenEdit::Widget(0, choose("Ours"));
    assert!(model.edit_main_screen(0, &unknown, &types).is_err());
}

#[test]
fn reads_and_edits_the_top_bar() {
    let types = built_in();
    let mut model = model(MODEL);
    let places = |sizes: &[(u8, &str)]| -> Vec<(u8, String)> {
        let places = sizes.iter();
        places
            .map(|(size, name)| (*size, (*name).to_owned()))
            .collect()
    };
    // There is no room for the sixth.
    let before = [(1, "-"), (2, "Timer"), (1, "-"), (1, "-"), (1, "-")];
    assert_eq!(top_bar(&model), places(&before));
    let mut edit = |edit| model.edit_top_bar(&edit, &types);
    edit(TopBarEdit::Widget(4, choose("Radio Info"))).unwrap();
    // The places after it make room first.
    edit(TopBarEdit::Size(1, 3)).unwrap();
    let mut expected = vec![(1, "-"), (3, "Timer"), (1, "-"), (1, "Radio Info")];
    assert_eq!(top_bar(&model), places(&expected));
    let mut edit = |edit| model.edit_top_bar(&edit, &types);
    edit(TopBarEdit::Size(1, 5)).unwrap();
    expected = vec![(5, "Timer"), (1, "Radio Info")];
    assert_eq!(top_bar(&model), places(&expected));
    let mut edit = |edit| model.edit_top_bar(&edit, &types);
    assert!(edit(TopBarEdit::Size(0, 6)).is_err());
    assert!(edit(TopBarEdit::Size(0, 0)).is_err());
    assert!(edit(TopBarEdit::Size(2, 1)).is_err());
    edit(TopBarEdit::Size(0, 3)).unwrap();
    edit(TopBarEdit::Swap(0, 3)).unwrap();
    expected = vec![(3, "Radio Info"), (1, "-"), (1, "-"), (1, "Timer")];
    assert_eq!(top_bar(&model), places(&expected));
    assert_eq!(
        text(&model).matches("widgetName: ").count(),
        4,
        "the hidden one is gone"
    );

    // Without sizes, each is 1. After the last one there is no more room.
    let mut old = self::model("topbarData:\n   zones:\n      5:\n         widgetName: \"Text\"\n");
    expected = vec![(1, "-"); 5];
    expected.push((1, "Text"));
    assert_eq!(top_bar(&old), places(&expected));
    old.edit_top_bar(&TopBarEdit::Size(0, 2), &types).unwrap();
    expected.remove(1);
    expected[0].0 = 2;
    assert_eq!(top_bar(&old), places(&expected));
    let wide = self::model("topbarWidgetWidth:\n   0:\n      val: 9\n   1:\n      val: 1\n");
    assert_eq!(top_bar(&wide), places(&[(6, "-")]));
    assert!(self::model(MODEL).top_bar(&GX12).is_empty());
}

#[test]
fn restores_what_the_radio_loses() {
    let sent = model(MODEL);
    // It fills in what is missing.
    let filled = MODEL
        .replace(
            "LayoutId: Layout1x1\n",
            "LayoutId: Layout1x1\n      layoutData:\n         options:\n            0:\n               \
             type: Bool\n               value:\n                  boolValue: 0\n",
        )
        .replace(
            "widgetName: \"Date Time\"\n",
            "widgetName: \"Date Time\"\n         widgetData:\n            options:\n               \
             0:\n                  type: Color\n                  value:\n                     \
             color: COLIDX1\n",
        );
    assert_ne!(filled, MODEL);
    let mut saved = model(&filled);
    assert_eq!(saved.differences(&sent), [Part::MainScreens]);
    saved.restore_lost_settings(&sent, &T15);
    assert!(saved.differences(&sent).is_empty());

    // It rounds colours, and drops sources that it can't use here.
    let given = MODEL
        .replace("COLIDX3", "0x123456")
        .replace("tele(2)", "\"!Thr\"");
    let sent = model(&given);
    let mut saved = model(
        &given
            .replace("0x123456", "0x103450")
            .replace("\"!Thr\"", "NONE"),
    );
    saved.restore_lost_settings(&sent, &T15);
    assert_eq!(text(&saved), given);

    // Someone changed these on the radio.
    let sent = model(MODEL);
    for (from, to) in [
        ("Hello", "Bye"),
        ("COLIDX3", "COLIDX4"),
        ("tele(2)", "NONE"),
        ("signedValue: -5", "signedValue: 5"),
        ("Layout1x2", "Layout2x1"),
        ("unsignedValue: 2", "unsignedValue: 1"),
        ("\"Ours\"", "\"Text\""),
        ("val: 2", "val: 1"),
    ] {
        let mut saved = model(&MODEL.replace(from, to));
        saved.restore_lost_settings(&sent, &T15);
        assert_eq!(saved.differences(&sent), [Part::MainScreens], "{from}");
    }

    // It gives a model without screens its usual one.
    let bare = model("semver: 3.1.0\n");
    let mut saved = bare.clone();
    saved
        .edit_main_screen(0, &ScreenEdit::Show(ScreenBar::Trims, false), &built_in())
        .unwrap();
    let changed = saved.clone();
    let on = ScreenEdit::Show(ScreenBar::Trims, true);
    saved.edit_main_screen(0, &on, &built_in()).unwrap();
    saved.restore_lost_settings(&bare, &T15);
    assert!(saved.differences(&bare).is_empty());
    let mut saved = changed;
    saved.restore_lost_settings(&bare, &T15);
    assert_eq!(saved.differences(&bare), [Part::MainScreens]);
}

#[test]
fn leaves_an_unclear_file_alone() {
    for text in [
        MODEL.replace("         options:\n", "          options:\n"),
        MODEL.replace(
            "            1:\n               widgetName",
            "            0:\n               widgetName",
        ),
        MODEL.replace(
            "      5:\n         widgetName",
            "      1:\n         widgetName",
        ),
    ] {
        assert_ne!(text, MODEL);
        let mut model = model(&text);
        let problem = model.problem(Part::MainScreens).unwrap();
        assert_eq!(problem.kind, ProblemKind::BadLayout);
        assert!(model.add_main_screen(ScreenLayout::Full).is_err());
        assert_eq!(self::text(&model), text);
    }
}

#[test]
fn finds_widgets_and_themes_on_a_card() {
    let folder = std::env::temp_dir().join(format!("txw-{}-widgets", std::process::id()));
    let write = |path: &str, text: &str| {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let script = |name: &str| {
        format!(
            "return {{ name = {name}, options = {{ {{ \"Low\", VALUE, 5, 0, 9 }}, \
             {{ \"Edge\", COLOR, lcd.RGB(1, 2, 3) }} }} }}"
        )
    };
    write("RADIO/radio.yml", "board: t15\nselectedTheme: \"Night\"\n");
    write("WIDGETS/Folder/main.lua", &script("\"Ours\""));
    write("WIDGETS/Second/main.lua", &script("\"Ours\""));
    write("WIDGETS/Hard/main.lua", &script("find()"));
    write(
        "WIDGETS/Plain/main.lua",
        "return { name = \"Plain\", options = find() }",
    );
    write("WIDGETS/.Folder/main.lua", &script("\"Hidden\""));
    write("WIDGETS/Empty/other.lua", &script("\"Other\""));
    write(
        "THEMES/A/theme.yml",
        "summary:\n  name: Day\ncolors:\n  FOCUS: 0x111111\n",
    );
    write(
        "THEMES/B/theme.yml",
        "summary:\n  name: Night\ncolors:\n  FOCUS: 0x222222\n",
    );
    let card = Card::open(&folder).unwrap();
    let types = card.widget_types(&T15);
    let theme = card.theme_colours(&card.radio_settings().unwrap());
    fs::write(folder.join("RADIO/radio.yml"), "board: t15\n").unwrap();
    let usual = card.theme_colours(&card.radio_settings().unwrap());
    fs::remove_dir_all(&folder).unwrap();

    assert_eq!(types.unread_folders(), ["Hard"]);
    let usual_types = built_in();
    let both = usual_types.clone().with_types_of(&types);
    assert_eq!(both.all(), types.all());
    assert_eq!(types.clone().with_types_of(&usual_types), types);
    let titles: Vec<_> = types.all().iter().map(|own| own.title.as_str()).collect();
    let expected = [
        "Date & Time",
        "Gauge",
        "Internal GPS",
        "Model info",
        "Ours",
        "Outputs",
        "Plain",
        "Radio Info",
        "Text",
        "Timer",
        "Value",
    ];
    assert_eq!(titles, expected);
    assert_eq!(
        types.find("Ours").unwrap().folder.as_deref(),
        Some("Folder")
    );
    assert_eq!(Colour::Own(6).in_theme(&theme), 0x222222);
    assert_eq!(usual, ThemeColours::default());

    let mut model = model(MODEL);
    let mut edit = |edit| model.edit_main_screen(1, &ScreenEdit::Widget(0, edit), &types);
    assert!(edit(choose("Plain")).is_err());
    // What isn't known is written as black, or the radio would do the same.
    edit(choose("Ours")).unwrap();
    assert!(edit(WidgetEdit::Set(0, WidgetValue::Number(10))).is_err());
    edit(WidgetEdit::Set(0, WidgetValue::Number(9))).unwrap();
    let screens = model.main_screens();
    let own = screens[1].widgets[0].as_ref().unwrap();
    let expected = [WidgetValue::Number(9), WidgetValue::Colour(Colour::Own(0))];
    assert_eq!(own.values, expected.map(Some));
    let (setting, _) = &types.settings(own).unwrap()[1];
    assert_eq!(setting.usual, None);
}

fn area((x, y, width, height): (u16, u16, u16, u16)) -> Area {
    Area {
        x,
        y,
        width,
        height,
    }
}

/// The numbers were read off the simulated radios.
#[test]
fn plans_a_screen() {
    let radio = |settings: &str| RadioSettings::from_bytes(settings.as_bytes());
    let all = ScreenOptions {
        top_bar: true,
        flight_mode: true,
        sliders: true,
        trims: true,
        ..Default::default()
    };
    let plan = |settings: &str, layout, options: &ScreenOptions| {
        ScreenPlan::new(Some(layout), options, radio(settings).hardware())
    };
    let areas =
        |areas: &[(u16, u16, u16, u16)]| -> Vec<Area> { areas.iter().copied().map(area).collect() };

    // A knob with six positions has a slider in the middle.
    let screen = plan("board: tx16s\n", ScreenLayout::OneAndThree, &all);
    assert_eq!(screen.size, (480, 272));
    assert_eq!(screen.top_bar, Some(area((0, 0, 480, 45))));
    let expected = [
        (42, 53, 198, 173),
        (240, 53, 198, 57),
        (240, 110, 198, 57),
        (240, 168, 198, 57),
    ];
    assert_eq!(screen.places, areas(&expected));
    let trims = [
        (17, 48, 17, 177),
        (446, 48, 17, 177),
        (0, 238, 177, 17),
        (303, 238, 177, 17),
    ];
    assert_eq!(screen.trims, areas(&trims));
    let sliders = [
        (0, 48, 17, 177),
        (463, 48, 17, 177),
        (0, 255, 177, 17),
        (303, 255, 177, 17),
        (198, 255, 84, 17),
    ];
    assert_eq!(screen.sliders, areas(&sliders));
    assert_eq!(screen.flight_mode, Some(area((177, 234, 126, 21))));
    let knob = "board: tx16s\npotsConfig:\n   P2:\n      type: without_detent\n";
    let screen = plan(knob, ScreenLayout::Full, &all);
    assert_eq!(screen.places, areas(&[(42, 53, 396, 177)]));
    assert_eq!(screen.sliders.len(), 4);
    // Always there on this one.
    let screen = plan("board: pl18\n", ScreenLayout::Full, &all);
    assert_eq!(screen.sliders.len(), 5);

    // Two knobs are at the bottom.
    let screen = plan("board: t15\n", ScreenLayout::App, &all);
    assert_eq!(screen.top_bar, None);
    assert_eq!(screen.places, areas(&[(25, 8, 430, 270)]));
    assert_eq!(screen.trims[0], area((0, 72, 17, 177)));
    assert_eq!(
        screen.sliders,
        areas(&[(0, 303, 177, 17), (303, 303, 177, 17)])
    );

    let mirrored = ScreenOptions {
        is_mirrored: true,
        ..Default::default()
    };
    let screen = plan("board: tx16smk3\n", ScreenLayout::TwoByFour, &mirrored);
    assert_eq!(screen.places[0], area((400, 0, 400, 120)));
    assert_eq!(screen.places[7], area((0, 360, 400, 120)));
    // The backgrounds stay where they are.
    assert_eq!(screen.panels[0], area((0, 0, 400, 480)));
    assert_eq!(screen.top_bar, None);
    assert!(screen.trims.is_empty() && screen.sliders.is_empty());

    let ends = |board: &str, sizes: &[u8]| {
        let settings = radio(&format!("board: {board}\n"));
        let areas = settings
            .hardware()
            .radio
            .top_bar_areas(sizes.iter().copied());
        areas.last().copied().unwrap()
    };
    assert_eq!(ends("t15", &[1; 6]), area((408, 3, 70, 39)));
    assert_eq!(ends("t15", &[2, 1, 3]), area((264, 3, 214, 39)));
    assert_eq!(ends("nv14", &[1; 4]), area((264, 3, 56, 39)));
    assert_eq!(ends("pa01", &[1; 5]), area((271, 2, 49, 32)));
    assert_eq!(ends("tx16smk3", &[1; 7]), area((696, 4, 102, 54)));
}

#[test]
fn describes_every_layout() {
    for layout in ScreenLayout::ALL {
        assert!((1..=8).contains(&layout.places()));
        assert_eq!(layout.has_bars(), *layout != ScreenLayout::App);
    }
    assert!(ScreenLayout::TwoColumns.can_be_mirrored());
    assert!(!ScreenLayout::SixRows.can_be_mirrored());
    assert_eq!(ScreenLayout::SixRows.panels(), 1);
}
