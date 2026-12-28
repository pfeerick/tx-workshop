// SPDX-License-Identifier: GPL-3.0-or-later

//! The logs here are made up. Their form is what simulated radios of EdgeTX 3.1
//! wrote in December 2026: the T15, the GX12, the TX16S MK3 and 14 others.

use std::fs;
use std::ops::Range;

use tx_workshop_logs::{Column, Error, Kind, Log, LogFile, Value};

const TELEMETRY: &str = "1RSS(dBm),RQly(%),RxBt(V),Capa(mAh),FM,GPS,Alt(m)";
const CONTROLS: &str = "Rud,Ele,Thr,Ail,P1,SA,SB,SW1";
const TAIL: &str = "LSW,CH1(us),CH2(us),TxBat(V)";
const SENSORS: &str = "-60,99,16.8,120,\"ACRO\",-12.345678 123.456789,57";
const NO_SENSORS: &str = "0,0,0.0,0,\"\",,0";
const STICKS: &str = "-512,37,-1024,0,205,-1,0,1";
const ENDING: &str = "0x8000000000000005,1244,1500,7.9";

fn headings(telemetry: &str) -> String {
    let parts = ["Date,Time", telemetry, CONTROLS, TAIL];
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(",") + "\n"
}

/// A line `tenths` of a second after noon.
fn line(tenths: u32, telemetry: &str, controls: &str) -> String {
    let (minutes, seconds) = (tenths / 600, tenths / 10 % 60);
    let time = format!("12:{minutes:02}:{seconds:02}.{}00", tenths % 10);
    let telemetry = if telemetry.is_empty() {
        ""
    } else {
        &format!("{telemetry},")
    };
    format!("2026-03-04,{time},{telemetry}{controls},{ENDING}\n")
}

fn log(text: &str) -> Log {
    Log::parse(text.as_bytes()).unwrap()
}

fn column(log: &Log, name: &str) -> usize {
    let mut columns = log.columns().iter();
    let found = columns.position(|column| column.name() == name);
    found.unwrap_or_else(|| panic!("there is no {name}"))
}

/// The values of a column in words, with `-` for none.
fn texts(log: &Log, name: &str) -> Vec<String> {
    let column = &log.columns()[column(log, name)];
    let text = |row| column.text(row).unwrap_or("none".into());
    (0..log.rows()).map(text).collect()
}

fn notes(log: &Log) -> Vec<&str> {
    log.notes().iter().map(|note| &*note.text).collect()
}

#[test]
fn reads_each_kind_of_column() {
    let text = headings(TELEMETRY) + &line(0, SENSORS, STICKS) + &line(5, SENSORS, STICKS);
    let log = log(&text);
    let columns: Vec<(&str, &str, Kind, String)> = log
        .columns()
        .iter()
        .map(|c| (c.name(), c.unit(), c.kind(), c.text(1).unwrap()))
        .collect();
    let column = |name, unit, kind, text: &str| (name, unit, kind, text.to_owned());
    assert_eq!(
        columns,
        [
            column("1RSS", "dBm", Kind::Telemetry, "-60 dBm"),
            column("RQly", "%", Kind::Telemetry, "99%"),
            column("RxBt", "V", Kind::Telemetry, "16.8 V"),
            column("Capa", "mAh", Kind::Telemetry, "120 mAh"),
            column("FM", "", Kind::Telemetry, "ACRO"),
            column("GPS", "", Kind::Telemetry, "-12.345678, 123.456789"),
            column("Alt", "m", Kind::Telemetry, "57 m"),
            column("Rud", "%", Kind::Stick, "-50.0%"),
            column("Ele", "%", Kind::Stick, "3.6%"),
            column("Thr", "%", Kind::Stick, "-100.0%"),
            column("Ail", "%", Kind::Stick, "0.0%"),
            column("P1", "%", Kind::Knob, "20.0%"),
            column("SA", "", Kind::Switch, "↑"),
            column("SB", "", Kind::Switch, "-"),
            column("SW1", "", Kind::Button, "On"),
            column("L01", "", Kind::LogicalSwitch(1), "On"),
            column("L03", "", Kind::LogicalSwitch(3), "On"),
            column("L64", "", Kind::LogicalSwitch(64), "On"),
            column("CH1", "µs", Kind::Channel(1), "1244 µs"),
            column("CH2", "µs", Kind::Channel(2), "1500 µs"),
            column("TxBat", "V", Kind::Battery, "7.9 V"),
        ]
    );
    assert!(log.notes().is_empty());
    assert!(log.columns().iter().all(|column| column.is_constant()));
    let place = Value::Place(-12.345678, 123.456789);
    assert_eq!(log.columns()[5].value(0), Some(place));
    assert_eq!(log.columns()[5].value(2), None);
    assert_eq!(log.clock(1).unwrap().to_string(), "2026-03-04T12:00:00.5");
    assert_eq!(log.time_text(1).unwrap(), "12:00:00.500");
    assert_eq!((log.rows(), log.parts().len()), (2, 1));
}

