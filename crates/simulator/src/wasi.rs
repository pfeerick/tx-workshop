// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of WASI preview 1 that a simulator module uses.
//!
//! Wasmtime's own WASI keeps a separate table of open files for each store, and
//! every thread of the module needs its own store. The firmware opens a file on
//! one thread and uses it on another, so all threads share one table here.
//! File access goes through cap-std, which keeps the module inside the card's
//! folder.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cap_fs_ext::{
    DirEntryExt, DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt, SystemTimeSpec,
};
use cap_std::fs::{Dir, File, FileType, Metadata, OpenOptions};
use wasmtime::{Caller, Linker};

use crate::host::ThreadState;
use crate::memory::{GuestMemory, OutOfBounds};

const MODULE: &str = "wasi_snapshot_preview1";
const FIRST_FREE_FD: u32 = 4;
const CARD_FD: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
enum Errno {
    Access = 2,
    BadFd = 8,
    Busy = 10,
    Exists = 20,
    Fault = 21,
    Invalid = 28,
    Io = 29,
    IsDirectory = 31,
    NameTooLong = 37,
    NoEntry = 44,
    NoSpace = 51,
    NotSupported = 58,
    NotDirectory = 54,
    NotEmpty = 55,
    Permission = 63,
    ReadOnly = 69,
    NotSeekable = 70,
    CrossDevice = 75,
}

impl From<OutOfBounds> for Errno {
    fn from(_: OutOfBounds) -> Self {
        Errno::Fault
    }
}

impl From<io::Error> for Errno {
    fn from(error: io::Error) -> Self {
        use io::ErrorKind as Kind;
        match error.kind() {
            Kind::NotFound => Errno::NoEntry,
            Kind::PermissionDenied => Errno::Access,
            Kind::AlreadyExists => Errno::Exists,
            Kind::InvalidInput => Errno::Invalid,
            Kind::NotADirectory => Errno::NotDirectory,
            Kind::IsADirectory => Errno::IsDirectory,
            Kind::DirectoryNotEmpty => Errno::NotEmpty,
            Kind::ReadOnlyFilesystem => Errno::ReadOnly,
            Kind::StorageFull => Errno::NoSpace,
            Kind::ResourceBusy => Errno::Busy,
            Kind::InvalidFilename => Errno::NameTooLong,
            Kind::CrossesDevices => Errno::CrossDevice,
            Kind::Unsupported => Errno::NotSupported,
            _ => Errno::Io,
        }
    }
}

type WasiResult = Result<(), Errno>;

struct Listed {
    name: String,
    inode: u64,
    kind: u8,
}

struct OpenDir {
    dir: Dir,
    /// The listing, taken when the module starts reading from the beginning.
    listing: Mutex<Vec<Listed>>,
}

enum Entry {
    Input,
    Output,
    Dir(OpenDir),
    File { file: Mutex<File>, flags: u16 },
}

/// The card's folder and the files that the module has open.
pub struct Wasi {
    guest_path: String,
    started: Instant,
    entries: Mutex<BTreeMap<u32, Arc<Entry>>>,
}

fn open_dir(dir: Dir) -> Entry {
    Entry::Dir(OpenDir {
        dir,
        listing: Mutex::default(),
    })
}

impl Wasi {
    pub fn new(card: Dir, guest_path: &str) -> Self {
        let entries = [
            (0, Entry::Input),
            (1, Entry::Output),
            (2, Entry::Output),
            (CARD_FD, open_dir(card)),
        ];
        Self {
            guest_path: guest_path.to_owned(),
            started: Instant::now(),
            entries: Mutex::new(
                entries
                    .into_iter()
                    .map(|(fd, entry)| (fd, Arc::new(entry)))
                    .collect(),
            ),
        }
    }

    fn entry(&self, fd: u32) -> Result<Arc<Entry>, Errno> {
        let entries = self.entries.lock().unwrap();
        entries.get(&fd).cloned().ok_or(Errno::BadFd)
    }

    fn insert(&self, entry: Entry) -> u32 {
        let mut entries = self.entries.lock().unwrap();
        let fd = (FIRST_FREE_FD..)
            .find(|fd| !entries.contains_key(fd))
            .expect("fewer than 2^32 open files");
        entries.insert(fd, Arc::new(entry));
        fd
    }

    fn with_dir<T>(
        &self,
        fd: u32,
        action: impl FnOnce(&OpenDir) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        match &*self.entry(fd)? {
            Entry::Dir(dir) => action(dir),
            _ => Err(Errno::NotDirectory),
        }
    }

    fn with_file<T>(
        &self,
        fd: u32,
        action: impl FnOnce(&mut File) -> Result<T, Errno>,
    ) -> Result<T, Errno> {
        match &*self.entry(fd)? {
            Entry::File { file, .. } => action(&mut file.lock().unwrap()),
            Entry::Dir(_) => Err(Errno::IsDirectory),
            _ => Err(Errno::NotSeekable),
        }
    }

