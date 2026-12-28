// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::test_files::{TestBlock, memory, restart, run, uf2};

fn counting(length: usize) -> Vec<u8> {
    (0..length).map(|n| (n % 251) as u8).collect()
}

fn open(blocks: &[TestBlock]) -> FirmwareFile {
    FirmwareFile::open(uf2(blocks)).unwrap()
}

fn damage(blocks: &[TestBlock]) -> String {
    match FirmwareFile::open(uf2(blocks)) {
        Err(BadFile::Damaged(why)) => why,
        other => panic!("{other:?}"),
    }
}

/// Two parts of memory with a restart between them.
fn two_stages() -> Vec<TestBlock> {
    let mut blocks = run(0x1000, &counting(600));
    blocks.push(restart(0x2000_0000, b"WAIT", 0x1000));
    blocks.extend(run(0x9000, &counting(700)));
    blocks
        .into_iter()
        .map(|block| block.named("test radio", "1.2.3"))
        .collect()
}

#[test]
fn a_bin_is_one_part_without_an_address() {
    let bytes = counting(1000);
    let file = FirmwareFile::open(bytes.clone()).unwrap();
    assert_eq!(file.format(), Format::Bin);
    assert_eq!(file.parts().len(), 1);
    assert_eq!(file.parts()[0].address, None);
    assert_eq!(file.parts()[0].bytes(), bytes);
    assert_eq!(file.to_bytes(), bytes);
    assert_eq!((file.device(), file.version()), (None, None));
    assert_eq!(file.steps().count(), 1);
}

#[test]
fn firmware_from_a_radio_knows_its_address() {
    let file = FirmwareFile::from_radio(0x1000, counting(64));
    assert_eq!(file.parts()[0].address, Some(0x1000));
    assert_eq!(file.to_bytes(), counting(64));
}

#[test]
fn a_uf2_file_has_its_parts_and_restarts_in_order() {
    let file = open(&two_stages());
    assert_eq!(file.format(), Format::Uf2);
    assert_eq!(file.device(), Some("test radio"));
    assert_eq!(file.version(), Some("1.2.3"));
    assert_eq!(file.to_bytes(), uf2(&two_stages()));
    let steps: Vec<_> = file.steps().collect();
    let [
        Step::Write(first),
        Step::Restart(between),
        Step::Write(second),
    ] = steps[..]
    else {
        panic!("{steps:?}");
    };
    assert_eq!(first.address, Some(0x1000));
    assert_eq!(first.bytes(), counting(600));
    assert_eq!(second.address, Some(0x9000));
    assert_eq!(second.bytes(), counting(700));
    assert_eq!(
        between,
        &Restart {
            address: 0x2000_0000,
            bytes: b"WAIT".to_vec(),
            start: 0x1000,
        }
    );
}

#[test]
fn a_restart_separates_parts_that_follow_each_other() {
    let file = open(&[
        memory(0x100, &[1; 8]),
        restart(0x2000_0000, &[9; 4], 0x100),
        restart(0x2000_0000, &[8; 4], 0x100),
        memory(0x108, &[2; 8]),
        restart(0x2000_0000, &[7; 4], 0x100),
    ]);
    let kinds: Vec<_> = (file.steps())
        .map(|step| match step {
            Step::Write(part) => part.bytes()[0],
            Step::Restart(restart) => restart.bytes[0],
        })
        .collect();
    assert_eq!(kinds, [1, 9, 8, 2, 7]);
}

#[test]
fn a_gap_starts_a_new_part() {
    let file = open(&[
        memory(0x100, &[1; 8]),
        memory(0x108, &[2; 4]),
        memory(0x200, &[3; 8]),
    ]);
    let parts: Vec<_> = (file.parts().iter())
        .map(|part| (part.address.unwrap(), part.bytes().len()))
        .collect();
    assert_eq!(parts, [(0x100, 12), (0x200, 8)]);
}

#[test]
fn notes_and_files_in_a_uf2_file_are_not_for_the_memory() {
    let note = |flags| TestBlock {
        flags,
        ..memory(0x108, &[9; 8])
    };
    let file = open(&[
        memory(0x100, &[1; 8]),
        note(1),
        note(0x1000),
        memory(0x108, &[]),
        memory(0x108, &[2; 8]),
    ]);
    assert_eq!(file.parts().len(), 1);
    assert_eq!(
        file.parts()[0].bytes(),
        [[1; 8], [2; 8]].concat().as_slice()
    );
    assert!(damage(&[note(1)]).contains("nothing for the memory"));
}

#[test]
fn replacing_bytes_changes_only_them() {
    let mut file = open(&two_stages());
    // Across the edge between two blocks of the second part.
    file.replace(1, 250..262, &[0xaa; 12]).unwrap();
    let mut second = counting(700);
    second[250..262].fill(0xaa);
    assert_eq!(file.parts()[1].bytes(), second);

    let again = FirmwareFile::open(file.to_bytes().to_vec()).unwrap();
    assert_eq!(again, file);
    let before = uf2(&two_stages());
    let changed = (before.iter().zip(file.to_bytes()))
        .filter(|(old, new)| old != new)
        .count();
    assert_eq!(changed, 12);
}

#[test]
fn replacing_works_in_a_bin_too() {
    let mut file = FirmwareFile::open(counting(100)).unwrap();
    file.replace(0, 98..100, &[1, 2]).unwrap();
    assert_eq!(file.to_bytes()[97..], [97, 1, 2]);
    assert_eq!(file.parts()[0].bytes(), file.to_bytes());
}

