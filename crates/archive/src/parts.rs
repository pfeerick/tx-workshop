// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads single files of a zip that is somewhere else, without getting all of it.

use std::collections::HashSet;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::ops::Range;
use std::sync::Arc;

use zip::ZipArchive;

use crate::archive::{ArchiveFile, Limits, is_left_by_a_system, local_time, unpack};
use crate::error::{BadArchive, Result, bad};
use crate::path::CardPath;

/// The end of a zip, which lists its files. The files themselves are elsewhere,
/// such as on a server. A copy shares the memory.
#[derive(Clone, Debug)]
pub struct ArchiveList {
    end: Piece,
    /// How many bytes the whole zip has.
    length: u64,
    /// In the order of the zip.
    files: Vec<ArchiveFile>,
    /// Where each of the files is in the zip.
    spans: Vec<Range<u64>>,
}

/// Why an [`ArchiveList`] can't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListProblem {
    /// The list starts further ahead. Get the zip from this byte on.
    StartsAt(u64),
    Bad(BadArchive),
}

impl From<BadArchive> for ListProblem {
    fn from(problem: BadArchive) -> ListProblem {
        ListProblem::Bad(problem)
    }
}

/// Each zip has this after its list of files, with a comment behind it.
const LAST_PART: &[u8] = b"PK\x05\x06";
/// Its length without the comment.
const LAST_PART_LENGTH: usize = 22;

impl ArchiveList {
    /// Reads the list of a zip with `length` bytes from its last ones. Leaves out
    /// files that a card can't store, and all but the first if only the capitals of
    /// their paths differ. Refuses the form for more than 4 GB or 65,534 files.
    /// It isn't meant for unpacking everything, so [`Limits::total`] doesn't
    /// count.
    pub fn read(
        end: impl Into<Arc<[u8]>>,
        length: u64,
        limits: &Limits,
    ) -> std::result::Result<ArchiveList, ListProblem> {
        let end = end.into();
        let start = length
            .checked_sub(end.len() as u64)
            .ok_or_else(|| bad("it is too short"))?;
        let (list, count) = last_part(&end).ok_or_else(|| bad("it has no list of files"))?;
        // Before the zip reader makes room for that many.
        if count > limits.files {
            return Err(bad("it has too many files").into());
        }
        if list.start < start {
            return Err(ListProblem::StartsAt(list.start));
        }
        let end = Piece { start, bytes: end };
        let zip = open(length, [end.clone(), Piece::default()])?;
        // Programs disagree on which one counts.
        if zip.has_duplicate_names() {
            return Err(bad("it has two files with the same name").into());
        }
        let mut starts = Vec::new();
        let mut files: Vec<ArchiveFile> = Vec::new();
        let mut taken = HashSet::new();
        for index in 0..zip.len() {
            // This doesn't look at the file itself, which isn't here.
            let entry = zip.by_index_data(index).map_err(bad)?;
            starts.push(entry.header_start());
            let name = entry.name().map_err(bad)?.into_owned();
            if !entry.is_file() || is_left_by_a_system(&name) {
                continue;
            }
            let Some(path) = CardPath::parse(&name) else {
                continue;
            };
            if entry.size() > limits.file {
                return Err(bad(format!("{path} is too large")).into());
            }
            if taken.insert(path.key()) {
                files.push(ArchiveFile {
                    path,
                    name,
                    size: entry.size(),
                    crc: entry.crc32(),
                    changed: entry.last_modified().and_then(local_time),
                    index,
                });
            }
        }
        // Each file goes on until the next one starts.
        let mut ends = starts.clone();
        ends.push(list.start);
        ends.sort_unstable();
        let span = |file: &ArchiveFile| {
            let start = starts[file.index];
            let end = ends[ends.partition_point(|end| *end <= start)..].first()?;
            // Packing makes nothing much larger.
            (end - start <= limits.file + 64 * 1024).then_some(start..*end)
        };
        let spans: Option<Vec<_>> = files.iter().map(span).collect();
        Ok(ArchiveList {
            spans: spans.ok_or_else(|| bad("its list of files is wrong"))?,
            end,
            length,
            files,
        })
    }

    /// How many bytes the whole zip has.
    pub fn length(&self) -> u64 {
        self.length
    }

    /// In the order of the zip.
    pub fn files(&self) -> &[ArchiveFile] {
        &self.files
    }

