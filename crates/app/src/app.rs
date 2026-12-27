// SPDX-License-Identifier: GPL-3.0-or-later

//! Starts the app and shows its main window.

use gpui::{
    AnyWindowHandle, App, Bounds, Context, KeyBinding, Menu, MenuItem, Task, TitlebarOptions,
    Window, WindowBounds, WindowOptions, actions, div, prelude::*, px, rgb, size,
};

pub const APP_NAME: &str = "TX Workshop";

/// Matches the bundle identifier on macOS and the desktop file on Linux.
const APP_ID: &str = "io.github.pfeerick.tx-workshop";

actions!(tx_workshop, [Quit]);

/// Sets up the app and opens its main window.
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
    cx.spawn(async move |_| {
        if let Err(error) = window.await {
            exit_without_window(&format!("{error:#}"));
        }
    })
    .detach();
    cx.activate(true);
}

fn exit_without_window(reason: &str) -> ! {
    eprintln!("{APP_NAME} could not open its window: {reason}");
    std::process::exit(1);
}

fn set_up(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    let quit_keys = if cfg!(target_os = "macos") {
        "cmd-q"
    } else {
        "ctrl-q"
    };
    cx.bind_keys([KeyBinding::new(quit_keys, Quit, None)]);
    cx.set_menus(vec![
        Menu::new(APP_NAME).items([MenuItem::action(format!("Quit {APP_NAME}"), Quit)]),
    ]);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

fn open_main_window(cx: &mut App) -> Task<gpui::Result<AnyWindowHandle>> {
    let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.), px(400.))),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_NAME.into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let window = cx.open_window(options, |_, cx| cx.new(|_| MainWindow));
    cx.spawn(async move |_| Ok(window.await?.into()))
}

/// The app's main window. It has nothing to edit yet.
struct MainWindow;

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .bg(rgb(0xf6f7f9))
            .text_color(rgb(0x1f2933))
            .child(div().text_3xl().child(APP_NAME))
            .child(
                div()
                    .text_color(rgb(0x52606d))
                    .child(concat!("Version ", env!("CARGO_PKG_VERSION"))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    async fn opens_one_window(cx: &mut TestAppContext) {
        cx.update(set_up);
        let window = cx.update(open_main_window).await.unwrap();

        assert_eq!(cx.windows(), [window]);
        assert!(window.downcast::<MainWindow>().is_some());
    }
}
