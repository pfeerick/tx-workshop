// SPDX-License-Identifier: GPL-3.0-or-later

//! Puts what a report says on pages.

use tx_workshop_model::CustomCurve;

use crate::choices::{Choices, Colour};
use crate::content::{Block, Cell, Drawing, Fact, Report, Row, Table, curve_line};
use crate::picture::Picture;
use crate::text::{ASCENT, Fonts, LINE, Shaped, Weight, is_number};

/// The page's empty edges, in points. A point is 1/72 of an inch.
const SIDE: f32 = 42.;
const TOP: f32 = 42.;
const BOTTOM: f32 = 54.;
/// From the bottom of the page to the line that the footer stands on.
const FOOTER: f32 = 30.;

const TEXT: f32 = 8.5;
const SMALL: f32 = 7.5;
/// Between two columns.
const GAP: f32 = 9.;
/// Above and below the text of a table's row.
const PADDING: f32 = 2.6;
/// Where the settings of a group start, right of the group's title.
const INDENT: f32 = 112.;
/// How much space a column gets at most if the table is too wide.
const LONGEST_WORD: f32 = 110.;
/// Rows of one thing stay together on a page up to this height.
const TOGETHER: f32 = 240.;
/// And a whole table up to this one.
const SMALL_TABLE: f32 = 130.;
/// How much smaller a table can be if its words don't fit otherwise.
const TABLE_SIZES: [f32; 3] = [1., 0.9, 0.8];
/// The most lines of a column's title.
const HEADER_LINES: usize = 6;
/// The most space for the model's picture, which has the shape of the radio's own
/// ones.
const PICTURE: (f32, f32) = (132., 78.);
/// Titles of settings up to this width stay on one line.
const SHORT_LABEL: f32 = 75.;

const BLACK: Colour = Colour(0x1F, 0x29, 0x33);
const GREY: Colour = Colour(0x61, 0x6E, 0x7C);
const GROUND: Colour = Colour(0xEE, 0xF1, 0xF5);
const RULE: Colour = Colour(0xD3, 0xD9, 0xE0);

/// Something to draw. Places are in points from the top left corner.
#[derive(Clone, Debug)]
pub enum Mark {
    Text {
        text: Shaped,
        x: f32,
        /// The line that the letters stand on.
        y: f32,
        size: f32,
        colour: Colour,
    },
    Box {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        colour: Colour,
    },
    Line {
        points: Vec<(f32, f32)>,
        width: f32,
        colour: Colour,
    },
    Dot {
        x: f32,
        y: f32,
        radius: f32,
        colour: Colour,
    },
    Picture {
        picture: Picture,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
}

impl Mark {
    fn moved(mut self, across: f32, down: f32) -> Mark {
        match &mut self {
            Mark::Text { x, y, .. }
            | Mark::Box { x, y, .. }
            | Mark::Dot { x, y, .. }
            | Mark::Picture { x, y, .. } => {
                *x += across;
                *y += down;
            }
            Mark::Line { points, .. } => {
                for (x, y) in points {
                    *x += across;
                    *y += down;
                }
            }
        }
        self
    }

    fn scaled(mut self, scale: f32) -> Mark {
        let (places, sizes): (Vec<&mut f32>, Vec<&mut f32>) = match &mut self {
            Mark::Text { x, y, size, .. } => (vec![x, y], vec![size]),
            Mark::Box {
                x,
                y,
                width,
                height,
                ..
            }
            | Mark::Picture {
                x,
                y,
                width,
                height,
                ..
            } => (vec![x, y], vec![width, height]),
            Mark::Line { points, width, .. } => {
                let places = points.iter_mut().flat_map(|(x, y)| [x, y]);
                (places.collect(), vec![width])
            }
            Mark::Dot { x, y, radius, .. } => (vec![x, y], vec![radius]),
        };
        for own in places.into_iter().chain(sizes) {
            *own *= scale;
        }
        self
    }
}

pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub pages: Vec<Vec<Mark>>,
    pub bookmarks: Vec<Bookmark>,
}

/// For the list of parts beside the pages in a PDF viewer.
#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub title: String,
    pub page: usize,
    pub y: f32,
}

/// A strip of the page that isn't divided, with its marks from its own top left
/// corner.
#[derive(Clone, Debug, Default)]
struct Strip {
    height: f32,
    /// Empty space above it, but not at the top of a page.
    space: f32,
    marks: Vec<Mark>,
    /// More that only shows if this is the first of its table on the page, and
    /// the height that it needs there.
    first: Vec<Mark>,
    first_height: f32,
    /// Stays on the same page as the next one.
    stays_with_next: bool,
    /// Which of the table headers goes above it on a new page.
    header: Option<usize>,
    bookmark: Option<String>,
}

pub fn lay_out(report: &Report, choices: &Choices, fonts: &mut Fonts) -> Layout {
    let (width, height) = choices.paper.size();
    // Everything is put on a page of another size, which is then made to fit.
    let scale = choices.text_size.scale();
    let (width, height) = (width / scale, height / scale);
    let mut maker = Maker {
        fonts,
        colour: choices.colour,
        width: width - 2. * SIDE,
        height: height - TOP - BOTTOM,
        strips: Vec::new(),
        headers: Vec::new(),
    };
    maker.title(report);
    for section in &report.sections {
        if !section.title.is_empty() {
            maker.section(&section.title);
        }
        let mut blocks = section.blocks.iter().peekable();
        while let Some(block) = blocks.next() {
            maker.block(block);
            // Notes and settings without a title are about what is below them.
            let is_about_next = match block {
                Block::Note(_) => blocks.peek().is_some(),
                Block::Facts { title, .. } => {
                    title.is_empty() && matches!(blocks.peek(), Some(Block::Table(_)))
                }
                _ => false,
            };
            if is_about_next && let Some(strip) = maker.strips.last_mut() {
                strip.stays_with_next = true;
            }
        }
    }
    let Maker {
        strips, headers, ..
    } = maker;
    let mut layout = Layout {
        width,
        height,
        pages: Vec::new(),
        bookmarks: Vec::new(),
    };
    layout.fill(strips, &headers);
    layout.footers(report, fonts);
    let layout = layout.scaled(scale);
    let (width, height) = choices.paper.size();
    // Without what scaling twice adds.
    Layout {
        width,
        height,
        ..layout
    }
}

