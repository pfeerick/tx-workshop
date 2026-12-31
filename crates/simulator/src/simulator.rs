// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cap_std::ambient_authority;
use cap_std::fs::Dir;
use wasmtime::{Instance, Linker, Store, TypedFunc, WasmParams, WasmResults};

use crate::controls::{Analog, Controls, Key, Position, Switch, TrimButton};
use crate::error::{AtPath, Error, Result};
use crate::firmware::Firmware;
use crate::host::{self, Shared, ThreadState};
use crate::live::{LiveButton, LiveValues, LiveVariable};
use crate::memory::GuestMemory;
use crate::screen::Screen;
use crate::sound::Sound;
use crate::wasi::{self, Wasi};

/// Where the module sees the card.
const CARD: &str = "/card";
const REFRESH: Duration = Duration::from_millis(20);
const START_LIMIT: Duration = Duration::from_secs(30);
const STOP_LIMIT: Duration = Duration::from_secs(15);
const END_LIMIT: Duration = Duration::from_secs(5);
const MOST_CHANNELS: u32 = 64;
const MOST_BUTTONS: i32 = 32;
const MOST_LOGICAL_SWITCHES: u32 = 128;
const MOST_VARIABLES: i32 = 64;

/// Something the simulated radio did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// There is a new picture to get with [`Simulator::screen`].
    Screen,
    /// Debug text from the firmware.
    Trace(String),
    /// The firmware failed, and the simulation has ended.
    Crashed(String),
}

pub enum Command {
    /// Look at what changed.
    Wake,
    Key(Key, bool),
    Switch(i32, i32),
    Button(u8, bool),
    TrimButton(TrimButton, bool),
    Trim(u8, i16),
    Scroll(i32),
    Touch(Option<(u16, u16)>),
    Stop(Sender<Result<()>>),
}

/// How to start a simulated radio.
#[derive(Debug, Clone)]
pub struct StartOptions {
    /// The folder to use as the SD card. The radio writes to it, so give it a
    /// temporary copy such as a [`WorkingCard`](crate::WorkingCard).
    pub card: PathBuf,
    /// Show the warnings that a radio gives when it is switched on.
    pub startup_warnings: bool,
    /// The local time zone, in seconds east of UTC.
    pub utc_offset_seconds: i32,
    /// Where the sticks and switches are when the radio is switched on.
    pub controls: Controls,
}

#[derive(Default)]
struct Latest {
    screen: Option<Arc<Screen>>,
    live: LiveValues,
}

/// A running simulated radio.
///
/// The radio reads its files only when it is switched on, and may write them
/// when it is switched off. To give it an edited model, [`stop`](Self::stop)
/// it, change the file on its card, and start another with the same
/// [`controls`](Self::controls). That takes a fraction of a second.
///
/// Dropping it ends the simulation without saving;
/// use [`stop`](Self::stop) to let the radio save first.
pub struct Simulator {
    shared: Arc<Shared>,
    latest: Arc<Mutex<Latest>>,
    commands: Sender<Command>,
    controls: Mutex<Controls>,
}

