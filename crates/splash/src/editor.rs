// SPDX-License-Identifier: GPL-3.0-or-later

//! Draws on a start-up picture.

use crate::picture::{Format, Picture};
use crate::text::Text;

/// How many changes can be undone.
const MOST_STEPS: usize = 200;

/// What to draw with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tool {
    pub shape: Shape,
    /// 0 is white, and [`Format::black`] is black.
    pub shade: u8,
    /// How many dots lines are wide, from 1 on.
    pub width: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Follows the mouse.
    Pencil,
    /// Straight, from where the mouse was pressed to where it is.
    Line,
    /// The outline of a rectangle between these two places.
    Rectangle,
    /// A rectangle with everything in it.
    Box,
    /// The whole area with the same shade around the place that was clicked.
    Fill,
}

impl Shape {
    pub const ALL: [Shape; 5] = [
        Shape::Pencil,
        Shape::Line,
        Shape::Rectangle,
        Shape::Box,
        Shape::Fill,
    ];
}

/// A start-up picture that is being changed.
///
/// Places are dots, counted from the left and the top. They may be outside the
/// picture, as the mouse can leave it while drawing.
pub struct Editor {
    picture: Picture,
    undo: Vec<Picture>,
    redo: Vec<Picture>,
    stroke: Option<Stroke>,
}

/// From pressing the mouse to letting go of it, or while a text gets its place.
struct Stroke {
    before: Picture,
    /// `None` for a text.
    line: Option<Line>,
}

#[derive(Clone, Copy)]
struct Line {
    tool: Tool,
    start: (i32, i32),
    last: (i32, i32),
}

impl Editor {
    pub fn new(picture: Picture) -> Editor {
        Editor {
            picture,
            undo: Vec::new(),
            redo: Vec::new(),
            stroke: None,
        }
    }

    /// The picture as it is now, also while something is being drawn.
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    pub fn format(&self) -> Format {
        self.picture.format()
    }

    /// Starts to draw.
    pub fn press(&mut self, tool: Tool, x: i32, y: i32) {
        self.release();
        self.stroke = Some(Stroke {
            before: self.picture.clone(),
            line: Some(Line {
                tool,
                start: (x, y),
                last: (x, y),
            }),
        });
        match tool.shape {
            Shape::Fill => fill(&mut self.picture, (x, y), tool.shade),
            _ => self.drag(x, y),
        }
    }

    /// Goes on drawing. Does nothing if nothing was started.
    pub fn drag(&mut self, x: i32, y: i32) {
        let Some(stroke) = &mut self.stroke else {
            return;
        };
        let Some(drawn) = &mut stroke.line else {
            return;
        };
        let Line { tool, start, last } = *drawn;
        drawn.last = (x, y);
        if !matches!(tool.shape, Shape::Pencil | Shape::Fill) {
            self.picture.clone_from(&stroke.before);
        }
        let picture = &mut self.picture;
        match tool.shape {
            Shape::Pencil => line(picture, tool, last, (x, y)),
            Shape::Line => line(picture, tool, start, (x, y)),
            Shape::Rectangle => {
                let (left, top) = start;
                line(picture, tool, (left, top), (x, top));
                line(picture, tool, (x, top), (x, y));
                line(picture, tool, (x, y), (left, y));
                line(picture, tool, (left, y), (left, top));
            }
            Shape::Box => area(picture, tool.shade, start, (x, y)),
            Shape::Fill => {}
        }
    }

    /// Shows a text, with the upper left corner of its first capital letter at this
    /// place. Until [`release`](Editor::release), each call takes the place of the
    /// one before, so call it after each change of the text and while the mouse
    /// moves it.
    ///
    /// Like drawing, it ends with [`release`](Editor::release), or
    /// [`cancel`](Editor::cancel) takes it back.
    pub fn write(&mut self, text: &Text, x: i32, y: i32) {
        match &self.stroke {
            Some(Stroke { before, line: None }) => self.picture.clone_from(before),
            _ => {
                self.release();
                self.stroke = Some(Stroke {
                    before: self.picture.clone(),
                    line: None,
                });
            }
        }
        text.draw(&mut self.picture, x, y);
    }

    /// Ends drawing, which makes it one step to undo.
    pub fn release(&mut self) {
        if let Some(stroke) = self.stroke.take() {
            self.keep(stroke.before);
        }
    }

