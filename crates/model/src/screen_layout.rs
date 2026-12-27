// SPDX-License-Identifier: GPL-3.0-or-later

//! How a colour radio divides its main screens, for a preview.

use crate::codes::codes;
use crate::main_screen::ScreenOptions;
use crate::names::Knob;
use crate::radios::{Hardware, KnobType, RadioType};

codes! {
    /// How a main screen is divided. The names count rows, from left to right.
    #[derive(Hash)]
    ScreenLayout {
        /// One large row above two small ones.
        OneAndTwo = "Layout1P2",
        /// One on the left, and rows on the right.
        OneAndThree = "Layout1P3",
        OneAndFour = "Layout1P4",
        /// A single place, with the bars around it.
        Full = "Layout1x1",
        /// A single place for a script that takes over the whole screen. The
        /// radio offers no bars with it.
        App = "Layout1x1AM",
        TwoRows = "Layout1x2",
        ThreeRows = "Layout1x3",
        FourRows = "Layout1x4",
        SixRows = "Layout1x6",
        /// Rows on the left, and one on the right.
        TwoAndOne = "Layout2P1",
        TwoAndThree = "Layout2P3",
        TwoColumns = "Layout2x1",
        TwoByTwo = "Layout2x2",
        TwoByThree = "Layout2x3",
        TwoByFour = "Layout2x4",
        FourAndTwo = "Layout4P2",
        /// The same with a large row above a small one on the right.
        FourAndUnevenTwo = "Layout4P2B",
    }
}

/// A place of a layout in twelfths of the area, from the left and the top.
type Place = (u16, u16, u16, u16);

/// Where a column starts and how wide it is.
const LEFT: (u16, u16) = (0, 6);
const RIGHT: (u16, u16) = (6, 6);
const WHOLE: (u16, u16) = (0, 12);

/// Rows of these heights, from the top.
fn column((x, width): (u16, u16), heights: &[u16]) -> Vec<Place> {
    let mut y = 0;
    let row = |height: &u16| {
        let place = (x, y, width, *height);
        y += height;
        place
    };
    heights.iter().map(row).collect()
}

impl ScreenLayout {
    pub(crate) fn read(text: &str) -> Option<ScreenLayout> {
        match text {
            // Its name in older files.
            "Layout6x1" => Some(ScreenLayout::SixRows),
            _ => ScreenLayout::parse(text),
        }
    }

    /// The name that the radio shows.
    pub fn label(self) -> &'static str {
        match self {
            ScreenLayout::OneAndTwo => "1 + 2",
            ScreenLayout::OneAndThree => "1 + 3",
            ScreenLayout::OneAndFour => "1 + 4",
            ScreenLayout::Full => "Full screen",
            ScreenLayout::App => "App mode",
            ScreenLayout::TwoRows => "1 x 2",
            ScreenLayout::ThreeRows => "1 x 3",
            ScreenLayout::FourRows => "1 x 4",
            ScreenLayout::SixRows => "1 x 6",
            ScreenLayout::TwoAndOne => "2 + 1",
            ScreenLayout::TwoAndThree => "2 + 3",
            ScreenLayout::TwoColumns => "2 x 1",
            ScreenLayout::TwoByTwo => "2 x 2",
            ScreenLayout::TwoByThree => "2 x 3",
            ScreenLayout::TwoByFour => "2 x 4",
            ScreenLayout::FourAndTwo => "4 + 2",
            ScreenLayout::FourAndUnevenTwo => "4 + 2B",
        }
    }

    /// In the order of their numbers in the file.
    fn shares(self) -> Vec<Place> {
        const QUARTERS: &[u16] = &[3; 4];
        const THIRDS: &[u16] = &[4; 3];
        const HALVES: &[u16] = &[6; 2];
        const ONE: &[u16] = &[12];
        let columns = |left, right| [column(LEFT, left), column(RIGHT, right)].concat();
        match self {
            ScreenLayout::OneAndTwo => column(WHOLE, &[6, 3, 3]),
            ScreenLayout::OneAndThree => columns(ONE, THIRDS),
            ScreenLayout::OneAndFour => columns(ONE, QUARTERS),
            ScreenLayout::Full | ScreenLayout::App => column(WHOLE, ONE),
            ScreenLayout::TwoRows => column(WHOLE, HALVES),
            ScreenLayout::ThreeRows => column(WHOLE, THIRDS),
            ScreenLayout::FourRows => column(WHOLE, QUARTERS),
            ScreenLayout::SixRows => column(WHOLE, &[2; 6]),
            // The one on the right comes first.
            ScreenLayout::TwoAndOne => [column(RIGHT, ONE), column(LEFT, HALVES)].concat(),
            ScreenLayout::TwoAndThree => columns(HALVES, THIRDS),
            ScreenLayout::TwoColumns => columns(ONE, ONE),
            ScreenLayout::TwoByTwo => columns(HALVES, HALVES),
            ScreenLayout::TwoByThree => {
                let mut places = columns(THIRDS, THIRDS);
                // The top one on the right comes last.
                places[3..].rotate_left(1);
                places
            }
            ScreenLayout::TwoByFour => columns(QUARTERS, QUARTERS),
            ScreenLayout::FourAndTwo => columns(QUARTERS, HALVES),
            ScreenLayout::FourAndUnevenTwo => columns(QUARTERS, &[9, 3]),
        }
    }

    /// How many widgets it has room for.
    pub fn places(self) -> usize {
        self.shares().len()
    }

    /// Parts that can have a background of their own. These don't change over.
    fn panel_shares(self) -> Vec<Place> {
        match self {
            ScreenLayout::SixRows => column(WHOLE, &[12]),
            ScreenLayout::TwoByFour => ScreenLayout::TwoColumns.shares(),
            _ => Vec::new(),
        }
    }

    /// How many parts of the screen can have a background of their own.
    pub fn panels(self) -> usize {
        self.panel_shares().len()
    }

    /// Whether the radio offers bars around it.
    pub fn has_bars(self) -> bool {
        self != ScreenLayout::App
    }

    /// Whether there is a left and a right to change over.
    pub fn can_be_mirrored(self) -> bool {
        self.shares().iter().any(|(_, _, width, _)| *width < 12)
    }
}

