// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::ControlFlow;
use std::time::Duration;

use super::*;
use crate::connection::Stage;
use crate::dfu::RequestError;
use crate::test_device::{Early, F4, F4_LARGE, H7, Mode, PAUSE, TestBus};
use crate::test_files::TestFirmware;

const SMALL: usize = 32 * 1024;

/// The stages of writing to one memory.
const ONCE: [Stage; 4] = [
    Stage::Comparing,
    Stage::Erasing,
    Stage::Writing,
    Stage::Checking,
];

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
    ConnectedRadio::find_on(Arc::new(bus.clone()), false).map(Option::unwrap)
}

fn repair(bus: &TestBus) -> ConnectedRadio {
    let radio = ConnectedRadio::find_on(Arc::new(bus.clone()), true);
    radio.unwrap().unwrap()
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
    let found = ConnectedRadio::find_on(Arc::new(bus.clone()), false);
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
    assert_eq!(stages, ONCE.map(|stage| (stage, true)));
    assert!(has(&bus, &new));
    // The firmware ends in the sixth block.
    let erased = bus.radio().erased.clone();
    // The start of the firmware goes first.
    assert_eq!(
        erased,
        [0x8000, 0, 0x4000, 0xc000, 0x1_0000, 0x2_0000].map(|a| INTERNAL + a)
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
    assert_eq!(bus.radio().erased, [INTERNAL + 0x8000, INTERNAL + 0x2_0000]);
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
    let expected = [&ONCE[..], &[Stage::Restarting], &ONCE].concat();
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
    assert_eq!(erased, [EXTERNAL, EXTERNAL + 0x1_0000]);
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
fn waiting_for_a_radio_ends() {
    let (bus, new) = tx15();
    bus.radio().never_ready = true;
    let error = write(&bus, &new).unwrap_err();
    assert_eq!((error.error, error.is_changed), (Error::NoAnswer, true));
    let waited = bus.radio().clock.as_secs();
    assert!((30..60).contains(&waited), "{waited}");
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
fn a_radio_without_edgetx_bootloader_can_be_written_but_not_copied() {
    let (bus, new) = tx15();
    bus.radio().internal[0x1a0..0x1a6].copy_from_slice(b"other-");
    let mut radio = connect(&bus).unwrap();
    assert_eq!((radio.name(), radio.radio()), (None, None));
    radio.say_which(new.radio()).unwrap();
    assert_eq!(radio.read(&mut quietly), Err(Error::CannotCopy));
    radio.write(&new, &mut quietly).unwrap();
    assert!(has(&bus, &new));
}

#[test]
fn what_is_behind_the_bootloader_stays() {
    let (bus, new) = tx15();
    bus.radio().internal[0x1_8000..0x1_8004].copy_from_slice(b"mine");
    write(&bus, &new).unwrap();
    assert!(has(&bus, &new));
    assert_eq!(bus.radio().erased[0], INTERNAL);
    assert_eq!(&bus.radio().internal[0x1_8000..0x1_8004], b"mine");
}

#[test]
fn what_is_behind_the_bootloader_survives_a_second_try() {
    let (bus, new) = tx15();
    bus.radio().internal[0x1_8000..0x1_8004].copy_from_slice(b"mine");
    bus.radio().bad_cell = Some(INTERNAL + 0x5000);
    let mut radio = connect(&bus).unwrap();
    let error = radio.write(&new, &mut quietly).unwrap_err();
    assert_eq!(error.error, Error::Differs(INTERNAL + 0x5000));
    bus.radio().bad_cell = None;
    radio.write(&new, &mut quietly).unwrap();
    assert_eq!(&bus.radio().internal[0x1_8000..0x1_8004], b"mine");
}

#[test]
fn a_request_that_fails_once_does_not_look_like_damaged_memory() {
    for (bus, new) in [gx12(), tx15()] {
        write(&bus, &new).unwrap();
        bus.start_dfu_again();
        write(&bus, &new).unwrap();
        let requests = bus.radio().requests;
        for request in (0..requests).step_by(3) {
            bus.start_dfu_again();
            bus.radio().refuse_at = Some(request);
            if let Ok(mut radio) = connect(&bus) {
                // One in a name can leave it unread, but then nothing is written.
                match radio.write(&new, &mut quietly) {
                    Ok(()) => (),
                    Err(error) => assert!(!error.is_changed, "{request}: {error:?}"),
                }
            }
            assert!(bus.radio().erased.is_empty(), "{request}");
        }
    }
}

#[test]
fn a_locked_radio_is_not_changed_by_a_repair() {
    let (bus, new) = gx12();
    bus.radio().is_locked = true;
    let mut radio = repair(&bus);
    radio.say_which(new.radio()).unwrap();
    let error = radio.write(&new, &mut quietly).unwrap_err();
    assert_eq!((error.error, error.is_changed), (Error::Locked, false));
}

/// It is behind the end of the firmware that is written next.
#[test]
fn a_repair_reaches_memory_behind_the_firmware() {
    let (bus, new) = gx12();
    let large = TestFirmware {
        length: 800_000,
        ..older("gx12")
    };
    bus.radio().loses_power_badly = true;
    let mut radio = connect(&bus).unwrap();
    bus.radio().unplug_while = Some((Stage::Writing, INTERNAL + 0x9_0000));
    let result = radio.write(&firmware(large.bin(SMALL)), &mut quietly);
    assert!(result.unwrap_err().is_changed && bus.radio().is_unreadable());
    bus.start_dfu_again();
    write(&bus, &new).unwrap();
    let mut radio = connect(&bus).unwrap();
    assert!(matches!(radio.read(&mut quietly), Err(Error::Refused(_))));
    drop(radio);

    bus.start_dfu_again();
    let mut radio = repair(&bus);
    radio.say_which(new.radio()).unwrap();
    radio.write(&new, &mut quietly).unwrap();
    assert!(new.is_in(&connect(&bus).unwrap().read(&mut quietly).unwrap()));
}

#[test]
fn only_an_unfinished_change_prevents_a_copy() {
    let (bus, new) = gx12();
    let mut radio = connect(&bus).unwrap();
    radio.write(&new, &mut quietly).unwrap();
    let copy = radio.read(&mut quietly).unwrap();
    assert!(new.is_in(&copy));
    let place = new.internal().len() - 1;
    let old = firmware(older("gx12").bin(SMALL));
    bus.radio().bad_cell = Some(INTERNAL + place as u32);
    let error = radio.write(&old, &mut quietly).unwrap_err();
    assert!(error.is_changed);
    assert_eq!(radio.read(&mut quietly), Err(Error::NoFirmware));
}

#[test]
fn memory_that_can_no_longer_be_read_can_be_written_again() {
    for (bus, new) in [gx12(), tx15()] {
        for hangs in [None, Some(RequestError::Gone), Some(RequestError::NoAnswer)] {
            for stage in [Stage::Erasing, Stage::Writing] {
                bus.start_dfu_again();
                {
                    let mut radio = bus.radio();
                    radio.loses_power_badly = true;
                    radio.hangs = hangs.clone();
                    radio.unplug_while = Some((stage, INTERNAL));
                    // Something in that block differs again.
                    radio.internal[0x21] ^= 0xff;
                }
                let mut radio = connect(&bus).unwrap();
                radio.say_which(new.radio()).unwrap();
                let error = radio.write(&new, &mut quietly).unwrap_err();
                assert_eq!((error.error, error.is_changed), (Error::Gone, true));
                assert!(bus.radio().is_unreadable());

                bus.start_dfu_again();
                let begin = bus.radio().clock;
                let found = connect(&bus);
                assert!((bus.radio().clock - begin).as_secs() < 20);
                let mut radio = if let Some(hangs) = &hangs {
                    assert_eq!(found.err(), Some(hangs.clone().into()));
                    bus.start_dfu_again();
                    repair(&bus)
                } else {
                    let found = found.unwrap();
                    assert_eq!(found.name(), None);
                    found
                };
                assert_eq!(radio.radio(), None);
                radio.say_which(new.radio()).unwrap();
                radio.write(&new, &mut quietly).unwrap();
                assert!(has(&bus, &new) && !bus.radio().is_unreadable());
            }
        }
    }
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

fn stages(radio: &ConnectedRadio) -> Vec<Stage> {
    radio.timings().iter().map(|timing| timing.stage).collect()
}

#[test]
fn radios_can_answer_early_questions_in_any_way() {
    for early in [
        Early::Waits,
        Early::IsBusy,
        Early::Refuses,
        Early::IsSilent,
        Early::GivesUp,
    ] {
        for (bus, new) in [gx12(), tx15()] {
            bus.radio().early = early;
            connect(&bus).unwrap().read(&mut quietly).unwrap();
            bus.start_dfu_again();
            write(&bus, &new).unwrap();
            assert!(has(&bus, &new), "{early:?}");
            // Nothing was done twice.
            let mut erased = bus.radio().erased.clone();
            erased.sort_unstable();
            assert!(erased.is_sorted_by(|a, b| a < b), "{early:?}");
            let took = bus.radio().clock.as_secs();
            assert!(took < 60, "{early:?}: {took} s");
        }
    }
}

#[test]
fn firmware_that_was_spoiled_by_early_questions_is_written_again() {
    for early in [Early::Spoils, Early::SpoilsAndSaysSoLater] {
        for (bus, new) in [gx12(), tx15()] {
            bus.radio().early = early;
            let mut radio = connect(&bus).unwrap();
            radio.write(&new, &mut quietly).unwrap();
            assert!(has(&bus, &new), "{early:?}");
            assert!(stages(&radio).ends_with(&ONCE[1..]));
            assert_eq!(stages(&radio)[..4], ONCE);
            assert_eq!(stages(&radio)[4..7], ONCE[1..]);
        }
    }
}

/// Then every usual try would end the same way.
#[test]
fn a_repair_gives_a_radio_its_pauses_from_the_start() {
    for (bus, new) in [gx12(), tx15()] {
        bus.radio().early = Early::Leaves;
        for _ in 0..2 {
            let mut radio = connect(&bus).unwrap();
            radio.say_which(new.radio()).unwrap();
            let error = radio.write(&new, &mut quietly).unwrap_err();
            assert_eq!((error.error, error.is_changed), (Error::Gone, true));
            bus.start_dfu_again();
        }
        let mut radio = repair(&bus);
        radio.say_which(new.radio()).unwrap();
        radio.write(&new, &mut quietly).unwrap();
        assert!(has(&bus, &new));
    }
}

#[test]
fn waiting_for_a_radio_that_never_gets_done_ends() {
    for early in [Early::IsBusy, Early::Refuses, Early::IsSilent] {
        for is_patient in [false, true] {
            let (bus, new) = gx12();
            bus.radio().early = early;
            bus.radio().erases_forever = true;
            let mut radio = if is_patient {
                repair(&bus)
            } else {
                connect(&bus).unwrap()
            };
            radio.say_which(new.radio()).unwrap();
            let error = radio.write(&new, &mut quietly).unwrap_err();
            assert_eq!((error.error, error.is_changed), (Error::NoAnswer, true));
            let waited = bus.radio().clock.as_secs();
            assert!((90..110).contains(&waited), "{early:?}: {waited}");
        }
    }
}

#[test]
fn leaves_out_the_pauses_that_a_radio_does_not_need() {
    let write = |early| {
        let (bus, new) = gx12();
        bus.radio().early = early;
        let mut radio = connect(&bus).unwrap();
        let begin = bus.radio().clock;
        radio.write(&new, &mut quietly).unwrap();
        assert_eq!(stages(&radio), ONCE);
        let times = radio.timings().iter().map(|timing| timing.time);
        assert_eq!(times.sum::<Duration>(), bus.radio().clock - begin);
        assert!(!radio.timings()[3].time.is_zero());
        let timing = radio.timings()[2];
        let length = new.internal().len();
        assert_eq!(timing.bytes, length as u64);
        // One for the address and one for the bytes.
        assert_eq!(timing.wanted, PAUSE * 2 * length.div_ceil(2048) as u32);
        timing
    };
    let slow = write(Early::GivesUp);
    assert!(slow.time > slow.wanted, "{slow}");
    for early in [Early::Waits, Early::IsBusy] {
        let fast = write(early);
        assert!(fast.time < fast.wanted / 5, "{fast}");
    }
}

#[test]
fn a_timing_can_be_read_out() {
    let mut timing = Timing {
        stage: Stage::Writing,
        bytes: 552_080,
        time: Duration::from_millis(8_230),
        wanted: PAUSE * 540,
    };
    let text = "Writing 552 KB: 8.2 s (the radio asked for 34.6 s of pauses)";
    assert_eq!(timing.to_string(), text);
    (timing.stage, timing.bytes, timing.wanted) = (Stage::Restarting, 0, Duration::ZERO);
    assert_eq!(timing.to_string(), "Restarting: 8.2 s");
}

#[test]
fn timings_are_of_the_last_work_only() {
    let (bus, new) = tx15();
    let mut radio = connect(&bus).unwrap();
    assert!(radio.timings().is_empty());
    radio.write(&new, &mut quietly).unwrap();
    let all = [&ONCE[..], &[Stage::Restarting], &ONCE].concat();
    assert_eq!(stages(&radio), all);
    let restart = radio.timings()[4];
    assert!(
        (1.0..3.0).contains(&restart.time.as_secs_f64()),
        "{restart}"
    );
    // For the message, its address, and where to start.
    assert_eq!((restart.bytes, restart.wanted), (0, 3 * PAUSE));

    bus.start_dfu_again();
    let mut radio = connect(&bus).unwrap();
    let error = radio.write(&new, &mut |_| ControlFlow::Break(()));
    assert!(error.is_err());
    assert_eq!(radio.timings().len(), 1);
    let begin = bus.radio().clock;
    let copy = radio.read(&mut quietly).unwrap();
    let expected = [Stage::Reading, Stage::Restarting, Stage::Reading];
    assert_eq!(stages(&radio), expected);
    let bytes: u64 = radio.timings().iter().map(|timing| timing.bytes).sum();
    let read: usize = copy.parts().iter().map(|part| part.bytes().len()).sum();
    // The first bytes of the second memory are read twice.
    assert_eq!(bytes, read as u64 + 16);
    let times = radio.timings().iter().map(|timing| timing.time);
    assert!(times.sum::<Duration>() <= bus.radio().clock - begin);
    assert!(!radio.timings()[2].time.is_zero());
}

#[test]
fn a_radio_that_needs_its_pauses_only_for_writing_gets_them() {
    for (bus, new) in [gx12(), tx15()] {
        let place = match new.external() {
            Some(_) => EXTERNAL,
            None => INTERNAL,
        };
        bus.radio().gives_up_at = Some(place + 0x1000);
        let mut radio = connect(&bus).unwrap();
        radio.write(&new, &mut quietly).unwrap();
        assert!(has(&bus, &new));
        let stages: Vec<_> = radio.timings().iter().map(|timing| timing.stage).collect();
        let again = [
            Stage::Erasing,
            Stage::Writing,
            Stage::Erasing,
            Stage::Writing,
            Stage::Checking,
        ];
        assert!(stages.ends_with(&again), "{stages:?}");
    }
}

/// Also if that is only for what the app leaves in its working memory.
#[test]
fn a_radio_that_needs_its_pauses_for_a_message_gets_them() {
    let (bus, new) = tx15();
    bus.radio().gives_up_at = Some(new.message_place());
    write(&bus, &new).unwrap();
    assert!(has(&bus, &new));
}

#[test]
fn one_refused_request_does_not_stop_a_write() {
    let small = |board| TestFirmware {
        length: 10_001,
        ..TestFirmware::new(board)
    };
    for ((bus, _), new) in [
        (gx12(), small("gx12").bin(SMALL)),
        (tx15(), small("tx15").uf2()),
    ] {
        let new = firmware(new);
        let before = {
            let radio = bus.radio();
            (radio.internal.clone(), radio.external.clone())
        };
        write(&bus, &new).unwrap();
        let requests = bus.radio().requests;
        let mut stayed = 0;
        for request in 0..requests {
            bus.start_dfu_again();
            bus.radio().internal = before.0.clone();
            bus.radio().external = before.1.clone();
            bus.radio().refuse_at = Some(request);
            let Ok(mut radio) = connect(&bus) else {
                continue;
            };
            // Without a name, the person has to say which radio it is.
            radio.say_which(new.radio()).unwrap();
            match radio.write(&new, &mut quietly) {
                Ok(()) => assert!(has(&bus, &new), "{request}"),
                // It was asked to restart, and didn't do it.
                Err(error) => {
                    assert_eq!(error.error, Error::DidNotReturn, "{request}");
                    stayed += 1;
                }
            }
        }
        assert!(stayed <= if new.external().is_some() { 2 } else { 0 });
    }
}

#[test]
fn a_changed_radio_gets_everything_whoever_wants_to_stop() {
    for early in [Early::Waits, Early::Spoils] {
        for (bus, new) in [gx12(), tx15()] {
            bus.radio().early = early;
            let mut radio = connect(&bus).unwrap();
            let result = radio.write(&new, &mut |_| match bus.radio().erased.is_empty() {
                true => ControlFlow::Continue(()),
                false => ControlFlow::Break(()),
            });
            result.unwrap();
            assert!(has(&bus, &new));
        }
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
    early: Early,
    new: &TestFirmware,
    bus: impl Fn(&TestFirmware) -> TestBus,
    new_file: Vec<u8>,
) {
    // The end of this is behind the new one in a block of its own. The version is
    // the same, so that doesn't show in a copy with parts of both.
    let old = TestFirmware {
        length: 20_000,
        version: new.version,
        ..older(new.board)
    };
    let new = firmware(new_file);
    let new_radio = || {
        let bus = bus(&old);
        bus.radio().early = early;
        bus.radio().piece = 4096;
        bus.radio().loses_power_badly = true;
        bus
    };
    let bus = new_radio();
    write(&bus, &new).unwrap();
    let requests = bus.radio().requests;
    let (mut changed, mut unchanged) = (0, 0);
    // The other kind of radio only gets more pauses, so a part of it is enough.
    let step = if early == Early::Waits { 1 } else { 4 };
    for request in (0..requests).step_by(step) {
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
                if new.external().is_none() {
                    let copy = FirmwareFile::from_radio(INTERNAL, radio.internal.clone());
                    let copy = Firmware::check_copy(copy, new.radio());
                    let is_complete = copy.is_ok_and(|copy| is_same || new.is_in(copy.file()));
                    let is_refused = !is_complete;
                    let has_new = radio.internal.starts_with(new.internal());
                    assert!(is_refused != (is_same || has_new), "{request}");
                }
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
    for early in [Early::Waits, Early::GivesUp] {
        pull_out_everywhere(early, &new, bus, new.bin(SMALL));
    }
}

#[test]
fn a_cable_pulled_out_anywhere_with_two_memories_can_be_put_right() {
    let new = TestFirmware {
        length: 10_001,
        ..TestFirmware::new("tx15")
    };
    let bus =
        |old: &TestFirmware| TestBus::new(H7, &old.bootloader(0x1_0000), &old.program(EXTERNAL));
    for early in [Early::Waits, Early::GivesUp] {
        pull_out_everywhere(early, &new, bus, new.uf2());
    }
}
