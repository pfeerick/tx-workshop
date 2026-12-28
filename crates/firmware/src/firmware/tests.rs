// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::test_files::{TestFirmware, memory, uf2};

const SMALL: usize = 32 * 1024;

fn check(bytes: Vec<u8>) -> Result<Firmware, Unsuitable> {
    Firmware::check(FirmwareFile::open(bytes).unwrap())
}

fn replace(bytes: &mut [u8], what: &str, by: &str) -> usize {
    assert_eq!(what.len(), by.len());
    let places: Vec<_> = find_all(bytes, what.as_bytes()).collect();
    for place in &places {
        bytes[*place..place + by.len()].copy_from_slice(by.as_bytes());
    }
    places.len()
}

#[test]
fn a_bin_says_which_radio_it_is_for() {
    let firmware = check(TestFirmware::new("gx12").bin(SMALL)).unwrap();
    assert_eq!(firmware.radio().board, "gx12");
    assert_eq!(firmware.version(), "v2.12.6-rc1 (0123abcd)");
    let firmware = check(TestFirmware::new("tx16s").bin(128 * 1024)).unwrap();
    assert_eq!(firmware.radio().board, "tx16s");
    assert!(check(TestFirmware::new("x9d+2019").bin(SMALL)).is_ok());
    // Some releases have a name.
    let mut named = TestFirmware::new("t15").bin(128 * 1024);
    assert_eq!(replace(&mut named, "v2.12.6-rc1", "v2.12.6\"Ab\""), 1);
    assert_eq!(check(named).unwrap().version(), "v2.12.6 (0123abcd)");
}

#[test]
fn a_uf2_says_which_radio_it_is_for() {
    let firmware = check(TestFirmware::new("tx15").uf2()).unwrap();
    assert_eq!(firmware.radio().board, "tx15");
    assert_eq!(firmware.version(), "v2.12.6-rc1 (0123abcd)");
    assert_eq!(firmware.internal().len(), 0x1_0000);
    assert_eq!(firmware.external().unwrap().len(), 150_016);
    assert_eq!(firmware.message_place(), 0x2001_fffc);
}

#[test]
fn every_name_has_to_be_the_same() {
    let good = TestFirmware::new("gx12").bin(SMALL);
    // The two full names, and the one at the end.
    let names: Vec<_> = find_all(&good, b"edgetx-gx12").collect();
    assert_eq!(names.len(), 3);
    for place in names {
        let mut bytes = good.clone();
        bytes[place + 7..place + 11].copy_from_slice(b"zorr");
        assert!(check(bytes).is_err());
        let mut bytes = good.clone();
        bytes[place..place + 7].copy_from_slice(b"another");
        assert!(check(bytes).is_err());
    }
    let mixed = [
        TestFirmware::new("gx12").bootloader(SMALL),
        TestFirmware::new("v14").program(0x0800_8000),
    ];
    assert_eq!(
        check(mixed.concat()),
        Err(Unsuitable::Mixed("gx12".into(), "v14".into()))
    );
}

#[test]
fn every_note_in_a_uf2_has_to_be_the_same_as_the_names() {
    let mut bytes = TestFirmware::new("tx15").uf2();
    assert!(replace(&mut bytes, "edgetx-tx15", "edgetx-gx15") > 0);
    assert_eq!(
        check(bytes),
        Err(Unsuitable::Mixed("tx15".into(), "gx15".into()))
    );
}

#[test]
fn the_kind_of_file_has_to_fit() {
    // The old v12 had another processor.
    let old = check(TestFirmware::new("v12").bin(SMALL));
    assert!(matches!(
        old,
        Err(Unsuitable::OtherKind { board: "v12", .. })
    ));
    assert!(
        old.unwrap_err()
            .to_string()
            .contains("comes as a .uf2 file, not as a .bin")
    );
    let other = check(TestFirmware::new("gx12").uf2());
    assert!(matches!(
        other,
        Err(Unsuitable::OtherKind { board: "gx12", .. })
    ));
}

