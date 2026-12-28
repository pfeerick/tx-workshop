// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads and writes the memory of a device in DFU mode.

use std::fmt;
use std::ops::{ControlFlow, Range};
use std::sync::Arc;
use std::time::Duration;

use crate::dfu::Dfu;
use crate::error::{Error, Result};
use crate::memory::Memory;
use crate::usb::{Bus, Device};

/// How long a radio can take to come back after it restarted.
const RETURN_LIMIT: Duration = Duration::from_secs(30);
const LOOK_AGAIN: Duration = Duration::from_millis(200);

/// The names of the only memories that this library uses.
const INTERNAL_MEMORY: &str = "Internal Flash";
const EXTERNAL_MEMORY: &str = "External Flash";

/// What is happening. A stage can come more than once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Reading,
    /// Finding out what differs, because only that is written.
    Comparing,
    Erasing,
    Writing,
    /// Reading everything back.
    Checking,
    /// Waiting for the radio to come back for the other half of its firmware.
    Restarting,
}

/// How far a stage is, in bytes, or for [`Stage::Restarting`] in milliseconds of
/// the longest time that it can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
    /// Whether stopping now leaves the radio as it was. Later, only going on to the
    /// end leaves it with working firmware.
    pub can_stop: bool,
}

/// How long a stage took. This shows what makes writing slow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub stage: Stage,
    /// How much it had to do. 0 for [`Stage::Restarting`].
    pub bytes: u64,
    pub time: Duration,
    /// The pauses that the radio wanted between requests. They are left out if it can
    /// do without them.
    pub wanted: Duration,
}

/// Like "Writing 552 KB: 8.2 s (the radio asked for 34.6 s of pauses)".
impl fmt::Display for Timing {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:?}", self.stage)?;
        if self.bytes > 0 {
            write!(f, " {:.0} KB", self.bytes as f64 / 1000.0)?;
        }
        write!(f, ": {:.1} s", self.time.as_secs_f64())?;
        if !self.wanted.is_zero() {
            let wanted = self.wanted.as_secs_f64();
            write!(f, " (the radio asked for {wanted:.1} s of pauses)")?;
        }
        Ok(())
    }
}

/// Called often. `Break` stops the work if [`Progress::can_stop`].
pub type OnProgress<'a> = &'a mut dyn FnMut(Progress) -> ControlFlow<()>;

