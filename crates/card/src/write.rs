// SPDX-License-Identifier: GPL-3.0-or-later

//! Changes a card so that it can stop at any moment, even if someone pulls the
//! card out. First all new files go into a folder of their own on the card. Then
//! a list of what is to happen is written there. Only then do files change
//! places, which is quick, and can be finished or undone later with that list.

use std::collections::HashSet;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};
use tx_workshop_archive::CardPath;

use crate::error::{AtPath, Error, Result};
use crate::lookup::{Contents, Lookup};

/// The folder on the card for files that are on their way in or out.
const WORK: &str = ".tx-workshop";
const JOURNAL: &str = "journal.json";

/// How far something is: files when comparing, bytes when writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Steps {
    pub done: u64,
    pub total: u64,
}

/// Called often. The work stops if this returns `Break`, and leaves the card as
/// it was. After the last step, there can still be some work to do.
pub type OnStep<'a> = &'a mut dyn FnMut(Steps) -> ControlFlow<()>;

/// What happens to one file on a card.
#[derive(Clone, Debug)]
pub struct Change<T> {
    /// In the card's own spelling, from [`Lookup::find`].
    pub path: CardPath,
    /// `None` if the file goes away.
    pub new: Option<NewFile<T>>,
    /// What the card has there now, or `None` for nothing. If neither this nor
    /// `new` is there, whatever the card has goes away.
    pub old: Option<Contents>,
    /// Whether the old file is first copied to the computer.
    pub keeps_copy: bool,
}

#[derive(Clone, Debug)]
pub struct NewFile<T> {
    pub contents: Contents,
    /// Its date. The time when it is written if this is `None`.
    pub changed: Option<SystemTime>,
    /// Where to read it.
    pub source: T,
}

/// What [`write()`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The folder on the computer with the copies of old files, if there are any.
    pub backup: Option<PathBuf>,
}

/// How [`recover`] put a card right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recovered {
    /// Nothing was left to put right. The card has either all of its old files or
    /// all of the new ones. Comparing them again tells which.
    NothingToDo,
    /// The change is now complete.
    Finished,
    /// The card has its old files again, because some new ones were damaged, or
    /// someone changed files of the card meanwhile. Those changes are still
    /// there.
    Undone {
        /// The folder on the computer with new files that weren't as expected.
        backup: Option<PathBuf>,
    },
}

/// Whether a change to this card was interrupted, or is going on now. Ask this
/// when a card is opened, and offer to [`recover`]. It is `false` for a card that
/// isn't there.
pub fn needs_recovery(card: &Path) -> bool {
    card.join(WORK).symlink_metadata().is_ok()
}

/// Finishes a change that was interrupted, or undoes it if that isn't possible.
/// Reads all new files, so call it away from the user interface thread. `backups`
/// is the same folder on the computer as for [`write()`].
pub fn recover(card: &Path, backups: &Path) -> Result<Recovered> {
    let work = Work::open(card)?;
    let recovered = match work.journal()? {
        None => Recovered::NothingToDo,
        Some(journal) if work.can_finish(&journal) => {
            work.switch(&journal)?;
            work.finish(&journal)?;
            Recovered::Finished
        }
        Some(journal) => {
            let mut backup = Backup::new(backups);
            work.undo(&journal, &mut backup)?;
            Recovered::Undone {
                backup: backup.used,
            }
        }
    };
    let removed = work.remove();
    if recovered == Recovered::NothingToDo {
        // Otherwise the person would be asked again and again.
        removed.at(card.join(WORK))?;
    }
    Ok(recovered)
}

/// Changes files on a card, all of them or none, away from the user interface
/// thread. `contents` gives those of a new file. `backups` is a folder on the
/// computer for copies of old files.
///
/// `progress` can cancel it until all new files are on the card. They still have
/// to change places then, which takes a moment. After any error but one, the card
/// is as it was. [`Error::Interrupted`] means that it isn't, for example because
/// someone pulled it out: [`recover`] it when it is back.
pub fn write<T, E: From<Error>>(
    card: &Path,
    changes: &[Change<T>],
    contents: impl FnMut(&T) -> std::result::Result<Vec<u8>, E>,
    backups: &Path,
    progress: OnStep,
) -> std::result::Result<Written, E> {
    let work = Work::open(card)?;
    if work.has_journal() {
        return Err(Error::Interrupted.into());
    }
    let result = work.write(changes, contents, backups, progress);
    if !work.has_journal() {
        // The next change removes what is left if this fails.
        let _ = work.remove();
    }
    result
}

/// How much free space the card needs for some changes, and how much it has, in
/// bytes. The old files stay until all new ones are there.
pub fn space<T>(card: &Path, changes: &[Change<T>]) -> Result<(u64, u64)> {
    // A file takes up whole clusters, up to 64 KB each. Small files on a large
    // card need far more space than their sizes say.
    let cluster = fs4::allocation_granularity(card).at(card)?.max(512);
    let new = || {
        changes
            .iter()
            .filter_map(|change| Some((change, change.new.as_ref()?)))
    };
    let folders: HashSet<_> = new()
        .filter_map(|(change, _)| change.path.folder())
        .collect();
    let clusters = new().map(|(_, new)| new.contents.size.div_ceil(cluster));
    let needed = (clusters.sum::<u64>() + folders.len() as u64 + 8) * cluster;
    let free = fs4::available_space(card).at(card)?;
    Ok((needed, free))
}

