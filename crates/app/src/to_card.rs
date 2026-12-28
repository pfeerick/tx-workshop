// SPDX-License-Identifier: GPL-3.0-or-later

//! The page that puts what is in the open `.etx` file on a radio's card. It says
//! first what will change there.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, ParentElement, PathPromptOptions,
    Render, SharedString, Styled, Subscription, Task, Window, div, prelude::*, px, uniform_list,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    scroll::ScrollableElement,
    select::Select,
    v_flex,
};
use tx_workshop_card::{Error as CardError, Recovered, recover};
use tx_workshop_etx::{
    Action, CardModel, CardOutcome, CardPlan, Destination, Error, EtxFile, FileChange, FileKind,
    Preview, RadioMatch, SettingChoice, SettingsChoice,
};
use tx_workshop_model::{Card, RadioChange, RadioType};
use tx_workshop_simulator::WorkingCard;

use crate::backups::CardBackups;
use crate::form::{self, Choice, Choices, hint};
use crate::job::{Counts, Job, Reporter, megabytes};
use crate::packs_view::{ROW, boxed, notice, section, steps};
use crate::radio_document;
use crate::radio_saving;
use crate::radio_saving::NO_BACKUPS;
use crate::session::Places;
use crate::simulators::Simulators;
use crate::transmitters::{self, Entry, Found};
use crate::workspace::sentence;

/// What the window has to do for the page.
pub enum ToCardEvent {
    /// Save the open file, and then [`compare`](ToCard::compare) it with the card
    /// in this folder.
    Compare(PathBuf),
    /// [`write`](ToCard::write), if the file is still as it was compared.
    Write,
    /// Open the card in this folder.
    Open(PathBuf),
}

pub struct ToCard {
    simulators: Entity<Simulators>,
    /// The person's transmitters, to choose a card from.
    cards: Vec<Entry>,
    folder: Option<PathBuf>,
    plan: Option<Planned>,
    job: Option<Job>,
    note: Option<SharedString>,
    error: Option<SharedString>,
    /// An earlier change to the card stopped halfway.
    is_interrupted: bool,
    /// What the simulated radio made of the settings, if it didn't keep them.
    not_kept: Vec<RadioChange>,
    /// The card has everything.
    is_done: bool,
    _simulators_observer: Subscription,
}

struct Planned {
    plan: CardPlan,
    /// What the plan started with, to go back to.
    first: Vec<Destination>,
    /// A list for each model of the file.
    destinations: Vec<Choices<Destination>>,
    _on_choice: Vec<Subscription>,
    /// Why the last choice for a model wasn't possible, and its place.
    refused: Option<(usize, SharedString)>,
    /// What the choices lead to. Empty while that is being found out for the first
    /// time.
    preview: Option<Result<Preview, SharedString>>,
    /// Finds out what the last choice leads to.
    looking: Option<Task<()>>,
    /// The person says that the folder is a card, though nothing in it does.
    is_card: bool,
    shows_settings: bool,
    shows_files: bool,
}

impl EventEmitter<ToCardEvent> for ToCard {}

fn quoted(models: &[CardModel]) -> String {
    let names = models.iter().map(|model| format!("“{}”", shown(model)));
    names.collect::<Vec<_>>().join(", ")
}

fn shown(model: &CardModel) -> &str {
    match model.name.is_empty() {
        true => &model.file,
        false => &model.name,
    }
}

/// One line about a file that changes.
fn describe(change: &FileChange) -> String {
    let path = &change.path;
    let named = |name: &Option<String>| match name.as_deref() {
        None | Some("") => "a model without a name".to_owned(),
        Some(name) => format!("“{name}”"),
    };
    match (&change.kind, change.action) {
        (FileKind::Model { new, .. }, Action::Add) => format!("New: {} ({path})", named(new)),
        (FileKind::Model { old, new }, Action::Replace) if old == new => {
            format!("Replaced: {} ({path})", named(new))
        }
        (FileKind::Model { old, new }, Action::Replace) => {
            format!("Replaced: {} by {} ({path})", named(old), named(new))
        }
        (FileKind::Model { old, .. }, Action::Remove) => {
            format!("Removed: {} ({path})", named(old))
        }
        (kind, action) => {
            let action = match action {
                Action::Add => "New",
                Action::Replace => "Replaced",
                Action::Remove => "Removed",
            };
            let kind = match kind {
                FileKind::Settings => "the radio's settings",
                FileKind::Labels => "the order of labels and models",
                FileKind::Checklist => "a checklist",
                FileKind::Picture | FileKind::Model { .. } => "a picture",
            };
            format!("{action}: {kind} ({path})")
        }
    }
}

/// How many files are added, replaced and removed.
fn summary(changes: &[FileChange]) -> String {
    let count = |action| changes.iter().filter(|it| it.action == action).count();
    let parts = [
        (count(Action::Add), "is new", "are new"),
        (count(Action::Replace), "is replaced", "are replaced"),
        (count(Action::Remove), "is removed", "are removed"),
    ];
    let parts = parts.iter().filter(|(count, ..)| *count > 0);
    let parts: Vec<_> = parts
        .map(|(count, one, more)| format!("{count} {}", if *count == 1 { one } else { more }))
        .collect();
    format!("Files on the card: {}.", parts.join(", "))
}

/// What to do before and after taking the card out.
fn afterwards(preview: Option<&Preview>, settings: &SettingsChoice) -> String {
    let mut text =
        "If this is a real card, eject it before you pull the cable or take it out.".to_owned();
    let taken = match settings {
        SettingsChoice::Changes(changes) => changes.as_slice(),
        _ => &[],
    };
    let is_port = |choice: &SettingChoice| choice.take && choice.change.group == "Serial port";
    if taken.iter().any(is_port) {
        text += " Then switch the radio off and on, as the serial ports change only then.";
    }
    if preview.is_some_and(|preview| preview.needs_calibration) {
        text += " Calibrate the sticks and knobs on the radio before you fly.";
    }
    text
}

