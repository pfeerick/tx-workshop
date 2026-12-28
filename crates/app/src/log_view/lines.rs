// SPDX-License-Identifier: GPL-3.0-or-later

//! Which lines are shown, in which graph and in which colour.

use std::collections::BTreeMap;
use std::path::Path;
use std::{fs, io};

use gpui::SharedString;
use tx_workshop_logs::{Column, Kind, Log, Scale};

use super::colours::Paint;

/// What a line measures. Lines with the same one share their scale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Axis {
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
    pub fn is_flipped(&self) -> bool {
        *self == Axis::Positions
    }

    /// The scale for lines with these lowest and highest values.
    pub fn scale(&self, ends: Option<(f64, f64)>) -> Scale {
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
pub struct Shown {
    pub column: usize,
    pub axis: Axis,
    pub paint: Paint,
}

/// The lines with the same axis: their columns and colours.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub axis: Axis,
    pub lines: Vec<(usize, Paint)>,
}

/// How the person wants to see logs. The app remembers it for the next one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looks {
    /// A graph for each axis, and not one for all.
    pub is_split: bool,
    pub hides_axes: bool,
    /// The colours that the person chose, by the names of the columns.
    colours: BTreeMap<String, u32>,
}

impl Looks {
    pub fn read(file: &Path) -> Looks {
        let mut looks = Looks::default();
        for line in fs::read_to_string(file).unwrap_or_default().lines() {
            match line.split_once(' ') {
                None if line == "split" => looks.is_split = true,
                None if line == "no-axes" => looks.hides_axes = true,
                Some((colour, name)) => {
                    let colour = u32::from_str_radix(colour, 16).ok();
                    if let Some(colour) = colour.filter(|colour| *colour <= 0xFF_FFFF) {
                        looks.colours.insert(name.to_owned(), colour);
                    }
                }
                None => {}
            }
        }
        looks
    }

    pub fn write(&self, file: &Path) -> io::Result<()> {
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut text = String::new();
        if self.is_split {
            text += "split\n";
        }
        if self.hides_axes {
            text += "no-axes\n";
        }
        for (name, colour) in &self.colours {
            text += &format!("{colour:06x} {name}\n");
        }
        fs::write(file, text)
    }

    /// Shows a line, or doesn't show it any more. The others keep their colours.
    pub fn tick(&self, shown: &mut Vec<Shown>, log: &Log, column: usize) {
        if let Some(index) = shown.iter().position(|shown| shown.column == column) {
            shown.remove(index);
            return;
        }
        let its = &log.columns()[column];
        let paint = match self.colours.get(its.name()) {
            Some(colour) => Paint::Chosen(*colour),
            None => unlike_others(shown, column),
        };
        shown.push(Shown {
            column,
            axis: Axis::of(its),
            paint,
        });
        make_room(shown, column);
    }

    /// Gives a line a colour that the person chose.
    pub fn choose(&mut self, shown: &mut [Shown], log: &Log, column: usize, colour: u32) {
        let name = log.columns()[column].name();
        self.colours.insert(name.to_owned(), colour);
        for line in shown.iter_mut() {
            // Two sensors can have the same name.
            if log.columns()[line.column].name() == name {
                line.paint = Paint::Chosen(colour);
            }
        }
        make_room(shown, column);
    }

    /// Goes back to the app's own colours for the lines that are shown.
    pub fn forget(&mut self, shown: &mut [Shown], log: &Log) {
        for index in 0..shown.len() {
            if let Paint::Chosen(_) = shown[index].paint {
                let column = shown[index].column;
                self.colours.remove(log.columns()[column].name());
                shown[index].paint = unlike_others(shown, column);
            }
        }
    }

    /// In the order in which the person ticked the first line of each group: the
    /// groups of each graph.
    pub fn graphs(&self, shown: &[Shown]) -> Vec<Vec<Group>> {
        let mut groups: Vec<Group> = Vec::new();
        for Shown {
            column,
            axis,
            paint,
        } in shown
        {
            let line = (*column, *paint);
            match groups.iter_mut().find(|group| group.axis == *axis) {
                Some(group) => group.lines.push(line),
                None => groups.push(Group {
                    axis: axis.clone(),
                    lines: vec![line],
                }),
            }
        }
        match self.is_split {
            true => groups.into_iter().map(|group| vec![group]).collect(),
            false if groups.is_empty() => Vec::new(),
            false => vec![groups],
        }
    }
}

