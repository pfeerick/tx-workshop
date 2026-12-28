// SPDX-License-Identifier: GPL-3.0-or-later

//! A stand-in for a radio in DFU mode. It follows ST's AN3156 strictly, so a
//! request at the wrong time fails like it would there.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::connection::Stage;
use crate::dfu::{Port, RequestError};
use crate::error::{Error, Result};
use crate::memory::Memory;
use crate::radio::{EXTERNAL, INTERNAL};
use crate::usb::{Bus, Device};

pub const F4: &str = "@Internal Flash  /0x08000000/04*016Kg,01*064Kg,07*128Kg";
pub const F4_LARGE: &str = "@Internal Flash  \
    /0x08000000/04*016Kg,01*064Kg,07*128Kg,04*016Kg,01*064Kg,07*128Kg";
pub const H7: &str = "@Internal Flash   /0x08000000/16*128Kg";
pub const EXTERNAL_TEXT: &str = "@External Flash   /0x90000000/128*064Kg";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle = 2,
    DownloadSync = 3,
    Busy = 4,
    DownloadIdle = 5,
    ManifestSync = 6,
    UploadIdle = 9,
    Error = 10,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The processor's own DFU mode.
    Processor,
    /// EdgeTX's DFU mode for the separate memory chip.
    EdgeTx,
    /// Off USB until the clock says so. Then it is in this mode.
    Away {
        until: Duration,
        external: bool,
    },
    /// It runs its firmware.
    Runs,
    Unplugged,
}

/// What the radio does when it is asked for its status while it works, or before
/// the pause that it wanted is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Early {
    /// Answers when it is done.
    Waits,
    /// Says that it is still busy.
    IsBusy,
    /// Refuses, and goes on working.
    Refuses,
    /// Doesn't answer, and goes on working.
    IsSilent,
    /// Refuses, and gives up its work. The DFU standard has it like this.
    GivesUp,
    /// Stops writing half-way, but says that it is done.
    Spoils,
    /// Does the same, and says so after the next command.
    SpoilsAndSaysSoLater,
    /// Leaves USB if it writes.
    Leaves,
}

const WORKING_MEMORY: Range<u32> = 0x2000_0000..0x2002_0000;

/// How long any request takes.
const REQUEST: Duration = Duration::from_millis(1);
/// What the radio wants for an address and for writing. An STM32F407 was seen to
/// want this.
pub const PAUSE: Duration = Duration::from_millis(64);
/// What it wants for erasing.
const LONG_PAUSE: Duration = Duration::from_millis(1500);

enum Work {
    SetAddress(u32),
    Erase(u32),
    Write(u32, Vec<u8>),
    Leave,
}

impl Work {
    /// How long it takes, and how long a pause the radio wants for it.
    fn times(&self) -> (Duration, Duration) {
        match self {
            Work::Erase(_) => (Duration::from_millis(800), LONG_PAUSE),
            Work::Write(..) => (Duration::from_millis(10), PAUSE),
            _ => (Duration::ZERO, PAUSE),
        }
    }
}

/// Everything about the radio. The tests change it to make things go wrong.
pub struct Radio {
    pub text: String,
    pub internal: Vec<u8>,
    pub external: Vec<u8>,
    pub mode: Mode,
    pub piece: u16,
    /// The processor refuses to read, write and erase.
    pub is_locked: bool,
    pub early: Early,
    /// Gives up its work also if it is asked only while it writes here.
    pub gives_up_at: Option<u32>,
    /// It never gets done with erasing.
    pub erases_forever: bool,
    /// Keeps its old value whatever is written.
    pub bad_cell: Option<u32>,
    /// The cable comes out at this request, counted from 0.
    pub unplug_at: Option<usize>,
    /// The cable comes out while it erases or writes at this address.
    pub unplug_while: Option<(Stage, u32)>,
    /// It refuses this one request, counted from 0, and is fine afterwards.
    pub refuse_at: Option<usize>,
    /// Memory that loses power while it is erased or written can't be read any more
    /// until it is erased.
    pub loses_power_badly: bool,
    /// What the radio does when such memory is read. It then does nothing else
    /// until it is started again.
    pub hangs: Option<RequestError>,
    is_stuck: bool,
    unreadable: Vec<Range<u32>>,
    /// Never comes back after a restart.
    pub stays_away: bool,
    /// Comes back, but never gets ready.
    pub never_ready: bool,
    pub problem: Option<Error>,
    /// Other devices in DFU mode.
    pub others: usize,

