// SPDX-License-Identifier: GPL-3.0-or-later

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use crate::joystick::{Joystick, State};

/// How often to look for joysticks that were plugged in.
const PAUSE: Duration = Duration::from_secs(2);

/// How long a joystick may stay silent until its thread looks whether it is
/// still needed.
const SILENCE: Duration = Duration::from_millis(250);

/// A system's way to its joysticks.
pub(crate) trait System: Send + 'static {
    type Reader: Reader;

    /// Everything connected that could be a joystick. The name of a device stays
    /// the same until it is unplugged.
    fn devices(&mut self) -> Vec<String>;

    fn open(&mut self, device: &str) -> Opened<Self::Reader>;
}

pub(crate) enum Opened<R> {
    Joystick(Joystick, R),
    /// Not a joystick, or one without axes and buttons.
    Other,
    Refused(Refused),
}

pub(crate) trait Reader: Send + 'static {
    /// Waits for news, but not much longer than this. An error means that the
    /// joystick is gone, or the first time, that the system refuses it.
    ///
    /// The same thread reads it always, and drops it.
    fn read(&mut self, wait: Duration) -> io::Result<Option<State>>;
}

impl Reader for Box<dyn Reader> {
    fn read(&mut self, wait: Duration) -> io::Result<Option<State>> {
        (**self).read(wait)
    }
}

/// A joystick that the system doesn't let the app read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub name: String,
    /// In the system's words.
    pub reason: String,
}

/// The connected joysticks, and what is done with them. It reads them on threads
/// of its own, until it is dropped.
pub struct Joysticks {
    devices: Arc<Mutex<Vec<Device>>>,
    /// Ends the thread that looks for joysticks when it is dropped.
    _stop: mpsc::Sender<()>,
}

struct Device {
    name: String,
    status: Status,
}

enum Status {
    Joystick(Arc<Connected>),
    Other,
    Refused {
        refused: Refused,
        /// Linux gives permission a moment after a joystick is plugged in, so
        /// the first time doesn't count.
        is_certain: bool,
    },
}

struct Connected {
    joystick: Arc<Joystick>,
    stage: Mutex<Stage>,
    /// Why it couldn't be read before, until it is clear that it can be now.
    refused_before: Option<Refused>,
}

enum Stage {
    /// On Windows, a joystick that another program keeps to itself can be opened,
    /// but not read.
    Opening,
    Reading(Option<State>),
    Refused(Refused),
    Gone,
}

impl Joysticks {
    /// Starts looking for joysticks. The first ones show after a moment.
    pub fn watch() -> Self {
        #[cfg(target_os = "linux")]
        return Self::watch_on(crate::linux::Linux::new(), PAUSE);
        #[cfg(any(windows, target_os = "macos"))]
        return Self::watch_on(crate::hid::Hid, PAUSE);
    }

    pub(crate) fn watch_on(system: impl System, pause: Duration) -> Self {
        let devices = Arc::default();
        let (stop, stopped) = mpsc::channel();
        let shared = Arc::clone(&devices);
        start("joysticks", move || {
            look_for_joysticks(system, &shared, &stopped, pause);
        });
        Self {
            devices,
            _stop: stop,
        }
    }

    /// The first one connected is the first here.
    pub fn connected(&self) -> Vec<Arc<Joystick>> {
        let devices = lock(&self.devices);
        let joysticks = devices.iter().filter_map(Device::joystick);
        joysticks
            .filter(|device| matches!(*lock(&device.stage), Stage::Reading(_)))
            .map(|device| device.joystick.clone())
            .collect()
    }

    /// Where the axes and buttons of a connected joystick are now. `None` until it
    /// tells, which some only do when something on them is moved.
    pub fn state(&self, id: &str) -> Option<State> {
        let devices = lock(&self.devices);
        let joysticks = devices.iter().filter_map(Device::joystick);
        joysticks
            .filter(|device| device.joystick.id == id)
            .find_map(|device| match &*lock(&device.stage) {
                Stage::Reading(state) => state.clone(),
                _ => None,
            })
    }