    fn now(&self, clock: u32) -> Result<u64, Errno> {
        let elapsed = match clock {
            0 => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default(),
            // CPU time clocks are close enough to elapsed time for a radio.
            1..=3 => self.started.elapsed(),
            _ => return Err(Errno::Invalid),
        };
        Ok(elapsed.as_nanos() as u64)
    }
}

/// Runs `action` with the file moved to `offset`, then moves it back.
fn at_offset<T>(
    file: &mut File,
    offset: u64,
    action: impl FnOnce(&mut File) -> Result<T, Errno>,
) -> Result<T, Errno> {
    let before = file.stream_position()?;
    file.seek(SeekFrom::Start(offset))?;
    let result = action(file);
    file.seek(SeekFrom::Start(before))?;
    result
}

/// The buffers of a scattered read or write, as address and length.
fn buffers(memory: &GuestMemory, list: u32, count: u32) -> Result<Vec<(u32, u32)>, Errno> {
    (0..count)
        .map(|index| {
            let address = index
                .checked_mul(8)
                .and_then(|offset| list.checked_add(offset))
                .ok_or(Errno::Fault)?;
            let length = address.checked_add(4).ok_or(Errno::Fault)?;
            Ok((memory.read_u32(address)?, memory.read_u32(length)?))
        })
        .collect()
}

fn read_file(memory: &GuestMemory, file: &mut File, list: u32, count: u32) -> Result<u32, Errno> {
    let mut total = 0;
    for (address, length) in buffers(memory, list, count)? {
        // The read checks the address range before allocating.
        let mut bytes = memory.read(address, length as usize)?;
        let read = file.read(&mut bytes)?;
        memory.write(address, &bytes[..read])?;
        total += read as u32;
        if read < bytes.len() {
            break;
        }
    }
    Ok(total)
}

fn gather(memory: &GuestMemory, list: u32, count: u32) -> Result<Vec<u8>, Errno> {
    let mut bytes = Vec::new();
    for (address, length) in buffers(memory, list, count)? {
        bytes.extend(memory.read(address, length as usize)?);
    }
    Ok(bytes)
}

fn path(memory: &GuestMemory, address: u32, length: u32) -> Result<String, Errno> {
    let bytes = memory.read(address, length as usize)?;
    String::from_utf8(bytes).map_err(|_| Errno::Invalid)
}

fn kind_number(kind: FileType) -> u8 {
    if kind.is_dir() {
        3
    } else if kind.is_file() {
        4
    } else if kind.is_symlink() {
        7
    } else {
        0
    }
}

fn nanoseconds(time: io::Result<cap_std::time::SystemTime>) -> u64 {
    time.ok()
        .and_then(|time| time.into_std().duration_since(UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_nanos() as u64)
}

fn write_stat(memory: &GuestMemory, address: u32, metadata: Option<&Metadata>) -> WasiResult {
    let mut stat = [0u8; 64];
    match metadata {
        Some(metadata) => {
            stat[0..8].copy_from_slice(&metadata.dev().to_le_bytes());
            stat[8..16].copy_from_slice(&metadata.ino().to_le_bytes());
            stat[16] = kind_number(metadata.file_type());
            stat[24..32].copy_from_slice(&metadata.nlink().to_le_bytes());
            stat[32..40].copy_from_slice(&metadata.len().to_le_bytes());
            let modified = nanoseconds(metadata.modified()).to_le_bytes();
            stat[40..48].copy_from_slice(&nanoseconds(metadata.accessed()).to_le_bytes());
            stat[48..56].copy_from_slice(&modified);
            stat[56..64].copy_from_slice(&modified);
        }
        None => stat[16] = 2,
    }
    memory.write(address, &stat)?;
    Ok(())
}

fn time_to_set(value: u64, set: bool, now: bool) -> Result<Option<SystemTimeSpec>, Errno> {
    match (set, now) {
        (true, true) => Err(Errno::Invalid),
        (true, false) => Ok(Some(SystemTimeSpec::Absolute(
            cap_std::time::SystemTime::from_std(UNIX_EPOCH + Duration::from_nanos(value)),
        ))),
        (false, true) => Ok(Some(SystemTimeSpec::SymbolicNow)),
        (false, false) => Ok(None),
    }
}

fn list(dir: &Dir) -> Result<Vec<Listed>, Errno> {
    let own = dir.dir_metadata()?.ino();
    let mut listing: Vec<Listed> = [".", ".."]
        .into_iter()
        .map(|name| Listed {
            name: name.to_owned(),
            inode: own,
            kind: 3,
        })
        .collect();
    for entry in dir.entries()? {
        let entry = entry?;
        // A name that isn't valid Unicode can't be opened by the module.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        listing.push(Listed {
            name,
            // On Windows, the entry's plain metadata has no file number.
            inode: entry.full_metadata().map_or(0, |metadata| metadata.ino()),
            kind: entry.file_type().map_or(0, kind_number),
        });
    }
    Ok(listing)
}