fn unlike_others(shown: &[Shown], column: usize) -> Paint {
    let others = shown.iter().filter(|other| other.column != column);
    Paint::unlike(&others.map(|other| other.paint).collect::<Vec<_>>())
}

/// Lines that look too much like one with a chosen colour get another one, unless
/// theirs is from the person too.
fn make_room(shown: &mut [Shown], column: usize) {
    let mut lines = shown.iter();
    let Some(paint) = lines
        .find(|line| line.column == column)
        .map(|line| line.paint)
    else {
        return;
    };
    for index in 0..shown.len() {
        let line = &shown[index];
        let is_own = matches!(line.paint, Paint::Own(_));
        if line.column != column && is_own && line.paint.is_like(paint) {
            shown[index].paint = unlike_others(shown, line.column);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log_view::tests::{column, made_up_log};

    #[test]
    fn puts_all_lines_in_one_graph_or_splits_them() {
        let log = Log::parse(made_up_log().as_bytes()).unwrap();
        let mut looks = Looks::default();
        let mut shown = Vec::new();
        assert!(looks.graphs(&shown).is_empty());
        for name in ["CH1", "RxBt", "CH2", "CH3", "TxBat", "CH4", "CH5", "SA"] {
            looks.tick(&mut shown, &log, column(&log, name));
        }
        let own = |number| Paint::Own(number);
        let names = |group: &Group| {
            let lines = group.lines.iter();
            let names = lines.map(|(index, paint)| (log.columns()[*index].name(), *paint));
            names.collect::<Vec<_>>()
        };
        let one = looks.graphs(&shown);
        assert_eq!((one.len(), one[0].len()), (1, 3));
        let channels = [("CH1", 0), ("CH2", 2), ("CH3", 3), ("CH4", 5), ("CH5", 6)];
        assert_eq!(names(&one[0][0]), channels.map(|(name, n)| (name, own(n))));
        assert_eq!(names(&one[0][1]), [("RxBt", own(1)), ("TxBat", own(4))]);
        assert_eq!(one[0][2].axis, Axis::Positions);
        looks.is_split = true;
        assert_eq!(
            looks.graphs(&shown),
            one[0].iter().map(|g| vec![g.clone()]).collect::<Vec<_>>()
        );

        // The others keep their colours, and a new one takes the free one.
        looks.tick(&mut shown, &log, column(&log, "CH2"));
        looks.tick(&mut shown, &log, column(&log, "CH6"));
        let now = names(&looks.graphs(&shown)[0][0]);
        assert_eq!(now.last(), Some(&("CH6", own(2))));
        assert_eq!(now[1], ("CH3", own(3)));
    }

    #[test]
    fn remembers_chosen_colours() {
        let log = Log::parse(made_up_log().as_bytes()).unwrap();
        let (one, other) = (column(&log, "CH1"), column(&log, "RxBt"));
        let mut looks = Looks {
            hides_axes: true,
            ..Looks::default()
        };
        let mut shown = Vec::new();
        looks.tick(&mut shown, &log, one);
        looks.tick(&mut shown, &log, other);
        // The first line has this one, and gets another.
        looks.choose(&mut shown, &log, other, 0x25_7de0);
        assert_eq!(shown[1].paint, Paint::Chosen(0x25_7de0));
        assert_eq!(shown[0].paint, Paint::Own(1));

        let folder = crate::session::tests::own_folder();
        let file = folder.join("some/logs.txt");
        looks.write(&file).unwrap();
        assert_eq!(Looks::read(&file), looks);
        fs::remove_dir_all(folder).unwrap();
        assert_eq!(Looks::read(&file), Looks::default());

        let mut again = Vec::new();
        looks.tick(&mut again, &log, one);
        looks.tick(&mut again, &log, other);
        assert_eq!(again, shown);
        looks.forget(&mut again, &log);
        assert_eq!(again[1].paint, Paint::Own(0));
        assert!(looks.colours.is_empty());
    }
}
