// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::ControlFlow;

use super::*;
use crate::connection::Stage;
use crate::test_device::{F4, F4_LARGE, H7, Mode, TestBus};
use crate::test_files::TestFirmware;

const SMALL: usize = 32 * 1024;

fn firmware(bytes: Vec<u8>) -> Firmware {
    Firmware::check(FirmwareFile::open(bytes).unwrap()).unwrap()
}

fn older(board: &'static str) -> TestFirmware {
    TestFirmware {
        version: "2.11.5",
        seed: 99,
        length: 170_000,
        ..TestFirmware::new(board)
    }
}

/// A radio with firmware in it, and newer firmware for it.
fn gx12() -> (TestBus, Firmware) {
    let bus = TestBus::new(F4, &older("gx12").bin(SMALL), &[]);
    (bus, firmware(TestFirmware::new("gx12").bin(SMALL)))
}

fn tx15() -> (TestBus, Firmware) {
    let old = older("tx15");
    let bus = TestBus::new(H7, &old.bootloader(0x1_0000), &old.program(EXTERNAL));
    (bus, firmware(TestFirmware::new("tx15").uf2()))
}

fn connect(bus: &TestBus) -> Result<ConnectedRadio> {
    ConnectedRadio::find_on(Arc::new(bus.clone())).map(Option::unwrap)
}

/// Whether the radio has the firmware now.
fn has(bus: &TestBus, firmware: &Firmware) -> bool {
    let radio = bus.radio();
    let external = firmware.external().unwrap_or_default();
    radio.internal.starts_with(firmware.internal()) && radio.external.starts_with(external)
}

fn write(bus: &TestBus, firmware: &Firmware) -> Result<(), WriteError> {
    connect(bus).unwrap().write(firmware, &mut quietly)
}

#[test]
fn finds_out_which_radio_it_is() {
    let (bus, _) = gx12();
    let radio = connect(&bus).unwrap();
    assert_eq!(radio.radio().unwrap().board, "gx12");
    assert_eq!(radio.name().unwrap().version, "2.11.5 (0123abcd)");
    let (bus, _) = tx15();
    assert_eq!(connect(&bus).unwrap().radio().unwrap().board, "tx15");
}

#[test]
fn only_one_device_can_be_there() {
    let (bus, _) = gx12();
    bus.radio().others = 1;
    assert_eq!(connect(&bus).err(), Some(Error::SeveralDevices));
    bus.radio().others = 0;
    bus.radio().mode = Mode::Runs;
    let found = ConnectedRadio::find_on(Arc::new(bus.clone()));
    assert!(found.unwrap().is_none());
}

#[test]
fn problems_of_the_computer_are_passed_on() {
    for problem in [Error::NoPermission, Error::NoDriver] {
        let (bus, _) = gx12();
        bus.radio().problem = Some(problem.clone());
        assert_eq!(connect(&bus).err(), Some(problem));
    }
}

#[test]
fn a_device_without_a_name_needs_the_person() {
    let bus = TestBus::new(F4, &[], &[]);
    let mut radio = connect(&bus).unwrap();
    assert_eq!((radio.name(), radio.radio()), (None, None));
    let new = firmware(TestFirmware::new("gx12").bin(SMALL));
    let error = radio.write(&new, &mut quietly).unwrap_err();
    assert_eq!(
        (error.error, error.is_changed),
        (Error::UnknownRadio, false)
    );
    assert_eq!(radio.read(&mut quietly), Err(Error::UnknownRadio));

    let which = |board| Radio::for_board(board).unwrap();
    for other in ["tx16s", "tx15", "n14"] {
        let error = radio.say_which(which(other));
        assert_eq!(error, Err(Error::OtherProcessor(other)));
    }
    radio.say_which(which("gx12")).unwrap();
    radio.write(&new, &mut quietly).unwrap();
    assert!(has(&bus, &new));
}

