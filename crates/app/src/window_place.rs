// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the app's windows were, so that they open there again. The places are
//! kept in a text file with one window on each line.

use std::fs;
use std::io::Result;
use std::path::Path;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, DisplayId, Pixels, PlatformDisplay, Size, Subscription, Task, Window,
    WindowBounds, point, px, size,
};

use crate::session::Places;

/// Moving a window reports many places, and some systems animate the change to
/// full screen.
const SETTLED: Duration = Duration::from_millis(400);
/// This much of the title bar has to be on the screen, to move the window by it.
const GRIP: Size<Pixels> = Size {
    width: px(120.),
    height: px(40.),
};
const LARGEST: f32 = 20_000.;

/// The app's windows, by their names in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Main,
    Simulator,
    /// The app's own settings.
    Preferences,
    Report,
    Downloads,
    /// The start-up picture of a radio without colour.
    Splash,
    /// The radio's log files.
    Logs,
    /// The firmware of a connected radio.
    Firmware,
}

impl Which {
    fn name(self) -> &'static str {
        match self {
            Which::Main => "main",
            Which::Simulator => "simulator",
            Which::Preferences => "settings-pages",
            Which::Report => "report",
            Which::Downloads => "downloads",
            Which::Splash => "splash",
            Which::Logs => "logs",
            Which::Firmware => "firmware",
        }
    }

    pub fn smallest(self) -> Size<Pixels> {
        match self {
            Which::Main => size(px(800.), px(480.)),
            Which::Simulator => size(px(380.), px(480.)),
            Which::Preferences => size(px(620.), px(360.)),
            Which::Report => size(px(560.), px(360.)),
            Which::Downloads => size(px(640.), px(360.)),
            Which::Splash => size(px(640.), px(420.)),
            Which::Logs => size(px(720.), px(420.)),
            Which::Firmware => size(px(520.), px(420.)),
        }
    }

    fn usual(self) -> Size<Pixels> {
        match self {
            Which::Main => size(px(1280.), px(800.)),
            Which::Simulator => size(px(544.), px(860.)),
            Which::Preferences => size(px(820.), px(680.)),
            Which::Report => size(px(1060.), px(860.)),
            Which::Downloads => size(px(900.), px(680.)),
            Which::Splash => size(px(1100.), px(760.)),
            Which::Logs => size(px(1200.), px(800.)),
            Which::Firmware => size(px(760.), px(640.)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Windowed,
    Maximized,
    Fullscreen,
}

const MODES: [(&str, Mode); 3] = [
    ("windowed", Mode::Windowed),
    ("maximized", Mode::Maximized),
    ("fullscreen", Mode::Fullscreen),
];

#[derive(Clone, Debug, PartialEq)]
struct Place {
    mode: Mode,
    /// Outside full screen, and as GPUI wants them to open a window.
    bounds: Bounds<Pixels>,
    /// The screen's own identifier, if it has one.
    screen: Option<String>,
}

impl Place {
    fn line(&self, which: Which) -> String {
        let mode = MODES.iter().find(|(_, mode)| *mode == self.mode);
        let Bounds { origin, size } = self.bounds;
        let numbers = [origin.x, origin.y, size.width, size.height];
        let numbers = numbers.map(|number| f32::from(number).round().to_string());
        format!(
            "{} {} {} {}\n",
            which.name(),
            mode.map_or("windowed", |(name, _)| name),
            numbers.join(" "),
            self.screen.as_deref().unwrap_or("-"),
        )
    }

    /// Reads a line without the name of its window.
    fn parse(line: &str) -> Option<Place> {
        let mut words = line.split(' ');
        let mode = words.next()?;
        let (_, mode) = MODES.iter().find(|(name, _)| *name == mode)?;
        let mut number = || {
            let number: f32 = words.next()?.parse().ok()?;
            (number.abs() <= LARGEST).then_some(px(number))
        };
        let origin = point(number()?, number()?);
        let size = size(number()?, number()?);
        let screen = words.next().filter(|screen| *screen != "-");
        Some(Place {
            mode: *mode,
            bounds: Bounds { origin, size },
            screen: screen.map(str::to_owned),
        })
    }
}

fn is_line_of(which: Which, line: &str) -> bool {
    line.split(' ').next() == Some(which.name())
}

fn read(file: &Path, which: Which) -> Option<Place> {
    let text = fs::read_to_string(file).ok()?;
    let line = text.lines().find(|line| is_line_of(which, line))?;
    Place::parse(line.split_once(' ')?.1)
}

fn write(file: &Path, which: Which, place: &Place) -> Result<()> {
    let text = fs::read_to_string(file).unwrap_or_default();
    let others = text.lines().filter(|line| !is_line_of(which, line));
    let mut lines: String = others.map(|line| format!("{line}\n")).collect();
    lines += &place.line(which);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(file, lines)
}

/// Bounds inside the usable part of a screen. A place where the window can be
/// reached is kept, also if a part of the window is off the screen.
fn fit(bounds: Bounds<Pixels>, screen: Bounds<Pixels>, smallest: Size<Pixels>) -> Bounds<Pixels> {
    let size = bounds.size.max(&smallest).min(&screen.size.max(&smallest));
    let (left, top) = (bounds.origin.x, bounds.origin.y);
    let seen = (left + size.width).min(screen.right()) - left.max(screen.left());
    let is_reachable =
        seen >= GRIP.width && top >= screen.top() && top + GRIP.height <= screen.bottom();
    let origin = if is_reachable {
        bounds.origin
    } else {
        let inside = |start: Pixels, length: Pixels, from: Pixels, to: Pixels| {
            start.min(to - length).max(from)
        };
        point(
            inside(left, size.width, screen.left(), screen.right()),
            inside(top, size.height, screen.top(), screen.bottom()),
        )
    };
    Bounds { origin, size }
}

fn centred(size: Size<Pixels>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = size.min(&screen.size);
    let origin = point(
        screen.left() + (screen.size.width - size.width) / 2.,
        screen.top() + (screen.size.height - size.height) / 2.,
    );
    Bounds { origin, size }
}

fn identifier(screen: &dyn PlatformDisplay) -> Option<String> {
    screen.uuid().ok().map(|uuid| uuid.to_string())
}

/// Where to open a window: at its last place if there is one on a screen that is
/// still there.
pub fn opening(which: Which, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let saved = read(&cx.global::<Places>().windows, which);
    let screens = cx.displays();
    let same = saved.as_ref().and_then(|place| {
        let mut screens = screens.iter();
        screens.find(|screen| identifier(screen.as_ref()) == place.screen)
    });
    let screen = same.cloned().or_else(|| cx.primary_display());
    let Some(screen) = screen else {
        // Nothing is known about the screens, so leave it to the system.
        let bounds = Bounds::centered(None, which.usual(), cx);
        return (WindowBounds::Windowed(bounds), None);
    };
    let room = screen.visible_bounds();
    let Some(place) = saved else {
        let mut bounds = centred(which.usual(), room);
        if which == Which::Simulator {
            // Most of the main window stays in view.
            bounds.origin.x = room.right() - bounds.size.width;
        }
        return (WindowBounds::Windowed(bounds), Some(screen.id()));
    };
    let bounds = match same {
        Some(_) => fit(place.bounds, room, which.smallest()),
        None => centred(place.bounds.size.max(&which.smallest()), room),
    };
    let bounds = match place.mode {
        Mode::Windowed => WindowBounds::Windowed(bounds),
        Mode::Maximized => WindowBounds::Maximized(bounds),
        Mode::Fullscreen => WindowBounds::Fullscreen(bounds),
    };
    (bounds, Some(screen.id()))
}

/// Saves a window's place whenever it changes.
pub struct Keeper {
    which: Which,
    /// The last bounds outside full screen.
    bounds: Bounds<Pixels>,
    _settled: Option<Task<()>>,
    _changes: Subscription,
}

impl Keeper {
    pub fn new(which: Which, window: &mut Window, cx: &mut Context<Self>) -> Keeper {
        let saved = read(&cx.global::<Places>().windows, which);
        let bounds = match saved {
            Some(place) if mode(window) != Mode::Windowed => place.bounds,
            _ => bounds_to_open(window),
        };
        Keeper {
            which,
            bounds,
            _settled: None,
            _changes: cx.observe_window_bounds(window, |this, window, cx| {
                this._settled = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(SETTLED).await;
                    let _ = this.update_in(cx, |this, window, cx| this.save(window, cx));
                }));
            }),
        }
    }

    fn save(&mut self, window: &Window, cx: &App) {
        let mode = mode(window);
        if mode == Mode::Windowed {
            self.bounds = bounds_to_open(window);
        }
        let place = Place {
            mode,
            bounds: self.bounds,
            screen: window.display(cx).and_then(|screen| identifier(&*screen)),
        };
        // It is only a convenience, so go on if it can't be written.
        if let Err(error) = write(&cx.global::<Places>().windows, self.which, &place) {
            eprintln!("The window's place wasn't saved: {error}");
        }
    }
}

