// SPDX-License-Identifier: GPL-3.0-or-later

//! Shows one of the radio's log files: a list of everything in it, and graphs of
//! what the person ticks there.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Bounds, ContentMask, Context, FocusHandle, HitboxBehavior, Hsla, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    PathBuilder, Pixels, Render, ScrollEvent, SharedString, Styled, Window, canvas, div, fill,
    point, prelude::*, px, relative, rgb, size, uniform_list,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    scroll::ScrollableElement,
    v_flex,
};
use tx_workshop_logs::{Column, Kind, Log, Scale, Value, duration_text, time_ticks};

use crate::form::{hint, notice};

const SIDE_WIDTH: Pixels = px(272.);
const ROW: Pixels = px(26.);
/// For the numbers of the axis, left of a graph.
const AXIS: Pixels = px(64.);
const GAP: Pixels = px(16.);
const SMALLEST_GRAPH: Pixels = px(110.);
/// More lines than this in one graph can't be told apart.
const LINES: usize = 4;
/// Text that changes, such as the flight mode, is above the graphs.
const MOST_BANDS: usize = 3;
/// A shorter time isn't shown larger.
const SHORTEST: f64 = 1.;
/// A press that moves less than this isn't meant to choose a range.
const SMALLEST_RANGE: Pixels = px(5.);

/// For the lines of a graph. Easy to tell apart, also for people who don't see
/// all colours.
const LIGHT: [u32; LINES] = [0x25_7de0, 0xf4_7230, 0x00_b894, 0xf2_a600];
const DARK: [u32; LINES] = [0x33_8ced, 0xe7_6624, 0x00_a888, 0xd2_8e05];

/// What a graph measures. Different ones are never in one graph.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Axis {
    Unit(SharedString),
    /// Up, middle and down.
    Positions,
    OnOff,
}

impl Axis {
    fn of(column: &Column) -> Axis {
        match column.kind() {
            Kind::Switch => Axis::Positions,
            Kind::Button | Kind::LogicalSwitch(_) => Axis::OnOff,
            _ => Axis::Unit(column.unit().to_owned().into()),
        }
    }

    /// Up is at the top of the graph, and has the lowest number.
    fn is_flipped(&self) -> bool {
        *self == Axis::Positions
    }

    /// The scale for lines with these lowest and highest values.
    fn scale(&self, ends: Option<(f64, f64)>) -> Scale {
        let fixed = |ticks: Vec<f64>| Scale {
            low: ticks[0],
            high: 1.,
            ticks,
            decimals: 0,
        };
        let (lowest, highest) = ends.unwrap_or((0., 1.));
        match self {
            Axis::Unit(_) => Scale::fit(lowest, highest, 4),
            Axis::Positions => fixed(vec![-1., 0., 1.]),
            // Some buttons are -1 when they are off.
            Axis::OnOff => fixed(vec![lowest.min(0.), 1.]),
        }
    }
}

/// A line that the person ticked.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    column: usize,
    axis: Axis,
    /// Its place among those with the same axis: which graph, and which colour.
    /// It stays the same when others go.
    slot: usize,
}

/// One graph, with its lines and their colours.
#[derive(Clone, Debug, PartialEq)]
struct Graph {
    axis: Axis,
    lines: Vec<(usize, usize)>,
}

fn tick(shown: &mut Vec<Shown>, log: &Log, column: usize) {
    if let Some(index) = shown.iter().position(|shown| shown.column == column) {
        shown.remove(index);
        return;
    }
    let axis = Axis::of(&log.columns()[column]);
    let is_used = |slot: usize| {
        let mut others = shown.iter();
        others.any(|other| other.axis == axis && other.slot == slot)
    };
    let slot = (0..).find(|slot| !is_used(*slot)).unwrap_or(0);
    shown.push(Shown { column, axis, slot });
}

/// In the order in which the person ticked the first line of each.
fn graphs(shown: &[Shown]) -> Vec<Graph> {
    let mut graphs: Vec<(usize, Graph)> = Vec::new();
    for Shown { column, axis, slot } in shown {
        let line = (*column, slot % LINES);
        let number = slot / LINES;
        let is_it = |(n, graph): &&mut (usize, Graph)| *n == number && graph.axis == *axis;
        match graphs.iter_mut().find(is_it) {
            Some((_, graph)) => graph.lines.push(line),
            None => graphs.push((
                number,
                Graph {
                    axis: axis.clone(),
                    lines: vec![line],
                },
            )),
        }
    }
    let graphs = graphs.into_iter().map(|(_, mut graph)| {
        graph.lines.sort_by_key(|(_, colour)| *colour);
        graph
    });
    graphs.collect()
}

