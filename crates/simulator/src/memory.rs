// SPDX-License-Identifier: GPL-3.0-or-later

//! Access to the module's memory, which all of its threads share.

use std::sync::atomic::{AtomicU8, Ordering};

use wasmtime::SharedMemory;

/// An address outside the module's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutOfBounds;

impl From<OutOfBounds> for wasmtime::Error {
    fn from(_: OutOfBounds) -> Self {
        wasmtime::Error::msg("the module passed an address outside its memory")
    }
}

#[derive(Clone)]
pub struct GuestMemory(pub SharedMemory);

impl GuestMemory {
    fn cells(&self, address: u32, length: usize) -> Result<&[AtomicU8], OutOfBounds> {
        let start = address as usize;
        let end = start.checked_add(length).ok_or(OutOfBounds)?;
        let cells = self.0.data().get(start..end).ok_or(OutOfBounds)?;
        // SAFETY: AtomicU8 has the size, alignment and interior mutability of
        // UnsafeCell<u8>. Going through atomics keeps the host's side free of
        // data races while the module's threads run.
        Ok(unsafe { std::slice::from_raw_parts(cells.as_ptr().cast(), cells.len()) })
    }

    pub fn read_into(&self, address: u32, buffer: &mut [u8]) -> Result<(), OutOfBounds> {
        let cells = self.cells(address, buffer.len())?;
        for (byte, cell) in buffer.iter_mut().zip(cells) {
            *byte = cell.load(Ordering::Relaxed);
        }
        Ok(())
    }

    pub fn read(&self, address: u32, length: usize) -> Result<Vec<u8>, OutOfBounds> {
        // Check before allocating: the module chooses the length.
        self.cells(address, length)?;
        let mut buffer = vec![0; length];
        self.read_into(address, &mut buffer)?;
        Ok(buffer)
    }

    pub fn write(&self, address: u32, bytes: &[u8]) -> Result<(), OutOfBounds> {
        let cells = self.cells(address, bytes.len())?;
        for (byte, cell) in bytes.iter().zip(cells) {
            cell.store(*byte, Ordering::Relaxed);
        }
        Ok(())
    }

    pub fn read_u32(&self, address: u32) -> Result<u32, OutOfBounds> {
        let mut bytes = [0; 4];
        self.read_into(address, &mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    pub fn write_u32(&self, address: u32, value: u32) -> Result<(), OutOfBounds> {
        self.write(address, &value.to_le_bytes())
    }

    pub fn write_u64(&self, address: u32, value: u64) -> Result<(), OutOfBounds> {
        self.write(address, &value.to_le_bytes())
    }

    /// Reads text up to its zero byte, or up to `limit` bytes.
    pub fn read_text(&self, address: u32, limit: usize) -> Result<String, OutOfBounds> {
        let available = self.0.data().len().saturating_sub(address as usize);
        let cells = self.cells(address, available.min(limit))?;
        let bytes: Vec<u8> = cells
            .iter()
            .map(|cell| cell.load(Ordering::Relaxed))
            .take_while(|byte| *byte != 0)
            .collect();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Wakes every thread that waits on any address, so that it can notice
    /// that it has to end.
    pub fn wake_all(&self) {
        for address in (0..self.0.data().len() as u64).step_by(4) {
            let _ = self.0.atomic_notify(address, u32::MAX);
        }
    }
}