    pub requests: usize,
    /// The first address of each erased block.
    pub erased: Vec<u32>,
    pub clock: Duration,
    working: HashMap<u32, u8>,
    connections: usize,
    state: State,
    status: u8,
    address: u32,
    work: Option<Work>,
    /// When it has done its work, and when the pause that it wanted is over.
    done_at: Duration,
    ready_at: Duration,
    /// Something went wrong that it didn't say yet.
    is_spoiled: bool,
}

impl Radio {
    fn set_error(&mut self, status: u8) {
        self.state = State::Error;
        self.status = status;
        self.work = None;
    }

    fn is_external(&self) -> bool {
        self.mode == Mode::EdgeTx
    }

    /// The memory at a place, if it has some there.
    fn memory(&mut self, place: &Range<u32>) -> Option<&mut [u8]> {
        let (start, bytes) = match self.is_external() {
            true => (EXTERNAL, &mut self.external),
            false => (INTERNAL, &mut self.internal),
        };
        let first = place.start.checked_sub(start)? as usize;
        bytes.get_mut(first..first + place.len())
    }

    fn text(&self) -> &str {
        match self.is_external() {
            true => EXTERNAL_TEXT,
            false => &self.text,
        }
    }

    fn block(&self, address: u32) -> Option<Range<u32>> {
        let memory = Memory::parse(self.text()).unwrap();
        let blocks = memory.to_erase(&(address..address + 1))?;
        (blocks[0].start == address).then(|| blocks[0].clone())
    }

    /// Does what it was asked to do last.
    fn run(&mut self, work: Work) {
        match work {
            Work::SetAddress(address) => self.address = address,
            Work::Erase(_) | Work::Write(..) if self.is_locked => self.set_error(0x0b),
            Work::Erase(address) => {
                let Some(block) = self.block(address) else {
                    return self.set_error(1);
                };
                let Some(bytes) = self.memory(&block) else {
                    return self.set_error(1);
                };
                bytes.fill(0xff);
                (self.unreadable).retain(|place| !block.contains(&place.start));
                self.erased.push(address);
            }
            Work::Write(address, new) => {
                let place = address..address + new.len() as u32;
                if WORKING_MEMORY.contains(&address) && !self.is_external() {
                    self.working.extend(place.zip(new));
                    return;
                }
                let bad = self.bad_cell;
                let Some(bytes) = self.memory(&place) else {
                    return self.set_error(1);
                };
                for ((byte, new), address) in bytes.iter_mut().zip(new).zip(place) {
                    // Writing can only clear bits. What isn't erased ends up wrong.
                    if bad != Some(address) {
                        *byte &= new;
                    }
                }
            }
            Work::Leave => self.leave(),
        }
    }

    fn leave(&mut self) {
        let message: Option<Vec<u8>> = (0x2001_fffc..0x2002_0000)
            .map(|address| self.working.remove(&address))
            .collect();
        self.working.clear();
        let has_bootloader = self.internal.starts_with(&[0, 0, 2, 0x20]);
        self.mode = match (&message, self.address) {
            (Some(message), INTERNAL) if message == b"BDFU" && has_bootloader => Mode::Away {
                until: self.clock + Duration::from_millis(1500),
                external: true,
            },
            _ => Mode::Runs,
        };
        self.state = State::Idle;
    }