#[test]
fn the_old_v12_is_not_the_new_one() {
    let bus = TestBus::new(F4, &older("v12").bin(SMALL), &[]);
    let mut radio = connect(&bus).unwrap();
    assert_eq!(radio.name().unwrap().board, "v12");
    assert_eq!(radio.radio(), None);
    let v12 = Radio::for_board("v12").unwrap();
    assert_eq!(radio.say_which(v12), Err(Error::OtherProcessor("v12")));
}

#[test]
fn firmware_for_another_radio_is_refused() {
    let (bus, _) = gx12();
    let before = bus.radio().internal.clone();
    let mut radio = connect(&bus).unwrap();
    for other in [
        TestFirmware::new("boxer").bin(SMALL),
        TestFirmware::new("tx16s").bin(128 * 1024),
        TestFirmware::new("tx15").uf2(),
    ] {
        let error = radio.write(&firmware(other), &mut quietly).unwrap_err();
        assert!(matches!(
            error.error,
            Error::OtherRadio { radio: "gx12", .. }
        ));
        assert!(!error.is_changed);
    }
    assert!(bus.radio().internal == before && bus.radio().erased.is_empty());
}

#[test]
fn writes_a_radio_with_one_memory() {
    let (bus, new) = gx12();
    let mut stages = Vec::new();
    let mut radio = connect(&bus).unwrap();
    let result = radio.write(&new, &mut |progress| {
        assert!(progress.done <= progress.total);
        assert_eq!(
            progress.can_stop,
            progress.stage == Stage::Comparing || {
                progress.stage == Stage::Erasing && progress.done == 0
            }
        );
        if stages
            .last()
            .is_none_or(|(stage, _)| *stage != progress.stage)
        {
            stages.push((progress.stage, false));
        }
        stages.last_mut().unwrap().1 = progress.done == progress.total;
        ControlFlow::Continue(())
    });
    result.unwrap();
    let all = [
        Stage::Comparing,
        Stage::Erasing,
        Stage::Writing,
        Stage::Checking,
    ];
    assert_eq!(stages, all.map(|stage| (stage, true)));
    assert!(has(&bus, &new));
    // The firmware ends in the sixth block.
    let erased = bus.radio().erased.clone();
    assert_eq!(
        erased,
        [0, 0x4000, 0x8000, 0xc000, 0x1_0000, 0x2_0000].map(|a| INTERNAL + a)
    );
    assert_eq!(bus.radio().mode, Mode::Processor);
}

#[test]
fn writes_only_blocks_that_differ() {
    let (bus, new) = gx12();
    write(&bus, &new).unwrap();
    bus.start_dfu_again();
    write(&bus, &new).unwrap();
    assert!(bus.radio().erased.is_empty());

    // Like another start-up picture.
    let mut file = new.file().clone();
    file.replace(0, 0x2_4000..0x2_4004, &[1, 2, 3, 4]).unwrap();
    let changed = Firmware::check(file).unwrap();
    write(&bus, &changed).unwrap();
    assert_eq!(bus.radio().erased, [INTERNAL + 0x2_0000]);
    assert!(has(&bus, &changed));
}

#[test]
fn writes_a_large_radio() {
    let large = TestFirmware {
        length: 1_300_000,
        ..TestFirmware::new("tx16s")
    };
    let bus = TestBus::new(F4_LARGE, &older("tx16s").bin(128 * 1024), &[]);
    let new = firmware(large.bin(128 * 1024));
    write(&bus, &new).unwrap();
    assert!(has(&bus, &new));
}

#[test]
fn writes_a_radio_with_two_memories() {
    let (bus, new) = tx15();
    let mut stages = Vec::new();
    let mut radio = connect(&bus).unwrap();
    let result = radio.write(&new, &mut |progress| {
        stages.push(progress.stage);
        ControlFlow::Continue(())
    });
    result.unwrap();
    stages.dedup();
    let once = [
        Stage::Comparing,
        Stage::Erasing,
        Stage::Writing,
        Stage::Checking,
    ];
    let expected = [&once[..], &[Stage::Restarting], &once[..]].concat();
    assert_eq!(stages, expected);
    assert!(has(&bus, &new));
    assert_eq!(
        bus.radio().erased,
        [INTERNAL, EXTERNAL, EXTERNAL + 0x1_0000, EXTERNAL + 0x2_0000]
    );
    // It restarts by itself.
    assert_eq!(bus.radio().mode, Mode::Runs);
}