    /// The joysticks that are connected, but that this person may not read.
    pub fn refused(&self) -> Vec<Refused> {
        let devices = lock(&self.devices);
        let refused = devices.iter().filter_map(|device| match &device.status {
            Status::Joystick(device) => match &*lock(&device.stage) {
                Stage::Opening => device.refused_before.clone(),
                Stage::Refused(refused) => Some(refused.clone()),
                Stage::Reading(_) | Stage::Gone => None,
            },
            Status::Refused {
                refused,
                is_certain: true,
            } => Some(refused.clone()),
            Status::Refused { .. } | Status::Other => None,
        });
        refused.collect()
    }
}

impl Device {
    fn is_joystick(&self) -> bool {
        matches!(self.status, Status::Joystick(_))
    }

    /// Ends the thread that reads it.
    fn give_up(&self) {
        if let Status::Joystick(device) = &self.status {
            *lock(&device.stage) = Stage::Gone;
        }
    }

    /// Why it can't be read, and whether that is certain.
    fn refused(&self) -> Option<(Refused, bool)> {
        match &self.status {
            Status::Joystick(device) => match &*lock(&device.stage) {
                Stage::Refused(refused) => Some((refused.clone(), true)),
                _ => None,
            },
            Status::Refused {
                refused,
                is_certain,
            } => Some((refused.clone(), *is_certain)),
            Status::Other => None,
        }
    }

    /// If it is one, and still there.
    fn joystick(&self) -> Option<&Arc<Connected>> {
        match &self.status {
            Status::Joystick(device) if !matches!(*lock(&device.stage), Stage::Gone) => {
                Some(device)
            }
            _ => None,
        }
    }
}

/// Nothing here stays half changed after a panic.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// If the system has no thread left, there are no joysticks.
fn start(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    let thread = thread::Builder::new().name(name.to_owned());
    thread.spawn(work).is_ok()
}

fn look_for_joysticks(
    mut system: impl System,
    devices: &Mutex<Vec<Device>>,
    stopped: &mpsc::Receiver<()>,
    pause: Duration,
) {
    loop {
        let names = system.devices();
        lock(devices).retain(|device| {
            let is_there = names.contains(&device.name);
            if !is_there {
                device.give_up();
            }
            // One that can't be read any more is opened again if it is there.
            is_there && (device.joystick().is_some() || !device.is_joystick())
        });
        for name in names {
            let known = lock(devices).iter().position(|device| device.name == name);
            let refused = match known {
                // This can only be one that was refused.
                Some(place) => match lock(devices)[place].refused() {
                    Some(refused) => Some(refused),
                    None => continue,
                },
                None => None,
            };
            // This can take long, so nobody waits for it.
            let status = match system.open(&name) {
                Opened::Joystick(joystick, reader) => {
                    let (told, is_certain) = refused.unzip();
                    let told = told.filter(|_| is_certain == Some(true));
                    connect(joystick, reader, told, &lock(devices))
                        .map_or(Status::Other, Status::Joystick)
                }
                Opened::Other => Status::Other,
                Opened::Refused(now) => Status::Refused {
                    refused: now,
                    is_certain: refused.is_some(),
                },
            };
            let mut devices = lock(devices);
            match known {
                Some(place) => devices[place].status = status,
                None => devices.push(Device { name, status }),
            }
        }
        if stopped.recv_timeout(pause) != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
    }
    lock(devices).iter().for_each(Device::give_up);
}