#[test]
fn files_that_are_no_complete_firmware_are_refused() {
    let good = TestFirmware::new("gx12").bin(SMALL);
    assert_eq!(check(vec![0xff; 4096]), Err(Unsuitable::NoName));
    // Without the bootloader, or with something else in its place.
    assert_eq!(check(good[SMALL..].to_vec()), Err(Unsuitable::NoBootloader));
    let mut other = good.clone();
    replace(&mut other, "BOOT", "ROOT");
    assert_eq!(check(other), Err(Unsuitable::NoBootloader));
    // Cut off anywhere.
    for end in [
        600,
        SMALL - 1,
        SMALL,
        SMALL + 100,
        good.len() - 200,
        good.len() - 190,
    ] {
        assert!(check(good[..end].to_vec()).is_err(), "{end}");
    }
    let unknown = check(TestFirmware::new("gx13").bin(SMALL));
    assert_eq!(unknown, Err(Unsuitable::UnknownRadio("gx13".into())));
    let large = TestFirmware {
        length: 512 * 1024 - SMALL + 1,
        ..TestFirmware::new("pocket")
    };
    assert_eq!(check(large.bin(SMALL)), Err(Unsuitable::TooLarge));
}

#[test]
fn uf2_files_with_other_parts_are_refused() {
    let good = TestFirmware::new("tx15");
    let refused = |change: fn(&mut Vec<_>)| {
        let mut blocks = good.uf2_blocks();
        change(&mut blocks);
        let file = FirmwareFile::open(uf2(&blocks));
        assert!(file.is_err() || Firmware::check(file.unwrap()).is_err());
    };
    // No bootloader, no restart, no firmware, and its last block.
    refused(|blocks| drop(blocks.drain(..256)));
    refused(|blocks| drop(blocks.remove(256)));
    refused(|blocks| blocks.truncate(257));
    refused(|blocks| drop(blocks.pop()));
    refused(|blocks| drop(blocks.remove(300)));
    // One more, elsewhere.
    refused(|blocks| blocks.push(memory(0x5200_2000, &[0; 256])));
    refused(|blocks| blocks[256].address = 0x5200_2000);
    refused(|blocks| blocks[256].data = b"XXXX".to_vec());
    // Blocks that this library would leave out, but not the radio's UF2 drive.
    refused(|blocks| {
        let mut other = blocks[5].clone();
        other.flags = 1;
        blocks.push(other);
    });
    refused(|blocks| {
        let mut other = blocks[5].clone();
        other.flags = 0x1000;
        blocks.push(other);
    });
    refused(|blocks| {
        let mut other = blocks[5].clone();
        other.data.clear();
        blocks.push(other);
    });
    // Without the note of what it is for, in one block or in all.
    refused(|blocks| blocks[300].tags.clear());
    refused(|blocks| {
        for block in blocks {
            block.tags.retain(|(tag, _)| *tag != 0x65_0d9d);
        }
    });
}

#[test]
fn what_was_read_from_an_h7_radio_becomes_the_same_file() {
    let test = TestFirmware::new("tx15");
    let release = check(test.uf2()).unwrap();
    let radio = release.radio();
    let copy = Firmware::uf2(radio, release.internal(), release.external().unwrap()).unwrap();
    assert!(copy.file().to_bytes() == release.file().to_bytes());
    assert!(copy.is_in(release.file()));
}

#[test]
fn copies_can_have_older_firmware_after_the_end() {
    let mut whole = TestFirmware::new("gx12").bin(SMALL);
    let end = whole.len();
    whole.resize(1024 * 1024, 0xff);
    let older = TestFirmware::new("boxer").program(0x0800_8000);
    whole[end + 1000..][..200].copy_from_slice(&older[older.len() - 200..]);
    let radio = Radio::for_board("gx12").unwrap();
    assert_eq!(check(whole.clone()).unwrap().radio(), radio);
    // But only copies, which have the size of the memory.
    whole.pop();
    assert!(matches!(check(whole), Err(Unsuitable::Mixed(..))));
}

#[test]
fn copies_of_other_firmware_can_go_back_to_the_same_radio() {
    let radio = Radio::for_board("gx12").unwrap();
    let copy =
        |bytes: Vec<u8>| Firmware::check_copy(FirmwareFile::from_radio(INTERNAL, bytes), radio);
    let mut other = vec![0x55; 1024 * 1024];
    other[..8].copy_from_slice(&[0, 0, 2, 0x20, 0x01, 0x02, 0, 0x08]);
    assert_eq!(check(other.clone()), Err(Unsuitable::NoName));
    let firmware = copy(other.clone()).unwrap();
    assert_eq!((firmware.radio(), firmware.version()), (radio, ""));
    // Part of it, or nothing that could run.
    assert!(copy(other[..1000].to_vec()).is_err());
    assert!(copy(vec![0xff; 1024 * 1024]).is_err());

    assert!(copy(whole(TestFirmware::new("gx12").bin(SMALL))).is_ok());
    let boxer = TestFirmware::new("boxer");
    let mixed = Err(Unsuitable::Mixed("gx12".into(), "boxer".into()));
    assert_eq!(copy(whole(boxer.bin(SMALL))), mixed);
    // Only the second half has a name.
    let mut half = whole(boxer.bin(SMALL));
    replace(&mut half[..SMALL], "edgetx-boxer", "anotherboxer");
    assert_eq!(copy(half), mixed);
}