    /// Takes back what is being drawn, without a step to undo.
    pub fn cancel(&mut self) {
        if let Some(stroke) = self.stroke.take() {
            self.picture = stroke.before;
        }
    }

    /// Makes a change to the whole picture, such as [`Picture::invert`], or
    /// another picture in its place. It is one step to undo.
    ///
    /// Panics if the new picture is for another kind of radio.
    pub fn change(&mut self, change: impl FnOnce(&mut Picture)) {
        self.release();
        let before = self.picture.clone();
        change(&mut self.picture);
        assert_eq!(self.format(), before.format());
        self.keep(before);
    }

    fn keep(&mut self, before: Picture) {
        if before == self.picture {
            return;
        }
        self.redo.clear();
        if self.undo.len() == MOST_STEPS {
            self.undo.remove(0);
        }
        self.undo.push(before);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.stroke.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() && self.stroke.is_none()
    }

    /// Takes back the last step, or what is being drawn.
    pub fn undo(&mut self) {
        if self.stroke.is_some() {
            return self.cancel();
        }
        if let Some(before) = self.undo.pop() {
            let after = std::mem::replace(&mut self.picture, before);
            self.redo.push(after);
        }
    }

    pub fn redo(&mut self) {
        if !self.can_redo() {
            return;
        }
        if let Some(after) = self.redo.pop() {
            let before = std::mem::replace(&mut self.picture, after);
            self.undo.push(before);
        }
    }
}

/// All dots from one corner to the other, whichever they are.
fn area(picture: &mut Picture, shade: u8, one: (i32, i32), other: (i32, i32)) {
    let Format { width, height, .. } = picture.format();
    // The mouse can be far away, so only the part in the picture is drawn.
    let part = |one: i32, other: i32, length: u32| {
        one.min(other).max(0)..=one.max(other).min(length as i32 - 1)
    };
    for y in part(one.1, other.1, height) {
        for x in part(one.0, other.0, width) {
            picture.set_dot(x, y, shade);
        }
    }
}

fn line(picture: &mut Picture, tool: Tool, from: (i32, i32), to: (i32, i32)) {
    let wide = i32::from(tool.width.max(1));
    // An even width can't have its middle on a dot.
    let before = (wide - 1) / 2;
    let from = (f64::from(from.0), f64::from(from.1));
    let (right, down) = (f64::from(to.0) - from.0, f64::from(to.1) - from.1);
    let steps = right.abs().max(down.abs());
    let (right, down) = (right / steps.max(1.), down / steps.max(1.));
    // The mouse can be far away, so only the steps near the picture are taken.
    let Format { width, height, .. } = picture.format();
    let (mut first, mut last) = (0., steps);
    for (start, each, length) in [(from.0, right, width), (from.1, down, height)] {
        let edges = [-f64::from(wide), f64::from(length) + f64::from(wide)];
        if each == 0. {
            if start < edges[0] || start > edges[1] {
                return;
            }
            continue;
        }
        let [one, other] = edges.map(|edge| (edge - start) / each);
        first = one.min(other).max(first);
        last = one.max(other).min(last);
    }
    let mut step = f64::floor(first);
    while step <= last {
        let x = (from.0 + right * step).round() as i32 - before;
        let y = (from.1 + down * step).round() as i32 - before;
        area(picture, tool.shade, (x, y), (x + wide - 1, y + wide - 1));
        step += 1.;
    }
}

