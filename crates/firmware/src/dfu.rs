// SPDX-License-Identifier: GPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2025 rs_dfu contributors
// Adapted from rs-dfu 0.7.4, under the MIT licence in ../LICENSE-rs-dfu.

//! The DFU protocol, as in the [USB specification] and ST's [AN3156] for STM32
//! processors.
//!
//! AN3156 also has commands that unlock the memory or erase all of it at once.
//! They are left out on purpose, because they erase more than the firmware.
//!
//! [USB specification]: https://www.usb.org/sites/default/files/DFU_1.1.pdf
//! [AN3156]: https://www.st.com/resource/en/application_note/an3156-usb-dfu-protocol-used-in-the-stm32-bootloader-stmicroelectronics.pdf

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use crate::error::{Error, Result};
use crate::usb::{Bus, Device};

const DOWNLOAD: u8 = 1;
const UPLOAD: u8 = 2;
const GET_STATUS: u8 = 3;
const CLEAR_STATUS: u8 = 4;
const ABORT: u8 = 6;

const SET_ADDRESS: u8 = 0x21;
const ERASE: u8 = 0x41;

/// The numbers before this one are commands.
const FIRST_BLOCK: u16 = 2;
/// How many blocks to read before setting the address again. The number of a
/// block has only 16 bits.
const BLOCKS_AT_ONCE: usize = 4096;

/// How long a device can take to answer one request.
pub(crate) const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// How long it can take to erase or write one block.
const WORK_LIMIT: Duration = Duration::from_secs(100);
/// A pause for a device that says it is busy, but not for how long.
const SHORT_PAUSE: Duration = Duration::from_millis(1);
/// A pause for a device that refuses to say whether it is busy.
const REFUSED_PAUSE: Duration = Duration::from_millis(10);

/// Why a request failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RequestError {
    /// Nothing came within [`ANSWER_LIMIT`].
    NoAnswer,
    /// The device refused it. Its status says why.
    Refused,
    Gone,
    Other(String),
}

impl From<RequestError> for Error {
    fn from(error: RequestError) -> Error {
        match error {
            RequestError::NoAnswer => Error::NoAnswer,
            RequestError::Refused => Error::Refused("it doesn't accept this request"),
            RequestError::Gone => Error::Gone,
            RequestError::Other(message) => Error::Usb(message),
        }
    }
}

/// Sends requests to the DFU interface of one device.
pub(crate) trait Port: Send {
    fn send(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), RequestError>;
    fn receive(&mut self, request: u8, value: u16, length: u16) -> Result<Vec<u8>, RequestError>;
    /// Chooses one of the device's memories.
    fn select(&mut self, setting: u8) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    /// It got something, and starts to work on it when it is asked for its status.
    Waiting,
    Busy,
    /// Something went wrong, and it waits for [`CLEAR_STATUS`].
    Error,
    Other,
}

struct Status {
    code: u8,
    /// How long it wants to be left alone.
    pause: Duration,
    state: State,
}

pub(crate) struct Dfu {
    bus: Arc<dyn Bus>,
    port: Box<dyn Port>,
    /// How many bytes it takes at once.
    piece: u16,
    /// How long to wait for work that the device is doing.
    limit: Duration,
    /// Whether to leave it alone for as long as it wants while it works.
    is_patient: bool,
    /// The pauses that it wanted, all together.
    wanted: Duration,
}

impl Dfu {
    /// Connects to the first memory of a device, and ends whatever that was doing.
    pub fn connect(bus: Arc<dyn Bus>, device: &Device) -> Result<Dfu> {
        let mut dfu = Dfu {
            port: bus.open(device)?,
            bus,
            // Not every device says it. This is what AN3156 has as the most.
            piece: if device.piece == 0 {
                2048
            } else {
                device.piece
            },
            // It has nothing to do yet, so it should answer at once.
            limit: ANSWER_LIMIT,
            is_patient: false,
            wanted: Duration::ZERO,
        };
        dfu.port.select(device.setting)?;
        dfu.make_idle()?;
        dfu.limit = WORK_LIMIT;
        Ok(dfu)
    }

    /// How many bytes it takes at once.
    pub fn piece(&self) -> usize {
        self.piece.into()
    }

