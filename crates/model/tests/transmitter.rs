// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

use ModuleSetting as S;

const MODEL: &str = r#"semver: 3.1.0
header:
   name: "Glider"
   modelId:
      0:
         val: 4
      1:
         val: 7
moduleData:
   0:
      type: TYPE_CROSSFIRE
      antennaMode: MODE_PER_MODEL
      subType: 0
      channelsStart: 0
      channelsCount: 16
      failsafeMode: NOT_SET
      mod:
         crsf:
            telemetryBaudrate: 0
            crsfArmingMode: 1
            crsfArmingTrigger: "SA2"
            spare3: 0
   1:
      type: TYPE_MULTIMODULE
      antennaMode: MODE_PER_MODEL
      subType: 28,1
      channelsStart: 4
      channelsCount: 16
      failsafeMode: HOLD
      mod:
         multi:
            disableTelemetry: 0
            disableMapping: 1
            autoBindMode: 1
            lowPowerMode: 1
            receiverTelemetryOff: 0
            receiverHigherChannels: 0
            optionValue: 5
failsafeChannels:
   0:
      val: -512
   2:
      val: 2000
futureSetting: 5
"#;
const NEW: &str = "semver: 3.1.0\nheader:\n   name: \"New\"\n";
const IN: Module = Module::Internal;
const EX: Module = Module::External;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn radio(settings: &str) -> Hardware {
    RadioSettings::from_bytes(settings.as_bytes())
        .hardware()
        .clone()
}

fn t15() -> Hardware {
    radio("board: t15\n")
}

fn with(changes: &[(&str, &str)]) -> String {
    changes.iter().fold(MODEL.to_owned(), |text, (old, new)| {
        assert!(text.contains(old), "{old}");
        text.replacen(old, new, 1)
    })
}

/// A new model with this type in the bay.
fn external(module: ModuleType) -> Model {
    let mut model = model(NEW);
    let access = "board: t15\nserialPort:\n   AUX1:\n      mode: EXT_MODULE\n";
    model
        .edit_module(EX, ModuleEdit::Type(Some(module)), &radio(access))
        .unwrap();
    model
}

fn offered(model: &Model, setting: S, hardware: &Hardware) -> Option<SettingValues> {
    let settings = model.module(EX).settings(hardware);
    settings
        .into_iter()
        .find(|(own, _)| *own == setting)
        .map(|(_, values)| values)
}

#[test]
fn reads_modules() {
    let model = model(MODEL);
    assert_eq!(model.problem(Part::Transmitter), None);
    let internal = model.module(IN);
    assert_eq!(internal.module_type(), Some(ModuleType::Crossfire));
    assert_eq!((internal.first_channel, internal.channels), (0, 16));
    assert_eq!(internal.receiver, 4);
    assert_eq!(internal.arming_switch, Switch::parse("SA2"));
    assert_eq!(internal.value(S::ArmsWithSwitch), Some(1));
    assert!(!internal.has_failsafe());
    // The speed of the built-in one is a setting of the radio.
    let settings = internal.settings(&t15());
    assert_eq!(settings, [(S::ArmsWithSwitch, SettingValues::OnOff)]);

    let external = model.module(EX);
    assert_eq!(external.protocol().unwrap().name, "FlSky2A");
    assert_eq!(external.value(S::Subtype), Some(1));
    assert_eq!(external.protocol_option(), Some(ProtocolOption::ServoRate));
    assert_eq!(external.value(S::ProtocolOption), Some(5));
    assert_eq!(external.failsafe, Some(FailsafeMode::Hold));
    assert_eq!(external.receiver, 7);
    assert!(external.has_failsafe());

    let positions = model.failsafe_positions();
    assert_eq!(positions.len(), 32);
    assert_eq!(positions[0], FailsafePosition::At(-512));
    assert_eq!(positions[1], FailsafePosition::At(0));
    assert_eq!(positions[2], FailsafePosition::Hold);
    assert_eq!(model.trainer().mode, Some(TrainerMode::Off));
}

#[test]
fn a_model_without_modules_has_none_on() {
    let model = model(NEW);
    for place in [IN, EX] {
        assert_eq!(model.module(place).kind, ModuleKind::Off);
        assert!(model.module(place).settings(&t15()).is_empty());
    }
    let mut same = model.clone();
    same.edit_module(EX, ModuleEdit::Type(None), &t15())
        .unwrap();
    assert_eq!(text(&same), NEW);
}