/// A part of the screen, in the radio's own pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// Where everything is on a main screen, as the simulated radios draw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenPlan {
    /// The width and height of the whole screen.
    pub size: (u16, u16),
    pub top_bar: Option<Area>,
    /// The layout's places in the order of their widgets.
    pub places: Vec<Area>,
    /// The parts that can have a background, in the order of
    /// [`ScreenOptions::panels`].
    pub panels: Vec<Area>,
    pub trims: Vec<Area>,
    /// The knobs and sliders.
    pub sliders: Vec<Area>,
    /// Where the flight mode's name is, in the middle.
    pub flight_mode: Option<Area>,
}

/// The sizes that depend on the screen.
struct Sizes {
    /// The space at the edge if there is any bar but the top one.
    margin: u16,
    /// The thickness of a trim or slider.
    bar: u16,
    bar_length: u16,
    top_bar: u16,
    /// The height of the flight mode's name.
    label: u16,
    /// Where the top bar's widgets start, and how far apart they are.
    first_place: u16,
    place_step: u16,
    place_gap: u16,
    /// From the top of the screen.
    place_top: u16,
    place_height: u16,
}

impl Sizes {
    fn of(radio: &RadioType) -> Sizes {
        let usual = Sizes {
            margin: 8,
            bar: 17,
            bar_length: 177,
            top_bar: 45,
            label: 21,
            first_place: 48,
            place_step: 72,
            place_gap: 2,
            place_top: 3,
            place_height: 39,
        };
        match radio.screen {
            (800.., _) => Sizes {
                margin: 11,
                bar: 23,
                bar_length: 243,
                top_bar: 62,
                label: 29,
                first_place: 66,
                place_step: 105,
                place_gap: 3,
                place_top: 4,
                place_height: 54,
            },
            (..480, ..480) => Sizes {
                margin: 6,
                bar: 15,
                bar_length: 111,
                top_bar: 36,
                label: 17,
                first_place: 39,
                place_step: 58,
                place_gap: 2,
                place_top: 2,
                place_height: 32,
            },
            (..480, _) => Sizes {
                bar_length: 137,
                ..usual
            },
            _ => usual,
        }
    }
}