/// The seconds of a flight that are in view.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    from: f64,
    to: f64,
}

impl Stretch {
    fn whole(length: f64) -> Stretch {
        Stretch {
            from: 0.,
            to: length.max(SHORTEST),
        }
    }

    fn length(self) -> f64 {
        self.to - self.from
    }

    /// Inside a flight of this length.
    fn inside(self, length: f64) -> Stretch {
        let whole = Stretch::whole(length);
        let own = self.length().clamp(SHORTEST, whole.to);
        let from = self.from.clamp(0., whole.to - own);
        Stretch {
            from,
            to: from + own,
        }
    }

    /// Shows `times` as much time, and leaves `at` where it is.
    fn zoom(self, at: f64, times: f64, length: f64) -> Stretch {
        let new = (self.length() * times).clamp(SHORTEST, Stretch::whole(length).to);
        let part = (at - self.from) / self.length();
        let from = at - new * part;
        Stretch {
            from,
            to: from + new,
        }
        .inside(length)
    }

    fn shift(self, seconds: f64, length: f64) -> Stretch {
        Stretch {
            from: self.from + seconds,
            to: self.to + seconds,
        }
        .inside(length)
    }

    /// Moved so that a time is in view.
    fn show(self, at: f64, length: f64) -> Stretch {
        if (self.from..=self.to).contains(&at) {
            return self;
        }
        self.shift(at - (self.from + self.to) / 2., length)
    }
}

/// A line in the list at the side.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Title(&'static str),
    Column(usize),
    /// How many never change.
    Fold(usize),
}

fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::Telemetry => "Telemetry",
        Kind::Stick => "Sticks",
        Kind::Knob => "Knobs and sliders",
        Kind::Switch => "Switches",
        Kind::Button => "Buttons",
        Kind::LogicalSwitch(_) => "Logical switches",
        Kind::Channel(_) => "Channels",
        Kind::Battery => "Radio's battery",
    }
}

fn rows(log: &Log, is_unfolded: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let (same, changing): (Vec<usize>, Vec<usize>) =
        (0..log.columns().len()).partition(|column| log.columns()[*column].is_constant());
    let mut before = None;
    for column in changing {
        let title = title(log.columns()[column].kind());
        if before.replace(title) != Some(title) {
            rows.push(Row::Title(title));
        }
        rows.push(Row::Column(column));
    }
    if !same.is_empty() {
        rows.push(Row::Fold(same.len()));
        if is_unfolded {
            rows.extend(same.into_iter().map(Row::Column));
        }
    }
    rows
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    from: f64,
    to: f64,
    /// Where on the screen it began, and whether it went far enough.
    start: Pixels,
    is_range: bool,
}

/// Text that changes, and when it was what.
type Band = (SharedString, Rc<[(f64, f64, SharedString)]>);

pub struct LogView {
    log: Arc<Log>,
    shown: Vec<Shown>,
    part: usize,
    range: Stretch,
    /// The line that the values are from.
    row: usize,
    drag: Option<Drag>,
    is_unfolded: bool,
    rows: Rc<[Row]>,
    /// Of this part.
    lost: Rc<[(f64, f64)]>,
    bands: Vec<Band>,
    focus: FocusHandle,
}

impl LogView {
    pub fn new(log: Arc<Log>, window: &mut Window, cx: &mut Context<Self>) -> LogView {
        let mut shown = Vec::new();
        for column in log.suggested() {
            tick(&mut shown, &log, column);
        }
        let focus = cx.focus_handle();
        // For the arrow keys.
        focus.focus(window, cx);
        let mut this = LogView {
            rows: rows(&log, false).into(),
            log,
            shown,
            part: 0,
            range: Stretch::whole(0.),
            row: 0,
            drag: None,
            is_unfolded: false,
            lost: Rc::new([]),
            bands: Vec::new(),
            focus,
        };
        this.show_part(0, cx);
        this
    }

    #[cfg(test)]
    pub fn state(&self) -> (usize, usize, f64, f64, usize) {
        let Stretch { from, to } = self.range;
        (self.part, self.row, from, to, self.shown.len())
    }

    fn length(&self) -> f64 {
        self.log.parts()[self.part].seconds
    }