impl Planned {
    fn takes_settings(&self) -> bool {
        match self.plan.settings() {
            SettingsChoice::Changes(changes) => changes.iter().any(|choice| choice.take),
            SettingsChoice::Whole { take, .. } => *take,
            _ => false,
        }
    }

    fn leave_settings_out(&mut self) {
        let count = match self.plan.settings() {
            SettingsChoice::Changes(changes) => changes.len(),
            SettingsChoice::Whole { is_same_radio, .. } => {
                let is_same_radio = *is_same_radio;
                let _ = self.plan.take_whole_settings(false, is_same_radio);
                0
            }
            _ => 0,
        };
        for index in 0..count {
            let _ = self.plan.take_setting(index, false);
        }
    }

    fn preview(&self) -> Option<&Preview> {
        self.preview.as_ref()?.as_ref().ok()
    }

    /// The radio that has to try the new settings, if it has to.
    fn trial(&self) -> Option<Option<&'static RadioType>> {
        let changes = self.preview()?.changes_settings();
        changes.then(|| RadioType::for_board(self.plan.board()?))
    }

    /// Whether the person has to say first that this is a card.
    fn asks_about_card(&self) -> bool {
        self.plan.radio_match() == RadioMatch::Unknown && !self.is_card
    }

    fn is_ready(&self) -> bool {
        self.looking.is_none()
            && !self.asks_about_card()
            && self.preview().is_some_and(|preview| {
                !preview.changes.is_empty() && preview.space_needed <= preview.space_free
            })
    }
}

impl ToCard {
    pub fn new(simulators: Entity<Simulators>, cx: &mut Context<Self>) -> ToCard {
        ToCard {
            cards: Vec::new(),
            folder: None,
            plan: None,
            job: None,
            note: None,
            error: None,
            is_interrupted: false,
            not_kept: Vec::new(),
            is_done: false,
            _simulators_observer: cx.observe(&simulators, |_, _, cx| cx.notify()),
            simulators,
        }
    }

    pub fn set_cards(&mut self, cards: Vec<Entry>, cx: &mut Context<Self>) {
        self.cards = cards;
        cx.notify();
    }

    /// Whether files on the card are being changed.
    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    /// The file changed, so what was found out about it is no longer true.
    pub fn forget(&mut self, cx: &mut Context<Self>) {
        // A plan that is being written has left already.
        if self.plan.take().is_some() {
            self.note = Some("You changed the file since. Compare it with the card again.".into());
        }
        cx.notify();
    }

