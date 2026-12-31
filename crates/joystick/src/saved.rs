// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write;
use std::path::Path;
use std::{fs, io};

use tx_workshop_simulator::{Analog, Controls, Switch, TrimButton};

use crate::assignments::{Assignments, AxisControl, AxisUse, ButtonControl, Ends};
use crate::joystick::{Axis, Button, Joystick};

/// How the person set up each joystick, for each type of radio. The app keeps
/// it in a text file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedAssignments {
    /// The last one changed is the first.
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    joystick: String,
    /// The radio's name in its settings, such as `t15`.
    board: String,
    assignments: Assignments,
}

impl SavedAssignments {
    /// How a joystick was set up for a type of radio. If it was only set up for
    /// another type, this is the same, without what this radio doesn't have.
    /// `None` if it wasn't set up at all, see [`Assignments::usual`].
    ///
    /// `buttons` is how many buttons a model can set up on this radio.
    pub fn get(
        &self,
        joystick: &Joystick,
        board: &str,
        controls: &Controls,
        buttons: u8,
    ) -> Option<Assignments> {
        let mut own = (self.entries.iter()).filter(|entry| entry.joystick == joystick.id);
        let same = own.clone().find(|entry| entry.board == board);
        let entry = same.or_else(|| own.next())?;
        Some(entry.assignments.clone().for_radio(controls, buttons))
    }

    pub fn set(&mut self, joystick: &Joystick, board: &str, assignments: Assignments) {
        self.forget(joystick, board);
        let entry = Entry {
            joystick: joystick.id.clone(),
            board: board.to_owned(),
            assignments,
        };
        self.entries.insert(0, entry);
    }

    /// Forgets how a joystick was set up for a type of radio.
    pub fn forget(&mut self, joystick: &Joystick, board: &str) {
        (self.entries).retain(|entry| (&*entry.joystick, &*entry.board) != (&*joystick.id, board));
    }

    /// Reads what [`save`](Self::save) wrote. What is missing or unreadable is
    /// left out.
    pub fn load(file: &Path) -> Self {
        let text = fs::read(file).unwrap_or_default();
        let mut entries: Vec<Entry> = Vec::new();
        for line in String::from_utf8_lossy(&text).lines() {
            let words: Vec<_> = line.split_whitespace().collect();
            match words[..] {
                ["joystick", joystick, "radio", board] => entries.push(Entry {
                    joystick: joystick.to_owned(),
                    board: board.to_owned(),
                    assignments: Assignments::default(),
                }),
                // Whatever follows would belong to another entry.
                ["joystick", ..] => entries.push(Entry {
                    joystick: String::new(),
                    board: String::new(),
                    assignments: Assignments::default(),
                }),
                _ => {
                    if let Some(entry) = entries.last_mut() {
                        read_line(&words, &mut entry.assignments);
                    }
                }
            }
        }
        entries.retain(|entry| !entry.joystick.is_empty());
        Self { entries }
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut text = String::new();
        for entry in &self.entries {
            write_entry(entry, &mut text).expect("a text has room");
        }
        fs::write(file, text)
    }
}

fn write_entry(entry: &Entry, text: &mut String) -> std::fmt::Result {
    writeln!(text, "joystick {} radio {}", entry.joystick, entry.board)?;
    for (axis, usage) in &entry.assignments.axes {
        let control = usage.control.map_or("none".to_owned(), axis_control_word);
        let way = match usage.is_reversed {
            true => "reversed",
            false => "normal",
        };
        let Ends {
            lowest,
            centre,
            highest,
        } = usage.ends;
        let axis = axis.word();
        writeln!(
            text,
            "axis {axis} {control} {way} {lowest} {centre} {highest}"
        )?;
    }
    for (button, control) in &entry.assignments.buttons {
        let (button, control) = (button.word(), button_control_words(*control));
        writeln!(text, "button {button} {control}")?;
    }
    Ok(())
}