#[test]
fn an_unchanged_bootloader_is_left_alone() {
    let (bus, new) = tx15();
    write(&bus, &new).unwrap();
    bus.start_dfu_again();
    let blocks = bus.radio().external.len();
    bus.radio().external[blocks / 3] ^= 1;
    write(&bus, &new).unwrap();
    let erased = bus.radio().erased.clone();
    assert_eq!(erased, [EXTERNAL + 0x1_0000]);
    assert!(has(&bus, &new));
}

#[test]
fn a_radio_that_does_not_come_back_is_reported() {
    let (bus, new) = tx15();
    bus.radio().stays_away = true;
    let error = write(&bus, &new).unwrap_err();
    assert_eq!((error.error, error.is_changed), (Error::DidNotReturn, true));
    bus.radio().stays_away = false;
    bus.start_dfu_again();
    write(&bus, &new).unwrap();
    assert!(has(&bus, &new));
}

#[test]
fn edgetx_dfu_mode_is_only_half_of_a_radio() {
    let (bus, _) = tx15();
    bus.radio().mode = Mode::EdgeTx;
    assert_eq!(connect(&bus).err(), Some(Error::NeedsNewStart));
}

#[test]
fn reads_everything_and_can_write_it_back() {
    let (bus, new) = gx12();
    let before = bus.radio().internal.clone();
    let copy = connect(&bus).unwrap().read(&mut quietly).unwrap();
    assert!(copy.to_bytes() == before);
    assert!(bus.radio().erased.is_empty());

    write(&bus, &new).unwrap();
    bus.start_dfu_again();
    let radio = Radio::for_board("gx12").unwrap();
    let copy = Firmware::check_copy(copy, radio).unwrap();
    write(&bus, &copy).unwrap();
    assert!(bus.radio().internal == before);
}

#[test]
fn reads_both_memories_and_can_write_them_back() {
    let (bus, new) = tx15();
    let mut radio = connect(&bus).unwrap();
    let copy = radio.read(&mut quietly).unwrap();
    assert!(bus.radio().erased.is_empty());
    assert_eq!(bus.radio().mode, Mode::Runs);
    assert_eq!(radio.read(&mut quietly), Err(Error::NeedsNewStart));
    let error = radio.write(&new, &mut quietly).unwrap_err();
    assert_eq!(
        (error.error, error.is_changed),
        (Error::NeedsNewStart, false)
    );
    drop(radio);

    let copy = Firmware::check(FirmwareFile::open(copy.to_bytes().to_vec()).unwrap()).unwrap();
    assert!(has(&bus, &copy));
    assert_eq!(copy.version(), "v2.11.5-rc1 (0123abcd)");
    bus.start_dfu_again();
    write(&bus, &new).unwrap();
    bus.start_dfu_again();
    write(&bus, &copy).unwrap();
    assert!(has(&bus, &copy));
}

#[test]
fn broken_firmware_is_not_kept_as_a_copy() {
    let (bus, _) = tx15();
    bus.radio().external[8..12].fill(0xff);
    let read = connect(&bus).unwrap().read(&mut quietly);
    assert_eq!(read, Err(Error::NoFirmware));
    assert_eq!(bus.radio().mode, Mode::Runs);
}

#[test]
fn a_locked_radio_stays_locked() {
    let (bus, _) = gx12();
    bus.radio().is_locked = true;
    assert_eq!(connect(&bus).err(), Some(Error::Locked));
    assert!(bus.radio().erased.is_empty());
}

#[test]
fn memory_that_does_not_keep_what_it_gets_is_noticed() {
    let (bus, new) = gx12();
    let index = 0x1_2345;
    let wrong = !new.internal()[index];
    bus.radio().bad_cell = Some(INTERNAL + index as u32);
    // Erasing works there, but writing doesn't.
    assert_ne!(wrong, 0);
    let error = write(&bus, &new).unwrap_err();
    assert_eq!(
        (error.error, error.is_changed),
        (Error::Differs(INTERNAL + index as u32), true)
    );
}