    pub fn choose(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.plan = None;
        self.note = None;
        self.error = None;
        self.is_done = false;
        self.is_interrupted = false;
        self.folder = Some(folder.clone());
        cx.notify();
        cx.emit(ToCardEvent::Compare(folder));
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(mut folders))) => {
                    if let Some(folder) = folders.pop() {
                        this.choose(folder, cx);
                    }
                }
                Ok(Err(error)) => {
                    let text = format!("Couldn't show the folder picker: {error}");
                    this.error = Some(text.into());
                    cx.notify();
                }
                _ => {}
            })
        })
        .detach_and_log_err(cx);
    }

    /// Works on the card in the background.
    fn work<T: Send + 'static>(
        &mut self,
        what: &'static str,
        work: impl FnOnce(&Places, &Reporter) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.job.is_some() {
            return;
        }
        let places = cx.global::<Places>().clone();
        let job = Job::new(what, Counts::Bytes, cx);
        let reporter = job.reporter();
        self.job = Some(job);
        self.note = None;
        self.error = None;
        self.not_kept.clear();
        cx.notify();
        let work = cx.background_spawn(async move { work(&places, &reporter) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                this.job = None;
                done(this, result, window, cx);
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    /// Finds out what the file would change on the card.
    pub fn compare(
        &mut self,
        file: EtxFile,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.folder = Some(folder.clone());
        self.plan = None;
        self.is_done = false;
        self.work(
            "Comparing with the card",
            move |_, _| CardPlan::new(&file, &folder),
            |this, plan, window, cx| match plan {
                Ok(plan) => {
                    this.is_interrupted = false;
                    this.show_plan(plan, window, cx);
                }
                Err(error) => this.fail(error),
            },
            window,
            cx,
        );
    }

    fn show_plan(&mut self, plan: CardPlan, window: &mut Window, cx: &mut Context<Self>) {
        let mut choices = vec![
            Choice::new("Leave out", Destination::LeaveOut),
            Choice::new("As a new model", Destination::New),
        ];
        choices.extend(plan.card_models().iter().map(|model| {
            let label = format!("Replace “{}” ({})", shown(model), model.file);
            Choice::new(label, Destination::Replace(model.file.clone()))
        }));
        let first: Vec<_> = plan
            .models()
            .iter()
            .map(|it| it.destination.clone())
            .collect();
        let destinations = first.iter().map(|destination| {
            let now = Some(destination.clone());
            form::select(choices.clone(), now, true, window, cx)
        });
        let destinations: Vec<_> = destinations.collect();
        let on_choice = destinations.iter().enumerate().map(|(place, choices)| {
            cx.subscribe_in(choices, window, move |this, _, event, window, cx| {
                let gpui_component::select::SelectEvent::Confirm(chosen) = event;
                if let Some(chosen) = chosen {
                    this.send_to(place, chosen.clone(), window, cx);
                }
            })
        });
        self.plan = Some(Planned {
            _on_choice: on_choice.collect(),
            plan,
            first,
            destinations,
            refused: None,
            preview: None,
            looking: None,
            is_card: false,
            shows_settings: false,
            shows_files: false,
        });
        self.look(cx);
    }

    /// Finds out what the choices lead to.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(planned) = &mut self.plan else {
            return;
        };
        let plan = planned.plan.clone();
        let look = cx.background_spawn(async move { plan.preview() });
        planned.looking = Some(cx.spawn(async move |this, cx| {
            let preview = look.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(planned) = &mut this.plan {
                    planned.looking = None;
                    planned.preview = Some(preview.map_err(|error| sentence(&error)));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Changes a choice, and finds out what that leads to.
    fn change(&mut self, change: impl FnOnce(&mut Planned), cx: &mut Context<Self>) {
        if let Some(planned) = &mut self.plan {
            change(planned);
            self.look(cx);
        }
    }

    fn send_to(
        &mut self,
        place: usize,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(planned) = &mut self.plan else {
            return;
        };
        let model = &planned.plan.models()[place];
        let (file, before) = (model.file.clone(), model.destination.clone());
        planned.refused = None;
        if let Err(error) = planned.plan.set_destination(&file, destination) {
            planned.refused = Some((place, sentence(&error)));
            planned.destinations[place].update(cx, |choices, cx| {
                choices.set_selected_value(&before, window, cx);
            });
        }
        self.look(cx);
    }

    /// Takes all models of the file, or none.
    fn send_all(&mut self, take: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(planned) = &mut self.plan else {
            return;
        };
        planned.refused = None;
        for place in 0..planned.first.len() {
            let model = &planned.plan.models()[place];
            if take && model.destination != Destination::LeaveOut {
                continue;
            }
            let file = model.file.clone();
            let mut to = match (take, &planned.first[place]) {
                (false, _) => Destination::LeaveOut,
                (true, Destination::LeaveOut) => Destination::New,
                (true, first) => first.clone(),
            };
            // Another one may have that place by now.
            if planned.plan.set_destination(&file, to.clone()).is_err() {
                to = Destination::New;
                let _ = planned.plan.set_destination(&file, to.clone());
            }
            planned.destinations[place].update(cx, |choices, cx| {
                choices.set_selected_value(&to, window, cx);
            });
        }
        self.look(cx);
    }

    fn fail(&mut self, error: Error) {
        match error {
            Error::Change(CardError::Interrupted) => self.is_interrupted = true,
            Error::Change(CardError::Cancelled) => {
                self.note = Some("Cancelled. The card is as it was.".into());
            }
            Error::Change(error @ CardError::Changed(_)) => {
                self.plan = None;
                self.error = Some(
                    format!(
                        "{} Nothing was written. Compare with the card again.",
                        sentence(&error)
                    )
                    .into(),
                );
            }
            Error::Card(error) => {
                self.error = Some(radio_saving::explain(&error, "Nothing was written."));
            }
            error => {
                self.error = Some(format!("{} Nothing was written.", sentence(&error)).into());
            }
        }
    }

    /// Whether the simulator that has to try new settings is there.
    fn can_try(&self, planned: &Planned, cx: &App) -> bool {
        match planned.trial() {
            None => true,
            Some(radio) => radio.is_some_and(|radio| self.simulators.read(cx).has(radio)),
        }
    }

    /// Writes what was compared.
    pub fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let is_ready = |planned: &&Planned| planned.is_ready() && self.can_try(planned, cx);
        let Some(planned) = self.plan.as_ref().filter(is_ready) else {
            return;
        };
        if self.is_busy() {
            return;
        }
        let backups = CardBackups::of_card(&folder, cx);
        if let Err(error) = backups.check() {
            self.error = Some(error);
            cx.notify();
            return;
        }
        let radio = planned.trial().flatten();
        let after = afterwards(planned.preview(), planned.plan.settings());
        let plan = planned.plan.clone();
        let kept = radio.map(|radio| (radio, self.simulators.read(cx).firmware(radio)));
        self.work(
            "Writing to the card. Leave the card in",
            move |places, reporter| {
                let firmware = match kept {
                    None => None,
                    Some((radio, (firmware, changes))) => {
                        match firmware.map_or_else(|| places.load(radio), Ok) {
                            Ok(firmware) => Some((radio, firmware, changes)),
                            Err(error) => {
                                let text = format!("{} Nothing was written.", sentence(&error));
                                return (None, Err(text.into()));
                            }
                        }
                    }
                };
                let progress = &mut |step| steps(reporter, step);
                let written = match &firmware {
                    Some((_, firmware, _)) => {
                        let trial = |file: &[u8]| Ok(WorkingCard::try_settings(firmware, file)?);
                        plan.write(backups.files(), &backups.radio, Some(&trial), progress)
                    }
                    None => plan.write(backups.files(), &backups.radio, None, progress),
                };
                let written = written.map(|written| match written {
                    CardOutcome::Written { backup } => CardOutcome::Written {
                        backup: backups.files_written(backup),
                    },
                    other => other,
                });
                (firmware, Ok(written))
            },
            move |this, (firmware, written): (_, Result<_, SharedString>), _, cx| {
                if let Some((radio, firmware, changes)) = firmware {
                    (this.simulators).update(cx, |all, _| all.keep(radio, &firmware, changes));
                }
                let written = match written {
                    Ok(written) => written,
                    Err(error) => {
                        this.error = Some(error);
                        return;
                    }
                };
                match written {
                    Ok(CardOutcome::Written { backup }) => {
                        this.plan = None;
                        this.is_done = true;
                        let copies = backup
                            .map(|folder| format!(" The old files are in {}.", folder.display()));
                        let copies = copies.unwrap_or_default();
                        this.note = Some(
                            format!("Everything that you chose is on the card.{copies} {after}")
                                .into(),
                        );
                    }
                    Ok(CardOutcome::SettingsRefused) => {
                        this.error = Some(
                            "The simulated radio refused the new settings, so nothing was \
                             written. You can leave the settings out."
                                .into(),
                        );
                    }
                    Ok(CardOutcome::SettingsNotKept(changes)) => {
                        this.error = Some(
                            "The simulated radio didn't keep these settings as they are in the \
                             file, so nothing was written. Leave them out, or leave out all \
                             settings."
                                .into(),
                        );
                        this.not_kept = changes;
                    }
                    Err(error) => this.fail(error),
                }
            },
            window,
            cx,
        );
    }

    fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let backups = CardBackups::of_card(&folder, cx);
        if let Err(error) = backups.check() {
            self.error = Some(error);
            cx.notify();
            return;
        }
        self.plan = None;
        self.work(
            "Putting the card right. Leave the card in",
            move |_, _| {
                if !folder.is_dir() {
                    return Err("The card isn't there. Put it back in first.".into());
                }
                recover(&folder, backups.files()).map_err(|error| sentence(&error))
            },
            |this, recovered: Result<Recovered, SharedString>, _, _| {
                let recovered = match recovered {
                    Ok(recovered) => recovered,
                    Err(error) => {
                        this.error = Some(error);
                        return;
                    }
                };
                this.is_interrupted = false;
                let text = match recovered {
                    Recovered::NothingToDo => {
                        "The card is fine. Compare again to see whether it has everything."
                            .to_owned()
                    }
                    Recovered::Finished => "The interrupted change is now complete. Compare \
                                            again to see whether the card has everything."
                        .to_owned(),
                    Recovered::Undone { backup } => {
                        let copies = backup.map(|folder| {
                            let folder = folder.display();
                            format!(" Files that weren't as expected are in {folder}.")
                        });
                        format!(
                            "The card has its old files again, because the new ones weren't \
                             whole.{}",
                            copies.unwrap_or_default()
                        )
                    }
                };
                this.note = Some(text.into());
            },
            window,
            cx,
        );
    }

    /// Asks for a place for an `.etx` file with everything that the card has now.
    fn keep_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let place = dirs::document_dir().or_else(dirs::home_dir);
        let name = crate::etx::file_name(&format!("{} before", self.card_name(&folder)));
        let chosen = cx.prompt_for_new_path(&place.unwrap_or_default(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(path))) => path,
                _ => return Ok(()),
            };
            let path = crate::reports::with_ending(path, tx_workshop_etx::EXTENSION);
            this.update_in(cx, |this, window, cx| {
                this.work(
                    "Copying the card's models and settings",
                    move |places, _| {
                        let card = Card::open(folder)?;
                        let mut file = EtxFile::of_card(&card, &places.etx)?;
                        file.save_as(&path)?;
                        Ok(path)
                    },
                    |this, copied: Result<PathBuf, Error>, _, _| match copied {
                        Ok(path) => {
                            let path = path.display();
                            let text = format!("The card's models and settings are in {path}.");
                            this.note = Some(text.into());
                        }
                        Err(error) => {
                            let text = format!("{} The copy wasn't made.", sentence(&error));
                            this.error = Some(text.into());
                        }
                    },
                    window,
                    cx,
                );
            })
        })
        .detach_and_log_err(cx);
    }

    /// What to call the card in a folder.
    fn card_name(&self, folder: &Path) -> String {
        let is_it =
            |entry: &&Entry| entry.transmitter.folder == folder && entry.found == Found::Card;
        match self.cards.iter().find(is_it) {
            Some(entry) => entry.transmitter.label(),
            None => {
                let name = folder.file_name().unwrap_or(folder.as_os_str());
                name.to_string_lossy().into_owned()
            }
        }
    }

    // What it shows

    fn button(&self, id: &'static str, label: impl Into<SharedString>) -> Button {
        Button::new(id)
            .small()
            .outline()
            .label(label)
            .debug_selector(move || id.into())
            .disabled(self.is_busy())
    }

    fn cards(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_there = |entry: &&Entry| !matches!(entry.found, Found::Nothing | Found::NoFolder);
        let mut folders = Vec::new();
        let mut rows = Vec::new();
        for entry in self.cards.iter().filter(is_there) {
            let folder = entry.transmitter.folder.clone();
            // A card reader shows every card in the same place.
            if folders.contains(&folder) {
                continue;
            }
            let place = rows.len();
            let label = match &entry.found {
                Found::Card => entry.transmitter.label(),
                Found::OtherRadio(radio) => radio.clone(),
                Found::NoCard | Found::NoFolder | Found::Nothing => "No radio's card".to_owned(),
            };
            let chosen = self.folder.as_ref() == Some(&folder);
            let path = folder.clone();
            rows.push(
                h_flex()
                    .gap_3()
                    .py_1p5()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(label.clone())
                            .child(hint(folder.display().to_string(), cx)),
                    )
                    .child(
                        Button::new(("to-card", place))
                            .small()
                            .outline()
                            .label(if chosen { "Compare again" } else { "Compare" })
                            .accessibility_label(format!("Compare with {label}"))
                            .debug_selector(move || format!("to-card-{place}"))
                            .disabled(self.is_busy())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose(path.clone(), cx);
                            })),
                    ),
            );
            folders.push(folder);
        }
        let other = self
            .folder
            .as_ref()
            .filter(|folder| !folders.contains(folder));
        let other = other.map(|folder| {
            let path = folder.clone();
            h_flex()
                .gap_3()
                .child(div().flex_1().min_w_0().child(folder.display().to_string()))
                .child(
                    self.button("compare-again", "Compare again")
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(path.clone(), cx))),
                )
        });
        v_flex()
            .gap_2()
            .child(v_flex().children(rows))
            .children(other)
            .child(
                h_flex().child(
                    self.button("browse-card", "Choose a folder…")
                        .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                ),
            )
            .into_any_element()
    }

    fn about_radio(&self, folder: &Path, planned: &Planned, cx: &mut Context<Self>) -> AnyElement {
        let plan = &planned.plan;
        let board = plan.board().unwrap_or("radio");
        let radio = transmitters::radio_name(board);
        let text = match plan.radio_match() {
            RadioMatch::SameRadio => "The file is from the radio of this card.".to_owned(),
            RadioMatch::SameType => format!(
                "The file is from another {radio}. The card keeps its own settings unless you \
                 choose otherwise."
            ),
            RadioMatch::OtherType => format!(
                "This is the card of a {radio}, but the file is from a radio of another type. Its \
                 settings can't go on this card. Its models can, but may need changes before they \
                 work. Look at each one before you fly it."
            ),
            RadioMatch::Unknown => {
                "Nothing in this folder says which radio it is for. It can be a new card, or one \
                 with damaged settings. It can also be no card at all."
                    .to_owned()
            }
        };
        let newer = plan.is_from_newer_version().then(|| match plan.versions() {
            (Some(file), Some(card)) => form::notice(
                format!(
                    "The file is from version {file} of EdgeTX, but the card's radio has {card}. \
                     An older version may misread it. It is better to update the radio first."
                ),
                cx,
            ),
            _ => div(),
        });
        let ask = (plan.radio_match() == RadioMatch::Unknown).then(|| {
            Checkbox::new("is-card")
                .label(format!("This is a card for a {radio}"))
                .checked(planned.is_card)
                .disabled(self.is_busy())
                .on_click(cx.listener(|this, on: &bool, _, cx| {
                    if let Some(planned) = &mut this.plan {
                        planned.is_card = *on;
                        cx.notify();
                    }
                }))
        });
        let has_settings = plan.radio_match() != RadioMatch::Unknown;
        v_flex()
            .gap_2()
            .child(section("The card", cx))
            .child(hint(folder.display().to_string(), cx))
            .child(match plan.radio_match() {
                RadioMatch::OtherType => form::notice(text, cx),
                _ => div().child(text),
            })
            .children(newer)
            .children(ask.map(|ask| div().debug_selector(|| "is-card".into()).child(ask)))
            .when(has_settings, |part| {
                part.child(
                    h_flex()
                        .gap_3()
                        .child(
                            self.button("keep-copy", "Copy the card to an .etx file…")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.keep_copy(window, cx);
                                })),
                        )
                        .child(hint(
                            "The app keeps each file that it replaces anyway. This is one file \
                             with all models and settings.",
                            cx,
                        )),
                )
            })
            .into_any_element()
    }

    fn models(&self, planned: &Planned, cx: &mut Context<Self>) -> AnyElement {
        let plan = &planned.plan;
        let radio = plan.board().and_then(RadioType::for_board);
        let models = plan.models();
        let taken = models
            .iter()
            .filter(|it| it.destination != Destination::LeaveOut);
        let taken = taken.count();
        let rows = models.iter().enumerate().map(|(place, model)| {
            let refused = planned.refused.as_ref().filter(|(own, _)| *own == place);
            let missing = radio.and_then(|radio| form::missing(&model.missing, radio));
            let missing = missing.filter(|_| model.destination != Destination::LeaveOut);
            let name = match model.name.is_empty() {
                true => model.file.clone(),
                false => model.name.clone(),
            };
            v_flex()
                .py_1p5()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(name.clone())
                                .child(hint(model.file.clone(), cx)),
                        )
                        .child(
                            div()
                                .w(px(320.))
                                .flex_none()
                                .debug_selector(move || format!("destination-{place}"))
                                .child(
                                    Select::new(&planned.destinations[place])
                                        .small()
                                        .w_full()
                                        .disabled(self.is_busy())
                                        .accessibility_label(format!("What to do with {name}")),
                                ),
                        ),
                )
                .children(refused.map(|(_, text)| form::conflict(text.clone(), cx)))
                .children(missing.map(|text| form::notice(text, cx)))
        });
        let rows: Vec<_> = rows.collect();
        v_flex()
            .gap_2()
            .child(section("Models from the file", cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        self.button("take-models", "Take all")
                            .disabled(self.is_busy() || taken == models.len())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send_all(true, window, cx);
                            })),
                    )
                    .child(
                        self.button("leave-models", "Leave all out")
                            .disabled(self.is_busy() || taken == 0)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send_all(false, window, cx);
                            })),
                    )
                    .child(hint(
                        format!("{taken} of {} go to the card", models.len()),
                        cx,
                    )),
            )
            .child(v_flex().children(rows))
            .child(
                div().debug_selector(|| "files-start".into()).child(
                    Checkbox::new("files-start")
                        .small()
                        .label("The radio starts with the model that is selected in the file")
                        .checked(plan.starts_with_files_model())
                        .disabled(self.is_busy())
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            let change = |planned: &mut Planned| {
                                planned.plan.set_starts_with_files_model(on)
                            };
                            this.change(change, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    /// The models of the card that nothing takes the place of.
    fn others(&self, planned: &Planned, cx: &mut Context<Self>) -> Option<AnyElement> {
        let plan = &planned.plan;
        let is_replaced = |model: &&CardModel| {
            let mut models = plan.models().iter();
            models.any(|it| it.destination == Destination::Replace(model.file.clone()))
        };
        let others: Vec<_> = (plan.card_models().iter())
            .filter(|model| !is_replaced(model))
            .cloned()
            .collect();
        if others.is_empty() {
            return None;
        }
        let rows = others.iter().map(|model| {
            let file = model.file.clone();
            let selector = format!("remove-{file}");
            div()
                .debug_selector({
                    let selector = selector.clone();
                    move || selector
                })
                .child(
                    Checkbox::new(SharedString::from(selector))
                        .small()
                        .label(format!("{} ({file})", shown(model)))
                        .checked(plan.is_removed(&file))
                        .disabled(self.is_busy())
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            let (file, on) = (file.clone(), *on);
                            let change = move |planned: &mut Planned| {
                                let _ = planned.plan.set_removed(&file, on);
                            };
                            this.change(change, cx);
                        })),
                )
        });
        let rows: Vec<_> = rows.collect();
        Some(
            v_flex()
                .gap_2()
                .child(section("Other models on the card", cx))
                .child("They stay as they are. Tick those that you want to remove.")
                .child(v_flex().gap_1().children(rows))
                .into_any_element(),
        )
    }

    fn settings(&self, planned: &Planned, cx: &mut Context<Self>) -> AnyElement {
        let part = v_flex().gap_2().child(section("The radio's settings", cx));
        let changes = match planned.plan.settings() {
            SettingsChoice::Same => {
                return part
                    .child("The card has the same ones already.")
                    .into_any_element();
            }
            SettingsChoice::OtherType => {
                return (part
                    .child("They are for a radio of another type, so the card keeps its own."))
                .into_any_element();
            }
            SettingsChoice::Damaged => {
                return (part
                    .child("Those in the file are damaged, so they can't go on the card."))
                .into_any_element();
            }
            SettingsChoice::Whole {
                take,
                is_same_radio,
            } => {
                let (take, is_same_radio) = (*take, *is_same_radio);
                let set =
                    |id: &'static str, label: &'static str, now: bool, cx: &mut Context<Self>| {
                        div().debug_selector(move || id.into()).child(
                            Checkbox::new(id)
                                .small()
                                .label(label)
                                .checked(now)
                                .disabled(self.is_busy())
                                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                    let (take, is_same) = match id {
                                        "take-settings" => (*on, is_same_radio),
                                        _ => (take, *on),
                                    };
                                    let change = move |planned: &mut Planned| {
                                        let _ = planned.plan.take_whole_settings(take, is_same);
                                    };
                                    this.change(change, cx);
                                })),
                        )
                    };
                return part
                    .child("The card has no settings that a radio can use.")
                    .child(set(
                        "take-settings",
                        "Give it the settings of the file",
                        take,
                        cx,
                    ))
                    .when(take, |part| {
                        part.child(set(
                            "same-radio",
                            "It is for the same radio that the file is from",
                            is_same_radio,
                            cx,
                        ))
                        .child(hint(
                            "Only then does it get the calibration, the owner's ID and the \
                             Bluetooth name as well, because these belong to one radio.",
                            cx,
                        ))
                    })
                    .into_any_element();
            }
            SettingsChoice::Changes(changes) => changes,
        };
        let taken: Vec<_> = changes.iter().filter(|choice| choice.take).collect();
        let all = |id: &'static str, label: &'static str, on: bool, is_so: bool| {
            let count = changes.len();
            (self.button(id, label))
                .disabled(self.is_busy() || is_so)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let change = move |planned: &mut Planned| {
                        for index in 0..count {
                            let _ = planned.plan.take_setting(index, on);
                        }
                    };
                    this.change(change, cx);
                }))
        };
        let buttons = h_flex()
            .gap_2()
            .child(all(
                "take-changes",
                "Take all",
                true,
                taken.len() == changes.len(),
            ))
            .child(all(
                "leave-changes",
                "Leave all out",
                false,
                taken.is_empty(),
            ));
        let shows = planned.shows_settings;
        let buttons = buttons.child(
            Button::new("show-settings")
                .small()
                .ghost()
                .label(if shows {
                    "Hide settings"
                } else {
                    "Show settings"
                })
                .debug_selector(|| "show-settings".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(planned) = &mut this.plan {
                        planned.shows_settings = !planned.shows_settings;
                        cx.notify();
                    }
                })),
        );
        let names: Vec<_> = taken.iter().map(|choice| choice.change.clone()).collect();
        let mut cautions: Vec<_> = (names.iter())
            .flat_map(|change| &change.differences)
            .filter_map(|it| Some(format!("{}: {}", it.label, it.caution?)))
            .collect();
        cautions.sort_unstable();
        cautions.dedup();
        let rows = shows.then(|| {
            let rows = changes.iter().enumerate();
            let rows = rows.map(|(index, choice)| self.setting(index, choice, cx));
            v_flex().children(rows.collect::<Vec<_>>())
        });
        part.child(format!(
            "{} from those of the file. {}",
            match changes.len() {
                1 => "1 setting of the card differs".to_owned(),
                count => format!("{count} settings of the card differ"),
            },
            match names.is_empty() {
                true => "The card keeps its own.".to_owned(),
                false => format!("The card gets: {}.", radio_document::names(&names)),
            }
        ))
        .child(hint(
            "It always keeps its own calibration, owner's ID and Bluetooth name, because these \
             belong to one radio.",
            cx,
        ))
        .child(buttons)
        .children(cautions.into_iter().map(|text| form::notice(text, cx)))
        .children(rows)
        .into_any_element()
    }

    fn setting(&self, index: usize, choice: &SettingChoice, cx: &mut Context<Self>) -> gpui::Div {
        let change = &choice.change;
        let muted = cx.theme().muted_foreground;
        let title = match &change.name {
            Some(name) => format!("{}: {name}", change.group),
            None => change.group.to_owned(),
        };
        let column = |title: &'static str, value: &str| {
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_xs().text_color(muted).child(title))
                .child(value.to_owned())
        };
        let rows = change.differences.iter().map(|difference| {
            h_flex()
                .pl_6()
                .gap_4()
                .items_start()
                .child(
                    div()
                        .w(px(200.))
                        .flex_none()
                        .child(difference.label.clone()),
                )
                .child(column("On the card", &difference.before))
                .child(column("In the file", &difference.after))
        });
        v_flex()
            .gap_1()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .debug_selector(move || format!("setting-{index}"))
                    .child(
                        Checkbox::new(("setting", index))
                            .small()
                            .label(title)
                            .checked(choice.take)
                            .disabled(self.is_busy())
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                let on = *on;
                                let change = move |planned: &mut Planned| {
                                    let _ = planned.plan.take_setting(index, on);
                                };
                                this.change(change, cx);
                            })),
                    ),
            )
            .children(rows)
    }

    /// The pictures that the card has too, but other ones.
    fn pictures(&self, preview: &Preview, cx: &mut Context<Self>) -> Option<AnyElement> {
        if preview.pictures.is_empty() {
            return None;
        }
        let rows = preview.pictures.iter().map(|picture| {
            let name = picture.name.clone();
            let selector = format!("picture-{name}");
            let shown_by = match picture.shown_by.is_empty() {
                true => String::new(),
                false => format!(". Also shown by {}", picture.shown_by.join(", ")),
            };
            div()
                .debug_selector({
                    let selector = selector.clone();
                    move || selector
                })
                .child(
                    Checkbox::new(SharedString::from(selector))
                        .small()
                        .label(format!("{name}{shown_by}"))
                        .checked(picture.replace)
                        .disabled(self.is_busy())
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            let (name, on) = (name.clone(), *on);
                            let change = move |planned: &mut Planned| {
                                planned.plan.replace_picture(&name, on)
                            };
                            this.change(change, cx);
                        })),
                )
        });
        let rows: Vec<_> = rows.collect();
        Some(
            v_flex()
                .gap_1()
                .child(
                    "The card has other pictures with these names. Tick those that the file's \
                     should take the place of.",
                )
                .children(rows)
                .into_any_element(),
        )
    }

    /// What will happen, and the button for it.
    fn outcome(&self, planned: &Planned, cx: &mut Context<Self>) -> AnyElement {
        let part = v_flex()
            .gap_2()
            .child(section("What changes on the card", cx));
        let preview = match &planned.preview {
            None => return part.child(hint("Looking…", cx)).into_any_element(),
            Some(Err(error)) => {
                return (part.child(form::conflict(error.clone(), cx))).into_any_element();
            }
            Some(Ok(preview)) => preview,
        };
        if preview.changes.is_empty() {
            return part
                .child("Nothing. The card has all of this already.")
                .into_any_element();
        }
        let mut notes = Vec::new();
        let mut note = |models: &[CardModel], text: &str| {
            if !models.is_empty() {
                notes.push(format!("{} {text}", quoted(models)));
            }
        };
        note(
            &preview.lost_checklists,
            "can't show its checklist, because another model with the same name shows another one.",
        );
        note(
            &preview.kept_checklists,
            "has no checklist in the file, so it shows the one that the card has for a model with \
             this name.",
        );
        note(
            &preview.other_transmitter,
            "uses a built-in transmitter of another kind than this radio has. It stays off until \
             you choose one in the model's setup.",
        );
        if preview.needs_calibration {
            notes.push(
                "The card's settings will have no calibration, and the radio won't ask for it. \
                 Calibrate the sticks and knobs on the radio before you fly."
                    .to_owned(),
            );
        }
        let start = match &preview.starts_with {
            Some(model) => format!("The radio will start with “{}”.", shown(model)),
            None => "The radio will have no model selected.".to_owned(),
        };
        let unchanged = match preview.unchanged.len() {
            0 => String::new(),
            1 => " 1 model stays as it is.".to_owned(),
            count => format!(" {count} models stay as they are."),
        };
        let has_room = preview.space_needed <= preview.space_free;
        let space = format!(
            "This needs {} of free space for a while. The card has {}.",
            megabytes(preview.space_needed),
            megabytes(preview.space_free)
        );
        let shows = planned.shows_files;
        let count = preview.changes.len();
        let view = cx.entity();
        let files = shows.then(|| {
            let rows = uniform_list("card-files", count, move |range, _, cx| {
                let planned = view.read(cx).plan.as_ref();
                let preview = planned.and_then(Planned::preview);
                let changes = preview.and_then(|preview| preview.changes.get(range));
                let changes = changes.unwrap_or_default().iter();
                changes
                    .map(|change| h_flex().h(ROW).px_2().text_xs().child(describe(change)))
                    .collect::<Vec<_>>()
            });
            boxed(count, rows, cx)
        });
        let can_try = self.can_try(planned, cx);
        part.child(
            h_flex()
                .gap_3()
                .debug_selector(|| "card-plan".into())
                .child(summary(&preview.changes))
                .child(
                    Button::new("show-card-files")
                        .small()
                        .ghost()
                        .label(if shows { "Hide files" } else { "Show files" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(planned) = &mut this.plan {
                                planned.shows_files = !planned.shows_files;
                                cx.notify();
                            }
                        })),
                ),
        )
        .children(files)
        .child(format!("{start}{unchanged}"))
        .children(self.pictures(preview, cx))
        .children(notes.into_iter().map(|text| form::notice(text, cx)))
        .child(match has_room {
            true => hint(space, cx),
            false => form::conflict(space, cx),
        })
        .children(self.about_backups(cx))
        .when(!can_try, |part| {
            part.child(self.needs_simulator(planned, cx))
        })
        .when(planned.asks_about_card(), |part| {
            part.child(form::notice(
                "First say above that this folder is a radio's card.",
                cx,
            ))
        })
        .child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("write-card")
                        .small()
                        .primary()
                        .label("Write to the card")
                        .debug_selector(|| "write-card".into())
                        .disabled(self.is_busy() || !planned.is_ready() || !can_try)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ToCardEvent::Write))),
                )
                .child(self.button("no-card-plan", "Not now").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.plan = None;
                        this.error = None;
                        this.not_kept.clear();
                        cx.notify();
                    },
                )))
                .child(hint(
                    "The radio has to be off, or connected as a USB drive.",
                    cx,
                )),
        )
        .into_any_element()
    }

    /// Whether the person can go back.
    fn about_backups(&self, cx: &App) -> Option<gpui::Div> {
        let backups = CardBackups::of_card(self.folder.as_ref()?, cx);
        Some(match backups.are_kept() {
            true => hint("The app keeps a copy of each file that it replaces.", cx),
            false => form::notice(NO_BACKUPS, cx),
        })
    }

    /// Offers what to do without the simulator that has to try new settings.
    fn needs_simulator(&self, planned: &Planned, cx: &mut Context<Self>) -> gpui::Div {
        let radio = planned.trial().flatten();
        let simulators = self.simulators.read(cx);
        let busy = radio.and_then(|radio| simulators.busy(radio));
        let error = radio.and_then(|radio| simulators.error(radio));
        let text = match radio {
            Some(radio) => format!(
                "New settings are tried in the simulator of the {} before they go on a card, and \
                 it isn't installed.",
                radio.name
            ),
            None => "New settings are tried in a simulator before they go on a card, and there is \
                     none for this radio."
                .to_owned(),
        };
        let is_busy = busy.is_some();
        notice(false, cx)
            .child(text)
            .children(busy.map(|busy| hint(format!("{busy}…"), cx)))
            .children(error.map(|error| form::conflict(error, cx)))
            .child(
                h_flex()
                    .gap_2()
                    .children(radio.map(|radio| {
                        self.button("get-simulator", "Download the simulator")
                            .disabled(self.is_busy() || is_busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let simulators = this.simulators.clone();
                                simulators.update(cx, |all, cx| all.download(radio, cx));
                            }))
                    }))
                    .child(
                        self.button("leave-settings", "Leave the settings out")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change(Planned::leave_settings_out, cx);
                            })),
                    ),
            )
    }

    fn trouble(&self, error: SharedString, cx: &mut Context<Self>) -> gpui::Div {
        let not_kept = (!self.not_kept.is_empty()).then(|| {
            let changes = &self.not_kept;
            radio_saving::differences(changes, "In the file", "What the radio makes of it", cx)
        });
        let has_settings = self.plan.as_ref().is_some_and(Planned::takes_settings);
        notice(true, cx)
            .debug_selector(|| "card-error".into())
            .child(error)
            .when(has_settings && !self.not_kept.is_empty(), |part| {
                part.child(
                    h_flex().child(
                        self.button("without-settings", "Leave all settings out")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.error = None;
                                this.not_kept.clear();
                                this.change(Planned::leave_settings_out, cx);
                            })),
                    ),
                )
            })
            .children(not_kept)
    }
}

