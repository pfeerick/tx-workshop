// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const MODEL: &str = r#"semver: 3.1.0
swashR:
   type: TYPE_120
   value: 50
   collectiveSource: Thr
   aileronSource: Ail
   elevatorSource: Ele
   collectiveWeight: 100
   aileronWeight: -100
   elevatorWeight: 60
futureSetting: 5
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn channel(number: u8) -> Source {
    SourceKind::Channel(number).into()
}

#[test]
fn reads_and_edits_the_mix() {
    let mut model = model(MODEL);
    let mix = model.helicopter();
    assert_eq!(mix.swashplate, Some(Swashplate::Degrees120));
    assert_eq!(mix.ring, 50);
    let weights = mix.inputs.each_ref().map(|input| input.weight);
    assert_eq!(weights, [100, -100, 60]);
    assert_eq!(
        mix.inputs[0].source,
        SourceKind::Stick(Stick::Throttle).into()
    );

    let elevator = SwashControl::Elevator;
    for edit in [
        HelicopterEdit::Swashplate(Swashplate::Degrees140),
        HelicopterEdit::Ring(0),
        HelicopterEdit::Source(elevator, SourceKind::Input(1).into()),
        HelicopterEdit::Weight(elevator, -60),
    ] {
        model.edit_helicopter(edit, &T15).unwrap();
    }
    let expected = MODEL
        .replace("TYPE_120", "TYPE_140")
        .replace("value: 50", "value: 0")
        .replace("Ele", "I1")
        .replace("60", "-60");
    assert_eq!(text(&model), expected);
    assert_eq!(model.changed_parts(), [Part::Helicopter]);
}

#[test]
fn a_new_mix_moves_at_once() {
    let mut model = model("semver: 3.1.0\n");
    assert_eq!(model.helicopter().swashplate, Some(Swashplate::Off));
    assert!(model.helicopter().is_forgotten());
    let on = HelicopterEdit::Swashplate(Swashplate::Degrees90);
    model.edit_helicopter(on, &T15).unwrap();
    let mix = model.helicopter();
    assert!(
        mix.inputs
            .iter()
            .all(|input| input.weight == 100 && input.source.is_none())
    );
    // The results can be used in mixes now.
    let hardware = RadioSettings::from_bytes(b"board: t15\n")
        .hardware()
        .clone();
    let choices = model.source_choices(&hardware);
    assert!(choices.contains(&SourceKind::Cyclic(3).into()));
}

#[test]
fn refuses_what_the_radio_would_misread() {
    let mut model = model(MODEL);
    let control = SwashControl::Collective;
    let inverted = Source {
        inverted: true,
        kind: SourceKind::Input(0),
    };
    for edit in [
        HelicopterEdit::Ring(101),
        HelicopterEdit::Weight(control, 101),
        HelicopterEdit::Source(control, inverted),
        HelicopterEdit::Source(control, SourceKind::GlobalVariable(0).into()),
        HelicopterEdit::Source(control, SourceKind::Switch(SwitchLetter::H).into()),
        // The T15 can store up to CH26 here, and takes CH27 for no source.
        HelicopterEdit::Source(control, channel(26)),
    ] {
        assert!(model.edit_helicopter(edit, &T15).is_err());
    }
    assert_eq!(text(&model), MODEL);
    let highest = HelicopterEdit::Source(control, channel(25));
    model.edit_helicopter(highest, &T15).unwrap();
    let highest = HelicopterEdit::Source(control, channel(23));
    assert!(model.edit_helicopter(highest, &TX16S_MK3).is_err());

    let hardware = RadioSettings::from_bytes(b"board: t15\n")
        .hardware()
        .clone();
    let choices = model.swash_source_choices(&hardware);
    assert!(choices.contains(&channel(25)) && !choices.contains(&channel(26)));
}

#[test]
fn restores_what_the_radio_loses() {
    // The radio leaves a mix out that does nothing.
    let sent = model(
        &MODEL
            .replace("TYPE_120", "TYPE_NONE")
            .replace("value: 50", "value: 0"),
    );
    let mut saved = model("semver: 3.1.0\nfutureSetting: 5\n");
    saved.restore_lost_settings(&sent, &T15);
    assert!(saved.differences(&sent).is_empty());

    // CH32 comes back as an input, and a bad weight as another one.
    let sent = model(&MODEL.replace("Thr", "\"ch(31)\"").replace("-100", "-130"));
    let mut saved = model(&MODEL.replace("Thr", "I4").replace("-100", "126"));
    saved.restore_lost_settings(&sent, &T15);
    assert!(saved.differences(&sent).is_empty());

    // Someone turned the mix off on the radio.
    let sent = model(MODEL);
    let mut saved = model("semver: 3.1.0\nfutureSetting: 5\n");
    saved.restore_lost_settings(&sent, &T15);
    assert_eq!(saved.differences(&sent), [Part::Helicopter]);
}

#[test]
fn the_mt12_has_no_helicopter_mix() {
    let find = |board| {
        let mut radios = RadioType::DESCRIBED.iter();
        *radios.find(|radio| radio.board == board).unwrap()
    };
    let without: Vec<_> = (RadioType::DESCRIBED.iter())
        .filter(|radio| !Page::Helicopter.is_on(radio))
        .map(|radio| radio.board)
        .collect();
    assert_eq!(without, ["mt12"]);
    let mut edited = model(MODEL);
    let ring = HelicopterEdit::Ring(10);
    assert!(edited.edit_helicopter(ring.clone(), find("mt12")).is_err());
    edited.edit_helicopter(ring, find("gx12")).unwrap();
    // What a file has can still be turned off there.
    let off = HelicopterEdit::Swashplate(Swashplate::Off);
    edited.edit_helicopter(off, find("mt12")).unwrap();
}

#[test]
fn finds_sources_that_a_radio_misreads() {
    let gx12 = RadioType::DESCRIBED
        .iter()
        .find(|radio| radio.board == "gx12");
    let mix = model(&MODEL.replace("Thr", "\"ch(26)\"")).helicopter();
    assert_eq!(mix.misread_controls(&T15), [SwashControl::Collective]);
    assert!(mix.misread_controls(gx12.unwrap()).is_empty());
}