/// For [`OnProgress`] when nobody wants to know.
pub(crate) fn quietly(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Which half of its memory a radio shows in DFU mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Half {
    /// The processor's own DFU mode, with the bootloader.
    Internal,
    /// EdgeTX's DFU mode, with the separate memory chip.
    External,
}

fn half(memory: &Memory) -> Option<Half> {
    match &memory.name[..] {
        INTERNAL_MEMORY => Some(Half::Internal),
        EXTERNAL_MEMORY => Some(Half::External),
        _ => None,
    }
}

/// An open connection to the first memory of a device. Other programs can't use
/// the device meanwhile.
pub(crate) struct Connection {
    bus: Arc<dyn Bus>,
    device: Device,
    memory: Memory,
    half: Half,
    dfu: Dfu,
    /// The stages since the last [`start_timing`](Self::start_timing).
    timings: Vec<Timing>,
    /// Up to when they are complete.
    timed: Duration,
    /// Whether something in the radio's lasting memory was changed.
    pub is_changed: bool,
    /// Whether to write everything without reading first what is there.
    writes_blindly: bool,
}

impl Connection {
    pub fn open(bus: Arc<dyn Bus>, device: Device) -> Result<Connection> {
        if let Some(problem) = device.problem {
            return Err(problem);
        }
        let memory = device.memory.clone().ok_or(Error::NotARadio)?;
        let half = half(&memory).ok_or(Error::NotARadio)?;
        let dfu = Dfu::connect(bus.clone(), &device)?;
        Ok(Connection {
            timings: Vec::new(),
            timed: bus.now(),
            bus,
            device,
            memory,
            half,
            dfu,
            is_changed: false,
            writes_blindly: false,
        })
    }

    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    pub fn half(&self) -> Half {
        self.half
    }

    pub fn writes_blindly(&self) -> bool {
        self.writes_blindly
    }

    /// Writes everything without reading first what is there, and with all the pauses
    /// that the radio wants. This is for one that can't be written in the usual way.
    pub fn write_blindly(&mut self) {
        self.writes_blindly = true;
        self.dfu.slow_down();
    }

    pub fn start_timing(&mut self) {
        self.end_stage();
        self.timings.clear();
    }

    pub fn timings(&self) -> &[Timing] {
        &self.timings
    }

    /// Notes how long the last stage took.
    pub fn end_stage(&mut self) {
        let (now, wanted) = (self.bus.now(), self.dfu.take_wanted());
        if let Some(last) = self.timings.last_mut() {
            last.time += now - self.timed;
            last.wanted += wanted;
        }
        self.timed = now;
    }

    /// Notes when a stage begins, and reports it.
    fn begin<'a, 'b>(
        &mut self,
        stage: Stage,
        total: usize,
        can_stop: bool,
        progress: &'a mut (dyn FnMut(Progress) -> ControlFlow<()> + 'b),
    ) -> Result<Report<'a, 'b>> {
        self.end_stage();
        let bytes = if stage == Stage::Restarting {
            0
        } else {
            total as u64
        };
        match self.timings.last_mut() {
            Some(last) if last.stage == stage => last.bytes += bytes,
            _ => self.timings.push(Timing {
                stage,
                bytes,
                time: Duration::ZERO,
                wanted: Duration::ZERO,
            }),
        }
        Report::new(stage, total, can_stop, progress)
    }

    /// Calls `step` with each piece of a place.
    fn read_pieces(
        &mut self,
        place: Range<u32>,
        step: &mut dyn FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        if !self.device.can_read || !self.memory.can_read(&place) {
            return Err(Error::CannotRead);
        }
        self.dfu.read(place, step)
    }

    /// Calls `step` with each piece and where it starts in the place. It can get the
    /// same piece twice, because this tries again if the device refuses.
    ///
    /// `false` if it refuses again. Some memory can't be read any more after it lost
    /// power while it was written. Erasing it repairs that.
    fn read_if_sound(
        &mut self,
        place: Range<u32>,
        step: &mut dyn FnMut(usize, &[u8]) -> Result<()>,
    ) -> Result<bool> {
        for _ in 0..2 {
            let mut start = 0;
            let result = self.read_pieces(place.clone(), &mut |piece| {
                step(start, piece)?;
                start += piece.len();
                Ok(())
            });
            match result {
                Err(Error::Refused(_)) => (),
                result => return result.map(|()| true),
            }
        }
        Ok(false)
    }

    /// Reads a small place. `None` if the memory there is damaged.
    pub fn read_sound(&mut self, place: Range<u32>) -> Result<Option<Vec<u8>>> {
        let mut bytes = vec![0; place.len()];
        let is_sound = self.read_if_sound(place, &mut |start, piece| {
            bytes[start..start + piece.len()].copy_from_slice(piece);
            Ok(())
        })?;
        Ok(is_sound.then_some(bytes))
    }

    pub fn read(&mut self, place: Range<u32>, progress: OnProgress) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(place.len());
        let mut report = self.begin(Stage::Reading, place.len(), true, progress)?;
        self.read_pieces(place, &mut |piece| {
            bytes.extend_from_slice(piece);
            report.add(piece.len())
        })?;
        Ok(bytes)
    }

    /// Writes bytes to a place that starts with a block of its own, and reads them
    /// back. Leaves out the blocks that already have them, such as an unchanged
    /// bootloader.
    ///
    /// `start` is where the firmware begins, without a bootloader before it. As long
    /// as anything is unfinished, nothing is there, so the radio doesn't run a part
    /// of its firmware, and a copy of that can't be mistaken for a complete one.
    ///
    /// Memory after the bytes stays as it is up to `end`, or is erased if
    /// it [writes blindly](Self::write_blindly).
    ///
    /// This is only safe with firmware for this radio.
    pub fn write(
        &mut self,
        address: u32,
        bytes: &[u8],
        start: Option<u32>,
        end: u32,
        progress: OnProgress,
    ) -> Result<()> {
        let place = address..address + bytes.len() as u32;
        let blocks = self.memory.to_erase(&place).ok_or(Error::CannotWrite)?;
        if !self.device.can_write || blocks.first().is_none_or(|first| first.start != address) {
            return Err(Error::CannotWrite);
        }
        // Without this, nothing could be compared, and nothing checked in the end.
        if !self.device.can_read || !self.memory.can_read(&place) {
            return Err(Error::CannotRead);
        }
        let bytes_for = |place: &Range<u32>| {
            let (start, end) = (place.start - address, place.end - address);
            &bytes[start as usize..bytes.len().min(end as usize)]
        };
        let can_stop = !self.is_changed;

        let mut report = self.begin(Stage::Comparing, bytes.len(), can_stop, progress)?;
        let mut to_write = Vec::new();
        let mut unchanged_start = None;
        let after = blocks.last().map_or(end, |last| last.end)..end;
        for block in blocks {
            let new = bytes_for(&block);
            let place = block.start..block.start + new.len() as u32;
            let mut is_same = true;
            let mut reported = 0;
            let is_sound = !self.writes_blindly
                && self.read_if_sound(place, &mut |start, piece| {
                    let end = start + piece.len();
                    is_same &= piece == &new[start..end];
                    let more = end.saturating_sub(reported);
                    reported += more;
                    report.add(more)
                })?;
            report.add(new.len() - reported)?;
            if !(is_sound && is_same) {
                to_write.push((block, new));
            } else if Some(block.start) == start {
                unchanged_start = Some((block, new));
            }
        }
        if to_write.is_empty() {
            return Ok(());
        }
        to_write.extend(unchanged_start);
        // The start goes first, and comes back last.
        to_write.sort_by_key(|(block, _)| Some(block.start) != start);
        let mut to_erase: Vec<_> = to_write.iter().map(|(block, _)| block.clone()).collect();
        if self.writes_blindly && !after.is_empty() {
            to_erase.extend(self.memory.to_erase(&after).unwrap_or_default());
        }

        let change = Change {
            address,
            bytes,
            start,
            to_erase,
            to_write,
        };
        let was_patient = self.dfu.is_patient();
        match self.make(&change, progress) {
            // This can be because the radio needs the pauses that it wants after all.
            // It costs nothing to try, because its firmware is gone anyway.
            Err(Error::Refused(_) | Error::Differs(_)) if !was_patient => {
                self.dfu.slow_down();
                self.make(&change, progress)
            }
            result => result,
        }
    }

    /// Erases, writes and checks.
    fn make(&mut self, change: &Change, progress: OnProgress) -> Result<()> {
        let &Change {
            address,
            bytes,
            start,
            ref to_erase,
            ref to_write,
        } = change;
        let total = to_erase.iter().map(|block| block.len()).sum();
        let can_stop = !self.is_changed;
        let mut report = self.begin(Stage::Erasing, total, can_stop, progress)?;
        // From here on, stopping would leave the radio without working firmware.
        report.can_stop = false;
        let was_changed = self.is_changed;
        for (index, block) in to_erase.iter().enumerate() {
            self.is_changed = true;
            if let Err(error) = self.dfu.erase(block.start) {
                // Then it never erases anything.
                if index == 0 && error == Error::Locked {
                    self.is_changed = was_changed;
                }
                return Err(error);
            }
            report.add(block.len())?;
        }

        let total = to_write.iter().map(|(_, new)| new.len()).sum();
        let mut report = self.begin(Stage::Writing, total, false, progress)?;
        let mut last = None;
        for (block, new) in to_write {
            let is_start = Some(block.start) == start;
            let later = if is_start {
                self.dfu.piece().min(new.len())
            } else {
                0
            };
            let (first, rest) = new.split_at(later);
            last = last.or(is_start.then_some((block, first)));
            let step = &mut |length| report.add(length);
            (self.dfu).write(block.start + later as u32, rest, block.end, step)?;
        }
        if let Some((block, first)) = last {
            let step = &mut |length| report.add(length);
            self.dfu.write(block.start, first, block.end, step)?;
        }

        let mut report = self.begin(Stage::Checking, bytes.len(), false, progress)?;
        let mut done = 0;
        let place = address..address + bytes.len() as u32;
        self.read_pieces(place, &mut |piece| {
            let expected = &bytes[done..done + piece.len()];
            if let Some(index) = (0..piece.len()).find(|i| piece[*i] != expected[*i]) {
                return Err(Error::Differs(address + (done + index) as u32));
            }
            done += piece.len();
            report.add(piece.len())
        })
    }

    /// Leaves a message in the radio's working memory and starts its bootloader,
    /// which then lets the other half of the memory be used. Connects to that.
    ///
    /// How long this can take is limited, but nobody can stop it.
    pub fn go_to_other_half(
        &mut self,
        message: &[u8],
        place: u32,
        start: u32,
        progress: OnProgress,
    ) -> Result<()> {
        let can_stop = !self.is_changed;
        let limit = RETURN_LIMIT.as_millis() as usize;
        let mut report = self.begin(Stage::Restarting, limit, can_stop, progress)?;
        report.can_stop = false;
        self.dfu.write_message(place, message)?;
        self.dfu.start(start)?;
        let mut problem = Error::DidNotReturn;
        let begin = self.bus.now();
        let mut reported = Duration::ZERO;
        while reported < RETURN_LIMIT {
            self.bus.pause(LOOK_AGAIN);
            let waited = (self.bus.now() - begin).min(RETURN_LIMIT);
            report.add((waited - reported).as_millis() as usize)?;
            reported = waited;
            let mut devices = match self.bus.devices() {
                Ok(devices) => devices,
                Err(error) => {
                    problem = error;
                    continue;
                }
            };
            // The radio can still be there from before for a moment. The computer can
            // also need a moment until it knows the new one's memory.
            devices.retain(|device| {
                let half = device.memory.as_ref().and_then(half);
                half == Some(Half::External) || (half.is_none() && device.problem.is_some())
            });
            match devices.pop() {
                None => problem = Error::DidNotReturn,
                Some(_) if !devices.is_empty() => problem = Error::SeveralDevices,
                Some(device) => match Connection::open(self.bus.clone(), device) {
                    Ok(mut connection) => {
                        self.end_stage();
                        if self.dfu.is_patient() {
                            connection.dfu.slow_down();
                        }
                        *self = Connection {
                            timings: std::mem::take(&mut self.timings),
                            timed: self.timed,
                            is_changed: self.is_changed,
                            writes_blindly: self.writes_blindly,
                            ..connection
                        };
                        return Ok(());
                    }
                    Err(error) => problem = error,
                },
            }
        }
        Err(problem)
    }

    /// Leaves DFU mode and starts what is at this address.
    pub fn start(&mut self, address: u32) -> Result<()> {
        self.dfu.start(address)
    }
}