impl Layout {
    fn scaled(self, scale: f32) -> Layout {
        let pages = self.pages.into_iter().map(|marks| {
            let marks = marks.into_iter();
            marks.map(|mark| mark.scaled(scale)).collect()
        });
        let bookmarks = self.bookmarks.into_iter().map(|bookmark| Bookmark {
            y: bookmark.y * scale,
            ..bookmark
        });
        Layout {
            width: self.width * scale,
            height: self.height * scale,
            pages: pages.collect(),
            bookmarks: bookmarks.collect(),
        }
    }

    /// Puts strips below each other, and goes on on a new page when one is full.
    fn fill(&mut self, strips: Vec<Strip>, headers: &[Strip]) {
        let bottom = self.height - BOTTOM;
        let mut page = Vec::new();
        let mut y = TOP;
        let mut is_first = true;
        let needed = needed(&strips);
        for (strip, needed) in strips.into_iter().zip(needed) {
            // What stays together but is higher than a page can start anywhere.
            let needed = match needed > bottom - TOP {
                true => strip.space + strip.height,
                false => needed,
            };
            if !is_first && y + needed > bottom {
                self.pages.push(std::mem::take(&mut page));
                y = TOP;
                is_first = true;
                if let Some(header) = strip.header.map(|place| &headers[place]) {
                    let marks = header.marks.iter().cloned();
                    page.extend(marks.map(|mark| mark.moved(SIDE, TOP)));
                    y += header.height;
                }
            }
            let mut marks = strip.marks;
            let mut height = strip.height;
            if is_first {
                marks.extend(strip.first);
                height = height.max(strip.first_height);
            } else {
                y += strip.space;
            }
            is_first = false;
            if let Some(title) = strip.bookmark {
                self.bookmarks.push(Bookmark {
                    title,
                    page: self.pages.len(),
                    y,
                });
            }
            page.extend(marks.into_iter().map(|mark| mark.moved(SIDE, y)));
            y += height;
        }
        self.pages.push(page);
    }

    fn footers(&mut self, report: &Report, fonts: &mut Fonts) {
        let count = self.pages.len();
        let y = self.height - FOOTER;
        // More than this is never on one line.
        let left: String = report.full_title(" · ").chars().take(300).collect();
        for (place, page) in self.pages.iter_mut().enumerate() {
            page.push(Mark::Box {
                x: SIDE,
                y: y - 14.,
                width: self.width - 2. * SIDE,
                height: 0.5,
                colour: RULE,
            });
            let right = fonts.shape(&format!("Page {} of {count}", place + 1), Weight::Regular);
            let right_edge = self.width - SIDE;
            let room = self.width - 2. * SIDE - right.width * SMALL - GAP;
            // Long names are cut off.
            let line = fonts.wrap(&left, Weight::Regular, room / SMALL).remove(0);
            let left = fonts.shape(&line, Weight::Regular);
            for (x, text) in [(SIDE, left), (right_edge - right.width * SMALL, right)] {
                page.push(Mark::Text {
                    text,
                    x,
                    y,
                    size: SMALL,
                    colour: GREY,
                });
            }
        }
    }
}

/// How much space each strip needs together with those it stays with.
fn needed(strips: &[Strip]) -> Vec<f32> {
    let mut needed: Vec<f32> = strips
        .iter()
        .map(|strip| strip.space + strip.height)
        .collect();
    for place in (1..strips.len()).rev() {
        if strips[place - 1].stays_with_next {
            needed[place - 1] += needed[place];
        }
    }
    needed
}

#[derive(Clone, Copy)]
struct Style {
    size: f32,
    weight: Weight,
    colour: Colour,
}

impl Style {
    fn scaled(self, scale: f32) -> Style {
        let size = self.size * scale;
        Style { size, ..self }
    }
}

const PLAIN: Style = Style {
    size: TEXT,
    weight: Weight::Regular,
    colour: BLACK,
};
const QUIET: Style = Style {
    colour: GREY,
    ..PLAIN
};
const STRONG: Style = Style {
    weight: Weight::Bold,
    ..PLAIN
};
const HEADER: Style = Style {
    size: SMALL,
    weight: Weight::Bold,
    colour: GREY,
};

struct Maker<'a> {
    fonts: &'a mut Fonts,
    /// Of titles and curves.
    colour: Colour,
    /// Of the page without its edges.
    width: f32,
    height: f32,
    strips: Vec<Strip>,
    headers: Vec<Strip>,
}