/// The list of what is to happen.
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    /// In this order. The number of each is the name of its files in the work
    /// folder.
    changes: Vec<Entry>,
    /// The folders that the change adds, with outer ones first.
    folders: Vec<CardPath>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    path: CardPath,
    /// `None` if the file only goes away.
    new: Option<Contents>,
    /// What the card had there. `None` if there was nothing, or if it doesn't
    /// matter.
    old: Option<Contents>,
}

/// The work folder on a card.
struct Work {
    card: PathBuf,
    folder: PathBuf,
    /// New files that aren't at their place yet.
    new: PathBuf,
    /// Old files that aren't at their place any more.
    old: PathBuf,
    /// Keeps other windows and copies of the app away until it is dropped.
    lock: fs::File,
}

/// Where one change is, was and goes.
struct Places {
    target: PathBuf,
    new: PathBuf,
    old: PathBuf,
}

impl Places {
    /// Whether the old file is out of the way. If the card was pulled out during
    /// a move, the file can be in both places. Then it has to move again.
    fn has_moved(&self) -> bool {
        exists(&self.old)
            && !(Contents::of(&self.old).ok())
                .is_some_and(|old| Contents::of(&self.target).is_ok_and(|found| found == old))
    }
}

impl Work {
    fn open(card: &Path) -> Result<Work> {
        let folder = card.join(WORK);
        let [new, old] = ["new", "old"].map(|name| folder.join(name));
        for path in [&folder, &new, &old] {
            match path.symlink_metadata() {
                Ok(found) if found.is_dir() => {}
                Ok(_) => return Err(Error::InTheWay(WORK.into())),
                Err(_) => create_folder(path).at(path)?,
            }
        }
        let path = folder.join("lock");
        let mut options = fs::File::options();
        // If it is a link, the file that it leads to stays as it is.
        options.write(true).create(true).truncate(false);
        let lock = options.open(&path).at(&path)?;
        // Not every file system can lock. Then this protection is missing.
        if let Err(fs::TryLockError::WouldBlock) = lock.try_lock() {
            return Err(Error::Busy);
        }
        Ok(Work {
            card: card.to_owned(),
            folder,
            new,
            old,
            lock,
        })
    }

    fn write<T, E: From<Error>>(
        &self,
        changes: &[Change<T>],
        contents: impl FnMut(&T) -> std::result::Result<Vec<u8>, E>,
        backups: &Path,
        progress: OnStep,
    ) -> std::result::Result<Written, E> {
        self.clear()?;
        let (needed, free) = space(&self.card, changes)?;
        if needed > free {
            return Err(Error::NoSpace { needed, free }.into());
        }
        let journal = self.stage(changes, contents, progress)?;
        // Unpacking can take minutes, so only now is the time to look whether
        // the card is still as expected.
        for change in &journal.changes {
            self.expect(change)?;
        }
        let mut backup = Backup::new(backups);
        for change in changes.iter().filter(|change| change.keeps_copy) {
            backup.copy(&self.card, &change.path)?;
        }
        let result = (self.start(&journal))
            .and_then(|()| self.switch(&journal))
            .and_then(|()| self.check(changes, &journal));
        if let Err(error) = result {
            let undone = self.undo(&journal, &mut backup);
            return Err(undone.map_or(Error::Interrupted, |()| error).into());
        }
        // All files are in place, but the list is still there.
        (self.finish(&journal)).map_err(|_| Error::Interrupted)?;
        Ok(Written {
            backup: backup.used,
        })
    }

    /// Puts all new files into the work folder.
    fn stage<T, E: From<Error>>(
        &self,
        changes: &[Change<T>],
        mut contents: impl FnMut(&T) -> std::result::Result<Vec<u8>, E>,
        progress: OnStep,
    ) -> std::result::Result<Journal, E> {
        let new = changes.iter().filter_map(|change| change.new.as_ref());
        let total = new.map(|new| new.contents.size).sum();
        let mut done = 0;
        let mut entries: Vec<Entry> = Vec::new();
        for Change { path, new, old, .. } in changes {
            if let Some(new) = new {
                if progress(Steps { done, total }).is_break() {
                    return Err(Error::Cancelled.into());
                }
                let bytes = contents(&new.source)?;
                let place = self.new.join(entries.len().to_string());
                let written = write_file(&place, &bytes).at(place)?;
                if let Some(changed) = new.changed {
                    // Not every file system lets us. With today's date, a radio
                    // compiles a script again, which is fine too.
                    let _ = written.set_modified(changed);
                }
                done += new.contents.size;
            }
            entries.push(Entry {
                path: path.clone(),
                new: new.as_ref().map(|new| new.contents),
                old: *old,
            });
        }
        if progress(Steps { done, total }).is_break() {
            return Err(Error::Cancelled.into());
        }
        let mut folders = Vec::new();
        for entry in &entries {
            let path = entry.path.as_str();
            for (end, _) in path.match_indices('/') {
                let folder = &path[..end];
                let is_new = !folders
                    .iter()
                    .any(|known: &CardPath| known.as_str() == folder);
                if is_new && !self.card.join(folder).exists() {
                    folders.extend(CardPath::parse(folder));
                }
            }
        }
        Ok(Journal {
            changes: entries,
            folders,
        })
    }