    fn show_part(&mut self, part: usize, cx: &mut Context<Self>) {
        self.part = part;
        self.range = Stretch::whole(self.length());
        self.row = self.log.parts()[part].rows.start;
        self.drag = None;
        self.lost = self.log.lost(part).into();
        let columns = self.log.columns().iter().enumerate();
        let is_text = |column: &Column| {
            let rows = self.log.parts()[part].rows.clone();
            let mut values = rows.filter_map(|row| column.value(row));
            matches!(values.next(), Some(Value::Text(_)))
        };
        let texts = columns.filter(|(_, column)| !column.is_constant() && is_text(column));
        let bands = texts.take(MOST_BANDS).map(|(index, column)| {
            let spans = self.log.spans(index, part).into_iter();
            let spans = spans.map(|span| (span.from, span.to, span.text.to_owned().into()));
            (column.name().to_owned().into(), spans.collect())
        });
        self.bands = bands.collect();
        cx.notify();
    }

    fn show_range(&mut self, range: Stretch, cx: &mut Context<Self>) {
        self.range = range.inside(self.length());
        cx.notify();
    }

    /// Goes to a line, and brings it into view.
    fn go_to(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(part) = self.log.part_of(row) else {
            return;
        };
        if part != self.part {
            self.show_part(part, cx);
        }
        self.row = row;
        self.range = self.range.show(self.log.seconds(row), self.length());
        cx.notify();
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        let rows = &self.log.parts()[self.part].rows;
        let next = match back {
            true => self.row.saturating_sub(1).max(rows.start),
            false => (self.row + 1).min(rows.end - 1),
        };
        self.go_to(next, cx);
    }

    fn zoom(&mut self, at: f64, times: f64, cx: &mut Context<Self>) {
        self.range = self.range.zoom(at, times, self.length());
        cx.notify();
    }

    fn zoom_on_row(&mut self, times: f64, cx: &mut Context<Self>) {
        let at = self.log.seconds(self.row);
        let Stretch { from, to } = self.range;
        let is_in_view = (from..=to).contains(&at);
        self.zoom(if is_in_view { at } else { (from + to) / 2. }, times, cx);
    }

    fn shift(&mut self, part: f64, cx: &mut Context<Self>) {
        let seconds = self.range.length() * part;
        self.show_range(self.range.shift(seconds, self.length()), cx);
    }

    fn point_at(&mut self, seconds: f64, cx: &mut Context<Self>) {
        let row = self.log.row_at(self.part, seconds);
        if row != self.row {
            self.row = row;
            cx.notify();
        }
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take().filter(|drag| drag.is_range) else {
            return;
        };
        let range = Stretch {
            from: drag.from.min(drag.to),
            to: drag.from.max(drag.to),
        };
        self.show_range(range, cx);
    }

