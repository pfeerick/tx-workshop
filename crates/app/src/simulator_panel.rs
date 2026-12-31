// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulated radio next to the table: switching it on and off, and comparing its model with the table's. `simulator_view` draws
//! it, and the main window does what changes the table.

use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, AsyncApp, Bounds, Context, Entity, EventEmitter, FocusHandle, MouseDownEvent, Pixels,
    Point, RenderImage, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window,
    prelude::*,
};
use gpui_component::slider::{SliderEvent, SliderState};
use tx_workshop_etx::EtxFile;
use tx_workshop_model::{
    ButtonKind, FlightMode, Hardware, KnobType, Model, Part, RadioChange, RadioFile, RadioSettings,
    SwitchLetter,
};
use tx_workshop_simulator::{
    Analog, Controls, Event, Firmware, Key, LiveValues, Position, Screen, Switch, TrimButton,
    fixed_position,
};

use tx_workshop_sound::{Player, Status, Volume};

use crate::card_picture::for_screen;
use crate::describe;
use crate::document::Document;
use crate::joystick::JoystickInput;
use crate::live_values::Kind;
use crate::moved_trims::{self, MovedTrim};
use crate::parts;
use crate::previews::Previews;
use crate::radio_document::RadioDocument;
use crate::session::{
    Places, Radio, RadioChanges, Readback, Result, SHORTEST_PRESS, Seen, Sent, Session, Snapshot,
};
use crate::simulators::Simulators;
use crate::workspace::sentence;
use crate::zoom::{self, Zoom, Zooms};

const REFRESH: Duration = Duration::from_millis(33);
/// The radio saves about a second after the last change.
const LOOK_FOR_CHANGES: Duration = Duration::from_secs(1);

/// What the main window has to do, because it involves the table.
#[derive(Clone, Debug)]
pub enum PanelEvent {
    /// Send the table's model to the radio.
    Send,
    /// Put the radio's changes in the table.
    Use(RadioChanges),
    /// Move only these trims in the table, which is all that was changed.
    UseTrims(RadioChanges, Vec<MovedTrim>),
    /// Ask what to keep: the table's version, or these changes.
    Compare(RadioChanges),
    /// Show the list of simulator modules.
    ShowSimulators,
    /// Show where to get a voice.
    ShowPacks,
    /// Show the panel in a window of its own.
    PopOut,
    /// Show the panel next to the table again.
    PutBack,
}

/// How the table's model compares with the radio's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sync {
    #[default]
    Same,
    TableChanged,
    RadioChanged,
    BothChanged,
    /// The app can't edit this model, so it leaves it alone.
    NotEditable,
}

/// A press on a knob. Places are in parts of the knob's size.
#[derive(Clone, Copy, Default)]
struct Grab {
    from: (f32, f32),
    /// Where the mouse was when it last turned the knob.
    at: (f32, f32),
    /// Whether it was more than a click.
    has_turned: bool,
}

/// How far the mouse turns a knob if it moves by the knob's size.
const KNOB_SPEED: f32 = 2048. / 3.;
/// How near its middle a knob clicks.
const CLICK: f32 = 40.;
/// How far a mouse can move during a click, in parts of the knob's size.
const JITTER: f32 = 0.06;

/// A control that the mouse is moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    Screen,
    LeftStick,
    RightStick,
    /// Something that moves in one direction, such as a knob or a car's wheel.
    Slider(Analog),
    /// One that goes up and down.
    Upright(Analog),
    /// A round knob, which turns by how far the mouse moves.
    Turn(Analog),
}

impl Drag {
    fn inputs(self) -> Vec<Analog> {
        match self {
            Drag::Screen => Vec::new(),
            Drag::LeftStick => vec![Analog::LeftStickAcross, Analog::LeftStickUp],
            Drag::RightStick => vec![Analog::RightStickAcross, Analog::RightStickUp],
            Drag::Slider(input) | Drag::Upright(input) | Drag::Turn(input) => vec![input],
        }
    }
}

/// Something that is held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Press {
    Key(Key),
    /// SW1 to SW6, counted from 0.
    Button(u8),
    Trim(TrimButton),
}

/// What holds something down, and has to let go of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Mouse,
    Keyboard,
    Joystick,
}

struct OpenModel {
    /// The card's folder.
    folder: PathBuf,
    /// The file that the folder belongs to, if it isn't a card.
    file: Option<EtxFile>,
    document: Entity<Document>,
    /// The radio's own settings.
    radio: Entity<RadioDocument>,
    _observers: [Subscription; 2],
}

pub struct SimulatorPanel {
    places: Places,
    pub(crate) simulators: Entity<Simulators>,
    model: Option<OpenModel>,
    pub(crate) hardware: Hardware,
    /// Whether the card is from a radio that the app knows.
    pub(crate) is_known: bool,
    /// 0 for mode 1 to 3 for mode 4.
    pub(crate) stick_mode: u8,
    /// The module that the radio was last switched on with.
    firmware: Option<Firmware>,
    session: Option<Session>,
    radio: Option<Radio>,
    /// What is being done in the background, in words.
    pub(crate) busy: Option<SharedString>,
    pub(crate) error: Option<SharedString>,
    /// What someone changed on the radio.
    radio_changes: Option<RadioChanges>,
    /// Those that the table doesn't have yet, if trims are all that was changed
    /// on the radio.
    pub(crate) moved_trims: Vec<MovedTrim>,
    pub(crate) other_model: Option<String>,
    /// The radio's own settings, as the simulated radio has them.
    radio_settings: Option<RadioFile>,
    /// Those that someone changed there and not in the app.
    pub(crate) changed_settings: Vec<RadioChange>,
    /// Whether the simulated radio's own settings can't be read, for example
    /// because it stopped while it wrote them.
    pub(crate) has_damaged_settings: bool,
    /// Whether the app has edits of them that the simulated radio hasn't got.
    pub(crate) has_new_settings: bool,
    pub(crate) sync: Sync,
    /// The channels that were changed on the radio, in words.
    pub(crate) changed: String,
    /// Counts what makes work in the background out of date.
    generation: u64,
    pub(crate) controls: Controls,
    pub(crate) hold_sticks: bool,
    /// The switches that stay where they are put, although they spring back.
    held: HashSet<SwitchLetter>,
    /// The switches that are held down, and since when.
    held_down: HashMap<SwitchLetter, (Holder, Instant)>,
    drag: Option<Drag>,
    /// Where the control was when the drag began. A note that appears above it can
    /// push it down.
    dragged_in: Bounds<Pixels>,
    /// The last press on a knob.
    grab: Grab,
    /// The knob that was turned last, and where it would be if it didn't click in
    /// its middle.
    turned: Option<(Analog, f32)>,
    /// The knob that the person moved the mouse to.
    pub(crate) pointed_at: Option<Analog>,
    /// When the finger went down on the radio's screen.
    touched: Option<Instant>,
    pressed: HashMap<Press, (Holder, Instant)>,
    /// Scrolling that doesn't add up to a step of the wheel yet, in pixels.
    pub(crate) scrolled: f32,
    screen: Option<Arc<Screen>>,
    pub(crate) picture: Option<Arc<RenderImage>>,
    /// How often the picture repeats each dot, across and down.
    repeats: u32,
    zooms: Zooms,
    /// Plays the sound of the radio that is on.
    player: Option<Player>,
    pub(crate) volume: Volume,
    pub(crate) volume_slider: Entity<SliderState>,
    /// Why the radio can't be heard.
    pub(crate) no_sound: Option<SharedString>,
    /// Where the part of a large screen is that is shown.
    pub(crate) scroll: ScrollHandle,
    /// The flight modes of the model that the radio runs.
    pub(crate) flight_modes: Vec<FlightMode>,
    /// What the radio works out, and nothing while it is off.
    pub(crate) live: LiveValues,
    /// What a narrow panel shows of it.
    pub(crate) live_kind: Kind,
    pub(crate) joystick: JoystickInput,
    /// Of the radio's screen.
    pub(crate) focus: FocusHandle,
    /// Of the whole panel, with everything in it.
    pub(crate) inside: FocusHandle,
    pub(crate) has_own_window: bool,
    _blur: [Subscription; 2],
    _refresh: Option<Task<()>>,
    _watch: Option<Task<()>>,
    _volume: Subscription,
    _subscriptions: [Subscription; 2],
}

/// Why the radio can't be heard, if there is a reason.
pub fn why_silent(status: Status) -> Option<SharedString> {
    match status {
        Status::NoDevice => Some("No speakers or headphones found".into()),
        Status::Failed(reason) => Some(format!("The sound doesn't work: {reason}").into()),
        _ => None,
    }
}

const SWITCHING_ON: &str = "Switching on";

impl EventEmitter<PanelEvent> for SimulatorPanel {}