fn open(
    state: &ThreadState,
    dir_fd: u32,
    follow: bool,
    name: &str,
    open_flags: u32,
    rights: u64,
    fd_flags: u32,
) -> Result<u32, Errno> {
    const CREATE: u32 = 1;
    const DIRECTORY: u32 = 2;
    const EXCLUSIVE: u32 = 4;
    const TRUNCATE: u32 = 8;
    const APPEND: u32 = 1;
    const RIGHT_READ: u64 = 1 << 1;
    const RIGHT_WRITE: u64 = 1 << 6;

    let wasi = &state.shared.wasi;
    let entry = wasi.with_dir(dir_fd, |open_in| {
        let dir = &open_in.dir;
        let is_dir = match dir.metadata(name) {
            Ok(metadata) => metadata.is_dir(),
            Err(_) => false,
        };
        if is_dir {
            if open_flags & (EXCLUSIVE | TRUNCATE) != 0 {
                return Err(Errno::IsDirectory);
            }
            let opened = if follow {
                dir.open_dir(name)?
            } else {
                dir.open_dir_nofollow(name)?
            };
            return Ok(open_dir(opened));
        }
        if open_flags & DIRECTORY != 0 {
            dir.metadata(name)?;
            return Err(Errno::NotDirectory);
        }
        let append = fd_flags & APPEND != 0;
        let write = rights & RIGHT_WRITE != 0 || append;
        let mut options = OpenOptions::new();
        options
            .read(rights & RIGHT_READ != 0 || !write)
            .write(write)
            .append(append)
            .follow(if follow {
                FollowSymlinks::Yes
            } else {
                FollowSymlinks::No
            });
        // Rust only creates or truncates a file that it opens for writing.
        if open_flags & (CREATE | TRUNCATE) != 0 {
            options.write(true);
        }
        if open_flags & CREATE != 0 {
            if open_flags & EXCLUSIVE != 0 {
                options.create_new(true);
            } else {
                options.create(true);
            }
        }
        let file = dir.open_with(name, &options)?;
        // Not left to the options, which refuse truncating with appending.
        if open_flags & TRUNCATE != 0 {
            file.set_len(0)?;
        }
        Ok(Entry::File {
            file: Mutex::new(file),
            flags: fd_flags as u16,
        })
    })?;
    Ok(wasi.insert(entry))
}

fn read_dir(
    state: &ThreadState,
    fd: u32,
    buffer: u32,
    size: u32,
    cookie: u64,
    used: u32,
) -> WasiResult {
    let memory = &state.shared.memory;
    state.shared.wasi.with_dir(fd, |open| {
        let mut listing = open.listing.lock().unwrap();
        if cookie == 0 {
            *listing = list(&open.dir)?;
        }
        let mut bytes = Vec::new();
        for (index, entry) in listing.iter().enumerate().skip(cookie as usize) {
            if bytes.len() >= size as usize {
                break;
            }
            bytes.extend((index as u64 + 1).to_le_bytes());
            bytes.extend(entry.inode.to_le_bytes());
            bytes.extend((entry.name.len() as u32).to_le_bytes());
            bytes.extend([entry.kind, 0, 0, 0]);
            bytes.extend(entry.name.as_bytes());
        }
        // A full buffer tells the module that there is more to read.
        bytes.truncate(size as usize);
        memory.write(buffer, &bytes)?;
        memory.write_u32(used, bytes.len() as u32)?;
        Ok(())
    })
}

fn poll(
    state: &ThreadState,
    subscriptions: u32,
    events: u32,
    count: u32,
    stored: u32,
) -> WasiResult {
    const SUBSCRIPTION_SIZE: u32 = 48;
    const EVENT_SIZE: usize = 32;
    if count == 0 {
        return Err(Errno::Invalid);
    }
    let shared = &state.shared;
    let memory = &shared.memory;
    let started = Instant::now();
    let mut waits = Vec::new();
    for index in 0..count {
        let address = index
            .checked_mul(SUBSCRIPTION_SIZE)
            .and_then(|offset| subscriptions.checked_add(offset))
            .ok_or(Errno::Fault)?;
        let mut item = [0u8; SUBSCRIPTION_SIZE as usize];
        memory.read_into(address, &mut item)?;
        let user_data: [u8; 8] = item[0..8].try_into().unwrap();
        let kind = item[8];
        let wait = if kind == 0 {
            let clock = u32::from_le_bytes(item[16..20].try_into().unwrap());
            let timeout = u64::from_le_bytes(item[24..32].try_into().unwrap());
            let absolute = item[40] & 1 != 0;
            let now = shared.wasi.now(clock)?;
            Duration::from_nanos(if absolute {
                timeout.saturating_sub(now)
            } else {
                timeout
            })
        } else {
            // Files are always ready.
            Duration::ZERO
        };
        waits.push((wait, user_data, kind));
    }
    let shortest = waits.iter().map(|wait| wait.0).min().unwrap_or_default();
    shared.sleep(shortest);
    let elapsed = started.elapsed().max(shortest);
    let mut bytes = Vec::with_capacity(waits.len() * EVENT_SIZE);
    for (_, user_data, kind) in waits.iter().filter(|wait| wait.0 <= elapsed) {
        let mut event = [0u8; EVENT_SIZE];
        event[0..8].copy_from_slice(user_data);
        event[10] = *kind;
        bytes.extend(event);
    }
    memory.write(events, &bytes)?;
    memory.write_u32(stored, (bytes.len() / EVENT_SIZE) as u32)?;
    Ok(())
}