/// What [`Connection::write`] found out that it has to do.
struct Change<'a> {
    address: u32,
    bytes: &'a [u8],
    start: Option<u32>,
    to_erase: Vec<Range<u32>>,
    /// Blocks of memory, and what goes into them. The start is the first.
    to_write: Vec<(Range<u32>, &'a [u8])>,
}

/// Tells how far a stage is.
pub(crate) struct Report<'a, 'b> {
    progress: &'a mut (dyn FnMut(Progress) -> ControlFlow<()> + 'b),
    stage: Stage,
    done: usize,
    total: usize,
    pub can_stop: bool,
}

impl<'a, 'b> Report<'a, 'b> {
    pub fn new(
        stage: Stage,
        total: usize,
        can_stop: bool,
        progress: &'a mut (dyn FnMut(Progress) -> ControlFlow<()> + 'b),
    ) -> Result<Report<'a, 'b>> {
        let mut report = Report {
            progress,
            stage,
            done: 0,
            total,
            can_stop,
        };
        report.add(0)?;
        Ok(report)
    }

    pub fn add(&mut self, done: usize) -> Result<()> {
        self.done += done;
        let answer = (self.progress)(Progress {
            stage: self.stage,
            done: self.done as u64,
            total: self.total as u64,
            can_stop: self.can_stop,
        });
        match answer {
            ControlFlow::Break(()) if self.can_stop => Err(Error::Cancelled),
            _ => Ok(()),
        }
    }
}