#[test]
fn turns_modules_on_as_the_radio_does() {
    let model = external(ModuleType::Sbus);
    let expected = "moduleData:
   1:
      type: TYPE_SBUS
      antennaMode: MODE_PER_MODEL
      subType: 0
      channelsStart: 0
      channelsCount: 16
      failsafeMode: NOT_SET
      mod:
         sbus:
            noninverted: 0
            refreshRate: -31
";
    assert_eq!(text(&model), format!("{NEW}{expected}"));

    let channels = |module| external(module).module(EX).channels;
    assert_eq!(channels(ModuleType::Ppm), 8);
    assert_eq!(channels(ModuleType::Dsm2), 6);
    assert_eq!(channels(ModuleType::FlyskyAfhds3), 18);
    assert_eq!(channels(ModuleType::LemonDsmp), 12);

    let mut off = model.clone();
    off.edit_module(EX, ModuleEdit::Type(None), &t15()).unwrap();
    assert_eq!(text(&off), NEW);
}

#[test]
fn a_new_type_keeps_only_the_receiver() {
    let mut model = model(MODEL);
    let edit = ModuleEdit::Type(Some(ModuleType::XjtPxx1));
    model.edit_module(EX, edit, &t15()).unwrap();
    let module = model.module(EX);
    assert_eq!(module.receiver, 7);
    assert_eq!((module.first_channel, module.channels), (0, 16));
    assert_eq!(module.failsafe, Some(FailsafeMode::NotSet));
    assert!(!text(&model).contains("multi"));
    assert!(text(&model).contains("futureSetting: 5\n"));
}

#[test]
fn offers_the_types_that_the_radio_can_use() {
    let mut model = model(NEW);
    let hardware = t15();
    assert_eq!(
        model.module_type_choices(IN, &hardware),
        [ModuleType::Crossfire]
    );
    for (place, module) in [(IN, ModuleType::Multi), (EX, ModuleType::R9mPxx2)] {
        let edit = ModuleEdit::Type(Some(module));
        assert!(model.edit_module(place, edit, &hardware).is_err());
    }
    let edit = TrainerEdit::Mode(TrainerMode::TeacherBySbusInBay);
    model.edit_trainer(edit, &hardware).unwrap();
    assert!(model.module_type_choices(EX, &hardware).is_empty());
    // One that is there already can stay, and still be changed.
    let mut other = self::model(&with(&[("TYPE_MULTIMODULE", "TYPE_ISRM_PXX2")]));
    let edit = ModuleEdit::Type(Some(ModuleType::IsrmPxx2));
    other.edit_module(EX, edit, &hardware).unwrap();
    other
        .edit_module(EX, ModuleEdit::Channels(12), &hardware)
        .unwrap();
}

#[test]
fn channels_have_limits() {
    let hardware = t15();
    let mut model = external(ModuleType::XjtPxx1);
    let mut edit = |edit| {
        let result = model.edit_module(EX, edit, &hardware);
        let module = model.module(EX);
        result.map(|()| (module.first_channel, module.channels))
    };
    assert!(edit(ModuleEdit::FirstChannel(17)).is_err());
    assert_eq!(edit(ModuleEdit::FirstChannel(16)).unwrap(), (16, 16));
    assert!(edit(ModuleEdit::Channels(17)).is_err());
    assert!(edit(ModuleEdit::Channels(0)).is_err());
    assert_eq!(edit(ModuleEdit::Channels(1)).unwrap(), (16, 1));
    // The radio starts again when the kind of receiver changes.
    assert_eq!(edit(ModuleEdit::Setting(S::Variant, 1)).unwrap(), (0, 8));
    assert_eq!(edit(ModuleEdit::Setting(S::Variant, 2)).unwrap(), (0, 12));
    assert!(edit(ModuleEdit::Failsafe(FailsafeMode::Hold)).is_err());

    // Those that always send 16 can only start somewhere else.
    let mut model = external(ModuleType::Crossfire);
    assert!(
        model
            .edit_module(EX, ModuleEdit::Channels(8), &hardware)
            .is_err()
    );
    model
        .edit_module(EX, ModuleEdit::FirstChannel(16), &hardware)
        .unwrap();
    let mut lemon = external(ModuleType::LemonDsmp);
    let first = ModuleEdit::FirstChannel(1);
    assert!(lemon.edit_module(EX, first, &hardware).is_err());
}

