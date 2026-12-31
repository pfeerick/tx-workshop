// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulated radio and its copy of the card. Everything here blocks, for up
//! to several seconds, so call it on a background thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::thread::sleep;
use std::time::{Duration, Instant};

use tx_workshop_etx::EtxFile;
use tx_workshop_model::{Card, Error, Model, NewCard, Overwrite, Part, RadioFile, RadioType};
use tx_workshop_packs::{Error as PackError, PackStore, Plan, StoredPack, voice_folder};
use tx_workshop_simulator::{
    Controls, Event, Firmware, ModuleStore, Position, Simulator, StartOptions, Switch, WorkingCard,
};

use crate::moved_trims::{self, MovedTrim};
use crate::parts;

const FIRST_SCREEN_LIMIT: Duration = Duration::from_secs(20);
/// The radio samples its keys and buttons, so it misses shorter presses.
pub const SHORTEST_PRESS: Duration = Duration::from_millis(100);

pub type Result<T> = std::result::Result<T, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// A module that the app has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The firmware's version, unless the module is from before the app kept
    /// that.
    pub version: Option<String>,
    /// The day it was installed, in words.
    pub since: Option<String>,
    pub bytes: u64,
}

impl std::fmt::Display for Installed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.version, &self.since) {
            (Some(version), Some(since)) => write!(f, "Version {version}, installed {since}"),
            (Some(version), None) => write!(f, "Version {version}"),
            (None, Some(since)) => write!(f, "Installed {since}"),
            (None, None) => f.write_str("Installed"),
        }
    }
}

/// Where the app keeps its own files.
#[derive(Clone, Debug)]
pub struct Places {
    pub modules: PathBuf,
    /// Compiled modules. The system may delete them.
    pub cache: PathBuf,
    /// Reports on their way to a printer.
    pub prints: PathBuf,
    /// The cards that the app made, unless the person chose another place.
    pub cards: PathBuf,
    /// The working folders of `.etx` files, and nothing else.
    pub etx: PathBuf,
    /// EdgeTX's packs that the person downloaded.
    pub packs: PathBuf,
    /// What the app got of EdgeTX's collection of themes.
    pub themes: PathBuf,
    /// Copies of a card's files that a pack or a theme replaced.
    pub backups: PathBuf,
    /// Copies of the radio's settings from before they were saved, in a folder for
    /// each card.
    pub radio_backups: PathBuf,
    /// Copies of the firmware that radios had.
    pub firmware_backups: PathBuf,
    /// EdgeTX's firmware that the person downloaded.
    pub firmware: PathBuf,
    /// The firmware of radios that don't have all of it yet.
    pub unfinished_firmware: PathBuf,
    /// The list of the person's transmitters.
    pub transmitters: PathBuf,
    /// The places of the app's windows.
    pub windows: PathBuf,
    /// How large the simulated radio's screen is shown.
    pub zoom: PathBuf,
    /// Says how loud the simulated radio is.
    pub sound: PathBuf,
    /// How the person set up joysticks for the simulated radio.
    pub joysticks: PathBuf,
    /// The app's own settings.
    pub preferences: PathBuf,
    /// How reports look, and what is in them.
    pub report: PathBuf,
    /// Which sections of a page are open.
    pub sections: PathBuf,
    /// How the person wants to see logs.
    pub logs: PathBuf,
}

impl gpui::Global for Places {}

impl Places {
    pub fn of_this_computer() -> Places {
        let folder =
            |place: Option<PathBuf>| place.unwrap_or_else(std::env::temp_dir).join("tx-workshop");
        Places {
            cache: folder(dirs::cache_dir()).join("simulator/compiled"),
            prints: folder(dirs::cache_dir()).join("print"),
            ..Places::in_folder(&folder(dirs::data_local_dir()))
        }
    }

    /// Everything in one folder.
    pub fn in_folder(data: &Path) -> Places {
        Places {
            modules: data.join("simulator"),
            cache: data.join("cache"),
            prints: data.join("print"),
            cards: data.join("cards"),
            etx: data.join("etx"),
            packs: data.join("packs"),
            themes: data.join("themes"),
            backups: data.join("card-backups"),
            radio_backups: data.join("radio-backups"),
            firmware_backups: data.join("firmware-backups"),
            firmware: data.join("firmware"),
            unfinished_firmware: data.join("unfinished-firmware"),
            transmitters: data.join("transmitters.txt"),
            windows: data.join("windows.txt"),
            zoom: data.join("zoom.txt"),
            sound: data.join("sound.txt"),
            joysticks: data.join("joysticks.txt"),
            sections: data.join("sections.txt"),
            logs: data.join("logs.txt"),
            report: data.join("report.txt"),
            preferences: data.join("preferences.txt"),
        }
    }

    pub fn store(&self, radio: &RadioType) -> ModuleStore {
        ModuleStore::new(&self.modules, module_name(radio))
    }

