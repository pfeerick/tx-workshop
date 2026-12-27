// SPDX-License-Identifier: GPL-3.0-or-later

//! Starts the app and shows its main window.

use std::path::PathBuf;

use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, Task, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, actions, prelude::*, px, size,
};
use gpui_component::{Root, Theme, ThemeRegistry};

use crate::session::Places;
use crate::workspace::{Command, MainWindow};

pub const APP_NAME: &str = "TX Workshop";

/// Matches the bundle identifier on macOS and the desktop file on Linux.
const APP_ID: &str = "io.github.pfeerick.tx-workshop";

actions!(tx_workshop, [OpenCard, Save, Undo, Redo, Quit]);

/// A shortcut with the system's usual modifier key.
macro_rules! command {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// Sets up the app and opens its main window. A folder named on the command
/// line is opened as a card.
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
                main.open_card(folder, window, cx);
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
    if !cx.has_global::<Places>() {
        cx.set_global(Places::of_this_computer());
    }
    set_up_theme(cx);
    // These are for the whole app, so that they work wherever the focus is.
    cx.on_action(|_: &OpenCard, cx| command(Command::OpenCard, cx));
    cx.on_action(|_: &Save, cx| command(Command::Save, cx));
    cx.on_action(|_: &Undo, cx| command(Command::Undo, cx));
    cx.on_action(|_: &Redo, cx| command(Command::Redo, cx));
    cx.on_action(|_: &Quit, cx| command(Command::Quit, cx));
    cx.bind_keys([
        KeyBinding::new(command!("q"), Quit, None),
        KeyBinding::new(command!("o"), OpenCard, None),
        KeyBinding::new(command!("s"), Save, None),
        KeyBinding::new(command!("z"), Undo, None),
        KeyBinding::new(command!("shift-z"), Redo, None),
    ]);
    cx.set_menus(vec![
        Menu::new(APP_NAME).items([MenuItem::action(format!("Quit {APP_NAME}"), Quit)]),
        Menu::new("File").items([
            MenuItem::action("Open Card…", OpenCard),
            MenuItem::action("Save", Save),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
        ]),
    ]);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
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
    Theme::sync_system_appearance(None, cx);
}

fn command(command: Command, cx: &mut App) {
    // The action can arrive while the window is being updated, which would keep
    // it out of reach here.
    cx.defer(move |cx| {
        let window = cx.windows().first().and_then(|w| w.downcast::<Root>());
        match window {
            Some(window) => update_main_window(window, cx, |main, window, cx| {
                main.command(command, window, cx);
            }),
            None if command == Command::Quit => cx.quit(),
            None => {}
        }
    });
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
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(800.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_NAME.into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let main = cx.new(|cx| MainWindow::new(window, cx));
        cx.new(|cx| Root::new(main, window, cx))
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
