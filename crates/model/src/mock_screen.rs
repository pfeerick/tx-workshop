// SPDX-License-Identifier: GPL-3.0-or-later

//! Mock-ups of a few of the radio's screens in a theme's colours.
//!
//! Which colour goes where, and the sizes, were measured in pictures of
//! simulated radios with every size of screen. The drawings are our own.

use crate::colour::{Colour, ThemeColours};
use crate::main_screen::ScreenOptions;
use crate::radios::{Hardware, OtherSettings, RadioType};
use crate::screen_layout::{Area, ScreenLayout, ScreenPlan};

/// A screen that shows what a theme looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MockScreen {
    /// The main screen with a few widgets. The only one with the theme's
    /// background picture.
    Main,
    /// The menu, with the pages of the model setup.
    Menu,
    /// A page with a list.
    Mixes,
    /// A page with fields and buttons. One of the fields is being changed.
    Settings,
    /// What the radio shows if the throttle isn't down when it starts.
    Warning,
}

/// A part of a mock-up, in the radio's own pixels. Colours are `0xRRGGBB`.
///
/// Draw them in their order. Some reach over the edge of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MockShape {
    /// Where the theme's picture goes, without changing its size, or this
    /// colour if it has none. [`ThemePictures::background`] finds the picture.
    ///
    /// [`ThemePictures::background`]: crate::ThemePictures::background
    Background { area: Area, colour: u32 },
    Box {
        area: Area,
        fill: Option<u32>,
        /// The width and colour of the border, which is inside the area.
        border: Option<(u16, u32)>,
        /// The radius of the corners.
        corner: u16,
    },
    Polygon {
        points: Vec<(u16, u16)>,
        colour: u32,
    },
    /// One line of text, in the middle of the area's height.
    Text {
        area: Area,
        text: &'static str,
        align: TextAlign,
        /// The size of the font.
        size: u16,
        is_bold: bool,
        colour: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Middle,
    Right,
}

/// The theme's colours by what the radio uses them for.
struct Paints {
    /// Text on [`Paints::page`] and in lists.
    text: u32,
    /// Fields and buttons, and what is on the coloured parts.
    field: u32,
    /// What is off or missing in the top bar.
    off: u32,
    /// The top bar, and what is in fields and buttons.
    strong: u32,
    /// Around fields and buttons.
    edge: u32,
    page: u32,
    focus: u32,
    edit: u32,
    active: u32,
    warning: u32,
    menu: u32,
    menu_text: u32,
}

/// The battery has the same colour in every theme.
const BATTERY: u32 = 0x4CAF50;

/// The first colour with a little of the other, of 256 parts.
fn mixed(first: u32, other: u32, parts: u32) -> u32 {
    let part = |shift: u32| {
        let of = |colour: u32| (colour >> shift) & 0xFF;
        let sum = of(first) * (256 - parts) + of(other) * parts;
        (sum / 256) << shift
    };
    part(16) | part(8) | part(0)
}

impl Paints {
    fn of(theme: &ThemeColours) -> Paints {
        let own = |number| Colour::Own(number).in_theme(theme);
        Paints {
            text: own(0),
            field: own(1),
            off: own(2),
            strong: own(3),
            edge: own(4),
            page: Colour::BACKGROUND.in_theme(theme),
            focus: own(6),
            edit: own(7),
            active: own(8),
            warning: own(9),
            menu: own(11),
            menu_text: own(12),
        }
    }
}

/// What doesn't simply grow with the screen.
struct Sizes {
    /// In fortieths of the size on a screen with 480 x 320.
    scale: u16,
    /// The height of a line in a list, and from one to the next.
    line: (u16, u16),
    /// The same for a field.
    field: (u16, u16),
    /// Where the fields start, how wide they are, and from one to the next.
    fields: (u16, u16, u16),
    /// The height of the large buttons, and from one to the next.
    button: (u16, u16),
    /// Where the pages start in the menu, their height, and from one to the
    /// next.
    menu: (u16, u16, u16),
}