impl Render for ToCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cards = self.cards(cx);
        let plan = self.plan.as_ref().zip(self.folder.as_ref());
        let plan = plan.map(|(planned, folder)| {
            v_flex()
                .gap_4()
                .child(self.about_radio(folder, planned, cx))
                .child(self.models(planned, cx))
                .children(self.others(planned, cx))
                .child(self.settings(planned, cx))
                .child(self.outcome(planned, cx))
        });
        let interrupted = self.is_interrupted.then(|| {
            notice(true, cx)
                .child(
                    "A change to this card was interrupted. Put the card back in, and finish the \
                     change before you use the card in the radio.",
                )
                .child(
                    h_flex().child(
                        self.button("recover-card", "Finish the change")
                            .on_click(cx.listener(|this, _, window, cx| this.recover(window, cx))),
                    ),
                )
        });
        let note = self.note.clone().map(|note| {
            let open = self.folder.clone().filter(|_| self.is_done);
            notice(false, cx)
                .debug_selector(|| "card-note".into())
                .child(note)
                .children(open.map(|folder| {
                    h_flex().child(self.button("open-written", "Open this card").on_click(
                        cx.listener(move |_, _, _, cx| {
                            cx.emit(ToCardEvent::Open(folder.clone()));
                        }),
                    ))
                }))
        });
        let error = self.error.clone().map(|error| self.trouble(error, cx));
        let job = self.job.as_ref().map(|job| {
            job.line(
                |this: &mut Self| {
                    if let Some(job) = &this.job {
                        job.cancel();
                    }
                },
                cx,
            )
        });
        let content = v_flex()
            .gap_3()
            .max_w(px(760.))
            .child(
                "This puts models and settings of the open file on a radio's card. First you see \
                 what changes there, and nothing is written until you say so.",
            )
            .child(cards)
            .children(plan)
            // Next to the button that they are about.
            .children(interrupted)
            .children(job)
            .children(error)
            .children(note);
        div()
            .size_full()
            .text_sm()
            .p_4()
            .child(content)
            .overflow_y_scrollbar()
    }
}