impl Simulator {
    /// Switches on a radio, and waits until the firmware has started.
    pub fn start(firmware: &Firmware, options: StartOptions) -> Result<(Self, Receiver<Event>)> {
        let card = Dir::open_ambient_dir(&options.card, ambient_authority()).at(&options.card)?;
        let has_settings = card.is_file("RADIO/radio.yml");
        let (commands, received) = mpsc::channel();
        let (events, event_receiver) = mpsc::channel();
        let shared = Arc::new(Shared::new(
            firmware.engine.clone(),
            GuestMemory(firmware.new_memory()?),
            Wasi::new(card, CARD),
            commands.clone(),
            events,
        ));
        shared.set_analogs(&options.controls);
        // Built first, so that every way out of here ends the simulation.
        let simulator = Self {
            shared: shared.clone(),
            latest: Arc::default(),
            commands,
            controls: Mutex::new(options.controls.clone()),
        };
        let latest = simulator.latest.clone();
        let firmware = firmware.clone();
        let (started, start_result) = mpsc::channel();
        shared
            .clone()
            .spawn_counted("radio-control".into(), move |shared| {
                let mut radio = match Radio::start(&firmware, shared, &options, !has_settings) {
                    Ok(radio) => radio,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return Ok(());
                    }
                };
                let _ = started.send(Ok(()));
                radio.run(&received, &latest)
            })
            .at("radio-control")?;
        match start_result.recv_timeout(START_LIMIT) {
            Ok(Ok(())) => Ok((simulator, event_receiver)),
            Ok(Err(error)) => Err(simulator.explain(error)),
            Err(RecvTimeoutError::Timeout) => Err(Error::TimedOut("starting")),
            Err(RecvTimeoutError::Disconnected) => Err(simulator.explain(Error::NotRunning)),
        }
    }

    /// Prefers the first failure over what it led to.
    fn explain(&self, error: Error) -> Error {
        self.shared.failure().map_or(error, Error::Crashed)
    }

    fn send(&self, command: Command) -> Result<()> {
        if self.shared.is_ending() {
            return Err(self.explain(Error::NotRunning));
        }
        self.commands.send(command).map_err(|_| Error::NotRunning)
    }

    pub fn is_running(&self) -> bool {
        !self.shared.is_ending()
    }

    /// The latest picture. `None` until the radio has drawn one.
    pub fn screen(&self) -> Option<Arc<Screen>> {
        self.latest.lock().unwrap().screen.clone()
    }

    /// The latest channel outputs, updated 50 times a second. 1024 is 100%.
    pub fn channels(&self) -> Vec<i16> {
        self.latest.lock().unwrap().live.channels.clone()
    }

    /// The channels and everything else that the radio works out, updated 50
    /// times a second.
    pub fn live_values(&self) -> LiveValues {
        self.latest.lock().unwrap().live.clone()
    }

    /// Which of the buttons SW1 to SW6 are on, updated with the channels. Empty
    /// if the module can't tell. The GX12 has SD and SA after them.
    pub fn buttons(&self) -> Vec<bool> {
        let buttons = self.live_values().buttons;
        buttons.into_iter().map(|button| button.is_on).collect()
    }

    /// What the radio plays, with its own volume already applied. It ends when
    /// the radio is switched off.
    pub fn sound(&self) -> Sound {
        self.shared.sound.clone()
    }

    /// Moves a stick or knob. `position` goes from -1024 to 1024.
    pub fn set_analog(&self, input: Analog, position: i16) {
        let mut controls = self.controls.lock().unwrap();
        controls.set_analog(input, position);
        self.shared.set_analogs(&controls);
    }

    /// Where the sticks and switches are now, to start again with.
    pub fn controls(&self) -> Controls {
        self.controls.lock().unwrap().clone()
    }

    /// Presses or releases a key. The radio samples its keys, so leave some
    /// time, such as 100 ms, between the two.
    pub fn set_key(&self, key: Key, down: bool) -> Result<()> {
        self.send(Command::Key(key, down))
    }

    pub fn set_switch(&self, switch: Switch, position: Position) -> Result<()> {
        self.controls.lock().unwrap().set_switch(switch, position);
        self.send(Command::Switch(i32::from(switch.0), position as i32))
    }

    /// Presses or releases one of the buttons of [`buttons`](Self::buttons),
    /// counted from 0.
    pub fn set_button(&self, button: u8, down: bool) -> Result<()> {
        self.send(Command::Button(button, down))
    }

    /// Presses or releases a trim button. The radio samples these too, so leave
    /// some time, such as 100 ms, between the two. A real radio repeats the step
    /// while the button is held, and so does this one.
    pub fn set_trim_button(&self, button: TrimButton, down: bool) -> Result<()> {
        self.send(Command::TrimButton(button, down))
    }

    /// Moves a trim, counted from 0, in the active flight mode. It goes no
    /// further than [`LiveValues::trim_range`]. Nothing happens if the radio
    /// doesn't have it, see [`Controls::with_trims`].
    pub fn set_trim(&self, trim: u8, value: i16) -> Result<()> {
        self.send(Command::Trim(trim, value))
    }

    /// Turns the scroll wheel.
    pub fn scroll(&self, steps: i32) -> Result<()> {
        self.send(Command::Scroll(steps))
    }

    /// Touches the screen. Call it again to drag.
    pub fn touch(&self, x: u16, y: u16) -> Result<()> {
        self.send(Command::Touch(Some((x, y))))
    }

    pub fn release_touch(&self) -> Result<()> {
        self.send(Command::Touch(None))
    }

    /// Lets the radio save, then switches it off. When this returns, nothing
    /// writes to the card any more.
    pub fn stop(self) -> Result<()> {
        let (reply, stopped) = mpsc::channel();
        self.send(Command::Stop(reply))?;
        let result = match stopped.recv_timeout(STOP_LIMIT) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err(Error::TimedOut("switching off")),
            Err(RecvTimeoutError::Disconnected) => Err(self.explain(Error::NotRunning)),
        };
        if !self.shared.end_threads(END_LIMIT) && result.is_ok() {
            return Err(Error::TimedOut("switching off"));
        }
        result
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        self.shared.end_threads(END_LIMIT);
    }
}