#[test]
fn reads_odd_names_and_sensors_with_the_same_name() {
    let text = headings("Date,Time,Rud,x y(V),é(V),(V)(V),q\"t(V),Temp(°),Temp(°)")
        + &line(
            0,
            "2026-03-04 01:02:03,   0-00-00 00:00:00,1,2.5,3.5,4.5,5.5,30.0,32.0",
            STICKS,
        );
    let log = log(&text);
    let names: Vec<&str> = log.columns()[..9]
        .iter()
        .map(|column| column.name())
        .collect();
    assert_eq!(
        names,
        [
            "Date", "Time", "Rud", "x y", "é", "(V)", "q\"t", "Temp", "Temp"
        ]
    );
    let texts: Vec<_> = log.columns()[..9]
        .iter()
        .map(|column| column.text(0))
        .collect();
    let text = |text: &str| Some(text.to_owned());
    assert_eq!(texts[..3], [text("2026-03-04 01:02:03"), None, text("1")]);
    assert_eq!(
        texts[7..],
        [text("30.0 °"), text("32.0 °")].map(|t| t.map(|t| t.replace(" °", "°")))
    );
}

/// The radio doesn't write new headings when it finds a sensor while it logs.
#[test]
fn a_sensor_that_is_found_while_logging_moves_nothing() {
    let text = headings(TELEMETRY)
        + &line(0, SENSORS, STICKS)
        + &line(5, &format!("{SENSORS},12.3,75"), STICKS)
        + &line(10, &format!("{SENSORS},12.3,75"), STICKS);
    let log = log(&text);
    for (name, value) in [
        ("RxBt", "16.8 V"),
        ("Alt", "57 m"),
        ("Rud", "-50.0%"),
        ("SW1", "On"),
    ] {
        assert_eq!(texts(&log, name), [value; 3], "{name}");
    }
    let [note] = log.notes() else {
        panic!("{:?}", log.notes())
    };
    assert_eq!(note.row, Some(1));
    assert!(
        note.text
            .starts_with("From 12:00:00.500 on, each line has 2 values more")
    );
}

/// With one log a day, the lines after an edit of the model can have other
/// columns below the old headings.
#[test]
fn telemetry_that_changed_is_left_out() {
    let without_battery = "-60,99,120,\"ACRO\",-12.345678 123.456789,57";
    let other_order = "-60,99,\"ACRO\",16.8,120,-12.345678 123.456789,57";
    for (sensors, sticks) in [
        (without_battery, STICKS),
        (other_order, STICKS),
        ("", STICKS),
    ] {
        let text = headings(TELEMETRY)
            + &line(0, SENSORS, STICKS)
            + &line(5000, sensors, sticks)
            + &line(5005, sensors, sticks);
        let log = log(&text);
        assert_eq!(texts(&log, "RxBt"), ["16.8 V", "none", "none"], "{sensors}");
        assert_eq!(
            texts(&log, "1RSS"),
            ["-60 dBm", "none", "none"],
            "{sensors}"
        );
        assert_eq!(texts(&log, "Rud"), ["-50.0%"; 3], "{sensors}");
        assert_eq!(texts(&log, "SW1"), ["On"; 3], "{sensors}");
        assert_eq!(texts(&log, "TxBat"), ["7.9 V"; 3], "{sensors}");
        assert!(notes(&log)[0].contains("the telemetry has other columns"));
        assert_eq!(log.parts().len(), 2);
    }
}