    fn has_journal(&self) -> bool {
        exists(&self.folder.join(JOURNAL))
    }

    /// Reads the list, or returns `None` if nothing on the card depends on it.
    fn journal(&self) -> Result<Option<Journal>> {
        let path = self.folder.join(JOURNAL);
        let bytes = match fs::read(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            bytes => bytes.at(&path)?,
        };
        let journal: Journal = match serde_json::from_slice(&bytes) {
            // Files change places only once the list is whole. So if it is only
            // half there, none have.
            Err(error) if !error.is_data() && is_empty(&self.old) => return Ok(None),
            journal => journal
                .map_err(|error| Error::BadList(path.display().to_string(), error.to_string()))?,
        };
        // Someone could have made this list, so its paths mustn't lead out of
        // the card through a link.
        let mut lookup = Lookup::new(&self.card);
        let folders = journal.folders.iter().map(|folder| format!("{folder}/x"));
        let paths = journal.changes.iter().map(|change| change.path.to_string());
        for path in paths
            .chain(folders)
            .filter_map(|path| CardPath::parse(&path))
        {
            lookup.find(&path)?;
        }
        Ok(Some(journal))
    }

    /// Fails if a file isn't as it was when the list of changes was made.
    fn expect(&self, change: &Entry) -> Result<()> {
        let target = self.card.join(change.path.as_str());
        let now = if exists(&target) {
            Some(Contents::of(&target).at(&target)?)
        } else {
            None
        };
        let is_any = change.new.is_none() && change.old.is_none();
        if is_any || now == change.old {
            Ok(())
        } else {
            Err(Error::Changed(change.path.to_string()))
        }
    }

    /// Writes the list. From here on, the change can be finished.
    fn start(&self, journal: &Journal) -> Result<()> {
        let text = serde_json::to_vec(journal).expect("a plain structure");
        let half = self.new.join("list");
        let path = self.folder.join(JOURNAL);
        let written = write_file(&half, &text).and_then(|file| file.sync_all());
        written.at(&half)?;
        self.flush()?;
        rename(&half, &path).at(&path)?;
        // The list has to be there under its name before any file moves.
        let list = fs::File::options().write(true).open(&path);
        list.and_then(|file| file.sync_all()).at(&path)?;
        self.flush()
    }