impl Maker<'_> {
    /// Draws lines of text below each other, and gives their height.
    fn lines(
        &mut self,
        lines: &[String],
        style: Style,
        (x, y): (f32, f32),
        marks: &mut Vec<Mark>,
    ) -> f32 {
        let height = style.size * LINE;
        let mut top = y;
        for line in lines {
            if !line.is_empty() {
                marks.push(Mark::Text {
                    text: self.fonts.shape(line, style.weight),
                    x,
                    y: top + style.size * ASCENT,
                    size: style.size,
                    colour: style.colour,
                });
            }
            top += height;
        }
        top - y
    }

    fn wrap(&mut self, text: &str, style: Style, width: f32) -> Vec<String> {
        // Not to break a line because of how sums are rounded.
        self.fonts
            .wrap(text, style.weight, (width + 0.05) / style.size)
    }

    fn width_of(&mut self, text: &str, style: Style) -> f32 {
        self.fonts.width(text, style.weight) * style.size
    }

    /// Text over the whole width as a strip.
    fn text(&mut self, text: &str, style: Style, space: f32) -> Strip {
        let lines = self.wrap(text, style, self.width);
        let mut marks = Vec::new();
        let height = self.lines(&lines, style, (0., 0.), &mut marks);
        Strip {
            height,
            space,
            marks,
            ..Strip::default()
        }
    }

    fn title(&mut self, report: &Report) {
        let title = Style {
            size: 20.,
            weight: Weight::Bold,
            colour: BLACK,
        };
        let subtitle = Style {
            size: 10.5,
            weight: Weight::Regular,
            colour: GREY,
        };
        let picture = report.picture.as_ref().map(|picture| {
            let (width, height) = picture.size_within(PICTURE.0, PICTURE.1);
            let picture = picture.clone();
            let (x, y) = (self.width - width, 0.);
            Mark::Picture {
                picture,
                x,
                y,
                width,
                height,
            }
        });
        // The rest is beside it.
        let whole = self.width;
        if let Some(Mark::Picture { width, .. }) = picture {
            self.width -= width + 2. * GAP;
        }
        if !report.title.is_empty() {
            let strip = self.text(&report.title, title, 0.);
            self.tall(strip);
        }
        if !report.subtitle.is_empty() {
            let strip = self.text(&report.subtitle, subtitle, 0.);
            self.strips.push(strip);
        }
        self.facts("", &report.facts, 8.);
        self.width = whole;
        if let Some(Mark::Picture { height, .. }) = picture {
            let high = |strip: &Strip| strip.space + strip.height;
            let missing = height - self.strips.iter().map(high).sum::<f32>();
            self.strips.push(Strip {
                height: missing.max(0.),
                ..Strip::default()
            });
        }
        if let Some(first) = self.strips.first_mut() {
            first.marks.extend(picture);
        }
    }

    fn section(&mut self, title: &str) {
        let style = Style {
            size: 13.,
            weight: Weight::Bold,
            colour: self.colour,
        };
        let mut strip = self.text(title, style, 20.);
        strip.marks.push(Mark::Box {
            x: 0.,
            y: strip.height + 2.,
            width: self.width,
            height: 0.8,
            colour: self.colour,
        });
        strip.height += 6.;
        strip.stays_with_next = true;
        strip.bookmark = Some(title.into());
        self.strips.push(strip);
    }

    fn block(&mut self, block: &Block) {
        match block {
            Block::Facts { title, facts } => self.facts(title, facts, 3.),
            Block::Table(table) => self.table(table),
            Block::Curves(curves) => self.curves(curves),
            Block::Note(text) => {
                let strip = self.text(text, QUIET, 9.);
                self.tall(strip);
            }
        }
    }

    /// Settings beside each other where there is room for it.
    fn facts(&mut self, title: &str, facts: &[Fact], space: f32) {
        let left = if title.is_empty() { 0. } else { INDENT };
        let width = self.width - left;
        let titles = self.wrap(title, STRONG, INDENT - GAP);

        let widths: Vec<_> = facts
            .iter()
            .map(|fact| {
                let label = self.width_of(&fact.label, QUIET);
                (label, self.width_of(&fact.value, PLAIN))
            })
            .collect();
        // Those with long values get a row of their own.
        let half = (width - 2. * GAP) / 2.;
        let is_long = |(label, value): (f32, f32)| label + GAP + value > half;
        let short = || widths.iter().filter(|widths| !is_long(**widths));
        let longest = |part: fn(&(f32, f32)) -> f32| short().map(part).fold(0., f32::max);
        let (label, value) = (longest(|widths| widths.0), longest(|widths| widths.1));
        // The other titles can take more lines, but not inside a word.
        let labels = widths.iter().map(|widths| widths.0);
        let label = match short().count() {
            0 => labels.fold(0., f32::max),
            _ => {
                let one_line = labels.filter(|label| *label <= SHORT_LABEL);
                let words = facts.iter().map(|fact| {
                    let word = self.fonts.longest_word(&fact.label, QUIET.weight);
                    word * QUIET.size
                });
                one_line.chain(words).fold(label, f32::max)
            }
        };
        let label = label.min(width * 0.4);
        let each = label + GAP + value + 2. * GAP;
        let columns = ((width + 2. * GAP) / each).floor().clamp(1., 4.) as usize;
        // Not more than it takes for the same number of rows.
        let count = short().count().max(1);
        let rows = count.div_ceil(columns);
        let columns = count.div_ceil(rows);
        let each = (width + 2. * GAP) / columns as f32;

        let mut rows: Vec<Vec<&Fact>> = Vec::new();
        let mut is_open = false;
        for (fact, widths) in facts.iter().zip(&widths) {
            let is_long = is_long(*widths) || label < widths.0 - 0.01;
            match rows.last_mut() {
                Some(row) if is_open && !is_long && row.len() < columns => row.push(fact),
                _ => rows.push(vec![fact]),
            }
            is_open = !is_long;
        }

        let count = rows.len().max(1);
        for place in 0..count {
            let mut marks = Vec::new();
            // The title shows again at the top of a page.
            let mut titled = Vec::new();
            let title = self.lines(&titles, STRONG, (0., PADDING), &mut titled);
            // Lower rows can stand beside the lower lines of the title.
            let below = (count - 1 - place) as f32 * (TEXT * LINE + 2. * PADDING);
            let title = (title - below).max(TEXT * LINE);
            let mut height = 0_f32;
            let mut first_on_page = Vec::new();
            match place {
                0 => {
                    marks.append(&mut titled);
                    height = title;
                }
                _ => first_on_page = titled,
            }
            for (column, fact) in rows.get(place).into_iter().flatten().enumerate() {
                let x = left + each * column as f32;
                let labels = self.wrap(&fact.label, QUIET, label);
                let high = self.lines(&labels, QUIET, (x, PADDING), &mut marks);
                height = height.max(high);
                let room = match rows[place].len() {
                    1 => left + width - x - label - GAP,
                    _ => each - 3. * GAP - label,
                };
                let values = self.wrap(&fact.value, PLAIN, room);
                let high = self.lines(&values, PLAIN, (x + label + GAP, PADDING), &mut marks);
                height = height.max(high);
            }
            let first = if place == 0 { space } else { 0. };
            self.tall(Strip {
                height: height + 2. * PADDING,
                space: first,
                marks,
                first: first_on_page,
                first_height: title + 2. * PADDING,
                // The last line of a long group doesn't stand alone, and neither
                // does a part of the title.
                stays_with_next: place + 1 < count
                    && (count < 8 || place < titles.len() || place + 2 == count),
                ..Strip::default()
            });
        }
    }

    /// Adds a strip, in pieces if it is higher than a page.
    fn tall(&mut self, strip: Strip) {
        // Room for a table's header and the titles above it.
        let limit = self.height - 100.;
        if strip.height <= limit {
            self.strips.push(strip);
            return;
        }
        let Strip {
            height,
            space,
            marks,
            first,
            first_height,
            stays_with_next,
            header,
            bookmark,
        } = strip;
        let line = TEXT * LINE;
        let step = (limit / line).floor() * line;
        let pieces = (height / step).ceil() as usize;
        let mut parts = vec![Strip::default(); pieces];
        for (place, part) in parts.iter_mut().enumerate() {
            let is_last = place + 1 == pieces;
            part.header = header;
            part.height = if is_last {
                height - step * place as f32
            } else {
                step
            };
            part.stays_with_next = is_last && stays_with_next;
        }
        for mark in marks {
            let top = match &mark {
                Mark::Text { y, size, .. } => y - size * ASCENT,
                Mark::Box { y, .. } | Mark::Dot { y, .. } | Mark::Picture { y, .. } => *y,
                Mark::Line { points, .. } => points.first().map_or(0., |point| point.1),
            };
            let place = ((top / step).max(0.) as usize).min(pieces - 1);
            let part = &mut parts[place];
            let mark = mark.moved(0., -step * place as f32);
            // The last line of a piece can end a little below it.
            if let Mark::Text { y, size, .. } = &mark {
                part.height = part.height.max(y + size * (LINE - ASCENT));
            }
            part.marks.push(mark);
        }
        parts[0].space = space;
        parts[0].first = first;
        parts[0].first_height = first_height;
        parts[0].bookmark = bookmark;
        self.strips.append(&mut parts);
    }

    fn cell_width(&mut self, cell: &Cell, style: Style) -> f32 {
        let mut width = self.width_of(&cell.text, style);
        if !cell.name.is_empty() {
            let name = Style {
                weight: Weight::Regular,
                ..style
            };
            width += self.width_of(&format!(" {}", cell.name), name);
        }
        width
    }

    /// The widths of a table's columns, with the space between them, and how much
    /// smaller than usual everything in the table has to be.
    fn columns(&mut self, table: &Table) -> (Vec<f32>, f32) {
        let count = table.columns.len();
        // For text of the usual size: whole texts, the longest words, and the
        // longest numbers. Those are never divided if there is a way around it.
        let mut wide = vec![0_f32; count];
        let mut narrow = vec![0_f32; count];
        let mut numbers = vec![0_f32; count];
        for (place, title) in table.columns.iter().enumerate() {
            wide[place] = self.width_of(title, HEADER);
            narrow[place] = self.fonts.longest_word(title, HEADER.weight) * HEADER.size;
        }
        for row in &table.rows {
            for (place, cell) in row.cells.iter().take(count).enumerate() {
                let style = if place == 0 { STRONG } else { PLAIN };
                wide[place] = wide[place].max(self.cell_width(cell, style));
                let word = self.fonts.longest_word(&cell.text, style.weight);
                let name = self.fonts.longest_word(&cell.name, Weight::Regular);
                narrow[place] = narrow[place].max((word.max(name) * TEXT).min(LONGEST_WORD));
                for word in cell.text.split_whitespace().filter(|word| is_number(word)) {
                    numbers[place] = numbers[place].max(self.width_of(word, style));
                }
            }
        }
        for width in wide.iter_mut().chain(&mut narrow).chain(&mut numbers) {
            *width += GAP;
        }
        let total: f32 = wide.iter().sum();
        if total <= self.width {
            // Some of what is left between the columns, and the rest at the end.
            let more = ((self.width - total) / count as f32).min(14.);
            wide.iter_mut().for_each(|width| *width += more);
            return (wide, 1.);
        }
        let total: f32 = narrow.iter().sum();
        let fitting = TABLE_SIZES
            .into_iter()
            .find(|scale| total * scale <= self.width);
        let smallest = TABLE_SIZES[TABLE_SIZES.len() - 1];
        let scale = fitting.unwrap_or(smallest);
        let room = self.width / scale;
        let widths = match fitting {
            Some(_) => limited(&wide, &narrow, room),
            None => limited(&narrow, &numbers, room),
        };
        // With very many columns, not even the numbers fit.
        let total: f32 = widths.iter().sum();
        let less = scale * (room / total).min(1.);
        (widths.iter().map(|width| width * less).collect(), scale)
    }

    /// The text of a cell, with the name in another weight after the first word.
    fn cell(
        &mut self,
        cell: &Cell,
        style: Style,
        (x, y): (f32, f32),
        width: f32,
        marks: &mut Vec<Mark>,
    ) -> f32 {
        let lines = self.wrap(&cell.text, style, width);
        let height = self.lines(&lines, style, (x, y), marks);
        if cell.name.is_empty() {
            return height;
        }
        let plain = Style {
            size: style.size,
            ..PLAIN
        };
        let name = format!(" {}", cell.name);
        let end = match lines.as_slice() {
            [line] => self.width_of(line, style),
            _ => width,
        };
        if end + self.width_of(&name, plain) <= width + 0.05 {
            let space = self.width_of(" ", plain);
            let name = [cell.name.clone()];
            self.lines(&name, plain, (x + end + space, y), marks);
            return height;
        }
        let names = self.wrap(&cell.name, plain, width);
        height + self.lines(&names, plain, (x, y + height), marks)
    }

    fn table(&mut self, table: &Table) {
        let (widths, scale) = self.columns(table);
        let starts: Vec<_> = widths
            .iter()
            .scan(0., |x, width| {
                let start = *x;
                *x += width;
                Some(start)
            })
            .collect();
        let mut space = 7.;
        if !table.title.is_empty() {
            let mut strip = self.text(&table.title, STRONG, 9.);
            strip.height += 2.;
            strip.stays_with_next = true;
            self.strips.push(strip);
            space = 0.;
        }

        let mut marks = Vec::new();
        let mut height = 0_f32;
        for (title, (x, width)) in table.columns.iter().zip(starts.iter().zip(&widths)) {
            let style = HEADER.scaled(scale);
            let gap = GAP * scale;
            let mut lines = self.wrap(title, style, width - gap);
            // It is on every page. Only names of flight modes can be too long, and
            // those are in their own table too.
            if lines.len() > HEADER_LINES {
                lines.truncate(HEADER_LINES);
                lines[HEADER_LINES - 1] = "…".into();
            }
            let high = self.lines(&lines, style, (x + gap / 2., PADDING + 0.5), &mut marks);
            height = height.max(high);
        }
        let height = height + 2. * PADDING + 1.;
        marks.insert(
            0,
            Mark::Box {
                x: 0.,
                y: 0.,
                width: self.width,
                height,
                colour: GROUND,
            },
        );
        let header = Strip {
            height,
            space,
            marks,
            stays_with_next: true,
            ..Strip::default()
        };
        let place = self.headers.len();
        self.headers.push(header.clone());
        self.strips.push(header);

        let start = self.strips.len();
        for row in &table.rows {
            self.row(row, (&starts, &widths, scale), place);
        }
        self.keep_together(start, &table.rows);
    }

    /// Needs where the columns start, how wide they are and how much smaller than
    /// usual the text is.
    fn row(&mut self, row: &Row, (starts, widths, scale): (&[f32], &[f32], f32), header: usize) {
        let mut marks = Vec::new();
        let mut first = Vec::new();
        let mut first_height = 0.;
        let mut height = TEXT * LINE * scale;
        let columns = starts.iter().zip(widths);
        for (place, (cell, (x, width))) in row.cells.iter().zip(columns).enumerate() {
            let style = match (place, cell.is_quiet) {
                (0, _) => STRONG,
                (_, true) => QUIET,
                _ => PLAIN,
            };
            let hidden = place == 0 && row.continues;
            let marks = if hidden { &mut first } else { &mut marks };
            let gap = GAP * scale;
            let start = (x + gap / 2., PADDING);
            let high = self.cell(cell, style.scaled(scale), start, width - gap, marks);
            match hidden {
                true => first_height = high + 2. * PADDING,
                false => height = height.max(high),
            }
        }
        if !row.continues {
            marks.push(Mark::Box {
                x: 0.,
                y: 0.,
                width: self.width,
                height: 0.4,
                colour: RULE,
            });
        }
        self.tall(Strip {
            height: height + 2. * PADDING,
            marks,
            first,
            first_height,
            header: Some(header),
            ..Strip::default()
        });
    }

    /// Keeps the rows of one thing on the same page if they aren't many.
    fn keep_together(&mut self, start: usize, rows: &[Row]) {
        // A row that is higher than a page is in pieces.
        if self.strips.len() - start != rows.len() {
            return;
        }
        let mut group = 0;
        while group < rows.len() {
            let more = rows[group + 1..].iter().take_while(|row| row.continues);
            let end = group + 1 + more.count();
            let strips = &mut self.strips[start + group..start + end];
            let height: f32 = strips.iter().map(|strip| strip.height).sum();
            if height <= TOGETHER {
                let count = strips.len();
                for strip in &mut strips[..count - 1] {
                    strip.stays_with_next = true;
                }
            }
            group = end;
        }
        // No single row at the end or the start of a page either.
        let strips = &mut self.strips[start..];
        let count = strips.len();
        let height: f32 = strips.iter().map(|strip| strip.height).sum();
        for (place, strip) in strips.iter_mut().enumerate() {
            let is_near_end = place == 0 || place + 2 == count;
            strip.stays_with_next |= place + 1 < count && (is_near_end || height <= SMALL_TABLE);
        }
    }

    fn curves(&mut self, curves: &[Drawing]) {
        const ACROSS: usize = 4;
        const BETWEEN: f32 = 16.;
        let width = (self.width - BETWEEN * (ACROSS as f32 - 1.)) / ACROSS as f32;
        for (place, row) in curves.chunks(ACROSS).enumerate() {
            let mut marks = Vec::new();
            let mut height = 0_f32;
            // The drawings stand beside each other, whatever the titles' lengths.
            let mut titles = Vec::new();
            let mut below = 0_f32;
            for (column, drawing) in row.iter().enumerate() {
                let x = (width + BETWEEN) * column as f32;
                let high = self.cell(&drawing.title, STRONG, (x, 0.), width, &mut titles);
                below = below.max(high);
            }
            below += 3.;
            marks.append(&mut titles);
            for (column, drawing) in row.iter().enumerate() {
                let x = (width + BETWEEN) * column as f32;
                draw_curve(&drawing.curve, (x, below), width, self.colour, &mut marks);
                let mut y = below + width + 4.;
                for note in &drawing.notes {
                    let style = Style {
                        size: SMALL,
                        ..QUIET
                    };
                    let lines = self.wrap(note, style, width);
                    y += self.lines(&lines, style, (x, y), &mut marks);
                }
                height = height.max(y);
            }
            self.tall(Strip {
                height,
                space: if place == 0 { 5. } else { 14. },
                marks,
                ..Strip::default()
            });
        }
    }
}

