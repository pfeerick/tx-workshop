// SPDX-License-Identifier: GPL-3.0-or-later

//! How large the simulated radio's screen is shown.

use std::fs;
use std::io::Result;
use std::path::Path;

use gpui::{Pixels, Size, px, size};

/// More would take too long to draw 30 times a second.
const MOST_DOTS: u32 = 2_500_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zoom {
    /// As large as there is room for.
    #[default]
    Fit,
    /// So many points of the computer's screen for each dot, across and down.
    Times(u8),
}

impl Zoom {
    pub const ALL: [Zoom; 4] = [Zoom::Fit, Zoom::Times(1), Zoom::Times(2), Zoom::Times(3)];

    pub fn label(self) -> String {
        match self {
            Zoom::Fit => "Fit".into(),
            Zoom::Times(1) => "1:1".into(),
            Zoom::Times(times) => format!("{times}x"),
        }
    }

    /// The size of a screen with these dots. `room` only matters to [`Zoom::Fit`].
    pub fn size(self, dots: (u16, u16), room: Size<Pixels>) -> Size<Pixels> {
        let (across, down) = (f32::from(dots.0), f32::from(dots.1));
        let times = match self {
            Zoom::Fit => (f32::from(room.width) / across).min(f32::from(room.height) / down),
            Zoom::Times(times) => f32::from(times),
        };
        size(px(across * times), px(down * times))
    }
}

/// The zoom next to the table and the one in the simulator's own window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zooms {
    pub panel: Zoom,
    pub own_window: Zoom,
}

impl Zooms {
    pub fn read(file: &Path) -> Zooms {
        let text = fs::read_to_string(file).unwrap_or_default();
        let zoom = |name: &str| {
            let mut words = text.lines().filter_map(|line| line.split_once(' '));
            let label = words.find(|(word, _)| *word == name).map(|(_, zoom)| zoom);
            let zoom = label.and_then(|label| {
                let mut all = Zoom::ALL.into_iter();
                all.find(|zoom| zoom.label() == label.trim())
            });
            zoom.unwrap_or_default()
        };
        Zooms {
            panel: zoom("panel"),
            own_window: zoom("window"),
        }
    }

    pub fn write(self, file: &Path) -> Result<()> {
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let (panel, own_window) = (self.panel.label(), self.own_window.label());
        fs::write(file, format!("panel {panel}\nwindow {own_window}\n"))
    }
}

/// How often to repeat each dot, across and down, before the picture is drawn at
/// `scale` of the computer's dots for each of its own. Drawing blurs what it
/// makes larger, so the dots stay sharp if this does the work.
pub fn repeats(scale: f32, dots: (u16, u16)) -> u32 {
    // Sizes are rounded on their way here.
    let whole = (scale + 0.01).floor().clamp(1., 64.) as u32;
    let dots = u32::from(dots.0) * u32::from(dots.1);
    let fits = |times: &u32| whole.is_multiple_of(*times) && dots * times * times <= MOST_DOTS;
    (1..=whole).rev().find(fits).unwrap_or(1)
}

/// Repeats each pixel of four bytes, across and down.
pub fn repeat(pixels: &[u8], width: u32, times: u32) -> Vec<u8> {
    let (width, times) = (width as usize, times as usize);
    let mut larger = Vec::with_capacity(pixels.len() * times * times);
    for row in pixels.chunks_exact(width * 4) {
        let start = larger.len();
        for pixel in row.as_chunks::<4>().0 {
            for _ in 0..times {
                larger.extend_from_slice(pixel);
            }
        }
        let end = larger.len();
        for _ in 1..times {
            larger.extend_from_within(start..end);
        }
    }
    larger
}

#[cfg(test)]
mod tests {
    use super::*;

    const T15: (u16, u16) = (480, 320);

    #[test]
    fn sizes() {
        let room = size(px(240.), px(400.));
        assert_eq!(Zoom::Fit.size(T15, room), size(px(240.), px(160.)));
        assert_eq!(Zoom::Times(1).size(T15, room), size(px(480.), px(320.)));
        assert_eq!(
            Zoom::Times(3).size((128, 64), room),
            size(px(384.), px(192.))
        );
    }

    #[test]
    fn repeats_whole_dots_within_reason() {
        assert_eq!(repeats(0.7, T15), 1);
        assert_eq!(repeats(1.999, T15), 2);
        assert_eq!(repeats(4., T15), 4);
        // Three, and drawing doubles that.
        assert_eq!(repeats(6., T15), 3);
        assert_eq!(repeats(6., (128, 64)), 6);
    }

    #[test]
    fn repeats_pixels() {
        let (a, b) = ([1, 2, 3, 4], [5, 6, 7, 8]);
        let row = [a, a, b, b].concat();
        assert_eq!(repeat(&[a, b].concat(), 2, 2), [row.clone(), row].concat());
        assert_eq!(repeat(&[a, b].concat(), 1, 1), [a, b].concat());
    }

    #[test]
    fn remembers() {
        let folder = crate::session::tests::own_folder();
        let file = folder.join("new/zoom.txt");
        assert_eq!(Zooms::read(&file), Zooms::default());
        for own_window in Zoom::ALL {
            let zooms = Zooms {
                panel: Zoom::Times(1),
                own_window,
            };
            zooms.write(&file).unwrap();
            assert_eq!(Zooms::read(&file), zooms);
        }
        fs::write(&file, "panel 99x\nwindow").unwrap();
        assert_eq!(Zooms::read(&file), Zooms::default());
    }
}
