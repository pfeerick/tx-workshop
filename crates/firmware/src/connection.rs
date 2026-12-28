// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads and writes the memory of a device in DFU mode.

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
    /// Whether something in the radio's lasting memory was changed.
    pub is_changed: bool,
}

impl Connection {
    pub fn open(bus: Arc<dyn Bus>, device: Device) -> Result<Connection> {
        if let Some(problem) = device.problem {
            return Err(problem);
        }
        let memory = device.memory.clone().ok_or(Error::NotARadio)?;
        let half = half(&memory).ok_or(Error::NotARadio)?;
        let mut dfu = Dfu::new(bus.open(&device)?, device.piece);
        dfu.select(device.setting)?;
        Ok(Connection {
            bus,
            device,
            memory,
            half,
            dfu,
            is_changed: false,
        })
    }

    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    pub fn half(&self) -> Half {
        self.half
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

    pub fn read(&mut self, place: Range<u32>, progress: OnProgress) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(place.len());
        let mut report = Report::new(Stage::Reading, place.len(), true, progress)?;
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
    /// This is only safe with firmware for this radio.
    pub fn write(&mut self, address: u32, bytes: &[u8], progress: OnProgress) -> Result<()> {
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

        let mut report = Report::new(Stage::Comparing, bytes.len(), can_stop, progress)?;
        let mut to_write = Vec::new();
        for block in blocks {
            let new = bytes_for(&block);
            let place = block.start..block.start + new.len() as u32;
            let mut rest = new;
            let mut is_same = true;
            self.read_pieces(place, &mut |piece| {
                let (expected, after) = rest.split_at(piece.len());
                is_same &= piece == expected;
                rest = after;
                report.add(piece.len())
            })?;
            if !is_same {
                to_write.push((block, new));
            }
        }
        if to_write.is_empty() {
            return Ok(());
        }

        let total = to_write.iter().map(|(block, _)| block.len()).sum();
        let mut report = Report::new(Stage::Erasing, total, can_stop, progress)?;
        // From here on, stopping would leave the radio without working firmware.
        report.can_stop = false;
        for (block, _) in &to_write {
            self.is_changed = true;
            self.dfu.erase(block.start)?;
            report.add(block.len())?;
        }

        let total = to_write.iter().map(|(_, new)| new.len()).sum();
        let mut report = Report::new(Stage::Writing, total, false, progress)?;
        for (block, new) in &to_write {
            self.dfu.write(block.start, new, block.end, &mut |length| {
                report.add(length)
            })?;
        }

        let mut report = Report::new(Stage::Checking, bytes.len(), false, progress)?;
        let mut done = 0;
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
    pub fn go_to_other_half(
        &mut self,
        message: &[u8],
        place: u32,
        start: u32,
        progress: OnProgress,
    ) -> Result<()> {
        let can_stop = !self.is_changed;
        let limit = RETURN_LIMIT.as_millis() as usize;
        let mut report = Report::new(Stage::Restarting, limit, can_stop, progress)?;
        report.can_stop = false;
        self.dfu.write_message(place, message)?;
        self.dfu.start(start)?;
        let mut problem = Error::DidNotReturn;
        for _ in 0..RETURN_LIMIT.as_millis() / LOOK_AGAIN.as_millis() {
            self.bus.pause(LOOK_AGAIN);
            report.add(LOOK_AGAIN.as_millis() as usize)?;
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
                None => (),
                Some(_) if !devices.is_empty() => problem = Error::SeveralDevices,
                Some(device) => match Connection::open(self.bus.clone(), device) {
                    Ok(connection) => {
                        let is_changed = self.is_changed;
                        *self = connection;
                        self.is_changed = is_changed;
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
