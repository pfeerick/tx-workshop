// SPDX-License-Identifier: GPL-3.0-or-later

// Release builds on Windows open without a console window behind the app.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod describe;
mod document;
mod mix_editor;
mod mix_table;
mod session;
mod settings_view;
mod simulator_panel;
mod simulator_view;
#[cfg(test)]
mod test_card;
mod times;
mod workspace;

fn main() {
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(app::start);
}