#[test]
fn ppm_gets_a_frame_that_fits() {
    let hardware = t15();
    let mut model = external(ModuleType::Ppm);
    model
        .edit_module(EX, ModuleEdit::Channels(12), &hardware)
        .unwrap();
    assert_eq!(model.module(EX).value(S::FrameLength), Some(16));
    let mut set = |value| {
        let edit = ModuleEdit::Setting(S::FrameLength, value);
        model.edit_module(EX, edit, &hardware)
    };
    assert!(set(36).is_err());
    set(35).unwrap();
}

#[test]
fn power_depends_on_the_region() {
    let hardware = t15();
    let mut model = external(ModuleType::R9mPxx1);
    let mut set = |setting, value| {
        model
            .edit_module(EX, ModuleEdit::Setting(setting, value), &hardware)
            .unwrap();
        let module = model.module(EX);
        (module.channels, module.value(S::Power).unwrap())
    };
    assert_eq!(set(S::Power, 2), (16, 2));
    assert_eq!(set(S::Variant, 1), (16, 2));
    assert_eq!(set(S::Power, 0), (8, 0));

    let mut model = external(ModuleType::FlyskyAfhds3);
    let mut set = |setting, value| {
        let edit = ModuleEdit::Setting(setting, value);
        model.edit_module(EX, edit, &hardware).unwrap();
        model.module(EX).value(S::Power).unwrap()
    };
    assert_eq!(set(S::Power, 6), 6);
    assert_eq!(set(S::Transmission, 1), 0);
}

#[test]
fn a_new_protocol_starts_with_its_usual_settings() {
    let hardware = t15();
    let mut model = model(MODEL);
    let mut set = |setting, value| {
        model.edit_module(EX, ModuleEdit::Setting(setting, value), &hardware)?;
        Ok::<_, Error>(model.module(EX))
    };
    let dsm = set(S::Protocol, 6).unwrap();
    assert_eq!((dsm.value(S::Subtype), dsm.receiver), (Some(0), 0));
    assert_eq!(dsm.failsafe, Some(FailsafeMode::NotSet));
    assert_eq!(dsm.first_channel, 4);
    for setting in [S::BindOnChannel, S::LowPower, S::KeepsChannelOrder] {
        assert_eq!(dsm.value(setting), Some(0));
    }
    let offers = |module: &ModuleSetup, setting| {
        let mut settings = module.settings(&hardware).into_iter();
        settings.any(|(own, _)| own == setting)
    };
    assert!(offers(&dsm, S::DsmFastServos) && !offers(&dsm, S::BindOnChannel));
    assert!(!offers(&dsm, S::ProtocolOption) && !offers(&dsm, S::NoTelemetry));
    set(S::DsmFastServos, 1).unwrap();
    let dsm = set(S::DsmCloned, 1).unwrap();
    assert_eq!(dsm.value(S::DsmFullThrow), Some(0));
    assert_eq!(dsm.value(S::DsmFastServos), Some(1));
    set(S::DsmFastServos, 0).unwrap();
    assert!(set(S::ProtocolOption, 1).is_err());

    // A gap in the list of subtypes, and a protocol that the radio doesn't know.
    set(S::Protocol, 34).unwrap();
    assert!(set(S::Subtype, 3).is_err());
    assert_eq!(set(S::Subtype, 6).unwrap().value(S::Subtype), Some(6));
    let unknown = set(S::Protocol, 105).unwrap();
    assert!(unknown.protocol().is_none() && unknown.has_failsafe());
    set(S::Subtype, 7).unwrap();
    assert!(set(S::Subtype, 8).is_err());
    assert!(set(S::Protocol, 0).is_err());
}

#[test]
fn receivers_have_numbers() {
    let hardware = t15();
    let mut model = model(MODEL);
    let mut receiver = |number| model.edit_module(IN, ModuleEdit::Receiver(number), &hardware);
    assert!(receiver(64).is_err());
    receiver(63).unwrap();
    assert_eq!(text(&model), with(&[("val: 4", "val: 63")]));
    let mut ppm = external(ModuleType::Ppm);
    let edit = ModuleEdit::Receiver(1);
    assert!(ppm.edit_module(EX, edit, &hardware).is_err());
}

