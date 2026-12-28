// SPDX-License-Identifier: GPL-3.0-or-later

//! Starts the app and shows its main window.

use std::path::PathBuf;

use gpui::{
    App, KeyBinding, Menu, MenuItem, Task, TitlebarOptions, Window, WindowHandle, WindowOptions,
    actions, prelude::*,
};
use gpui_component::{Root, Theme, ThemeRegistry};

use crate::connected::Finder;
use crate::preferences::{self, PreferencesWindow};
use crate::session::Places;
use crate::transmitters::Transmitter;
use crate::window_place::{self, Which};
use crate::workspace::{Command, MainWindow};

pub const APP_NAME: &str = "TX Workshop";

/// Matches the bundle identifier on macOS and the desktop file on Linux.
const APP_ID: &str = "io.github.pfeerick.tx-workshop";

actions!(
    tx_workshop,
    [OpenCard, OpenFile, Save, Undo, Redo, Settings, Quit]
);

/// A shortcut with the system's usual modifier key.
macro_rules! command_key {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}
pub(crate) use command_key;

/// Sets up the app and opens its main window. A folder named on the command
/// line is opened as a card, and an `.etx` file as one.
///
/// Exits with an error if the window can't be opened, because the app would
/// otherwise keep running with nothing to see.
pub fn start(cx: &mut App) {
    // On Linux, GPUI runs without showing anything if it finds no desktop.
    if cx.compositor_name() == "headless" {
        exit_without_window("no Wayland or X11 desktop was found");
    }

    set_up(cx);
    let window = open_main_window(cx);
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    cx.spawn(async move |cx| {
        let window = match window.await {
            Ok(window) => window,
            Err(error) => exit_without_window(&format!("{error:#}")),
        };
        if let Some(folder) = folder {
            update_main_window(window, cx, |main, window, cx| {
                main.open_path(folder, window, cx);
            });
        }
    })
    .detach();
    cx.activate(true);
}

fn exit_without_window(reason: &str) -> ! {
    eprintln!("{APP_NAME} could not open its window: {reason}");
    std::process::exit(1);
}

pub fn set_up(cx: &mut App) {
    gpui_component::init(cx);
    // Linux has no questions of its own. Tests answer through the system.
    if cfg!(all(target_os = "linux", not(test))) {
        crate::question::use_own(cx);
    }
    if !cx.has_global::<Places>() {
        cx.set_global(Places::of_this_computer());
    }
    if !cx.has_global::<Finder>() {
        cx.set_global(Finder::of_this_computer());
    }
    set_up_theme(cx);
    // These are for the whole app, so that they work wherever the focus is.
    cx.on_action(|_: &OpenCard, cx| command(Command::OpenCard, cx));
    cx.on_action(|_: &OpenFile, cx| command(Command::OpenFile, cx));
    cx.on_action(|_: &Save, cx| command(Command::Save, cx));
    cx.on_action(|_: &Undo, cx| command(Command::Undo, cx));
    cx.on_action(|_: &Redo, cx| command(Command::Redo, cx));
    // This one also works while the main window asks something.
    cx.on_action(|_: &Settings, cx| cx.defer(|cx| open_preferences(None, cx)));
    cx.on_action(|_: &Quit, cx| command(Command::Quit, cx));
    cx.bind_keys([
        KeyBinding::new(command_key!("q"), Quit, None),
        KeyBinding::new(command_key!(","), Settings, None),
        KeyBinding::new(command_key!("o"), OpenCard, None),
        KeyBinding::new(command_key!("shift-o"), OpenFile, None),
        KeyBinding::new(command_key!("s"), Save, None),
        KeyBinding::new(command_key!("z"), Undo, None),
        KeyBinding::new(command_key!("shift-z"), Redo, None),
    ]);
    crate::lines::bind_keys(cx);
    cx.set_menus(vec![
        Menu::new(APP_NAME).items([
            MenuItem::action("Settings…", Settings),
            MenuItem::separator(),
            MenuItem::action(format!("Quit {APP_NAME}"), Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open Card…", OpenCard),
            MenuItem::action("Open .etx File…", OpenFile),
            MenuItem::action("Save", Save),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
        ]),
    ]);
    // The simulator's window is of no use without the main one.
    when_main_window_closes(cx, |cx| cx.quit());
}

pub fn when_main_window_closes(cx: &App, then: fn(&mut App)) {
    cx.on_window_closed(move |cx, _| {
        // The main window can be the one that closes the simulator's, and is out
        // of reach until it's done.
        cx.defer(move |cx| {
            if main_window(cx).is_none() {
                then(cx);
            }
        });
    })
    .detach();
}

fn set_up_theme(cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    registry
        .load_themes_from_str(include_str!("../assets/theme.json"))
        .expect("the app's own theme file is valid");
    let theme = |name| registry.themes()[name].clone();
    let (light, dark) = (theme("TX Workshop Light"), theme("TX Workshop Dark"));
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
        // The same colour for a highlighted line in lists as in menus.
        theme.list.active_highlight = false;
    });
    preferences::set_up(cx);
    crate::report_window::set_up(cx);
}