    fn arrive(&mut self) {
        if let Mode::Away { until, external } = self.mode
            && self.clock >= until
            && !self.stays_away
        {
            self.mode = if external { Mode::EdgeTx } else { Mode::Runs };
            self.connections += 1;
            self.state = State::Idle;
            self.status = 0;
        }
    }

    fn stuck(&mut self) -> RequestError {
        match self.hangs {
            Some(RequestError::NoAnswer) => {
                self.clock += Duration::from_secs(5);
                RequestError::NoAnswer
            }
            _ => {
                self.mode = Mode::Unplugged;
                RequestError::Gone
            }
        }
    }

    pub fn is_unreadable(&self) -> bool {
        !self.unreadable.is_empty()
    }

    fn unplug(&mut self) {
        let place = match &self.work {
            _ if !self.loses_power_badly || self.state != State::Busy => None,
            Some(Work::Erase(address)) => self.block(*address),
            Some(Work::Write(address, new)) if *address >= INTERNAL && *address < 0x2000_0000 => {
                Some(*address..address + new.len() as u32)
            }
            Some(Work::Write(address, new)) if *address >= EXTERNAL => {
                Some(*address..address + new.len() as u32)
            }
            _ => None,
        };
        self.unreadable.extend(place);
        self.mode = Mode::Unplugged;
    }

    /// Whether requests of a connection still reach it.
    fn check(&mut self, connection: usize) -> Result<(), RequestError> {
        let work = match self.work {
            Some(Work::Erase(address)) => Some((Stage::Erasing, address)),
            Some(Work::Write(address, _)) => Some((Stage::Writing, address)),
            _ => None,
        };
        let is_wanted = self.state == State::Busy && work.is_some() && work == self.unplug_while;
        if self.unplug_at == Some(self.requests) || is_wanted {
            self.unplug();
        }
        self.requests += 1;
        self.clock += REQUEST;
        if self.refuse_at.is_some_and(|at| at + 1 == self.requests) {
            return Err(RequestError::Refused);
        }
        match self.mode {
            _ if self.is_stuck => Err(self.stuck()),
            Mode::Processor | Mode::EdgeTx if self.connections == connection => Ok(()),
            _ => Err(RequestError::Gone),
        }
    }

    fn refuse<T>(&mut self) -> Result<T, RequestError> {
        self.set_error(0x0f);
        Err(RequestError::Refused)
    }

    fn send(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), RequestError> {
        match (request, self.state) {
            // Clear status, and abort.
            (4, State::Error) => {
                self.state = State::Idle;
                self.status = 0;
            }
            (6, State::Idle | State::DownloadIdle | State::UploadIdle) => self.state = State::Idle,
            (1, State::Idle | State::DownloadIdle) => {
                let address = || u32::from_le_bytes(data[1..5].try_into().unwrap());
                self.work = Some(match (value, data) {
                    (0, []) => Work::Leave,
                    (0, [0x21, _, _, _, _]) => Work::SetAddress(address()),
                    (0, [0x41, _, _, _, _]) => Work::Erase(address()),
                    (0, _) => panic!("this command must never be sent: {data:02x?}"),
                    (1, _) => return self.refuse(),
                    _ => {
                        assert!(data.len() <= self.piece.into());
                        let start = u32::from(value - 2) * u32::from(self.piece);
                        Work::Write(self.address + start, data.to_vec())
                    }
                });
                self.state = match self.work {
                    Some(Work::Leave) => State::ManifestSync,
                    _ => State::DownloadSync,
                };
            }
            _ => return self.refuse(),
        }
        Ok(())
    }