impl SimulatorPanel {
    pub fn new(
        simulators: Entity<Simulators>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SimulatorPanel {
        let places = cx.global::<Places>().clone();
        // The copy of the card has a person's files, so don't leave it behind.
        let quit = cx.on_app_quit(|this, _| {
            this.player = None;
            this.radio = None;
            this.session = None;
            async {}
        });
        // For the panel to have some radio before a card is opened.
        let hardware = RadioSettings::from_bytes(b"").hardware().clone();
        let (focus, inside) = (cx.focus_handle(), cx.focus_handle());
        let blur = release_on_blur(&focus, &inside, window, cx);
        let modules = cx.observe(&simulators, |_, _, cx| cx.notify());
        let volume = Volume::load(&places.sound);
        Previews::set_up(volume.clone(), cx);
        let volume_slider = cx.new(|_| {
            let percent = f32::from(volume.percent());
            (SliderState::new().min(0.).max(100.).step(5.)).default_value(percent)
        });
        let follow_volume = cx.subscribe(&volume_slider, |this, _, event, cx| match event {
            // Heard at once, but only written when the slider is let go.
            SliderEvent::Change(value) => {
                this.volume.set_percent(value.end().round() as u8);
                cx.notify();
            }
            SliderEvent::Release(_) => this.keep_volume(),
        });
        SimulatorPanel {
            player: None,
            volume,
            volume_slider,
            no_sound: None,
            _volume: follow_volume,
            zooms: Zooms::read(&places.zoom),
            model: None,
            stick_mode: 1,
            controls: middle(&hardware),
            hardware,
            is_known: true,
            firmware: None,
            session: None,
            radio: None,
            busy: None,
            error: None,
            radio_changes: None,
            moved_trims: Vec::new(),
            other_model: None,
            radio_settings: None,
            changed_settings: Vec::new(),
            has_new_settings: false,
            has_damaged_settings: false,
            sync: Sync::Same,
            changed: String::new(),
            generation: 0,
            hold_sticks: false,
            held: HashSet::new(),
            held_down: HashMap::new(),
            drag: None,
            dragged_in: Bounds::default(),
            grab: Grab::default(),
            turned: None,
            pointed_at: None,
            touched: None,
            pressed: HashMap::new(),
            scrolled: 0.,
            screen: None,
            picture: None,
            repeats: 1,
            scroll: ScrollHandle::new(),
            live: LiveValues::default(),
            flight_modes: Vec::new(),
            live_kind: Kind::default(),
            joystick: JoystickInput::new(places.joysticks.clone()),
            focus,
            inside,
            has_own_window: false,
            places,
            _blur: blur,
            _refresh: None,
            _watch: None,
            _subscriptions: [quit, modules],
            simulators,
        }
    }

    /// Gets ready to be shown in another window. The radio keeps running.
    pub fn move_to(&mut self, own_window: bool, window: &mut Window, cx: &mut Context<Self>) {
        // The old window won't tell when a key or the mouse is let go.
        self.release_all(Holder::Keyboard, cx);
        self.release_all(Holder::Mouse, cx);
        self.end_drag(cx);
        self.focus = cx.focus_handle();
        self.inside = cx.focus_handle();
        self._blur = release_on_blur(&self.focus, &self.inside, window, cx);
        self.has_own_window = own_window;
        cx.notify();
    }

    pub fn is_on(&self) -> bool {
        self.radio.is_some()
    }

    pub fn has_model(&self) -> bool {
        self.model.is_some()
    }

    /// Whether switching the radio off for good would lose someone's changes.
    /// Moved trims don't count, because that would be nearly always. They stay
    /// when it is switched on again.
    pub fn has_radio_changes(&self) -> bool {
        let model = self.radio_changes.is_some()
            && matches!(self.sync, Sync::RadioChanged | Sync::BothChanged);
        model || !self.changed_settings.is_empty()
    }

    pub(crate) fn document(&self) -> Option<&Entity<Document>> {
        Some(&self.model.as_ref()?.document)
    }

    fn table<'a>(&self, cx: &'a App) -> Option<&'a Model> {
        Some(self.document()?.read(cx).model())
    }

    /// The model that the radio runs, unless someone selected another one there.
    fn radio_model<'a>(&'a self, cx: &'a App) -> Option<&'a Model> {
        if self.other_model.is_some() {
            return None;
        }
        let changed = self.radio_changes.as_ref().map(|changes| &*changes.model);
        let session = self.session.as_ref();
        let sent = session.and_then(|session| session.sent.as_ref());
        changed.or(sent).or_else(|| self.table(cx))
    }

    /// The channels that have mixes in the table, counted from 0.
    pub fn used_channels(&self, cx: &App) -> Vec<usize> {
        let mixes = self.table(cx).map(Model::mixes).unwrap_or_default();
        let mut used: Vec<_> = (mixes.iter())
            .filter_map(|mix| usize::try_from(mix.channel?).ok())
            .collect();
        // Another model, or a change on the radio, can move others.
        let moved = |values: &[i16]| {
            let values = values.iter().enumerate();
            let moved = values.filter(|(_, value)| **value != 0);
            moved.map(|(channel, _)| channel).collect::<Vec<_>>()
        };
        used.extend(moved(&self.live.channels));
        used.extend(moved(&self.live.mixes));
        used.sort_unstable();
        used.dedup();
        used
    }

    /// Follows the main window to another card or model. A radio that runs the
    /// same model keeps running.
    pub fn show_model(
        &mut self,
        opened: Option<(PathBuf, Entity<Document>)>,
        file: Option<EtxFile>,
        radio: &Entity<RadioDocument>,
        cx: &mut Context<Self>,
    ) {
        let settings = &radio.read(cx).settings().clone();
        let path = opened
            .as_ref()
            .map(|(_, document)| document.read(cx).model().path().to_owned());
        let same = path.is_some() && path.as_deref() == self.table(cx).map(Model::path);
        // A radio that is on goes on with another model of the same card.
        let stays_on = !same
            && (self.is_on() || self.busy.as_deref() == Some(SWITCHING_ON))
            && match (&self.model, &opened) {
                (Some(model), Some((folder, _))) => model.folder == *folder,
                _ => false,
            };
        if !same {
            self.reset(cx);
            self.error = None;
            self.stick_mode = settings.stick_mode().unwrap_or(1);
            self.held.clear();
            self.show_radio(settings);
            self.controls = middle(&self.hardware);
            self.controls.set_analog(self.throttle(), -1024);
            self.give_back_to_joystick();
            self.joystick_for_radio(cx);
        }
        self.model = opened.map(|(folder, document)| OpenModel {
            _observers: [
                cx.observe(&document, |this, _, cx| this.compare(cx)),
                cx.observe(radio, |this, radio, cx| {
                    let settings = radio.read(cx).settings().clone();
                    this.show_settings(&settings, cx);
                    this.compare_settings(cx);
                }),
            ],
            folder,
            file,
            document,
            radio: radio.clone(),
        });
        self.show_settings(settings, cx);
        self.compare(cx);
        self.compare_settings(cx);
        if stays_on {
            self.start(cx);
        }
    }

    /// Follows the settings that decide how the switches work.
    fn show_settings(&mut self, settings: &RadioSettings, cx: &mut Context<Self>) {
        self.show_radio(settings);
        for switch in SwitchLetter::ALL {
            self.spring_back(switch, cx);
        }
        cx.notify();
    }

    fn show_radio(&mut self, settings: &RadioSettings) {
        if self.hardware.radio != settings.hardware().radio {
            self.controls = middle(settings.hardware());
            self.give_back_to_joystick();
        }
        self.hardware = settings.hardware().clone();
        self.is_known = settings.radio().is_some();
    }

    /// The stick direction that stays where it is put, as on a real radio.
    fn throttle(&self) -> Analog {
        match self.stick_mode {
            1 | 3 => Analog::LeftStickUp,
            _ => Analog::RightStickUp,
        }
    }

    /// Switches off without saving, and forgets the radio's copy of the card.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.radio_gone(cx);
        self.generation += 1;
        self.busy = None;
        self.radio_changes = None;
        self.other_model = None;
        self.radio_settings = None;
        self.changed_settings.clear();
        self.has_new_settings = false;
        self.has_damaged_settings = false;
        drop_later(self.session.take(), cx);
    }

    /// Clears what only a running radio has.
    fn radio_gone(&mut self, cx: &mut Context<Self>) {
        self.player = None;
        self.no_sound = None;
        drop_later(self.radio.take(), cx);
        self._refresh = None;
        self._watch = None;
        self.pressed.clear();
        self.drag = None;
        self.touched = None;
        self.screen = None;
        self.live = LiveValues::default();
        if let Some(picture) = self.picture.take() {
            cx.drop_image(picture, None);
        }
        cx.notify();
    }

    /// Runs `work` in the background, then `done` unless something made it out
    /// of date.
    fn run<T: Send + 'static>(
        &mut self,
        what: &'static str,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.busy = Some(what.into());
        self.error = None;
        self.generation += 1;
        let generation = self.generation;
        cx.notify();
        let work = cx.background_spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.busy = None;
                    done(this, result, cx);
                    this.compare(cx);
                    this.compare_settings(cx);
                } else {
                    drop_later(result, cx);
                }
            });
        })
        .detach();
    }

    fn fail(&mut self, error: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        cx.notify();
    }

    /// Whether there is a radio to show, or everything that it takes to switch
    /// one on.
    pub(crate) fn is_ready(&self, cx: &App) -> bool {
        self.is_on() || (self.is_known && self.simulators.read(cx).has(self.hardware.radio))
    }

    /// What is being done in the background, in words.
    pub(crate) fn work(&self, cx: &App) -> Option<SharedString> {
        let module = || self.simulators.read(cx).busy(self.hardware.radio);
        self.busy.clone().or_else(module)
    }

    // Switching on and off

    /// Switches the radio on, with a fresh copy of the card and the table's
    /// mixes. Trims that were moved on it before stay there, as on a real one.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.work(cx).is_some() || !self.is_ready(cx) || self.is_on() || self.has_radio_changes()
        {
            return;
        }
        let Some(model) = &self.model else { return };
        let (folder, file) = (model.folder.clone(), model.file.clone());
        let table = model.document.read(cx).model().clone();
        let mut moved = std::mem::take(&mut self.moved_trims);
        moved.retain(|trim| trim.is_untouched_in(&table));
        let settings = model.radio.read(cx).file().clone();
        let (firmware, changes) = self.simulators.read(cx).firmware(self.hardware.radio);
        let places = self.places.clone();
        let controls = self.controls.clone();
        let radio = self.hardware.radio;
        self.radio_changes = None;
        self.other_model = None;
        self.radio_settings = None;
        drop_later(self.session.take(), cx);
        self.run(
            SWITCHING_ON,
            move || -> Result<_> {
                let firmware = firmware.map_or_else(|| places.load(radio), Ok)?;
                let mut session = Session::prepare(&folder, &table, &settings, radio)?;
                session.move_trims(&moved);
                if let Some(file) = &file {
                    session.name_checklists(file)?;
                }
                session.give_voice(&places.packs);
                let radio = session.switch_on(&firmware, &controls, &[])?;
                Ok((firmware, session, radio))
            },
            move |this, result, cx| match result {
                Ok((firmware, session, radio)) => {
                    let kind = this.hardware.radio;
                    this.simulators.update(cx, |simulators, _| {
                        simulators.keep(kind, &firmware, changes);
                    });
                    this.firmware = Some(firmware);
                    this.session = Some(session);
                    this.switched_on(radio, cx);
                }
                Err(error) => this.fail(error, cx),
            },
            cx,
        );
    }

    fn switched_on(&mut self, radio: Radio, cx: &mut Context<Self>) {
        // They may have been moved while it was starting.
        for input in self.controls.inputs() {
            radio
                .simulator
                .set_analog(input, self.controls.analog(input));
        }
        for switch in self
            .hardware
            .switches()
            .filter_map(|switch| self.numbered(switch))
        {
            let position = self.controls.switch(switch);
            if radio.simulator.controls().switch(switch) != position {
                let _ = radio.simulator.set_switch(switch, position);
            }
        }
        // Tests don't make a noise.
        if cfg!(not(test)) {
            self.player = Some(Player::start(radio.simulator.sound(), &self.volume));
        }
        self.radio = Some(radio);
        self.refresh(cx);
        self._refresh = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH).await;
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        }));
        self._watch = Some(cx.spawn(async move |this, cx| watch(this, cx).await));
    }

    /// Lets the radio save, switches it off, and looks for changes once more.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let Some(radio) = self.radio.take() else {
            return;
        };
        self.radio_gone(cx);
        let session = self.session.clone();
        self.run(
            "Switching off",
            move || {
                let stopped = radio.simulator.stop().map_err(|error| error.to_string());
                (stopped, session.map(|session| session.look()))
            },
            |this, (stopped, read), cx| {
                if let Some(Ok(seen)) = read {
                    this.take_readback(seen);
                }
                if let Err(error) = stopped {
                    this.fail(
                        format!("The simulated radio didn't switch off properly. {error}"),
                        cx,
                    );
                }
            },
            cx,
        );
    }

    /// Restarts the radio with the table's model. `approved` is what the radio
    /// has that the person agreed to lose. When the radio is off, there is
    /// nothing to send them to, so this only drops the radio's changes. The
    /// radio's settings go with it, and `discard_settings` drops what was changed
    /// in them on the radio.
    pub fn send(
        &mut self,
        approved: Option<Box<Model>>,
        discard_settings: bool,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let Some(radio) = self.radio.take() else {
            if discard_settings {
                self.radio_settings = None;
                self.compare_settings(cx);
            } else {
                self.radio_changes = None;
                self.compare(cx);
            }
            return;
        };
        let settings = self.model.as_ref();
        let settings = settings.map(|model| model.radio.read(cx).file().clone());
        let (Some(mut session), Some(firmware), Some(table), Some(settings)) = (
            self.session.clone(),
            self.firmware.clone(),
            self.table(cx).cloned(),
            settings,
        ) else {
            self.radio = Some(radio);
            return;
        };
        let picture = self.picture.take();
        self.radio_gone(cx);
        // Shown until the radio is back.
        self.picture = picture;
        self.run(
            "Restarting the radio",
            move || {
                let settings = (&settings, discard_settings);
                let result = session.send(radio, &firmware, &table, approved.as_deref(), settings);
                let settings = session.settings().ok();
                (session, settings, result)
            },
            |this, (session, settings, result), cx| {
                this.session = Some(session);
                this.radio_settings = settings;
                this.radio_changes = None;
                match result {
                    Ok((radio, sent)) => {
                        this.switched_on(radio, cx);
                        match sent {
                            Sent::Done => {}
                            Sent::Conflict(changes) => {
                                this.radio_changes = Some(changes.clone());
                                cx.emit(PanelEvent::Compare(changes));
                            }
                            Sent::OtherModel(name) => this.other_model = Some(name),
                        }
                    }
                    Err(error) => {
                        this.radio_gone(cx);
                        this.fail(error, cx);
                    }
                }
            },
            cx,
        );
    }

    #[cfg(test)]
    pub fn prepare(&mut self, folder: &std::path::Path, table: &Model) {
        let radio = self.hardware.radio;
        let settings = tx_workshop_model::Card::open(folder)
            .unwrap()
            .radio_file()
            .unwrap();
        self.session = Some(Session::prepare(folder, table, &settings, radio).unwrap());
    }

    /// The labels of the model that the radio was given.
    pub fn sent_labels(&self) -> Option<Vec<String>> {
        Some(self.session.as_ref()?.sent.as_ref()?.labels())
    }

    /// The table has taken over what was changed in this model on the radio.
    pub fn changes_used(&mut self, model: Model, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.sent = Some(model);
        }
        // A look at the radio's files that has started compares with the old
        // model.
        self.generation += 1;
        self.radio_changes = None;
        self.compare(cx);
    }

    // Following the radio

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(radio) = &self.radio else { return };
        let crash = radio.events.try_iter().find_map(|event| match event {
            Event::Crashed(reason) => Some(reason),
            _ => None,
        });
        if let Some(reason) = crash {
            self.crashed(reason, cx);
            return;
        }
        let no_sound = self
            .player
            .as_ref()
            .and_then(|player| why_silent(player.status()));
        if no_sound != self.no_sound {
            self.no_sound = no_sound;
            cx.notify();
        }
        let simulator = &radio.simulator;
        let (live, screen) = (simulator.live_values(), simulator.screen());
        if live != self.live {
            self.live = live;
            cx.notify();
        }
        let is_new = match (&screen, &self.screen) {
            (Some(new), Some(old)) => !Arc::ptr_eq(new, old),
            (new, _) => new.is_some(),
        };
        if is_new {
            self.screen = screen;
            self.make_picture(cx);
            cx.notify();
        }
    }

    fn make_picture(&mut self, cx: &mut Context<Self>) {
        let screen = self.screen.as_deref();
        let picture = screen.and_then(|screen| picture(screen, self.repeats));
        if let Some(old) = std::mem::replace(&mut self.picture, picture) {
            cx.drop_image(old, None);
        }
    }

    /// Makes the picture sharp for this many of the computer's dots for each of
    /// the radio's.
    pub(crate) fn sharpen(&mut self, scale: f32, cx: &mut Context<Self>) {
        let repeats = zoom::repeats(scale, self.hardware.radio.screen);
        if repeats != self.repeats {
            self.repeats = repeats;
            self.make_picture(cx);
        }
    }

    pub(crate) fn zoom(&self) -> Zoom {
        match self.has_own_window {
            true => self.zooms.own_window,
            false => self.zooms.panel,
        }
    }

    /// The folder of the language that the running radio can't speak.
    pub(crate) fn missing_voice(&self) -> Option<&'static str> {
        self.radio.as_ref()?;
        self.session.as_ref()?.missing_voice()
    }

    pub(crate) fn mute(&mut self, muted: bool, cx: &mut Context<Self>) {
        self.volume.set_muted(muted);
        self.keep_volume();
        cx.notify();
    }

    fn keep_volume(&self) {
        if let Err(error) = self.volume.save(&self.places.sound) {
            eprintln!("The volume wasn't saved: {error}");
        }
    }

    /// Changes the zoom where the panel is now, and remembers it.
    pub(crate) fn set_zoom(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        match self.has_own_window {
            true => self.zooms.own_window = zoom,
            false => self.zooms.panel = zoom,
        }
        if let Err(error) = self.zooms.write(&self.places.zoom) {
            eprintln!("The zoom wasn't saved: {error}");
        }
        cx.notify();
    }

    fn crashed(&mut self, reason: String, cx: &mut Context<Self>) {
        self.radio_gone(cx);
        let Some(session) = self.session.clone() else {
            return;
        };
        // What it had saved before may still hold changes.
        self.run(
            "Reading the radio's changes",
            move || session.look(),
            move |this, seen, cx| {
                if let Ok(seen) = seen {
                    this.take_readback(seen);
                }
                this.fail(format!("The simulated radio stopped working. {reason}"), cx);
            },
            cx,
        );
    }

    fn take_readback(&mut self, seen: Seen) {
        if seen.settings.is_some() {
            self.radio_settings = seen.settings;
        }
        self.other_model = None;
        self.radio_changes = None;
        match seen.model {
            Readback::Same => {}
            Readback::Changed(changes) => self.radio_changes = Some(changes),
            Readback::OtherModel(name) => self.other_model = Some(name),
        }
    }

    /// Works out how the table's model and the radio's compare.
    fn compare(&mut self, cx: &mut Context<Self>) {
        // The parts that were changed on the radio and not in the same way in
        // the table, since otherwise there is nothing to decide.
        let mut undecided: Vec<_> = match (&self.radio_changes, self.table(cx)) {
            (Some(changes), Some(table)) => (changes.parts.iter().copied())
                .filter(|part| !table.has_same_part(*part, &changes.model))
                .collect(),
            _ => Vec::new(),
        };
        self.moved_trims = Vec::new();
        if let (Some(changes), Some(table)) = (&self.radio_changes, self.table(cx))
            && let Some(Some(sent)) = self.session.as_ref().map(|session| &session.sent)
        {
            let mut moved = moved_trims::only_moved(sent, changes);
            if !moved.is_empty() {
                moved.retain(|trim| !trim.is_in(table));
                if moved.is_empty() {
                    undecided.clear();
                }
            }
            self.moved_trims = moved;
        }
        if undecided.is_empty()
            && self.table(cx).is_some()
            && let Some(changes) = self.radio_changes.take()
            && let Some(session) = &mut self.session
        {
            session.sent = Some(*changes.model);
        }
        let table = self.table(cx);
        let sent = self.session.as_ref().map(|session| &session.sent);
        self.sync = match (table, sent) {
            (Some(table), Some(Some(sent))) => {
                let on_radio = |part: &Part| {
                    if !self.moved_trims.is_empty() {
                        return false;
                    }
                    let changes = self.radio_changes.as_ref();
                    changes.is_some_and(|c| c.parts.contains(part) && !undecided.contains(part))
                };
                let edited = parts::differing(table, sent);
                // Moved trims are there to use or leave, and nothing to decide.
                let is_decided = undecided.is_empty() || !self.moved_trims.is_empty();
                match (edited.iter().all(on_radio), is_decided) {
                    (true, true) => Sync::Same,
                    (false, true) => Sync::TableChanged,
                    (true, false) => Sync::RadioChanged,
                    (false, false) => Sync::BothChanged,
                }
            }
            (Some(_), Some(None)) => Sync::NotEditable,
            _ => Sync::Same,
        };
        self.changed = match (sent, &self.radio_changes, &self.model) {
            (Some(Some(sent)), Some(changes), Some(open)) => {
                let document = open.document.read(cx);
                let (sent, radio) = (document.describe(sent), document.describe(&changes.model));
                let differences = describe::differences(&sent, &radio, &undecided);
                describe::changed(&undecided, &differences)
            }
            _ => String::new(),
        };
        let modes = self.radio_model(cx).map(Model::flight_modes);
        self.flight_modes = modes.unwrap_or_default();
        cx.notify();
    }

    /// The sticks do what the settings of the radio that is on say, which can
    /// differ from those in the app.
    fn follow_stick_mode(&mut self, cx: &mut Context<Self>) {
        let Some(model) = &self.model else { return };
        let session = self.session.as_ref().filter(|_| self.radio.is_some());
        let running = session.map(|session| {
            let changed = self.radio_settings.as_ref();
            changed.unwrap_or(&session.sent_settings)
        });
        let settings = match running.filter(|settings| !settings.is_damaged()) {
            Some(settings) => settings.settings(),
            None => model.radio.read(cx).settings().clone(),
        };
        self.stick_mode = settings.stick_mode().unwrap_or(1);
        self.show_channels(&settings, cx);
    }

    /// Works out how the radio's own settings compare with those in the app.
    fn compare_settings(&mut self, cx: &mut Context<Self>) {
        self.follow_stick_mode(cx);
        let (Some(model), Some(session)) = (&self.model, &self.session) else {
            return;
        };
        let mine = model.radio.read(cx).file();
        let sent = &session.sent_settings;
        let radio = self.radio_settings.as_ref().unwrap_or(sent);
        self.has_damaged_settings = radio.is_damaged() && !sent.is_damaged();
        if mine.is_damaged() {
            // Nothing can be changed here, so there is nothing to ask.
            self.changed_settings.clear();
            self.has_new_settings = false;
            cx.notify();
            return;
        }
        self.changed_settings = mine.changes_in_simulator(sent, radio);
        self.has_new_settings = !radio.changes_in_simulator(sent, mine).is_empty();
        cx.notify();
    }

    /// Makes the changes to the radio's own settings in the app too.
    pub(crate) fn use_settings(&mut self, cx: &mut Context<Self>) {
        let (Some(model), Some(session), Some(theirs)) =
            (&self.model, &mut self.session, &self.radio_settings)
        else {
            return;
        };
        let changes = std::mem::take(&mut self.changed_settings);
        let result = (model.radio).update(cx, |radio, cx| {
            cx.notify();
            radio.edit(|file| file.take_over(&changes, theirs))
        });
        let result = result.and_then(|()| session.sent_settings.take_over(&changes, theirs));
        if let Err(error) = result {
            self.fail(
                format!("These settings can't be used. {}", sentence(&error)),
                cx,
            );
        }
        self.compare_settings(cx);
    }

    /// Asks for the trims that were moved on the radio to be moved in the table.
    pub(crate) fn ask_to_use_trims(&mut self, cx: &mut Context<Self>) {
        if let Some(changes) = self.radio_changes.clone()
            && !self.moved_trims.is_empty()
        {
            cx.emit(PanelEvent::UseTrims(changes, self.moved_trims.clone()));
        }
    }

    /// Asks for the radio's changes to be put in the table.
    pub(crate) fn ask_to_use(&mut self, cx: &mut Context<Self>) {
        if let Some(changes) = self.radio_changes.clone() {
            cx.emit(PanelEvent::Use(changes));
        }
    }

    pub(crate) fn ask_to_compare(&mut self, cx: &mut Context<Self>) {
        if let Some(changes) = self.radio_changes.clone() {
            cx.emit(PanelEvent::Compare(changes));
        }
    }

    /// Drops the changes made on the radio, which the person has seen named.
    pub(crate) fn discard_radio_changes(&mut self, cx: &mut Context<Self>) {
        let approved = self.radio_changes.clone().map(|changes| changes.model);
        self.send(approved, false, cx);
    }

    pub(crate) fn discard_settings(&mut self, cx: &mut Context<Self>) {
        self.send(None, true, cx);
    }

    // The controls

    pub(crate) fn set_switch(
        &mut self,
        switch: SwitchLetter,
        position: Position,
        cx: &mut Context<Self>,
    ) {
        let Some(switch) = self.numbered(switch) else {
            return;
        };
        self.controls.set_switch(switch, position);
        if let Some(radio) = &self.radio {
            let _ = radio.simulator.set_switch(switch, position);
        }
        cx.notify();
    }

    /// The simulator's number for a switch.
    pub(crate) fn numbered(&self, switch: SwitchLetter) -> Option<Switch> {
        self.hardware.radio.switch_number(switch).map(Switch)
    }

    /// The buttons to show, counted from 1. Some switches are one too, but one
    /// that springs back is easier to use as a switch.
    pub(crate) fn shown_buttons(&self, cx: &App) -> Vec<u8> {
        let radio = self.hardware.radio;
        let as_set = |table: &Model| table.buttons(radio);
        let set = self.table(cx).map(as_set).unwrap_or_default();
        let is_button = |number: &u8| {
            let Some(switch) = radio.button_switch(*number) else {
                return true;
            };
            let button = set.iter().find(|button| button.number == *number);
            let has_own_type = button.is_some_and(|button| button.kind != Some(ButtonKind::Radio));
            has_own_type || !self.hardware.springs_back(switch)
        };
        (1..=radio.button_count()).filter(is_button).collect()
    }

    /// Where a switch is now.
    pub(crate) fn switch_position(&self, switch: SwitchLetter) -> Position {
        self.numbered(switch)
            .map_or(Position::Up, |switch| self.controls.switch(switch))
    }

    pub(crate) fn is_held(&self, switch: SwitchLetter) -> bool {
        self.held.contains(&switch)
    }

    /// Makes a switch that springs back stay where it is put, or lets it go.
    pub(crate) fn set_held(&mut self, switch: SwitchLetter, held: bool, cx: &mut Context<Self>) {
        if held {
            self.held.insert(switch);
        } else {
            self.held.remove(&switch);
        }
        self.spring_back(switch, cx);
        cx.notify();
    }

    pub(crate) fn press_switch(
        &mut self,
        switch: SwitchLetter,
        position: Position,
        holder: Holder,
        cx: &mut Context<Self>,
    ) {
        // A key that is held down repeats.
        let held = self.held_down.entry(switch);
        held.or_insert_with(|| (holder, cx.background_executor().now()));
        if self.switch_position(switch) != position {
            self.set_switch(switch, position, cx);
        }
    }

    /// Lets go, but not so soon that the radio misses the press. Nothing happens
    /// if something else holds it.
    pub(crate) fn release_switch(
        &mut self,
        switch: SwitchLetter,
        holder: Holder,
        cx: &mut Context<Self>,
    ) {
        let held = self.held_down.get(&switch);
        let Some((_, since)) = held.copied().filter(|(by, _)| *by == holder) else {
            return;
        };
        self.held_down.remove(&switch);
        let rest = SHORTEST_PRESS.saturating_sub(cx.background_executor().now() - since);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(rest).await;
            let _ = this.update(cx, |this, cx| this.spring_back(switch, cx));
        })
        .detach();
    }

    /// Puts a switch up if nothing keeps it from springing back.
    fn spring_back(&mut self, switch: SwitchLetter, cx: &mut Context<Self>) {
        if self.hardware.springs_back(switch)
            && !self.is_held(switch)
            && !self.held_down.contains_key(&switch)
            && self.switch_position(switch) != Position::Up
        {
            let number = self.numbered(switch);
            match number.is_some_and(|number| self.joystick.holds_down(number)) {
                // It did so before, but something else held the switch, or its type
                // was another one.
                true => {
                    let held = (Holder::Joystick, cx.background_executor().now());
                    self.held_down.insert(switch, held);
                }
                false => self.set_switch(switch, Position::Up, cx),
            }
        }
    }

    pub(crate) fn scroll(&mut self, steps: i32) {
        if let Some(radio) = &self.radio
            && steps != 0
        {
            let _ = radio.simulator.scroll(steps);
        }
    }

    pub(crate) fn press(&mut self, press: Press, holder: Holder, cx: &mut Context<Self>) {
        let Some(radio) = &self.radio else { return };
        if let Entry::Vacant(free) = self.pressed.entry(press) {
            free.insert((holder, cx.background_executor().now()));
            set_pressed(radio, press, true);
            cx.notify();
        }
    }

    /// Lets go, but not so soon that the radio misses the press. Nothing happens
    /// if something else holds it.
    pub(crate) fn release(&mut self, press: Press, holder: Holder, cx: &mut Context<Self>) {
        let held = self.pressed.get(&press);
        let Some((_, since)) = held.copied().filter(|(by, _)| *by == holder) else {
            return;
        };
        self.pressed.remove(&press);
        cx.notify();
        let rest = SHORTEST_PRESS.saturating_sub(cx.background_executor().now() - since);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(rest).await;
            let _ = this.update(cx, |this, _| {
                if !this.pressed.contains_key(&press)
                    && let Some(radio) = &this.radio
                {
                    set_pressed(radio, press, false);
                }
            });
        })
        .detach();
    }

    pub(crate) fn release_all(&mut self, holder: Holder, cx: &mut Context<Self>) {
        for press in self.pressed.keys().copied().collect::<Vec<_>>() {
            self.release(press, holder, cx);
        }
        for switch in self.held_down.keys().copied().collect::<Vec<_>>() {
            self.release_switch(switch, holder, cx);
        }
    }

    pub(crate) fn is_pressed(&self, press: Press) -> bool {
        self.pressed.contains_key(&press)
    }

    pub(crate) fn is_dragging(&self, what: Drag) -> bool {
        self.drag == Some(what)
    }

    /// The mouse went down on a control.
    pub(crate) fn begin_drag(
        &mut self,
        what: Drag,
        bounds: Bounds<Pixels>,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.dragged_in = bounds;
        let (x, y) = part(event.position, bounds);
        let Drag::Turn(input) = what else {
            return self.drag_to(what, x, y, cx);
        };
        let grab = Grab {
            from: (x, y),
            at: (x, y),
            has_turned: false,
        };
        let last = std::mem::replace(&mut self.grab, grab);
        // Some systems also count two quick pulls as a double click.
        if event.click_count == 2 && !last.has_turned {
            self.turned = None;
            self.set_analog(input, 0);
            self.leave(vec![input]);
        } else {
            self.drag = Some(what);
        }
        cx.notify();
    }

    /// The mouse moved while it was down. `bounds` is where the control is now.
    pub(crate) fn drag_on(
        &mut self,
        what: Drag,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let bounds = match what {
            Drag::Screen => bounds,
            // It would jump if it was pushed down meanwhile.
            _ => self.dragged_in,
        };
        let (x, y) = part(position, bounds);
        self.drag_to(what, x, y, cx);
    }

    /// Moves a control to a place in its area. `x` goes from 0 on the left to 1
    /// on the right, and `y` from 0 at the top to 1 at the bottom.
    pub(crate) fn drag_to(&mut self, what: Drag, x: f32, y: f32, cx: &mut Context<Self>) {
        self.drag = Some(what);
        if let Drag::Turn(input) = what {
            // It goes on from where it is, wherever the mouse is on it.
            let Grab { from, at, .. } = self.grab;
            self.grab.at = (x, y);
            self.grab.has_turned |= (x - from.0).abs().max((y - from.1).abs()) > JITTER;
            self.turn(input, ((x - at.0) - (y - at.1)) * KNOB_SPEED);
            cx.notify();
            return;
        }
        let (x, y) = (x.clamp(0., 1.), y.clamp(0., 1.));
        let across = (x * 2048.).round() as i16 - 1024;
        let up = 1024 - (y * 2048.).round() as i16;
        match what {
            Drag::Screen => {
                self.touched
                    .get_or_insert_with(|| cx.background_executor().now());
                if let (Some(radio), Some(screen)) = (&self.radio, &self.screen) {
                    let place = |part: f32, size: u32| (part * (size - 1) as f32).round() as u16;
                    let _ = radio
                        .simulator
                        .touch(place(x, screen.width), place(y, screen.height));
                }
            }
            Drag::LeftStick => {
                self.set_analog(Analog::LeftStickAcross, across);
                self.set_analog(Analog::LeftStickUp, up);
            }
            Drag::RightStick => {
                self.set_analog(Analog::RightStickAcross, across);
                self.set_analog(Analog::RightStickUp, up);
            }
            Drag::Slider(input) => self.set_analog(input, across),
            Drag::Upright(input) => self.set_analog(input, up),
            Drag::Turn(_) => {}
        }
        cx.notify();
    }

    /// Turns a knob from where it is, to the right if `by` is above 0.
    fn turn(&mut self, input: Analog, by: f32) {
        let now = self.controls.analog(input);
        let place = match self.turned {
            Some((knob, place)) if knob == input && self.clicked(input, place) == now => place,
            _ => now.into(),
        };
        let place = (place + by).clamp(-1024., 1024.);
        self.turned = Some((input, place));
        self.set_analog(input, self.clicked(input, place));
    }

    /// Where a knob stops. Some click in their middle, which is easy to find then.
    fn clicked(&self, input: Analog, place: f32) -> i16 {
        let has_click = matches!(input, Analog::Knob(number)
            if self.hardware.knob_type(number.into()) == KnobType::KnobWithCentre);
        match has_click && place.abs() <= CLICK {
            true => 0,
            false => place.round() as i16,
        }
    }

    pub(crate) fn scroll_knob(&mut self, input: Analog, by: f32, cx: &mut Context<Self>) {
        self.turn(input, by);
        self.leave(vec![input]);
        cx.notify();
    }

    pub(crate) fn end_drag(&mut self, cx: &mut Context<Self>) {
        let sticks = match self.drag.take() {
            Some(Drag::Screen) => {
                // Like a key, not so soon that the radio misses it.
                let since = self
                    .touched
                    .take()
                    .unwrap_or_else(|| cx.background_executor().now());
                let rest = SHORTEST_PRESS.saturating_sub(cx.background_executor().now() - since);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(rest).await;
                    let _ = this.update(cx, |this, _| {
                        if !this.is_dragging(Drag::Screen)
                            && let Some(radio) = &this.radio
                        {
                            let _ = radio.simulator.release_touch();
                        }
                    });
                })
                .detach();
                return;
            }
            Some(drag) => drag.inputs(),
            None => return,
        };
        self.leave(sticks);
        cx.notify();
    }

    /// The mouse no longer moves these.
    fn leave(&mut self, inputs: Vec<Analog>) {
        match self.hold_sticks {
            true => self.take_from_joystick(&inputs),
            false => self.let_go(inputs),
        }
    }

    pub(crate) fn is_dragged(&self, input: Analog) -> bool {
        self.drag.is_some_and(|drag| drag.inputs().contains(&input))
    }

    pub(crate) fn set_hold_sticks(&mut self, hold: bool, cx: &mut Context<Self>) {
        self.hold_sticks = hold;
        if !hold {
            self.give_back_to_joystick();
            self.let_go(self.controls.inputs().collect());
        }
        cx.notify();
    }

    /// Whether a control goes back to its middle by itself.
    fn is_sprung(&self, input: Analog) -> bool {
        match input {
            Analog::Knob(number) => matches!(
                self.hardware.knob_type(number.into()),
                KnobType::JoystickAcross | KnobType::JoystickUp
            ),
            _ => input != self.throttle(),
        }
    }

    /// Puts controls back where a joystick holds them, or where they spring to.
    pub(crate) fn let_go(&mut self, inputs: Vec<Analog>) {
        for input in inputs {
            let middle = self.is_sprung(input).then_some(0);
            if let Some(place) = self.joystick.position(input).or(middle)
                && self.controls.analog(input) != place
            {
                self.set_analog(input, place);
            }
        }
    }

    pub(crate) fn set_analog(&mut self, input: Analog, position: i16) {
        self.controls.set_analog(input, position);
        if let Some(radio) = &self.radio {
            radio.simulator.set_analog(input, position);
        }
    }
}