    /// The bytes of the zip that have one of [`files`](Self::files).
    pub fn span(&self, file: &ArchiveFile) -> Range<u64> {
        let place = self.files.iter().position(|own| own.index == file.index);
        place.map_or(0..0, |place| self.spans[place].clone())
    }

    /// Unpacks a file from the bytes of its [`span`](Self::span), and checks it.
    pub fn contents(&self, file: &ArchiveFile, bytes: impl Into<Arc<[u8]>>) -> Result<Vec<u8>> {
        let piece = Piece {
            start: self.span(file).start,
            bytes: bytes.into(),
        };
        unpack(&mut open(self.length, [self.end.clone(), piece])?, file)
    }
}

fn open(length: u64, pieces: [Piece; 2]) -> Result<ZipArchive<Pieces>> {
    let zip = ZipArchive::new(Pieces {
        pieces,
        length,
        position: 0,
    });
    let zip = zip.map_err(bad)?;
    match zip.offset() {
        0 => Ok(zip),
        _ => Err(bad("something is in front of it")),
    }
}

/// Where the list of files is, and how many it has, by the last part of a zip.
/// `None` also if that says it all in another place, which is for large zips.
fn last_part(end: &[u8]) -> Option<(Range<u64>, usize)> {
    let place = (end.windows(LAST_PART_LENGTH)).rposition(|part| part.starts_with(LAST_PART))?;
    let part = &end[place..];
    let short = |at: usize| Some(u16::from_le_bytes(*part[at..].first_chunk()?));
    let long = |at: usize| Some(u32::from_le_bytes(*part[at..].first_chunk()?));
    let (count, length, start) = (short(10)?, long(12)?, long(16)?);
    let comment = usize::from(short(20)?);
    let is_whole = part.len() == LAST_PART_LENGTH + comment;
    let is_elsewhere = count == u16::MAX || length == u32::MAX || start == u32::MAX;
    let start = u64::from(start);
    (is_whole && !is_elsewhere).then_some((start..start + u64::from(length), usize::from(count)))
}

/// Some bytes of a file, and where they are in it.
#[derive(Clone, Debug, Default)]
struct Piece {
    start: u64,
    bytes: Arc<[u8]>,
}

/// A file of which only two pieces are here. The rest reads as zeros, because the
/// reader also looks around for other forms of a list. No part of a zip starts
/// with zeros, so they can't be taken for a file.
struct Pieces {
    pieces: [Piece; 2],
    length: u64,
    position: u64,
}

impl Read for Pieces {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let left = self.length.saturating_sub(self.position);
        let wanted = to.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let to = &mut to[..wanted];
        to.fill(0);
        for piece in &self.pieces {
            let (start, end) = (piece.start, piece.start + piece.bytes.len() as u64);
            let (from, until) = (
                self.position.max(start),
                end.min(self.position + wanted as u64),
            );
            if from < until {
                let place = (from - self.position) as usize..(until - self.position) as usize;
                to[place].copy_from_slice(
                    &piece.bytes[(from - start) as usize..(until - start) as usize],
                );
            }
        }
        self.position += wanted as u64;
        Ok(wanted)
    }
}