impl Sizes {
    fn of(radio: &RadioType) -> Sizes {
        let usual = Sizes {
            scale: 40,
            line: (37, 39),
            field: (32, 38),
            fields: (218, 70, 72),
            button: (62, 66),
            menu: (135, 87, 93),
        };
        match radio.screen {
            (800.., _) => Sizes {
                scale: 55,
                line: (49, 52),
                field: (44, 52),
                fields: (363, 96, 99),
                button: (85, 91),
                menu: (200, 133, 141),
            },
            (..480, ..480) => Sizes {
                scale: 32,
                line: (33, 35),
                field: (26, 31),
                fields: (130, 56, 58),
                button: (50, 53),
                menu: (104, 64, 71),
            },
            (..480, _) => Sizes {
                fields: (130, 52, 54),
                menu: (36, 69, 73),
                ..usual
            },
            (_, ..320) => Sizes {
                menu: (119, 71, 77),
                ..usual
            },
            _ => usual,
        }
    }
}

/// A mock-up that is being drawn.
struct Canvas {
    shapes: Vec<MockShape>,
    paints: Paints,
    sizes: Sizes,
    width: u16,
    height: u16,
}

impl RadioType {
    /// Draws one of this radio's screens in these colours. Nothing for a radio
    /// without colours. The size is that of [`RadioType::screen`].
    pub fn mock_screen(&'static self, screen: MockScreen, theme: &ThemeColours) -> Vec<MockShape> {
        if !self.has_colour_screen {
            return Vec::new();
        }
        let mut canvas = Canvas {
            shapes: Vec::new(),
            paints: Paints::of(theme),
            sizes: Sizes::of(self),
            width: self.screen.0,
            height: self.screen.1,
        };
        match screen {
            MockScreen::Main => canvas.main(self),
            MockScreen::Menu => canvas.menu(),
            MockScreen::Mixes => canvas.mixes(),
            MockScreen::Settings => canvas.settings(),
            MockScreen::Warning => canvas.warning(),
        }
        canvas.shapes
    }
}

impl MockScreen {
    pub const ALL: [MockScreen; 5] = [
        MockScreen::Main,
        MockScreen::Menu,
        MockScreen::Mixes,
        MockScreen::Settings,
        MockScreen::Warning,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MockScreen::Main => "Main screen",
            MockScreen::Menu => "Menu",
            MockScreen::Mixes => "Mixes",
            MockScreen::Settings => "Settings",
            MockScreen::Warning => "Warning",
        }
    }
}

impl Canvas {
    /// The size on this screen of something on one with 480 x 320.
    fn px(&self, size: u16) -> u16 {
        (size * self.sizes.scale + 20) / 40
    }

    fn is_upright(&self) -> bool {
        self.height > self.width
    }

    fn fill(&mut self, x: u16, y: u16, width: u16, height: u16, fill: u32) {
        self.rounded((x, y, width, height), Some(fill), 0, None);
    }

    fn rounded(
        &mut self,
        (x, y, width, height): (u16, u16, u16, u16),
        fill: Option<u32>,
        corner: u16,
        border: Option<(u16, u32)>,
    ) {
        self.shapes.push(MockShape::Box {
            area: Area {
                x,
                y,
                width,
                height,
            },
            fill,
            border,
            corner,
        });
    }

    fn text(
        &mut self,
        (x, y, width, height): (u16, u16, u16, u16),
        text: &'static str,
        align: TextAlign,
        size: u16,
        colour: u32,
    ) {
        self.shapes.push(MockShape::Text {
            area: Area {
                x,
                y,
                width,
                height,
            },
            text,
            align,
            size: self.px(size),
            is_bold: size > 17,
            colour,
        });
    }

    /// Text to the right of `x` with its middle at `y`.
    fn label(&mut self, x: u16, y: u16, text: &'static str, size: u16, colour: u32) {
        let half = self.px(size) * 5 / 8;
        let area = (x, y - half, self.width - x, 2 * half);
        self.text(area, text, TextAlign::Left, size, colour);
    }

    /// A field or button with a coloured edge.
    fn field(&mut self, area: (u16, u16, u16, u16), fill: u32) {
        let (corner, edge) = (self.px(5), self.paints.edge);
        self.rounded(area, Some(fill), corner, Some((2, edge)));
    }

