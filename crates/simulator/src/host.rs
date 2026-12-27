// SPDX-License-Identifier: GPL-3.0-or-later

//! What the module's threads share, and the functions that the app gives it.

use std::fmt::Display;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use wasmtime::{Caller, Engine, InstancePre, Linker, Store, UpdateDeadline};

use crate::controls::{Controls, Key};
use crate::memory::GuestMemory;
use crate::simulator::{Command, Event};
use crate::sound::Sound;
use crate::wasi::Wasi;

/// Enough native stack for the firmware's deepest calls, on every thread.
pub const NATIVE_STACK: usize = 8 * 1024 * 1024;
/// The part of the native stack that the module's own code may use.
pub const MODULE_STACK: usize = 6 * 1024 * 1024;

const ANALOG_COUNT: usize = 32;
const ANALOG_CENTRE: u16 = 2048;
/// The highest thread number that the wasi-threads proposal allows.
const LAST_THREAD_ID: i32 = 0x1FFF_FFFF;
/// Longest debug text to accept in one piece.
const TRACE_LIMIT: usize = 4096;
/// How often a sleeping thread checks whether it has to end.
const SLEEP_SLICE: Duration = Duration::from_millis(50);
/// How long to press EXIT, and to wait before and between presses, while a radio
/// is switching off. Most have finished before the first press.
const EXIT_PRESS: Duration = Duration::from_millis(150);

pub struct Shared {
    pub engine: Engine,
    pub memory: GuestMemory,
    pub wasi: Wasi,
    pub commands: Sender<Command>,
    pub events: Sender<Event>,
    pub sound: Sound,
    pub instance: OnceLock<InstancePre<ThreadState>>,
    pub screen_changed: AtomicBool,
    analogs: [AtomicU16; ANALOG_COUNT],
    /// When the radio was told to switch off.
    stopping: OnceLock<Instant>,
    /// EXIT is pressed in odd steps from then on, and released in even ones.
    exit_step: AtomicU32,
    ending: AtomicBool,
    failure: Mutex<Option<String>>,
    threads: AtomicUsize,
    next_thread: AtomicI32,
}

impl Shared {
    pub fn new(
        engine: Engine,
        memory: GuestMemory,
        wasi: Wasi,
        commands: Sender<Command>,
        events: Sender<Event>,
    ) -> Self {
        Self {
            engine,
            memory,
            wasi,
            commands,
            events,
            sound: Sound::new(),
            instance: OnceLock::new(),
            screen_changed: AtomicBool::new(false),
            analogs: [const { AtomicU16::new(ANALOG_CENTRE) }; ANALOG_COUNT],
            stopping: OnceLock::new(),
            exit_step: AtomicU32::new(0),
            ending: AtomicBool::new(false),
            failure: Mutex::new(None),
            threads: AtomicUsize::new(0),
            next_thread: AtomicI32::new(1),
        }
    }

    pub fn set_analogs(&self, controls: &Controls) {
        for (analog, value) in self.analogs.iter().zip(controls.raw_analogs()) {
            analog.store(value, Ordering::Relaxed);
        }
    }

    /// Silences the radio, and has it leave a screen that it shows when it is
    /// switched off.
    pub fn start_stopping(&self) {
        self.sound.end();
        let _ = self.stopping.set(Instant::now());
    }

    /// Whether to press (`true`) or release EXIT now. `None` most of the time.
    fn exit_key(&self) -> Option<bool> {
        let elapsed = self.stopping.get()?.elapsed();
        let step = (elapsed.as_millis() / EXIT_PRESS.as_millis()) as u32;
        let is_new = self.exit_step.swap(step, Ordering::SeqCst) != step;
        is_new.then_some(step % 2 == 1)
    }

    pub fn trace(&self, text: &str) {
        let _ = self.events.send(Event::Trace(text.to_owned()));
    }

    /// Records the first failure and tells every thread to end.
    pub fn fail(&self, message: String) {
        if self.ending.load(Ordering::SeqCst) {
            // Threads that are told to end report errors too.
            return;
        }
        let first = {
            let mut failure = self.failure.lock().unwrap();
            let first = failure.is_none();
            failure.get_or_insert_with(|| message.clone());
            first
        };
        self.end();
        if first {
            let _ = self.events.send(Event::Crashed(message));
        }
    }

    pub fn failure(&self) -> Option<String> {
        self.failure.lock().unwrap().clone()
    }

    pub fn is_ending(&self) -> bool {
        self.ending.load(Ordering::SeqCst)
    }

    /// Makes every thread leave the module at its next check.
    pub fn end(&self) {
        self.ending.store(true, Ordering::SeqCst);
        self.sound.end();
        self.engine.increment_epoch();
        let _ = self.commands.send(Command::Wake);
    }

    /// Starts a thread that calls the module. A failure in it, even a panic,
    /// ends the simulation.
    pub fn spawn_counted<E: Display>(
        self: &Arc<Self>,
        name: String,
        action: impl FnOnce(&Arc<Self>) -> Result<(), E> + Send + 'static,
    ) -> std::io::Result<()> {
        self.threads.fetch_add(1, Ordering::SeqCst);
        let running = Running(self.clone());
        std::thread::Builder::new()
            .name(name)
            .stack_size(NATIVE_STACK)
            .spawn(move || {
                if let Err(error) = action(&running.0) {
                    running.0.fail(format!("{error:#}"));
                }
            })
            .map(drop)
    }