/// Leaves out a line that makes no sense.
fn read_line(words: &[&str], assignments: &mut Assignments) -> Option<()> {
    match words {
        ["axis", axis, control, way, lowest, centre, highest] => {
            let usage = AxisUse {
                control: match *control {
                    "none" => None,
                    control => Some(read_axis_control(control)?),
                },
                is_reversed: *way == "reversed",
                ends: Ends {
                    lowest: lowest.parse().ok()?,
                    centre: centre.parse().ok()?,
                    highest: highest.parse().ok()?,
                },
            };
            assignments.set_axis(Axis::parse(axis)?, usage);
        }
        ["button", button, control @ ..] => {
            let control = read_button_control(control)?;
            assignments.set_button(Button::parse(button)?, Some(control));
        }
        _ => {}
    }
    Some(())
}

const STICKS: [(&str, Analog); 6] = [
    ("left-stick-across", Analog::LeftStickAcross),
    ("left-stick-up", Analog::LeftStickUp),
    ("right-stick-up", Analog::RightStickUp),
    ("right-stick-across", Analog::RightStickAcross),
    ("wheel", Analog::Steering),
    ("trigger", Analog::Trigger),
];

fn axis_control_word(control: AxisControl) -> String {
    match control {
        AxisControl::Analog(Analog::Knob(number)) => format!("knob{number}"),
        AxisControl::Analog(stick) => {
            let mut sticks = STICKS.iter();
            let word = sticks.find_map(|(word, other)| (*other == stick).then_some(*word));
            word.unwrap_or("none").to_owned()
        }
        AxisControl::Switch(Switch(number)) => format!("switch{number}"),
    }
}

fn read_axis_control(word: &str) -> Option<AxisControl> {
    let mut sticks = STICKS.iter();
    if let Some((_, stick)) = sticks.find(|(other, _)| *other == word) {
        return Some(AxisControl::Analog(*stick));
    }
    if let Some(number) = word.strip_prefix("knob") {
        return Some(AxisControl::Analog(Analog::Knob(number.parse().ok()?)));
    }
    Some(AxisControl::Switch(read_switch(word)?))
}

fn read_switch(word: &str) -> Option<Switch> {
    Some(Switch(word.strip_prefix("switch")?.parse().ok()?))
}

fn button_control_words(control: ButtonControl) -> String {
    match control {
        ButtonControl::Hold(Switch(number)) => format!("switch{number} hold"),
        ButtonControl::Step(Switch(number)) => format!("switch{number} step"),
        ButtonControl::Button(number) => format!("button{number}"),
        ButtonControl::Trim(TrimButton { trim, up }) => {
            format!("trim{trim} {}", if up { "up" } else { "down" })
        }
    }
}