#[test]
fn arms_with_a_switch() {
    let hardware = t15();
    let mut model = model(MODEL);
    let choices = model.arming_switch_choices(&hardware);
    let has = |name| choices.contains(&Switch::parse(name));
    assert!(has("NONE") && has("SA2") && has("SW12") && has("TrimThrUp"));
    assert!(!has("ON") && !has("L1") && !has("FM1") && !has("TELEMETRY_STREAMING"));
    assert!(!has("RADIO_ACTIVITY") && !has("TRAINER_CONNECTED"));
    let mut arm = |name| {
        let edit = ModuleEdit::ArmingSwitch(Switch::parse(name));
        model.edit_module(IN, edit, &hardware)
    };
    assert!(arm("ON").is_err() && arm("!ON").is_err() && arm("SI0").is_err());
    assert!(arm("ONE").is_err() && arm("!TRAINER_CONNECTED").is_err());
    arm("!SB1").unwrap();
    assert_eq!(text(&model), with(&[("\"SA2\"", "\"!SB1\"")]));
    // The bay has another type.
    let edit = ModuleEdit::ArmingSwitch(Switch::parse("SA2"));
    assert!(model.edit_module(EX, edit, &hardware).is_err());
}

#[test]
fn speeds_are_those_of_the_radio() {
    let model = external(ModuleType::Crossfire);
    let count = |board: &str| match offered(&model, S::Speed, &radio(board)) {
        Some(SettingValues::Choices(choices)) => choices.len(),
        _ => 0,
    };
    assert_eq!((count("board: t15\n"), count("board: tx16smk3\n")), (5, 6));
}

#[test]
fn sets_where_channels_go_without_a_signal() {
    let mut model = model(MODEL);
    let at = FailsafePosition::At;
    model.set_failsafe_position(1, at(1024)).unwrap();
    model
        .set_failsafe_position(2, FailsafePosition::NoPulses)
        .unwrap();
    let expected = with(&[
        ("val: 2000", "val: 2001"),
        ("   2:\n", "   1:\n      val: 1024\n   2:\n"),
    ]);
    assert_eq!(text(&model), expected);
    assert!(model.set_failsafe_position(1, at(1025)).is_err());
    assert!(model.set_failsafe_position(32, at(0)).is_err());
}

#[test]
fn sets_up_a_trainer() {
    let hardware = t15();
    let mut model = model(NEW);
    let mut edit = |edit| {
        model.edit_trainer(edit, &hardware)?;
        Ok::<_, Error>(model.trainer())
    };
    edit(TrainerEdit::Mode(TrainerMode::StudentByCable)).unwrap();
    assert_eq!(edit(TrainerEdit::Channels(12)).unwrap().frame_length, 16);
    assert!(edit(TrainerEdit::FirstChannel(21)).is_err());
    assert_eq!(edit(TrainerEdit::FirstChannel(20)).unwrap().channels, 12);
    assert!(edit(TrainerEdit::Channels(13)).is_err());
    assert_eq!(edit(TrainerEdit::Channels(4)).unwrap().frame_length, 0);
    assert!(edit(TrainerEdit::Channels(3)).is_err());
    assert!(edit(TrainerEdit::FrameLength(-21)).is_err());
    assert!(edit(TrainerEdit::Delay(11)).is_err());
    edit(TrainerEdit::Delay(-4)).unwrap();
    edit(TrainerEdit::IsPositive(true)).unwrap();
    assert!(edit(TrainerEdit::Mode(TrainerMode::TeacherByBluetooth)).is_err());
    assert!(edit(TrainerEdit::Mode(TrainerMode::TeacherBySerialPort)).is_err());
    let expected = "trainerData:
   mode: SLAVE
   frameLength: 0
   channelsCount: -4
   channelsStart: 20
   delay: -4
   pulsePol: 1
";
    assert_eq!(text(&model), format!("{NEW}{expected}"));
}

