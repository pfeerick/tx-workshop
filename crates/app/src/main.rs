// SPDX-License-Identifier: GPL-3.0-or-later

// Release builds on Windows open without a console window behind the app.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod backups;
mod buttons;
mod card_files;
mod card_picture;
mod checks;
mod compare_view;
mod connected;
mod curve_drawing;
mod curve_field;
mod curves;
mod document;
mod download_all;
mod downloads;
mod entry_form;
mod entry_table;
mod etx;
mod features;
mod firmware_window;
mod firmwares;
mod flight_modes;
mod form;
mod global_functions;
mod global_variables;
mod heli;
mod input_editor;
mod input_table;
mod job;
mod joystick;
mod joystick_view;
mod knob;
mod labels;
mod lines;
mod live_values;
mod log_view;
mod log_window;
mod logical_switches;
mod main_screens;
mod mix_editor;
mod mix_table;
mod mixer_scripts;
mod mock_up;
mod model_copies;
mod model_picker;
mod model_settings;
mod models;
mod modules;
mod moved_trims;
mod new_transmitter;
mod output_editor;
mod output_table;
mod packs;
mod packs_view;
mod parts;
mod preferences;
mod previews;
mod profile;
mod question;
mod radio_document;
mod radio_group;
mod radio_saving;
mod report_window;
mod reports;
mod sections;
mod session;
mod simulator_panel;
mod simulator_view;
mod simulator_window;
mod simulators;
mod special_functions;
mod splash_files;
mod splash_window;
mod telemetry;
mod telemetry_screens;
#[cfg(test)]
mod test_card;
mod themes;
mod themes_view;
mod timers;
mod to_card;
mod transmitter_form;
mod transmitters;
mod trims;
mod unfinished;
mod usb;
mod window_place;
mod workspace;
mod zoom;

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};
use tx_workshop_describe::{self as describe, number, percent, times};

gpui_kit_assets::icon_assets!(
    MoreIcons,
    [
        Lock,
        LockOpen,
        PictureInPicture2,
        SquareArrowOutUpRight,
        Volume2,
        VolumeX
    ]
);

/// The icons that the library's own controls use, and ours.
struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match MoreIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => gpui_kit_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut icons = gpui_kit_assets::Assets.list(path)?;
        icons.extend(MoreIcons.list(path)?);
        Ok(icons)
    }
}

fn main() {
    gpui_platform::application()
        .with_assets(Icons)
        .run(app::start);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_has_the_icons_that_it_names() {
        for icon in [
            "lock",
            "lock-open",
            "picture-in-picture-2",
            "square-arrow-out-up-right",
            "plus",
            "volume-2",
            "volume-x",
            "ellipsis",
        ] {
            let icon = Icons.load(&format!("icons/{icon}.svg")).unwrap();
            assert!(icon.is_some());
        }
    }
}