#[cfg(test)]
impl ToCard {
    /// The files that would change, once that is known.
    pub fn shown_plan(&self) -> Option<String> {
        let preview = self.plan.as_ref()?.preview()?;
        let mut paths: Vec<_> = preview.changes.iter().map(|it| it.path.clone()).collect();
        paths.sort();
        Some(paths.join(", "))
    }

    pub fn leave_settings_and_remove(&mut self, file: &str, cx: &mut Context<Self>) {
        let planned = self.plan.as_mut().unwrap();
        planned.leave_settings_out();
        planned.plan.set_removed(file, true).unwrap();
        self.look(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_happens_to_each_file() {
        let change = |kind, action| FileChange {
            path: "MODELS/model1.yml".into(),
            kind,
            action,
        };
        let model = |old: Option<&str>, new: Option<&str>| FileKind::Model {
            old: old.map(str::to_owned),
            new: new.map(str::to_owned),
        };
        let all = [
            change(model(None, Some("Wing")), Action::Add),
            change(model(Some("Wing"), Some("Wing")), Action::Replace),
            change(model(Some("Plane"), Some("Wing")), Action::Replace),
            change(model(Some(""), None), Action::Remove),
            change(FileKind::Settings, Action::Replace),
        ];
        let texts = all.each_ref().map(describe);
        assert_eq!(
            texts,
            [
                "New: “Wing” (MODELS/model1.yml)",
                "Replaced: “Wing” (MODELS/model1.yml)",
                "Replaced: “Plane” by “Wing” (MODELS/model1.yml)",
                "Removed: a model without a name (MODELS/model1.yml)",
                "Replaced: the radio's settings (MODELS/model1.yml)",
            ]
        );
        assert_eq!(
            summary(&all),
            "Files on the card: 1 is new, 3 are replaced, 1 is removed."
        );
    }
}