/// The release of a key goes elsewhere once the focus has left the radio's screen
/// or the panel, or the person has gone to another window.
fn release_on_blur(
    screen: &FocusHandle,
    panel: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<SimulatorPanel>,
) -> [Subscription; 2] {
    [
        cx.on_blur(screen, window, |this, _, cx| {
            this.release_all(Holder::Keyboard, cx);
        }),
        cx.on_focus_out(panel, window, |this, _, _, cx| {
            this.release_all(Holder::Keyboard, cx);
        }),
    ]
}

/// The radio's controls, with the sticks and knobs in the middle.
fn middle(hardware: &Hardware) -> Controls {
    let radio = hardware.radio;
    let mut controls = if radio.is_for_cars() {
        Controls::for_car(radio.knobs.len(), radio.switch_count())
    } else {
        Controls::new(radio.knobs.len(), radio.switch_count())
    };
    controls = controls.with_trims(radio.trims);
    // One with fixed positions is always at one of them.
    for (knob, _) in hardware.knobs() {
        if hardware.knob_type(knob) == KnobType::SixPositions {
            controls.set_analog(Analog::Knob(knob as u8), fixed_position(0));
        }
    }
    controls
}

/// How far a place is across and down, from 0 to 1 inside the bounds.
fn part(position: Point<Pixels>, bounds: Bounds<Pixels>) -> (f32, f32) {
    let from = position - bounds.origin;
    (from.x / bounds.size.width, from.y / bounds.size.height)
}

