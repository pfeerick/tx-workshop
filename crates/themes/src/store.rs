// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::ops::{ControlFlow, Range};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tx_workshop_archive::{ArchiveList, Limits, ListProblem};
use tx_workshop_card::Contents;
use tx_workshop_download::{Error as DownloadError, Part, Progress, fetch_part};

use crate::error::{AtPath, Error, Result};
use crate::gallery::{Folder, Gallery, GalleryTheme, Source, ThemeFile};

/// Where the themes come from. Show this to people before they download any.
pub const PAGE: &str = "https://github.com/EdgeTX/themes";
/// All themes in one file. Only the parts that are needed are downloaded.
const ADDRESS: &str = "https://github.com/EdgeTX/themes/releases/download/latest/edgetx-themes.zip";

/// The collection has about 750 files, and the largest has 1.5 MB. These are far
/// above that, to stop at if a server sends rubbish.
const LIMITS: Limits = Limits {
    files: 50_000,
    file: 20 * 1024 * 1024,
    // Nothing unpacks all of it.
    total: u64::MAX,
};
/// The collection has 74 MB.
const LARGEST: u64 = 1024 * 1024 * 1024;
/// The list of files has about 80 KB. If it isn't in this much of the
/// collection's end, it takes one more request.
const USUAL_LIST: u64 = 160 * 1024;
const LARGEST_LIST: u64 = 16 * 1024 * 1024;
/// Files that aren't in the collection any more stay for this long.
const KEEP_AT_LEAST: Duration = Duration::from_secs(24 * 60 * 60);
/// How many parts are downloaded at the same time.
const AT_ONCE: usize = 6;

/// The last list, and which version of the collection it is of.
const LIST_FILE: &str = "collection";
/// The folder with files of themes, by their contents.
const FILES: &str = "files";

/// Called often during a download, which stops if this returns `Break`. It isn't
/// called while waiting for the server to answer, which can take half a minute or
/// longer, so show at once that the person cancelled.
pub type OnProgress<'a> = &'a mut dyn FnMut(Progress) -> ControlFlow<()>;
type Fetch =
    dyn Fn(&str, Range<u64>, OnProgress) -> std::result::Result<Part, DownloadError> + Send + Sync;

/// The place in which the app keeps what it downloaded of EdgeTX's collection of
/// themes, up to 80 MB. All of it can be used again without a connection, and it
/// can be deleted at any time.
///
/// What takes a `progress` can open a connection, so call it only when the person
/// asked for it, and away from the user interface thread. Several threads can do
/// so at the same time.
pub struct ThemeStore {
    folder: PathBuf,
    fetch: Box<Fetch>,
    /// Where [`ADDRESS`] led to. It works for about an hour.
    direct: Mutex<Option<String>>,
}

/// The first line of [`LIST_FILE`]. The last bytes of the collection follow it.
#[derive(Serialize, Deserialize)]
struct Kept {
    version: Version,
    /// To notice damage.
    end: Contents,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Version {
    tag: Option<String>,
    length: u64,
    changed: Option<String>,
}

impl Version {
    fn published(&self) -> Option<jiff::Timestamp> {
        let changed = jiff::fmt::rfc2822::parse(self.changed.as_deref()?).ok()?;
        Some(changed.timestamp())
    }
}

impl ThemeStore {
    pub fn new(folder: impl Into<PathBuf>) -> ThemeStore {
        ThemeStore::with(folder, fetch_part)
    }

    pub(crate) fn with(
        folder: impl Into<PathBuf>,
        fetch: impl Fn(&str, Range<u64>, OnProgress) -> std::result::Result<Part, DownloadError>
        + Send
        + Sync
        + 'static,
    ) -> ThemeStore {
        ThemeStore {
            folder: folder.into(),
            fetch: Box::new(fetch),
            direct: Mutex::default(),
        }
    }

    /// The themes that there were when this computer last asked, without a
    /// connection. `None` if it never did, or if a part of the answer is damaged
    /// or gone.
    pub fn kept(&self) -> Option<Gallery> {
        let (version, source) = self.kept_source()?;
        Gallery::new(&Arc::new(source), version.published(), |file| {
            self.stored(file).ok_or(())
        })
        .ok()
    }