    fn status(&mut self) -> Result<Vec<u8>, RequestError> {
        if self.never_ready && self.is_external() {
            self.clock += Duration::from_secs(5);
            return Err(RequestError::NoAnswer);
        }
        let mut wanted = Duration::ZERO;
        match self.state {
            State::DownloadSync if std::mem::take(&mut self.is_spoiled) => self.set_error(3),
            State::DownloadSync => {
                self.state = State::Busy;
                let work = self.work.as_ref().unwrap();
                let (time, pause) = work.times();
                (self.done_at, self.ready_at) = (self.clock + time, self.clock + pause);
                if self.erases_forever && matches!(work, Work::Erase(_)) {
                    self.done_at = Duration::MAX;
                }
                wanted = pause;
            }
            State::Busy => {
                let is_there = |work: &Work| matches!(work, Work::Write(address, _) if Some(*address) == self.gives_up_at);
                let early = match self.work.as_ref().is_some_and(is_there) {
                    true => Early::GivesUp,
                    false => self.early,
                };
                let is_done = self.clock >= self.done_at;
                let is_early = self.clock < self.ready_at;
                // The working memory isn't slow.
                let is_writing = matches!(
                    self.work,
                    Some(Work::Write(address, _)) if !WORKING_MEMORY.contains(&address)
                );
                match early {
                    Early::GivesUp if is_early => return self.refuse(),
                    Early::Leaves if is_early && is_writing => {
                        self.unplug();
                        return Err(RequestError::Gone);
                    }
                    Early::Spoils | Early::SpoilsAndSaysSoLater if is_early && is_writing => {
                        self.is_spoiled = early == Early::SpoilsAndSaysSoLater;
                        self.state = State::DownloadIdle;
                        if let Some(Work::Write(address, mut new)) = self.work.take() {
                            new.truncate(new.len() / 2);
                            self.run(Work::Write(address, new));
                        }
                    }
                    Early::Refuses if !is_done => return Err(RequestError::Refused),
                    Early::IsSilent if !is_done => {
                        self.clock += Duration::from_secs(5);
                        return Err(RequestError::NoAnswer);
                    }
                    Early::IsBusy if !is_done => wanted = self.ready_at.saturating_sub(self.clock),
                    _ => {
                        self.clock = self.clock.max(self.done_at);
                        self.state = State::DownloadIdle;
                        if let Some(work) = self.work.take() {
                            self.run(work);
                        }
                    }
                }
            }
            State::ManifestSync => {
                self.work = None;
                self.run(Work::Leave);
                return Ok(vec![0, 0, 0, 0, 7, 0]);
            }
            _ => (),
        }
        let [first, second, third, _] = (wanted.as_millis() as u32).to_le_bytes();
        Ok(vec![self.status, first, second, third, self.state as u8, 0])
    }

    fn receive(&mut self, request: u8, value: u16, length: u16) -> Result<Vec<u8>, RequestError> {
        match (request, self.state) {
            (3, _) => self.status(),
            (2, State::Idle | State::UploadIdle) => {
                assert!(length <= self.piece && value >= 2);
                if self.is_locked {
                    self.set_error(0x0b);
                    return Err(RequestError::Refused);
                }
                let start = self.address + u32::from(value - 2) * u32::from(self.piece);
                let place = start..start + u32::from(length);
                let is_in = |bad: &Range<u32>| bad.start < place.end && place.start < bad.end;
                if self.unreadable.iter().any(is_in) {
                    if self.hangs.is_some() {
                        self.is_stuck = true;
                        return Err(self.stuck());
                    }
                    self.set_error(0x0e);
                    return Err(RequestError::Refused);
                }
                let Some(bytes) = self.memory(&place).map(|bytes| bytes.to_vec()) else {
                    self.set_error(1);
                    return Err(RequestError::Refused);
                };
                self.state = State::UploadIdle;
                Ok(bytes)
            }
            _ => self.refuse(),
        }
    }
}

/// The computer that the radio is plugged into.
#[derive(Clone)]
pub struct TestBus(Arc<Mutex<Radio>>);

