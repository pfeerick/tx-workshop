// SPDX-License-Identifier: GPL-3.0-or-later

//! Checks a real module, for any radio that the app knows. Modules aren't part
//! of this repository. To run these, set `TX_WORKSHOP_MODULE` to the full path
//! of the module's file:
//!
//!     cargo test --release -p tx-workshop-simulator --test real_module -- --ignored
//!
//! The model comes from the module itself: a new radio's default one.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use tx_workshop_simulator::{
    Analog, Controls, Event, Firmware, Key, LiveVariable, Position, Screen, Simulator, Sound,
    StartOptions, Switch, TrimButton, WorkingCard,
};

const SA: Switch = Switch(0);

static FIRMWARE: LazyLock<Firmware> = LazyLock::new(|| {
    let path = std::env::var_os("TX_WORKSHOP_MODULE").expect("set TX_WORKSHOP_MODULE");
    Firmware::load_file(&PathBuf::from(path), None).unwrap()
});

fn start(card: &WorkingCard, controls: Controls) -> (Simulator, Receiver<Event>) {
    let options = StartOptions {
        card: card.path().to_owned(),
        startup_warnings: false,
        utc_offset_seconds: 0,
        controls,
    };
    Simulator::start(&FIRMWARE, options).unwrap()
}

fn model(card: &WorkingCard) -> PathBuf {
    let models = card.path().join("MODELS");
    // Radios without colour count from 0.
    let plain = models.join("model00.yml");
    match plain.is_file() {
        true => plain,
        false => models.join("model1.yml"),
    }
}

/// A card on which the radio has created its defaults.
fn new_card() -> WorkingCard {
    let card = WorkingCard::empty().unwrap();
    let (radio, _events) = start(&card, Controls::new(6, 10));
    wait_until("the first screen", || {
        assert!(radio.is_running(), "the module stopped working");
        radio.screen().is_some()
    });
    radio.stop().unwrap();
    assert!(card.path().join("RADIO/radio.yml").is_file());
    assert!(model(&card).is_file());
    card
}