#[test]
fn only_as_many_bytes_as_before_can_replace_them() {
    let mut file = open(&two_stages());
    let before = file.clone();
    let mut fails = |part, place, new: &[u8]| file.replace(part, place, new).unwrap_err();
    assert_eq!(fails(0, 596..604, &[0; 8]), CannotReplace::NoSuchPlace);
    assert_eq!(fails(2, 0..1, &[0]), CannotReplace::NoSuchPlace);
    #[allow(clippy::reversed_empty_ranges)]
    let backwards = 5..2;
    assert_eq!(fails(0, backwards, &[]), CannotReplace::NoSuchPlace);
    assert_eq!(fails(0, 0..4, &[0; 5]), CannotReplace::OtherLength);
    assert_eq!(file, before);
}

#[test]
fn a_file_with_a_checksum_stays_as_it_is() {
    let sha2 = memory(0x100, &[1; 8]).with(0xb4_6db0, &[5; 32]);
    let md5 = TestBlock {
        flags: 0x4000,
        ..memory(0x100, &[1; 8])
    };
    for block in [sha2, md5] {
        let mut file = open(&[block]);
        let result = file.replace(0, 0..1, &[2]);
        assert_eq!(result, Err(CannotReplace::HasChecksum));
        assert_eq!(file.replace(0, 0..1, &[1]), Ok(()));
    }
}

#[test]
fn files_that_are_something_else_are_refused() {
    let refused = |bytes: &[u8]| FirmwareFile::open(bytes.to_vec()).unwrap_err();
    assert_eq!(refused(b""), BadFile::Empty);
    assert_eq!(refused(b"PK\x03\x04 and so on"), BadFile::Zip);
    for other in [
        &b"\x7fELF"[..],
        b":10000000",
        b"<!DOCTYPE html>",
        b"DfuSe\x01",
    ] {
        assert_eq!(refused(other), BadFile::OtherKind);
    }
}

#[test]
fn damaged_uf2_files_are_refused() {
    let whole = uf2(&two_stages());
    let refuses = |bytes: Vec<u8>| {
        let result = FirmwareFile::open(bytes);
        assert!(matches!(result, Err(BadFile::Damaged(_))), "{result:?}");
    };
    // Cut short, in a block and between two.
    refuses(whole[..whole.len() - 1].to_vec());
    refuses(whole[..whole.len() - 512].to_vec());
    // A block is missing, and two have changed places.
    refuses([&whole[..512], &whole[1024..]].concat());
    refuses([&whole[512..1024], &whole[..512], &whole[1024..]].concat());
    // The end of a block isn't what it should be.
    let mut bad = whole.clone();
    bad[1023] ^= 1;
    refuses(bad);
}

#[test]
fn contradictions_in_uf2_files_are_refused() {
    let one = || memory(0x100, &[1; 8]);
    let other = |name| memory(0x200, &[1; 8]).named(name, "1");
    assert!(damage(&[one(), other("a"), other("b")]).contains("block 3: it belongs to other"));
    assert!(damage(&[one(), memory(0x104, &[1; 8])]).contains("same place"));
    assert!(damage(&[memory(0x102, &[1; 8])]).contains("multiple of 4"));
    assert!(damage(&[memory(0x100, &[1; 7])]).contains("multiple of 4"));
    assert!(damage(&[memory(0xffff_fffc, &[1; 8])]).contains("past the end"));
    // The memory can be written again after a restart.
    let again = [one(), restart(0x2000_0000, &[9; 4], 0x100), one()];
    assert_eq!(open(&again).parts().len(), 2);
}

#[test]
fn damaged_tags_are_refused() {
    let one = || memory(0x100, &[1; 8]);
    assert!(damage(&[one().with(0x65_0d9d, &[0xff])]).contains("unreadable text"));
    assert!(damage(&[one().with(0xe6_0835, &[0; 4])]).contains("for a restart"));
    let restart = |data: &[u8], start: &[u8]| TestBlock {
        flags: 1,
        ..memory(0x2000_0000, data).with(0xe6_0835, start)
    };
    assert!(damage(&[one(), restart(&[9; 4], &[0; 3])]).contains("restart address"));
    assert!(damage(&[one(), restart(&[], &[0; 4])]).contains("nothing to restart"));

    // Longer than the rest of the block, and shorter than its own length.
    for length in [0xff, 3] {
        let mut bytes = uf2(&[memory(0x100, &[1; 256]).with(0x12_3456, &[0; 4])]);
        bytes[32 + 256] = length;
        let result = format!("{:?}", FirmwareFile::open(bytes));
        assert!(result.contains("damaged tag"), "{result}");
    }
}

/// Whatever a file holds, opening it must not stop the app.
#[test]
fn no_file_causes_a_panic() {
    let whole = uf2(&two_stages());
    let mut state = 1u32;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize
    };
    for _ in 0..20_000 {
        let mut bad = whole.clone();
        for _ in 0..1 + random() % 4 {
            // Mostly in the headers and tags, where it matters.
            let block = 512 * (random() % (bad.len() / 512));
            let place = [random() % 32, 32 + random() % 476, 288 + random() % 48][random() % 3];
            bad[block + place] = [0, 1, 0xff, random() as u8][random() % 4];
        }
        if let Ok(mut file) = FirmwareFile::open(bad) {
            assert!(!file.parts().is_empty());
            let _ = file.steps().count();
            let end = file.parts()[0].bytes().len();
            let _ = file.replace(0, 0..end, &vec![0; end]);
        }
    }
}
