// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const RADIO: &str = r#"semver: 3.1.0
flightModeData:
   0:
      name: "Normal"
      gvars:
         0:
            val: 30
         1:
            val: 1026
   1:
      swtch: "SA2"
      gvars:
         0:
            val: 0
         1:
            val: 1025
         2:
            val: 1026
         3:
            val: 1033
   3:
      gvars:
         0:
            val: 1027
         1:
            val: 1028
gvars:
   0:
      name: "Rat"
      min: 1014
      max: 974
      popup: 0
      prec: 1
      unit: 1
      futureSetting: 5
   2:
      min: 5000
      max: 5000
other: 1
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

#[test]
fn reads_global_variables() {
    let variables = model(RADIO).global_variables();
    assert_eq!(variables.len(), usize::from(GLOBAL_VARIABLES));
    let first = &variables[0];
    assert_eq!(
        (first.name.as_str(), first.min, first.max),
        ("Rat", -10, 50)
    );
    assert!(first.one_decimal && first.percent && !first.popup);
    use GlobalValue::{Of, Own, Unknown};
    assert_eq!(first.values[..5], [Own(30), Own(0), Of(0), Of(2), Of(0)]);
    let second = &variables[1];
    assert_eq!((second.min, second.max), (-1024, 1024));
    // FM0 can't use another mode's value.
    assert_eq!(second.values[..4], [Unknown(1026), Of(0), Of(0), Of(4)]);
    assert_eq!(variables[2].values[..2], [Own(0), Of(2)]);
    // There is no FM9.
    assert_eq!(variables[3].values[1], Unknown(1033));
}

#[test]
fn every_value_reads_back() {
    let mut edited = model(RADIO);
    for mode in 0..9 {
        let others = (0..9).filter(|other| mode != 0 && *other != mode);
        let own = [-1024, -1, 0, 1024].map(GlobalValue::Own);
        for value in others.map(GlobalValue::Of).chain(own) {
            edited.set_global_value(4, mode, value).unwrap();
            let read = Model::from_bytes("model1.yml", edited.to_bytes());
            let values = read.global_variables()[4].values;
            assert_eq!(values[usize::from(mode)], value, "FM{mode}");
        }
    }
    assert_eq!(edited.changed_parts(), [Part::FlightModes]);
}

#[test]
fn one_edit_changes_one_line() {
    for (edit, from, to) in [
        (GlobalVariableEdit::Name("Ex".into()), "\"Rat\"", "\"Ex\""),
        (GlobalVariableEdit::Min(-1024), "min: 1014", "min: 0"),
        (GlobalVariableEdit::Min(50), "min: 1014", "min: 1074"),
        (GlobalVariableEdit::Max(1024), "max: 974", "max: 0"),
        (GlobalVariableEdit::OneDecimal(false), "prec: 1", "prec: 0"),
        (GlobalVariableEdit::Percent(false), "unit: 1", "unit: 0"),
        (GlobalVariableEdit::Popup(true), "popup: 0", "popup: 1"),
    ] {
        let mut model = model(RADIO);
        model.edit_global_variable(0, edit).unwrap();
        assert_eq!(model.changed_parts(), [Part::GlobalVariables]);
        assert_eq!(text(&model), RADIO.replacen(from, to, 1));
    }
}

#[test]
fn values_that_are_already_there_are_kept() {
    let mut model = model(RADIO);
    for variable in model.global_variables() {
        for edit in [
            GlobalVariableEdit::Name(variable.name),
            GlobalVariableEdit::Min(variable.min),
            GlobalVariableEdit::Max(variable.max),
            GlobalVariableEdit::OneDecimal(variable.one_decimal),
            GlobalVariableEdit::Percent(variable.percent),
            GlobalVariableEdit::Popup(variable.popup),
        ] {
            model.edit_global_variable(variable.number, edit).unwrap();
        }
        for (mode, value) in (0..).zip(variable.values) {
            model
                .set_global_value(variable.number, mode, value)
                .unwrap();
        }
    }
    assert!(!model.has_changes());
}

#[test]
fn refuses_values_the_radio_would_not_take() {
    let mut edited = model(RADIO);
    for (number, edit) in [
        (9, GlobalVariableEdit::Popup(true)),
        (0, GlobalVariableEdit::Min(51)),
        (0, GlobalVariableEdit::Min(-1025)),
        (0, GlobalVariableEdit::Max(-11)),
        (0, GlobalVariableEdit::Max(1025)),
        (0, GlobalVariableEdit::Name("Rate".into())),
    ] {
        let result = edited.edit_global_variable(number, edit.clone());
        assert!(matches!(result, Err(Error::BadValue(_))), "{edit:?}");
    }
    for (mode, value) in [
        (0, GlobalValue::Of(1)),
        (1, GlobalValue::Of(1)),
        (1, GlobalValue::Of(9)),
        (1, GlobalValue::Own(51)),
        (1, GlobalValue::Own(-11)),
        (1, GlobalValue::Unknown(1033)),
        (9, GlobalValue::Own(0)),
    ] {
        let result = edited.set_global_value(0, mode, value);
        assert!(matches!(result, Err(Error::BadValue(_))), "{value:?}");
    }
    assert!(!edited.has_changes());
}