fn wait_until(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits until the screen stops changing, and returns it.
fn settled(radio: &Simulator) -> Arc<Screen> {
    let mut last = None;
    let mut since = Instant::now();
    let deadline = since + Duration::from_secs(20);
    while last.is_none() || since.elapsed() < Duration::from_millis(500) {
        assert!(Instant::now() < deadline, "the screen never settled");
        let screen = radio.screen();
        if screen != last {
            last = screen;
            since = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    last.unwrap()
}

#[test]
#[ignore = "needs a real module"]
fn sticks_reach_the_channels_and_the_screen_has_the_right_size() {
    let card = new_card();
    let (radio, _events) = start(&card, Controls::new(6, 10));
    radio.set_analog(Analog::LeftStickAcross, 1024);
    radio.set_analog(Analog::LeftStickUp, 512);
    radio.set_analog(Analog::RightStickUp, -512);
    radio.set_analog(Analog::RightStickAcross, -1024);
    wait_until("the channels", || {
        let channels = radio.channels();
        channels.len() == 32 && channels[..4] == [1024, 512, -512, -1024]
    });
    let screen = settled(&radio);
    let settings = fs::read_to_string(card.path().join("RADIO/radio.yml")).unwrap();
    let size = match settings.contains("board: tx16smk3") {
        true => (800, 480),
        false => (480, 320),
    };
    assert_eq!((screen.width, screen.height), size);
    assert_eq!(screen.depth, 16);
    radio.stop().unwrap();
}

#[test]
#[ignore = "needs a real module"]
fn edited_mixes_arrive_after_a_stop_and_a_start() {
    let card = new_card();
    let mut controls = Controls::new(6, 10);
    controls.set_analog(Analog::LeftStickAcross, 1024);
    controls.set_switch(SA, Position::Down);
    let (radio, _events) = start(&card, controls);
    wait_until("the first mix", || radio.channels().first() == Some(&1024));

    let controls = radio.controls();
    radio.stop().unwrap();
    let mixes = "mixData: \r\n";
    let text = fs::read_to_string(model(&card)).unwrap();
    assert!(text.contains(mixes) && text.contains("weight: 100"));
    let added = " -\r\n   destCh: 7\r\n   srcRaw: \"SA\"\r\n   mltpx: ADD\r\n   weight: 100\r\n";
    let button = " -\r\n   destCh: 8\r\n   srcRaw: \"SW2\"\r\n   mltpx: ADD\r\n   weight: 100\r\n";
    let edited = text.replacen("weight: 100", "weight: 50", 1).replacen(
        mixes,
        &format!("{mixes}{added}{button}"),
        1,
    );
    fs::write(model(&card), edited).unwrap();

    let (radio, _events) = start(&card, controls);
    wait_until("the edited mixes", || {
        let channels = radio.channels();
        channels.len() == 32 && (channels[0], channels[7], channels[8]) == (512, 1024, -1024)
    });
    radio.set_switch(SA, Position::Up).unwrap();
    wait_until("the switch", || radio.channels()[7] == -1024);
    radio.set_button(1, true).unwrap();
    wait_until("the button", || radio.channels()[8] == 1024);
    wait_until("the button's light", || {
        radio.buttons() == [false, true, false, false, false, false]
    });
    // A new model has white lights, also on a radio with colours.
    let colours = (radio.live_values().buttons.iter())
        .map(|button| button.colour.unwrap())
        .collect::<Vec<_>>();
    assert_eq!(colours, [0, 0xFF_FFFF, 0, 0, 0, 0]);
    radio.set_button(1, false).unwrap();
    radio.stop().unwrap();
}

/// Flight mode 1 has no first trim, makes a switch of the second one's buttons,
/// uses the third of flight mode 0 and adds 5 to its fourth.
#[test]
#[ignore = "needs a real module"]
fn live_values_follow_the_flight_mode() {
    let card = new_card();
    let settings = fs::read_to_string(card.path().join("RADIO/radio.yml")).unwrap();
    // In another stick mode, the trims have other places in the model.
    assert!(settings.contains("stickMode: 0"));
    let text = fs::read_to_string(model(&card)).unwrap();
    let trims = [
        "mode: 31",
        "mode: 18",
        "mode: 0",
        "mode: 1\r\n            value: 5",
    ]
    .iter()
    .enumerate()
    .map(|(trim, use_of)| format!("         {trim}:\r\n            {use_of}\r\n"))
    .collect::<String>();
    // The second variable is 7 in flight mode 1, and the third is that of FM2.
    let variables = "         1:\r\n            val: 7\r\n         2:\r\n            val: 1026\r\n";
    let added = format!(
        "flightModeData: \r\n   1:\r\n      trim:\r\n{trims}      swtch: \"SA2\"\r\n      \
         gvars:\r\n{variables}   2:\r\n      gvars:\r\n         2:\r\n            val: 33\r\n\
         gvars: \r\n   0:\r\n      prec: 1\r\n      unit: 1\r\n\
         logicalSw: \r\n   1:\r\n      func: FUNC_AND\r\n      def: \"SA2,ON\"\r\n"
    );
    for key in ["flightModeData", "gvars", "logicalSw"] {
        assert!(!text.contains(key), "{key}");
    }
    fs::write(model(&card), text + &added).unwrap();

    let (radio, _events) = start(&card, Controls::new(6, 10).with_trims(4));
    let variable = |value, decimals, is_percentage| LiveVariable {
        value,
        decimals,
        is_percentage,
    };
    wait_until("the model", || {
        radio.live_values().global_variables.first() == Some(&variable(0, 1, true))
    });
    for (trim, value) in [(0, 20), (1, 30), (2, 40), (3, 50)] {
        radio.set_trim(trim, value).unwrap();
    }
    wait_until("the trims", || {
        radio.live_values().trims == [20, 30, 40, 50]
    });
    let live = radio.live_values();
    assert_eq!((live.flight_mode, live.trim_range), (Some(0), 128));
    assert_eq!((live.channels.len(), live.mixes.len()), (32, 32));
    assert_eq!(live.logical_switches, [false; 64]);
    assert_eq!(
        live.global_variables[..3],
        [
            variable(0, 1, true),
            variable(0, 0, false),
            variable(0, 0, false),
        ]
    );

    radio.set_switch(SA, Position::Down).unwrap();
    wait_until("the flight mode", || {
        radio.live_values().trims == [0, 0, 40, 55]
    });
    wait_until("the logical switch", || {
        radio.live_values().logical_switches[..3] == [false, true, false]
    });
    let live = radio.live_values();
    assert_eq!(live.flight_mode, Some(1));
    assert_eq!(
        live.global_variables[..3],
        [
            variable(0, 1, true),
            variable(7, 0, false),
            variable(33, 0, false),
        ]
    );
    // Each press moves its own trim, if the flight mode uses it.
    for (trim, after) in [
        (0, [0, 0, 40, 55]),
        (1, [0, 0, 40, 55]),
        (2, [0, 0, 42, 55]),
        (3, [0, 0, 42, 57]),
    ] {
        let button = TrimButton { trim, up: true };
        radio.set_trim_button(button, true).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        radio.set_trim_button(button, false).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(radio.live_values().trims, after, "trim {trim}");
    }
    radio.stop().unwrap();
}

/// Holds a trim button, as it repeats.
#[test]
#[ignore = "needs a real module"]
fn trims_repeat_and_are_saved() {
    let card = new_card();
    let (radio, _events) = start(&card, Controls::new(6, 10).with_trims(4));
    wait_until("the radio", || radio.live_values().trims == [0; 4]);
    let channels = radio.channels();
    let trim = Analog::LeftStickUp.trim().unwrap();
    let button = TrimButton { trim, up: false };
    radio.set_trim_button(button, true).unwrap();
    wait_until("the end", || radio.live_values().trims == [0, -128, 0, 0]);
    radio.set_trim_button(button, false).unwrap();
    wait_until("the channel", || {
        let moved = |(before, after): (&i16, &i16)| before - after;
        let now = radio.channels();
        channels.iter().zip(&now).map(moved).sum::<i16>() == 256
    });
    radio.stop().unwrap();
    let text = fs::read_to_string(model(&card)).unwrap();
    assert_eq!(text.matches("value: -128").count(), 1);
}

#[test]
#[ignore = "needs a real module"]
fn keys_touch_and_the_wheel_change_the_screen() {
    let card = new_card();
    let (radio, _events) = start(&card, Controls::new(6, 10));
    let home = settled(&radio);
    let press = |key| {
        radio.set_key(key, true).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        radio.set_key(key, false).unwrap();
    };
    press(Key::SYSTEM);
    let system = settled(&radio);
    assert!(home != system, "the SYS key did nothing");
    radio.scroll(1).unwrap();
    let scrolled = settled(&radio);
    assert!(system != scrolled, "the wheel did nothing");
    radio.touch(20, 20).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    radio.release_touch().unwrap();
    assert!(scrolled != settled(&radio), "touching did nothing");
    radio.stop().unwrap();
}

#[test]
#[ignore = "needs a real module"]
fn it_can_start_and_stop_many_times() {
    let card = new_card();
    for round in 0..20 {
        let (radio, _events) = start(&card, Controls::new(6, 10));
        // Different moments, some before the radio has finished starting.
        std::thread::sleep(Duration::from_millis(round * 23));
        radio.stop().unwrap();
    }
}

/// The app runs the model being edited by selecting it on its copy of the card.
/// It can't write the file's checksum, so it leaves that line out.
#[test]
#[ignore = "needs a real module"]
fn another_model_can_be_selected_without_a_checksum() {
    let card = new_card();
    let models = card.path().join("MODELS");
    let text = fs::read_to_string(model(&card)).unwrap();
    // A gap in the numbers, and a model that the radio's index doesn't have.
    let half = text.replacen("weight: 100", "weight: 50", 1);
    fs::write(models.join("model12.yml"), half).unwrap();
    let settings = card.path().join("RADIO/radio.yml");
    let text = fs::read_to_string(&settings).unwrap();
    assert!(text.starts_with("checksum:") && text.contains("model1.yml"));
    let selected: String = (text.split_inclusive('\n').skip(1))
        .map(|line| line.replace("model1.yml", "model12.yml"))
        .collect();
    fs::write(&settings, selected).unwrap();

    let mut controls = Controls::new(6, 10);
    controls.set_analog(Analog::LeftStickAcross, 1024);
    let (radio, _events) = start(&card, controls);
    wait_until("the other model", || radio.channels().first() == Some(&512));
    radio.stop().unwrap();
    let text = fs::read_to_string(&settings).unwrap();
    assert!(text.contains("model12.yml"));
    assert!(!card.path().join("RADIO/radio_error.yml").exists());
}

/// The app tries new settings before it puts them on a card.
#[test]
#[ignore = "needs a real module"]
fn settings_that_the_radio_refuses_are_noticed() {
    let card = WorkingCard::empty().unwrap();
    card.let_radio_fill(&FIRMWARE).unwrap();
    let text = fs::read_to_string(card.path().join("RADIO/radio.yml")).unwrap();
    let (checksum, settings) = text.split_once('\n').unwrap();
    assert!(checksum.starts_with("checksum:") && settings.contains("imperial: 0"));
    let try_out = |text: &str| {
        let saved = WorkingCard::try_settings(&FIRMWARE, text.as_bytes()).unwrap();
        saved.map(|saved| String::from_utf8(saved).unwrap())
    };
    assert!(try_out(&text).unwrap().contains("imperial: 0"));
    let changed = settings.replace("imperial: 0", "imperial: 1");
    let saved = try_out(&changed).unwrap();
    assert!(saved.starts_with("checksum:") && saved.contains("imperial: 1"));
    // The old checksum above other settings.
    assert_eq!(try_out(&format!("{checksum}\n{changed}")), None);
}

/// A second of a tone in the format that the radio's sound files have.
fn sound_file() -> Vec<u8> {
    let samples: Vec<u8> = (0..Sound::RATE)
        .map(|n| n as f32 / Sound::RATE as f32 * 400. * std::f32::consts::TAU)
        .flat_map(|turn| ((turn.sin() * 12_000.) as i16).to_le_bytes())
        .collect();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + samples.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(Sound::RATE.to_le_bytes());
    file.extend((2 * Sound::RATE).to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    file
}

/// Music has no end, and the radio makes it much faster than it is played.
#[test]
#[ignore = "needs a real module"]
fn music_plays_without_gaps_and_the_radio_works_as_usual() {
    let card = new_card();
    let folder = card.path().join("SOUNDS/en");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("music.wav"), sound_file()).unwrap();
    let text = fs::read_to_string(model(&card)).unwrap();
    let music = "customFn: \r\n   0:\r\n      swtch: \"SA2\"\r\n      func: BACKGND_MUSIC\r\n      def: \"music,1\"\r\n";
    assert!(!text.contains("customFn"));
    fs::write(model(&card), text + music).unwrap();
    let (radio, _events) = start(&card, Controls::new(6, 10));
    let sound = radio.sound();
    radio.set_switch(SA, Position::Down).unwrap();
    wait_until("the music", || sound.waiting() >= 1000);

    let mut samples = [0; 320];
    let mut loud = 0;
    let started = Instant::now();
    for block in 1..=300 {
        let due = started + Duration::from_millis(10 * block);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        assert_eq!(sound.take(&mut samples), samples.len(), "block {block}");
        loud += u32::from(samples.iter().any(|sample| sample.abs() > 1000));
        // Little is ready, so that nothing else is heard late.
        assert!(sound.waiting() <= 1600);
        // The channels follow the stick within the usual time.
        let position = if block / 25 % 2 == 0 { 512 } else { -512 };
        if block % 25 == 24 {
            assert_eq!(radio.channels()[0], position, "block {block}");
        }
        radio.set_analog(Analog::LeftStickAcross, position);
    }
    assert!(loud > 280, "{loud}");
    let started = Instant::now();
    radio.stop().unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
}