    /// The file with the version of a radio's module.
    fn version_file(&self, radio: &RadioType) -> PathBuf {
        (self.modules).join(format!("{}-version.txt", module_name(radio)))
    }

    pub fn installed(&self, radio: &RadioType) -> Option<Installed> {
        let module = self.store(radio).current()?;
        let bytes = std::fs::metadata(&module).map_or(0, |data| data.len());
        let changed = |file: &Path| std::fs::metadata(file).and_then(|data| data.modified());
        let since = changed(&module).ok();
        let file = self.version_file(radio);
        // A version from before the module is another one's.
        let version = (changed(&file).ok())
            .filter(|written| since.is_some_and(|since| *written >= since))
            .and_then(|_| std::fs::read_to_string(&file).ok());
        Some(Installed {
            version: version.filter(|version| !version.is_empty()),
            since: since
                .and_then(|time| jiff::ZonedDateTime::try_from(time).ok())
                .map(|time| time.strftime("%-d %B %Y").to_string()),
            bytes,
        })
    }

    pub fn load(&self, radio: &RadioType) -> Result<Firmware> {
        let path = self
            .store(radio)
            .current()
            .ok_or("There is no simulator module yet.")?;
        Firmware::load_file(&path, Some(&self.cache)).map_err(text)
    }

    /// Gets a new module, and puts it in the place of the old one only if it
    /// starts, draws a screen, and is for this radio.
    pub fn install(
        &self,
        radio: &RadioType,
        fetch: impl FnOnce(&ModuleStore) -> tx_workshop_simulator::Result<PathBuf>,
    ) -> Result<Firmware> {
        let store = self.store(radio);
        let path = fetch(&store).map_err(text)?;
        let tried = Firmware::load_file(&path, Some(&self.cache))
            .map_err(text)
            .and_then(|firmware| {
                let card = WorkingCard::empty().map_err(text)?;
                std::fs::create_dir(card.path().join("MODELS")).map_err(text)?;
                let started = switch_on(&firmware, card.path(), &Controls::new(0, 0), &[])?;
                started.simulator.stop().map_err(text)?;
                // The radio has created its settings on the empty card.
                let settings = Card::open(card.path())
                    .and_then(|card| card.radio_settings())
                    .ok();
                Ok((firmware, settings))
            });
        match tried {
            Ok((firmware, settings)) => {
                let settings = settings.as_ref();
                if let Err(error) = check_board(settings.and_then(|s| s.board()), radio) {
                    let _ = store.reject();
                    return Err(error);
                }
                store.accept().map_err(text)?;
                // Only shown to the person, so go on without it.
                let version = settings.and_then(|settings| settings.version());
                let _ = std::fs::write(self.version_file(radio), version.unwrap_or_default());
                Ok(firmware)
            }
            Err(error) => {
                let _ = store.reject();
                Err(format!(
                    "The module didn't start, so it isn't used. {error}"
                ))
            }
        }
    }
}

/// Lets the radio make a card with its first model in `folder`. That can have
/// other files already, but no settings or models. The packs go there too, and
/// don't replace anything.
pub fn make_card(
    firmware: &Firmware,
    radio: &RadioType,
    choices: &NewCard,
    folder: &Path,
    packs: &[StoredPack],
    places: &Places,
) -> Result<()> {
    let models = std::fs::read_dir(folder.join("MODELS"))
        .into_iter()
        .flatten();
    let mut models = models.flatten().map(|entry| entry.path());
    if folder.join("RADIO/radio.yml").exists()
        || models.any(|path| path.extension().is_some_and(|ending| ending == "yml"))
    {
        return Err("This folder already has a radio's settings or models.".into());
    }
    let card = WorkingCard::empty().map_err(text)?;
    card.let_radio_fill(firmware).map_err(text)?;
    Card::open(card.path())
        .and_then(|card| card.set_up_new(radio, choices))
        .map_err(text)?;
    // The first model is made again, in the chosen order.
    card.let_radio_fill(firmware).map_err(text)?;
    // A folder without settings isn't a card yet, so those go last.
    put_packs(packs, folder, places).map_err(text)?;
    card.copy_to_new(folder).map_err(text)
}

/// Adds what a folder doesn't have yet.
fn put_packs(
    packs: &[StoredPack],
    folder: &Path,
    places: &Places,
) -> std::result::Result<(), PackError> {
    if packs.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(folder).map_err(|source| PackError::File {
        path: folder.to_owned(),
        source,
    })?;
    let store = PackStore::new(&places.packs);
    let opened = packs.iter().map(|pack| store.open(pack));
    let opened = opened.collect::<std::result::Result<_, _>>()?;
    let go_on = &mut |_| std::ops::ControlFlow::Continue(());
    let plan = Plan::new(folder, opened, &store.known(), go_on)?;
    plan.write(&places.backups, go_on)?;
    Ok(())
}

fn module_name(radio: &RadioType) -> String {
    match radio.board {
        // The first radio's module has no radio in its name.
        "t15" => "simulator".to_owned(),
        board => format!("simulator-{board}"),
    }
}