    fn press_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "left" => self.step(true, cx),
            "right" => self.step(false, cx),
            "up" => self.zoom_on_row(0.5, cx),
            "down" => self.zoom_on_row(2., cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The lines of the file that are in view.
    fn rows_in_view(&self) -> Range<usize> {
        let Stretch { from, to } = self.range;
        self.log.row_at(self.part, from)..self.log.row_at(self.part, to) + 1
    }

    // The list at the side

    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let rows = self.rows.clone();
        let list = uniform_list("log-columns", rows.len(), move |range, _, cx| {
            view.update(cx, |this, cx| {
                let rows = range.map(|index| this.side_row(&rows[index], cx));
                rows.collect::<Vec<_>>()
            })
        });
        let part = &self.log.parts()[self.part];
        let place = duration_text(self.log.seconds(self.row), true);
        let of = duration_text(part.seconds, true);
        let time = self.log.time_text(self.row).unwrap_or_default();
        v_flex()
            .w(SIDE_WIDTH)
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_none()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(div().debug_selector(|| "log-time".into()).child(time))
                    .child(hint(format!("{place} of {of}"), cx)),
            )
            .child(div().flex_1().min_h_0().py_2().child(list.size_full()))
    }

    fn side_row(&self, row: &Row, cx: &mut Context<Self>) -> gpui::AnyElement {
        let line = h_flex().h(ROW).w_full().px_4().gap_2();
        let index = match row {
            Row::Title(name) => {
                return line
                    .items_end()
                    .pb_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(cx.theme().muted_foreground)
                            .child(*name),
                    )
                    .into_any_element();
            }
            Row::Fold(count) => {
                let (icon, count) = (
                    match self.is_unfolded {
                        true => IconName::ChevronDown,
                        false => IconName::ChevronRight,
                    },
                    *count,
                );
                let button = Button::new("log-fold")
                    .xsmall()
                    .ghost()
                    .icon(icon)
                    .label(format!("{count} that never change"))
                    .debug_selector(|| "log-fold".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.is_unfolded = !this.is_unfolded;
                        this.rows = rows(&this.log, this.is_unfolded).into();
                        cx.notify();
                    }));
                return line.px_3().child(button).into_any_element();
            }
            Row::Column(index) => *index,
        };
        let column = &self.log.columns()[index];
        let name = SharedString::from(column.name().to_owned());
        let shown = self.shown.iter().find(|shown| shown.column == index);
        let colour = shown.map(|shown| line_colour(shown.slot % LINES, cx));
        let value = column.text(self.row).unwrap_or_else(|| "---".into());
        let label = match column.has_graph() {
            true => Checkbox::new(("log-column", index))
                .small()
                .label(name)
                .checked(shown.is_some())
                .on_click(cx.listener(move |this, _: &bool, _, cx| {
                    let log = this.log.clone();
                    tick(&mut this.shown, &log, index);
                    cx.notify();
                }))
                .into_any_element(),
            // In line with the names that can be ticked.
            false => div().pl(px(22.)).child(name).into_any_element(),
        };
        line.debug_selector(move || format!("log-column-{index}"))
            .child(div().flex_none().child(label))
            .children(colour.map(swatch))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .truncate()
                    .child(value),
            )
            .into_any_element()
    }

    // The graphs

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let parts = self.log.parts();
        let flights = (parts.len() > 1).then(|| {
            let buttons = parts.iter().enumerate().map(|(index, part)| {
                let start = self.log.time_text(part.rows.start).unwrap_or_default();
                // Without the parts of a second.
                let start = start.split('.').next().unwrap_or_default();
                let length = duration_text(part.seconds, false);
                Button::new(("log-part", index))
                    .xsmall()
                    .outline()
                    .label(format!("Flight {}", index + 1))
                    .tooltip(format!("Starts at {start} and lasts {length}"))
                    .debug_selector(move || format!("log-part-{index}"))
                    .selected(index == self.part)
                    .on_click(cx.listener(move |this, _, _, cx| this.show_part(index, cx)))
            });
            h_flex()
                .flex_wrap()
                .gap_1()
                .children(buttons.collect::<Vec<_>>())
        });
        let whole = self.range == Stretch::whole(self.length());
        let icon = |id: &'static str, icon: IconName, about: &'static str, can: bool| {
            Button::new(id)
                .xsmall()
                .outline()
                .icon(icon)
                .debug_selector(move || id.into())
                .accessibility_label(about)
                .tooltip(about)
                .disabled(!can)
        };
        let is_first = self.range.from <= 0.;
        let is_last = self.range.to >= Stretch::whole(self.length()).to;
        let buttons = h_flex()
            .flex_none()
            .gap_1()
            .child(
                icon("log-earlier", IconName::ArrowLeft, "Earlier", !is_first)
                    .on_click(cx.listener(|this, _, _, cx| this.shift(-0.5, cx))),
            )
            .child(
                icon("log-later", IconName::ArrowRight, "Later", !is_last)
                    .on_click(cx.listener(|this, _, _, cx| this.shift(0.5, cx))),
            )
            .child(
                icon("log-in", IconName::Plus, "Zoom in", true)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_on_row(0.5, cx))),
            )
            .child(
                icon("log-out", IconName::Minus, "Zoom out", !whole)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_on_row(2., cx))),
            )
            .child(
                Button::new("log-whole")
                    .xsmall()
                    .outline()
                    .label("Whole flight")
                    .debug_selector(|| "log-whole".into())
                    .disabled(whole)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_range(Stretch::whole(this.length()), cx);
                    })),
            );
        h_flex()
            .flex_none()
            .items_start()
            .justify_between()
            .gap_4()
            .child(match flights {
                Some(flights) => flights.into_any_element(),
                None => hint(
                    "Drag over a graph to look closer, or use the wheel. The arrow keys move the \
                     line.",
                    cx,
                )
                .into_any_element(),
            })
            .child(buttons)
    }

    fn notes(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let notes = self.log.notes();
        let lines = notes.iter().enumerate().map(|(index, note)| {
            let button = note.row.map(|row| {
                Button::new(("log-note", index))
                    .xsmall()
                    .outline()
                    .label("Show")
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to(row, cx)))
            });
            h_flex()
                .gap_2()
                .child(notice(note.text.clone(), cx).flex_1().min_w_0())
                .children(button)
        });
        let lines: Vec<_> = lines.collect();
        (!lines.is_empty()).then(|| {
            // A damaged log can have many.
            div()
                .flex_none()
                .max_h(px(132.))
                .child(v_flex().gap_1().children(lines).overflow_y_scrollbar())
        })
    }

    /// The time below the graphs.
    fn times(&self, ticks: &[(f64, String)], cx: &App) -> impl IntoElement + use<> {
        let labels = ticks.iter().map(|(at, text)| {
            let place = ((at - self.range.from) / self.range.length()) as f32;
            div()
                .absolute()
                .left(relative(place))
                // Around its tick.
                .ml(px(-40.))
                .w(px(80.))
                .text_center()
                .child(text.clone())
        });
        h_flex()
            .flex_none()
            .h(px(20.))
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(div().w(AXIS).flex_none())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .children(labels.collect::<Vec<_>>()),
            )
    }

    fn band(&self, (name, spans): &Band, cx: &App) -> impl IntoElement + use<> {
        let Stretch { from, to } = self.range;
        let length = self.range.length();
        let border = cx.theme().border;
        let fill = cx.theme().secondary;
        // Thousands of short ones can't be seen anyway.
        let smallest = length / 1000.;
        let seen = spans.iter().filter(|(start, end, _)| {
            *start < to && *end > from && (end - start).max(0.) >= smallest
        });
        let pieces = seen.map(|(start, end, text)| {
            let (start, end) = (start.max(from), end.min(to));
            div()
                .absolute()
                .top_0()
                .h_full()
                .left(relative(((start - from) / length) as f32))
                .w(relative(((end - start) / length) as f32))
                .overflow_hidden()
                .bg(fill)
                .border_l_1()
                .border_color(border)
                .px_1()
                .truncate()
                // A few letters of it say nothing.
                .children(((end - start) / length > 0.04).then(|| text.clone()))
        });
        h_flex()
            .flex_none()
            .h(px(20.))
            .text_xs()
            .child(
                div()
                    .w(AXIS)
                    .flex_none()
                    .pr_2()
                    .text_right()
                    .truncate()
                    .child(name.clone()),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .children(pieces.collect::<Vec<_>>()),
            )
    }

    /// The name of each line, and its lowest and highest value in view.
    fn legend(&self, graph: &Graph, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let has_numbers = matches!(graph.axis, Axis::Unit(_));
        let rows = self.rows_in_view();
        let lines = graph.lines.iter().map(|(index, colour)| {
            let (index, colour) = (*index, *colour);
            let column = &self.log.columns()[index];
            let summary = column.summary(rows.clone()).filter(|_| has_numbers);
            let end = |what: &'static str, (row, number): (usize, f64), cx: &mut Context<Self>| {
                Button::new(SharedString::from(format!("log-{what}-{index}")))
                    .xsmall()
                    .ghost()
                    .label(format!("{what} {}", column.number_text(number)))
                    .tooltip("Go there")
                    .debug_selector(move || format!("log-{what}-{index}"))
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to(row, cx)))
            };
            let line = h_flex()
                .gap_1p5()
                .child(swatch(line_colour(colour, cx)))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(column.name().to_owned()),
                );
            match summary {
                None => line,
                Some(summary) => line.child(
                    h_flex()
                        .child(end("lowest", summary.lowest, cx))
                        .child(end("highest", summary.highest, cx))
                        .child(hint(
                            format!("average {}", column.number_text(summary.average)),
                            cx,
                        )),
                ),
            }
        });
        h_flex()
            .pl(AXIS)
            .flex_none()
            .flex_wrap()
            .gap_x_5()
            .children(lines.collect::<Vec<_>>())
    }

    fn graph(
        &self,
        number: usize,
        graph: &Graph,
        ticks: &Rc<[f64]>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows = self.rows_in_view();
        let ends = graph.lines.iter().filter_map(|(column, _)| {
            let summary = self.log.columns()[*column].summary(rows.clone())?;
            Some((summary.lowest.1, summary.highest.1))
        });
        let ends = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        let scale = graph.axis.scale(ends);
        let is_flipped = graph.axis.is_flipped();
        let height = scale.high - scale.low;
        let column = &self.log.columns()[graph.lines[0].0];
        let labels = scale.ticks.iter().map(|at| {
            let up = ((at - scale.low) / height) as f32;
            let text = match &graph.axis {
                Axis::Unit(unit) => {
                    let decimals = scale.decimals;
                    let number = format!("{at:.decimals$}");
                    // Only the highest one has the unit, as there's little room.
                    match *at == scale.high && !unit.is_empty() {
                        true if *unit == "%" => format!("{number}%"),
                        true => format!("{number} {unit}"),
                        false => number,
                    }
                }
                _ => column.number_text(*at),
            };
            div()
                .absolute()
                .top(relative(if is_flipped { up } else { 1. - up }))
                .mt(px(-8.))
                .right_0()
                .pr_2()
                .whitespace_nowrap()
                .child(text)
        });
        let labels: Vec<_> = labels.collect();
        let lines = graph.lines.iter();
        let plot = Plot {
            log: self.log.clone(),
            part: self.part,
            range: self.range,
            lines: lines
                .map(|(column, colour)| (*column, line_colour(*colour, cx)))
                .collect(),
            scale,
            is_flipped,
            times: ticks.clone(),
            lost: self.lost.clone(),
            chosen: (self.drag.filter(|drag| drag.is_range)).map(|drag| (drag.from, drag.to)),
            at: self.log.seconds(self.row),
            grid: cx.theme().border,
            shade: cx.theme().muted_foreground.opacity(0.18),
            pointer: cx.theme().foreground,
        };
        let is_lost_here = self.lost.iter().find(|(from, to)| {
            let length = to.min(self.range.to) - from.max(self.range.from);
            length > self.range.length() / 8.
        });
        // Only in the first graph, and where there is room for it.
        let lost = is_lost_here.filter(|_| number == 0).map(|(from, to)| {
            let (from, to) = (from.max(self.range.from), to.min(self.range.to));
            let place = |at: f64| ((at - self.range.from) / self.range.length()) as f32;
            div()
                .absolute()
                .top_1()
                .left(relative(place(from)))
                .w(relative(place(to) - place(from)))
                .text_center()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("no telemetry")
        });
        v_flex()
            .flex_1()
            .min_h(SMALLEST_GRAPH)
            .gap_1()
            .text_xs()
            .child(self.legend(graph, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(
                        div()
                            .relative()
                            .w(AXIS)
                            .flex_none()
                            .text_color(cx.theme().muted_foreground)
                            .children(labels),
                    )
                    .child(
                        div()
                            .debug_selector(move || format!("log-graph-{number}"))
                            .relative()
                            .flex_1()
                            .cursor_crosshair()
                            .child(plot.draw())
                            .children(lost)
                            .child(self.mouse_area(cx)),
                    ),
            )
    }

    /// Covers a graph, and follows the mouse there.
    fn mouse_area(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let range = self.range;
        let time_at = move |x: Pixels, bounds: Bounds<Pixels>| {
            let part = f64::from((x - bounds.left()) / bounds.size.width);
            range.from + range.length() * part.clamp(0., 1.)
        };
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                window.on_mouse_event({
                    let (this, hitbox) = (this.clone(), hitbox.clone());
                    move |event: &MouseDownEvent, phase, window, cx| {
                        let is_ours = phase.bubble() && hitbox.is_hovered(window);
                        if is_ours && event.button == MouseButton::Left {
                            let at = time_at(event.position.x, bounds);
                            this.update(cx, |this, cx| {
                                this.focus.focus(window, cx);
                                this.point_at(at, cx);
                                this.drag = Some(Drag {
                                    from: at,
                                    to: at,
                                    start: event.position.x,
                                    is_range: false,
                                });
                            });
                        }
                    }
                });
                window.on_mouse_event({
                    let (this, hitbox) = (this.clone(), hitbox.clone());
                    move |event: &MouseMoveEvent, phase, window, cx| {
                        if !phase.bubble() {
                            return;
                        }
                        let at = time_at(event.position.x, bounds);
                        let is_dragging = this.read(cx).drag.is_some();
                        if !is_dragging && !hitbox.is_hovered(window) {
                            return;
                        }
                        this.update(cx, |this, cx| {
                            // The release can happen outside the window.
                            if event.pressed_button != Some(MouseButton::Left) {
                                this.end_drag(cx);
                            } else if let Some(drag) = &mut this.drag {
                                drag.to = at;
                                drag.is_range |=
                                    (event.position.x - drag.start).abs() >= SMALLEST_RANGE;
                                cx.notify();
                            }
                            this.point_at(at, cx);
                        });
                    }
                });
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseUpEvent, phase, _, cx| {
                        let is_ours = phase.bubble() && event.button == MouseButton::Left;
                        if is_ours && this.read(cx).drag.is_some() {
                            this.update(cx, |this, cx| this.end_drag(cx));
                        }
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if !phase.bubble() || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    cx.stop_propagation();
                    let delta = event.delta.pixel_delta(px(20.));
                    let at = time_at(event.position.x, bounds);
                    this.update(cx, |this, cx| {
                        // Touchpads rarely move in only one direction.
                        if delta.x.abs() > delta.y.abs() {
                            let part = -f64::from(delta.x / bounds.size.width);
                            this.shift(part, cx);
                        } else {
                            this.zoom(at, 1.004_f64.powf(-f64::from(f32::from(delta.y))), cx);
                        }
                    });
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// Everything to draw one graph.
struct Plot {
    log: Arc<Log>,
    part: usize,
    range: Stretch,
    lines: Vec<(usize, Hsla)>,
    scale: Scale,
    is_flipped: bool,
    times: Rc<[f64]>,
    lost: Rc<[(f64, f64)]>,
    /// The seconds that the person drags over.
    chosen: Option<(f64, f64)>,
    /// Where the values are from.
    at: f64,
    grid: Hsla,
    shade: Hsla,
    pointer: Hsla,
}

impl Plot {
    fn draw(self) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let mask = ContentMask { bounds };
                window.with_content_mask(Some(mask), |window| self.paint(bounds, window));
            },
        )
        .size_full()
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let Bounds { origin, size: room } = bounds;
        let across = |seconds: f64| {
            let part = (seconds - self.range.from) / self.range.length();
            origin.x + room.width * part.clamp(-1., 2.) as f32
        };
        let up = |value: f64| {
            let part = ((value - self.scale.low) / (self.scale.high - self.scale.low)) as f32;
            // Whole lines at the very edge stay in view.
            let part = if self.is_flipped { part } else { 1. - part };
            origin.y + px(1.) + (room.height - px(2.)) * part
        };
        let mut area = |(from, to): (f64, f64), colour| {
            let (left, right) = (across(from.min(to)), across(from.max(to)));
            let corner = point(left, origin.y);
            window.paint_quad(fill(
                Bounds::new(corner, size(right - left, room.height)),
                colour,
            ));
        };
        for lost in self.lost.iter() {
            area(*lost, self.shade);
        }
        if let Some(chosen) = self.chosen {
            area(chosen, self.shade);
        }
        for value in &self.scale.ticks {
            let line = Bounds::new(point(origin.x, up(*value)), size(room.width, px(1.)));
            window.paint_quad(fill(line, self.grid));
        }
        for time in self.times.iter() {
            let line = Bounds::new(point(across(*time), origin.y), size(px(1.), room.height));
            window.paint_quad(fill(line, self.grid));
        }
        let dots = f32::from(room.width * window.scale_factor()).ceil() as usize;
        let Stretch { from, to } = self.range;
        for (column, colour) in &self.lines {
            for line in self.log.trace(*column, self.part, from, to, dots) {
                if let [(seconds, value)] = line[..] {
                    let middle = point(across(seconds) - px(1.5), up(value) - px(1.5));
                    window.paint_quad(fill(Bounds::new(middle, size(px(3.), px(3.))), *colour));
                    continue;
                }
                let mut path = PathBuilder::stroke(px(1.5));
                for (index, (seconds, value)) in line.into_iter().enumerate() {
                    let at = point(across(seconds), up(value));
                    match index {
                        0 => path.move_to(at),
                        _ => path.line_to(at),
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, *colour);
                }
            }
        }
        if (from..=to).contains(&self.at) {
            let line = Bounds::new(point(across(self.at), origin.y), size(px(1.), room.height));
            window.paint_quad(fill(line, self.pointer));
        }
    }
}