fn command(command: Command, cx: &mut App) {
    // The action can arrive while the window is being updated, which would keep
    // it out of reach here.
    cx.defer(move |cx| match main_window(cx) {
        Some(window) => update_main_window(window, cx, |main, window, cx| {
            main.command(command, window, cx);
        }),
        None if command == Command::Quit => cx.quit(),
        None => {}
    });
}

fn main_window(cx: &App) -> Option<WindowHandle<Root>> {
    window_with::<MainWindow>(cx)
}

/// The open window that shows such a view.
pub fn window_with<V: Render>(cx: &App) -> Option<WindowHandle<Root>> {
    let mut windows = (cx.windows().into_iter()).filter_map(|window| window.downcast::<Root>());
    windows.find(|window| {
        let root = window.read(cx);
        root.is_ok_and(|root| root.view().clone().downcast::<V>().is_ok())
    })
}

fn update_main_window<C: gpui::AppContext>(
    window: WindowHandle<Root>,
    cx: &mut C,
    update: impl FnOnce(&mut MainWindow, &mut gpui::Window, &mut gpui::Context<MainWindow>),
) {
    // This only fails if the window has just closed.
    let _ = window.update(cx, |root, window, cx| {
        if let Ok(main) = root.view().clone().downcast::<MainWindow>() {
            main.update(cx, |main, cx| update(main, window, cx));
        }
    });
}

fn open_main_window(cx: &mut App) -> Task<gpui::Result<WindowHandle<Root>>> {
    open_window(Which::Main, APP_NAME, cx, MainWindow::new)
}

/// Does something in the main window, and brings it to the front. Call this from
/// another window.
pub fn in_main_window(
    cx: &mut App,
    update: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) + 'static,
) {
    cx.defer(move |cx| {
        if let Some(window) = main_window(cx) {
            update_main_window(window, cx, |main, window, cx| {
                window.activate_window();
                update(main, window, cx);
            });
        }
    });
}

/// Shows the window with the app's own settings, with the page of a transmitter if
/// there is one.
pub fn open_preferences(transmitter: Option<Transmitter>, cx: &mut App) {
    if let Some(window) = window_with::<PreferencesWindow>(cx) {
        // This only fails if the window has just closed.
        let _ = window.update(cx, |root, window, cx| {
            let view = root.view().clone().downcast::<PreferencesWindow>();
            if let (Ok(view), Some(transmitter)) = (view, transmitter) {
                view.update(cx, |view, cx| view.show(transmitter, window, cx));
            }
            window.activate_window();
        });
        return;
    }
    let title = format!("{APP_NAME} Settings");
    let opening = open_window(Which::Preferences, &title, cx, |window, cx| {
        let mut view = PreferencesWindow::new(window, cx);
        if let Some(transmitter) = transmitter {
            view.show(transmitter, window, cx);
        }
        view
    });
    cx.spawn(async move |_| {
        if let Err(error) = opening.await {
            eprintln!("The window with the app's settings couldn't be opened: {error:#}");
        }
    })
    .detach();
}

/// Opens one of the app's windows where it was last time.
pub fn open_window<V: Render>(
    which: Which,
    title: &str,
    cx: &mut App,
    view: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> Task<gpui::Result<WindowHandle<Root>>> {
    let (bounds, display_id) = window_place::opening(which, cx);
    let options = WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: Some(which.smallest()),
        titlebar: Some(TitlebarOptions {
            title: Some(title.to_owned().into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let view = cx.new(|cx| view(window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    async fn opens_one_window(cx: &mut TestAppContext) {
        cx.update(set_up);
        let window = cx.update(open_main_window).await.unwrap();

        assert_eq!(cx.windows(), [window.into()]);
    }
}