impl ScreenPlan {
    /// Leaves out the places if the layout isn't known.
    pub fn new(
        layout: Option<ScreenLayout>,
        options: &ScreenOptions,
        hardware: &Hardware,
    ) -> ScreenPlan {
        let radio = hardware.radio;
        let sizes = Sizes::of(radio);
        let (width, height) = radio.screen;
        let when = |on: bool, size: u16| if on { size } else { 0 };
        let has_top_bar = options.top_bar && layout != Some(ScreenLayout::App);
        let (trims, sliders) = (options.trims, options.sliders);
        let has_side_sliders = sliders && radio.knobs.len() > 2;
        let has_middle_slider = sliders && has_middle_slider(hardware);
        let has_edge = options.flight_mode || trims || sliders;

        let margin = when(has_edge, sizes.margin);
        let bars = when(trims, sizes.bar);
        let left = margin + bars + when(has_side_sliders, sizes.bar);
        let top = when(has_top_bar, sizes.top_bar) + margin;
        let label = when(options.flight_mode, sizes.label);
        // The name is above the slider in the middle, if there is one.
        let middle = label + when(has_middle_slider, sizes.bar);
        let bottom = margin + middle.max(bars + when(sliders, sizes.bar));
        let area = Area {
            x: left,
            y: top,
            width: width - 2 * left,
            height: height - top - bottom,
        };
        let divide = |shares: &[Place], is_mirrored: bool| -> Vec<Area> {
            let place = |(x, y, w, h): &Place| {
                let x = if is_mirrored { 12 - x - w } else { *x };
                Area {
                    x: area.x + area.width * x / 12,
                    y: area.y + area.height * y / 12,
                    width: area.width * w / 12,
                    height: area.height * h / 12,
                }
            };
            shares.iter().map(place).collect()
        };

        // Trims are further in than knobs and sliders.
        let sides = |inset: u16| {
            let y = (height - sizes.bar_length).div_ceil(2);
            [inset, width - sizes.bar - inset].map(|x| Area {
                x,
                y,
                width: sizes.bar,
                height: sizes.bar_length,
            })
        };
        let below = |inset: u16| {
            [0, width - sizes.bar_length].map(|x| Area {
                x,
                y: height - sizes.bar - inset,
                width: sizes.bar_length,
                height: sizes.bar,
            })
        };
        let mut plan = ScreenPlan {
            size: radio.screen,
            top_bar: has_top_bar.then_some(Area {
                x: 0,
                y: 0,
                width,
                height: sizes.top_bar,
            }),
            places: layout.map_or_else(Vec::new, |layout| {
                divide(&layout.shares(), options.is_mirrored)
            }),
            panels: layout.map_or_else(Vec::new, |layout| divide(&layout.panel_shares(), false)),
            trims: Vec::new(),
            sliders: Vec::new(),
            flight_mode: options.flight_mode.then_some(Area {
                x: sizes.bar_length,
                y: height - middle,
                width: width - 2 * sizes.bar_length,
                height: sizes.label,
            }),
        };
        if trims {
            plan.trims.extend(sides(when(has_side_sliders, sizes.bar)));
            plan.trims.extend(below(when(sliders, sizes.bar)));
        }
        if sliders {
            if has_side_sliders {
                plan.sliders.extend(sides(0));
            }
            plan.sliders.extend(below(0));
        }
        if has_middle_slider {
            let own = 84;
            plan.sliders.push(Area {
                x: (width - own) / 2,
                y: height - sizes.bar,
                width: own,
                height: sizes.bar,
            });
        }
        plan
    }
}

/// Whether there is something between the two sliders at the bottom: a knob with
/// six positions, or the second of three knobs on a radio that also has sliders.
fn has_middle_slider(hardware: &Hardware) -> bool {
    let knobs = hardware.radio.knobs;
    let Some(number) = knobs.iter().position(|place| place.knob == Knob::P2) else {
        return false;
    };
    let has = |knob| hardware.radio.knob(knob).is_some();
    match hardware.knob_type(number) {
        KnobType::SixPositions => true,
        KnobType::None => false,
        _ => knobs[number].usual_type != KnobType::SixPositions && has(Knob::P3) && has(Knob::SL1),
    }
}

impl RadioType {
    /// How many places its top bar has for widgets of the usual size. 0 without
    /// a colour screen.
    pub fn top_bar_places(&self) -> u8 {
        match self.screen {
            _ if !self.has_colour_screen => 0,
            (800.., _) => 7,
            (480.., _) => 6,
            (_, 480..) => 4,
            _ => 5,
        }
    }

    /// Where widgets of these sizes are in the top bar. The sizes are those of
    /// [`TopBarPlace::size`](crate::TopBarPlace::size).
    pub fn top_bar_areas(&self, sizes: impl IntoIterator<Item = u8>) -> Vec<Area> {
        let own = Sizes::of(self);
        let mut x = own.first_place;
        let place = |size: u8| {
            let step = own.place_step * u16::from(size);
            let area = Area {
                x,
                y: own.place_top,
                // The last one can reach the edge.
                width: (step - own.place_gap).min(self.screen.0.saturating_sub(x)),
                height: own.place_height,
            };
            x += step;
            area
        };
        sizes.into_iter().map(place).collect()
    }
}