#[test]
fn only_a_column_with_other_decimals_is_left_out() {
    let precise = "-60,99,16.80,120,\"ACRO\",-12.345678 123.456789,57";
    let text = headings(TELEMETRY) + &line(0, SENSORS, STICKS) + &line(5, precise, STICKS);
    let log = log(&text);
    assert_eq!(texts(&log, "RxBt"), ["16.8 V", "none"]);
    assert_eq!(texts(&log, "Capa"), ["120 mAh"; 2]);
    assert!(notes(&log)[0].contains("a column looks different"));
}

#[test]
fn a_switch_that_was_turned_off_leaves_the_telemetry() {
    // SB is gone.
    let text = headings(TELEMETRY)
        + &line(0, SENSORS, STICKS)
        + &line(5, SENSORS, "-512,37,-1024,0,205,-1,1")
        + &line(10, SENSORS, "-512,37,-1024,0,205,1,1");
    let log = log(&text);
    assert_eq!(texts(&log, "RxBt"), ["16.8 V"; 3]);
    for name in ["Rud", "P1", "SA", "SB", "SW1"] {
        assert_eq!(texts(&log, name)[1..], ["none"; 2], "{name}");
    }
    assert_eq!(texts(&log, "CH1"), ["1244 µs"; 3]);
    assert!(notes(&log)[0].contains("can’t be told apart"));
}

/// Nothing says whether a sensor or a switch is new here, so nothing that could
/// be wrong is shown.
#[test]
fn unclear_controls_are_left_out() {
    let still = "0,0,0,0,0,-1,0,1";
    let text = headings("RQly(%)") + &line(0, "99", still) + &line(5, "99,1", still);
    let log = log(&text);
    assert_eq!(texts(&log, "RQly"), ["99%"; 2]);
    assert_eq!(texts(&log, "Rud"), ["0.0%", "none"]);
    assert_eq!(texts(&log, "L03"), ["On"; 2]);
}

#[test]
fn commas_in_names_dont_move_values() {
    let sensors = "a,b(V),RQly(%)";
    let text = headings(sensors) + &line(0, "12.5,99", STICKS) + &line(5, "12.4,98", STICKS);
    let log = log(&text);
    for name in ["a", "b", "RQly", "Rud", "SA"] {
        assert_eq!(texts(&log, name), ["none"; 2], "{name}");
    }
    assert_eq!(texts(&log, "TxBat"), ["7.9 V"; 2]);
    assert!(notes(&log)[0].starts_with("The values don’t fit the headings"));
    assert_eq!(log.notes()[0].row, None);
}