#[test]
fn devices_that_do_not_answer_while_they_erase_work_too() {
    for (bus, new) in [gx12(), tx15()] {
        bus.radio().is_silent = true;
        write(&bus, &new).unwrap();
        assert!(has(&bus, &new));
    }
}

#[test]
fn stopping_is_possible_until_something_changes() {
    for (bus, new) in [gx12(), tx15()] {
        let before = bus.radio().internal.clone();
        let mut radio = connect(&bus).unwrap();
        let error = radio.write(&new, &mut |_| ControlFlow::Break(()));
        assert_eq!(
            error.map_err(|e| (e.error, e.is_changed)),
            Err((Error::Cancelled, false))
        );
        assert!(bus.radio().internal == before);
        // Asking for it later does nothing.
        let result = radio.write(&new, &mut |progress| match progress.can_stop {
            true => ControlFlow::Continue(()),
            false => ControlFlow::Break(()),
        });
        result.unwrap();
        assert!(has(&bus, &new));
    }
    let (bus, _) = gx12();
    let read = connect(&bus).unwrap().read(&mut |_| ControlFlow::Break(()));
    assert_eq!(read, Err(Error::Cancelled));
}

/// Pulls the cable out at requests all over the way, and writes again after it.
fn pull_out_everywhere(
    new: &TestFirmware,
    bus: impl Fn(&TestFirmware) -> TestBus,
    new_file: Vec<u8>,
) {
    let old = TestFirmware {
        length: 20_000,
        ..older(new.board)
    };
    let new = firmware(new_file);
    let new_radio = || {
        let bus = bus(&old);
        bus.radio().piece = 4096;
        bus
    };
    let bus = new_radio();
    write(&bus, &new).unwrap();
    let requests = bus.radio().requests;
    let (mut changed, mut unchanged) = (0, 0);
    for request in 0..requests {
        let bus = new_radio();
        let before = {
            let radio = bus.radio();
            (radio.internal.clone(), radio.external.clone())
        };
        bus.radio().unplug_at = Some(request);
        let result = match connect(&bus) {
            Ok(mut radio) => radio.write(&new, &mut quietly),
            Err(error) => Err(WriteError {
                error,
                is_changed: false,
            }),
        };
        match result {
            // The last requests only start the radio.
            Ok(()) => assert!(has(&bus, &new), "{request}"),
            Err(error) => {
                let expected = [Error::Gone, Error::DidNotReturn];
                assert!(expected.contains(&error.error), "{request}: {error:?}");
                let radio = bus.radio();
                let is_same = radio.internal == before.0 && radio.external == before.1;
                assert!(error.is_changed || is_same, "{request}");
                match error.is_changed {
                    true => changed += 1,
                    false => unchanged += 1,
                }
            }
        }
        bus.start_dfu_again();
        let mut radio = connect(&bus).unwrap();
        // The app remembers which one it was.
        radio.say_which(new.radio()).unwrap();
        radio.write(&new, &mut quietly).unwrap();
        assert!(has(&bus, &new), "{request}");
    }
    assert!(changed > 10 && unchanged > 10, "{changed} {unchanged}");
}

#[test]
fn a_cable_pulled_out_anywhere_can_be_put_right() {
    let new = TestFirmware {
        length: 10_001,
        ..TestFirmware::new("gx12")
    };
    let bus = |old: &TestFirmware| TestBus::new(F4, &old.bin(SMALL), &[]);
    pull_out_everywhere(&new, bus, new.bin(SMALL));
}

#[test]
fn a_cable_pulled_out_anywhere_with_two_memories_can_be_put_right() {
    let new = TestFirmware {
        length: 10_001,
        ..TestFirmware::new("tx15")
    };
    let bus =
        |old: &TestFirmware| TestBus::new(H7, &old.bootloader(0x1_0000), &old.program(EXTERNAL));
    pull_out_everywhere(&new, bus, new.uf2());
}