    fn places<'a>(
        &self,
        journal: &'a Journal,
    ) -> impl DoubleEndedIterator<Item = (&'a Entry, Places)> {
        (journal.changes.iter().enumerate()).map(|(number, change)| {
            let places = Places {
                target: self.card.join(change.path.as_str()),
                new: self.new.join(number.to_string()),
                old: self.old.join(number.to_string()),
            };
            (change, places)
        })
    }

    /// Whether all new files are whole, wherever they are, and the files that
    /// they replace are as expected. A card that was pulled out can have files
    /// that were never completely written, and people can use it before it is
    /// put right.
    fn can_finish(&self, journal: &Journal) -> bool {
        self.places(journal).all(|(change, at)| {
            let is_waiting = change.new.is_none() || exists(&at.new);
            let place = if exists(&at.new) { &at.new } else { &at.target };
            let is_new = |new| Contents::of(place).is_ok_and(|found| found == new);
            let is_old = |old| Contents::of(&at.target).is_ok_and(|found| found == old);
            let is_done = !is_waiting || at.has_moved() || !exists(&at.target);
            change.new.is_none_or(is_new) && (is_done || change.old.is_none_or(is_old))
        })
    }

    /// Puts all files in their places. Goes on where an earlier try stopped.
    fn switch(&self, journal: &Journal) -> Result<()> {
        for (change, at) in self.places(journal) {
            let is_waiting = change.new.is_none() || exists(&at.new);
            let had_file = change.new.is_none() || change.old.is_some();
            if had_file && is_waiting && exists(&at.target) && !at.has_moved() {
                rename(&at.target, &at.old).at(&at.target)?;
            }
            if change.new.is_some() {
                rename_if_free(&at.new, &at.target).at(&at.target)?;
            }
        }
        Ok(())
    }

    /// Fails if someone else changed a file while others were copied or moved. Only
    /// after the move is it certain that nobody can any more.
    fn check<T>(&self, changes: &[Change<T>], journal: &Journal) -> Result<()> {
        for (change, (entry, at)) in changes.iter().zip(self.places(journal)) {
            let is_left = change.new.is_some() && exists(&at.new);
            let is_other = || {
                let found = Contents::of(&at.old).ok();
                change.keeps_copy && entry.old.is_some() && found != entry.old
            };
            if is_left || is_other() {
                return Err(Error::Changed(change.path.to_string()));
            }
        }
        Ok(())
    }

    /// Ends a change whose files are all in their places.
    fn finish(&self, journal: &Journal) -> Result<()> {
        self.end()?;
        for change in journal.changes.iter().filter(|change| change.new.is_none()) {
            // Folders at the top of the card stay, also if they are empty.
            let mut folder = change.path.folder();
            while let Some((outer, _)) = folder.and_then(|folder| folder.rsplit_once('/')) {
                // This fails if anything is in it.
                if fs::remove_dir(self.card.join(folder.unwrap_or_default())).is_err() {
                    break;
                }
                folder = Some(outer);
            }
        }
        Ok(())
    }

    /// Puts all old files back. Goes on where an earlier try stopped.
    fn undo(&self, journal: &Journal, backup: &mut Backup) -> Result<()> {
        for (change, at) in self.places(journal).rev() {
            let has_old = exists(&at.old);
            let was_added = change.old.is_none() && !exists(&at.new);
            if let Some(new) = change.new
                && (has_old || was_added)
                && exists(&at.target)
            {
                // It should be the new file. If it isn't, it may be someone's. If
                // it can't be read, it is damaged, and can't be copied either.
                if Contents::of(&at.target).is_ok_and(|found| found != new) {
                    backup.copy(&self.card, &change.path)?;
                }
                remove_file(&at.target).at(&at.target)?;
            }
            if has_old && !exists(&at.target) {
                rename(&at.old, &at.target).at(&at.target)?;
            }
        }
        for folder in journal.folders.iter().rev() {
            // This fails if anything else is in it by now.
            let _ = fs::remove_dir(self.card.join(folder.as_str()));
        }
        self.end()
    }

    /// Removes the list, once all files are in their places.
    fn end(&self) -> Result<()> {
        self.flush()?;
        let path = self.folder.join(JOURNAL);
        match remove_file(&path) {
            // There was none yet. If the folder is gone too, so is the card.
            Err(error) if error.kind() == ErrorKind::NotFound && exists(&self.folder) => {}
            result => result.at(path)?,
        }
        // The old files go next. They mustn't be gone while the list is still
        // there, or it would seem that there is something to put back.
        let _ = self.flush();
        Ok(())
    }

    /// Removes files that no list needs.
    fn clear(&self) -> Result<()> {
        for folder in [&self.new, &self.old] {
            #[cfg(windows)]
            allow_removal(folder);
            fs::remove_dir_all(folder).at(folder)?;
            create_folder(folder).at(folder)?;
        }
        Ok(())
    }

    fn remove(self) -> io::Result<()> {
        // Most of it goes while no other window can come in between.
        let _ = self.clear();
        let Work { folder, lock, .. } = self;
        // Windows doesn't remove a file that is open.
        drop(lock);
        fs::remove_dir_all(folder)
    }

    /// Asks the system to write everything to the card now, and to say if that
    /// failed. Only Linux does both. Windows writes to cards right away, unless
    /// the person chose otherwise for this drive.
    fn flush(&self) -> Result<()> {
        // Any file on the card will do.
        #[cfg(target_os = "linux")]
        rustix::fs::syncfs(&self.lock)
            .map_err(io::Error::from)
            .at(&self.card)?;
        #[cfg(all(unix, not(target_os = "linux")))]
        rustix::fs::sync();
        Ok(())
    }
}

/// Copies of a person's files on their computer.
struct Backup<'a> {
    folder: &'a Path,
    used: Option<PathBuf>,
}

impl Backup<'_> {
    fn new(folder: &Path) -> Backup<'_> {
        Backup { folder, used: None }
    }

    /// Copies a file to a folder that is named by the time.
    fn copy(&mut self, card: &Path, path: &CardPath) -> Result<()> {
        touch_card().at(card)?;
        let folder = match &self.used {
            Some(folder) => folder,
            None => {
                let name = ZonedDateTime::now()
                    .strftime("%Y-%m-%d %H.%M.%S")
                    .to_string();
                let names = (2..).map(|number| format!("{name} ({number})"));
                let mut folders = std::iter::once(name.clone()).chain(names);
                let folder = folders
                    .find_map(|name| Some(self.folder.join(name)).filter(|folder| !exists(folder)));
                self.used
                    .insert(folder.expect("one of all numbers is free"))
            }
        };
        let target = folder.join(path.as_str());
        let parent = target.parent().unwrap_or(folder);
        fs::create_dir_all(parent).at(parent)?;
        fs::copy(card.join(path.as_str()), &target).at(target)?;
        Ok(())
    }
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn is_empty(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none())
}

/// Windows doesn't remove files that are marked as read-only.
#[cfg(windows)]
fn allow_removal(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if let Ok(found) = entry.metadata() {
            let mut permissions = found.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = fs::set_permissions(entry.path(), permissions);
        }
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> io::Result<fs::File> {
    touch_card()?;
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    Ok(file)
}

fn create_folder(path: &Path) -> io::Result<()> {
    touch_card()?;
    fs::create_dir(path)
}

/// Moves a file, unless there is one again, which someone else put there since.
fn rename_if_free(from: &Path, to: &Path) -> io::Result<()> {
    touch_card()?;
    if exists(to) {
        return Ok(());
    }
    move_file(from, to)
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    touch_card()?;
    move_file(from, to)
}

/// Moves a file, also if its new folder isn't there, or no longer.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    // If the card is gone, no folders should appear in its place.
    if exists(from) {
        fs::create_dir_all(to.parent().unwrap_or(to))?;
    }
    fs::rename(from, to)
}

fn remove_file(path: &Path) -> io::Result<()> {
    touch_card()?;
    fs::remove_file(path)
}

