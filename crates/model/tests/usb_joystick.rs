// SPDX-License-Identifier: GPL-3.0-or-later

//! The files in these tests were written by hand from the specification. None
//! comes from a radio or a simulator.

use tx_workshop_model::*;

const MODEL: &str = r#"semver: 3.1.0
usbMode: JOYSTICK
usbJoystickExtMode: 1
usbJoystickIfMode: GAMEPAD
usbJoystickCircularCut: 3
usbJoystickCh:
   0:
      mode: CH_AXIS
      inversion: 1
      param: 8
      btn_num: 0
      switch_npos: 0
   1:
      mode: CH_BUTTON
      inversion: 0
      param: 4
      btn_num: 30
      switch_npos: 2
   2:
      mode: CH_SIM
      inversion: 0
      param: 3
      btn_num: 0
      switch_npos: 0
futureSetting: 5
"#;

fn model(text: &str) -> Model {
    Model::from_bytes("model1.yml", text.as_bytes().to_vec())
}

fn text(model: &Model) -> String {
    String::from_utf8(model.to_bytes()).unwrap()
}

fn buttons(press: JoystickPress, first: u8, positions: u8) -> JoystickRole {
    JoystickRole::Buttons {
        press,
        first,
        positions,
    }
}

#[test]
fn reads_the_settings() {
    let usb = model(MODEL).usb();
    assert_eq!(usb.mode, Some(UsbMode::Joystick));
    assert!(usb.has_roles);
    assert_eq!(usb.kind, Some(JoystickKind::Gamepad));
    assert_eq!(usb.circles, Some(JoystickCircles::XyAndZRotZ));
    assert_eq!(usb.channels.len(), 26);
    assert_eq!(
        usb.channels[0].role,
        JoystickRole::Axis(JoystickAxis::Wheel)
    );
    assert!(usb.channels[0].is_inverted);
    let expected = buttons(JoystickPress::HoldFewer, 30, 3);
    assert_eq!(usb.channels[1].role, expected);
    assert_eq!(expected.buttons(), 30..32);
    let throttle = JoystickRole::Control(ControlAxis::Throttle);
    assert_eq!(usb.channels[2].role, throttle);
    assert_eq!(usb.channels[3].role, JoystickRole::None);

    let usb = model("semver: 3.1.0\n").usb();
    assert_eq!(usb.mode, Some(UsbMode::Radio));
    assert_eq!(usb.kind, Some(JoystickKind::Joystick));
    assert!(!usb.has_roles);
}

#[test]
fn edits_only_what_was_asked() {
    let mut edited = model(MODEL);
    for edit in [
        UsbEdit::Mode(UsbMode::Ask),
        UsbEdit::Kind(JoystickKind::MultiAxis),
        UsbEdit::Circles(JoystickCircles::None),
        UsbEdit::Role(1, buttons(JoystickPress::Hold, 24, 8)),
        UsbEdit::Inverted(2, true),
        UsbEdit::Role(2, JoystickRole::Control(ControlAxis::Throttle)),
    ] {
        edited.edit_usb(edit).unwrap();
    }
    let expected = MODEL
        .replace("usbMode: JOYSTICK", "usbMode: ASK")
        .replace("GAMEPAD", "MULTIAXIS")
        .replace("Cut: 3", "Cut: 0")
        .replace("param: 4", "param: 0")
        .replace("btn_num: 30", "btn_num: 24")
        .replace("switch_npos: 2", "switch_npos: 7")
        .replace(
            "inversion: 0\n      param: 3",
            "inversion: 1\n      param: 3",
        );
    assert_eq!(text(&edited), expected);
    assert_eq!(edited.changed_parts(), [Part::Usb]);

    let mut new = model("semver: 3.1.0\n");
    let role = JoystickRole::Axis(JoystickAxis::RotX);
    new.edit_usb(UsbEdit::Role(25, role.clone())).unwrap();
    assert_eq!(new.usb().channels[25].role, role);
    new.edit_usb(UsbEdit::Role(25, JoystickRole::None)).unwrap();
    assert!(new.differences(&model("semver: 3.1.0\n")).is_empty());
}

#[test]
fn refuses_what_does_not_fit() {
    let mut model = model(MODEL);
    for (channel, role) in [
        (26, JoystickRole::None),
        (0, JoystickRole::Unknown),
        (0, buttons(JoystickPress::Hold, 31, 2)),
        (0, buttons(JoystickPress::Hold, 0, 9)),
        (0, buttons(JoystickPress::Hold, 0, 0)),
        (0, buttons(JoystickPress::Toggle, 0, 2)),
        (0, buttons(JoystickPress::UpAndDown, 0, 1)),
        (0, buttons(JoystickPress::HoldFewer, 30, 4)),
    ] {
        assert!(model.edit_usb(UsbEdit::Role(channel, role)).is_err());
    }
    assert_eq!(text(&model), MODEL);
    let fits = buttons(JoystickPress::HoldFewer, 31, 2);
    model.edit_usb(UsbEdit::Role(0, fits)).unwrap();
}

#[test]
fn finds_channels_that_clash() {
    let mut model = model(MODEL);
    assert!(model.usb().clashes().is_empty());
    for (channel, role) in [
        (3, buttons(JoystickPress::UpAndDown, 29, 2)),
        (4, JoystickRole::Control(ControlAxis::Throttle)),
        // More than one channel can be a wheel, but not an X axis.
        (5, JoystickRole::Axis(JoystickAxis::Wheel)),
        (6, JoystickRole::Axis(JoystickAxis::X)),
        (7, JoystickRole::Axis(JoystickAxis::X)),
    ] {
        model.edit_usb(UsbEdit::Role(channel, role)).unwrap();
    }
    assert_eq!(model.usb().clashes(), [(1, 3), (2, 4), (6, 7)]);
    model.edit_usb(UsbEdit::HasRoles(false)).unwrap();
    assert!(model.usb().clashes().is_empty());
}

#[test]
fn restores_what_the_radio_loses() {
    // It loses every channel from one that it can't use on, and unknown modes.
    let sent = MODEL
        .replace("   1:\n", "   26:\n      mode: CH_SIM\n   1:\n")
        .replace("usbMode: JOYSTICK", "usbMode: FUTURE");
    let sent = model(&sent);
    let first = MODEL.find("   1:\n").unwrap();
    let saved = MODEL[..first].replace("usbMode: JOYSTICK", "usbMode: GLOBAL");
    let mut saved = model(&(saved + "futureSetting: 5\n"));
    saved.restore_lost_settings(&sent, &T15);
    assert!(saved.differences(&sent).is_empty());

    // Someone changed these on the radio.
    let sent = model(MODEL);
    let mut saved = model(&MODEL.replace("CH_SIM", "CH_NONE"));
    saved.restore_lost_settings(&sent, &T15);
    assert_eq!(saved.differences(&sent), [Part::Usb]);
}