fn read_button_control(words: &[&str]) -> Option<ButtonControl> {
    let trim = |word: &str| word.strip_prefix("trim")?.parse().ok();
    Some(match words {
        [switch, "hold"] => ButtonControl::Hold(read_switch(switch)?),
        [switch, "step"] => ButtonControl::Step(read_switch(switch)?),
        [button] => ButtonControl::Button(button.strip_prefix("button")?.parse().ok()?),
        [word, way @ ("up" | "down")] => ButtonControl::Trim(TrimButton {
            trim: trim(word)?,
            up: *way == "up",
        }),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::joystick::{AxisKind, Direction, JoystickKind, number_axes};

    fn joystick(id: &str) -> Joystick {
        Joystick {
            id: id.into(),
            name: "Test".into(),
            kind: JoystickKind::Other,
            axes: number_axes([AxisKind::X; 9]),
            buttons: Vec::new(),
            hidden_axes: 0,
        }
    }

    /// Something of everything.
    fn assignments() -> Assignments {
        let mut assignments = Assignments::default();
        let sticks = STICKS.map(|(_, stick)| AxisControl::Analog(stick));
        let others = [
            AxisControl::Analog(Analog::Knob(1)),
            AxisControl::Switch(Switch(4)),
        ];
        let controls = sticks.into_iter().chain(others).map(Some);
        let axes = joystick("").axes.into_iter();
        for (axis, control) in axes.zip(controls.chain([None])) {
            let ends = Ends {
                lowest: -1000 + i16::from(axis.copy),
                centre: -3,
                highest: 990,
            };
            let usage = AxisUse {
                control,
                is_reversed: axis.copy % 2 == 1,
                ends,
            };
            assignments.set_axis(axis, usage);
        }
        let controls = [
            ButtonControl::Hold(Switch(4)),
            ButtonControl::Step(Switch(5)),
            ButtonControl::Button(5),
            ButtonControl::Trim(TrimButton { trim: 3, up: true }),
            ButtonControl::Trim(TrimButton { trim: 5, up: false }),
        ];
        for (number, control) in (1..).zip(controls) {
            assignments.set_button(Button::Number(number), Some(control));
        }
        let hat = Button::Hat(0, Direction::Left);
        assignments.set_button(hat, Some(ButtonControl::Button(0)));
        assignments
    }

    fn everything() -> Controls {
        Controls::new(2, 6).with_trims(8)
    }

    #[test]
    fn it_is_remembered() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("not there yet/joysticks.txt");
        let mut saved = SavedAssignments::load(&file);
        let [one, two] = ["1:2:a", "1:2:b"].map(joystick);
        assert_eq!(saved.get(&one, "t15", &everything(), 6), None);
        saved.set(&one, "t15", Assignments::default());
        saved.set(&two, "tx16s", assignments());
        saved.set(&one, "t15", assignments());
        saved.save(&file).unwrap();
        let read = SavedAssignments::load(&file);
        assert_eq!(read, saved);
        assert_eq!(read.entries.len(), 2);

        saved.forget(&one, "t15");
        assert_eq!(saved.get(&one, "t15", &everything(), 6), None);
        assert!(saved.get(&two, "t15", &everything(), 6).is_some());
    }

    #[test]
    fn another_radio_starts_with_what_it_has_too() {
        let mut saved = SavedAssignments::default();
        let joystick = joystick("1:2");
        saved.set(&joystick, "large", assignments());
        let small = Controls::new(1, 5).with_trims(4);
        let copy = saved.get(&joystick, "small", &small, 0).unwrap();
        // Four sticks and a switch are left.
        let used = copy.axes.values().filter(|usage| usage.control.is_some());
        assert_eq!(used.count(), 5);
        assert_eq!(copy.axes.len(), 9);
        let buttons: Vec<_> = copy.buttons.keys().copied().collect();
        assert_eq!(buttons, [Button::Number(1), Button::Number(4)]);

        // The last one that was changed, but the radio's own comes first.
        saved.set(&joystick, "small", Assignments::default());
        let get = |board| saved.get(&joystick, board, &small, 0).unwrap();
        assert!(get("small").is_empty());
        assert!(get("other").is_empty());
        assert!(!get("large").is_empty());
    }

    #[test]
    fn a_damaged_file_does_no_harm() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("joysticks.txt");
        let text = "button 1 button1\n\
            joystick a radio t15\n\
            axis x/0 knob0 normal -1024 0 1024\n\
            axis y/0 knob900 normal -1024 0 1024\n\
            axis z/0 knob1 normal -1024 0\n\
            something new\n\
            button 1 trim0 sideways\n\
            button 2 switch1\n\
            button hat0/up trim1 up\n\
            joystick\n\
            button 3 button3\n\
            joystick b radio t15\n\
            button 4 button4\r\n";
        fs::write(&file, [text.as_bytes(), b"axis \xFF\n"].concat()).unwrap();
        let saved = SavedAssignments::load(&file);
        assert_eq!(saved.entries.len(), 2);
        let get = |id| saved.get(&joystick(id), "t15", &everything(), 6).unwrap();
        assert_eq!((get("a").axes.len(), get("a").buttons.len()), (1, 1));
        assert_eq!((get("b").axes.len(), get("b").buttons.len()), (0, 1));
    }
}