    /// Ends the module's threads and waits for them. Returns whether they all
    /// ended in time.
    pub fn end_threads(&self, limit: Duration) -> bool {
        self.end();
        let deadline = Instant::now() + limit;
        while self.threads.load(Ordering::SeqCst) > 0 {
            if Instant::now() > deadline {
                return false;
            }
            self.memory.wake_all();
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Sleeps, but not past the end of the simulation.
    pub fn sleep(&self, duration: Duration) {
        let started = Instant::now();
        while !self.is_ending() {
            let left = duration.saturating_sub(started.elapsed());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(SLEEP_SLICE));
        }
    }
}

/// What each of the module's threads knows. Every thread has its own store.
pub struct ThreadState {
    pub shared: Arc<Shared>,
}

pub fn new_store(shared: &Arc<Shared>) -> Store<ThreadState> {
    let mut store = Store::new(
        &shared.engine,
        ThreadState {
            shared: shared.clone(),
        },
    );
    // The engine's epoch moves whenever any simulation ends, so each thread
    // checks whether it is its own.
    store.epoch_deadline_callback(|context| {
        if context.data().shared.is_ending() {
            Err(wasmtime::Error::msg("the simulation was ended"))
        } else {
            Ok(UpdateDeadline::Continue(1))
        }
    });
    store.set_epoch_deadline(1);
    store
}

/// Counts a thread for as long as it runs, even if it panics.
struct Running(Arc<Shared>);

impl Drop for Running {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.fail("the simulator host failed".into());
        }
        self.0.threads.fetch_sub(1, Ordering::SeqCst);
    }
}

fn run_thread(shared: &Arc<Shared>, id: i32, argument: i32) -> wasmtime::Result<()> {
    let mut store = new_store(shared);
    let instance = shared
        .instance
        .get()
        .expect("threads start after the module is linked")
        .instantiate(&mut store)?;
    instance
        .get_typed_func::<(i32, i32), ()>(&mut store, "wasi_thread_start")?
        .call(&mut store, (id, argument))
}

fn spawn_thread(shared: &Arc<Shared>, argument: i32) -> i32 {
    let id = shared.next_thread.fetch_add(1, Ordering::SeqCst);
    if id > LAST_THREAD_ID || shared.is_ending() {
        return -1;
    }
    let spawned = shared.spawn_counted(format!("radio-{id}"), move |shared| {
        run_thread(shared, id, argument)
    });
    match spawned {
        Ok(()) => id,
        Err(_) => -1,
    }
}

type Call<'a> = Caller<'a, ThreadState>;

/// Adds the functions that the firmware calls to the linker.
pub fn add_to_linker(linker: &mut Linker<ThreadState>) -> wasmtime::Result<()> {
    linker.func_wrap("wasi", "thread-spawn", |caller: Call<'_>, argument: i32| {
        spawn_thread(&caller.data().shared, argument)
    })?;
    linker.func_wrap("env", "simuGetAnalog", |caller: Call<'_>, input: i32| {
        usize::try_from(input)
            .ok()
            .and_then(|input| caller.data().shared.analogs.get(input))
            .map_or(i32::from(ANALOG_CENTRE), |analog| {
                i32::from(analog.load(Ordering::Relaxed))
            })
    })?;
    linker.func_wrap(
        "env",
        "simuLcdNotify",
        |mut caller: Call<'_>| -> wasmtime::Result<()> {
            let shared = caller.data().shared.clone();
            // One waiting command is enough, however often the screen changes.
            if !shared.screen_changed.swap(true, Ordering::SeqCst) {
                let _ = shared.commands.send(Command::Wake);
            }
            // The V16 shows that it is charging when it is switched off, and
            // simuStop only returns once someone has left that screen. The
            // thread that called simuStop can't press a key, but this one can.
            if let Some(down) = shared.exit_key()
                && let Some(set_key) = caller.get_export("simuSetKey")
                && let Some(set_key) = set_key.into_func()
            {
                let key = i32::from(Key::EXIT.0);
                set_key
                    .typed::<(i32, i32), ()>(&caller)?
                    .call(&mut caller, (key, i32::from(down)))?;
            }
            Ok(())
        },
    )?;
    linker.func_wrap(
        "env",
        "simuTrace",
        |caller: Call<'_>, text: u32| -> wasmtime::Result<()> {
            let shared = &caller.data().shared;
            shared.trace(&shared.memory.read_text(text, TRACE_LIMIT)?);
            Ok(())
        },
    )?;
    linker.func_wrap(
        "env",
        "simuQueueAudio",
        |caller: Call<'_>, data: u32, length: u32| -> wasmtime::Result<()> {
            let shared = &caller.data().shared;
            let bytes = shared.memory.read(data, length as usize)?;
            let samples: Vec<i16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|sample| i16::from_le_bytes(*sample))
                .collect();
            shared.sound.push(&samples);
            Ok(())
        },
    )?;
    // Serial ports aren't connected to anything yet.
    linker.func_wrap("env", "simuAuxSerialStart", |_: i32, _: i32, _: i32| {})?;
    linker.func_wrap("env", "simuAuxSerialStop", |_: i32| {})?;
    linker.func_wrap("env", "simuAuxSerialSetBaudrate", |_: i32, _: i32| {})?;
    linker.func_wrap(
        "env",
        "simuAuxSerialSendBuffer",
        |_: i32, _: u32, _: u32| {},
    )?;
    Ok(())
}