impl Seek for Pieces {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(offset) => self.length.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        };
        self.position = position.ok_or(ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;

    const LIMITS: Limits = Limits {
        files: 10,
        file: 10_000,
        total: 0,
    };

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (place, (name, contents)) in files.iter().enumerate() {
            let method = match place % 2 {
                0 => CompressionMethod::Deflated,
                _ => CompressionMethod::Stored,
            };
            let options = SimpleFileOptions::default().compression_method(method);
            writer.start_file(*name, options).unwrap();
            writer.write_all(contents).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    /// The list, from as few bytes as it needs.
    fn list(zip: &[u8]) -> ArchiveList {
        let read = |start: usize| ArchiveList::read(&zip[start..], zip.len() as u64, &LIMITS);
        let Err(ListProblem::StartsAt(start)) = read(zip.len() - LAST_PART_LENGTH) else {
            panic!("the list can't be there");
        };
        assert_eq!(
            read(start as usize + 1).unwrap_err(),
            ListProblem::StartsAt(start)
        );
        read(start as usize).unwrap()
    }

    #[test]
    fn reads_files_from_their_own_bytes() {
        let long: Vec<u8> = (0..9000_u32).flat_map(|n| [(n * n % 251) as u8]).collect();
        let files: [(&str, &[u8]); 5] = [
            ("THEMES/One/theme.yml", b"summary:\n  name: One\n"),
            ("THEMES/One/logo.png", &long),
            ("THEMES/Two/", b""),
            ("THEMES/Two/empty", b""),
            ("THEMES/Two/logo.png", &long),
        ];
        let zip = zip(&files);
        let list = list(&zip);
        let expected: Vec<_> = files
            .iter()
            .filter(|(name, _)| !name.ends_with('/'))
            .collect();
        assert_eq!(list.files().len(), expected.len());
        let mut before = 0;
        for (file, (name, contents)) in list.files().iter().zip(expected) {
            assert_eq!(file.path.as_str(), *name);
            let span = list.span(file);
            assert!(before <= span.start);
            before = span.end;
            let bytes = &zip[span.start as usize..span.end as usize];
            assert_eq!(list.contents(file, bytes).unwrap(), *contents);
            // Neither other bytes nor too few will do.
            assert!(list.contents(file, &bytes[1..]).is_err());
            let half = list.contents(file, &bytes[..bytes.len() / 2]);
            assert!(half.is_err() || contents.is_empty());
            let mut damaged = bytes.to_vec();
            damaged[0] ^= 1;
            assert!(list.contents(file, damaged).is_err());
        }
    }

    #[test]
    fn leaves_out_what_a_card_cant_have() {
        let zip = zip(&[
            ("../evil", b"one"),
            ("what?", b"two"),
            ("Good", b"three"),
            ("GOOD", b"four"),
            ("__MACOSX/._Good", b"five"),
        ]);
        let list = list(&zip);
        let names: Vec<_> = list.files().iter().map(|file| file.path.as_str()).collect();
        assert_eq!(names, ["Good"]);
    }

    #[test]
    fn refuses_rubbish() {
        let good = zip(&[("a", &[7; 5000]), ("b", b"two")]);
        let read = |bytes: &[u8], length: usize, limits: &Limits| match ArchiveList::read(
            bytes,
            length as u64,
            limits,
        ) {
            Err(ListProblem::Bad(problem)) => problem.to_string(),
            other => panic!("{other:?}"),
        };
        let few = Limits { files: 1, ..LIMITS };
        let small = Limits {
            file: 100,
            ..LIMITS
        };
        assert!(read(&good, good.len(), &few).contains("too many"));
        assert!(read(&good, good.len(), &small).contains("too large"));
        read(b"", 0, &LIMITS);
        read(b"nothing like a zip, but some text", 5000, &LIMITS);
        read(&good, 10, &LIMITS);
        // With something in front of it, the places are all wrong.
        let longer = [b"more".as_slice(), &good].concat();
        read(&longer, longer.len(), &LIMITS);
        // The marks that say to look elsewhere, and a comment that is cut off.
        for (place, mark) in [(10, 2), (12, 4), (16, 4), (20, 1)] {
            let mut marked = good.clone();
            let place = good.len() - LAST_PART_LENGTH + place;
            marked[place..place + mark].fill(0xFF);
            assert!(read(&marked, marked.len(), &LIMITS).contains("no list"));
        }
        let mut same = zip(&[("one", b"1"), ("two", b"2")]);
        for place in 0..same.len() - 3 {
            if same[place..].starts_with(b"two") {
                same[place..place + 3].copy_from_slice(b"one");
            }
        }
        assert!(read(&same, same.len(), &LIMITS).contains("same name"));
        for end in 1..good.len() {
            assert!(ArchiveList::read(&good[..end], end as u64, &LIMITS).is_err());
        }
        for place in 0..good.len() {
            let mut damaged = good.clone();
            damaged[place] ^= 0x55;
            // It doesn't panic, and doesn't take a damaged file for a good one.
            if let Ok(list) = ArchiveList::read(&*damaged, good.len() as u64, &LIMITS) {
                for file in list.files() {
                    let span = list.span(file);
                    let bytes = damaged.get(span.start as usize..span.end as usize);
                    if let Ok(contents) = list.contents(file, bytes.unwrap_or_default()) {
                        assert_eq!(crc32fast::hash(&contents), file.crc);
                    }
                }
            }
        }
    }
}