#[test]
fn limits_that_make_no_sense_can_be_put_right() {
    let mut model = model(RADIO);
    let limits = |model: &Model| {
        let variable = &model.global_variables()[2];
        (variable.min, variable.max)
    };
    assert_eq!(limits(&model), (3976, -3976));
    for edit in [GlobalVariableEdit::Max(1024), GlobalVariableEdit::Min(-5)] {
        model.edit_global_variable(2, edit).unwrap();
    }
    assert_eq!(limits(&model), (-5, 1024));
}

#[test]
fn clears_and_resets_as_the_radio_does() {
    let mut cleared = model(RADIO);
    let before = cleared.global_variables();
    cleared.clear_global_variable(0).unwrap();
    let after = cleared.global_variables();
    assert_eq!(after[0].values, [GlobalValue::Own(0); 9]);
    assert_eq!(after[0].name, "Rat");
    assert_eq!(after[1..], before[1..]);

    let mut reset = model(RADIO);
    reset.reset_global_variable(0).unwrap();
    let after = reset.global_variables();
    let mut expected = [GlobalValue::Of(0); 9];
    expected[0] = GlobalValue::Own(0);
    assert_eq!(after[0].values, expected);
    assert_eq!(after[1..], before[1..]);
    // Only the flight modes that had something else are written.
    let expected = RADIO
        .replacen("val: 30", "val: 0", 1)
        .replacen(
            "val: 0\n         1:\n            val: 1025",
            "val: 1025\n         1:\n            val: 1025",
            1,
        )
        .replacen("val: 1027", "val: 1025", 1);
    assert_eq!(text(&reset), expected);
}

#[test]
fn undoes_what_the_radio_drops() {
    let sent = model(&RADIO.replace("\"Rat\"", "\"Rate\""));
    let from_radio = RADIO.replace("      futureSetting: 5\n", "").replace(
        "   2:\n      min",
        "   2:\n      name: \"\"\n      popup: 0\n      min",
    );
    let mut radio = model(&from_radio);
    radio.restore_lost_settings(&sent);
    assert!(radio.has_same_part(Part::GlobalVariables, &sent));
    // Someone changed this on the radio.
    let mut radio = model(&from_radio.replace("max: 974", "max: 973"));
    radio.restore_lost_settings(&sent);
    assert_eq!(radio.global_variables()[0].max, 51);
    assert_eq!(radio.global_variables()[0].name, "Rat");
}

#[test]
fn unclear_global_variables_are_left_alone() {
    let mut unclear = model(&RADIO.replace("      min: 1014", "      min:\n         a: 1"));
    let problem = unclear.problem(Part::GlobalVariables);
    assert_eq!(problem.unwrap().kind, ProblemKind::BadLayout);
    assert!(
        unclear
            .edit_global_variable(0, GlobalVariableEdit::Popup(true))
            .is_err()
    );
    // The limits are unknown.
    assert!(unclear.set_global_value(0, 0, GlobalValue::Own(1)).is_err());
    unclear.reset_global_variable(0).unwrap();
}

#[test]
fn a_radio_can_have_more_of_them() {
    let folder = std::env::temp_dir().join(format!("tx-workshop-gvars-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("model1.yml");
    let file = RADIO.replace("other: 1", "   14:\n      name: \"Fif\"\nother: 1");
    std::fs::write(&path, &file).unwrap();
    let mut model = Model::open(&path).unwrap();
    let edit = || GlobalVariableEdit::Popup(true);
    let last = Source::parse("gv(14)");
    assert!(model.edit_global_variable(14, edit()).is_err());
    assert!(!model.source_choices().contains(&last));
    assert_eq!(last.support(), Support::MissingOnT15);

    model.set_global_variable_count(15);
    assert_eq!(model.global_variables().len(), 15);
    assert_eq!(model.global_variables()[14].name, "Fif");
    assert!(model.source_choices().contains(&last));
    let names = model.source_names(&SourceNames::default());
    assert_eq!(names.label(&last), "GV15 Fif");
    model.edit_global_variable(14, edit()).unwrap();
    model.set_global_value(14, 0, GlobalValue::Own(7)).unwrap();
    let step = Action::AdjustVariable {
        variable: 14,
        adjustment: Adjustment::Step(1),
    };
    let step = SpecialFunctionEdit::Action(step);
    model.edit_special_function(1, step).unwrap();

    // Saving over a file that changed in the meantime keeps the count.
    std::fs::write(&path, file.replace("other: 1", "other: 2")).unwrap();
    assert!(matches!(model.save(Overwrite::Ask), Ok(SaveOutcome::Saved)));
    assert_eq!(model.global_variables()[14].values[0], GlobalValue::Own(7));
    std::fs::remove_dir_all(&folder).unwrap();
}