/// The module, as seen from the one thread that calls it.
struct Radio {
    shared: Arc<Shared>,
    store: Store<ThreadState>,
    instance: Instance,
    screen: Buffer,
    size: (u32, u32, u32),
    /// Room for the largest list of live values.
    values: Buffer,
    /// The switch numbers of the buttons SW1 to SW6.
    buttons: Vec<i32>,
    trims: u8,
}

/// Memory inside the module.
#[derive(Clone, Copy)]
struct Buffer {
    address: u32,
    length: u32,
}

impl Radio {
    fn start(
        firmware: &Firmware,
        shared: &Arc<Shared>,
        options: &StartOptions,
        create_defaults: bool,
    ) -> Result<Self> {
        let mut store = host::new_store(shared);
        let linked = (|| {
            let mut linker = Linker::new(&firmware.engine);
            host::add_to_linker(&mut linker)?;
            wasi::add_to_linker(&mut linker)?;
            linker.define(&store, "env", "memory", shared.memory.0.clone())?;
            // A newer module may ask for functions that didn't exist when this
            // was written. It fails only if it calls one.
            linker.define_unknown_imports_as_traps(&firmware.module)?;
            linker.instantiate_pre(&firmware.module)
        })()
        .map_err(crashed)?;
        let linked = shared.instance.get_or_init(|| linked);
        let instance = linked.instantiate(&mut store).map_err(crashed)?;
        let mut radio = Self {
            shared: shared.clone(),
            store,
            instance,
            screen: Buffer {
                address: 0,
                length: 0,
            },
            size: (0, 0, 0),
            values: Buffer {
                address: 0,
                length: 0,
            },
            buttons: Vec::new(),
            trims: options.controls.trims(),
        };
        if radio.has("_initialize") {
            radio.call::<_, ()>("_initialize", ())?;
        }
        radio.call::<_, ()>("simuInit", ())?;
        let card = radio.text(CARD)?;
        radio.call::<_, ()>("simuFatfsSetPaths", (card.address, card.address))?;
        radio.call::<_, ()>("free", card.address)?;
        if create_defaults {
            radio.call::<_, ()>("simuCreateDefaults", ())?;
        }
        let width = radio.call("simuLcdGetWidth", ())?;
        let height = radio.call("simuLcdGetHeight", ())?;
        let depth = radio.call("simuLcdGetDepth", ())?;
        radio.size = (width, height, depth);
        let length = Screen::byte_length(width, height, depth)
            .ok_or_else(|| Error::Crashed("its screen has an impossible size".into()))?;
        radio.screen = radio.allocate(length)?;
        radio.values = radio.allocate((MOST_CHANNELS * 2).max(MOST_LOGICAL_SWITCHES))?;
        radio.call::<_, ()>(
            "simuStart",
            (
                i32::from(options.startup_warnings),
                options.utc_offset_seconds,
            ),
        )?;
        if [
            "simuGetNumCustomSwitches",
            "simuGetCustomSwitchIndex",
            "simuGetCustomSwitchState",
        ]
        .into_iter()
        .all(|name| radio.has(name))
        {
            let count: i32 = radio.call("simuGetNumCustomSwitches", ())?;
            radio.buttons = (0..count.clamp(0, MOST_BUTTONS))
                .map(|button| radio.call("simuGetCustomSwitchIndex", button))
                .collect::<Result<_>>()?;
        }
        // Starting moves every switch up, so this has to come after it.
        for switch in options.controls.raw_switches() {
            radio.call::<_, ()>("simuSetSwitch", switch)?;
        }
        Ok(radio)
    }