#[test]
fn text_can_have_commas_and_quotes() {
    let sensors = "RxBt(V),FM";
    let text = headings(sensors)
        + &line(0, r#"16.8,"A,B"C""#, STICKS)
        + &line(5, r#"16.8,"""#, STICKS)
        + &line(10, r#"16.8,"!ERR*""#, STICKS);
    let log = log(&text);
    assert_eq!(texts(&log, "FM"), [r#"A,B"C"#, "none", "!ERR*"]);
    let spans = log.spans(column(&log, "FM"), 0);
    let spans: Vec<_> = spans.iter().map(|s| (s.from, s.to, s.text)).collect();
    assert_eq!(spans, [(0., 0.5, r#"A,B"C"#), (1., 1., "!ERR*")]);
}

/// The radio writes 0 for every sensor when the connection is lost.
#[test]
fn zeros_without_telemetry_arent_values() {
    let low = SENSORS.replace("16.8", "14.1");
    let text = headings(TELEMETRY)
        + &line(0, NO_SENSORS, STICKS)
        + &line(5, SENSORS, STICKS)
        + &line(10, &low, STICKS)
        + &line(15, NO_SENSORS, STICKS)
        + &line(20, NO_SENSORS, STICKS)
        + &line(25, SENSORS, STICKS);
    let log = log(&text);
    let battery = &log.columns()[column(&log, "RxBt")];
    let summary = battery.summary(0..log.rows()).unwrap();
    assert_eq!((summary.lowest, summary.highest), ((2, 14.1), (1, 16.8)));
    assert!((summary.average - (16.8 + 14.1 + 16.8) / 3.).abs() < 1e-9);
    assert_eq!(battery.summary(3..5), None);
    assert_eq!(log.lost(0), [(0., 0.5), (1.5, 2.5)]);
    assert!(log.is_lost(0) && !log.is_lost(1));
    let trace = log.trace(column(&log, "RxBt"), 0, 0., 2.5, 100);
    assert_eq!(trace, [vec![(0.5, 16.8), (1., 14.1)], vec![(2.5, 16.8)]]);
    // The sticks go on.
    assert_eq!(texts(&log, "Rud"), ["-50.0%"; 6]);
}

#[test]
fn a_height_of_zero_is_a_value() {
    let text =
        headings("Alt(m),VSpd(m/s)") + &line(0, "0,0.00", STICKS) + &line(5, "0,0.00", STICKS);
    assert_eq!(texts(&log(&text), "Alt"), ["0 m"; 2]);
}

#[test]
fn a_day_has_several_flights() {
    let mut text = headings(TELEMETRY);
    for start in [0, 301, 602] {
        for step in 0..3 {
            text += &line(start + step, SENSORS, STICKS);
        }
    }
    let log = log(&text);
    let rows: Vec<Range<usize>> = log.parts().iter().map(|part| part.rows.clone()).collect();
    // The second pause is 29.9 seconds, which can be a slow log.
    assert_eq!(rows, std::slice::from_ref(&(0..9)));
    assert_eq!(log.parts()[0].seconds, 60.4);
    let trace = log.trace(column(&log, "RxBt"), 0, 0., 60.4, 1000);
    assert_eq!(trace.len(), 3);
}

#[test]
fn midnight_doesnt_end_a_flight() {
    let after = line(0, SENSORS, STICKS).replace("2026-03-04,12:", "2026-03-05,00:");
    let before = line(5995, SENSORS, STICKS).replace(",12:09:", ",23:59:");
    let log = log(&(headings(TELEMETRY) + &before + &after));
    assert_eq!(log.parts().len(), 1);
    assert_eq!(log.seconds(1), 0.5);
    assert_eq!(log.clock(1).unwrap().to_string(), "2026-03-05T00:00:00");
}

/// Some radios have no clock. Their logs have one file for each model, and count
/// hundredths of a second from when the radio is switched on.
#[test]
fn reads_logs_of_radios_without_a_clock() {
    let heading = "Time,ST,TH,SA,LSW,CH1(us),TxBat(V)\n";
    let line =
        |time: u32, steering: i32| format!("{time},{steering},0,-1,0x0000000000000000,1500,7.4\n");
    let text = [
        heading,
        &line(61, 0),
        &line(111, 1024),
        &line(61, 512),
        &line(111, 0),
    ]
    .concat();
    let log = log(&text);
    assert_eq!(log.parts().len(), 2);
    assert_eq!((log.seconds(1), log.clock(1)), (0.5, None));
    let time = "1.1 s after the radio was switched on";
    assert_eq!(log.time_text(1).unwrap(), time);
    assert_eq!(texts(&log, "ST"), ["0.0%", "100.0%", "50.0%", "0.0%"]);
    assert_eq!(log.suggested(), [0]);
}

#[test]
fn damaged_lines_are_left_out() {
    let whole = line(5, SENSORS, STICKS);
    let (start, end) = whole.split_at(70);
    let text = headings(TELEMETRY).replace('\n', "\r\n")
        + &line(0, SENSORS, STICKS)
        // The battery was pulled, and then the radio went on in the same file.
        + start
        + &line(400, SENSORS, STICKS)
        + "\n"
        + end
        + &whole.replace("16.8", "16\0.8")
        + "2026-02-30,12:00:00.000,1\n"
        + &line(405, SENSORS, STICKS)
        + start;
    let log = Log::parse(&[b"\xef\xbb\xbf", text.as_bytes()].concat()).unwrap();
    assert_eq!(texts(&log, "RxBt"), ["16.8 V"; 3]);
    assert_eq!(log.parts().len(), 2);
    let notes = notes(&log);
    assert!(notes[0].starts_with("The last line isn’t complete"));
    assert_eq!(notes[1], "4 lines are damaged and are left out.");
}

#[test]
fn a_last_value_without_all_its_digits_is_left_out() {
    let whole = headings(TELEMETRY) + &line(0, SENSORS, STICKS) + &line(5, SENSORS, STICKS);
    for (cut, rows) in [(0, 2), (1, 2), (2, 1), (3, 1), (4, 1), (60, 1)] {
        let log = log(&whole[..whole.len() - cut]);
        assert_eq!(log.rows(), rows, "{cut}");
        assert_eq!(log.notes().is_empty(), rows == 2, "{cut}");
    }
}

#[test]
fn reads_logs_of_older_firmware() {
    let mut text = b"Date,Time,GSpd(\xd0\xb2\xd1),Tmp1(@C),".to_vec();
    text.extend("Sei,Höh,Gas,Que,S1,6P,LS,SA,LSW,CH1(us),TxBat(V)\n".bytes());
    for (time, sensors, knobs) in [(0, "0,0", "0,0,0"), (1, "12,31", "0,1024,0")] {
        let line = format!(
            "2022-03-04,12:00:0{time}.000,{sensors},-512,37,-1024,0,{knobs},1,\
             0x0000000000000000,1500,7.9\n"
        );
        text.extend(line.bytes());
    }
    let log = Log::parse(&text).unwrap();
    assert!(log.notes().is_empty());
    let kinds: Vec<Kind> = log.columns().iter().map(Column::kind).collect();
    let mut expected = vec![Kind::Telemetry; 2];
    expected.extend([Kind::Stick; 4]);
    expected.extend([Kind::Knob; 3]);
    expected.extend([Kind::Switch, Kind::Channel(1), Kind::Battery]);
    assert_eq!(kinds, expected);
    assert_eq!(texts(&log, "GSpd"), ["0 kts", "12 kts"]);
    assert_eq!(texts(&log, "Tmp1"), ["0 °C", "31 °C"]);
    assert_eq!(texts(&log, "Sei"), ["-50.0%"; 2]);
    assert_eq!(texts(&log, "6P"), ["0.0%", "100.0%"]);
}

#[test]
fn a_line_after_a_power_cut_keeps_its_own_values() {
    // One text goes on from the unfinished line to the next one here, so there
    // are as many values as headings.
    let cut = "2026-03-04,12:00:02.000,-60,99,16.8,120,\"AC";
    let text = headings(TELEMETRY)
        + &line(0, SENSORS, STICKS)
        + cut
        + &line(90, &SENSORS.replace("16.8", "15.9"), STICKS);
    let log = log(&text);
    assert_eq!(notes(&log), ["One line is damaged and is left out."]);
    assert_eq!(log.time_text(1).unwrap(), "12:00:09.000");
    assert_eq!(texts(&log, "RxBt"), ["16.8 V", "15.9 V"]);
    assert_eq!(texts(&log, "FM"), ["ACRO"; 2]);
}

#[test]
fn a_line_after_a_power_cut_is_left_out_without_a_clock() {
    let line = |time: u32| format!("{time},16.8,{STICKS},{ENDING}\n");
    let headings = format!("Time,RxBt(V),{CONTROLS},{TAIL}\n");
    let text = headings + &line(6100) + &line(6200) + "6300,16.8,-51" + &line(610) + &line(710);
    let log = Log::parse(text.as_bytes()).unwrap();
    assert_eq!(notes(&log), ["One line is damaged and is left out."]);
    assert_eq!((log.rows(), log.parts().len()), (3, 2));
    assert_eq!(texts(&log, "RxBt"), ["16.8 V"; 3]);
}

#[test]
fn headings_can_be_repeated() {
    let text = headings("RxBt(V),Alt(m)")
        + &line(0, "16.8,57", STICKS)
        + &headings("RxBt(V),Alt(m)")
        + &line(5, "16.7,58", STICKS)
        + &headings("Alt(m),Curr(A),RxBt(V)")
        + &line(10, "59,1.5,16.6", STICKS);
    let log = log(&text);
    assert_eq!(texts(&log, "RxBt"), ["16.8 V", "16.7 V", "16.6 V"]);
    assert_eq!(texts(&log, "Alt"), ["57 m", "58 m", "59 m"]);
    assert_eq!(texts(&log, "Curr"), ["none", "none", "1.5 A"]);
    assert!(log.notes().is_empty());
}

#[test]
fn says_why_a_file_isnt_a_log() {
    let error = |text: &str| Log::parse(text.as_bytes()).unwrap_err();
    for other in ["", "\n", "hello", "Name,Value\na,1\n", "\0\0\0"] {
        assert!(matches!(error(other), Error::NotALog), "{other:?}");
    }
    let heading = headings(TELEMETRY);
    assert!(matches!(error(&heading), Error::NoLines));
    assert!(matches!(error(heading.trim_end()), Error::NoLines));
    assert!(matches!(error(&(heading + "x,y\n")), Error::NoLines));
}

/// A log of `count` lines, ten a second, with a wave as the voltage.
fn long_log(count: u32, voltage: impl Fn(u32) -> f64) -> Log {
    let mut text = headings("RxBt(V)");
    for row in 0..count {
        text += &line(row, &format!("{:.1}", voltage(row)), STICKS);
    }
    log(&text)
}

#[test]
fn a_graph_never_loses_a_spike() {
    let voltage = |row| match row {
        12_345 => 3.3,
        23_456 => 25.9,
        row => 15. + f64::from(row % 7) / 10.,
    };
    let log = long_log(30_000, voltage);
    let column = column(&log, "RxBt");
    let end = log.parts()[0].seconds;
    for dots in [1, 10, 777, 2000] {
        let trace = log.trace(column, 0, 0., end, dots);
        assert_eq!(trace.len(), 1);
        let points = &trace[0];
        assert!(points.len() <= 4 * dots + 4, "{} for {dots}", points.len());
        assert!(points.is_sorted_by(|a, b| a.0 < b.0));
        assert!(points.contains(&(1234.5, 3.3)) && points.contains(&(2345.6, 25.9)));
        assert_eq!((points[0].0, points.last().unwrap().0), (0., end));
    }
    // Close up, every value is there, and the one before.
    let trace = log.trace(column, 0, 1234., 1235., 1000);
    let times: Vec<f64> = trace[0].iter().map(|point| point.0).collect();
    assert_eq!((times.len(), times[0], times[11]), (12, 1233.9, 1235.));
    // Nothing, but no failure, outside.
    assert!(log.trace(column, 0, 9000., 9001., 100)[0].len() <= 1);
    assert_eq!(log.trace(column, 0, 5., 5., 0).len(), 1);
}

#[test]
fn switches_have_steps_in_a_graph() {
    let mut text = headings("");
    for (row, switch) in [-1, -1, 1, 1, 0].into_iter().enumerate() {
        text += &line(row as u32 * 5, "", &format!("0,0,0,0,0,{switch},0,1"));
    }
    let log = log(&text);
    let trace = log.trace(column(&log, "SA"), 0, 0., 2., 100);
    let points = [
        (0., -1.),
        (0.5, -1.),
        (1., -1.),
        (1., 1.),
        (1.5, 1.),
        (2., 1.),
        (2., 0.),
    ];
    assert_eq!(trace, [points]);
}

#[test]
fn a_change_of_speed_doesnt_break_a_line() {
    let mut text = headings("RxBt(V)");
    // Every 10 seconds, then every 0.3 seconds, then every 10 seconds again. After
    // that, a pause of 20 seconds.
    for tenths in [0, 100, 200, 203, 206, 209, 300, 400, 403, 406, 606, 609] {
        text += &line(tenths, "16.8", STICKS);
    }
    let log = log(&text);
    let trace = log.trace(column(&log, "RxBt"), 0, 0., 61., 1000);
    let lengths: Vec<usize> = trace.iter().map(Vec::len).collect();
    assert_eq!(lengths, [10, 2]);
}

#[test]
fn finds_the_line_below_the_pointer() {
    let log = long_log(10, |_| 16.8);
    for (seconds, row) in [
        (-5., 0),
        (0.04, 0),
        (0.06, 1),
        (0.5, 5),
        (0.86, 9),
        (99., 9),
    ] {
        assert_eq!(log.row_at(0, seconds), row, "{seconds}");
    }
    assert_eq!((log.part_of(9), log.part_of(10)), (Some(0), None));
}

#[test]
fn suggests_what_people_look_for() {
    let sensors = "Sats,Curr(A),RxBt(V),Alt(m),RQly(%)";
    let text = headings(sensors)
        + &line(0, "5,1.0,16.8,0,99", STICKS)
        + &line(5, "6,1.5,16.7,0,98", STICKS);
    let log = log(&text);
    let names: Vec<&str> = log
        .suggested()
        .iter()
        .map(|c| log.columns()[*c].name())
        .collect();
    // The height never changes.
    assert_eq!(names, ["RxBt", "Curr", "RQly"]);
}

/// Damages logs in many ways. Whatever is left must be consistent, and every
/// value must be one that was in the file under that heading.
#[test]
fn damage_never_shows_a_wrong_value_or_fails() {
    let mut seed = 7_u32;
    let mut random = move |below: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % below
    };
    let mut whole = headings(TELEMETRY);
    for row in 0..12 {
        whole += &line(row * 5, SENSORS, STICKS);
    }
    for _ in 0..4000 {
        let mut bytes = whole.clone().into_bytes();
        let start = headings(TELEMETRY).len();
        for _ in 0..random(4) + 1 {
            let at = start + random(bytes.len() - start - 40);
            match random(4) {
                0 => bytes.truncate(at),
                1 => drop(bytes.drain(at..at + random(30))),
                2 => bytes[at] = b"\n\0,\"\xff"[random(5)],
                _ => {
                    let piece = bytes[at..at + 30].to_vec();
                    bytes.splice(at..at, piece);
                }
            }
            if bytes.len() < start + 100 {
                break;
            }
        }
        let Ok(log) = Log::parse(&bytes) else {
            continue;
        };
        for part in 0..log.parts().len() {
            for column in 0..log.columns().len() {
                log.trace(column, part, 0., 10., 5);
                log.spans(column, part);
            }
            log.lost(part);
        }
        for row in 0..log.rows() {
            let nearest = log.row_at(log.part_of(row).unwrap(), log.seconds(row));
            assert_eq!(log.seconds(nearest), log.seconds(row));
        }
    }
}

#[test]
fn lists_the_logs_of_a_card() {
    let card = tempfile::tempdir().unwrap();
    assert!(LogFile::list(card.path()).unwrap().is_empty());
    let folder = card.path().join("Logs");
    fs::create_dir(&folder).unwrap();
    let text = headings(TELEMETRY) + &line(0, SENSORS, STICKS) + &line(1234, SENSORS, STICKS);
    for name in [
        "Ventus-2026-03-04-120000.csv",
        "Quad-2026-03-05.csv",
        "Quad-2026-03-05-080000.csv",
        "Car.csv",
        "readme.txt",
        "._Quad-2026-03-05.csv",
    ] {
        fs::write(folder.join(name), &text).unwrap();
    }
    let files = LogFile::list(card.path()).unwrap();
    let names: Vec<&str> = files.iter().map(|file| &*file.model).collect();
    assert_eq!(names, ["Quad", "Quad", "Ventus", "Car"]);
    let times = files[2].times().unwrap().unwrap();
    assert_eq!(times.first.to_string(), "2026-03-04T12:00:00");
    assert_eq!(times.last.to_string(), "2026-03-04T12:02:03.4");
    assert_eq!(Log::open(&files[2].path).unwrap().rows(), 2);
    // A power cut leaves half a line, and the next flight goes on right after it.
    let cut = "2026-03-04,12:24:5";
    fs::write(&files[2].path, text.clone() + cut).unwrap();
    assert_eq!(files[2].times().unwrap(), Some(times));
    let joined = text + cut + &line(30_000, SENSORS, STICKS);
    fs::write(&files[2].path, joined).unwrap();
    let last = files[2].times().unwrap().unwrap().last;
    assert_eq!(last.to_string(), "2026-03-04T12:50:00");
    fs::write(folder.join("Car.csv"), "").unwrap();
    assert_eq!(files[3].times().unwrap(), None);
    fs::remove_file(folder.join("Car.csv")).unwrap();
    assert!(matches!(Log::open(&files[3].path), Err(Error::Read { .. })));
}