fn code(result: WasiResult) -> i32 {
    match result {
        Ok(()) => 0,
        Err(errno) => errno as i32,
    }
}

type Call<'a> = Caller<'a, ThreadState>;

/// Adds the WASI functions to the linker.
pub fn add_to_linker(linker: &mut Linker<ThreadState>) -> wasmtime::Result<()> {
    // Each function gets the thread's state, and returns an error number.
    macro_rules! wasi {
        ($name:literal, |$state:ident $(, $arg:ident: $type:ty)*| $body:expr) => {
            linker.func_wrap(MODULE, $name, |caller: Call<'_> $(, $arg: $type)*| -> i32 {
                let $state = caller.data();
                #[allow(clippy::redundant_closure_call)]
                code((|| -> WasiResult { $body })())
            })?;
        };
    }

    wasi!("args_sizes_get", |state, count: u32, size: u32| {
        state.shared.memory.write_u32(count, 0)?;
        Ok(state.shared.memory.write_u32(size, 0)?)
    });
    wasi!("args_get", |_state, _list: u32, _buffer: u32| Ok(()));
    wasi!("environ_sizes_get", |state, count: u32, size: u32| {
        state.shared.memory.write_u32(count, 0)?;
        Ok(state.shared.memory.write_u32(size, 0)?)
    });
    wasi!("environ_get", |_state, _list: u32, _buffer: u32| Ok(()));

    wasi!("clock_res_get", |state, clock: u32, result: u32| {
        state.shared.wasi.now(clock)?;
        Ok(state.shared.memory.write_u64(result, 1_000)?)
    });
    wasi!("clock_time_get", |state,
                             clock: u32,
                             _precision: u64,
                             result: u32| {
        let now = state.shared.wasi.now(clock)?;
        Ok(state.shared.memory.write_u64(result, now)?)
    });
    wasi!("poll_oneoff", |state,
                          subscriptions: u32,
                          events: u32,
                          count: u32,
                          stored: u32| {
        poll(state, subscriptions, events, count, stored)
    });
    wasi!("sched_yield", |_state| {
        std::thread::yield_now();
        Ok(())
    });
    wasi!("random_get", |state, buffer: u32, length: u32| {
        let mut bytes = state.shared.memory.read(buffer, length as usize)?;
        getrandom::fill(&mut bytes).map_err(|_| Errno::Io)?;
        Ok(state.shared.memory.write(buffer, &bytes)?)
    });
    linker.func_wrap(
        MODULE,
        "proc_exit",
        |_: Call<'_>, status: i32| -> wasmtime::Result<()> {
            Err(wasmtime::Error::msg(format!(
                "the firmware ended itself with status {status}"
            )))
        },
    )?;

    wasi!("fd_prestat_get", |state, fd: u32, result: u32| {
        if fd != CARD_FD {
            return Err(Errno::BadFd);
        }
        let shared = &state.shared;
        shared.memory.write_u32(result, 0)?;
        let length = shared.wasi.guest_path.len() as u32;
        Ok(shared.memory.write_u32(result.wrapping_add(4), length)?)
    });
    wasi!(
        "fd_prestat_dir_name",
        |state, fd: u32, buffer: u32, length: u32| {
            if fd != CARD_FD {
                return Err(Errno::BadFd);
            }
            let name = state.shared.wasi.guest_path.as_bytes();
            if (length as usize) < name.len() {
                return Err(Errno::NameTooLong);
            }
            Ok(state.shared.memory.write(buffer, name)?)
        }
    );
    wasi!("fd_close", |state, fd: u32| {
        let removed = state.shared.wasi.entries.lock().unwrap().remove(&fd);
        removed.map(drop).ok_or(Errno::BadFd)
    });
    wasi!("fd_renumber", |state, from: u32, to: u32| {
        let mut entries = state.shared.wasi.entries.lock().unwrap();
        if !entries.contains_key(&to) {
            return Err(Errno::BadFd);
        }
        let entry = entries.remove(&from).ok_or(Errno::BadFd)?;
        entries.insert(to, entry);
        Ok(())
    });
    wasi!("fd_fdstat_get", |state, fd: u32, result: u32| {
        let (kind, flags) = match &*state.shared.wasi.entry(fd)? {
            Entry::Input | Entry::Output => (2, 0),
            Entry::Dir(_) => (3, 0),
            Entry::File { flags, .. } => (4, *flags),
        };
        let mut stat = [0u8; 24];
        stat[0] = kind;
        stat[2..4].copy_from_slice(&flags.to_le_bytes());
        // Every right that preview 1 defines. A terminal can't seek, which is
        // how the C library tells one from a file.
        let mut rights: u64 = (1 << 30) - 1;
        if kind == 2 {
            rights &= !((1 << 2) | (1 << 5));
        }
        stat[8..16].copy_from_slice(&rights.to_le_bytes());
        stat[16..24].copy_from_slice(&rights.to_le_bytes());
        Ok(state.shared.memory.write(result, &stat)?)
    });
    wasi!("fd_fdstat_set_flags", |state, fd: u32, flags: u32| {
        match &*state.shared.wasi.entry(fd)? {
            Entry::File { flags: current, .. } if u32::from(*current) != flags => {
                Err(Errno::NotSupported)
            }
            _ => Ok(()),
        }
    });
    wasi!("fd_filestat_get", |state, fd: u32, result: u32| {
        let metadata = match &*state.shared.wasi.entry(fd)? {
            Entry::Input | Entry::Output => None,
            Entry::Dir(open) => Some(open.dir.dir_metadata()?),
            Entry::File { file, .. } => Some(file.lock().unwrap().metadata()?),
        };
        write_stat(&state.shared.memory, result, metadata.as_ref())
    });
    wasi!("fd_filestat_set_size", |state, fd: u32, size: u64| {
        state
            .shared
            .wasi
            .with_file(fd, |file| Ok(file.set_len(size)?))
    });
    wasi!(
        "fd_filestat_set_times",
        |state, fd: u32, _accessed: u64, modified: u64, flags: u32| {
            time_to_set(modified, flags & 4 != 0, flags & 8 != 0)?;
            // Nothing on a card depends on the times of an open file.
            state.shared.wasi.entry(fd).map(drop)
        }
    );
    wasi!("fd_allocate", |state, fd: u32, offset: u64, length: u64| {
        let end = offset.checked_add(length).ok_or(Errno::Invalid)?;
        state.shared.wasi.with_file(fd, |file| {
            if file.metadata()?.len() < end {
                file.set_len(end)?;
            }
            Ok(())
        })
    });
    wasi!("fd_advise", |state,
                        fd: u32,
                        _offset: u64,
                        _length: u64,
                        _advice: u32| {
        state.shared.wasi.with_file(fd, |_| Ok(()))
    });
    // The card is a temporary copy, so there is no need to wait for the disk.
    wasi!("fd_sync", |state, fd: u32| state
        .shared
        .wasi
        .entry(fd)
        .map(drop));
    wasi!("fd_datasync", |state, fd: u32| state
        .shared
        .wasi
        .entry(fd)
        .map(drop));
    wasi!("fd_seek", |state,
                      fd: u32,
                      offset: i64,
                      whence: u32,
                      result: u32| {
        let target = match whence {
            0 => SeekFrom::Start(u64::try_from(offset).map_err(|_| Errno::Invalid)?),
            1 => SeekFrom::Current(offset),
            2 => SeekFrom::End(offset),
            _ => return Err(Errno::Invalid),
        };
        let position = state
            .shared
            .wasi
            .with_file(fd, |file| Ok(file.seek(target)?))?;
        Ok(state.shared.memory.write_u64(result, position)?)
    });
    wasi!("fd_tell", |state, fd: u32, result: u32| {
        let position = state
            .shared
            .wasi
            .with_file(fd, |file| Ok(file.stream_position()?))?;
        Ok(state.shared.memory.write_u64(result, position)?)
    });
    wasi!("fd_read", |state,
                      fd: u32,
                      list: u32,
                      count: u32,
                      result: u32| {
        let memory = &state.shared.memory;
        let read = match &*state.shared.wasi.entry(fd)? {
            Entry::Input => 0,
            Entry::Output => return Err(Errno::BadFd),
            Entry::Dir(_) => return Err(Errno::IsDirectory),
            Entry::File { file, .. } => read_file(memory, &mut file.lock().unwrap(), list, count)?,
        };
        Ok(memory.write_u32(result, read)?)
    });
    wasi!("fd_pread", |state,
                       fd: u32,
                       list: u32,
                       count: u32,
                       offset: u64,
                       result: u32| {
        let memory = &state.shared.memory;
        let read = state.shared.wasi.with_file(fd, |file| {
            at_offset(file, offset, |file| read_file(memory, file, list, count))
        })?;
        Ok(memory.write_u32(result, read)?)
    });
    wasi!("fd_write", |state,
                       fd: u32,
                       list: u32,
                       count: u32,
                       result: u32| {
        let memory = &state.shared.memory;
        let bytes = gather(memory, list, count)?;
        match &*state.shared.wasi.entry(fd)? {
            // The firmware sends the same debug text to simuTrace.
            Entry::Output => {}
            Entry::File { file, .. } => file.lock().unwrap().write_all(&bytes)?,
            Entry::Input => return Err(Errno::BadFd),
            Entry::Dir(_) => return Err(Errno::IsDirectory),
        }
        Ok(memory.write_u32(result, bytes.len() as u32)?)
    });
    wasi!("fd_pwrite", |state,
                        fd: u32,
                        list: u32,
                        count: u32,
                        offset: u64,
                        result: u32| {
        let memory = &state.shared.memory;
        let bytes = gather(memory, list, count)?;
        state.shared.wasi.with_file(fd, |file| {
            at_offset(file, offset, |file| Ok(file.write_all(&bytes)?))
        })?;
        Ok(memory.write_u32(result, bytes.len() as u32)?)
    });
    wasi!("fd_readdir", |state,
                         fd: u32,
                         buffer: u32,
                         size: u32,
                         cookie: u64,
                         used: u32| {
        read_dir(state, fd, buffer, size, cookie, used)
    });

    wasi!("path_open", |state,
                        dir: u32,
                        lookup: u32,
                        name: u32,
                        length: u32,
                        open_flags: u32,
                        rights: u64,
                        _inheriting: u64,
                        fd_flags: u32,
                        result: u32| {
        let memory = &state.shared.memory;
        let name = path(memory, name, length)?;
        let fd = open(
            state,
            dir,
            lookup & 1 != 0,
            &name,
            open_flags,
            rights,
            fd_flags,
        )?;
        Ok(memory.write_u32(result, fd)?)
    });
    wasi!(
        "path_filestat_get",
        |state, dir: u32, lookup: u32, name: u32, length: u32, result: u32| {
            let memory = &state.shared.memory;
            let name = path(memory, name, length)?;
            let metadata = state.shared.wasi.with_dir(dir, |open| {
                Ok(if lookup & 1 != 0 {
                    open.dir.metadata(&name)?
                } else {
                    open.dir.symlink_metadata(&name)?
                })
            })?;
            write_stat(memory, result, Some(&metadata))
        }
    );
    wasi!(
        "path_filestat_set_times",
        |state,
         dir: u32,
         _lookup: u32,
         name: u32,
         length: u32,
         accessed: u64,
         modified: u64,
         flags: u32| {
            let name = path(&state.shared.memory, name, length)?;
            let accessed = time_to_set(accessed, flags & 1 != 0, flags & 2 != 0)?;
            let modified = time_to_set(modified, flags & 4 != 0, flags & 8 != 0)?;
            state.shared.wasi.with_dir(dir, |open| {
                Ok(open.dir.set_times(&name, accessed, modified)?)
            })
        }
    );
    wasi!(
        "path_create_directory",
        |state, dir: u32, name: u32, length: u32| {
            let name = path(&state.shared.memory, name, length)?;
            state
                .shared
                .wasi
                .with_dir(dir, |open| Ok(open.dir.create_dir(&name)?))
        }
    );
    wasi!(
        "path_remove_directory",
        |state, dir: u32, name: u32, length: u32| {
            let name = path(&state.shared.memory, name, length)?;
            state
                .shared
                .wasi
                .with_dir(dir, |open| Ok(open.dir.remove_dir(&name)?))
        }
    );
    wasi!(
        "path_unlink_file",
        |state, dir: u32, name: u32, length: u32| {
            let name = path(&state.shared.memory, name, length)?;
            state.shared.wasi.with_dir(dir, |open| {
                if open.dir.symlink_metadata(&name)?.is_dir() {
                    return Err(Errno::IsDirectory);
                }
                Ok(open.dir.remove_file(&name)?)
            })
        }
    );
    wasi!("path_rename", |state,
                          from_dir: u32,
                          from: u32,
                          from_length: u32,
                          to_dir: u32,
                          to: u32,
                          to_length: u32| {
        let memory = &state.shared.memory;
        let from = path(memory, from, from_length)?;
        let to = path(memory, to, to_length)?;
        let wasi = &state.shared.wasi;
        wasi.with_dir(from_dir, |source| {
            wasi.with_dir(to_dir, |target| {
                Ok(source.dir.rename(&from, &target.dir, &to)?)
            })
        })
    });
    // A card is a FAT disk, which has no links.
    wasi!("path_link", |_state,
                        _dir: u32,
                        _lookup: u32,
                        _from: u32,
                        _from_length: u32,
                        _to_dir: u32,
                        _to: u32,
                        _to_length: u32| Err(
        Errno::Permission
    ));
    wasi!("path_symlink", |_state,
                           _from: u32,
                           _from_length: u32,
                           _dir: u32,
                           _to: u32,
                           _to_length: u32| {
        Err(Errno::Permission)
    });
    wasi!("path_readlink", |_state,
                            _dir: u32,
                            _name: u32,
                            _length: u32,
                            _buffer: u32,
                            _size: u32,
                            _used: u32| Err(
        Errno::Invalid
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use wasmtime::{Config, Engine, MemoryType, SharedMemory, Store, Val};

    use super::*;
    use crate::host::{self, Shared};

    const OK: i32 = 0;
    const NAME: u32 = 0x100;
    const OTHER_NAME: u32 = 0x200;
    const RESULT: u32 = 0x300;
    const LIST: u32 = 0x400;
    const DATA: u32 = 0x1000;

    /// Calls the functions as the module would, on a real folder.
    struct Guest {
        store: Store<ThreadState>,
        linker: Linker<ThreadState>,
        memory: GuestMemory,
    }

    impl Guest {
        fn new(card: &Path) -> Self {
            let mut config = Config::new();
            config.shared_memory(true).epoch_interruption(true);
            let engine = Engine::new(&config).unwrap();
            let memory = SharedMemory::new(&engine, MemoryType::shared(1, 1).unwrap()).unwrap();
            let memory = GuestMemory(memory);
            let dir = Dir::open_ambient_dir(card, cap_std::ambient_authority()).unwrap();
            let (commands, _) = std::sync::mpsc::channel();
            let (events, _) = std::sync::mpsc::channel();
            let shared = Arc::new(Shared::new(
                engine.clone(),
                memory.clone(),
                Wasi::new(dir, "/card"),
                commands,
                events,
            ));
            let mut linker = Linker::new(&engine);
            add_to_linker(&mut linker).unwrap();
            Self {
                store: host::new_store(&shared),
                linker,
                memory,
            }
        }

        fn call(&mut self, name: &str, arguments: &[Val]) -> i32 {
            let function = self
                .linker
                .get(&mut self.store, MODULE, name)
                .map(|function| function.into_func().unwrap())
                .unwrap();
            let mut results = [Val::I32(-1)];
            function
                .call(&mut self.store, arguments, &mut results)
                .unwrap();
            results[0].unwrap_i32()
        }

        fn put(&self, address: u32, text: &str) -> (Val, Val) {
            self.memory.write(address, text.as_bytes()).unwrap();
            (int(address), int(text.len() as u32))
        }

        /// Opens a file for reading and writing.
        fn open(&mut self, name: &str, open_flags: u32, fd_flags: u32) -> Result<u32, i32> {
            let (name, length) = self.put(NAME, name);
            let rights = Val::I64((1 << 1) | (1 << 6));
            let result = self.call(
                "path_open",
                &[
                    int(CARD_FD),
                    int(1),
                    name,
                    length,
                    int(open_flags),
                    rights,
                    rights,
                    int(fd_flags),
                    int(RESULT),
                ],
            );
            if result == OK {
                Ok(self.memory.read_u32(RESULT).unwrap())
            } else {
                Err(result)
            }
        }

        fn write(&mut self, fd: u32, text: &str) {
            self.put(DATA, text);
            self.memory.write_u32(LIST, DATA).unwrap();
            self.memory.write_u32(LIST + 4, text.len() as u32).unwrap();
            let arguments = [int(fd), int(LIST), int(1), int(RESULT)];
            assert_eq!(self.call("fd_write", &arguments), OK);
            assert_eq!(self.memory.read_u32(RESULT).unwrap(), text.len() as u32);
        }

        fn read(&mut self, fd: u32) -> String {
            self.memory.write_u32(LIST, DATA).unwrap();
            self.memory.write_u32(LIST + 4, 1000).unwrap();
            let arguments = [int(fd), int(LIST), int(1), int(RESULT)];
            assert_eq!(self.call("fd_read", &arguments), OK);
            let length = self.memory.read_u32(RESULT).unwrap();
            String::from_utf8(self.memory.read(DATA, length as usize).unwrap()).unwrap()
        }

        fn close(&mut self, fd: u32) {
            assert_eq!(self.call("fd_close", &[int(fd)]), OK);
        }

        /// The kind and size that a stat function wrote.
        fn stat(&self) -> (u8, u32) {
            let kind = self.memory.read(DATA + 16, 1).unwrap()[0];
            (kind, self.memory.read_u32(DATA + 32).unwrap())
        }
    }

    fn int(value: u32) -> Val {
        Val::I32(value as i32)
    }

    #[test]
    fn files_are_written_read_and_measured() {
        let card = tempfile::tempdir().unwrap();
        let mut guest = Guest::new(card.path());
        assert_eq!(guest.open("a.yml", 0, 0), Err(Errno::NoEntry as i32));

        let fd = guest.open("a.yml", 1 | 8, 0).unwrap();
        guest.write(fd, "hello");
        assert_eq!(guest.call("fd_filestat_get", &[int(fd), int(DATA)]), OK);
        assert_eq!(guest.stat(), (4, 5));
        let start = [int(fd), Val::I64(1), int(0), int(RESULT)];
        assert_eq!(guest.call("fd_seek", &start), OK);
        assert_eq!(guest.read(fd), "ello");
        guest.close(fd);
        assert_eq!(guest.call("fd_close", &[int(fd)]), Errno::BadFd as i32);

        let fd = guest.open("a.yml", 0, 1).unwrap();
        guest.write(fd, " again");
        guest.close(fd);
        let text = std::fs::read_to_string(card.path().join("a.yml")).unwrap();
        assert_eq!(text, "hello again");

        let fd = guest.open("a.yml", 8, 0).unwrap();
        assert_eq!(guest.read(fd), "");
        guest.close(fd);
    }

    #[test]
    fn folders_are_listed_in_pieces() {
        let card = tempfile::tempdir().unwrap();
        std::fs::create_dir(card.path().join("MODELS")).unwrap();
        for number in 0..20 {
            std::fs::write(card.path().join(format!("MODELS/model{number:02}.yml")), "").unwrap();
        }
        let mut guest = Guest::new(card.path());
        let fd = guest.open("MODELS", 2, 0).unwrap();
        let size = 200;
        let mut names = Vec::new();
        let mut cookie = 0;
        loop {
            let arguments = [int(fd), int(DATA), int(size), Val::I64(cookie), int(RESULT)];
            assert_eq!(guest.call("fd_readdir", &arguments), OK);
            let used = guest.memory.read_u32(RESULT).unwrap() as usize;
            let bytes = guest.memory.read(DATA, used).unwrap();
            let mut rest = &bytes[..];
            // The last entry may be cut off, and is read again.
            while rest.len() >= 24 {
                let length = u32::from_le_bytes(rest[16..20].try_into().unwrap()) as usize;
                if rest.len() < 24 + length {
                    break;
                }
                cookie = i64::from_le_bytes(rest[0..8].try_into().unwrap());
                let name = String::from_utf8(rest[24..24 + length].to_vec()).unwrap();
                names.push((name, rest[20]));
                rest = &rest[24 + length..];
            }
            if used < size as usize {
                break;
            }
        }
        names.sort();
        assert_eq!(names.len(), 22);
        assert_eq!(names[0], (".".into(), 3));
        assert_eq!(names[1], ("..".into(), 3));
        assert_eq!(names[2], ("model00.yml".into(), 4));
        assert_eq!(names[21], ("model19.yml".into(), 4));
    }

    #[test]
    fn folders_and_files_are_created_renamed_and_removed() {
        let card = tempfile::tempdir().unwrap();
        let mut guest = Guest::new(card.path());
        let (name, length) = guest.put(NAME, "LOGS");
        let folder = [int(CARD_FD), name, length];
        assert_eq!(guest.call("path_create_directory", &folder), OK);
        let again = guest.call("path_create_directory", &folder);
        assert_eq!(again, Errno::Exists as i32);
        let stat = [int(CARD_FD), int(1), name, length, int(DATA)];
        assert_eq!(guest.call("path_filestat_get", &stat), OK);
        assert_eq!(guest.stat().0, 3);

        std::fs::write(card.path().join("new.yml"), "new").unwrap();
        std::fs::write(card.path().join("old.yml"), "old").unwrap();
        let (from, from_length) = guest.put(NAME, "new.yml");
        let (to, to_length) = guest.put(OTHER_NAME, "old.yml");
        let rename = [int(CARD_FD), from, from_length, int(CARD_FD), to, to_length];
        assert_eq!(guest.call("path_rename", &rename), OK);
        let text = std::fs::read_to_string(card.path().join("old.yml")).unwrap();
        assert_eq!(text, "new");

        let times = [
            int(CARD_FD),
            int(1),
            to,
            to_length,
            Val::I64(0),
            Val::I64(1_000_000_000),
            int(4),
        ];
        assert_eq!(guest.call("path_filestat_set_times", &times), OK);
        let modified = std::fs::metadata(card.path().join("old.yml"))
            .and_then(|metadata| metadata.modified())
            .unwrap();
        assert_eq!(modified, UNIX_EPOCH + Duration::from_secs(1));

        let file = [int(CARD_FD), to, to_length];
        assert_eq!(guest.call("path_unlink_file", &file), OK);
        let gone = guest.call("path_unlink_file", &file);
        assert_eq!(gone, Errno::NoEntry as i32);
        guest.put(NAME, "LOGS");
        assert_eq!(guest.call("path_remove_directory", &folder), OK);
        assert_eq!(std::fs::read_dir(card.path()).unwrap().count(), 0);
    }

    #[test]
    fn nothing_outside_the_card_can_be_opened() {
        let outside = tempfile::tempdir().unwrap();
        let card = outside.path().join("card");
        std::fs::create_dir(&card).unwrap();
        std::fs::write(outside.path().join("secret"), "").unwrap();
        let mut guest = Guest::new(&card);
        assert!(guest.open("../secret", 0, 0).is_err());
        assert!(guest.open("../new", 1, 0).is_err());
        assert!(!outside.path().join("new").exists());
    }

    #[test]
    fn addresses_outside_the_memory_are_refused() {
        let card = tempfile::tempdir().unwrap();
        let mut guest = Guest::new(card.path());
        let arguments = [int(1), int(u32::MAX - 2), int(1), int(RESULT)];
        assert_eq!(guest.call("fd_write", &arguments), Errno::Fault as i32);
    }
}