    fn has(&mut self, name: &str) -> bool {
        self.instance.get_func(&mut self.store, name).is_some()
    }

    /// Calls a function that a module can do without.
    fn call_if_there<P: WasmParams, R: WasmResults>(
        &mut self,
        name: &str,
        parameters: P,
    ) -> Result<Option<R>> {
        if !self.has(name) {
            return Ok(None);
        }
        self.call(name, parameters).map(Some)
    }

    fn call<P: WasmParams, R: WasmResults>(&mut self, name: &str, parameters: P) -> Result<R> {
        let function: TypedFunc<P, R> = self
            .instance
            .get_typed_func(&mut self.store, name)
            .map_err(|error| Error::MissingFunction(format!("{name} ({error:#})")))?;
        function
            .call(&mut self.store, parameters)
            .map_err(|error| Error::Crashed(format!("{name}: {error:?}")))
    }

    fn allocate(&mut self, length: u32) -> Result<Buffer> {
        match self.call("malloc", length)? {
            0 => Err(Error::Crashed("it ran out of memory".into())),
            address => Ok(Buffer { address, length }),
        }
    }

    fn text(&mut self, text: &str) -> Result<Buffer> {
        let bytes = [text.as_bytes(), &[0]].concat();
        let buffer = self.allocate(bytes.len() as u32)?;
        self.shared
            .memory
            .write(buffer.address, &bytes)
            .map_err(|error| crashed(error.into()))?;
        Ok(buffer)
    }

    fn read(&self, buffer: Buffer, length: u32) -> Result<Vec<u8>> {
        self.shared
            .memory
            .read(buffer.address, length.min(buffer.length) as usize)
            .map_err(|error| crashed(error.into()))
    }

    fn run(&mut self, commands: &Receiver<Command>, latest: &Mutex<Latest>) -> Result<()> {
        let mut refreshed = Instant::now();
        while !self.shared.is_ending() {
            let wait = REFRESH.saturating_sub(refreshed.elapsed());
            match commands.recv_timeout(wait) {
                Ok(Command::Stop(reply)) => {
                    self.shared.start_stopping();
                    let result = self.call("simuStop", ());
                    let _ = reply.send(result);
                    return Ok(());
                }
                Ok(command) => self.apply(command)?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            if self.shared.screen_changed.swap(false, Ordering::SeqCst) {
                let screen = self.copy_screen()?;
                latest.lock().unwrap().screen = Some(Arc::new(screen));
                let _ = self.shared.events.send(Event::Screen);
            }
            if refreshed.elapsed() >= REFRESH {
                refreshed = Instant::now();
                let live = self.live_values()?;
                latest.lock().unwrap().live = live;
            }
        }
        Ok(())
    }

    fn apply(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Wake | Command::Stop(_) => Ok(()),
            Command::Key(key, down) => self.call("simuSetKey", (i32::from(key.0), i32::from(down))),
            Command::Switch(switch, position) => self.call("simuSetSwitch", (switch, position)),
            Command::Button(button, down) => match self.buttons.get(usize::from(button)) {
                Some(switch) => self.call("simuSetSwitch", (*switch, if down { 1 } else { -1 })),
                None => Ok(()),
            },
            Command::TrimButton(TrimButton { trim, .. }, _) | Command::Trim(trim, _)
                if trim >= self.trims =>
            {
                Ok(())
            }
            Command::TrimButton(button, down) => {
                let parameters = (button.number(), i32::from(down));
                self.call_if_there("simuSetTrim", parameters)
                    .map(Option::unwrap_or_default)
            }
            Command::Trim(trim, value) => {
                // The radio takes any number, also one past the ends.
                let range = self.trim_range()?;
                let parameters = (i32::from(trim), i32::from(value.clamp(-range, range)));
                self.call_if_there("simuSetTrimValue", parameters)
                    .map(Option::unwrap_or_default)
            }
            Command::Scroll(steps) => self.call("simuRotaryEncoderEvent", steps),
            Command::Touch(Some((x, y))) => {
                self.call("simuTouchDown", (i32::from(x), i32::from(y)))
            }
            Command::Touch(None) => self.call("simuTouchUp", ()),
        }
    }