/// What the simulated T15 and MK3 offered (2026-12-27). They never have a module
/// with ExpressLRS 4.0, so they leave out the trainer that needs one.
#[test]
fn offers_the_trainers_that_the_radio_offers() {
    use TrainerMode::*;
    let cable = [Off, TeacherByCable, StudentByCable];
    let modes = |model: &Model, settings| model.trainer_mode_choices(&radio(settings));
    let empty = model(NEW);
    let bay = [TeacherBySbusInBay, TeacherByPpmInBay];
    let expected = [&cable[..], &bay].concat();
    assert_eq!(modes(&empty, "board: t15\n"), expected);
    let expected = [&cable[..], &bay[..1]].concat();
    assert_eq!(modes(&empty, "board: tx16smk3\n"), expected);
    let serial = "board: t15\nserialPort:\n   AUX1:\n      mode: SBUS_TRAINER\n";
    let expected = [&cable[..], &bay, &[TeacherBySerialPort]].concat();
    assert_eq!(modes(&empty, serial), expected);
    let serial = "board: tx15\nserialPort:\n   AUX1:\n      mode: SBUS_TRAINER_INV\n";
    assert!(modes(&empty, serial).contains(&TeacherBySerialPort));
    let expected = [&cable[..], &[TeacherByMulti, TeacherByCrossfire]].concat();
    assert_eq!(modes(&model(MODEL), "board: t15\n"), expected);
    let crossfire = external(ModuleType::Crossfire);
    let expected = [&cable[..], &[TeacherByCrossfire]].concat();
    assert_eq!(modes(&crossfire, "board: t15\n"), expected);
}

#[test]
fn the_same_can_be_written_in_other_ways() {
    let same = |a: &str, b: &str| model(a).has_same_part(Part::Transmitter, &model(b));
    let serial = |name| format!("{NEW}trainerData:\n   mode: {name}\n   delay: 0\n");
    assert!(same(&serial("MASTER_BATT_COMP"), &serial("MASTER_SERIAL")));
    assert!(same(&serial("OFF"), NEW));
    assert!(same(MODEL, &with(&[("28,1", "\"28,1\"")])));
    assert!(!same(
        MODEL,
        &with(&[("channelsCount: 16", "channelsCount: 0")])
    ));
}

#[test]
fn restores_what_the_radio_changes() {
    let sent = with(&[
        ("\"SA2\"", "\"SI2\""),
        ("spare3: 0", "later: 3"),
        ("NOT_SET", "LATER"),
        ("TYPE_MULTIMODULE", "TYPE_LATER"),
        ("   2:\n", "   40:\n"),
        ("futureSetting: 5", "trainerData:\n   mode: LATER"),
    ]);
    let external = &sent[sent.find("   1:\n      type").unwrap()..sent.find("failsafeC").unwrap()];
    let saved = sent
        .replace(external, "")
        .replace("\"SI2\"", "\"NONE\"")
        .replace("            later: 3\n", "")
        .replace("LATER", "NOT_SET")
        .replace("mode: NOT_SET", "mode: OFF")
        .replace("   40:\n      val: 2000\n", "");
    let sent = model(&sent);
    let mut untouched = model(&saved);
    untouched.restore_lost_settings(&sent, &T15);
    assert!(
        untouched.differences(&sent).is_empty(),
        "{}",
        text(&untouched)
    );

    let mut changed = model(&saved.replacen("channelsStart: 0", "channelsStart: 3", 1));
    changed.restore_lost_settings(&sent, &T15);
    assert_eq!(changed.module(IN).first_channel, 3);

    // The radio fills in what a short file leaves out.
    let short = format!("{NEW}moduleData:\n   1:\n      type: TYPE_XJT_PXX1\n");
    let mut full = model(&short.replace("PXX1\n", "PXX1\n      subType: D16\n"));
    full.restore_lost_settings(&model(&short), &T15);
    assert!(full.differences(&model(&short)).is_empty());
}