fn set_pressed(radio: &Radio, press: Press, down: bool) {
    // This only fails if the radio has just stopped, which `refresh` reports.
    let _ = match press {
        Press::Key(key) => radio.simulator.set_key(key, down),
        Press::Button(button) => radio.simulator.set_button(button, down),
        Press::Trim(button) => radio.simulator.set_trim_button(button, down),
    };
}

/// Drops something on a background thread. Ending a radio can take seconds.
fn drop_later<T: Send + 'static>(value: T, cx: &App) {
    cx.background_executor()
        .spawn(async move { drop(value) })
        .detach();
}

/// Repeats each dot `repeats` times, across and down.
fn picture(screen: &Screen, repeats: u32) -> Option<Arc<RenderImage>> {
    let pixels = zoom::repeat(&screen.to_rgba()?, screen.width, repeats);
    for_screen(screen.width * repeats, screen.height * repeats, pixels)
}

/// Looks every second whether the radio saved something, and reads it if so.
async fn watch(this: WeakEntity<SimulatorPanel>, cx: &mut AsyncApp) {
    let mut seen = Snapshot::default();
    loop {
        cx.background_executor().timer(LOOK_FOR_CHANGES).await;
        let Ok((session, generation)) =
            this.update(cx, |this, _| (this.session.clone(), this.generation))
        else {
            break;
        };
        let Some(session) = session else { continue };
        let before = seen.clone();
        let look = cx.background_spawn(async move {
            let now = session.snapshot();
            let read = (now != before).then(|| session.look());
            (now, read)
        });
        let (now, read) = look.await;
        match read {
            None => {}
            // Probably still being written, so look again next time.
            Some(Err(_)) => {}
            Some(Ok(seen_now)) => {
                let updated = this.update(cx, |this, cx| {
                    if this.generation == generation {
                        seen = now;
                        this.take_readback(seen_now);
                        this.compare(cx);
                        this.compare_settings(cx);
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use gpui::{
        Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point,
        px,
    };

    use tx_workshop_model::{ButtonEdit, RadioType, T15, TX16S_MK3};

    use super::*;
    use crate::session::tests::{STAND_IN, own_folder};
    use crate::test_card::TestCard;
    use crate::workspace::{MainWindow, tests as main_window};

    /// Opens a card in a window with the panel, for the stand-in module.
    pub fn open<'a>(
        card: &TestCard,
        has_module: bool,
        cx: &'a mut TestAppContext,
    ) -> (
        Entity<MainWindow>,
        Entity<SimulatorPanel>,
        &'a mut VisualTestContext,
    ) {
        let folder = own_folder();
        let places = Places {
            cards: "/no/such/folder/cards".into(),
            ..Places::in_folder(&folder)
        };
        if has_module {
            fs::create_dir_all(&places.modules).unwrap();
            fs::write(places.modules.join("simulator.wasm"), &*STAND_IN).unwrap();
        }
        cx.update(|cx| cx.set_global(places));
        let (main, cx) = main_window::open(card, cx);
        let panel = main_window::simulator(&main, cx);
        cx.run_until_parked();
        (main, panel, cx)
    }

    #[gpui::test]
    fn the_screen_can_be_larger_than_its_part(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(gpui::size(px(1400.), px(900.)));
        let sizes = |zoom, cx: &mut VisualTestContext| {
            panel.update(cx, |panel, cx| panel.set_zoom(zoom, cx));
            cx.run_until_parked();
            let part = cx.debug_bounds("screen-part").map(|bounds| bounds.size);
            (cx.debug_bounds("radio-screen").unwrap().size, part)
        };
        // With a border of one point.
        let own_size = gpui::size(px(482.), px(322.));
        assert_eq!(sizes(Zoom::Times(1), cx), (own_size, None));
        assert_eq!(sizes(Zoom::Fit, cx), (own_size, None));
        let (screen, part) = sizes(Zoom::Times(2), cx);
        assert_eq!(screen, gpui::size(px(962.), px(642.)));
        assert_eq!(part, Some(gpui::size(px(466.), px(604.))));
        // Its own window has a zoom of its own.
        panel.update(cx, |panel, _| {
            panel.has_own_window = true;
            assert_eq!(panel.zoom(), Zoom::Fit);
            let kept = Zooms::read(&panel.places.zoom);
            assert_eq!(kept.panel, Zoom::Times(2));
        });
    }

    pub fn switch_on(panel: &Entity<SimulatorPanel>, cx: &mut VisualTestContext) {
        panel.update(cx, |panel, cx| panel.start(cx));
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.error, None);
            assert!(panel.is_on());
        });
    }

    /// The settings of the radio that the open model is for.
    pub(crate) fn radio_of(
        panel: &Entity<SimulatorPanel>,
        cx: &mut VisualTestContext,
    ) -> Entity<RadioDocument> {
        panel.read_with(cx, |panel, _| panel.model.as_ref().unwrap().radio.clone())
    }

    /// The radio has a clock of its own, unlike the rest of a test.
    pub fn wait_until(
        what: &str,
        panel: &Entity<SimulatorPanel>,
        cx: &mut VisualTestContext,
        check: impl Fn(&SimulatorPanel) -> bool,
    ) {
        let started = Instant::now();
        while !panel.read_with(cx, |panel, _| check(panel)) {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "timed out waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(5));
            cx.executor().advance_clock(REFRESH);
            cx.run_until_parked();
        }
    }

    /// Changes the radio's copy of the model, as a person at the radio would.
    fn change_on_radio(
        panel: &Entity<SimulatorPanel>,
        from: &str,
        to: &str,
        cx: &mut VisualTestContext,
    ) {
        let path = panel.read_with(cx, |panel, _| panel.session.as_ref().unwrap().model_path());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from));
        fs::write(&path, text.replacen(from, to, 1)).unwrap();
    }

    #[gpui::test]
    async fn goes_on_with_another_model_of_the_card(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_model("model12.yml", "Other");
        let (main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        main_window::open_model(&main, "model12.yml", cx);
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.error, None);
            assert!(panel.is_on());
            let path = panel.session.as_ref().unwrap().model_path();
            assert!(path.ends_with("model12.yml"));
            assert_eq!(panel.other_model, None);
        });
    }

    #[gpui::test]
    async fn switches_spring_back_unless_held(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        let place = |selector, cx: &mut VisualTestContext| {
            cx.debug_bounds(selector).expect(selector).center()
        };
        let click = |selector, cx: &mut VisualTestContext| {
            let place = place(selector, cx);
            cx.simulate_click(place, Modifiers::none());
        };
        let position = |switch, cx: &mut VisualTestContext| {
            cx.executor().advance_clock(SHORTEST_PRESS);
            cx.run_until_parked();
            panel.read_with(cx, |panel, _| {
                let position = panel.switch_position(switch);
                let radio = panel.radio.as_ref().unwrap();
                assert_eq!(
                    radio
                        .simulator
                        .controls()
                        .switch(panel.numbered(switch).unwrap()),
                    position
                );
                position
            })
        };

        // SE springs back in this card's settings, and SF doesn't.
        let down = place("SE-Down", cx);
        cx.simulate_mouse_down(down, MouseButton::Left, Modifiers::none());
        assert_eq!(position(SwitchLetter::E, cx), Position::Down);
        let away = point(down.x + px(90.), down.y);
        cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::none());
        assert_eq!(position(SwitchLetter::E, cx), Position::Up);
        // A quick click lasts long enough for the radio.
        click("SE-Down", cx);
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.switch_position(SwitchLetter::E), Position::Down);
        });
        assert_eq!(position(SwitchLetter::E, cx), Position::Up);
        click("SF-Down", cx);
        assert_eq!(position(SwitchLetter::F, cx), Position::Down);
        assert_eq!(cx.debug_bounds("hold-SF"), None);

        // Locked, it stays until it is unlocked.
        click("hold-SE", cx);
        click("SE-Down", cx);
        assert_eq!(position(SwitchLetter::E, cx), Position::Down);
        click("hold-SE", cx);
        assert_eq!(position(SwitchLetter::E, cx), Position::Up);

        // The settings can change while the radio is on.
        card.change_radio("type: 2POS", "type: TOGGLE");
        main_window::look_for_changes(&main, cx);
        assert_eq!(position(SwitchLetter::F, cx), Position::Up);
        assert!(cx.debug_bounds("hold-SF").is_some());
    }

    #[gpui::test]
    async fn the_controls_reach_the_radio(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        wait_until("the screen", &panel, cx, |panel| panel.picture.is_some());

        // Mode 2, so the left stick starts at the bottom and stays where it is
        // put up and down, but not across.
        wait_until("the channels", &panel, cx, |panel| {
            panel.live.channels.get(..4) == Some(&[0, -1024, 0, 0])
        });
        let pad = cx.debug_bounds("LeftStick").expect("the stick is shown");
        cx.simulate_mouse_down(pad.center(), MouseButton::Left, Modifiers::none());
        let outside = point(pad.right() + px(50.), pad.top() - px(50.));
        cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
        wait_until("the stick", &panel, cx, |panel| {
            panel.live.channels.get(..2) == Some(&[1024, 1024])
        });
        cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
        wait_until("the release", &panel, cx, |panel| {
            panel.live.channels.get(..2) == Some(&[0, 1024])
        });

        let lit = |panel: &SimulatorPanel| {
            let buttons = panel.live.buttons.iter();
            buttons.map(|button| button.is_on).collect::<Vec<_>>()
        };
        let button = cx.debug_bounds("press-SW2").expect("the button is shown");
        cx.simulate_click(button.center(), Modifiers::none());
        wait_until("the button", &panel, cx, |panel| {
            lit(panel) == [false, true]
        });
        // Pressing a button turns the other one off. The first click left the
        // focus on SW2.
        panel.update(cx, |panel, cx| {
            panel.press(Press::Button(0), Holder::Mouse, cx);
            panel.release(Press::Button(0), Holder::Mouse, cx);
        });
        wait_until("the other button", &panel, cx, |panel| {
            lit(panel) == [true, false]
        });
        cx.executor().advance_clock(SHORTEST_PRESS);
        cx.simulate_keystrokes("space");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("space").unwrap(),
        });
        wait_until("the space bar", &panel, cx, |panel| {
            lit(panel) == [false, true]
        });

        let knob = cx.debug_bounds("S1").expect("the knob is shown");
        let end = point(knob.center().x, knob.center().y - px(70.));
        cx.simulate_mouse_down(knob.center(), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.controls.analog(Analog::Knob(0)), 1024);
        });

        let screen = cx
            .debug_bounds("radio-screen")
            .expect("the screen is shown");
        cx.simulate_mouse_down(screen.center(), MouseButton::Left, Modifiers::none());
        assert!(panel.read_with(cx, |panel, _| panel.is_dragging(Drag::Screen)));
        cx.simulate_mouse_up(screen.center(), MouseButton::Left, Modifiers::none());
        assert!(!panel.read_with(cx, |panel, _| panel.is_dragging(Drag::Screen)));

        // Less than a step of the radio's wheel, so it is kept for later.
        cx.simulate_event(ScrollEvent {
            position: screen.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-10.))),
            ..Default::default()
        });
        assert_eq!(panel.read_with(cx, |panel, _| panel.scrolled), 10.);

        panel.update(cx, |panel, cx| panel.stop(cx));
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| {
            assert!(!panel.is_on() && panel.error.is_none() && panel.picture.is_none());
        });
    }

    #[gpui::test]
    async fn sends_the_tables_mixes(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let original = card.read();
        let (main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        assert_eq!(panel.read_with(cx, |panel, _| panel.sync), Sync::Same);
        main_window::set_first_weight(&main, 80, cx);
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.sync),
            Sync::TableChanged
        );
        panel.update(cx, |_, cx| cx.emit(PanelEvent::Send));
        cx.run_until_parked();
        let path = panel.read_with(cx, |panel, _| {
            assert!(panel.is_on());
            assert_eq!(panel.sync, Sync::Same);
            panel.session.as_ref().unwrap().model_path()
        });
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            original.replacen("weight: 100", "weight: 80", 1)
        );
        assert_eq!(card.read(), original, "nothing is saved to the card");
    }

    #[gpui::test]
    async fn brings_the_radios_mixes_to_the_table(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        change_on_radio(&panel, "weight: 50", "weight: 25", cx);
        wait_until("the change", &panel, cx, |panel| {
            panel.sync == Sync::RadioChanged
        });
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.changed, "mixes for CH1");
            assert!(panel.has_radio_changes());
        });
        assert_eq!(main_window::weights(&main, cx), ["100%", "50%", "100%"]);
        panel.update(cx, |panel, cx| panel.ask_to_use(cx));
        cx.run_until_parked();
        assert_eq!(main_window::weights(&main, cx), ["100%", "25%", "100%"]);
        cx.executor().advance_clock(LOOK_FOR_CHANGES * 2);
        cx.run_until_parked();
        assert_eq!(panel.read_with(cx, |panel, _| panel.sync), Sync::Same);
    }

    #[gpui::test]
    async fn trims_and_live_values_follow_the_radio(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_trims();
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(gpui::size(px(1400.), px(2000.)));
        let trims = |panel: &SimulatorPanel| [0, 1, 2, 3].map(|trim| panel.trim_text(trim));
        assert_eq!(panel.read_with(cx, |panel, _| trims(panel)), ["–"; 4]);
        switch_on(&panel, cx);
        wait_until("the trims", &panel, cx, |panel| trims(panel) == ["0"; 4]);

        for (button, after) in [
            ("trim-1-up", ["+2", "0", "0", "0"]),
            ("trim-2-down", ["+2", "-2", "0", "0"]),
            ("trim-3-up", ["+2", "-2", "+2", "0"]),
            ("trim-4-down", ["+2", "-2", "+2", "-2"]),
        ] {
            let place = cx.debug_bounds(button).unwrap().center();
            cx.simulate_click(place, Modifiers::none());
            wait_until(button, &panel, cx, |panel| trims(panel) == after);
            cx.executor().advance_clock(SHORTEST_PRESS);
            cx.run_until_parked();
        }

        let mode = |cx: &mut VisualTestContext| {
            panel.read_with(cx, |panel, cx| panel.flight_mode_label(cx))
        };
        assert_eq!(mode(cx).as_deref(), Some("FM0"));
        // The throttle comes down with both of these, and the mix is past 100%.
        for name in ["mixer-CH2", "output-CH2"] {
            assert!(cx.debug_bounds(name).is_some(), "{name}");
        }
        let show = |kind, cx: &mut VisualTestContext| {
            panel.update(cx, |panel, cx| {
                panel.live_kind = kind;
                cx.notify();
            });
            cx.run_until_parked();
        };
        show(Kind::LogicalSwitches, cx);
        for name in ["logical-L01-off", "logical-L02-on"] {
            assert!(cx.debug_bounds(name).is_some(), "{name}");
        }
        panel.update(cx, |panel, cx| {
            panel.set_switch(SwitchLetter::A, Position::Down, cx);
        });
        // This flight mode doesn't have the throttle's trim, which is next to
        // the left stick.
        wait_until("the flight mode", &panel, cx, |panel| {
            trims(panel) == ["+2", "–", "+2", "-2"]
        });
        cx.run_until_parked();
        assert_eq!(mode(cx).as_deref(), Some("FM1 Land"));
        for name in ["logical-L01-on", "logical-L02-off"] {
            assert!(cx.debug_bounds(name).is_some(), "{name}");
        }
        show(Kind::Variables, cx);
        for name in ["value-GV1", "value-GV2"] {
            assert!(cx.debug_bounds(name).is_some(), "{name}");
        }

        panel.update(cx, |panel, cx| panel.stop(cx));
        cx.run_until_parked();
        assert_eq!(panel.read_with(cx, |panel, _| trims(panel)), ["–"; 4]);
    }

    /// Run it with TX_WORKSHOP_MODULE set to the module of a T15 or another
    /// radio with sticks and a colour screen, and TX_WORKSHOP_BOARD to its name
    /// in the settings.
    #[gpui::test]
    #[ignore = "needs a real module"]
    async fn a_real_radio_saves_its_trims_without_a_question(cx: &mut TestAppContext) {
        let module = std::env::var_os("TX_WORKSHOP_MODULE").expect("set TX_WORKSHOP_MODULE");
        let board = std::env::var("TX_WORKSHOP_BOARD").unwrap_or_else(|_| "t15".into());
        let radio = RadioType::for_board(&board).unwrap();
        let card = TestCard::new();
        card.add_trims();
        card.change_radio("board: t15", &format!("board: {board}"));
        let (_main, panel, cx) = open(&card, true, cx);
        let simulators = panel.read_with(cx, |panel, _| panel.simulators.clone());
        simulators.update(cx, |all, cx| all.import(radio, module.into(), cx));
        cx.run_until_parked();
        switch_on(&panel, cx);
        let trims = |panel: &SimulatorPanel| [0, 1, 2, 3].map(|trim| panel.trim_text(trim));
        // The elevator's trim, on the right in mode 2.
        wait_until("the model", &panel, cx, |panel| {
            trims(panel) == ["0", "0", "+12", "0"]
        });
        let press = |cx: &mut VisualTestContext| {
            let press = Press::Trim(TrimButton { trim: 2, up: true });
            panel.update(cx, |panel, cx| panel.press(press, Holder::Mouse, cx));
            std::thread::sleep(SHORTEST_PRESS);
            panel.update(cx, |panel, cx| panel.release(press, Holder::Mouse, cx));
            cx.executor().advance_clock(SHORTEST_PRESS);
            cx.run_until_parked();
        };
        // The card wasn't written by a radio, so its first save also adds things.
        press(cx);
        wait_until("the first save", &panel, cx, |panel| {
            panel.has_radio_changes()
        });
        panel.update(cx, |panel, cx| panel.ask_to_use(cx));
        cx.run_until_parked();
        press(cx);
        wait_until("the trim", &panel, cx, |panel| trims(panel)[2] == "+16");
        wait_until("the file", &panel, cx, |panel| {
            assert!(!panel.has_radio_changes(), "{}", panel.changed);
            panel.moved_trims.len() == 1
        });
        let button = cx.debug_bounds("use-trims").unwrap().center();
        cx.simulate_click(button, Modifiers::none());
        cx.run_until_parked();
        panel.read_with(cx, |panel, cx| {
            let modes = panel.table(cx).unwrap().flight_modes();
            assert_eq!(modes[0].trims[1].value, 16);
            assert!(panel.moved_trims.is_empty() && !panel.has_radio_changes());
        });
    }

    #[gpui::test]
    async fn a_trim_that_another_flight_mode_lacks_has_no_value(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_trims();
        // FM1 has the throttle's trim of FM0, which has none.
        let none = "         2:\n            mode: 31\n";
        let text = card.read().replace(none, "");
        card.write(&text.replacen(
            "   1:\n      name: \"Land\"",
            &format!("{none}   1:\n      name: \"Land\""),
            1,
        ));
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(gpui::size(px(1400.), px(2000.)));
        let throttle = |panel: &SimulatorPanel| panel.trim_text(1);
        switch_on(&panel, cx);
        for (position, mode) in [(Position::Up, 0), (Position::Down, 1)] {
            panel.update(cx, |panel, cx| {
                panel.set_switch(SwitchLetter::A, position, cx);
            });
            wait_until("the flight mode", &panel, cx, |panel| {
                panel.live.flight_mode == Some(mode) && panel.trim_text(0) != "–"
            });
            assert_eq!(panel.read_with(cx, |panel, _| throttle(panel)), "–");
        }

        // Nothing is known of the flight modes of another model.
        panel.update(cx, |panel, cx| {
            panel.other_model = Some("model12.yml".into());
            panel.live_kind = Kind::LogicalSwitches;
            panel.compare(cx);
            assert_eq!(throttle(panel), "0");
            assert_eq!(panel.flight_mode_label(cx).as_deref(), Some("FM1"));
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("logical-L01-on").is_some());
        assert!(cx.debug_bounds("logical-L02-off").is_none());
    }

    #[gpui::test]
    async fn a_key_lets_go_wherever_the_focus_is(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(gpui::size(px(1400.), px(2000.)));
        switch_on(&panel, cx);
        let trim = Press::Trim(TrimButton { trim: 1, up: true });
        let place = cx.debug_bounds("trim-2-up").unwrap().center();
        let is_held = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            panel.read_with(cx, |panel, _| panel.is_pressed(trim))
        };
        let keystroke = gpui::Keystroke::parse("space").unwrap();
        let hold = |cx: &mut VisualTestContext| {
            cx.simulate_click(place, Modifiers::none());
            assert!(!is_held(cx));
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            assert!(is_held(cx));
        };
        hold(cx);
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: keystroke.clone(),
        });
        assert!(!is_held(cx));
        // The key goes up after Tab.
        hold(cx);
        cx.simulate_keystrokes("tab");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: keystroke.clone(),
        });
        assert!(!is_held(cx));
        // It goes up in another app.
        cx.update(|window, _| window.activate_window());
        hold(cx);
        cx.deactivate_window();
        assert!(!is_held(cx));

        // The mouse holds it although the focus leaves the radio's screen.
        cx.update(|window, _| window.activate_window());
        let screen = cx.debug_bounds("radio-screen").unwrap().center();
        cx.simulate_click(screen, Modifiers::none());
        cx.simulate_mouse_down(place, MouseButton::Left, Modifiers::none());
        assert!(is_held(cx));
        cx.simulate_mouse_up(place, MouseButton::Left, Modifiers::none());
        assert!(!is_held(cx));
    }

    #[gpui::test]
    async fn follows_the_stick_mode_of_the_radio_that_is_on(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let radio = panel.read_with(cx, |panel, _| panel.model.as_ref().unwrap().radio.clone());
        let set = |mode: &str, cx: &mut VisualTestContext| {
            radio.update(cx, |radio, cx| {
                let mode = tx_workshop_model::RadioValue::Choice(mode.into());
                radio.set(&["stickMode".into()], &mode).unwrap();
                cx.notify();
            });
            cx.run_until_parked();
        };
        let mode = |cx: &mut VisualTestContext| panel.read_with(cx, |panel, _| panel.stick_mode);
        assert_eq!(mode(cx), 1);
        set("0", cx);
        assert_eq!(mode(cx), 0);
        switch_on(&panel, cx);
        // It gets this one when it restarts.
        set("2", cx);
        assert_eq!(mode(cx), 0);
        panel.update(cx, |panel, cx| panel.send(None, false, cx));
        wait_until("the restart", &panel, cx, |panel| {
            panel.busy.is_none() && panel.is_on()
        });
        assert_eq!(mode(cx), 2);
    }

    #[gpui::test]
    async fn a_wide_window_shows_all_live_values(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_trims();
        let (_main, panel, cx) = open(&card, true, cx);
        panel.update(cx, |_, cx| cx.emit(PanelEvent::PopOut));
        cx.run_until_parked();
        let mut other = VisualTestContext::from_window(cx.windows()[1], cx);
        let shown = |width: f32, other: &mut VisualTestContext| {
            other.simulate_resize(gpui::size(px(width), px(900.)));
            other.run_until_parked();
            let kinds = ["output-CH1", "logical-L01-not known", "value-GV1"];
            (
                other.debug_bounds("RightStick").unwrap(),
                kinds.map(|name| other.debug_bounds(name)),
            )
        };
        let (stick, kinds) = shown(1000., &mut other);
        for place in kinds {
            let place = place.expect("all kinds are shown");
            assert!(place.left() > stick.right() && place.right() <= px(1000.));
        }
        // Else one kind at a time, below the controls.
        let (stick, [channel, switch, variable]) = shown(544., &mut other);
        assert!(channel.unwrap().top() > stick.bottom());
        assert!(switch.is_none() && variable.is_none());
    }

    #[gpui::test]
    async fn moved_trims_are_offered_without_asking(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_trims();
        let (main, panel, cx) = open(&card, true, cx);
        let trims = |cx: &mut VisualTestContext| {
            panel.read_with(cx, |panel, cx| {
                let modes = panel.table(cx).unwrap().flight_modes();
                [(0, 0), (0, 1), (1, 0)].map(|(mode, trim): (usize, usize)| {
                    let trims = modes[mode].trims;
                    trims[trim].value
                })
            })
        };
        switch_on(&panel, cx);
        let button = |cx: &mut VisualTestContext| cx.debug_bounds("trim-1-up").unwrap();
        let place = button(cx);
        change_on_radio(&panel, "value: 12", "value: 16", cx);
        change_on_radio(&panel, "value: 30", "value: -4", cx);
        wait_until("the trims", &panel, cx, |panel| {
            panel.moved_trims.len() == 2
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("moved-trims").is_some());
        assert_eq!(button(cx), place, "it stays where someone clicks it");
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.sync, Sync::Same);
            assert!(!panel.has_radio_changes(), "nothing has to be decided");
        });

        // An edit in the table doesn't undo them on the radio.
        main_window::set_first_weight(&main, 60, cx);
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.sync),
            Sync::TableChanged
        );
        panel.update(cx, |_, cx| cx.emit(PanelEvent::Send));
        wait_until("the restart", &panel, cx, |panel| {
            panel.is_on() && panel.sync == Sync::Same && panel.moved_trims.len() == 2
        });
        let is_on_radio = |cx: &mut VisualTestContext| {
            let path = panel.read_with(cx, |panel, _| panel.session.as_ref().unwrap().model_path());
            let text = fs::read_to_string(path).unwrap();
            text.contains("weight: 60") && text.contains("value: 16")
        };
        assert!(is_on_radio(cx));
        assert_eq!(trims(cx), [0, 12, 30]);

        // Nor does switching the radio off and on.
        panel.update(cx, |panel, cx| panel.stop(cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("moved-trims").is_some());
        switch_on(&panel, cx);
        assert!(is_on_radio(cx));
        wait_until("the trims again", &panel, cx, |panel| {
            panel.sync == Sync::Same && panel.moved_trims.len() == 2
        });
        cx.run_until_parked();

        let button = cx.debug_bounds("use-trims").unwrap().center();
        cx.simulate_click(button, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(trims(cx), [0, 16, -4]);
        assert_eq!(main_window::weights(&main, cx)[0], "60%");
        assert!(cx.debug_bounds("moved-trims").is_none());
        cx.executor().advance_clock(LOOK_FOR_CHANGES * 2);
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.sync, Sync::Same);
            assert!(panel.moved_trims.is_empty());
        });

        // With another change on the radio, there is something to decide.
        change_on_radio(&panel, "value: 16", "value: 20", cx);
        change_on_radio(&panel, "weight: 50", "weight: 25", cx);
        wait_until("the change", &panel, cx, |panel| {
            panel.sync == Sync::RadioChanged
        });
        panel.read_with(cx, |panel, _| {
            assert!(panel.has_radio_changes() && panel.moved_trims.is_empty());
        });
    }

    #[gpui::test]
    async fn remembers_the_volume(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let kept = |cx: &mut VisualTestContext| {
            let volume = panel.read_with(cx, |panel, _| Volume::load(&panel.places.sound));
            (volume.percent(), volume.is_muted())
        };
        assert_eq!(kept(cx), (100, false));
        let mute = cx.debug_bounds("mute").unwrap().center();
        cx.simulate_click(mute, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(kept(cx), (100, true));
        cx.simulate_click(mute, Modifiers::none());
        // In the middle of the slider.
        let slider = cx.debug_bounds("volume").unwrap().center();
        cx.simulate_click(slider, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(kept(cx), (50, false));
    }

    #[gpui::test]
    async fn the_radios_settings_go_both_ways(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.change_radio("stickMode: 1", "stickMode: 1\nspeakerVolume: 9");
        let file = card.folder.join("RADIO/radio.yml");
        let on_card = fs::read(&file).unwrap();
        let (_main, panel, cx) = open(&card, true, cx);
        let radio = panel.read_with(cx, |panel, _| panel.model.as_ref().unwrap().radio.clone());
        let volume = |cx: &mut VisualTestContext| {
            radio.read_with(cx, |radio, _| {
                let settings = radio.settings();
                let volume = settings.setting(&["speakerVolume"]).unwrap();
                volume.control.as_ref().unwrap().value()
            })
        };
        let set = |volume: i32, cx: &mut VisualTestContext| {
            radio.update(cx, |radio, cx| {
                let volume = tx_workshop_model::RadioValue::Number(volume);
                radio.set(&["speakerVolume".into()], &volume).unwrap();
                cx.notify();
            });
            cx.run_until_parked();
        };
        // An unsaved change is on the radio from the start.
        set(12, cx);
        switch_on(&panel, cx);
        let theirs = panel.read_with(cx, |panel, _| {
            let model = panel.session.as_ref().unwrap().model_path();
            let folder = model.ancestors().nth(2).unwrap();
            folder.join("RADIO/radio.yml")
        });
        let text = fs::read_to_string(&theirs).unwrap();
        assert!(text.contains("speakerVolume: 12"), "{text}");
        panel.read_with(cx, |panel, _| {
            assert!(!panel.has_new_settings && panel.changed_settings.is_empty());
        });

        // Then the radio saves another one.
        fs::write(
            &theirs,
            text.replace("speakerVolume: 12", "speakerVolume: 15"),
        )
        .unwrap();
        wait_until("the change", &panel, cx, |panel| {
            !panel.changed_settings.is_empty()
        });
        assert!(panel.read_with(cx, |panel, _| panel.has_radio_changes()));
        panel.update(cx, |panel, cx| panel.use_settings(cx));
        cx.run_until_parked();
        assert_eq!(volume(cx), Some(tx_workshop_model::RadioValue::Number(15)));
        assert!(!panel.read_with(cx, |panel, _| panel.has_radio_changes()));

        // One in the app needs the radio to restart.
        set(3, cx);
        assert!(panel.read_with(cx, |panel, _| panel.has_new_settings));
        panel.update(cx, |panel, cx| panel.send(None, false, cx));
        wait_until("the restart", &panel, cx, |panel| {
            panel.busy.is_none() && !panel.has_new_settings
        });
        let text = fs::read_to_string(&theirs).unwrap();
        assert!(text.contains("speakerVolume: 3"), "{text}");
        assert!(panel.read_with(cx, |panel, _| panel.is_on()));
        assert_eq!(
            fs::read(&file).unwrap(),
            on_card,
            "the card stays as it was"
        );

        // A radio that stopped while it wrote the file gets a whole one.
        fs::write(&theirs, "board: t15\nspeakerVol\0").unwrap();
        wait_until("the damage", &panel, cx, |panel| panel.has_damaged_settings);
        panel.read_with(cx, |panel, _| {
            assert!(panel.changed_settings.is_empty() && panel.other_model.is_none());
        });
        assert!(cx.debug_bounds("restart-damaged").is_some());
        panel.update(cx, |panel, cx| panel.send(None, false, cx));
        wait_until("the repair", &panel, cx, |panel| {
            panel.busy.is_none() && !panel.has_damaged_settings
        });
        let repaired = fs::read_to_string(&theirs).unwrap();
        assert!(repaired.contains("speakerVolume: 3"), "{repaired}");
        let same = |text: &str| RadioFile::from_bytes("", text.into()).settings();
        assert_eq!(
            same(&repaired).selected_model(),
            same(&text).selected_model()
        );
    }

    #[gpui::test]
    async fn an_output_from_the_radio_joins_edited_mixes(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.write(&format!(
            "{}limitData:\n   0:\n      max: -300\n",
            card.read()
        ));
        let (main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        main_window::set_first_weight(&main, 80, cx);
        change_on_radio(&panel, "max: -300", "max: -200", cx);
        wait_until("the change", &panel, cx, |panel| {
            panel.sync == Sync::BothChanged
        });
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.changed.clone()),
            "outputs (CH1)"
        );
        panel.update(cx, |panel, cx| panel.ask_to_use(cx));
        cx.run_until_parked();
        assert_eq!(main_window::weights(&main, cx)[0], "80%", "the edit stays");
        let max = main_window::document(&main, cx)
            .read_with(cx, |document, _| document.outputs()[0].max.clone());
        assert_eq!(max, "80%");
        // The mixes still have to go to the radio.
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.sync),
            Sync::TableChanged
        );
        panel.update(cx, |_, cx| cx.emit(PanelEvent::Send));
        cx.run_until_parked();
        assert!(!main_window::has_dialog(cx));
        assert_eq!(panel.read_with(cx, |panel, _| panel.sync), Sync::Same);
    }

    #[gpui::test]
    async fn asks_before_overwriting_the_radios_mixes(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        main_window::set_first_weight(&main, 80, cx);
        // Sent before the panel has noticed the change on the radio.
        change_on_radio(&panel, "weight: 50", "weight: 25", cx);
        panel.update(cx, |_, cx| cx.emit(PanelEvent::Send));
        cx.run_until_parked();
        assert!(main_window::has_dialog(cx));
        let (radio, path) = panel.read_with(cx, |panel, _| {
            assert!(panel.is_on());
            assert_eq!(panel.sync, Sync::BothChanged);
            (
                panel.radio_changes.clone().unwrap(),
                panel.session.as_ref().unwrap().model_path(),
            )
        });
        let on_radio = fs::read_to_string(&path).unwrap();
        assert!(on_radio.contains("weight: 100") && on_radio.contains("weight: 25"));

        main_window::use_radio_changes(&main, radio, cx);
        assert_eq!(main_window::weights(&main, cx), ["100%", "25%", "100%"]);
        assert_eq!(panel.read_with(cx, |panel, _| panel.sync), Sync::Same);
    }

    #[gpui::test]
    async fn keeps_changes_that_the_radio_saved_as_it_was_switched_off(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        change_on_radio(&panel, "weight: 50", "weight: 25", cx);
        panel.update(cx, |panel, cx| panel.stop(cx));
        cx.run_until_parked();
        assert!(panel.read_with(cx, |panel, _| !panel.is_on() && panel.has_radio_changes()));
        // Closing the window would lose them, so it asks.
        assert!(!cx.simulate_close());
        cx.simulate_prompt_answer("Cancel");
        panel.update(cx, |panel, cx| panel.discard_radio_changes(cx));
        assert!(cx.simulate_close());
    }

    #[gpui::test]
    async fn a_failing_module_leaves_the_app_running(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        switch_on(&panel, cx);
        // The stand-in fails on purpose when this key is pressed.
        panel.update(cx, |panel, cx| {
            panel.press(Press::Key(Key::EXIT), Holder::Mouse, cx)
        });
        wait_until("the failure", &panel, cx, |panel| panel.error.is_some());
        assert!(!panel.read_with(cx, |panel, _| panel.is_on()));
        switch_on(&panel, cx);
    }

    #[gpui::test]
    async fn takes_a_chosen_module_once_it_has_started(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, false, cx);
        assert!(!panel.read_with(cx, |panel, cx| panel.is_ready(cx)));
        let simulators = panel.read_with(cx, |panel, _| panel.simulators.clone());
        let file = own_folder().join("chosen.wasm");
        fs::write(&file, b"not a module").unwrap();
        simulators.update(cx, |all, cx| all.import(&T15, file.clone(), cx));
        cx.run_until_parked();
        assert!(simulators.read_with(cx, |all, _| !all.has(&T15) && all.error(&T15).is_some()));

        fs::write(&file, &*STAND_IN).unwrap();
        simulators.update(cx, |all, cx| all.import(&T15, file.clone(), cx));
        cx.run_until_parked();
        assert!(panel.read_with(cx, |panel, cx| panel.is_ready(cx)));
        switch_on(&panel, cx);

        // A radio that is on goes on without its module.
        simulators.update(cx, |all, cx| all.remove(&T15, cx));
        cx.run_until_parked();
        panel.read_with(cx, |panel, cx| {
            assert!(!panel.simulators.read(cx).has(&T15) && panel.is_on());
        });
        panel.update(cx, |panel, cx| panel.stop(cx));
        cx.run_until_parked();
        assert!(!panel.read_with(cx, |panel, cx| panel.is_ready(cx)));
        assert!(cx.debug_bounds("press-SW2").is_none());
    }

    /// Checks every fourth radio, from `first` on. Doing them all in one test
    /// takes long.
    fn check_controls(first: usize, cx: &mut TestAppContext) {
        let file = own_folder().join("chosen.wasm");
        fs::write(&file, &*STAND_IN).unwrap();
        for radio in RadioType::ALL.iter().skip(first).step_by(4) {
            let card = TestCard::new();
            // Without these, it has everything that a new radio has.
            let controls = "potsConfig:\n   P1:\n      type: without_detent\n   P2:\n      \
                            type: with_detent\nswitchConfig:\n   SA:\n      type: 3POS\n      \
                            name: Flaps\n   SE:\n      type: TOGGLE\n   SF:\n      type: 2POS\n";
            card.change_radio(controls, "");
            card.change_radio("board: t15", &format!("board: {}", radio.board));
            let (_main, panel, cx) = open(&card, true, cx);
            let simulators = panel.read_with(cx, |panel, _| panel.simulators.clone());
            simulators.update(cx, |all, cx| all.import(radio, file.clone(), cx));
            cx.run_until_parked();

            let hardware = panel.read_with(cx, |panel, _| panel.hardware.clone());
            assert_eq!(hardware.radio.board, radio.board);
            let mut shown: Vec<String> = match radio.is_for_cars() {
                true => ["Steering", "Throttle"].map(str::to_owned).into(),
                false => ["LeftStick", "RightStick"].map(str::to_owned).into(),
            };
            shown.extend((hardware.knobs()).map(
                |(number, place)| match hardware.knob_type(number) {
                    KnobType::SixPositions => format!("{}-6", place.label),
                    _ => place.label.to_owned(),
                },
            ));
            // Some switches show as buttons.
            let buttons = panel.read_with(cx, |panel, cx| panel.shown_buttons(cx));
            let as_button = |switch: &SwitchLetter| {
                let mut buttons = buttons.iter();
                buttons.any(|number| radio.button_switch(*number) == Some(*switch))
            };
            let switches = hardware.switches().filter(|switch| !as_button(switch));
            shown.extend(switches.map(|switch| format!("{switch}-Down")));
            shown.extend(radio.keys.iter().map(|(key, _)| format!("press-{key}")));
            shown.push("control-with".into());
            shown.extend(
                (1..=radio.trims)
                    .flat_map(|trim| ["down", "up"].map(|way| format!("trim-{trim}-{way}"))),
            );
            let buttons = buttons
                .iter()
                .map(|number| describe::buttons::label(*number, radio));
            shown.extend(buttons.map(|name| format!("press-{name}")));
            for (width, panel_width) in [(1000., 380.), (1400., 512.)] {
                cx.simulate_resize(gpui::size(px(width), px(2000.)));
                cx.run_until_parked();
                let mut places = Vec::new();
                for name in &shown {
                    // The names of the parts of the window have to be static.
                    let name: &'static str = name.clone().leak();
                    let place = (cx.debug_bounds(name))
                        .unwrap_or_else(|| panic!("{}: no {name}", radio.name));
                    assert!(
                        place.left() >= px(width - panel_width) && place.right() <= px(width),
                        "{}: {name} is outside the panel at {width}: {place:?}",
                        radio.name
                    );
                    for (other, its_place) in &places {
                        assert!(
                            !place.intersects(its_place),
                            "{}: {name} covers {other} at {width}",
                            radio.name
                        );
                    }
                    places.push((name, place));
                }
                let sliders = hardware.knobs();
                let sliders = sliders
                    .filter(|(number, _)| hardware.knob_type(*number) == KnobType::Slider)
                    .map(|(_, place)| cx.debug_bounds(place.label).unwrap());
                let mut sliders: Vec<_> = sliders.collect();
                let usual = radio.knobs.iter();
                let usual = usual.filter(|place| place.usual_type == KnobType::Slider);
                assert_eq!(sliders.len(), usual.count(), "{}", radio.name);
                let round = hardware.knobs().filter(|(number, _)| {
                    let kind = hardware.knob_type(*number);
                    matches!(kind, KnobType::Knob | KnobType::KnobWithCentre)
                });
                let round: Vec<_> = (round.map(|(_, place)| place.label))
                    .map(|name| cx.debug_bounds(name).unwrap())
                    .collect();
                for knob in &round {
                    assert_eq!(knob.size, gpui::size(px(40.), px(40.)), "{}", radio.name);
                }
                // Four sliders take all the space between the sticks.
                let has_room = width > 1300. && sliders.len() <= 2;
                if has_room && round.len() <= 2 && !radio.is_for_cars() {
                    let [left, right] =
                        ["LeftStick", "RightStick"].map(|stick| cx.debug_bounds(stick).unwrap());
                    for knob in &round {
                        assert!(
                            left.right() < knob.left()
                                && knob.right() < right.left()
                                && knob.bottom() < left.bottom(),
                            "{}: a knob isn't between the sticks",
                            radio.name
                        );
                    }
                }
                // They stand beside the sticks if there is room. Four have none in a
                // narrow panel, and switches need some of it as well.
                let is_wide = width > 1300.;
                let has_room = match radio.button_count() {
                    0 => is_wide || sliders.len() <= 2,
                    _ => is_wide && sliders.len() <= 2,
                };
                if has_room && !radio.is_for_cars() {
                    let sticks =
                        ["LeftStick", "RightStick"].map(|stick| cx.debug_bounds(stick).unwrap());
                    // Those on the right come last.
                    sliders.sort_by_key(|slider| slider.left());
                    let mut last = sticks[0];
                    for slider in sliders.iter().chain([&sticks[1]]) {
                        assert_eq!(slider.top(), sticks[0].top(), "{} at {width}", radio.name);
                        assert_eq!(slider.size.height, sticks[0].size.height);
                        assert!(last.right() < slider.left(), "{} at {width}", radio.name);
                        last = *slider;
                    }
                }
                if let Some(button) = cx.debug_bounds("press-SW1") {
                    let [left, right] =
                        ["LeftStick", "RightStick"].map(|stick| cx.debug_bounds(stick).unwrap());
                    assert!(
                        left.right() < button.left() && button.right() < right.left(),
                        "{}: SW1 isn't between the sticks at {width}",
                        radio.name
                    );
                }
            }
            assert_eq!(
                cx.debug_bounds("press-SW1").is_some(),
                radio.buttons > 0,
                "{}",
                radio.name
            );
            // Model setup leaves out what the radio doesn't have.
            let setup = cx.debug_bounds("screen-Model setup").unwrap().center();
            cx.simulate_click(setup, Modifiers::none());
            cx.run_until_parked();
            for (section, has_it) in [
                ("section-Customizable switches", radio.button_count() > 0),
                ("section-Heli", radio.has_helicopter),
            ] {
                assert_eq!(cx.debug_bounds(section).is_some(), has_it, "{}", radio.name);
            }
        }
    }

    #[gpui::test]
    async fn every_radio_shows_all_its_controls_first(cx: &mut TestAppContext) {
        check_controls(0, cx);
    }

    #[gpui::test]
    async fn every_radio_shows_all_its_controls_second(cx: &mut TestAppContext) {
        check_controls(1, cx);
    }

    #[gpui::test]
    async fn every_radio_shows_all_its_controls_third(cx: &mut TestAppContext) {
        check_controls(2, cx);
    }

    #[gpui::test]
    async fn every_radio_shows_all_its_controls_fourth(cx: &mut TestAppContext) {
        check_controls(3, cx);
    }

    #[gpui::test]
    async fn some_switches_can_be_buttons(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.change_radio("board: t15", "board: gx12");
        // As this radio has it.
        card.change_radio("type: 3POS", "type: TOGGLE");
        let (_main, panel, cx) = open(&card, true, cx);
        let shown =
            |cx: &mut VisualTestContext| panel.read_with(cx, |panel, cx| panel.shown_buttons(cx));
        assert_eq!(shown(cx), [1, 2, 3, 4, 5, 6]);
        cx.update(|_, cx| {
            let document = &panel.read(cx).model.as_ref().unwrap().document;
            document.clone().update(cx, |document, cx| {
                let radio = document.hardware().radio;
                let two_positions = ButtonEdit::Kind(ButtonKind::TwoPositions);
                document
                    .edit(|model| model.edit_button(8, two_positions, radio))
                    .unwrap();
                cx.notify();
            });
        });
        assert_eq!(shown(cx), [1, 2, 3, 4, 5, 6, 8]);
    }

    #[gpui::test]
    async fn a_car_has_a_wheel_and_a_trigger(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.change_radio("board: t15", "board: nb4p");
        let (_main, panel, cx) = open(&card, true, cx);
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                for input in [Analog::Steering, Analog::Trigger, Analog::Knob(0)] {
                    panel.drag_to(Drag::Slider(input), 1., 0., cx);
                    assert_eq!(panel.controls.analog(input), 1024);
                    panel.end_drag(cx);
                }
                // Only the knob stays.
                let now = panel.controls.inputs().map(|i| panel.controls.analog(i));
                assert_eq!(now.collect::<Vec<_>>(), [0, 0, 1024, 0]);
            });
        });
    }

    #[gpui::test]
    async fn knobs_turn_with_the_mouse(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(gpui::size(px(1400.), px(900.)));
        cx.run_until_parked();
        let turned = |knob, cx: &mut VisualTestContext| {
            cx.run_until_parked();
            panel.read_with(cx, |panel, _| panel.controls.analog(Analog::Knob(knob)))
        };
        let (none, left) = (Modifiers::none(), MouseButton::Left);
        // It turns from where it is, also if the mouse isn't in its middle.
        let [first, second] = ["S1", "S2"].map(|name| cx.debug_bounds(name).expect(name));
        let from = first.origin + point(px(8.), px(12.));
        cx.simulate_mouse_down(from, left, none);
        assert_eq!(turned(0, cx), 0);
        cx.simulate_mouse_move(from - point(px(0.), px(6.)), left, none);
        assert_eq!(turned(0, cx), 102);
        // To the right is the same as up.
        cx.simulate_mouse_move(from - point(px(-6.), px(6.)), left, none);
        assert_eq!(turned(0, cx), 205);
        // It turns back at once from its end.
        cx.simulate_mouse_move(from - point(px(0.), px(300.)), left, none);
        assert_eq!(turned(0, cx), 1024);
        cx.simulate_mouse_move(from - point(px(0.), px(270.)), left, none);
        assert_eq!(turned(0, cx), 512);
        cx.simulate_mouse_up(from, left, none);
        cx.simulate_mouse_move(from, None, none);
        assert_eq!(turned(0, cx), 512);

        // S2 clicks in its middle, and goes on from there.
        let from = second.center();
        cx.simulate_mouse_down(from, left, none);
        for (up, after) in [(1., 0), (2., 0), (3., 51), (1., 0), (-3., -51)] {
            cx.simulate_mouse_move(from - point(px(0.), px(up)), left, none);
            assert_eq!(turned(1, cx), after, "{up}");
        }
        cx.simulate_mouse_up(from, left, none);

        // The wheel turns the knob that the mouse was moved to.
        let scroll = |place, by: f32, cx: &mut VisualTestContext| {
            cx.simulate_event(gpui::ScrollEvent {
                position: place,
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
                ..Default::default()
            });
        };
        cx.simulate_mouse_move(first.center(), None, none);
        scroll(first.center(), 10., cx);
        scroll(first.center(), 15., cx);
        assert_eq!(turned(0, cx), 612);
        // Slow scrolling gets past the click in the middle too.
        cx.simulate_mouse_move(second.center(), None, none);
        for _ in 0..30 {
            scroll(second.center(), 1., cx);
        }
        assert_eq!(turned(1, cx), 69);
        // One that came under the mouse because the panel scrolled stays.
        panel.update(cx, |panel, _| panel.pointed_at = None);
        scroll(second.center(), 10., cx);
        assert_eq!(turned(1, cx), 69);

        // A key doesn't move the mouse away.
        cx.simulate_mouse_move(second.center(), None, none);
        cx.simulate_keystrokes("pagedown");
        scroll(second.center(), 10., cx);
        assert_eq!(turned(1, cx), 109);
    }

    #[gpui::test]
    async fn a_double_click_puts_a_knob_in_its_middle(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        cx.simulate_resize(gpui::size(px(1400.), px(900.)));
        cx.run_until_parked();
        let turned = |knob, cx: &mut VisualTestContext| {
            cx.run_until_parked();
            panel.read_with(cx, |panel, _| panel.controls.analog(Analog::Knob(knob)))
        };
        let (none, left) = (Modifiers::none(), MouseButton::Left);
        // Presses there, moves up and lets go.
        let pull = |from, up: f32, click_count, cx: &mut VisualTestContext| {
            cx.simulate_event(MouseDownEvent {
                position: from,
                button: left,
                click_count,
                modifiers: none,
                first_mouse: false,
            });
            let to = from - point(px(0.), px(up));
            cx.simulate_mouse_move(to, left, none);
            cx.simulate_mouse_up(to, left, none);
        };
        let [first, second] = ["S1", "S2"].map(|name| cx.debug_bounds(name).expect(name).center());

        // Windows and Linux count two quick pulls as two clicks.
        pull(first, 3., 1, cx);
        assert_eq!(turned(0, cx), 51);
        pull(first, 3., 2, cx);
        assert_eq!(turned(0, cx), 102);
        // The mouse can move a little during a click.
        pull(first, 1., 1, cx);
        assert_eq!(turned(0, cx), 119);
        pull(first, 1., 2, cx);
        assert_eq!(turned(0, cx), 0);
        assert!(panel.read_with(cx, |panel, _| panel.drag.is_none()));
        // The next pull starts there, also if it clicked there before.
        pull(second, 2., 1, cx);
        pull(second, 0., 2, cx);
        pull(second, 2., 1, cx);
        assert_eq!(turned(1, cx), 0);
    }

    #[gpui::test]
    async fn a_control_stays_if_it_is_moved_away_from_the_mouse(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, panel, cx) = open(&card, true, cx);
        let (none, left) = (Modifiers::none(), MouseButton::Left);
        for (name, input) in [
            ("S1", Analog::Knob(0)),
            ("RightStick", Analog::RightStickAcross),
        ] {
            cx.simulate_resize(gpui::size(px(1400.), px(900.)));
            cx.run_until_parked();
            let before = cx.debug_bounds(name).expect(name);
            let place = before.center() + point(px(6.), px(0.));
            cx.simulate_mouse_down(before.center(), left, none);
            cx.simulate_mouse_move(place, left, none);
            let value = |cx: &mut VisualTestContext| {
                cx.run_until_parked();
                panel.read_with(cx, |panel, _| panel.controls.analog(input))
            };
            let turned = value(cx);
            assert!(turned > 0, "{name}");
            // The panel is on the right.
            cx.simulate_resize(gpui::size(px(1420.), px(900.)));
            cx.run_until_parked();
            assert_ne!(cx.debug_bounds(name), Some(before));
            cx.simulate_mouse_move(place, left, none);
            assert_eq!(value(cx), turned, "{name}");
            cx.simulate_mouse_up(place, left, none);
        }
    }

    #[gpui::test]
    async fn a_knobs_help_does_not_cover_its_value(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (_main, _panel, cx) = open(&card, true, cx);
        cx.simulate_resize(gpui::size(px(1400.), px(900.)));
        cx.run_until_parked();
        let knob = cx.debug_bounds("S1").expect("the knob is shown").center();
        let (none, left) = (Modifiers::none(), MouseButton::Left);
        let is_shown = |cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            cx.debug_bounds("knob-help").is_some()
        };
        cx.simulate_mouse_move(knob, None, none);
        assert!(is_shown(cx));
        cx.simulate_mouse_down(knob, left, none);
        let place = knob - point(px(0.), px(5.));
        cx.simulate_mouse_move(place, left, none);
        assert!(!is_shown(cx));
        cx.simulate_mouse_up(place, left, none);
        cx.simulate_mouse_move(knob, None, none);
        assert!(is_shown(cx));
    }

    #[gpui::test]
    async fn an_mk3_has_its_own_controls_and_module(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.change_radio("board: t15", "board: tx16smk3");
        let sliders = "   SL1:\n      type: slider\n   SL2:\n      type: slider\n";
        card.change_radio("switchConfig:", &format!("{sliders}switchConfig:"));
        // The T15's module is there, and is of no use to this radio.
        let (_main, panel, cx) = open(&card, true, cx);
        assert!(!panel.read_with(cx, |panel, cx| panel.is_ready(cx)));
        let file = own_folder().join("chosen.wasm");
        fs::write(&file, &*STAND_IN).unwrap();
        let simulators = panel.read_with(cx, |panel, _| panel.simulators.clone());
        simulators.update(cx, |all, cx| all.import(&TX16S_MK3, file, cx));
        cx.run_until_parked();
        assert!(simulators.read_with(cx, |all, _| all.has(&T15) && all.has(&TX16S_MK3)));
        switch_on(&panel, cx);
        for shown in ["S1", "LS", "RS", "SG-Middle", "SH-Down"] {
            assert!(cx.debug_bounds(shown).is_some(), "{shown}");
        }
        for hidden in ["EXT1", "SI-Down", "SH-Middle"] {
            assert!(cx.debug_bounds(hidden).is_none(), "{hidden}");
        }
        let screen = cx.debug_bounds("radio-screen").unwrap().size;
        assert!((screen.width / screen.height - 800. / 480.).abs() < 0.01);

        // The mouse moves a slider up and down, also when it leaves it.
        let slider = cx.debug_bounds("LS").unwrap();
        assert!(slider.size.height > slider.size.width * 4.);
        let input = panel.read_with(cx, |panel, _| {
            let mut knobs = panel.hardware.knobs();
            let (number, _) = knobs.find(|(_, place)| place.label == "LS").unwrap();
            Analog::Knob(number as u8)
        });
        let position = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            panel.read_with(cx, |panel, _| panel.controls.analog(input))
        };
        let (none, left) = (Modifiers::none(), MouseButton::Left);
        cx.simulate_mouse_down(slider.center(), left, none);
        assert!(position(cx).abs() <= 8);
        let above = gpui::point(slider.center().x, slider.top() - px(20.));
        cx.simulate_mouse_move(above, left, none);
        assert_eq!(position(cx), 1024);
        let below = gpui::point(slider.center().x, slider.bottom() + px(20.));
        cx.simulate_mouse_move(below, left, none);
        assert_eq!(position(cx), -1024);
        cx.simulate_mouse_up(below, left, none);
        cx.simulate_mouse_move(slider.center(), None, none);
        assert_eq!(position(cx), -1024);

        // They all fit, also in the narrow panel of a small window.
        let shown = [
            "press-RTN",
            "press-PAGE<",
            "press-PAGE>",
            "press-Enter",
            "press-MDL",
            "press-SYS",
            "press-TELE",
            "LeftStick",
            "RightStick",
            "S1",
            "S2",
            "LS",
            "RS",
            "SA-Up",
            "SB-Up",
            "SC-Up",
            "SD-Up",
            "SE-Up",
            "SF-Up",
            "SG-Up",
            "SH-Up",
        ];
        for width in [1000., 1400.] {
            cx.simulate_resize(gpui::size(px(width), px(1200.)));
            cx.run_until_parked();
            let screen = cx.debug_bounds("radio-screen").unwrap();
            let places = shown.map(|name| (name, cx.debug_bounds(name).expect(name)));
            for (index, (name, place)) in places.iter().enumerate() {
                assert!(
                    place.left() >= screen.left() && place.right() <= screen.right(),
                    "{name} is outside the panel at {width}: {place:?}, {screen:?}"
                );
                for (other, its_place) in &places[index + 1..] {
                    assert!(
                        !place.intersects(its_place),
                        "{name} covers {other} at {width}"
                    );
                }
            }
        }
    }

    #[gpui::test]
    async fn offers_no_module_for_an_unknown_radio(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.change_radio("board: t15", "board: other");
        let (_main, panel, cx) = open(&card, true, cx);
        assert!(!panel.read_with(cx, |panel, cx| panel.is_ready(cx)));
        panel.update(cx, |panel, cx| panel.start(cx));
        cx.run_until_parked();
        assert!(!panel.read_with(cx, |panel, _| panel.is_on()));
    }

    #[gpui::test]
    async fn the_simulators_list_removes_a_module(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, panel, cx) = open(&card, true, cx);
        panel.update(cx, |_, cx| cx.emit(PanelEvent::ShowSimulators));
        cx.run_until_parked();
        let window = cx.update(|_, cx| {
            crate::app::window_with::<crate::downloads::DownloadsWindow>(cx).unwrap()
        });
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        assert!(cx.debug_bounds("download-tx16smk3").is_some());
        assert!(cx.debug_bounds("remove-tx16smk3").is_none());
        let remove = cx.debug_bounds("remove-t15").expect("it is installed");
        cx.simulate_click(remove.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(!panel.read_with(cx, |panel, cx| panel.is_ready(cx)));
        assert!(cx.debug_bounds("remove-t15").is_none());
        drop(main);
    }
}