/// Refuses a module that says it is for another radio.
fn check_board(board: Option<&str>, radio: &RadioType) -> Result<()> {
    match board {
        Some(board) if board != radio.board => {
            let other = RadioType::for_board(board).map_or(board, |other| other.name);
            Err(format!(
                "This module is for another radio ({other}), so it isn't used."
            ))
        }
        _ => Ok(()),
    }
}

/// A radio that is switched on.
pub struct Radio {
    pub simulator: Simulator,
    pub events: Receiver<Event>,
}

/// Switches a radio on, waits for its first screen, and brings the buttons
/// back to how they were, except those that are `None`.
fn switch_on(
    firmware: &Firmware,
    card: &Path,
    controls: &Controls,
    buttons: &[Option<bool>],
) -> Result<Radio> {
    let options = StartOptions {
        card: card.to_owned(),
        startup_warnings: false,
        utc_offset_seconds: jiff::ZonedDateTime::now().offset().seconds(),
        controls: controls.clone(),
    };
    let (simulator, events) = Simulator::start(firmware, options).map_err(text)?;
    let started = Instant::now();
    while simulator.screen().is_none() {
        if let Some(reason) = events.try_iter().find_map(|event| match event {
            Event::Crashed(reason) => Some(reason),
            _ => None,
        }) {
            return Err(format!("The simulated radio stopped working. {reason}"));
        }
        if started.elapsed() > FIRST_SCREEN_LIMIT {
            return Err("The simulated radio didn't show anything on its screen.".into());
        }
        sleep(Duration::from_millis(10));
    }
    restore_buttons(&simulator, buttons)?;
    Ok(Radio { simulator, events })
}

/// Pressing a button can turn others in its group off, so this turns buttons on
/// first and then looks again for ones to turn off.
fn restore_buttons(simulator: &Simulator, wanted: &[Option<bool>]) -> Result<()> {
    if wanted.is_empty() {
        return Ok(());
    }
    // Their state can come a moment after the first screen.
    let started = Instant::now();
    while simulator.buttons().is_empty() && started.elapsed() < Duration::from_secs(1) {
        sleep(Duration::from_millis(5));
    }
    for turning_on in [true, false] {
        for (button, on) in (0..).zip(wanted.iter().copied()) {
            let now = simulator.buttons().get(usize::from(button)).copied();
            if on == Some(turning_on) && now == Some(!turning_on) {
                for down in [true, false] {
                    simulator.set_button(button, down).map_err(text)?;
                    sleep(SHORTEST_PRESS);
                }
            }
        }
    }
    Ok(())
}

/// The radio's copy of the model, with the parts that someone changed there.
#[derive(Clone, Debug)]
pub struct RadioChanges {
    pub model: Box<Model>,
    pub parts: Vec<Part>,
}

/// What the radio's copy of the model holds, compared with what it was given.
#[derive(Debug)]
pub enum Readback {
    Same,
    Changed(RadioChanges),
    /// Someone selected another model on the radio.
    OtherModel(String),
}

/// What the radio's copy of the card holds.
pub struct Seen {
    pub model: Readback,
    /// The radio's own settings, unless they can't be read.
    pub settings: Option<RadioFile>,
}

/// What came of sending the model to the radio. In each case it runs again.
pub enum Sent {
    Done,
    /// Nothing was sent, because these changes on the radio would be lost.
    Conflict(RadioChanges),
    OtherModel(String),
}

/// The radio's temporary copy of the card, and what it was given.
#[derive(Clone)]
pub struct Session {
    card: Arc<WorkingCard>,
    /// The model's file name.
    file: String,
    /// The model that the radio was given, or that it has and the person has
    /// dealt with. `None` if the app can't edit any part of it.
    pub sent: Option<Model>,
    /// The same for the radio's own settings.
    pub sent_settings: RadioFile,
    radio: &'static RadioType,
    /// The person's own card.
    source: PathBuf,
    voice: Voice,
}

/// The sounds that the radio's copy of the card has.
#[derive(Clone, Default)]
struct Voice {
    /// Where the app keeps downloaded packs.
    packs: PathBuf,
    /// The language's folder.
    folder: &'static str,
    is_there: bool,
}

impl Session {
    /// Copies the card, and on the copy selects the table's model and puts the
    /// table's edits in it.
    pub fn prepare(
        folder: &Path,
        table: &Model,
        settings: &RadioFile,
        radio: &'static RadioType,
    ) -> Result<Session> {
        let card = WorkingCard::copy_of(folder).map_err(text)?;
        let file = table.path().file_name().unwrap_or_default();
        let mut session = Session {
            card: Arc::new(card),
            file: file.to_string_lossy().into_owned(),
            sent: None,
            sent_settings: settings.clone(),
            radio,
            source: folder.to_owned(),
            voice: Voice::default(),
        };
        Card::open(session.card.path())
            .and_then(|card| {
                card.select_for_simulator(&session.file)?;
                card.use_settings_for_simulator(settings)
            })
            .map_err(text)?;
        if !parts::editable(table).is_empty() {
            session.write(table)?;
        }
        Ok(session)
    }