/// Goes only to dots next to one another, and not across corners.
fn fill(picture: &mut Picture, start: (i32, i32), shade: u8) {
    let shade = shade.min(picture.format().black);
    let Some(old) = picture.dot(start.0, start.1) else {
        return;
    };
    if old == shade {
        return;
    }
    let mut places = vec![start];
    while let Some((x, y)) = places.pop() {
        if picture.dot(x, y) == Some(old) {
            picture.set_dot(x, y, shade);
            places.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::tests::drawn;

    fn blank(width: u32, height: u32) -> Editor {
        Editor::new(Picture::new(Format {
            width,
            height,
            black: 1,
        }))
    }

    fn tool(shape: Shape) -> Tool {
        Tool {
            shape,
            shade: 1,
            width: 1,
        }
    }

    #[test]
    fn a_pencil_leaves_no_gaps() {
        let mut editor = blank(5, 4);
        editor.press(tool(Shape::Pencil), 0, 0);
        assert_eq!(editor.picture().dot(0, 0), Some(1));
        editor.drag(4, 0);
        editor.drag(4, 3);
        editor.release();
        // It isn't pressed any more.
        editor.drag(0, 3);
        assert_eq!(
            *editor.picture(),
            drawn(&["#####", "....#", "....#", "....#"])
        );
        editor.undo();
        assert_eq!(*editor.picture(), *blank(5, 4).picture());
        assert!(!editor.can_undo());
    }

    #[test]
    fn a_text_can_be_moved_until_it_is_released() {
        let mut editor = blank(40, 20);
        let mut text = Text {
            words: "H".to_owned(),
            height: 10,
            is_bold: false,
            shade: 1,
            has_edge: false,
        };
        editor.press(tool(Shape::Pencil), 0, 0);
        editor.write(&text, 2, 2);
        editor.write(&text, 20, 5);
        assert_eq!(editor.picture().dot(2, 2), Some(0));
        assert_eq!(editor.picture().dot(20, 5), Some(1));
        assert!(editor.can_undo() && !editor.can_redo());
        // The mouse doesn't draw meanwhile.
        editor.drag(30, 0);
        assert_eq!(editor.picture().dot(30, 0), Some(0));
        editor.release();
        let written = editor.picture().clone();

        // Another one, which ends when something else starts.
        editor.write(&text, 2, 2);
        editor.press(tool(Shape::Pencil), 39, 19);
        editor.release();
        editor.undo();
        assert_eq!(editor.picture().dot(2, 2), Some(1));
        editor.undo();
        assert_eq!(*editor.picture(), written);

        // It leaves no step if nothing was written, or if it was taken back.
        editor.write(&text, 2, 2);
        text.words.clear();
        editor.write(&text, 2, 2);
        editor.release();
        assert!(editor.can_redo());
        text.words.push('H');
        editor.write(&text, 2, 2);
        editor.undo();
        assert_eq!(*editor.picture(), written);
        assert!(editor.can_redo());
        // The text, and before it the dot of the pencil.
        editor.undo();
        assert_eq!(editor.picture().dot(0, 0), Some(1));
        editor.undo();
        assert_eq!(*editor.picture(), *blank(40, 20).picture());
        assert!(!editor.can_undo());
    }

    #[test]
    fn shapes_follow_the_mouse() {
        let mut editor = blank(5, 4);
        editor.press(tool(Shape::Line), 0, 0);
        editor.drag(4, 0);
        editor.drag(3, 3);
        assert_eq!(
            *editor.picture(),
            drawn(&["#....", ".#...", "..#..", "...#."])
        );
        editor.cancel();
        assert!(!editor.can_undo());

        editor.press(tool(Shape::Rectangle), 4, 3);
        editor.drag(0, 0);
        editor.drag(1, 0);
        editor.release();
        assert_eq!(
            *editor.picture(),
            drawn(&[".####", ".#..#", ".#..#", ".####"])
        );
        editor.press(tool(Shape::Box), 3, 2);
        editor.drag(2, 1);
        assert_eq!(
            *editor.picture(),
            drawn(&[".####", ".####", ".####", ".####"])
        );
        // Undoing while the mouse is pressed takes back only what it draws.
        editor.undo();
        assert_eq!(
            *editor.picture(),
            drawn(&[".####", ".#..#", ".#..#", ".####"])
        );
        assert!(!editor.can_redo() && editor.can_undo());
    }

    #[test]
    fn lines_can_be_wide() {
        let wide = |width| {
            let mut editor = blank(5, 5);
            let tool = Tool {
                width,
                ..tool(Shape::Line)
            };
            editor.press(tool, 1, 2);
            editor.drag(3, 2);
            editor.picture().clone()
        };
        assert_eq!(wide(0), wide(1));
        let two = [".....", ".....", ".####", ".####", "....."];
        assert_eq!(wide(2), drawn(&two));
        let three = [".....", "#####", "#####", "#####", "....."];
        assert_eq!(wide(3), drawn(&three));
    }

    #[test]
    fn a_filled_area_ends_at_lines() {
        let own = drawn(&["..#..", ".#...", "#..##", "...#."]);
        let mut editor = Editor::new(own.clone());
        editor.press(tool(Shape::Fill), 0, 0);
        editor.drag(4, 0);
        editor.release();
        let filled = ["###..", "##...", "#..##", "...#."];
        assert_eq!(*editor.picture(), drawn(&filled));
        editor.undo();
        // It is black already, or there is nothing.
        for (x, y) in [(2, 0), (-1, 0), (5, 3), (0, 4)] {
            editor.press(tool(Shape::Fill), x, y);
            editor.release();
            assert_eq!(*editor.picture(), own);
        }
        assert!(!editor.can_undo() && editor.can_redo());
        let white = Tool {
            shade: 0,
            ..tool(Shape::Fill)
        };
        editor.press(white, 3, 3);
        let cleared = ["..#..", ".#...", "#....", "....."];
        assert_eq!(*editor.picture(), drawn(&cleared));
    }

    #[test]
    fn the_mouse_can_leave_the_picture() {
        for shape in Shape::ALL {
            let mut editor = blank(3, 3);
            editor.press(tool(shape), -5, 1);
            editor.drag(i32::MAX, 1);
            editor.drag(i32::MIN, i32::MIN);
            editor.drag(7, 1);
            editor.release();
        }
        let mut editor = blank(3, 3);
        editor.press(tool(Shape::Line), -9, 1);
        editor.drag(9, 1);
        assert_eq!(*editor.picture(), drawn(&["...", "###", "..."]));
        editor.drag(9, -99);
        assert_eq!(*editor.picture(), *blank(3, 3).picture());
        editor.release();
        assert!(!editor.can_undo());
    }

    #[test]
    fn far_places_keep_the_direction() {
        let mut editor = blank(200, 60);
        // On each of these, y is a tenth of x and 20 more, or 20 fewer from the
        // right.
        for far in [10, 1_000, 200_000_000] {
            for (sign, name) in [(1, "down"), (-1, "up")] {
                let (one, other) = ((-10 * far, 20 - sign * far), (10 * far, 20 + sign * far));
                for (from, to) in [(one, other), (other, one)] {
                    editor.press(tool(Shape::Line), from.0, from.1);
                    editor.drag(to.0, to.1);
                    let last = (10 * far).min(199);
                    for x in [0, 50, 51, 52, last] {
                        let wanted = 20. + f64::from(sign * x) / 10.;
                        let found = (0..60).find(|y| editor.picture().dot(x, *y) == Some(1));
                        let off = (f64::from(found.unwrap_or(-99)) - wanted).abs();
                        let is_there = x <= last && (0. ..60.).contains(&wanted.round());
                        assert!(off <= 0.5 || !is_there, "{name} {far} {x}: {found:?}");
                    }
                    editor.cancel();
                }
            }
        }
    }

    #[test]
    fn steps_can_be_undone_and_redone() {
        let mut editor = blank(3, 1);
        editor.change(|picture| picture.invert());
        editor.change(|picture| *picture = drawn(&["#.."]));
        // Nothing changes, so this is no step.
        editor.change(|picture| picture.shift(3, 1));
        editor.change(|picture| picture.shift(1, 0));
        assert_eq!(*editor.picture(), drawn(&[".#."]));
        editor.undo();
        editor.undo();
        assert_eq!(*editor.picture(), drawn(&["###"]));
        editor.redo();
        assert_eq!(*editor.picture(), drawn(&["#.."]));
        // A new step takes the place of the one that was undone.
        editor.change(|picture| picture.invert());
        assert!(!editor.can_redo());
        editor.redo();
        assert_eq!(*editor.picture(), drawn(&[".##"]));
        editor.undo();
        assert_eq!(*editor.picture(), drawn(&["#.."]));
    }

    #[test]
    fn old_steps_are_forgotten() {
        let mut editor = blank(3, 1);
        editor.change(|picture| *picture = drawn(&["#.."]));
        for _ in 0..MOST_STEPS + 1 {
            editor.change(|picture| picture.shift(1, 0));
        }
        let mut steps = 0;
        while editor.can_undo() {
            editor.undo();
            steps += 1;
        }
        assert_eq!(steps, MOST_STEPS);
        assert_eq!(*editor.picture(), drawn(&[".#."]));
    }
}