/// Starts to read a joystick.
fn connect(
    mut joystick: Joystick,
    mut reader: impl Reader,
    refused_before: Option<Refused>,
    devices: &[Device],
) -> Option<Arc<Connected>> {
    let is_taken = |id: &str| {
        // One that was refused could be this same one, a moment ago.
        let mut others = (devices.iter().filter_map(Device::joystick))
            .filter(|device| !matches!(*lock(&device.stage), Stage::Refused(_)));
        others.any(|device| device.joystick.id == id)
    };
    if is_taken(&joystick.id) {
        let mut ids = (2..).map(|number| format!("{}#{number}", joystick.id));
        joystick.id = ids.find(|id| !is_taken(id))?;
    }
    let device = Arc::new(Connected {
        joystick: Arc::new(joystick),
        stage: Mutex::new(Stage::Opening),
        refused_before,
    });
    let shared = Arc::clone(&device);
    let is_started = start("joystick", move || {
        let mut wait = Duration::ZERO;
        loop {
            let news = reader.read(wait);
            wait = SILENCE;
            let mut stage = lock(&shared.stage);
            *stage = match (news, &*stage) {
                (_, Stage::Gone) => return,
                (Ok(None), Stage::Opening) => Stage::Reading(None),
                (Ok(None), _) => continue,
                (Ok(state), _) => Stage::Reading(state),
                (Err(error), Stage::Opening) => Stage::Refused(Refused {
                    name: shared.joystick.name.clone(),
                    reason: error.to_string(),
                }),
                (Err(_), _) => Stage::Gone,
            };
            if !matches!(*stage, Stage::Reading(_)) {
                return;
            }
        }
    });
    is_started.then_some(device)
}

#[cfg(test)]
mod tests {
    use std::sync::Weak;
    use std::time::Instant;

    use super::*;
    use crate::joystick::JoystickKind;

    /// A computer whose joysticks the test plugs in.
    #[derive(Clone, Default)]
    struct Desk(Arc<Mutex<Vec<Plug>>>);

    #[derive(Clone)]
    struct Plug {
        name: &'static str,
        kind: Kind,
        /// What it says next. Dropping the other end is like a loose cable.
        news: Arc<Mutex<mpsc::Receiver<i16>>>,
        /// How often it was opened.
        opened: Arc<Mutex<u8>>,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Joystick,
        Mouse,
        Forbidden,
        /// Can be opened, but not read.
        Taken,
    }

    struct Cable(Plug);

    impl System for Desk {
        type Reader = Cable;

        fn devices(&mut self) -> Vec<String> {
            let plugs = lock(&self.0);
            plugs.iter().map(|plug| plug.name.to_owned()).collect()
        }

        fn open(&mut self, device: &str) -> Opened<Cable> {
            let plugs = lock(&self.0);
            let Some(plug) = plugs.iter().find(|plug| plug.name == device) else {
                return Opened::Other;
            };
            *lock(&plug.opened) += 1;
            match plug.kind {
                Kind::Joystick | Kind::Taken => {
                    let joystick = Joystick {
                        id: "1:2".into(),
                        name: plug.name.into(),
                        kind: JoystickKind::Other,
                        axes: Vec::new(),
                        buttons: Vec::new(),
                        hidden_axes: 0,
                    };
                    Opened::Joystick(joystick, Cable(plug.clone()))
                }
                Kind::Mouse => Opened::Other,
                Kind::Forbidden => Opened::Refused(Refused {
                    name: plug.name.into(),
                    reason: "no".into(),
                }),
            }
        }
    }

    impl Reader for Cable {
        fn read(&mut self, wait: Duration) -> io::Result<Option<State>> {
            if self.0.kind == Kind::Taken {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            match lock(&self.0.news).recv_timeout(wait) {
                Ok(position) => Ok(Some(State {
                    axes: vec![position],
                    buttons: Vec::new(),
                })),
                Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
                Err(_) => Err(io::ErrorKind::BrokenPipe.into()),
            }
        }
    }

    impl Desk {
        fn plug_in(&self, name: &'static str, kind: Kind) -> mpsc::Sender<i16> {
            let (sender, news) = mpsc::channel();
            lock(&self.0).push(Plug {
                name,
                kind,
                news: Arc::new(Mutex::new(news)),
                opened: Arc::default(),
            });
            sender
        }

        fn unplug(&self, name: &str) {
            lock(&self.0).retain(|plug| plug.name != name);
        }

        fn watch(&self) -> Joysticks {
            Joysticks::watch_on(self.clone(), Duration::from_millis(5))
        }
    }