fn mode(window: &Window) -> Mode {
    match window.window_bounds() {
        WindowBounds::Fullscreen(_) => Mode::Fullscreen,
        WindowBounds::Maximized(_) => Mode::Maximized,
        // GPUI doesn't say it in the bounds on macOS.
        WindowBounds::Windowed(_) if window.is_maximized() => Mode::Maximized,
        WindowBounds::Windowed(_) => Mode::Windowed,
    }
}

/// The bounds that open a window as it is now.
fn bounds_to_open(window: &Window) -> Bounds<Pixels> {
    let mut bounds = window.window_bounds().get_bounds();
    // Here, GPUI reports the height with the title bar but opens a window by the
    // height without it.
    if cfg!(target_os = "macos") && !window.is_fullscreen() {
        bounds.size = window.viewport_size();
    }
    bounds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::own_folder;

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        }
    }

    #[test]
    fn keeps_a_place_for_each_window() {
        let folder = own_folder();
        let file = folder.join("new/windows.txt");
        assert_eq!(read(&file, Which::Main), None);
        let main = Place {
            mode: Mode::Maximized,
            bounds: bounds(-1200., 40., 1280., 800.),
            screen: Some("a-screen".into()),
        };
        let simulator = Place {
            mode: Mode::Windowed,
            bounds: bounds(5., 6., 500., 700.),
            screen: None,
        };
        write(&file, Which::Main, &simulator).unwrap();
        write(&file, Which::Simulator, &simulator).unwrap();
        write(&file, Which::Main, &main).unwrap();
        assert_eq!(read(&file, Which::Main), Some(main));
        assert_eq!(read(&file, Which::Simulator), Some(simulator));

        for text in [
            "main",
            "main windowed 1 2 3",
            "main windowed 1 2 NaN 4 -",
            "main windowed 1 2 1e30 4 -",
            "main sideways 1 2 3 4 -",
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(read(&file, Which::Main), None, "{text}");
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_window_stays_where_it_can_be_reached() {
        let screen = bounds(0., 30., 1920., 1050.);
        let smallest = Which::Main.smallest();
        let fit = |place| fit(place, screen, smallest);

        let inside = bounds(100., 100., 1000., 700.);
        assert_eq!(fit(inside), inside);
        let half_off = bounds(1500., 500., 1000., 700.);
        assert_eq!(fit(half_off), half_off);

        assert_eq!(
            fit(bounds(3000., 100., 1000., 700.)),
            bounds(920., 100., 1000., 700.)
        );
        assert_eq!(
            fit(bounds(-990., -50., 1000., 700.)),
            bounds(0., 30., 1000., 700.)
        );
        assert_eq!(
            fit(bounds(100., 1070., 1000., 700.)),
            bounds(100., 380., 1000., 700.)
        );
        // From a larger screen, or with a size that makes no sense.
        assert_eq!(
            fit(bounds(0., 30., 3000., 2000.)),
            bounds(0., 30., 1920., 1050.)
        );
        assert_eq!(fit(bounds(0., 30., 1., -5.)).size, smallest);
    }
}