/// Widths of columns that fit in `room`, if that is possible. Only the widest
/// ones get less than in `wide`, and none less than in `narrow`.
fn limited(wide: &[f32], narrow: &[f32], room: f32) -> Vec<f32> {
    let with_limit = |limit: f32| -> Vec<f32> {
        let each = wide.iter().zip(narrow);
        each.map(|(wide, narrow)| wide.min(limit.max(*narrow)))
            .collect()
    };
    let (mut low, mut high) = (0_f32, room);
    for _ in 0..24 {
        let middle = (low + high) / 2.;
        match with_limit(middle).iter().sum::<f32>() <= room {
            true => low = middle,
            false => high = middle,
        }
    }
    with_limit(low)
}

/// A curve from -100% to 100% in both directions.
fn draw_curve(
    curve: &CustomCurve,
    (left, top): (f32, f32),
    size: f32,
    own: Colour,
    marks: &mut Vec<Mark>,
) {
    const INSIDE: f32 = 5.;
    let place = |(across, up): (f64, f64)| {
        let part = |percent: f64| (percent.clamp(-100., 100.) as f32 / 100. + 1.) / 2.;
        let size = size - 2. * INSIDE;
        let across = left + INSIDE + size * part(across);
        (across, top + INSIDE + size * (1. - part(up)))
    };
    let mut line = |points: Vec<(f32, f32)>, width, colour| {
        marks.push(Mark::Line {
            points,
            width,
            colour,
        });
    };
    for part in [-100., -50., 0., 50., 100.] {
        let width = if part == 0. { 0.8 } else { 0.4 };
        line(vec![place((-100., part)), place((100., part))], width, RULE);
        line(vec![place((part, -100.)), place((part, 100.))], width, RULE);
    }
    let (points, path) = curve_line(curve);
    line(path.into_iter().map(place).collect(), 1.4, own);
    marks.extend(points.into_iter().map(|point| {
        let (x, y) = place(point);
        Mark::Dot {
            x,
            y,
            radius: 1.9,
            colour: own,
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::choices::{Paper, TextSize};
    use crate::content::Section;

    fn words(marks: &[Mark]) -> Vec<String> {
        let texts = marks.iter().filter_map(|mark| match mark {
            Mark::Text { text, .. } => {
                Some(text.runs.iter().map(|run| run.text.as_str()).collect())
            }
            _ => None,
        });
        texts.collect()
    }

    /// Lays out one section, and checks that nothing is over an edge or on top of
    /// the footer.
    fn pages(blocks: Vec<Block>, paper: Paper) -> Vec<Vec<Mark>> {
        let choices = Choices {
            paper,
            ..Choices::default()
        };
        pages_with(blocks, &choices)
    }

    fn pages_with(blocks: Vec<Block>, choices: &Choices) -> Vec<Vec<Mark>> {
        let report = Report {
            title: "A model with a name that is much longer than a radio allows".repeat(3),
            subtitle: "Model settings".into(),
            facts: vec![Fact::new("Radio", "Jumper T15")],
            picture: Some(Picture::blank(192, 114)),
            sections: vec![Section {
                title: "Part".into(),
                blocks,
            }],
        };
        let layout = lay_out(&report, choices, &mut Fonts::new(false));
        let (width, height) = choices.paper.size();
        assert_eq!((layout.width, layout.height), (width, height));
        let [side, top_edge, bottom] =
            [SIDE, TOP, BOTTOM].map(|own| own * choices.text_size.scale());
        let (right, bottom) = (width - side + 0.1, height - bottom + 0.1);
        let count = layout.pages.len();
        let mut pages = Vec::new();
        for (place, page) in layout.pages.into_iter().enumerate() {
            // The line, the title and the number.
            let (own, footer) = page.split_at(page.len() - 3);
            assert!(words(footer)[1].ends_with(&format!("{} of {count}", place + 1)));
            for mark in own {
                let (left, end, top, low) = match mark {
                    Mark::Text {
                        text, x, y, size, ..
                    } => (
                        *x,
                        x + text.width * size,
                        y - size,
                        y + size * (LINE - ASCENT),
                    ),
                    Mark::Box {
                        x,
                        y,
                        width,
                        height,
                        ..
                    }
                    | Mark::Picture {
                        x,
                        y,
                        width,
                        height,
                        ..
                    } => (*x, x + width, *y, y + height),
                    Mark::Dot { x, y, radius, .. } => (*x, x + radius, *y, y + radius),
                    Mark::Line { points, .. } => {
                        let (x, y) = points[points.len() - 1];
                        (x, x, y, y)
                    }
                };
                assert!(
                    left >= side - 0.1 && end <= right,
                    "{left} to {end}: {mark:?}"
                );
                assert!(
                    top >= top_edge - 0.1 && low <= bottom,
                    "{top} to {low}: {mark:?}"
                );
            }
            pages.push(own.to_vec());
        }
        pages
    }

    fn rows(count: usize, continues: impl Fn(usize) -> bool) -> Vec<Row> {
        let row = |number| Row {
            cells: vec![format!("T{number}").into(), "A value".to_owned().into()],
            continues: continues(number),
        };
        (0..count).map(row).collect()
    }

    fn table(rows: Vec<Row>) -> Block {
        Block::Table(Table {
            title: "Title".into(),
            columns: vec!["First".into(), "Second".into()],
            rows,
        })
    }

    #[test]
    fn long_tables_repeat_their_header() {
        for paper in Paper::ALL {
            let pages = pages(vec![table(rows(100, |_| false))], paper);
            assert!(pages.len() > 2);
            let mut all = Vec::new();
            for page in &pages {
                let words = words(page);
                assert_eq!(words.iter().filter(|word| *word == "First").count(), 1);
                // Neither the first nor the last row is alone.
                let rows = words
                    .into_iter()
                    .filter(|word| word.starts_with('T') && word != "Title");
                let rows: Vec<_> = rows.collect();
                assert!(rows.len() > 1);
                all.extend(rows);
            }
            assert!(all.into_iter().eq((0..100).map(|row| format!("T{row}"))));
        }
    }

    #[test]
    fn rows_of_one_thing_stay_together() {
        // Three rows each.
        let pages = pages(vec![table(rows(120, |row| row % 3 != 0))], Paper::A4);
        assert!(pages.len() > 2);
        for page in &pages {
            let words = words(page);
            let titles = words
                .iter()
                .filter(|word| word.starts_with('T') && *word != "Title");
            let values = words.iter().filter(|word| *word == "A value").count();
            assert_eq!(titles.count() * 3, values);
        }
    }

    #[test]
    fn a_long_thing_says_again_what_it_is() {
        let pages = pages(vec![table(rows(100, |row| row != 0))], Paper::A4);
        for page in &pages {
            let words = words(page);
            let titles = words
                .iter()
                .filter(|word| word.starts_with('T') && *word != "Title");
            assert_eq!(titles.count(), 1);
        }
    }

    #[test]
    fn long_titles_go_on_on_the_next_page() {
        // Took minutes when each line measured all that was left.
        let title = "Ab".repeat(20_000);
        let report = Report {
            title: title.clone(),
            ..Report::default()
        };
        let layout = lay_out(&report, &Choices::default(), &mut Fonts::new(false));
        let lines = layout.pages.iter().flat_map(|page| {
            // Without the footer.
            words(&page[..page.len() - 3])
        });
        assert!(lines.collect::<String>() == title);
        assert!(layout.pages.len() > 10);
    }

    #[test]
    fn everything_fits_even_if_it_is_very_long() {
        let long = "Elevator to flaps, and a_word_that_is_longer_than_a_line. ".repeat(400);
        let short = Fact::new("Weight", "100%");
        let cell = |text: &str| Cell::from(text.to_owned());
        let named = Cell {
            name: long.clone(),
            ..cell("CH1")
        };
        // A flight mode's name, which goes above a column.
        let mode = "Thermal and landing ".repeat(150);
        let blocks = vec![
            Block::Note(long.clone()),
            Block::Facts {
                title: "A long title ".repeat(20),
                facts: vec![
                    short.clone(),
                    Fact::new("Long", &long),
                    short.clone(),
                    Fact::new(&long[..300], "A title that is too long"),
                    short,
                ],
            },
            Block::Table(Table {
                title: String::new(),
                columns: vec![String::new(); 30],
                rows: vec![Row {
                    cells: vec![cell("abcdefghijkl"); 30],
                    continues: false,
                }],
            }),
            Block::Table(Table {
                title: String::new(),
                columns: vec!["First".into(), "Second".into(), "Third".into()],
                rows: vec![Row {
                    cells: vec![named, cell(&long), cell("100%")],
                    continues: false,
                }],
            }),
            Block::Table(Table {
                title: String::new(),
                columns: vec!["Variable".into(), mode.clone(), mode.clone()],
                rows: vec![
                    Row {
                        cells: vec![cell("GV1"), cell(&long), cell("100%")],
                        continues: false,
                    };
                    2
                ],
            }),
        ];
        for text_size in TextSize::ALL {
            let choices = Choices {
                paper: Paper::Letter,
                text_size,
                ..Choices::default()
            };
            let pages = pages_with(blocks.clone(), &choices);
            // Nothing got lost.
            let words = pages.iter().flat_map(|page| words(page));
            let count = words
                .map(|text| text.matches("flaps").count())
                .sum::<usize>();
            assert_eq!(count, 400 * 6 + long[..300].matches("flaps").count());
        }
    }

    /// Whether two texts are on top of each other.
    fn check_overlaps(pages: &[Vec<Mark>]) {
        for page in pages {
            let texts = page.iter().filter_map(|mark| match mark {
                Mark::Text {
                    text, x, y, size, ..
                } => {
                    let words: String = text.runs.iter().map(|run| run.text.as_str()).collect();
                    Some((*x, x + text.width * size, y - size * 0.7, *y, words))
                }
                _ => None,
            });
            let texts: Vec<_> = texts.collect();
            for (place, own) in texts.iter().enumerate() {
                for other in &texts[place + 1..] {
                    let is_beside = own.1 <= other.0 + 0.1 || other.1 <= own.0 + 0.1;
                    let is_below = own.3 <= other.2 || other.3 <= own.2;
                    assert!(is_beside || is_below, "{own:?} and {other:?}");
                }
            }
        }
    }

    #[test]
    fn the_picture_is_beside_the_title() {
        let first = |report: &Report| {
            let choices = Choices::default();
            lay_out(report, &choices, &mut Fonts::new(false))
                .pages
                .remove(0)
        };
        let section = Section {
            title: "Part".into(),
            blocks: Vec::new(),
        };
        // Usual ones, tiny and huge ones, and strange shapes.
        for (width, height) in [
            (192, 114),
            (64, 32),
            (1, 1),
            (1000, 562),
            (1000, 1),
            (1, 1000),
        ] {
            for title in ["", "Glider", &"A long name ".repeat(12)] {
                let report = Report {
                    title: title.into(),
                    facts: vec![Fact::new("Radio", "Jumper T15"); 5],
                    picture: Some(Picture::blank(width, height)),
                    sections: vec![section.clone()],
                    ..Report::default()
                };
                let page = first(&report);
                check_overlaps(std::slice::from_ref(&page));
                let pictures = page.iter().filter_map(|mark| match mark {
                    Mark::Picture {
                        x,
                        y,
                        width,
                        height,
                        ..
                    } => Some((*x, *y, x + width, y + height)),
                    _ => None,
                });
                let [(left, top, right, low)] = pictures.collect::<Vec<_>>()[..] else {
                    panic!("{page:?}");
                };
                assert_eq!(top, TOP);
                assert!((right - (595.28 - SIDE)).abs() < 0.01, "{right}");
                assert!(right - left <= PICTURE.0 + 0.01 && low - top <= PICTURE.1 + 0.01);
                assert!(right > left && low > top);
                for mark in &page {
                    if let Mark::Text {
                        text, x, y, size, ..
                    } = mark
                    {
                        let is_beside = x + text.width * size < left;
                        assert!(is_beside || y - size > low, "{mark:?}");
                    }
                }
            }
        }
        // Without one, the rest has the whole width.
        let mut report = Report {
            title: "A long name ".repeat(12),
            ..Report::default()
        };
        let lines = first(&report).len();
        report.picture = Some(Picture::blank(192, 114));
        assert!(first(&report).len() > lines + 1);
    }

    #[test]
    fn numbers_stay_whole_in_wide_tables() {
        let names = [
            "Normal",
            "Thermal1",
            "Thermal2",
            "Speedflap",
            "Landing",
            "Launching",
            "Zoomphase",
            "Distance",
            "Aerobatic",
        ];
        for text in ["-100%", "-79.6%", "-102.3%"] {
            let modes = names.iter().enumerate();
            let modes = modes.map(|(number, name)| format!("FM{number} {name}"));
            let mut columns = vec!["Variable".to_owned()];
            columns.extend(modes);
            columns.extend(["Lowest", "Highest", "Other settings"].map(str::to_owned));
            let mut cells: Vec<Cell> = vec![text.to_owned().into(); columns.len()];
            cells[0] = Cell {
                name: "WWW".into(),
                ..Cell::from("GV1".to_owned())
            };
            cells[12] = "Numbers: One decimal; Unit: %; Show changes"
                .to_owned()
                .into();
            let row = Row {
                cells,
                continues: false,
            };
            let table = Block::Table(Table {
                title: String::new(),
                columns,
                rows: vec![row; 3],
            });
            for paper in Paper::ALL {
                let pages = pages(vec![table.clone()], paper);
                check_overlaps(&pages);
                let words = words(&pages[0]);
                let whole = words.iter().filter(|word| *word == text).count();
                assert_eq!(whole, 3 * 11, "{words:?}");
                for word in names.into_iter().chain(["Variable", "Highest", "settings"]) {
                    assert!(
                        words.iter().any(|own| own.ends_with(word)),
                        "{word}: {words:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn what_a_page_repeats_has_room() {
        let long = "A setting of the mix: 100%; ".repeat(9);
        for count in 30..80 {
            // The first row is high, and all others are one line. Another thing
            // comes after the last one, which can be the first on a page.
            let row = |number: usize| {
                let label = match number < count {
                    true => ("CH12", "FLAPLH more"),
                    false => ("CH13", "FLAPRH more"),
                };
                let label = Cell {
                    name: label.1.into(),
                    ..Cell::from(label.0.to_owned())
                };
                let others = match number {
                    0 => long.clone(),
                    _ => "1".into(),
                };
                Row {
                    cells: std::iter::once(label)
                        .chain(vec![others.into(); 7])
                        .collect(),
                    continues: number != 0 && number != count,
                }
            };
            let table = Block::Table(Table {
                title: String::new(),
                columns: vec!["Title".into(); 8],
                rows: (0..count + 5).map(row).collect(),
            });
            let group = Block::Facts {
                title: "A title that takes quite a lot more than one line, and then some".into(),
                facts: vec![Fact::new("Weight", &long)],
            };
            check_overlaps(&pages(vec![table, group.clone(), group], Paper::A4));
        }
    }

    #[test]
    fn titles_of_settings_are_not_divided() {
        let long = "one ".repeat(80);
        let group = |label: &str| Block::Facts {
            title: "Group".into(),
            facts: vec![Fact::new("S1", "x"), Fact::new(label, &long)],
        };
        let blocks = vec![
            group("Description"),
            group("Widget 1"),
            group("A title of several words"),
        ];
        let pages = pages(blocks, Paper::A4);
        check_overlaps(&pages);
        let words = words(&pages[0]);
        for word in ["Description", "Widget 1", "words"] {
            assert!(
                words.iter().any(|own| own.ends_with(word)),
                "{word}: {words:?}"
            );
        }
    }

    #[test]
    fn titles_stay_with_what_follows() {
        for count in 20..60 {
            let facts = vec![Fact::new("Long", "one ".repeat(100)); count / 5];
            let blocks = vec![
                Block::Facts {
                    title: "Group".into(),
                    facts,
                },
                table(rows(count, |_| false)),
            ];
            for page in pages(blocks, Paper::A4) {
                let words = words(&page);
                assert!(!words.last().unwrap().ends_with("Title"));
                assert_ne!(words.last().unwrap(), "Second");
            }
        }
    }

    #[test]
    fn what_is_about_a_table_stays_with_it() {
        for count in 1..60 {
            let blocks = vec![
                Block::Facts {
                    title: "Group".into(),
                    facts: vec![Fact::new("Long", "one ".repeat(40)); count],
                },
                Block::Note("A note".into()),
                Block::Facts {
                    title: String::new(),
                    facts: vec![Fact::new("Limits", "100%")],
                },
                table(rows(9, |_| false)),
            ];
            let pages = pages(blocks, Paper::A4);
            let with = |word: &str| {
                let has_it = |page: &Vec<Mark>| words(page).iter().any(|own| own == word);
                pages.iter().position(has_it).unwrap()
            };
            assert_eq!([with("A note"), with("Limits")], [with("First"); 2]);
        }
    }
}