    fn wait_until(mut is_so: impl FnMut() -> bool) {
        let start = Instant::now();
        while !is_so() {
            assert!(start.elapsed() < Duration::from_secs(20), "it never was");
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// The names and ids of the connected joysticks.
    fn connected(joysticks: &Joysticks) -> Vec<(String, String)> {
        let connected = joysticks.connected().into_iter();
        connected
            .map(|joystick| (joystick.name.clone(), joystick.id.clone()))
            .collect()
    }

    #[test]
    fn joysticks_come_and_go() {
        let desk = Desk::default();
        let _mouse = desk.plug_in("mouse", Kind::Mouse);
        let first = desk.plug_in("first", Kind::Joystick);
        let joysticks = desk.watch();
        wait_until(|| joysticks.connected().len() == 1);
        assert_eq!(joysticks.state("1:2"), None);
        first.send(-5).unwrap();
        wait_until(|| {
            joysticks
                .state("1:2")
                .is_some_and(|state| state.axes == [-5])
        });

        let second = desk.plug_in("second", Kind::Joystick);
        wait_until(|| joysticks.connected().len() == 2);
        let pair = |name: &str, id: &str| (name.to_owned(), id.to_owned());
        let both = [pair("first", "1:2"), pair("second", "1:2#2")];
        assert_eq!(connected(&joysticks), both);
        second.send(7).unwrap();
        wait_until(|| {
            joysticks
                .state("1:2#2")
                .is_some_and(|state| state.axes == [7])
        });

        desk.unplug("first");
        wait_until(|| joysticks.connected().len() == 1);
        assert_eq!(connected(&joysticks), both[1..]);
        assert_eq!(joysticks.state("1:2"), None);

        let _third = desk.plug_in("third", Kind::Joystick);
        wait_until(|| joysticks.connected().len() == 2);
        assert_eq!(connected(&joysticks)[1], pair("third", "1:2"));
        // Each was opened just once, the mouse included.
        assert!(lock(&desk.0).iter().all(|plug| *lock(&plug.opened) == 1));
    }

    #[test]
    fn a_joystick_that_stops_answering_is_opened_again() {
        let desk = Desk::default();
        drop(desk.plug_in("loose", Kind::Joystick));
        let joysticks = desk.watch();
        wait_until(|| *lock(&lock(&desk.0)[0].opened) > 2);
        desk.unplug("loose");
        wait_until(|| joysticks.connected().is_empty());
    }

    #[test]
    fn a_refused_joystick_is_told_and_tried_again() {
        for kind in [Kind::Forbidden, Kind::Taken] {
            let desk = Desk::default();
            let _news = desk.plug_in("mine", kind);
            let joysticks = desk.watch();
            wait_until(|| joysticks.refused().len() == 1);
            assert_eq!(joysticks.refused()[0].name, "mine");
            // It stays so while it is tried again.
            let tries = *lock(&lock(&desk.0)[0].opened);
            wait_until(|| {
                assert_eq!(joysticks.refused().len(), 1);
                assert!(joysticks.connected().is_empty());
                *lock(&lock(&desk.0)[0].opened) > tries + 3
            });

            lock(&desk.0)[0].kind = Kind::Joystick;
            wait_until(|| joysticks.connected().len() == 1);
            assert_eq!(joysticks.connected()[0].id, "1:2");
            assert_eq!(joysticks.refused(), []);
        }
    }

    #[test]
    fn all_threads_end_when_nobody_watches() {
        let desk = Desk::default();
        let _news = desk.plug_in("mine", Kind::Joystick);
        let joysticks = desk.watch();
        wait_until(|| joysticks.connected().len() == 1);
        let device = {
            let devices = lock(&joysticks.devices);
            Arc::downgrade(devices[0].joystick().unwrap())
        };
        let devices = Arc::downgrade(&joysticks.devices);
        drop(joysticks);
        wait_until(|| Weak::strong_count(&device) + Weak::strong_count(&devices) == 0);
    }

    /// On a computer without joysticks this checks at least that nothing fails.
    #[test]
    fn it_works_on_this_computer() {
        let joysticks = Joysticks::watch();
        thread::sleep(Duration::from_millis(500));
        for joystick in joysticks.connected() {
            assert!(!joystick.axes.is_empty() || !joystick.buttons.is_empty());
        }
    }
}