    /// Asks EdgeTX's page which themes there are, and gets the names and colours
    /// of those that are new. If this fails, [`kept`](Self::kept) may still have
    /// an older answer. The progress starts again with every step.
    pub fn gallery(&self, progress: OnProgress) -> Result<Gallery> {
        *self.direct() = None;
        let part = self.fetch(0..1, progress)?;
        if part.length > LARGEST {
            return Err(Error::BadCollection("it is too large".into()));
        }
        let version = Version {
            tag: part.tag,
            length: part.length,
            changed: part.changed,
        };
        let kept = self.kept_source();
        let kept = kept.filter(|(kept, _)| *kept == version && kept.tag.is_some());
        let (source, end) = match kept {
            Some((_, source)) => (source, None),
            None => {
                let (list, end) = self.list(&version, progress)?;
                let tag = version.tag.clone();
                (Source { list, tag }, Some(end))
            }
        };
        let folders = Folder::all(&source.list);
        let files: Vec<_> = folders.iter().filter_map(Folder::theme_file).collect();
        if files.is_empty() {
            return Err(Error::BadCollection("it has no themes".into()));
        }
        self.get_all(&source, &files, progress)?;
        let source = Arc::new(source);
        let gallery = Gallery::new(&source, version.published(), |file| self.contents(file))?;
        if let Some(bytes) = end {
            let end = Contents::of_bytes(&bytes);
            let mut kept = serde_json::to_vec(&Kept { version, end }).expect("a plain structure");
            kept.push(b'\n');
            kept.extend(bytes);
            // Another window may be reading the old one. The answer is good without
            // it, and the next one can be kept.
            if self.write(LIST_FILE, &kept).is_ok() {
                self.remove_old_files(&source.list);
            }
        }
        Ok(gallery)
    }

    /// Gets one file of a theme, unless it is here already.
    pub fn get(
        &self,
        theme: &GalleryTheme,
        file: &ThemeFile,
        progress: OnProgress,
    ) -> Result<Vec<u8>> {
        if let Some(bytes) = self.stored(file) {
            return Ok(bytes);
        }
        self.get_all(&theme.source, &[file], progress)?;
        self.contents(file)
    }

    /// Gets all files of a theme that aren't here yet, so that a
    /// [`Plan`](crate::Plan) can put them on a card. They stay here for a day at
    /// least, and for as long as they are in the collection.
    pub fn download(&self, theme: &GalleryTheme, progress: OnProgress) -> Result<()> {
        self.get_all(
            &theme.source,
            &theme.files.iter().collect::<Vec<_>>(),
            progress,
        )
    }

    /// Whether all of a theme is here.
    pub fn has(&self, theme: &GalleryTheme) -> bool {
        theme.files.iter().all(|file| self.stored(file).is_some())
    }

    pub(crate) fn contents(&self, file: &ThemeFile) -> Result<Vec<u8>> {
        let missing = || Error::NotDownloaded(file.file.path.to_string());
        self.stored(file).ok_or_else(missing)
    }

    /// Reads a file that was downloaded before, unless it is damaged now.
    fn stored(&self, file: &ThemeFile) -> Option<Vec<u8>> {
        let bytes = fs::read(self.folder.join(place(file.contents()))).ok()?;
        (Contents::of_bytes(&bytes) == file.contents()).then_some(bytes)
    }

    fn kept_source(&self) -> Option<(Version, Source)> {
        let kept = fs::read(self.folder.join(LIST_FILE)).ok()?;
        let line = kept.iter().position(|byte| *byte == b'\n')?;
        let (line, bytes) = (&kept[..line], &kept[line + 1..]);
        let Kept { version, end } = serde_json::from_slice(line).ok()?;
        if Contents::of_bytes(bytes) != end {
            return None;
        }
        let list = ArchiveList::read(bytes, version.length, &LIMITS).ok()?;
        let tag = version.tag.clone();
        Some((version, Source { list, tag }))
    }

    /// Gets the collection's list of files. Also returns the bytes that have it.
    fn list(&self, version: &Version, progress: OnProgress) -> Result<(ArchiveList, Vec<u8>)> {
        let length = version.length;
        let mut start = length.saturating_sub(USUAL_LIST);
        loop {
            let end = self.fetch_same(&version.tag, length, start..length, progress)?;
            match ArchiveList::read(&*end, length, &LIMITS) {
                Ok(list) => return Ok((list, end)),
                Err(ListProblem::Bad(problem)) => return Err(problem.into()),
                Err(ListProblem::StartsAt(earlier)) if length - earlier > LARGEST_LIST => {
                    return Err(Error::BadCollection("its list of files is too long".into()));
                }
                // It is always further ahead, so this ends.
                Err(ListProblem::StartsAt(earlier)) => start = earlier,
            }
        }
    }