    fn copy_screen(&mut self) -> Result<Screen> {
        let Buffer { address, length } = self.screen;
        // It returns how many bytes it copied.
        let copied: u32 = self.call("simuLcdCopy", (address, length))?;
        if copied != length {
            return Err(Error::Crashed(format!(
                "it copied {copied} bytes of a screen of {length}"
            )));
        }
        let pixels = self.read(self.screen, length)?;
        self.call::<_, ()>("simuLcdFlushed", ())?;
        let (width, height, depth) = self.size;
        Ok(Screen {
            width,
            height,
            depth,
            pixels,
        })
    }

    fn buttons(&mut self) -> Result<Vec<LiveButton>> {
        (0..self.buttons.len() as i32)
            .map(|button| {
                let colour: Option<u32> = self.call_if_there("simuGetCustomSwitchColor", button)?;
                Ok(LiveButton {
                    is_on: self.call::<_, i32>("simuGetCustomSwitchState", button)? != 0,
                    colour: colour.map(|colour| colour & 0xFF_FFFF),
                })
            })
            .collect()
    }

    fn live_values(&mut self) -> Result<LiveValues> {
        let flight_mode: Option<i32> = self.call_if_there("simuGetFlightMode", ())?;
        Ok(LiveValues {
            buttons: self.buttons()?,
            channels: self.copy_outputs("simuCopyChannelOutputs")?,
            mixes: self.copy_outputs("simuCopyMixOutputs")?,
            logical_switches: self.copy_logical_switches()?,
            flight_mode: flight_mode.map(|mode| mode as u8),
            global_variables: self.global_variables(flight_mode.unwrap_or(0))?,
            trims: self.trim_values()?,
            trim_range: self.trim_range()?,
        })
    }

    fn trim_values(&mut self) -> Result<Vec<i16>> {
        if !self.has("simuGetTrimValue") {
            return Ok(Vec::new());
        }
        (0..i32::from(self.trims))
            .map(|trim| Ok(self.call::<_, i32>("simuGetTrimValue", trim)? as i16))
            .collect()
    }

    fn trim_range(&mut self) -> Result<i16> {
        let range: Option<i32> = self.call_if_there("simuGetTrimRange", ())?;
        Ok(range.unwrap_or(0).clamp(0, i32::from(i16::MAX)) as i16)
    }

    fn global_variables(&mut self, flight_mode: i32) -> Result<Vec<LiveVariable>> {
        let count: Option<i32> = self.call_if_there("simuGetNumGVars", ())?;
        (0..count.unwrap_or(0).min(MOST_VARIABLES))
            .map(|variable| {
                let packed = self.call("simuGetGVar", (variable, flight_mode))?;
                Ok(LiveVariable::from_packed(packed))
            })
            .collect()
    }

    /// Has the module copy a list of values, and returns how many it copied.
    fn copy_values(&mut self, function: &str, most: u32) -> Result<u32> {
        let parameters = (self.values.address, most);
        let count: Option<u32> = self.call_if_there(function, parameters)?;
        Ok(count.unwrap_or(0).min(most))
    }

    fn copy_outputs(&mut self, function: &str) -> Result<Vec<i16>> {
        let count = self.copy_values(function, MOST_CHANNELS)?;
        let bytes = self.read(self.values, count * 2)?;
        Ok(bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|value| i16::from_le_bytes(*value))
            .collect())
    }

    fn copy_logical_switches(&mut self) -> Result<Vec<bool>> {
        let count = self.copy_values("simuCopyLogicalSwitches", MOST_LOGICAL_SWITCHES)?;
        let bytes = self.read(self.values, count)?;
        Ok(bytes.into_iter().map(|byte| byte != 0).collect())
    }
}

fn crashed(error: wasmtime::Error) -> Error {
    Error::Crashed(format!("{error:?}"))
}