    /// The ring around what is in focus. It is a little larger.
    fn focus(&mut self, (x, y, width, height): (u16, u16, u16, u16), fill: u32) {
        let (corner, border) = (self.px(7), Some((self.px(4), self.paints.focus)));
        let area = (x - 2, y - 2, width + 4, height + 4);
        self.rounded(area, Some(fill), corner, border);
    }

    /// A square with a cross that closes a page or the menu.
    fn close(&mut self, x: u16, y: u16, colour: u32) {
        let (side, line) = (self.px(28), self.px(3));
        let corner = self.px(2);
        self.rounded((x, y, side, side), None, corner, Some((line, colour)));
        let (from, to) = (self.px(7), side - self.px(7));
        for (left, right) in [(from, to), (to, from)] {
            let half = self.px(3).div_ceil(2);
            let points = vec![
                (x + left - half, y + from),
                (x + left + half, y + from),
                (x + right + half, y + to),
                (x + right - half, y + to),
            ];
            self.shapes.push(MockShape::Polygon { points, colour });
        }
    }

    /// The bar at the top of every screen but the menu, with an arrow at the
    /// left.
    fn header(&mut self) -> u16 {
        let height = self.px(45);
        self.fill(0, 0, self.width, height, self.paints.strong);
        let (body, tip) = (self.px(36), self.px(44));
        self.shapes.push(MockShape::Polygon {
            points: vec![
                (0, 0),
                (body, 0),
                (tip, height / 2),
                (body, height),
                (0, height),
            ],
            colour: self.paints.focus,
        });
        // Something like a picture for the page.
        let (dot, step) = (self.px(9), self.px(13));
        for (column, row) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let at = |start: u16, place: u16| start + place * step;
            let area = (at(self.px(9), column), at(self.px(12), row), dot, dot);
            let corner = self.px(2);
            self.rounded(area, Some(self.paints.field), corner, None);
        }
        height
    }

    /// The colours of a page, its title, and the button that closes it.
    fn page(&mut self, titles: [&'static str; 2]) -> u16 {
        self.fill(0, 0, self.width, self.height, self.paints.page);
        let height = self.header();
        for (text, y) in titles.into_iter().zip([12, 33]) {
            self.label(self.px(50), self.px(y), text, 16, self.paints.field);
        }
        let right = self.width;
        let (body, tip) = (right - self.px(36), right - self.px(44));
        self.shapes.push(MockShape::Polygon {
            points: vec![
                (right, 0),
                (body, 0),
                (tip, height / 2),
                (body, height),
                (right, height),
            ],
            colour: self.paints.focus,
        });
        self.close(right - self.px(34), self.px(8), self.paints.field);
        height
    }

    fn main(&mut self, radio: &'static RadioType) {
        self.shapes.push(MockShape::Background {
            area: Area {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
            },
            colour: self.paints.page,
        });
        self.header();
        self.status();

        let options = ScreenOptions {
            top_bar: true,
            sliders: true,
            trims: true,
            ..Default::default()
        };
        let layout = Some(match self.is_upright() {
            true => ScreenLayout::FourRows,
            false => ScreenLayout::TwoByTwo,
        });
        let hardware = Hardware::new(radio, |_, _, _| None, OtherSettings::default());
        let plan = ScreenPlan::new(layout, &options, &hardware);
        for area in &plan.sliders {
            self.slider(area);
        }
        for area in &plan.trims {
            self.trim(area);
        }
        let [timer, value, name, gauge] = plan.places[..] else {
            return;
        };
        self.timer(&timer);

        let (x, y) = (value.x + self.px(5), value.y + self.px(16));
        self.label(x, y, "Rud", 16, self.paints.field);
        self.label(x, y + self.px(26), "0", 31, self.paints.field);

        let (x, y) = (name.x + self.px(6), name.y + self.px(15));
        self.label(x, y, "MODEL01", 16, self.paints.strong);

        let (x, width) = (gauge.x, gauge.width);
        let area = (x, gauge.y, width, self.px(16));
        self.text(area, "50%", TextAlign::Middle, 13, self.paints.field);
        let (y, height) = (gauge.y + self.px(16), self.px(16));
        self.fill(x, y, width, height, self.paints.field);
        self.fill(x, y, width / 2, height, self.paints.warning);
    }

    /// The battery, the signal and the clock at the right of the top bar.
    fn status(&mut self) {
        let x = self.width - self.px(144);
        let (y, line) = (self.px(28), self.px(1));
        let area = (x, y, self.px(22), self.px(12));
        let inside = self.px(13);
        self.fill(x, y, inside, self.px(12), BATTERY);
        self.rounded(area, None, 0, Some((line, self.paints.field)));
        for bar in 0..5 {
            let height = [5, 10, 15, 21, 31][usize::from(bar)];
            let x = self.width - self.px(104 - 6 * bar);
            let y = self.px(38 - height);
            self.fill(x, y, self.px(4), self.px(height), self.paints.off);
        }
        for (y, text) in [(6, "1 Jan"), (21, "12:00")] {
            let x = self.width - self.px(52);
            let area = (x, self.px(y), self.px(52), self.px(16));
            self.text(area, text, TextAlign::Middle, 13, self.paints.field);
        }
    }

    /// A bar with a handle in the middle.
    fn trim(&mut self, area: &Area) {
        let is_upright = area.height > area.width;
        let line = self.px(7);
        let (inset, end) = (self.px(5), self.px(8));
        let length = area.width.max(area.height) - 2 * end;
        let line = match is_upright {
            true => (area.x + inset, area.y + end, line, length),
            false => (area.x + end, area.y + inset, length, line),
        };
        let corner = self.px(3);
        self.rounded(line, Some(self.paints.strong), corner, None);
        let (x, y, side) = self.handle(area);
        // Two lines across the bar.
        let (long, inset) = (self.px(9), self.px(3));
        for place in [self.px(4), side - self.px(4) - 1] {
            match is_upright {
                true => self.fill(x + inset, y + place, long, 1, self.paints.field),
                false => self.fill(x + place, y + inset, 1, long, self.paints.field),
            }
        }
    }

    /// A scale with a handle in the middle.
    fn slider(&mut self, area: &Area) {
        let is_upright = area.height > area.width;
        let end = self.px(8);
        let (long, inset) = (self.px(13), self.px(2));
        let length = area.width.max(area.height) - 2 * end;
        for tick in 0..=20 {
            let at = end + length * tick / 20;
            match is_upright {
                true => self.fill(area.x + inset, area.y + at, long, 1, self.paints.strong),
                false => self.fill(area.x + at, area.y + inset, 1, long, self.paints.strong),
            }
        }
        self.handle(area);
    }

    /// Where it is, and how large.
    fn handle(&mut self, area: &Area) -> (u16, u16, u16) {
        let side = area.width.min(area.height) - 2;
        let x = area.x + (area.width - side) / 2;
        let y = area.y + (area.height - side) / 2;
        let corner = self.px(3);
        self.rounded((x, y, side, side), Some(self.paints.focus), corner, None);
        (x, y, side)
    }

    fn timer(&mut self, area: &Area) {
        // The radio lets a little of the background through.
        let pale = mixed(self.paints.field, self.paints.page, 82);
        let (x, y) = (area.x, area.y);
        let (left, width) = (self.px(35), self.px(139));
        let corner = self.px(4);
        let place = (x + left, y + self.px(14), width, self.px(56));
        self.rounded(place, Some(pale), corner, None);
        let side = self.px(62);
        let at = self.px(4);
        let ring = Some((self.px(6), self.paints.strong));
        self.rounded((x + at, y + at, side, side), Some(pale), side / 2, ring);
        let (right, size) = (self.px(170), self.px(16));
        let area = (x, y + self.px(19), right, size);
        self.text(area, "TMR1", TextAlign::Right, 13, self.paints.strong);
        let area = (x, y + self.px(34), right, 2 * size);
        self.text(area, "05:00", TextAlign::Right, 31, self.paints.strong);
    }

    fn menu(&mut self) {
        let (menu, text) = (self.paints.menu, self.paints.menu_text);
        self.fill(0, 0, self.width, self.height, menu);
        self.fill(0, 0, self.width, self.px(3), text);
        let (tab, edge) = (self.px(120), self.px(4));
        let (x, y) = ((self.width - tab) / 2, self.px(25));
        self.shapes.push(MockShape::Polygon {
            points: vec![(x, 0), (x + tab, 0), (x + tab - edge, y), (x + edge, y)],
            colour: text,
        });
        self.close(self.width - self.px(28), self.px(2), text);

        const PARTS: [[&str; 2]; 5] = [
            ["Manage", "Models"],
            ["Model", "Setup"],
            ["Radio", "Setup"],
            ["UI", "Setup"],
            ["Tools", ""],
        ];
        const PAGES: [[&str; 2]; 10] = [
            ["Model", "Settings"],
            ["Flight", "Modes"],
            ["Inputs", ""],
            ["Mixes", ""],
            ["Outputs", ""],
            ["Curves", ""],
            ["Global", "Variables"],
            ["Logical", "Switches"],
            ["Special", "Functions"],
            ["Telemetry", ""],
        ];
        let (start, height, step) = self.sizes.menu;
        let columns = if self.is_upright() { 4 } else { 6 };
        let all = self.width;
        let column = |place: u16| place * all / columns;
        // Another part of the menu is open.
        let faded = mixed(text, 0, 154);
        let top = self.px(36);
        for (place, title) in (0..).zip(PARTS) {
            let (x, y) = match self.is_upright() {
                true => (0, start + place * step),
                false => (column(place), top),
            };
            let colour = if title[0] == "Model" { text } else { faded };
            self.menu_entry(x, y, title, colour, self.paints.menu);
        }
        for (place, title) in (0..).zip(PAGES) {
            let (x, y) = match self.is_upright() {
                true => (column(1 + place % 3), start + place / 3 * step),
                false => (column(place % 6), start + place / 6 * step),
            };
            if place > 0 {
                self.menu_entry(x, y, title, text, menu);
                continue;
            }
            // The one that is in focus.
            let (inset, corner) = (self.px(3), self.px(5));
            let width = self.width / columns - 2 * inset;
            self.rounded((x + inset, y, width, height), Some(text), corner, None);
            self.menu_entry(x, y, title, menu, text);
        }
    }

    /// Something like a picture, and one or two lines of text.
    fn menu_entry(&mut self, x: u16, y: u16, title: [&'static str; 2], colour: u32, behind: u32) {
        let columns = if self.is_upright() { 4 } else { 6 };
        let width = self.width / columns;
        let side = self.px(26);
        let (left, top) = (x + (width - side) / 2, y + self.px(6));
        let corner = self.px(5);
        self.rounded((left, top, side, side), Some(colour), corner, None);
        let (inset, inside) = (self.px(8), side - 2 * self.px(8));
        let corner = self.px(2);
        let hole = (left + inset, top + inset, inside, inside);
        self.rounded(hole, Some(behind), corner, None);
        for (text, at) in title.into_iter().zip([34, 51]) {
            if !text.is_empty() {
                let area = (x, y + self.px(at), width, self.px(16));
                self.text(area, text, TextAlign::Middle, 13, colour);
            }
        }
    }

    fn mixes(&mut self) {
        let top = self.page(["Model Setup", "Mixes"]) + self.px(4);
        let left = self.px(4);
        let width = self.width - 2 * left;
        let (height, step) = self.sizes.line;
        let field = self.paints.field;
        let lines = [
            ("CH1", "Rud"),
            ("CH2", "Ele"),
            ("CH3", "Thr"),
            ("CH4", "Ail"),
        ];
        for (line, (channel, source)) in (0..).zip(lines) {
            let y = top + line * step;
            self.field((left, y, width, height), field);
            self.label(
                left + self.px(7),
                y + self.px(13),
                channel,
                16,
                self.paints.strong,
            );
            let (x, inset) = (self.px(81), self.px(4));
            let area = (
                x,
                y + inset,
                self.width - x - self.px(8),
                height - 2 * inset,
            );
            match line {
                0 => self.focus(area, self.paints.active),
                _ => self.field(area, self.paints.active),
            }
            let middle = y + height / 2;
            self.label(x + self.px(5), middle, "100%", 16, self.paints.text);
            self.label(x + self.px(71), middle, source, 16, self.paints.text);
        }
        let (height, _) = self.sizes.field;
        let y = top + 4 * step + 2;
        let middle = y + height / 2;
        self.label(
            left + self.px(6),
            middle,
            "Show mixer monitors",
            16,
            self.paints.text,
        );
        let (x, knob) = (self.px(166), self.px(24));
        let edge = Some((2, self.paints.edge));
        let area = (x, y, self.px(52), height);
        self.rounded(area, Some(self.paints.active), height / 2, edge);
        let area = (x + self.px(24), middle - knob / 2, knob, knob);
        self.rounded(area, Some(self.paints.strong), knob / 2, None);
        let area = (left, y + height + self.px(5), width, height);
        self.field(area, field);
        self.text(area, "+", TextAlign::Middle, 20, self.paints.strong);
    }

    fn settings(&mut self) {
        let top = self.page(["Radio Setup", "Radio Settings"]) + self.px(4);
        let (height, step) = self.sizes.field;
        let (start, width, next) = self.sizes.fields;
        let rows = [("Date", ["2026", "1", "15"]), ("Time", ["12", "00", "30"])];
        for (row, (title, fields)) in (0..).zip(rows) {
            let y = top + row * step;
            self.label(self.px(4), y + height / 2, title, 16, self.paints.text);
            for (place, text) in (0..).zip(fields) {
                let area = (start + place * next, y, width, height);
                let is_changing = (row, place) == (0, 2);
                let colour = if is_changing {
                    self.focus(area, self.paints.edit);
                    self.paints.field
                } else {
                    self.field(area, self.paints.field);
                    self.paints.strong
                };
                let inside = (area.0, y, width - self.px(8), height);
                self.text(inside, text, TextAlign::Right, 16, colour);
            }
        }
        const BUTTONS: [&str; 10] = [
            "Sound",
            "Variometer",
            "Haptic",
            "Alarms",
            "Backlight",
            "Status LED",
            "GPS",
            "Features",
            "Models",
            "Shortcuts",
        ];
        let columns = if self.is_upright() { 2 } else { 3 };
        let (left, gap) = (self.px(8), self.px(4));
        let next = (self.width - 2 * left + gap) / columns;
        let (height, step) = self.sizes.button;
        for (place, text) in (0..).zip(BUTTONS) {
            let x = left + place % columns * next;
            let y = top + 2 * self.sizes.field.1 + place / columns * step;
            if y < self.height {
                let area = (x, y, next - gap, height);
                self.field(area, self.paints.field);
                self.text(area, text, TextAlign::Middle, 16, self.paints.strong);
            }
        }
    }

    fn warning(&mut self) {
        let is_narrow = self.width < 480;
        let warning = self.paints.warning;
        self.fill(0, 0, self.width, self.height, warning);
        let top = self.px(if is_narrow { 70 } else { 50 });
        let bottom = self.height - self.px(70);
        self.fill(0, top, self.width, bottom - top, self.paints.field);

        let (x, y) = if is_narrow { (19, 20) } else { (24, 30) };
        let (x, y) = (self.px(x), top + self.px(y));
        let (width, height) = (self.px(87), self.px(85));
        self.shapes.push(MockShape::Polygon {
            points: vec![(x + width / 2, y), (x + width, y + height), (x, y + height)],
            colour: warning,
        });
        let mark = self.px(14);
        let x = x + (width - mark) / 2;
        let corner = self.px(4);
        let area = (x, y + self.px(29), mark, self.px(27));
        self.rounded(area, Some(self.paints.field), corner, None);
        let area = (x, y + self.px(62), mark, mark);
        self.rounded(area, Some(self.paints.field), mark / 2, None);

        let (x, y) = if is_narrow { (140, 30) } else { (146, 25) };
        for (line, text) in (0..).zip(["THROTTLE", "WARNING"]) {
            self.label(self.px(x), top + self.px(y + 40 * line), text, 31, warning);
        }
        let (x, y) = if is_narrow { (15, 150) } else { (146, 100) };
        let (x, y) = (self.px(x), top + self.px(y));
        self.label(x, y, "Throttle not idle", 16, self.paints.text);

        let (width, height) = (self.px(280), self.px(40));
        let area = (
            (self.width - width) / 2,
            bottom + self.px(22),
            width,
            height,
        );
        self.focus(area, self.paints.page);
        self.text(
            area,
            "Press any key to skip",
            TextAlign::Middle,
            16,
            self.paints.text,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A theme with a different number for each of its colours.
    fn numbered() -> ThemeColours {
        let theme = crate::Theme::read(
            b"summary:\n  name: Ours\ncolors:\n  PRIMARY1: 0x101010\n  PRIMARY2: 0x202020\n  \
              PRIMARY3: 0x303030\n  SECONDARY1: 0x404040\n  SECONDARY2: 0x505050\n  \
              SECONDARY3: 0x606060\n  FOCUS: 0x707070\n  EDIT: 0x808080\n  ACTIVE: 0x909090\n  \
              WARNING: 0xA0A0A0\n  DISABLED: 0xB0B0B0\n  QM_BG: 0xC0C0C0\n  QM_FG: 0xD0D0D0\n",
        );
        theme.unwrap().colours
    }

    fn colours(shape: &MockShape) -> Vec<u32> {
        match shape {
            MockShape::Background { colour, .. }
            | MockShape::Polygon { colour, .. }
            | MockShape::Text { colour, .. } => vec![*colour],
            MockShape::Box { fill, border, .. } => {
                let border = border.map(|(_, colour)| colour);
                fill.iter().copied().chain(border).collect()
            }
        }
    }

    /// The corner, and the opposite one.
    fn corners(shape: &MockShape) -> [(u16, u16); 2] {
        match shape {
            MockShape::Background { area, .. }
            | MockShape::Box { area, .. }
            | MockShape::Text { area, .. } => [
                (area.x, area.y),
                (area.x + area.width, area.y + area.height),
            ],
            MockShape::Polygon { points, .. } => {
                let x = || points.iter().map(|(x, _)| *x);
                let y = || points.iter().map(|(_, y)| *y);
                let least = (x().min().unwrap(), y().min().unwrap());
                [least, (x().max().unwrap(), y().max().unwrap())]
            }
        }
    }

    #[test]
    fn draws_every_screen_of_every_radio() {
        let theme = numbered();
        for radio in RadioType::ALL {
            for screen in MockScreen::ALL {
                let shapes = radio.mock_screen(screen, &theme);
                assert_eq!(shapes.is_empty(), !radio.has_colour_screen);
                for shape in &shapes {
                    let [(left, top), (right, bottom)] = corners(shape);
                    let is_good = left < right && top < bottom && right <= radio.screen.0;
                    // Lists can go on below the screen.
                    assert!(is_good && top < radio.screen.1, "{}: {shape:?}", radio.name);
                }
            }
        }
    }

    #[test]
    fn shows_the_colours_that_the_radio_shows() {
        let theme = numbered();
        let radio = RadioType::for_board("t15").unwrap();
        let used = |screen| {
            let shapes = radio.mock_screen(screen, &theme);
            let mut used: Vec<u32> = shapes.iter().flat_map(colours).collect();
            used.retain(|colour| colour % 0x101010 == 0);
            used.sort_unstable();
            used.dedup();
            used.into_iter()
                .map(|colour| colour / 0x101010)
                .collect::<Vec<_>>()
        };
        assert_eq!(used(MockScreen::Main), [2, 3, 4, 6, 7, 10]);
        assert_eq!(used(MockScreen::Menu), [12, 13]);
        assert_eq!(used(MockScreen::Mixes), [1, 2, 4, 5, 6, 7, 9]);
        assert_eq!(used(MockScreen::Settings), [1, 2, 4, 5, 6, 7, 8]);
        assert_eq!(used(MockScreen::Warning), [1, 2, 6, 7, 10]);
    }

    #[test]
    fn has_the_picture_only_on_the_main_screen() {
        let radio = RadioType::for_board("tx16smk3").unwrap();
        for screen in MockScreen::ALL {
            let shapes = radio.mock_screen(screen, &ThemeColours::default());
            let is_picture = |shape: &MockShape| matches!(shape, MockShape::Background { .. });
            assert_eq!(shapes.iter().any(is_picture), screen == MockScreen::Main);
            // Nothing is behind it.
            assert_eq!(is_picture(&shapes[0]), screen == MockScreen::Main);
        }
    }
}
