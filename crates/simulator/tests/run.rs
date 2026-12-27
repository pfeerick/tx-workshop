// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs the stand-in module in `stand_in.wat`, which uses threads, shared
//! memory, exceptions and files the way a real one does.

use std::fs;
use std::sync::LazyLock;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use tx_workshop_simulator::{
    Analog, Controls, Error, Event, Firmware, Key, Position, Simulator, StartOptions, Switch,
    WorkingCard,
};

const SA: Switch = Switch(0);

static STAND_IN: LazyLock<Firmware> = LazyLock::new(|| {
    let module = wat::parse_str(include_str!("stand_in.wat")).unwrap();
    Firmware::load(&module, None).unwrap()
});

fn card() -> WorkingCard {
    let card = WorkingCard::empty().unwrap();
    fs::create_dir(card.path().join("MODELS")).unwrap();
    card
}

fn start(card: &WorkingCard) -> (Simulator, Receiver<Event>) {
    let options = StartOptions {
        card: card.path().to_owned(),
        startup_warnings: false,
        utc_offset_seconds: 0,
        controls: Controls::new(2, 6),
    };
    Simulator::start(&STAND_IN, options).unwrap()
}

fn wait_until(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for(events: &Receiver<Event>, wanted: impl Fn(&Event) -> bool) -> Event {
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(10))
            .expect("the event never came");
        if wanted(&event) {
            return event;
        }
    }
}

#[test]
fn inputs_reach_the_channels() {
    let card = card();
    let (radio, _events) = start(&card);
    radio.set_analog(Analog::LeftStickAcross, -1024);
    radio.set_analog(Analog::LeftStickUp, 1024);
    radio.set_analog(Analog::RightStickUp, 512);
    radio.set_switch(SA, Position::Down).unwrap();
    wait_until("the channels", || {
        let channels = radio.channels();
        channels.len() == 6 && channels[..5] == [-1024, 1024, 512, 0, 1024]
    });
    wait_until("caught exceptions", || radio.channels()[5] > 10);
    wait_until("the first button", || radio.buttons() == [true, false]);
    radio.set_button(1, true).unwrap();
    wait_until("the second button", || radio.buttons() == [false, true]);
    radio.stop().unwrap();
}

#[test]
fn a_radio_starts_with_the_controls_it_is_given() {
    let card = card();
    let mut controls = Controls::new(2, 6);
    controls.set_analog(Analog::LeftStickUp, 300);
    controls.set_switch(SA, Position::Middle);
    let options = StartOptions {
        card: card.path().to_owned(),
        startup_warnings: false,
        utc_offset_seconds: 0,
        controls: controls.clone(),
    };
    let (radio, _events) = Simulator::start(&STAND_IN, options).unwrap();
    assert_eq!(radio.controls(), controls);
    wait_until("the channels", || {
        let channels = radio.channels();
        channels.len() == 6 && channels[..5] == [0, 300, 0, 0, 0]
    });
}

#[test]
fn the_screen_and_debug_text_come_out() {
    let card = card();
    let (radio, events) = start(&card);
    wait_for(&events, |event| *event == Event::Trace("defaults".into()));
    wait_for(&events, |event| *event == Event::Trace("started".into()));
    wait_for(&events, |event| *event == Event::Screen);
    let screen = radio.screen().unwrap();
    assert_eq!((screen.width, screen.height), (8, 4));
    assert_eq!(screen.to_rgba().unwrap(), [255, 0, 0, 255].repeat(32));
}

#[test]
fn sound_comes_out_at_the_speed_at_which_it_is_played() {
    let card = card();
    let (radio, _events) = start(&card);
    let sound = radio.sound();
    // The stand-in makes two samples when it starts.
    let mut samples = [0; 480];
    wait_until("the first sound", || sound.waiting() == 2);
    assert_eq!(sound.take(&mut samples), 2);
    assert_eq!(
        samples[..2],
        [i16::from_le_bytes(*b"sa"), i16::from_le_bytes(*b"ve")]
    );

    radio.set_key(Key(6), true).unwrap();
    for _ in 0..100 {
        wait_until("more sound", || sound.waiting() >= samples.len());
        assert!(sound.waiting() < 3200);
        assert_eq!(sound.take(&mut samples), samples.len());
        assert_eq!(samples, [0x0101; 480]);
    }
    // The radio goes on when nobody takes its sound any more.
    std::thread::sleep(Duration::from_millis(600));
    radio.set_analog(Analog::LeftStickUp, 100);
    wait_until("the channel", || radio.channels().get(1) == Some(&100));

    assert!(!sound.is_over());
    let started = Instant::now();
    radio.stop().unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(sound.is_over());
}