impl TestBus {
    /// A radio in DFU mode with this at the start of its memory.
    pub fn new(text: &str, internal: &[u8], external: &[u8]) -> TestBus {
        let filled = |bytes: &[u8], size| {
            let mut filled = bytes.to_vec();
            filled.resize(size, 0xff);
            filled
        };
        let size = match text {
            F4 => 1024 * 1024,
            // It has less than it says.
            H7 => 128 * 1024,
            _ => 2048 * 1024,
        };
        TestBus(Arc::new(Mutex::new(Radio {
            text: text.to_owned(),
            internal: filled(internal, size),
            // Enough for the tests, which are slow with all of it.
            external: filled(external, 256 * 1024),
            mode: Mode::Processor,
            piece: 2048,
            is_locked: false,
            early: Early::Waits,
            gives_up_at: None,
            erases_forever: false,
            bad_cell: None,
            unplug_at: None,
            unplug_while: None,
            refuse_at: None,
            loses_power_badly: false,
            hangs: None,
            is_stuck: false,
            unreadable: Vec::new(),
            stays_away: false,
            never_ready: false,
            problem: None,
            others: 0,
            requests: 0,
            erased: Vec::new(),
            clock: Duration::ZERO,
            working: HashMap::new(),
            connections: 0,
            state: State::Idle,
            status: 0,
            address: 0,
            work: None,
            done_at: Duration::ZERO,
            ready_at: Duration::ZERO,
            is_spoiled: false,
        })))
    }

    pub fn radio(&self) -> MutexGuard<'_, Radio> {
        self.0.lock().unwrap()
    }

    /// The person plugs it in again and starts the processor's DFU mode.
    pub fn start_dfu_again(&self) {
        let mut radio = self.radio();
        radio.unplug_at = None;
        radio.unplug_while = None;
        radio.is_stuck = false;
        radio.mode = Mode::Processor;
        radio.connections += 1;
        radio.state = State::Idle;
        radio.status = 0;
        radio.work = None;
        radio.is_spoiled = false;
        radio.address = 0;
        radio.working.clear();
        radio.requests = 0;
        radio.erased.clear();
    }
}

impl Bus for TestBus {
    fn devices(&self) -> Result<Vec<Device>> {
        let mut radio = self.radio();
        radio.arrive();
        let mut devices = Vec::new();
        for other in 0..radio.others {
            devices.push(Device {
                problem: None,
                memory: Memory::parse(F4),
                can_read: true,
                can_write: true,
                id: format!("other {other}"),
                interface: 0,
                setting: 0,
                piece: 2048,
            });
        }
        if matches!(radio.mode, Mode::Processor | Mode::EdgeTx) {
            devices.push(Device {
                problem: radio.problem.clone(),
                memory: Memory::parse(radio.text()),
                can_read: true,
                can_write: true,
                id: radio.connections.to_string(),
                interface: 0,
                setting: 0,
                piece: radio.piece,
            });
        }
        Ok(devices)
    }

    fn open(&self, device: &Device) -> Result<Box<dyn Port>> {
        let radio = self.radio();
        if radio.connections.to_string() != device.id {
            return Err(Error::Gone);
        }
        Ok(Box::new(TestPort {
            bus: self.clone(),
            connection: radio.connections,
        }))
    }

    fn pause(&self, time: Duration) {
        self.radio().clock += time;
    }

    fn now(&self) -> Duration {
        self.radio().clock
    }
}

struct TestPort {
    bus: TestBus,
    connection: usize,
}

impl Port for TestPort {
    fn send(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), RequestError> {
        let mut radio = self.bus.radio();
        radio.check(self.connection)?;
        radio.send(request, value, data)
    }

    fn receive(&mut self, request: u8, value: u16, length: u16) -> Result<Vec<u8>, RequestError> {
        let mut radio = self.bus.radio();
        radio.check(self.connection)?;
        radio.receive(request, value, length)
    }

    fn select(&mut self, setting: u8) -> Result<()> {
        assert_eq!(setting, 0, "the other memories must never be used");
        Ok(())
    }
}