    /// For the working folder of an `.etx` file, where the checklists have other
    /// names than the radio looks for.
    pub fn name_checklists(&self, file: &EtxFile) -> Result<()> {
        file.name_checklists_for_radio(self.card.path())
            .map_err(text)
    }

    /// Gives the radio the sounds of its language: the person's own from the
    /// card, and a downloaded voice from `packs` if the card has none. The radio
    /// has to be off.
    pub fn give_voice(&mut self, packs: &Path) {
        let settings = self.settings();
        let language = settings.as_ref().ok().map(|settings| settings.settings());
        let language = language
            .as_ref()
            .and_then(|settings| settings.voice_language());
        let folder = voice_folder(language.unwrap_or("en"));
        if folder == self.voice.folder && self.voice.is_there {
            return;
        }
        // The radio also runs without sounds.
        if let Err(error) = self.card.copy_sounds(&self.source, folder) {
            eprintln!("The card's sounds weren't copied: {error}");
        }
        let lent = PackStore::new(packs).lend_voice(self.card.path(), folder);
        self.voice = Voice {
            packs: packs.to_owned(),
            folder,
            is_there: lent.unwrap_or_else(|error| {
                eprintln!("The downloaded voice can't be used: {error}");
                false
            }),
        };
    }

    /// The folder of the language that the radio should speak but has no sounds
    /// for.
    pub fn missing_voice(&self) -> Option<&'static str> {
        (!self.voice.is_there).then_some(self.voice.folder)
    }

    pub fn switch_on(
        &self,
        firmware: &Firmware,
        controls: &Controls,
        buttons: &[bool],
    ) -> Result<Radio> {
        // A switch that is a button too, and that is down, brings itself back.
        let is_down = |index: usize| {
            let switch = u8::try_from(index + 1).ok();
            let switch = switch.and_then(|number| self.radio.button_switch(number));
            let number = switch.and_then(|switch| self.radio.switch_number(switch));
            number.is_some_and(|number| controls.switch(Switch(number)) != Position::Up)
        };
        let buttons = buttons.iter().copied().enumerate();
        let buttons = buttons.map(|(index, on)| (!is_down(index)).then_some(on));
        let buttons: Vec<_> = buttons.collect();
        switch_on(firmware, self.card.path(), controls, &buttons)
    }

    pub fn model_path(&self) -> PathBuf {
        self.card.path().join("MODELS").join(&self.file)
    }

    fn other_model(&self) -> Result<Option<String>> {
        if self.settings().is_ok_and(|settings| settings.is_damaged()) {
            return Ok(None);
        }
        let card = Card::open(self.card.path()).map_err(text)?;
        let selected = card.selected_model_path().map_err(text)?;
        let selected = selected.file_name().unwrap_or_default().to_string_lossy();
        Ok((selected != self.file.as_str()).then(|| selected.into_owned()))
    }

    fn write(&mut self, table: &Model) -> Result<()> {
        let mut model = Model::open(self.model_path()).map_err(text)?;
        parts::take(&mut model, &parts::editable(table), table).map_err(text)?;
        let _ = model.save(Overwrite::ChangedParts).map_err(text)?;
        self.sent = Some(model);
        Ok(())
    }

    /// Moves trims in the radio's copy only, as if it was done there. The radio
    /// can do without them, so nothing else has to stop if this fails.
    pub fn move_trims(&self, moved: &[MovedTrim]) {
        if moved.is_empty() {
            return;
        }
        let result = Model::open(self.model_path()).and_then(|mut model| {
            moved_trims::put_in(&mut model, moved, self.radio)?;
            model.save(Overwrite::ChangedParts).map(|_| ())
        });
        if let Err(error) = result {
            eprintln!("The radio's trims weren't kept: {error}");
        }
    }

    /// The radio's own settings, as it has them now.
    pub fn settings(&self) -> std::result::Result<RadioFile, Error> {
        Card::open(self.card.path())?.radio_file()
    }

    /// Gives the radio its settings again with the edits of `mine`. It has to be
    /// off. What was changed on the radio stays there, unless `discard` says
    /// otherwise.
    fn write_settings(&mut self, mine: &RadioFile, discard: bool) -> Result<()> {
        let radio = self.settings().map_err(text)?;
        if mine.is_damaged() {
            // The radio made its own.
            return Ok(());
        }
        let sent = &self.sent_settings;
        let theirs = mine.changes_in_simulator(sent, &radio);
        let is_same = radio.changes_in_simulator(sent, mine).is_empty();
        // It would refuse a damaged file, so it gets a whole one.
        if is_same && (theirs.is_empty() || !discard) && !radio.is_damaged() {
            return Ok(());
        }
        let mut new = mine.clone();
        if !discard && !theirs.is_empty() {
            new.take_over(&theirs, &radio).map_err(text)?;
        }
        Card::open(self.card.path())
            .and_then(|card| {
                card.use_settings_for_simulator(&new)?;
                match radio.is_damaged() {
                    // It may not say any more which model is selected.
                    true => card.select_for_simulator(&self.file),
                    false => Ok(()),
                }
            })
            .map_err(text)?;
        self.sent_settings = mine.clone();
        Ok(())
    }

    /// The files as they are, to tell cheaply whether the radio wrote any.
    pub fn snapshot(&self) -> Snapshot {
        let read = |path: PathBuf| std::fs::read(path).ok();
        Snapshot([
            read(self.model_path()),
            read(self.card.path().join("RADIO").join("radio.yml")),
        ])
    }

    pub fn look(&self) -> Result<Seen> {
        Ok(Seen {
            model: self.read_back()?,
            settings: self.settings().ok(),
        })
    }

    /// Reads the radio's copy of the model. The radio changes some settings by
    /// itself, at any save, so that is taken out every time.
    pub fn read_back(&self) -> Result<Readback> {
        if let Some(other) = self.other_model()? {
            return Ok(Readback::OtherModel(other));
        }
        let Some(sent) = &self.sent else {
            return Ok(Readback::Same);
        };
        let mut model = Model::open(self.model_path()).map_err(text)?;
        model.restore_lost_settings(sent, self.radio);
        let parts = parts::differing(&model, sent);
        Ok(if parts.is_empty() {
            Readback::Same
        } else {
            let model = Box::new(model);
            Readback::Changed(RadioChanges { model, parts })
        })
    }

    /// Restarts the radio with the table's model. If that would lose changes
    /// made on the radio, other than the `approved` ones, it restarts
    /// with its own. The radio's settings go with it.
    ///
    /// If only trims were moved on the radio, they stay as they are there, except
    /// for those that the table moved too.
    pub fn send(
        &mut self,
        radio: Radio,
        firmware: &Firmware,
        table: &Model,
        approved: Option<&Model>,
        (settings, discard): (&RadioFile, bool),
    ) -> Result<(Radio, Sent)> {
        let controls = radio.simulator.controls();
        let buttons = radio.simulator.buttons();
        radio.simulator.stop().map_err(text)?;
        let readback = self.read_back()?;
        let moved = match (&readback, &self.sent, approved) {
            (Readback::Changed(changes), Some(sent), None) => {
                moved_trims::only_moved(sent, changes)
            }
            _ => Vec::new(),
        };
        let outcome = match readback {
            Readback::OtherModel(name) => Sent::OtherModel(name),
            Readback::Changed(changes)
                if moved.is_empty()
                    && changes.parts.iter().any(|part| {
                        !changes.model.has_same_part(*part, table)
                            && !approved.is_some_and(|a| changes.model.has_same_part(*part, a))
                    }) =>
            {
                Sent::Conflict(changes)
            }
            _ => {
                if self.sent.is_some() {
                    let kept = moved.into_iter();
                    let kept: Vec<_> = kept.filter(|trim| trim.is_untouched_in(table)).collect();
                    self.write(table)?;
                    self.move_trims(&kept);
                }
                Sent::Done
            }
        };
        self.write_settings(settings, discard)?;
        self.give_voice(&self.voice.packs.clone());
        let radio = self.switch_on(firmware, &controls, &buttons)?;
        Ok((radio, outcome))
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Snapshot([Option<Vec<u8>>; 2]);

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::sync::LazyLock;

    use super::*;
    use crate::packs::tests::seed;
    use crate::test_card::TestCard;
    use tx_workshop_model::{Amount, Limit, MixEdit, OutputEdit, T15, TX16S_MK3};

    pub static STAND_IN: LazyLock<Vec<u8>> = LazyLock::new(|| {
        wat::parse_str(include_str!("../../simulator/tests/stand_in.wat")).unwrap()
    });

    fn settings(card: &TestCard) -> RadioFile {
        Card::open(&card.folder).unwrap().radio_file().unwrap()
    }

    fn prepare(card: &TestCard, table: &Model) -> Result<Session> {
        Session::prepare(&card.folder, table, &settings(card), &T15)
    }

    fn firmware() -> Firmware {
        Firmware::load(&STAND_IN, None).unwrap()
    }

    fn with_weight(model: &Model, percent: i32) -> Model {
        let mut model = model.clone();
        let id = model.mixes()[0].id;
        model
            .edit_mix(id, MixEdit::Weight(Amount::Percent(percent)))
            .unwrap();
        model
    }

    /// Writes to the radio's card the way a person at the radio would.
    fn change_on_radio(session: &Session, from: &str, to: &str) {
        let text = fs::read_to_string(session.model_path()).unwrap();
        assert!(text.contains(from));
        fs::write(session.model_path(), text.replacen(from, to, 1)).unwrap();
    }

    #[test]
    fn a_radio_starts_with_the_tables_mixes_and_keeps_its_controls() {
        let card = TestCard::new();
        let original = card.read();
        let table = with_weight(&card.model(), 70);
        let mut session = prepare(&card, &table).unwrap();
        let text = fs::read_to_string(session.model_path()).unwrap();
        assert_eq!(text, original.replacen("weight: 100", "weight: 70", 1));

        let firmware = firmware();
        let radio = session
            .switch_on(&firmware, &Controls::new(2, 6), &[])
            .unwrap();
        let simulator = &radio.simulator;
        simulator.set_switch(Switch(0), Position::Down).unwrap();
        simulator.set_button(1, true).unwrap();
        let started = Instant::now();
        while simulator.buttons() != [false, true] {
            assert!(started.elapsed() < Duration::from_secs(10));
            sleep(Duration::from_millis(5));
        }
        let table = with_weight(&table, 60);
        let (radio, sent) = session
            .send(radio, &firmware, &table, None, (&settings(&card), false))
            .unwrap();
        assert!(matches!(sent, Sent::Done));
        assert_eq!(radio.simulator.buttons(), [false, true]);
        assert_eq!(radio.simulator.controls().switch(Switch(0)), Position::Down);
        let text = fs::read_to_string(session.model_path()).unwrap();
        assert_eq!(text, original.replacen("weight: 100", "weight: 60", 1));
        assert_eq!(card.read(), original, "the card itself is left alone");
    }

    #[test]
    fn mixes_changed_on_the_radio_are_not_overwritten_unasked() {
        let card = TestCard::new();
        let mut session = prepare(&card, &card.model()).unwrap();
        let firmware = firmware();
        let radio = session
            .switch_on(&firmware, &Controls::new(2, 6), &[])
            .unwrap();
        change_on_radio(&session, "weight: 50", "weight: 25");
        let table = with_weight(&card.model(), 70);
        let (radio, sent) = session
            .send(radio, &firmware, &table, None, (&settings(&card), false))
            .unwrap();
        let Sent::Conflict(shown) = sent else {
            panic!("the change on the radio was overwritten");
        };

        // It changes once more while the question is open.
        change_on_radio(&session, "weight: 25", "weight: 26");
        let (radio, sent) = session
            .send(
                radio,
                &firmware,
                &table,
                Some(&shown.model),
                (&settings(&card), false),
            )
            .unwrap();
        let Sent::Conflict(shown) = sent else {
            panic!("the second change on the radio was overwritten");
        };
        let (_radio, sent) = session
            .send(
                radio,
                &firmware,
                &table,
                Some(&shown.model),
                (&settings(&card), false),
            )
            .unwrap();
        assert!(matches!(sent, Sent::Done));
        assert!(matches!(session.read_back(), Ok(Readback::Same)));
    }

    #[test]
    fn a_trim_that_the_table_moved_too_is_as_in_the_table() {
        let card = TestCard::new();
        card.add_trims();
        let mut table = card.model();
        let mut session = prepare(&card, &table).unwrap();
        let firmware = firmware();
        let radio = session
            .switch_on(&firmware, &Controls::new(2, 6), &[])
            .unwrap();
        change_on_radio(&session, "value: 12", "value: 16");
        change_on_radio(&session, "value: 30", "value: -4");
        let edit = tx_workshop_model::FlightModeEdit::TrimValue(1, 40);
        table.edit_flight_mode(0, edit, &T15).unwrap();
        let (_radio, sent) = session
            .send(radio, &firmware, &table, None, (&settings(&card), false))
            .unwrap();
        assert!(matches!(sent, Sent::Done));
        let modes = Model::open(session.model_path()).unwrap().flight_modes();
        assert_eq!((modes[0].trims[1].value, modes[1].trims[0].value), (40, -4));
        let Ok(Readback::Changed(changes)) = session.read_back() else {
            panic!("the other trim is still to be offered");
        };
        let moved = moved_trims::only_moved(session.sent.as_ref().unwrap(), &changes);
        assert_eq!(moved.len(), 1);
    }

    #[test]
    fn trims_that_the_model_cant_have_dont_stop_the_radio() {
        let card = TestCard::new();
        card.add_trims();
        // One that only other radios have, which this one drops.
        let mut table = card.model();
        let edit = tx_workshop_model::FlightModeEdit::TrimValue(5, -9);
        table.edit_flight_mode(0, edit, &TX16S_MK3).unwrap();
        let extended = tx_workshop_model::SetupEdit::ExtendedTrims;
        table.edit_setup(extended(true), &T15).unwrap();
        let mut session = prepare(&card, &table).unwrap();
        let firmware = firmware();
        let radio = session
            .switch_on(&firmware, &Controls::new(2, 6), &[])
            .unwrap();
        change_on_radio(&session, "value: 12", "value: 300");
        change_on_radio(&session, "value: -9", "value: 0");
        table.edit_setup(extended(false), &T15).unwrap();
        let (_radio, sent) = session
            .send(radio, &firmware, &table, None, (&settings(&card), false))
            .unwrap();
        assert!(matches!(sent, Sent::Done));
        let trims = Model::open(session.model_path()).unwrap().flight_modes()[0].trims;
        assert_eq!((trims[1].value, trims[5].value), (128, -9));
    }

    #[test]
    fn tells_the_radios_own_clean_up_from_a_change() {
        let card = TestCard::new();
        card.write(&card.read().replace("srcRaw: SA", "srcRaw: SL1"));
        let session = prepare(&card, &card.model()).unwrap();
        change_on_radio(&session, "srcRaw: SL1", "srcRaw: NONE");
        assert!(matches!(session.read_back(), Ok(Readback::Same)));
        // A real change that arrives together with the clean-up.
        change_on_radio(&session, "weight: 100", "weight: 90");
        let Ok(Readback::Changed(RadioChanges { model, parts })) = session.read_back() else {
            panic!("the change went unnoticed");
        };
        assert_eq!(parts, [Part::Mixes]);
        assert_eq!(model.mixes()[0].weight, Amount::Percent(90));
        assert_eq!(model.mixes()[1].source.to_string(), "SL1");
    }

    #[test]
    fn inputs_and_outputs_go_to_the_radio_and_back() {
        let card = TestCard::new();
        let mut table = card.model();
        let max = |tenths| OutputEdit::Max(Limit::Tenths(tenths));
        table.edit_output(1, max(500)).unwrap();
        table.set_input_name(0, "Bank").unwrap();
        let mut session = prepare(&card, &table).unwrap();
        let copy = Model::open(session.model_path()).unwrap();
        assert!(parts::differing(&copy, &table).is_empty());

        let firmware = firmware();
        let radio = session
            .switch_on(&firmware, &Controls::new(2, 6), &[])
            .unwrap();
        change_on_radio(&session, "max: -500", "max: -400");
        let table = with_weight(&table, 70);
        // The table has other mixes, but the output is what would be lost.
        let (radio, sent) = session
            .send(radio, &firmware, &table, None, (&settings(&card), false))
            .unwrap();
        let Sent::Conflict(changes) = sent else {
            panic!("the change on the radio was overwritten");
        };
        assert_eq!(changes.parts, [Part::Outputs]);
        let mut table = table;
        parts::take(&mut table, &changes.parts, &changes.model).unwrap();
        let (_radio, sent) = session
            .send(radio, &firmware, &table, None, (&settings(&card), false))
            .unwrap();
        assert!(matches!(sent, Sent::Done));
        let copy = Model::open(session.model_path()).unwrap();
        assert_eq!(copy.outputs()[1].max, Limit::Tenths(600));
        assert_eq!(copy.mixes()[0].weight, Amount::Percent(70));
    }

    #[test]
    fn a_part_that_cannot_be_edited_stays_as_it_is() {
        let card = TestCard::new();
        // Uneven columns.
        let odd = "limitData:\n   0:\n      max: -300\n     1:\n      max: -200\n";
        card.write(&format!("{}{odd}", card.read()));
        let table = with_weight(&card.model(), 70);
        assert!(table.problem(Part::Outputs).is_some());
        let session = prepare(&card, &table).unwrap();
        let copy = fs::read_to_string(session.model_path()).unwrap();
        assert!(copy.contains(odd) && copy.contains("weight: 70"));
        assert!(matches!(session.read_back(), Ok(Readback::Same)));
        change_on_radio(&session, odd, "limitData:\n   0:\n      max: -300\n");
        assert!(matches!(session.read_back(), Ok(Readback::Same)));
    }

    #[test]
    fn runs_the_model_in_the_table_and_not_the_selected_one() {
        let card = TestCard::new();
        card.add_model("model12.yml", "Other");
        let settings = card.folder.join("RADIO/radio.yml");
        let original = fs::read_to_string(&settings).unwrap();
        let original = format!("checksum: 123\n{original}");
        fs::write(&settings, &original).unwrap();
        let table = Model::open(card.folder.join("MODELS/model12.yml")).unwrap();
        let session = prepare(&card, &with_weight(&table, 70)).unwrap();
        assert!(session.model_path().ends_with("model12.yml"));
        assert!(matches!(session.read_back(), Ok(Readback::Same)));
        let copy = fs::read_to_string(session.card.path().join("RADIO/radio.yml")).unwrap();
        let expected = original
            .replace("checksum: 123\n", "")
            .replace("model1.yml", "\"model12.yml\"");
        assert_eq!(copy, expected);
        assert_eq!(fs::read_to_string(&settings).unwrap(), original);
    }

    #[test]
    fn notices_another_model_on_the_radio() {
        let card = TestCard::new();
        let session = prepare(&card, &card.model()).unwrap();
        let radio = session.card.path().join("RADIO/radio.yml");
        let text = fs::read_to_string(&radio).unwrap();
        fs::write(&radio, text.replace("model1.yml", "model2.yml")).unwrap();
        assert!(matches!(
            session.read_back(),
            Ok(Readback::OtherModel(name)) if name == "model2.yml"
        ));
    }

    #[test]
    fn the_radio_gets_a_voice() {
        let folder = own_folder();
        let (packs, card) = (folder.join("packs"), TestCard::new());
        let hello = "SOUNDS/en/SYSTEM/hello.wav";
        let on_copy =
            |session: &Session, path: &str| fs::read_to_string(session.card.path().join(path)).ok();
        let mut session = prepare(&card, &card.model()).unwrap();
        session.give_voice(&packs);
        assert_eq!(session.missing_voice(), Some("en"));

        // A downloaded one, which the person's card doesn't get.
        seed(&packs, "voice", "en_gb-made-up", &[(hello, "lent")]);
        session.give_voice(&packs);
        assert_eq!(session.missing_voice(), None);
        assert_eq!(on_copy(&session, hello).as_deref(), Some("lent"));
        assert!(!card.folder.join("SOUNDS").exists());

        // The card's own comes first.
        fs::create_dir_all(card.folder.join("SOUNDS/en/SYSTEM")).unwrap();
        fs::write(card.folder.join(hello), "own").unwrap();
        let mut session = prepare(&card, &card.model()).unwrap();
        session.give_voice(&packs);
        assert_eq!(on_copy(&session, hello).as_deref(), Some("own"));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_new_card_gets_packs_without_losing_anything() {
        let folder = own_folder();
        let places = Places::in_folder(&folder);
        let script = "SCRIPTS/one.lua";
        let files = [(script, "theirs"), ("SCRIPTS/two.lua", "new")];
        seed(&places.packs, "card", "c480x320", &files);
        let packs = PackStore::new(&places.packs).stored();
        let card = folder.join("card");
        fs::create_dir_all(card.join("SCRIPTS")).unwrap();
        fs::write(card.join(script), "mine").unwrap();
        put_packs(&packs, &card, &places).unwrap();
        assert_eq!(fs::read_to_string(card.join(script)).unwrap(), "mine");
        assert!(card.join("SCRIPTS/two.lua").exists());

        // A card that a radio uses gets nothing.
        let used = TestCard::new();
        let choices = NewCard::usual(&T15);
        let made = make_card(&firmware(), &T15, &choices, &used.folder, &packs, &places);
        assert!(made.unwrap_err().contains("already"));
        assert!(!used.folder.join("SCRIPTS").exists());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_module_that_does_not_start_leaves_the_old_one_in_use() {
        let folder = own_folder();
        let places = Places {
            cards: "/no/such/folder/cards".into(),
            ..Places::in_folder(&folder)
        };
        let chosen = folder.join("chosen.wasm");
        fs::write(&chosen, &*STAND_IN).unwrap();
        places.install(&T15, |store| store.import(&chosen)).unwrap();
        let old = fs::read(places.store(&T15).current().unwrap()).unwrap();

        fs::write(&chosen, b"\0asm not really").unwrap();
        assert!(places.install(&T15, |store| store.import(&chosen)).is_err());
        assert_eq!(
            fs::read(places.store(&T15).current().unwrap()).unwrap(),
            old
        );
        assert!(places.load(&T15).is_ok());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn each_radio_has_its_own_module() {
        let folder = own_folder();
        let places = Places {
            cards: "/no/such/folder/cards".into(),
            ..Places::in_folder(&folder)
        };
        // Where the app kept the T15's before it knew other radios.
        fs::create_dir_all(&places.modules).unwrap();
        fs::write(places.modules.join("simulator.wasm"), &*STAND_IN).unwrap();
        let installed = places.installed(&T15).unwrap();
        assert_eq!(installed.version, None);
        assert!(installed.to_string().starts_with("Installed "));
        assert_eq!(places.installed(&TX16S_MK3), None);

        let chosen = folder.join("chosen.wasm");
        fs::write(&chosen, &*STAND_IN).unwrap();
        (places.install(&TX16S_MK3, |store| store.import(&chosen))).unwrap();
        assert!(places.installed(&TX16S_MK3).is_some());
        fs::write(places.version_file(&TX16S_MK3), "3.1.0").unwrap();
        let version = places.installed(&TX16S_MK3).unwrap().version;
        assert_eq!(version.as_deref(), Some("3.1.0"));
        places.store(&T15).remove().unwrap();
        assert_eq!(places.installed(&T15), None);
        assert!(places.load(&TX16S_MK3).is_ok());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn refuses_a_module_for_another_radio() {
        assert_eq!(check_board(Some("t15"), &T15), Ok(()));
        // The module might not say.
        assert_eq!(check_board(None, &T15), Ok(()));
        let error = check_board(Some("tx16smk3"), &T15).unwrap_err();
        assert!(error.contains("RadioMaster TX16S MK3"), "{error}");
        let error = check_board(Some("other"), &TX16S_MK3).unwrap_err();
        assert!(error.contains("(other)"), "{error}");
    }

    /// A folder of its own for one test.
    pub fn own_folder() -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "tx-workshop-places-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&folder).unwrap();
        folder
    }
}
