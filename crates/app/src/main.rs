// SPDX-License-Identifier: GPL-3.0-or-later

// Release builds on Windows open without a console window behind the app.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;

fn main() {
    gpui_platform::application().run(app::start);
}