    /// Gets those of the files that aren't here yet.
    fn get_all(&self, source: &Source, files: &[&ThemeFile], progress: OnProgress) -> Result<()> {
        let missing = (files.iter().copied()).filter(|file| self.stored(file).is_none());
        // Files that are side by side come in one go.
        let mut groups: Vec<(Range<u64>, Vec<&ThemeFile>)> = Vec::new();
        for file in missing {
            let span = source.list.span(&file.file);
            match groups.last_mut() {
                Some((before, files)) if before.end == span.start => {
                    before.end = span.end;
                    files.push(file);
                }
                _ => groups.push((span, vec![file])),
            }
        }
        let expected = groups.iter().map(|(span, _)| span.end - span.start).sum();
        let (next, received) = (AtomicUsize::new(0), AtomicU64::new(0));
        let stop = AtomicBool::new(false);
        let work = |report: mpsc::Sender<Result<()>>| {
            while let Some((span, files)) = groups.get(next.fetch_add(1, Relaxed)) {
                let mut before = 0;
                let mut progress = |now: Progress| {
                    received.fetch_add(now.received.saturating_sub(before), Relaxed);
                    before = now.received;
                    let _ = report.send(Ok(()));
                    match stop.load(Relaxed) {
                        true => ControlFlow::Break(()),
                        false => ControlFlow::Continue(()),
                    }
                };
                let result = self.get_group(source, span, files, &mut progress);
                let is_over = result.is_err();
                let _ = report.send(result);
                if is_over {
                    return;
                }
            }
        };
        thread::scope(|scope| {
            let (report, reports) = mpsc::channel();
            for _ in 0..groups.len().min(AT_ONCE) {
                let report = report.clone();
                scope.spawn(|| work(report));
            }
            drop(report);
            // The first problem counts. The others are only told to stop.
            let mut result = Ok(());
            for report in reports {
                let so_far = Progress {
                    received: received.load(Relaxed),
                    expected: Some(expected),
                };
                if result.is_ok() {
                    result = report;
                }
                if result.is_ok() && progress(so_far).is_break() {
                    result = Err(Error::Cancelled);
                }
                stop.store(result.is_err(), Relaxed);
            }
            result
        })
    }

    /// Gets files that are side by side.
    fn get_group(
        &self,
        source: &Source,
        span: &Range<u64>,
        files: &[&ThemeFile],
        progress: OnProgress,
    ) -> Result<()> {
        let length = source.list.length();
        let bytes = self.fetch_same(&source.tag, length, span.clone(), progress)?;
        for file in files {
            let own = source.list.span(&file.file);
            let own = (own.start - span.start) as usize..(own.end - span.start) as usize;
            let contents = source.list.contents(&file.file, &bytes[own])?;
            let written = self.write(&place(file.contents()), &contents);
            // Another thread or window may have just written the same file.
            if written.is_err() && self.stored(file).is_none() {
                return written;
            }
        }
        Ok(())
    }

    /// Gets a part of this version of the collection.
    fn fetch_same(
        &self,
        tag: &Option<String>,
        length: u64,
        range: Range<u64>,
        progress: OnProgress,
    ) -> Result<Vec<u8>> {
        let part = self.fetch(range.clone(), progress)?;
        if (&part.tag, part.length) != (tag, length) {
            return Err(Error::OutOfDate);
        }
        match part.bytes.len() as u64 == range.end - range.start {
            true => Ok(part.bytes),
            false => Err(Error::BadCollection("it is too short".into())),
        }
    }

    /// Gets a part of the collection, whichever version that is.
    fn fetch(&self, range: Range<u64>, progress: OnProgress) -> Result<Part> {
        let direct = self.direct().clone();
        if let Some(address) = direct {
            match (self.fetch)(&address, range.clone(), progress) {
                // It stopped working.
                Err(DownloadError::Http(_) | DownloadError::NotThere(_)) => {}
                result => return Ok(result?),
            }
        }
        let part = (self.fetch)(ADDRESS, range, progress)?;
        *self.direct() = Some(part.address.clone());
        Ok(part)
    }

    fn direct(&self) -> impl std::ops::DerefMut<Target = Option<String>> + '_ {
        self.direct.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Removes files that aren't in the collection any more, except new ones.
    /// Another window may still show the older collection.
    fn remove_old_files(&self, list: &ArchiveList) {
        let current: HashSet<PathBuf> = (list.files().iter())
            .map(|file| {
                let (size, crc) = (file.size, file.crc);
                self.folder.join(place(Contents { size, crc }))
            })
            .collect();
        let files = fs::read_dir(self.folder.join(FILES)).into_iter().flatten();
        let is_old = |file: &fs::DirEntry| {
            let written = file.metadata().and_then(|file| file.modified());
            // A time ahead of the clock says nothing.
            written.is_ok_and(|time| time.elapsed().map_or(true, |age| age > KEEP_AT_LEAST))
        };
        for file in files.flatten() {
            if !current.contains(&file.path()) && is_old(&file) {
                // It only takes up space.
                let _ = fs::remove_file(file.path());
            }
        }
    }

    /// Writes a file so that no other window sees a half of it. What is read is
    /// checked, so it needn't be safe from a power cut.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let path = self.folder.join(name);
        let folder = path.parent().unwrap_or(Path::new(""));
        fs::create_dir_all(folder).at(folder)?;
        let write = || {
            let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
            file.write_all(bytes)?;
            file.persist(&path)?;
            Ok(())
        };
        write().at(&path)
    }
}

/// The place of a file in the store's folder.
fn place(contents: Contents) -> String {
    format!("{FILES}/{:08x}-{}", contents.crc, contents.size)
}
