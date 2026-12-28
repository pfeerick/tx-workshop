// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads all logs in a folder, and compares them with a much simpler reader:
//!
//!     cargo run --release -p tx-workshop-logs --example check_logs -- FOLDER
//!
//! Logs can show where someone flew. So this prints only counts and what went
//! wrong, and never a name or a value from a file.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tx_workshop_logs::{Kind, Log, LogFile};

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args_os().nth(1);
    let folder = PathBuf::from(folder.ok_or("give the folder with the logs")?);
    // Only works for a folder on a card, or a copy of one.
    let card = folder.parent().map(LogFile::list);
    let listed = card.and_then(Result::ok).unwrap_or_default();
    let mut paths = Vec::new();
    for file in std::fs::read_dir(&folder)? {
        let path = file?.path();
        let is_hidden = |name: &std::ffi::OsStr| name.to_string_lossy().starts_with("._");
        let is_log = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        if is_log && path.is_file() && !path.file_name().is_some_and(is_hidden) {
            paths.push(path);
        }
    }
    paths.sort();

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut count = |what: String, number: usize| *counts.entry(what).or_default() += number;
    let mut slowest = Duration::ZERO;
    for path in &paths {
        let bytes = std::fs::read(path)?;
        let started = Instant::now();
        let log = match Log::parse(&bytes) {
            Ok(log) => log,
            Err(error) => {
                count(format!("not opened: {error}"), 1);
                continue;
            }
        };
        slowest = slowest.max(started.elapsed());
        count("opened".into(), 1);
        count("lines".into(), log.rows());
        count("flights or other parts".into(), log.parts().len());
        for note in log.notes() {
            let text = note
                .text
                .split_once(" on, ")
                .map_or(&*note.text, |(_, text)| text);
            count(format!("note: {text}"), 1);
        }
        for column in log.columns() {
            let kind = match column.kind() {
                Kind::LogicalSwitch(_) => "LogicalSwitch".to_owned(),
                Kind::Channel(_) => "Channel".to_owned(),
                kind => format!("{kind:?}"),
            };
            let changes = if column.is_constant() {
                "never change"
            } else {
                "change"
            };
            count(format!("columns of kind {kind} that {changes}"), 1);
            if !column.has_graph() {
                count("columns without a graph".into(), 1);
            }
        }
        for (what, number) in compare(&bytes, &log) {
            count(format!("compared: {what}"), number);
        }
        // Every part in a graph of 1000 pixels.
        let started = Instant::now();
        for part in 0..log.parts().len() {
            let end = log.parts()[part].seconds;
            for column in 0..log.columns().len() {
                let lines = log.trace(column, part, 0., end, 1000);
                count("points to draw".into(), lines.iter().map(Vec::len).sum());
            }
            count("times without telemetry".into(), log.lost(part).len());
        }
        slowest = slowest.max(started.elapsed());
        let listed = listed.iter().find(|file| file.path == *path);
        if let Some(file) = listed {
            count("in the card's list".into(), 1);
            // Its error would have the file's name.
            let times = file.times().map_err(|_| "a log can't be read")?;
            let clock = |row| log.clock(row);
            let (first, last) = (clock(0), clock(log.rows() - 1));
            if (first, last) != (times.map(|t| t.first), times.map(|t| t.last)) {
                count("whose times in the list differ".into(), 1);
            }
        }
    }
    println!("{} files", paths.len());
    for (what, number) in counts {
        println!("{number:>10} {what}");
    }
    println!("the slowest took {slowest:.1?}");
    Ok(())
}

/// Compares every number with the one at the same place in the file, for logs
/// whose lines all have as many values as headings.
fn compare(bytes: &[u8], log: &Log) -> Vec<(&'static str, usize)> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().map(|line| line.split(',').collect::<Vec<_>>());
    let headings = lines.next().unwrap_or_default();
    let lines: Vec<Vec<&str>> = lines.collect();
    if !log.notes().is_empty() || lines.iter().any(|line| line.len() != headings.len()) {
        return vec![("files left out, as their lines differ", 1)];
    }
    if lines.len() != log.rows() {
        return vec![("files with another number of lines", 1)];
    }
    let (mut same, mut different, mut lost) = (0, 0, 0);
    let dates = headings
        .iter()
        .position(|name| *name == "Time")
        .unwrap_or(0)
        + 1;
    let mut columns = log.columns().iter().peekable();
    for (index, heading) in headings.iter().enumerate().skip(dates) {
        if *heading == "LSW" {
            while let Some(column) =
                columns.next_if(|column| matches!(column.kind(), Kind::LogicalSwitch(_)))
            {
                let Kind::LogicalSwitch(number) = column.kind() else {
                    continue;
                };
                for (row, line) in lines.iter().enumerate() {
                    let word = line[index].trim_start_matches("0x");
                    let word = u64::from_str_radix(word, 16).unwrap_or(0);
                    match column.number(row) == Some((word >> (number - 1) & 1) as f64) {
                        true => same += 1,
                        false => different += 1,
                    }
                }
            }
            continue;
        }
        let Some(column) = columns.next() else {
            return vec![("files with too few columns", 1)];
        };
        for (row, line) in lines.iter().enumerate() {
            let expected: Option<f64> = line[index].parse().ok();
            let is_percent = matches!(column.kind(), Kind::Stick | Kind::Knob);
            let expected = expected.map(|value| match is_percent {
                true => value / 10.24,
                false => value,
            });
            match (column.number(row), expected) {
                (Some(a), Some(b)) if (a - b).abs() < 1e-9 => same += 1,
                (None, None) => same += 1,
                (None, Some(0.)) if log.is_lost(row) => lost += 1,
                _ => different += 1,
            }
        }
    }
    vec![
        ("same values", same),
        ("different values", different),
        ("zeros left out without telemetry", lost),
    ]
}