#[test]
fn stopping_saves_and_the_radio_can_start_again() {
    let card = card();
    let saved = card.path().join("MODELS/saved.txt");
    for _ in 0..3 {
        let (radio, _events) = start(&card);
        assert_eq!(fs::read_to_string(&saved).unwrap(), "");
        radio.stop().unwrap();
        assert_eq!(fs::read_to_string(&saved).unwrap(), "saved by the stand-in");
    }
}

#[test]
fn a_radio_leaves_the_screen_that_it_shows_when_it_stops() {
    let card = card();
    let (radio, _events) = start(&card);
    radio.set_key(Key(5), true).unwrap();
    radio.stop().unwrap();
    let saved = fs::read_to_string(card.path().join("MODELS/saved.txt"));
    assert_eq!(saved.unwrap(), "saved by the stand-in");
}

#[test]
fn a_radio_that_fills_a_card_saves_before_it_ends() {
    let card = card();
    fs::create_dir(card.path().join("RADIO")).unwrap();
    fs::write(card.path().join("RADIO/radio.yml"), "board: x").unwrap();
    fs::write(card.path().join("MODELS/model1.yml"), "header:").unwrap();
    card.let_radio_fill(&STAND_IN).unwrap();
    let saved = fs::read_to_string(card.path().join("MODELS/saved.txt"));
    assert_eq!(saved.unwrap(), "saved by the stand-in");
}

#[test]
fn settings_can_be_tried() {
    let settings = "board: t15\r\nstickMode: 2\r\nimperial: 1\r\n";
    let try_out = |comment: &str| {
        let settings = format!("{comment}\r\n{settings}");
        let saved = WorkingCard::try_settings(&STAND_IN, settings.as_bytes()).unwrap();
        saved.map(|saved| String::from_utf8(saved).unwrap())
    };
    let same = format!("# nothing\r\n{settings}");
    assert_eq!(try_out("# nothing"), Some(same));
    let changed = try_out("# one stick mode").unwrap();
    let expected = settings.replace("stickMode: 2", "stickMode: 1");
    assert_eq!(changed, format!("# one stick mode\r\n{expected}"));
    assert_eq!(try_out("# refuse"), None);
}

#[test]
fn a_card_with_settings_gets_no_defaults() {
    let card = card();
    fs::create_dir(card.path().join("RADIO")).unwrap();
    fs::write(card.path().join("RADIO/radio.yml"), "").unwrap();
    let (radio, events) = start(&card);
    wait_for(&events, |event| *event == Event::Screen);
    radio.stop().unwrap();
    assert!(
        !events
            .iter()
            .any(|event| event == Event::Trace("defaults".into()))
    );
}

#[test]
fn a_failing_module_does_not_take_the_app_with_it() {
    let card = card();
    let (failing, events) = start(&card);
    let (other, _other_events) = start(&card);
    failing.set_key(Key::EXIT, true).unwrap();
    wait_for(&events, |event| matches!(event, Event::Crashed(_)));
    assert!(!failing.is_running());
    assert!(failing.sound().is_over());
    assert!(matches!(failing.stop(), Err(Error::Crashed(_))));

    other.set_analog(Analog::LeftStickUp, 100);
    wait_until("the other radio", || other.channels().get(1) == Some(&100));
    other.stop().unwrap();
}

#[test]
fn a_function_from_a_newer_module_is_named_when_called() {
    let card = card();
    let (radio, events) = start(&card);
    radio.set_key(Key::NEXT_PAGE, true).unwrap();
    let event = wait_for(&events, |event| matches!(event, Event::Crashed(_)));
    assert!(matches!(event, Event::Crashed(reason) if reason.contains("simuFromTheFuture")));
}

#[test]
fn a_thread_that_waits_for_ever_can_be_ended() {
    let card = card();
    let (radio, _events) = start(&card);
    radio.set_key(Key::ENTER, true).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    drop(radio);
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
fn other_files_are_refused() {
    assert!(matches!(
        Firmware::load(b"<html>", None),
        Err(Error::NotAModule(_))
    ));
    let empty = wat::parse_str("(module)").unwrap();
    assert!(matches!(
        Firmware::load(&empty, None),
        Err(Error::MissingFunction(_))
    ));
}