fn whole(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.resize(1024 * 1024, 0xff);
    bytes
}

#[test]
fn copies_without_a_complete_firmware_are_refused() {
    let radio = Radio::for_board("gx12").unwrap();
    let copy =
        |bytes: Vec<u8>| Firmware::check_copy(FirmwareFile::from_radio(INTERNAL, bytes), radio);
    let new = TestFirmware::new("gx12").bin(SMALL);
    // The copy itself is cut off.
    let short = whole(new.clone())[..1024 * 1024 - 256].to_vec();
    assert!(matches!(copy(short), Err(Unsuitable::Damaged(_))));
    assert!(matches!(copy(new.clone()), Err(Unsuitable::Damaged(_))));
    // Only the bootloader, and then a part of the firmware.
    let part = |length: usize| copy(whole(new[..length].to_vec()));
    assert_eq!(part(SMALL), Err(Unsuitable::Incomplete));
    assert!(part(SMALL + 2048).is_err());
    // The rest of an older one is behind it.
    let older = TestFirmware {
        version: "2.11.5",
        ..TestFirmware::new("gx12")
    };
    let mut both = whole(older.bin(SMALL));
    both[..SMALL + 4096].copy_from_slice(&new[..SMALL + 4096]);
    assert_eq!(copy(both.clone()), Err(Unsuitable::Incomplete));
    // The same when it is opened as a file.
    assert_eq!(check(both.clone()), Err(Unsuitable::Incomplete));
    // And behind another bootloader.
    let other = |mut bytes: Vec<u8>| {
        replace(&mut bytes[..SMALL], "edgetx-gx12", "another-one");
        copy(bytes)
    };
    assert_eq!(other(both), Err(Unsuitable::Incomplete));
    let part = whole(new[..SMALL + 100_000].to_vec());
    assert!(matches!(other(part), Err(Unsuitable::Damaged(_))));
    let good = other(whole(new)).unwrap();
    assert_eq!(good.version(), "v2.12.6-rc1 (0123abcd)");
}

#[test]
fn a_uf2_with_parts_of_two_versions_is_refused() {
    let older = TestFirmware {
        version: "2.11.5",
        ..TestFirmware::new("tx15")
    };
    let mut blocks = TestFirmware::new("tx15").uf2_blocks();
    blocks[..400].clone_from_slice(&older.uf2_blocks()[..400]);
    for block in &mut blocks {
        block.tags.retain(|(tag, _)| *tag != 0x9f_c7bc);
    }
    assert_eq!(check(uf2(&blocks)), Err(Unsuitable::Incomplete));
}

#[test]
fn a_file_without_its_start_up_picture_is_incomplete() {
    let mut bytes = TestFirmware::new("gx12").bin(SMALL);
    assert!(check(bytes.clone()).is_ok());
    replace(&mut bytes, "SPE\0", "\0\0\0\0");
    assert!(matches!(check(bytes), Err(Unsuitable::Damaged(_))));
    let mut colour = TestFirmware::new("tx16s").bin(128 * 1024);
    replace(&mut colour, "SPE\0", "\0\0\0\0");
    assert!(check(colour).is_ok());
}

#[test]
fn a_radio_has_firmware_whatever_is_behind_it() {
    let new = check(TestFirmware::new("gx12").bin(SMALL)).unwrap();
    let mut memory = whole(new.file().to_bytes().to_vec());
    memory[900_000] = 0;
    let read = |bytes: &[u8]| FirmwareFile::from_radio(INTERNAL, bytes.to_vec());
    assert!(new.is_in(&read(&memory)));
    assert!(new.is_in(new.file()));
    assert!(!new.is_in(&read(&memory[..100_000])));
    memory[100_000] ^= 1;
    assert!(!new.is_in(&read(&memory)));
}