fn line_colour(colour: usize, cx: &App) -> Hsla {
    let colours = match cx.theme().mode.is_dark() {
        true => DARK,
        false => LIGHT,
    };
    rgb(colours[colour % LINES]).into()
}

fn swatch(colour: Hsla) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(12.))
        .h(px(4.))
        .rounded_sm()
        .bg(colour)
}

impl Render for LogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let graphs = graphs(&self.shown);
        let room = window.viewport_size().width - SIDE_WIDTH - AXIS - GAP * 2.;
        let most = (f32::from(room) / 90.).max(2.) as usize;
        let ticks = time_ticks(self.range.from, self.range.to, most);
        let places: Rc<[f64]> = ticks.iter().map(|(at, _)| *at).collect();
        let bands: Vec<_> = (self.bands.iter())
            .map(|band| self.band(band, cx).into_any_element())
            .collect();
        let shown: Vec<_> = (graphs.iter().enumerate())
            .map(|(number, graph)| self.graph(number, graph, &places, cx).into_any_element())
            .collect();
        // They get higher in a large window, and scroll if there are many.
        let least = (SMALLEST_GRAPH + px(12.)) * graphs.len() as f32;
        let content = match shown.is_empty() {
            true => hint("Tick something on the left to see its graph.", cx).into_any_element(),
            false => div()
                .flex_1()
                .min_h_0()
                .child(
                    v_flex()
                        .size_full()
                        .min_h(least)
                        .py_2()
                        .gap_3()
                        .children(shown),
                )
                .overflow_y_scrollbar()
                .into_any_element(),
        };
        h_flex()
            .size_full()
            .items_start()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.press_key(event, cx)))
            .child(self.side(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .p(GAP)
                    .gap_2()
                    .children(self.notes(cx))
                    .child(self.header(cx))
                    .children(bands)
                    .child(content)
                    .child(self.times(&ticks, cx)),
            )
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Two flights with sensors, sticks and switches, all made up.
    pub fn made_up_log() -> String {
        let mut text = String::from(
            "Date,Time,RxBt(V),Curr(A),FM,Rud,Ele,Thr,Ail,SA,SB,LSW,CH1(us),CH2(us),CH3(us),CH4(us),\
             CH5(us),CH6(us),TxBat(V)\n",
        );
        for (start, lines) in [(0, 100), (30, 50)] {
            for line in 0..lines {
                let (minute, second) = (start + line / 60, line % 60);
                let (volts, amps) = (168 - line / 10, line % 20);
                let mode = if line < 30 { "ANGL" } else { "ACRO" };
                let (stick, switch) = (line * 5, if line < 50 { -1 } else { 1 });
                let channels = [
                    1000 + line,
                    1500,
                    1501 + line,
                    1502 + line,
                    1503 + line,
                    1504,
                ];
                let channels = channels.map(|channel| channel.to_string()).join(",");
                text += &format!(
                    "2026-12-27,10:{minute:02}:{second:02}.000,{}.{},{amps}.0,\"{mode}\",\
                     {stick},-{stick},{stick},0,{switch},{switch},0x0000000000000000,{channels},7.9\n",
                    volts / 10,
                    volts % 10,
                );
            }
        }
        text
    }

    fn column(log: &Log, name: &str) -> usize {
        let mut names = log.columns().iter();
        names.position(|column| column.name() == name).unwrap()
    }

    #[test]
    fn puts_each_unit_in_its_own_graph() {
        let log = Log::parse(made_up_log().as_bytes()).unwrap();
        let mut shown = Vec::new();
        for name in ["CH1", "RxBt", "CH2", "CH3", "TxBat", "CH4", "CH5", "SA"] {
            tick(&mut shown, &log, column(&log, name));
        }
        let names = |graph: &Graph| {
            let names = graph.lines.iter();
            let names = names.map(|(index, colour)| (log.columns()[*index].name(), *colour));
            names.collect::<Vec<_>>()
        };
        let all = graphs(&shown);
        assert_eq!(all.len(), 4);
        let channels = [("CH1", 0), ("CH2", 1), ("CH3", 2), ("CH4", 3)];
        assert_eq!(names(&all[0]), channels);
        assert_eq!(names(&all[1]), [("RxBt", 0), ("TxBat", 1)]);
        // There is no room for a fifth line.
        assert_eq!(names(&all[2]), [("CH5", 0)]);
        assert_eq!(all[3].axis, Axis::Positions);

        // The others keep their colours, and a new one takes the free one.
        tick(&mut shown, &log, column(&log, "CH2"));
        let left = [("CH1", 0), ("CH3", 2), ("CH4", 3)];
        assert_eq!(names(&graphs(&shown)[0]), left);
        tick(&mut shown, &log, column(&log, "CH6"));
        assert_eq!(names(&graphs(&shown)[0])[1], ("CH6", 1));
    }

    #[test]
    fn stays_inside_the_flight() {
        let whole = Stretch::whole(100.);
        let half = whole.zoom(20., 0.5, 100.);
        assert_eq!((half.from, half.to), (10., 60.));
        assert_eq!(half.zoom(20., 2., 100.), whole);
        assert_eq!(half.zoom(20., 9., 100.), whole);
        let moved = half.shift(70., 100.);
        assert_eq!((moved.from, moved.to), (50., 100.));
        let moved = half.shift(-70., 100.);
        assert_eq!((moved.from, moved.to), (0., 50.));
        assert_eq!(whole.zoom(20., 0., 100.).length(), SHORTEST);
        assert_eq!(half.show(30., 100.), half);
        assert_eq!(half.show(80., 100.).from, 50.);
        // One line only.
        let single = Stretch::whole(0.);
        assert_eq!(single.zoom(0., 0.5, 0.), single);
    }

    #[test]
    fn folds_what_never_changes() {
        let log = Log::parse(made_up_log().as_bytes()).unwrap();
        let folded = rows(&log, false);
        assert_eq!(folded[0], Row::Title("Telemetry"));
        // Ail, CH2, CH6 and the radio's battery.
        assert_eq!(folded.last(), Some(&Row::Fold(4)));
        assert_eq!(rows(&log, true).len(), folded.len() + 4);
    }
}