#[test]
fn receivers_are_registered_with_an_id() {
    let radio = |id: &str| {
        let text = format!("board: tx16smk3\nownerRegistrationID: \"{id}\"\n");
        RadioSettings::from_bytes(text.as_bytes())
    };
    let (own, empty) = (radio("EXAMPLE1"), radio(""));
    assert_eq!(own.owner_id().as_deref(), Some("EXAMPLE1"));
    assert_eq!(empty.owner_id(), None);
    // Some radios have it only in the file.
    let ignored = "board: t20\nownerRegistrationID: \"EXAMPLE1\"\n";
    let ignored = RadioSettings::from_bytes(ignored.as_bytes());
    assert_eq!(ignored.owner_id(), None);
    let with_id = |module: &str, id: &str| {
        let id = format!("modelRegistrationID: {id}\n");
        model(&format!(
            "{NEW}moduleData:\n   1:\n      type: {module}\n{id}"
        ))
    };
    for (module, registers) in [
        ("TYPE_R9M_PXX2", true),
        ("TYPE_R9M_LITE_PXX2", true),
        ("TYPE_R9M_LITE_PRO_PXX2", true),
        ("TYPE_ISRM_PXX2", true),
        ("TYPE_ISRM_PXX2\n      subType: ACCESS", true),
        ("TYPE_ISRM_PXX2\n      subType: D16", false),
        ("TYPE_XJT_LITE_PXX2", false),
        ("TYPE_R9M_PXX1", false),
    ] {
        let other = with_id(module, "EXAMPLE2");
        assert_eq!(other.registers_receivers(), registers, "{module}");
        assert_eq!(other.has_other_registration_id(&own), registers, "{module}");
        // The radio makes one up if it has none, and nobody knows which.
        assert!(!other.has_other_registration_id(&empty));
    }
    let mut same = with_id("TYPE_R9M_PXX2", "\"EXAMPLE1\"");
    let mut none = with_id("TYPE_R9M_PXX2", "\"\"");
    assert_eq!(same.registration_id().as_deref(), Some("EXAMPLE1"));
    assert_eq!(none.registration_id(), None);
    // Logs and error texts never have it, not even as the bytes of the file.
    let shown = format!("{same:?}");
    assert_eq!(
        shown,
        "Model { path: \"model1.yml\", changed_parts: [], .. }"
    );
    for model in [&same, &none] {
        assert!(!model.has_other_registration_id(&own));
    }

    for bad in ["", "123456789", "Ä"] {
        assert!(same.set_registration_id(bad).is_err(), "{bad}");
    }
    none.set_registration_id("12: 4").unwrap();
    assert_eq!(none.registration_id().as_deref(), Some("12: 4"));
    assert_eq!(none.changed_parts(), [Part::RegistrationId]);
    // This isn't the source with such a name.
    none.set_registration_id("tele(3)").unwrap();
    assert!((1..=60).all(|sensor| none.sensor_uses(sensor).is_empty()));
    let mut without = model(MODEL);
    without.set_registration_id("1234").unwrap();
    assert!(text(&without).ends_with("modelRegistrationID: \"1234\"\n"));

    // It isn't lost if the radio fills it in while someone changes the module.
    let path = std::env::temp_dir().join(format!("txw-{}-filled-in.yml", std::process::id()));
    std::fs::write(&path, MODEL).unwrap();
    let mut edited = Model::open(&path).unwrap();
    let first = ModuleEdit::FirstChannel(2);
    edited.edit_module(EX, first, &t15()).unwrap();
    std::fs::write(&path, text(&without)).unwrap();
    let outcome = edited.save(Overwrite::Ask).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(outcome, SaveOutcome::Saved));
    assert_eq!(edited.registration_id().as_deref(), Some("1234"));
    assert_eq!(edited.module(EX).first_channel, 2);

    // A simulated radio fills in its own one.
    let sent = model(MODEL);
    for (changed, expected) in [(MODEL, None), (&text(&without), Some("5678"))] {
        let mut saved = model(changed);
        saved.set_registration_id("5678").unwrap();
        saved.restore_lost_settings(if expected.is_some() { &without } else { &sent }, &T15);
        assert_eq!(saved.registration_id().as_deref(), expected);
    }
}

#[test]
fn names_every_protocol_once() {
    let numbers: Vec<_> = MultiProtocol::ALL.iter().map(|p| p.number).collect();
    assert!(numbers.is_sorted_by(|a, b| a < b));
    assert_eq!(numbers.len(), 95);
    // Without those that the radio leaves out of its list.
    for missing in [27, 38, 54, 75, 86, 87, 88, 101] {
        assert!(MultiProtocol::find(missing).is_none());
    }
}