    fn status(&mut self) -> Result<Status, RequestError> {
        let answer = self.port.receive(GET_STATUS, 0, 6)?;
        let [code, first, second, third, state, _] = answer[..] else {
            return Err(RequestError::Other("the radio's status is damaged".into()));
        };
        Ok(Status {
            code,
            pause: Duration::from_millis(u32::from_le_bytes([first, second, third, 0]).into()),
            state: match state {
                2 => State::Idle,
                3 => State::Waiting,
                4 => State::Busy,
                10 => State::Error,
                _ => State::Other,
            },
        })
    }

    /// Leaves the device alone from now on for as long as it wants while it works.
    pub fn slow_down(&mut self) {
        self.is_patient = true;
    }

    pub fn is_patient(&self) -> bool {
        self.is_patient
    }

    /// The pauses that the device wanted since this was last asked.
    pub fn take_wanted(&mut self) -> Duration {
        std::mem::take(&mut self.wanted)
    }

    /// Waits until the device has done what it was asked to do.
    ///
    /// Processors want longer pauses than they need. An STM32F407 was seen to want
    /// 64 ms even after it got an address, for which it has nothing to do. For all
    /// of a firmware that is most of the time that writing takes. So this asks again
    /// at once, like rs-dfu. The standard lets a device give up its work then, so
    /// whoever calls this has to [slow down](Self::slow_down) after that and try
    /// again.
    fn finish(&mut self) -> Result<Status> {
        let start = self.bus.now();
        let mut wanted = None;
        // A computer can say this at once if the device is gone.
        let mut unanswered = Duration::ZERO;
        while (self.bus.now() - start).max(unanswered) < self.limit {
            match self.status() {
                Ok(status) if matches!(status.state, State::Busy | State::Waiting) => {
                    if wanted.is_none() {
                        self.wanted += *wanted.insert(status.pause);
                    }
                    if self.is_patient {
                        self.bus.pause(status.pause.clamp(SHORT_PAUSE, self.limit));
                    }
                }
                Ok(status) => return Ok(status),
                // Some devices don't answer while they work. Asking early only makes
                // that take longer.
                Err(RequestError::NoAnswer) => {
                    unanswered += ANSWER_LIMIT;
                    self.slow_down();
                }
                Err(RequestError::Refused) => self.bus.pause(REFUSED_PAUSE),
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::NoAnswer)
    }

    /// Like [`finish`](Self::finish), but a problem that the device reports is an
    /// error. The device is ready for other requests after it.
    fn succeed(&mut self) -> Result<()> {
        let status = self.finish()?;
        if status.code == 0 && status.state != State::Error {
            return Ok(());
        }
        self.port.send(CLEAR_STATUS, 0, &[])?;
        Err(problem(status.code))
    }

    fn make_idle(&mut self) -> Result<()> {
        for _ in 0..4 {
            let status = self.finish()?;
            if status.code != 0 || status.state == State::Error {
                self.port.send(CLEAR_STATUS, 0, &[])?;
            } else if status.state == State::Idle {
                return Ok(());
            } else {
                match self.port.send(ABORT, 0, &[]) {
                    // Its status says what to do next.
                    Ok(()) | Err(RequestError::Refused) => (),
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Err(Error::Refused("it doesn't get ready"))
    }

    fn download(&mut self, block: u16, data: &[u8]) -> Result<()> {
        match self.port.send(DOWNLOAD, block, data) {
            Ok(()) => self.succeed(),
            Err(error) => Err(self.reason(error)),
        }
    }

    /// Finds out why a request was refused.
    fn reason(&mut self, error: RequestError) -> Error {
        match error {
            RequestError::Refused => match self.succeed() {
                Ok(()) => error.into(),
                Err(reason) => reason,
            },
            error => error.into(),
        }
    }

    fn command(&mut self, command: u8, address: u32) -> Result<()> {
        let [a, b, c, d] = address.to_le_bytes();
        self.do_harmless(|dfu| dfu.download(0, &[command, a, b, c, d]))
    }

    /// Does something that can be done twice. If the device refuses it, this tries
    /// once more with the pauses that the device wants.
    fn do_harmless(&mut self, work: impl Fn(&mut Dfu) -> Result<()>) -> Result<()> {
        let was_patient = self.is_patient;
        match work(self) {
            Err(Error::Refused(_)) if !was_patient => {
                self.slow_down();
                work(self)
            }
            result => result,
        }
    }

    /// Erases the block of memory that starts at this address.
    pub fn erase(&mut self, address: u32) -> Result<()> {
        self.command(ERASE, address)
    }

    /// Writes to memory that is erased up to `end`. Calls `step` with the number
    /// of bytes after each piece. If this fails, the memory has to be erased again,
    /// because some can't be written twice.
    pub fn write(
        &mut self,
        address: u32,
        bytes: &[u8],
        end: u32,
        step: &mut dyn FnMut(usize) -> Result<()>,
    ) -> Result<()> {
        let piece = usize::from(self.piece);
        let mut address = address;
        for bytes in bytes.chunks(piece) {
            // Always the first block, because devices don't agree on how the
            // address of others follows from the length of a shorter one.
            self.command(SET_ADDRESS, address)?;
            if bytes.len() == piece {
                self.download(FIRST_BLOCK, bytes)?;
            } else {
                // Some memory takes only whole groups of bytes. This is how the
                // rest looks when it is erased.
                let mut filled = bytes.to_vec();
                filled.resize(piece.min((end - address) as usize), 0xff);
                self.download(FIRST_BLOCK, &filled)?;
            }
            address += bytes.len() as u32;
            step(bytes.len())?;
        }
        Ok(())
    }

    /// Writes to the working memory, which is lost when the radio is off.
    pub fn write_message(&mut self, address: u32, bytes: &[u8]) -> Result<()> {
        self.do_harmless(|dfu| {
            dfu.command(SET_ADDRESS, address)?;
            dfu.download(FIRST_BLOCK, bytes)
        })
    }

    /// Calls `step` with each piece. If that fails, so does this.
    pub fn read(
        &mut self,
        place: Range<u32>,
        step: &mut dyn FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        let result = self.read_pieces(place, step);
        // Reading is no long work, so it won't answer any more.
        if let Err(Error::NoAnswer) = result {
            return result;
        }
        // The device waits for the next piece otherwise.
        let idle = self.make_idle();
        result.and(idle)
    }

    fn read_pieces(
        &mut self,
        place: Range<u32>,
        step: &mut dyn FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        let mut block = 0;
        let mut address = place.start;
        while address < place.end {
            let length = (place.end - address).min(self.piece.into()) as u16;
            // Devices also don't agree on the address of a shorter last block.
            if block == BLOCKS_AT_ONCE || length < self.piece {
                block = 0;
            }
            if block == 0 {
                // It takes the address only before or after reading, and reads only
                // after it is done with the address.
                self.make_idle()?;
                self.command(SET_ADDRESS, address)?;
                self.make_idle()?;
            }
            let number = FIRST_BLOCK + block as u16;
            let piece = match self.port.receive(UPLOAD, number, length) {
                Ok(piece) => piece,
                Err(error) => return Err(self.reason(error)),
            };
            if piece.len() != usize::from(length) {
                return Err(Error::Refused("it sent fewer bytes than it should"));
            }
            step(&piece)?;
            address += u32::from(length);
            block += 1;
        }
        Ok(())
    }

    /// Leaves DFU mode and starts the program at this address. The device goes
    /// away while it does this, so this fails only if its status says why.
    pub fn start(&mut self, address: u32) -> Result<()> {
        self.command(SET_ADDRESS, address)?;
        if self.port.send(DOWNLOAD, 0, &[]).is_ok()
            && let Ok(status) = self.status()
            && (status.code != 0 || status.state == State::Error)
        {
            self.port.send(CLEAR_STATUS, 0, &[])?;
            return Err(problem(status.code));
        }
        Ok(())
    }
}

/// The codes of the DFU standard, with what AN3156 says that they mean.
fn problem(code: u8) -> Error {
    Error::Refused(match code {
        0x01 => "it can't use this address",
        0x02 => "it doesn't accept this file",
        0x03 => "it couldn't write",
        0x04 => "it couldn't erase",
        0x05 => "the memory isn't erased",
        0x06 => "writing went wrong",
        0x07 => "what it wrote is wrong",
        0x08 => "the address is out of range",
        0x09 => "the firmware is incomplete",
        0x0a => "its firmware is damaged",
        0x0b => return Error::Locked,
        0x0c => "the USB connection was reset",
        0x0d => "it lost power",
        0x0f => "it got a request that it didn't expect",
        _ => "it doesn't say which",
    })
}