/// Tests can pull the card out before any change to it.
fn touch_card() -> io::Result<()> {
    #[cfg(test)]
    tests::count_down()?;
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;
    use crate::lookup::Place;

    /// The date of every new file. Cards count seconds in twos.
    const DATE: Duration = Duration::from_secs(1_777_863_726);

    /// A folder with these files.
    fn card(files: &[(&str, &str)]) -> TempDir {
        let card = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = card.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        card
    }

    /// Makes a link to a folder. Returns `false` if this computer or its file system
    /// has none.
    pub fn link(to: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(to, link).is_ok();
        #[cfg(windows)]
        return std::os::windows::fs::symlink_dir(to, link).is_ok();
    }

    /// The same for a link to a file.
    fn link_file(to: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(to, link).is_ok();
        #[cfg(windows)]
        return std::os::windows::fs::symlink_file(to, link).is_ok();
    }

    /// For work that isn't cancelled.
    fn no_steps() -> OnStep<'static> {
        Box::leak(Box::new(|_| ControlFlow::Continue(())))
    }

    thread_local! {
        /// How many more changes the card takes before it is pulled out.
        static LEFT: Cell<Option<u32>> = const { Cell::new(None) };
        /// Whether only one change fails, and the card isn't gone after that.
        static ONCE: Cell<bool> = const { Cell::new(false) };
        /// What happens then, if the card isn't pulled out.
        static MEANWHILE: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    pub fn count_down() -> io::Result<()> {
        match LEFT.get() {
            Some(0) if let Some(happens) = MEANWHILE.take() => {
                LEFT.set(None);
                happens();
                Ok(())
            }
            Some(0) => {
                LEFT.set((!ONCE.get()).then_some(0));
                Err(io::Error::other("the card is gone"))
            }
            left => {
                LEFT.set(left.map(|left| left - 1));
                Ok(())
            }
        }
    }

    /// All files and empty folders below a folder.
    fn all(folder: &Path) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let mut folders = vec![folder.to_owned()];
        while let Some(inside) = folders.pop() {
            for entry in fs::read_dir(inside).unwrap() {
                let path = entry.unwrap().path();
                let name = path
                    .strip_prefix(folder)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/");
                if name.rsplit('/').next().unwrap().starts_with("._") {
                    // macOS makes these for its own notes on such a disk.
                } else if path.is_dir() {
                    if fs::read_dir(&path).unwrap().next().is_none() {
                        found.insert(name + "/", String::new());
                    }
                    folders.push(path);
                } else {
                    found.insert(name, fs::read_to_string(path).unwrap());
                }
            }
        }
        found
    }

    const BEFORE: [(&str, &str); 9] = [
        ("RADIO/radio.yml", "settings"),
        ("MODELS/model00.yml", "model"),
        ("SCRIPTS/old.lua", "old"),
        ("SCRIPTS/old.luac", "compiled"),
        ("SCRIPTS/mine.lua", "changed by me"),
        ("SCRIPTS/own.lua", "own"),
        ("WIDGETS/Gone/main.lua", "old"),
        ("WIDGETS/Gone/main.luac", "compiled"),
        ("edgetx.sdcard.version", "2.11.5"),
    ];
    const AFTER: [(&str, &str); 8] = [
        ("RADIO/radio.yml", "settings"),
        ("MODELS/model00.yml", "model"),
        ("SCRIPTS/old.lua", "new"),
        ("SCRIPTS/mine.lua", "new"),
        ("SCRIPTS/own.lua", "own"),
        ("WIDGETS/New/main.lua", "new"),
        ("THEMES/New/theme.yml", "new"),
        ("edgetx.sdcard.version", "2.12.3"),
    ];

    /// What turns the files before into those after.
    fn changes(card: &Path) -> Vec<Change<&'static str>> {
        let mut lookup = Lookup::new(card);
        let mut change = |path: &str, text: Option<&'static str>, keeps_copy| {
            let path = CardPath::parse(path).unwrap();
            let (path, old) = match lookup.find(&path).unwrap() {
                Place::Free(path) => (path, None),
                Place::File(path) => {
                    let old = Contents::of(&card.join(path.as_str()));
                    (path, Some(old.unwrap()))
                }
            };
            let new = text.map(|text| NewFile {
                contents: Contents::of_bytes(text.as_bytes()),
                changed: Some(SystemTime::UNIX_EPOCH + DATE),
                source: text,
            });
            Change {
                // A script's compiled copy can be anything.
                old: old.filter(|_| !path.as_str().ends_with(".luac")),
                path,
                new,
                keeps_copy,
            }
        };
        vec![
            change("THEMES/New/theme.yml", Some("new"), false),
            change("WIDGETS/New/main.lua", Some("new"), false),
            change("SCRIPTS/old.lua", Some("new"), false),
            change("SCRIPTS/old.luac", None, false),
            change("scripts/MINE.lua", Some("new"), true),
            change("SCRIPTS/mine.luac", None, false),
            change("edgetx.sdcard.version", Some("2.12.3"), false),
            change("WIDGETS/Gone/main.lua", None, false),
            change("WIDGETS/Gone/main.luac", None, false),
        ]
    }

    fn write_all(
        card: &Path,
        changes: &[Change<&'static str>],
        backups: &Path,
        progress: OnStep,
    ) -> Result<Written> {
        let contents = |text: &&str| Ok(text.as_bytes().to_vec());
        write(card, changes, contents, backups, progress)
    }

    fn state(files: &[(&str, &str)]) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(path, text)| (path.to_string(), text.to_string()))
            .collect()
    }

    #[test]
    fn writes_changes_and_keeps_copies() {
        let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
        let mut steps = Vec::new();
        let mut progress = |step| {
            steps.push(step);
            ControlFlow::Continue(())
        };
        let changes = changes(card.path());
        let written = write_all(card.path(), &changes, backups.path(), &mut progress).unwrap();
        assert_eq!(all(card.path()), state(&AFTER));
        assert!(!needs_recovery(card.path()));
        assert_eq!(
            (steps[0].done, steps.last().unwrap().done, steps[0].total),
            (0, 18, 18)
        );
        let backup = all(&written.backup.unwrap());
        assert_eq!(backup, state(&[("SCRIPTS/mine.lua", "changed by me")]));

        let new = card.path().join("SCRIPTS/old.lua").metadata().unwrap();
        let changed = new.modified().unwrap();
        let since = changed.duration_since(SystemTime::UNIX_EPOCH);
        assert_eq!(since.unwrap(), DATE);
    }

    /// Writes the changes, and pulls the card out as soon as `is_time`. All of the
    /// old files are out of the way at some time, but never together.
    fn pull_out_when(is_time: impl Fn(&Path) -> bool) -> (TempDir, TempDir) {
        for left in 0.. {
            let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
            let changes = changes(card.path());
            LEFT.set(Some(left));
            let result = write_all(card.path(), &changes, backups.path(), no_steps());
            LEFT.set(None);
            if has_list(card.path()) && is_time(card.path()) {
                assert!(matches!(result, Err(Error::Interrupted)));
                return (card, backups);
            }
            assert!(result.is_err(), "it was never time");
        }
        unreachable!()
    }

    fn has_list(card: &Path) -> bool {
        card.join(WORK).join(JOURNAL).exists()
    }

    fn read(folder: &Path, path: &str) -> Option<String> {
        fs::read_to_string(folder.join(path)).ok()
    }

    /// When the first of the files that are replaced has its new contents. The
    /// others still have to change.
    fn is_halfway(card: &Path) -> bool {
        read(card, "SCRIPTS/old.lua").as_deref() == Some("new")
    }

    /// Pulls the card out before each change to it, and puts it back.
    #[test]
    fn a_card_that_was_pulled_out_is_whole_again() {
        let mut outcomes = Vec::new();
        for left in 0.. {
            let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
            let changes = changes(card.path());
            LEFT.set(Some(left));
            let result = write_all(card.path(), &changes, backups.path(), no_steps());
            LEFT.set(None);
            // Whatever happened, nothing is lost.
            let settings = fs::read_to_string(card.path().join("RADIO/radio.yml"));
            assert_eq!(settings.unwrap(), "settings");
            let mine = |folder: &Path| all(folder).values().any(|text| text == "changed by me");
            assert!(mine(card.path()) || mine(backups.path()), "{left}");
            if result.is_ok() {
                break;
            }
            let is_interrupted = matches!(result, Err(Error::Interrupted));
            if !needs_recovery(card.path()) {
                assert_eq!(all(card.path()), state(&BEFORE), "{left}");
                continue;
            }
            let recovered = recover(card.path(), backups.path()).unwrap();
            let expected = match recovered {
                Recovered::Finished => state(&AFTER),
                _ => state(&BEFORE),
            };
            assert_eq!(all(card.path()), expected, "{left}");
            // Any other error promises that the card is as before.
            assert!(is_interrupted || recovered == Recovered::NothingToDo);
            outcomes.push(recovered);
        }
        assert!(outcomes.contains(&Recovered::NothingToDo));
        assert!(outcomes.contains(&Recovered::Finished));
    }

    #[test]
    fn one_failure_leaves_everything_as_it_was() {
        for left in 0.. {
            let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
            let changes = changes(card.path());
            LEFT.set(Some(left));
            ONCE.set(true);
            let result = write_all(card.path(), &changes, backups.path(), no_steps());
            LEFT.set(None);
            if needs_recovery(card.path()) {
                // The work folder couldn't be made, or the list not removed.
                let expected = match recover(card.path(), backups.path()).unwrap() {
                    Recovered::Finished => state(&AFTER),
                    _ => state(&BEFORE),
                };
                assert_eq!(all(card.path()), expected, "{left}");
                continue;
            }
            let expected = if result.is_ok() {
                state(&AFTER)
            } else {
                state(&BEFORE)
            };
            assert_eq!(all(card.path()), expected, "{left}");
            if result.is_ok() {
                break;
            }
        }
        ONCE.set(false);
    }

    /// The card is pulled out, and again while it is put right.
    #[test]
    fn a_card_can_be_pulled_out_twice() {
        for damage in [false, true] {
            for left in 0.. {
                let (card, backups) = pull_out_when(is_halfway);
                if damage {
                    let staged = fs::read_dir(card.path().join(".tx-workshop/new"));
                    let staged = staged.unwrap().next().unwrap().unwrap();
                    fs::write(staged.path(), "ha").unwrap();
                }
                LEFT.set(Some(left));
                let first = recover(card.path(), backups.path());
                LEFT.set(None);
                if needs_recovery(card.path()) {
                    recover(card.path(), backups.path()).unwrap();
                }
                let expected = if damage {
                    state(&BEFORE)
                } else {
                    state(&AFTER)
                };
                assert_eq!(all(card.path()), expected, "{damage} {left}");
                if let Ok(recovered) = first {
                    let undone = matches!(recovered, Recovered::Undone { .. });
                    assert_eq!(undone, damage);
                    break;
                }
            }
        }
    }

    #[test]
    fn a_card_that_was_used_before_it_is_put_right_keeps_the_changes() {
        // A file that was replaced already can't be told from a damaged one.
        let (card, backups) = pull_out_when(is_halfway);
        fs::write(card.path().join("SCRIPTS/old.lua"), "my change").unwrap();
        let Recovered::Undone { backup } = recover(card.path(), backups.path()).unwrap() else {
            panic!("this isn't the new file");
        };
        let copy = all(&backup.unwrap());
        assert_eq!(copy, state(&[("SCRIPTS/old.lua", "my change")]));
        assert_eq!(all(card.path()), state(&BEFORE));

        // One that still had to be replaced or removed just stays.
        for path in ["SCRIPTS/old.lua", "WIDGETS/Gone/main.lua"] {
            let (card, backups) = pull_out_when(|_| true);
            fs::write(card.path().join(path), "my change").unwrap();
            let recovered = recover(card.path(), backups.path()).unwrap();
            assert_eq!(recovered, Recovered::Undone { backup: None });
            let mut expected = state(&BEFORE);
            expected.insert(path.into(), "my change".into());
            assert_eq!(all(card.path()), expected);
        }

        // Someone put a file where one was on its way.
        let is_missing = |card: &Path| !card.join("SCRIPTS/old.lua").exists();
        let (card, backups) = pull_out_when(is_missing);
        fs::write(card.path().join("SCRIPTS/old.lua"), "mine").unwrap();
        // The radio compiled another one.
        fs::write(card.path().join("WIDGETS/Gone/main.luac"), "again").unwrap();
        let recovered = recover(card.path(), backups.path()).unwrap();
        assert_eq!(recovered, Recovered::Finished);
        let mut expected = state(&AFTER);
        expected.insert("SCRIPTS/old.lua".into(), "mine".into());
        assert_eq!(all(card.path()), expected);

        // Someone removed a folder, before and after a file in it was replaced.
        for (is_time, text) in [(has_list as fn(&Path) -> bool, "new"), (is_halfway, "old")] {
            let (card, backups) = pull_out_when(is_time);
            fs::remove_dir_all(card.path().join("SCRIPTS")).unwrap();
            recover(card.path(), backups.path()).unwrap();
            assert!(!needs_recovery(card.path()));
            let found = read(card.path(), "SCRIPTS/old.lua");
            assert_eq!(found.as_deref(), Some(text));
        }
    }

    #[test]
    fn a_card_with_damage_can_be_put_right() {
        // A list that isn't whole. No file had moved yet.
        for damage in ["", "\0\0\0", "{\"changes\": [{\"pa"] {
            let (card, backups) = pull_out_when(|_| true);
            fs::write(card.path().join(WORK).join(JOURNAL), damage).unwrap();
            let changes = changes(card.path());
            let refused = write_all(card.path(), &changes, backups.path(), no_steps());
            assert!(matches!(refused, Err(Error::Interrupted)));
            let recovered = recover(card.path(), backups.path()).unwrap();
            assert_eq!(recovered, Recovered::NothingToDo);
            assert_eq!(all(card.path()), state(&BEFORE));
            write_all(card.path(), &changes, backups.path(), no_steps()).unwrap();
        }

        // Moving a file changes two folders. If only one of them was written,
        // the file is in both.
        let (card, backups) = pull_out_when(is_halfway);
        fs::write(card.path().join("SCRIPTS/old.lua"), "old").unwrap();
        fs::write(card.path().join(".tx-workshop/new/2"), "new").unwrap();
        recover(card.path(), backups.path()).unwrap();
        assert_eq!(all(card.path()), state(&AFTER));
    }

    #[test]
    fn a_new_file_that_disappears_is_noticed() {
        let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
        let changes = changes(card.path());
        let mut lose = |step: Steps| {
            if step.done == step.total {
                fs::remove_file(card.path().join(".tx-workshop/new/0")).unwrap();
            }
            ControlFlow::Continue(())
        };
        assert!(write_all(card.path(), &changes, backups.path(), &mut lose).is_err());
        assert_eq!(all(card.path()), state(&BEFORE));
    }

    /// Windows treats them differently.
    #[test]
    fn replaces_files_that_are_marked_as_read_only() {
        let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
        for path in ["SCRIPTS/old.lua", "SCRIPTS/old.luac"] {
            let path = card.path().join(path);
            let mut permissions = path.metadata().unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(path, permissions).unwrap();
        }
        write_all(
            card.path(),
            &changes(card.path()),
            backups.path(),
            no_steps(),
        )
        .unwrap();
        assert_eq!(all(card.path()), state(&AFTER));
        assert!(!needs_recovery(card.path()));
    }

    #[test]
    fn a_full_card_is_noticed_before_anything_changes() {
        let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
        let mut changes = changes(card.path());
        changes[0].new.as_mut().unwrap().contents.size = 1 << 50;
        let result = write_all(card.path(), &changes, backups.path(), no_steps());
        assert!(matches!(result, Err(Error::NoSpace { .. })));
        assert_eq!(all(card.path()), state(&BEFORE));
    }

    #[test]
    fn cancelling_or_a_changed_card_leaves_everything() {
        let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
        let changes = changes(card.path());
        let mut stop = |step: Steps| match step.done {
            18 => ControlFlow::Break(()),
            _ => ControlFlow::Continue(()),
        };
        assert!(matches!(
            write_all(card.path(), &changes, backups.path(), &mut stop),
            Err(Error::Cancelled)
        ));
        assert_eq!(all(card.path()), state(&BEFORE));
        assert!(all(backups.path()).is_empty());

        for (path, text) in [
            ("SCRIPTS/mine.lua", "again"),
            ("WIDGETS/Gone/main.lua", "again"),
            ("THEMES/New/theme.yml", "own"),
        ] {
            let path = card.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let before = fs::read(&path).ok();
            // It changes while the new files are unpacked.
            let mut change = |step: Steps| {
                if step.done == step.total {
                    fs::write(&path, text).unwrap();
                }
                ControlFlow::Continue(())
            };
            let result = write_all(card.path(), &changes, backups.path(), &mut change);
            assert!(matches!(result, Err(Error::Changed(_))));
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
            assert!(!needs_recovery(card.path()));
            match before {
                Some(before) => fs::write(&path, before).unwrap(),
                None => fs::remove_file(&path).unwrap(),
            }
        }
    }

    /// Another program writes a file at any moment.
    #[test]
    fn a_change_by_someone_else_is_never_lost() {
        for path in ["SCRIPTS/mine.lua", "THEMES/New/theme.yml"] {
            for left in 0.. {
                let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
                let changes = changes(card.path());
                let theirs = card.path().join(path);
                LEFT.set(Some(left));
                MEANWHILE.set(Some(Box::new(move || {
                    fs::create_dir_all(theirs.parent().unwrap()).unwrap();
                    fs::write(theirs, "theirs").unwrap();
                })));
                let result = write_all(card.path(), &changes, backups.path(), no_steps());
                LEFT.set(None);
                if MEANWHILE.take().is_some() {
                    break;
                }
                assert!(!needs_recovery(card.path()));
                let kept = [&card, &backups].map(|folder| all(folder.path()));
                let is_theirs = |text: &String| text == "theirs";
                let mut texts = kept.iter().flat_map(|files| files.values());
                assert!(texts.any(is_theirs), "{path} {left} {result:?}");
                if let Err(error) = result {
                    assert!(
                        matches!(error, Error::Changed(_)),
                        "{path} {left}: {error:?}"
                    );
                    let mut expected = state(&BEFORE);
                    expected.remove(path);
                    let mut found = kept[0].clone();
                    found.remove(path);
                    assert_eq!(found, expected, "{path} {left}");
                }
            }
        }
    }

    #[test]
    fn only_one_window_changes_a_card() {
        let (card, backups) = (card(&BEFORE), tempfile::tempdir().unwrap());
        let changes = changes(card.path());
        let other = Work::open(card.path()).unwrap();
        assert!(matches!(
            write_all(card.path(), &changes, backups.path(), no_steps()),
            Err(Error::Busy)
        ));
        assert!(matches!(
            recover(card.path(), backups.path()),
            Err(Error::Busy)
        ));
        drop(other);
        // What the other one left behind is in nobody's way.
        for number in 0..4 {
            for folder in ["new", "old"] {
                let path = format!(".tx-workshop/{folder}/{number}");
                fs::write(card.path().join(path), "half").unwrap();
            }
        }
        write_all(card.path(), &changes, backups.path(), no_steps()).unwrap();
        assert_eq!(all(card.path()), state(&AFTER));
    }

    #[test]
    fn a_card_from_someone_else_changes_nothing_outside() {
        let backups = tempfile::tempdir().unwrap();
        for path in ["../evil", "/evil", "LINK/evil"] {
            let journal = format!(
                r#"{{"changes": [{{"path": "{path}", "new": {{"size": 1, "crc": 3904355907}},
                    "old": null}}], "folders": []}}"#
            );
            let card = card(&[
                (".tx-workshop/journal.json", journal.as_str()),
                (".tx-workshop/new/0", "a"),
            ]);
            if path.starts_with("LINK") && !link(backups.path(), &card.path().join("LINK")) {
                continue;
            }
            assert!(recover(card.path(), backups.path()).is_err(), "{path}");
            assert!(!card.path().join("../evil").exists());
            assert!(all(backups.path()).is_empty());
        }

        let card = card(&BEFORE);
        fs::create_dir(card.path().join(WORK)).unwrap();
        let own = backups.path().join("own");
        fs::write(&own, "own").unwrap();
        if link_file(&own, &card.path().join(WORK).join("lock")) {
            let changes = changes(card.path());
            write_all(
                card.path(),
                &changes,
                &backups.path().join("backups"),
                no_steps(),
            )
            .unwrap();
            assert_eq!(fs::read_to_string(own).unwrap(), "own");
        }
    }
}
