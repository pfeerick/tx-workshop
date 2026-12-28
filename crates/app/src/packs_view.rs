// SPDX-License-Identifier: GPL-3.0-or-later

//! The page for EdgeTX's SD card and sound packs. With a card, it also puts them
//! there.

use std::ops::ControlFlow;
use std::path::PathBuf;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, div, prelude::*, px, uniform_list,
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
use tx_workshop_model::RadioType;
use tx_workshop_packs::{
    CardPath, Error, Kind, PackStore, Plan, Recovered, Release, Releases, Result, Steps,
    StoredPack, card_version, has_voice, needs_recovery, recover, voice_folder,
};

use crate::backups::CardBackups;
use crate::download_all;
use crate::downloads::{check_line, newer_text};
use crate::form::{self, Choice, Choices, hint, labelled};
use crate::job::{Counts, Job, Reporter, megabytes};
use crate::packs::{self, Offers, Packs, language_name};
use crate::radio_document::RadioDocument;
use crate::radio_saving::NO_BACKUPS;
use crate::session::Places;
use crate::workspace::sentence;

/// The files of the card changed.
pub struct CardChanged;

pub struct PacksView {
    packs: Entity<Packs>,
    /// The radio's name in its settings.
    board: Option<String>,
    firmware: Option<String>,
    /// The only kind to show, where there is no card.
    only: Option<Kind>,
    /// To choose the radio from, without a card.
    radios: Option<Choices<&'static RadioType>>,
    offered: Option<Offered>,
    /// The packs as they were when the page last saw them.
    stored: Vec<StoredPack>,
    looks: u64,
    card: Option<OnCard>,
    is_blocked: bool,
    _subscriptions: Vec<Subscription>,
}

/// Lists of what EdgeTX offers.
struct Offered {
    releases: Choices<String>,
    voices: Choices<String>,
    /// The same voices, to say which one the card has.
    old_voices: Choices<String>,
}

/// The card that packs can go on.
struct OnCard {
    folder: PathBuf,
    radio: Entity<RadioDocument>,
    version: Option<String>,
    /// The packs to put on it.
    ticked: Vec<StoredPack>,
    plan: Option<Planned>,
    job: Option<Job>,
    note: Option<SharedString>,
    error: Option<SharedString>,
    /// A change stopped halfway.
    is_interrupted: bool,
    /// The app got to know the packs that the card had.
    knows_old_pack: bool,
    knows_old_voice: bool,
}

struct Planned {
    plan: Plan,
    /// The free space that it needs, and what there is.
    space: std::result::Result<(u64, u64), SharedString>,
    shows_files: bool,
}

impl Planned {
    fn new(plan: Plan) -> Planned {
        let mut planned = Planned {
            plan,
            space: Ok((0, 0)),
            shows_files: false,
        };
        planned.measure();
        planned
    }

    /// What it needs depends on the person's choices.
    fn measure(&mut self) {
        self.space = self.plan.space().map_err(|error| sentence(&error));
    }

    fn changes_something(&self) -> bool {
        !self.plan.added.is_empty()
            || !self.plan.replaced.is_empty()
            || self.plan.decisions.iter().any(|decision| decision.replace)
            || self.plan.leftovers.iter().any(|leftover| leftover.remove)
    }

    fn has_room(&self) -> bool {
        matches!(self.space, Ok((needed, free)) if needed <= free)
    }
}

/// A group of files in a plan that the person decides about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Decisions,
    Leftovers,
}

impl Group {
    fn len(self, plan: &Plan) -> usize {
        match self {
            Group::Decisions => plan.decisions.len(),
            Group::Leftovers => plan.leftovers.len(),
        }
    }

    fn get(self, plan: &Plan, index: usize) -> Option<(&CardPath, bool)> {
        match self {
            Group::Decisions => {
                let decision = plan.decisions.get(index)?;
                Some((&decision.file.path, decision.replace))
            }
            Group::Leftovers => {
                let leftover = plan.leftovers.get(index)?;
                Some((&leftover.path, leftover.remove))
            }
        }
    }

    fn set(self, plan: &mut Plan, index: usize, on: bool) {
        match self {
            Group::Decisions => plan.decisions[index].replace = on,
            Group::Leftovers => plan.leftovers[index].remove = on,
        }
    }
}

pub const ROW: gpui::Pixels = px(24.);
const MOST_ROWS: usize = 8;

impl EventEmitter<CardChanged> for PacksView {}

/// Of two card packs, or two voices for one language, only one can be on a card.
fn excludes(one: &StoredPack, other: &StoredPack) -> bool {
    one.kind == other.kind && one.language() == other.language()
}

/// Ticks a pack instead of those that can't go with it.
pub fn tick(ticked: &mut Vec<StoredPack>, pack: &StoredPack) {
    ticked.retain(|other| !excludes(other, pack));
    ticked.push(pack.clone());
}

pub fn counted(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        count => format!("{count} {what}s"),
    }
}

/// Finds the pack that a card says it has, and remembers its files.
fn learn_pack(store: &PackStore, version: &str, board: &str, reporter: &Reporter) -> Result<()> {
    let progress = &mut |step| packs::report(reporter, step);
    let releases = store.releases(Kind::Card, progress)?;
    let release = releases.named(version).ok_or(Error::NotOffered)?;
    let offer = store.card(release, board, progress)?;
    store.learn(&offer, progress)
}

/// The same for a voice. Its release is most likely that of the card's pack.
fn learn_voice(
    store: &PackStore,
    version: Option<&str>,
    name: &str,
    reporter: &Reporter,
) -> Result<()> {
    let progress = &mut |step| packs::report(reporter, step);
    let releases = store.releases(Kind::Voice, progress)?;
    let release = releases.fitting(version).ok_or(Error::NotOffered)?;
    let voices = store.voices(release, progress)?;
    let voice = voices.iter().find(|voice| voice.offer.name == name);
    store.learn(&voice.ok_or(Error::NotOffered)?.offer, progress)
}

fn release_choices(cards: &Releases, fitting: Option<&Release>) -> Vec<Choice<String>> {
    let releases = cards.all().iter();
    let choices = releases.map(|release| {
        let mut label = match release.is_development() {
            true => "Follows EdgeTX's development".to_owned(),
            false => release.tag.clone(),
        };
        if Some(release) == fitting {
            label += " (recommended)";
        }
        Choice::new(label, release.tag.clone())
    });
    choices.collect()
}

fn offered(offers: &Offers, language: &str, window: &mut Window, cx: &mut App) -> Offered {
    let fitting = offers.cards.fitting(offers.firmware.as_deref());
    let releases = release_choices(&offers.cards, fitting);
    let fitting = fitting.map(|release| release.tag.clone());
    let voices = || {
        offers.voices.iter().map(|voice| {
            let about = voice.description.as_deref().unwrap_or(&voice.offer.name);
            let label = format!("{}: {about}", voice.language_name);
            Choice::new(label, voice.offer.name.clone())
        })
    };
    let mut in_language = offers.voices.iter();
    let voice = in_language.find(|voice| voice.language == language);
    let voice = voice.map(|voice| voice.offer.name.clone());
    Offered {
        releases: form::select(releases, fitting, false, window, cx),
        voices: form::select(voices(), voice, true, window, cx),
        old_voices: form::select(voices(), None, true, window, cx),
    }
}

impl PacksView {
    /// To get packs of one kind without a card.
    pub fn new(
        packs: Entity<Packs>,
        kind: Kind,
        radio: &'static RadioType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PacksView {
        let mut radios = RadioType::ALL.to_vec();
        radios.sort_by_key(|radio| radio.name.to_lowercase());
        let radios = radios.iter().map(|radio| Choice::new(radio.name, *radio));
        let radios = form::select(radios, Some(radio), true, window, cx);
        let chosen = form::on_choice(&radios, cx, |this: &mut Self, radio, cx| {
            this.board = Some(radio.board.to_owned());
            cx.notify();
        });
        let mut this = PacksView::start(packs, Some(radio.board.to_owned()), None, window, cx);
        // A voice is for all of them.
        this.radios = (kind == Kind::Card).then_some(radios);
        this.only = Some(kind);
        this._subscriptions.push(chosen);
        this
    }

    pub fn of_card(
        packs: Entity<Packs>,
        folder: PathBuf,
        radio: Entity<RadioDocument>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PacksView {
        let settings = radio.read(cx).settings();
        let (board, firmware) = (settings.board(), settings.version());
        let (board, firmware) = (board.map(str::to_owned), firmware.map(str::to_owned));
        let mut this = PacksView::start(packs, board, firmware, window, cx);
        this._subscriptions
            .push(cx.observe(&radio, |_, _, cx| cx.notify()));
        let mut card = OnCard {
            version: card_version(&folder),
            is_interrupted: needs_recovery(&folder),
            folder,
            radio,
            ticked: Vec::new(),
            plan: None,
            job: None,
            note: None,
            error: None,
            knows_old_pack: false,
            knows_old_voice: false,
        };
        let language = card.language(cx);
        for pack in this.for_card(cx) {
            if pack.language().is_none_or(|other| other == language) {
                tick(&mut card.ticked, &pack);
            }
        }
        this.card = Some(card);
        // The lists prefer the radio's language.
        this.follow_packs(window, cx);
        this
    }

    fn start(
        packs: Entity<Packs>,
        board: Option<String>,
        firmware: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PacksView {
        let follow = cx.observe_in(&packs, window, |this, _, window, cx| {
            this.follow_packs(window, cx);
        });
        let mut this = PacksView {
            board,
            firmware,
            only: None,
            radios: None,
            offered: None,
            stored: packs.read(cx).stored.clone(),
            looks: 0,
            card: None,
            is_blocked: false,
            packs,
            _subscriptions: vec![follow],
        };
        this.follow_packs(window, cx);
        this
    }

    /// Whether the card's change was interrupted, so that the person should see
    /// this page.
    pub fn is_interrupted(&self) -> bool {
        self.card.as_ref().is_some_and(|card| card.is_interrupted)
    }

    /// Another page's change to the card was interrupted, and can be finished here.
    pub fn interrupted(&mut self, cx: &mut Context<Self>) {
        if let Some(card) = &mut self.card {
            card.is_interrupted = true;
            card.plan = None;
        }
        cx.notify();
    }

    /// Whether files on the card are being read or changed.
    pub fn is_writing(&self) -> bool {
        self.card.as_ref().is_some_and(|card| card.job.is_some())
    }

    /// Another page changes the card's files.
    pub fn set_blocked(&mut self, is_blocked: bool, cx: &mut Context<Self>) {
        self.is_blocked = is_blocked;
        if let Some(card) = &mut self.card {
            // It is about the card as it was.
            card.plan = None;
        }
        cx.notify();
    }

    /// The downloaded packs that can go on the card.
    fn for_card(&self, cx: &App) -> Vec<StoredPack> {
        let board = self.board.as_deref().unwrap_or_default();
        self.packs.read(cx).for_radio(board)
    }

    fn follow_packs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let packs = self.packs.clone();
        let looks = packs.read(cx).looks;
        if self.looks != looks || (self.offered.is_none() && looks > 0) {
            self.looks = looks;
            let language = self.card.as_ref().map_or("en", |card| card.language(cx));
            packs.update(cx, |packs, cx| {
                let offers = packs.offers.as_ref();
                let offers = offers.filter(|offers| offers.firmware == self.firmware);
                self.offered = offers.map(|offers| offered(offers, language, window, cx));
            });
        }
        if packs.read(cx).stored != self.stored {
            let stored = packs.read(cx).stored.clone();
            let fitting = self.for_card(cx);
            if let Some(card) = &mut self.card {
                card.ticked.retain(|pack| stored.contains(pack));
                // The person just got it for this card.
                let new = fitting.iter().filter(|pack| !self.stored.contains(pack));
                new.for_each(|pack| tick(&mut card.ticked, pack));
                card.plan = None;
            }
            self.stored = stored;
        }
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let firmware = self.firmware.clone();
        self.packs.update(cx, |packs, cx| packs.look(firmware, cx));
    }

    fn download_card(&mut self, cx: &mut Context<Self>) {
        let (Some(offered), Some(board)) = (&self.offered, self.board.clone()) else {
            return;
        };
        let tag = offered.releases.read(cx).selected_value().cloned();
        self.packs.update(cx, |packs, cx| {
            let releases = packs.offers.as_ref().map(|offers| offers.cards.all());
            let mut releases = releases.unwrap_or_default().iter();
            let release = releases.find(|release| Some(&release.tag) == tag.as_ref());
            if let Some(release) = release.cloned() {
                packs.download_card(release, board, cx);
            }
        });
    }

    fn download_voice(&mut self, cx: &mut Context<Self>) {
        let Some(offered) = &self.offered else { return };
        let name = offered.voices.read(cx).selected_value().cloned();
        self.packs.update(cx, |packs, cx| {
            let voices = packs.offers.as_ref().map(|offers| offers.voices.iter());
            let voice = voices.and_then(|mut voices| {
                voices.find(|voice| Some(&voice.offer.name) == name.as_ref())
            });
            if let Some(voice) = voice.cloned() {
                packs.download_voice(voice, cx);
            }
        });
    }

    // On the card

    /// Works on the card in the background.
    fn work<T: Send + 'static>(
        &mut self,
        what: &'static str,
        counts: Counts,
        work: impl FnOnce(&Places, &Reporter) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let places = cx.global::<Places>().clone();
        let Some(card) = &mut self.card else { return };
        if card.job.is_some() {
            return;
        }
        let job = Job::new(what, counts, cx);
        let reporter = job.reporter();
        card.job = Some(job);
        card.note = None;
        card.error = None;
        cx.notify();
        let work = cx.background_spawn(async move { work(&places, &reporter) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(card) = &mut this.card {
                    card.job = None;
                }
                done(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Finds out what the ticked packs would change.
    fn compare(&mut self, cx: &mut Context<Self>) {
        let Some(card) = &mut self.card else { return };
        card.plan = None;
        let folder = card.folder.clone();
        let mut ticked = card.ticked.clone();
        ticked.sort_by_key(|pack| pack.kind == Kind::Voice);
        self.work(
            "Comparing with the card",
            Counts::Files,
            move |places, reporter| {
                let store = PackStore::new(&places.packs);
                let packs = ticked.iter().map(|pack| store.open(pack));
                let packs = packs.collect::<Result<_>>()?;
                let progress = &mut |step| steps(reporter, step);
                Plan::new(&folder, packs, &store.known(), progress)
            },
            |this, plan, _| {
                let Some(card) = &mut this.card else { return };
                match plan {
                    Ok(plan) => card.plan = Some(Planned::new(plan)),
                    Err(error) => card.fail(error),
                }
            },
            cx,
        );
    }

    fn write(&mut self, cx: &mut Context<Self>) {
        let Some(card) = &mut self.card else { return };
        let backups = CardBackups::of_card(&card.folder, cx);
        if let Err(error) = backups.check() {
            card.error = Some(error);
            cx.notify();
            return;
        }
        let Some(planned) = card.plan.take() else {
            return;
        };
        self.work(
            "Putting the files on the card. Leave the card in",
            Counts::Bytes,
            move |_, reporter| {
                let progress = &mut |step| steps(reporter, step);
                let written = planned.plan.write(backups.files(), progress);
                let written = written.map(|written| backups.files_written(written.backup));
                (planned, written)
            },
            |this, (planned, written), cx| {
                let Some(card) = &mut this.card else { return };
                match written {
                    Ok(backup) => {
                        card.version = card_version(&card.folder);
                        let copies = backup.map(|folder| {
                            let folder = folder.display();
                            format!(" The files that they replaced are in {folder}.")
                        });
                        card.note = Some(
                            format!(
                                "The packs are on the card.{} If this is a real card, eject it \
                                 before you take it out.",
                                copies.unwrap_or_default()
                            )
                            .into(),
                        );
                        cx.emit(CardChanged);
                    }
                    Err(error) => {
                        // Otherwise the card isn't as it was compared.
                        if matches!(error, Error::Cancelled | Error::NoSpace { .. }) {
                            card.plan = Some(planned);
                        }
                        card.fail(error);
                    }
                }
            },
            cx,
        );
    }

    fn recover(&mut self, cx: &mut Context<Self>) {
        let Some(card) = &self.card else { return };
        let folder = card.folder.clone();
        let backups = CardBackups::of_card(&folder, cx);
        if let (Err(error), Some(card)) = (backups.check(), &mut self.card) {
            card.error = Some(error);
            cx.notify();
            return;
        }
        self.work(
            "Putting the card right. Leave the card in",
            Counts::Files,
            move |_, _| recover(&folder, backups.files()),
            |this, recovered, cx| {
                let Some(card) = &mut this.card else { return };
                let recovered = match recovered {
                    Ok(recovered) => recovered,
                    Err(error) => return card.fail(error),
                };
                card.is_interrupted = false;
                card.plan = None;
                card.version = card_version(&card.folder);
                let note = match recovered {
                    Recovered::NothingToDo => "The card is fine. Compare again to see what it \
                                               still needs."
                        .to_owned(),
                    Recovered::Finished => "The packs are now on the card.".to_owned(),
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
                card.note = Some(note.into());
                cx.emit(CardChanged);
            },
            cx,
        );
    }

    /// Gets to know a pack that the card had before, then compares again.
    fn learn(
        &mut self,
        work: impl FnOnce(&PackStore, &Reporter) -> Result<()> + Send + 'static,
        learned: fn(&mut OnCard),
        cx: &mut Context<Self>,
    ) {
        self.work(
            "Downloading the card's old pack",
            Counts::Bytes,
            move |places, reporter| work(&PackStore::new(&places.packs), reporter),
            move |this, result, cx| {
                let Some(card) = &mut this.card else { return };
                match result {
                    Ok(()) => {
                        learned(card);
                        this.compare(cx);
                    }
                    Err(error) => card.fail(error),
                }
            },
            cx,
        );
    }

    fn learn_pack(&mut self, cx: &mut Context<Self>) {
        let version = self.card.as_ref().and_then(|card| card.version.clone());
        let (Some(version), Some(board)) = (version, self.board.clone()) else {
            return;
        };
        self.learn(
            move |store, reporter| learn_pack(store, &version, &board, reporter),
            |card| card.knows_old_pack = true,
            cx,
        );
    }

    fn learn_voice(&mut self, cx: &mut Context<Self>) {
        let (Some(offered), Some(card)) = (&self.offered, &self.card) else {
            return;
        };
        let Some(name) = offered.old_voices.read(cx).selected_value().cloned() else {
            return;
        };
        let version = card.version.clone();
        self.learn(
            move |store, reporter| learn_voice(store, version.as_deref(), &name, reporter),
            |card| card.knows_old_voice = true,
            cx,
        );
    }

    fn choose(&mut self, group: Group, index: usize, on: bool, cx: &mut Context<Self>) {
        self.choose_all(group, index..index + 1, on, cx);
    }

    fn choose_all(
        &mut self,
        group: Group,
        files: std::ops::Range<usize>,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let planned = self.card.as_mut().and_then(|card| card.plan.as_mut());
        if let Some(planned) = planned {
            files.for_each(|index| group.set(&mut planned.plan, index, on));
            planned.measure();
            cx.notify();
        }
    }

    // Drawing

    fn shows(&self, kind: Kind) -> bool {
        self.only.is_none_or(|only| only == kind)
    }

    fn is_busy(&self, cx: &App) -> bool {
        self.is_blocked
            || self.packs.read(cx).is_busy()
            || self.card.as_ref().is_some_and(|card| card.job.is_some())
    }

    /// What EdgeTX offers, or a button to find out.
    fn offers(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_busy = self.is_busy(cx);
        let Some(offered) = &self.offered else {
            return h_flex()
                .gap_3()
                .child(
                    Button::new("look")
                        .small()
                        .primary()
                        .label("See what EdgeTX offers")
                        .debug_selector(|| "look".into())
                        .disabled(is_busy)
                        .on_click(cx.listener(|this, _, _, cx| this.look(cx))),
                )
                .child(hint("This asks EdgeTX's pages on GitHub.", cx))
                .into_any_element();
        };
        let has_board = self.board.is_some() && self.shows(Kind::Card);
        let download = |id: &'static str| {
            (Button::new(id).small().outline().label("Download"))
                .debug_selector(move || id.into())
                .disabled(is_busy)
        };
        let row = |list: AnyElement, button: Button| {
            h_flex()
                .gap_3()
                .child(div().w(px(380.)).child(list))
                .child(button)
        };
        let releases = Select::new(&offered.releases)
            .small()
            .w_full()
            .accessibility_label("Release of the SD card pack");
        let voices = Select::new(&offered.voices)
            .small()
            .w_full()
            .accessibility_label("Voice");
        v_flex()
            .gap_3()
            .when(has_board, |offers| {
                offers.child(labelled(
                    "SD card pack, with scripts, widgets and themes",
                    row(
                        releases.into_any_element(),
                        download("download-card")
                            .accessibility_label("Download the SD card pack")
                            .on_click(cx.listener(|this, _, _, cx| this.download_card(cx))),
                    ),
                    cx,
                ))
            })
            .when(self.shows(Kind::Voice), |offers| {
                offers.child(labelled(
                    "Voice, for what the radio says",
                    row(
                        voices.into_any_element(),
                        download("download-voice")
                            .accessibility_label("Download the voice")
                            .on_click(cx.listener(|this, _, _, cx| this.download_voice(cx))),
                    ),
                    cx,
                ))
            })
            .into_any_element()
    }

    /// Gets the packs for all sizes of screen.
    fn all_cards(&self, cx: &mut Context<Self>) -> AnyElement {
        let releases = self
            .offered
            .as_ref()
            .map(|offered| offered.releases.clone());
        let chosen = releases.as_ref();
        let chosen = chosen.and_then(|list| list.read(cx).selected_value().cloned());
        let about = match chosen {
            Some(tag) if tag == "latest" => {
                "From the release that follows EdgeTX's development, as chosen above.".to_owned()
            }
            Some(tag) => format!("From {tag}, as chosen above."),
            None => "From EdgeTX's newest release.".to_owned(),
        };
        let before = move |packs: &mut Packs, cx: &App| {
            let releases = releases.as_ref();
            packs.all_from = releases.and_then(|list| list.read(cx).selected_value().cloned());
        };
        let label = "Download the packs for all radios";
        download_all::part(&self.packs, label, about, before, cx)
    }

    /// One downloaded pack. With a card, it can be ticked.
    fn stored_row(&self, index: usize, pack: &StoredPack, cx: &mut Context<Self>) -> AnyElement {
        let is_busy = self.is_busy(cx);
        let title = packs::title(pack);
        let button = |action: &'static str, label: &'static str| {
            Button::new((action, index))
                .small()
                .outline()
                .label(label)
                .accessibility_label(format!("{label}, {title}"))
                .debug_selector(move || format!("{action}-{index}"))
                .disabled(is_busy)
        };
        let fits = pack.is_for(self.board.as_deref().unwrap_or_default());
        let name = match &self.card {
            Some(card) if fits => {
                let is_ticked = card.ticked.contains(pack);
                let pack = pack.clone();
                Checkbox::new(("pack", index))
                    .label(title.clone())
                    .checked(is_ticked)
                    .disabled(is_busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(card) = &mut this.card {
                            match is_ticked {
                                true => card.ticked.retain(|other| *other != pack),
                                false => tick(&mut card.ticked, &pack),
                            }
                            card.plan = None;
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            }
            _ => div().child(title.clone()).into_any_element(),
        };
        let radios = match pack.kind {
            Kind::Card => format!(". For {}", packs::radio_names(pack)),
            Kind::Voice => String::new(),
        };
        let has_newer = self.packs.read(cx).has_newer(pack);
        let about = format!(
            "{}, {}{radios}{}",
            packs::release_line(pack),
            megabytes(pack.bytes),
            newer_text(has_newer)
        );
        let (update, remove) = (pack.clone(), pack.clone());
        h_flex()
            .gap_3()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(move || format!("pack-{index}"))
                    .child(name)
                    .child(hint(about, cx)),
            )
            .child(
                button("update-pack", "Update")
                    .when(has_newer == Some(true), |button| button.primary())
                    .disabled(is_busy || has_newer == Some(false))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let pack = update.clone();
                        this.packs.update(cx, |packs, cx| packs.update(pack, cx));
                    })),
            )
            .child(
                button("remove-pack", "Remove").on_click(cx.listener(move |this, _, _, cx| {
                    let pack = remove.clone();
                    this.packs.update(cx, |packs, cx| packs.remove(pack, cx));
                })),
            )
            .into_any_element()
    }

    fn card_part(&self, card: &OnCard, cx: &mut Context<Self>) -> AnyElement {
        let is_busy = self.is_busy(cx);
        let language = card.language(cx);
        let has = match &card.version {
            Some(version) => format!("The card has the SD card pack of version {version}."),
            None => "The card doesn't say which SD card pack it has.".to_owned(),
        };
        let voice = match has_voice(&card.folder, language) {
            true => format!("It has a voice for {}.", language_name(language)),
            false => format!(
                "It has no voice for {}, which the radio is set to speak.",
                language_name(language)
            ),
        };
        let other_voice = card.ticked.iter().find_map(StoredPack::language);
        let other_voice = other_voice
            .filter(|_| !(card.ticked.iter()).any(|pack| pack.language() == Some(language)));
        let has_plan = card.plan.is_some();
        v_flex()
            .gap_3()
            .child(section("On this card", cx))
            .child(format!("{has} {voice}"))
            .children(other_voice.map(|other| {
                hint(
                    format!(
                        "The radio only uses the {} voice after you change its voice language in \
                         the radio's settings.",
                        language_name(other)
                    ),
                    cx,
                )
            }))
            .when(card.is_interrupted, |part| {
                part.child(
                    notice(false, cx)
                        .child(
                            "An earlier change to this card was interrupted. Put the card back \
                             in, and finish it before you use the card in the radio.",
                        )
                        .child(
                            h_flex().child(
                                Button::new("recover")
                                    .small()
                                    .primary()
                                    .label("Finish the change")
                                    .debug_selector(|| "recover".into())
                                    .disabled(is_busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.recover(cx))),
                            ),
                        ),
                )
            })
            .children(card.note.clone().map(|note| notice(false, cx).child(note)))
            .children(
                card.error
                    .clone()
                    .map(|error| notice(true, cx).child(error)),
            )
            .children((card.job.as_ref()).map(|job| {
                job.line(
                    |this: &mut Self| {
                        if let Some(job) = this.card.as_ref().and_then(|card| card.job.as_ref()) {
                            job.cancel();
                        }
                    },
                    cx,
                )
            }))
            .when(
                !has_plan && card.job.is_none() && !card.is_interrupted,
                |part| {
                    part.child(
                        h_flex()
                            .gap_3()
                            .child(
                                Button::new("compare")
                                    .small()
                                    .primary()
                                    .label("Compare with the card")
                                    .debug_selector(|| "compare".into())
                                    .disabled(is_busy || card.ticked.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| this.compare(cx))),
                            )
                            .child(hint(
                                match card.ticked.is_empty() {
                                    true => "First download a pack above, and tick it.",
                                    false => {
                                        "This shows what the ticked packs would change. It doesn't \
                                     change anything yet."
                                    }
                                },
                                cx,
                            )),
                    )
                },
            )
            .children(card.plan.as_ref().map(|plan| self.plan(card, plan, cx)))
            .into_any_element()
    }

    fn plan(&self, card: &OnCard, planned: &Planned, cx: &mut Context<Self>) -> AnyElement {
        let is_busy = self.is_busy(cx);
        let plan = &planned.plan;
        let (added, replaced) = (plan.added.len(), plan.replaced.len());
        let files = added + replaced;
        let shows_files = planned.shows_files;
        let space = match &planned.space {
            Ok((needed, free)) if needed > free => notice(true, cx).child(format!(
                "The card needs {} of free space for this, but has only {}.",
                megabytes(*needed),
                megabytes(*free)
            )),
            Ok((needed, free)) => hint(
                format!(
                    "This needs {} of free space for a while. The card has {}.",
                    megabytes(*needed),
                    megabytes(*free)
                ),
                cx,
            ),
            Err(error) => notice(true, cx).child(error.clone()),
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .debug_selector(|| "plan".into())
                    .child(format!(
                        "{} and {} from the packs. {} the same on the card already.",
                        counted(added, "new file"),
                        counted(replaced, "newer file"),
                        match plan.unchanged {
                            0 => "None are".to_owned(),
                            1 => "1 is".to_owned(),
                            count => format!("{count} are"),
                        }
                    ))
                    .when(files > 0, |line| {
                        line.child(
                            Button::new("show-files")
                                .small()
                                .ghost()
                                .label(if shows_files {
                                    "Hide files"
                                } else {
                                    "Show files"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let card = this.card.as_mut();
                                    if let Some(plan) = card.and_then(|card| card.plan.as_mut()) {
                                        plan.shows_files = !plan.shows_files;
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            )
            .when(shows_files, |part| part.child(self.file_list(files, cx)))
            .child(hint(
                "Your models, the radio's settings and files that aren't in the packs stay as \
                 they are.",
                cx,
            ))
            .when(!plan.decisions.is_empty(), |part| {
                part.child(self.group(
                    Group::Decisions,
                    plan,
                    format!(
                        "{} on the card differ from the packs. You may have changed them, or they \
                         come from a pack that the app doesn't know. {}",
                        counted(plan.decisions.len(), "file"),
                        match CardBackups::of_card(&card.folder, cx).are_kept() {
                            true => "The app keeps a copy of each one that it replaces.",
                            false => NO_BACKUPS,
                        }
                    ),
                    ("Keep them all", "Replace them all"),
                    cx,
                ))
                .children(self.old_packs(card, plan, cx))
            })
            .when(!plan.leftovers.is_empty(), |part| {
                part.child(self.group(
                    Group::Leftovers,
                    plan,
                    format!(
                        "{} from an older pack or another voice. The new packs don't have them, \
                         but a model may still use them.",
                        counted(plan.leftovers.len(), "file")
                    ),
                    ("Keep them all", "Remove them all"),
                    cx,
                ))
            })
            .when(planned.changes_something(), |part| part.child(space))
            .when(!planned.changes_something(), |part| {
                part.child("There is nothing to do. The card stays as it is.")
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("write-packs")
                            .small()
                            .primary()
                            .label("Put them on the card")
                            .debug_selector(|| "write-packs".into())
                            .disabled(
                                is_busy || !planned.changes_something() || !planned.has_room(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.write(cx))),
                    )
                    .child(
                        Button::new("drop-plan")
                            .small()
                            .outline()
                            .label("Not now")
                            .disabled(is_busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(card) = &mut this.card {
                                    card.plan = None;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .into_any_element()
    }

    /// Offers to find out which files are EdgeTX's own, unchanged.
    fn old_packs(&self, card: &OnCard, plan: &Plan, cx: &mut Context<Self>) -> Option<AnyElement> {
        let is_busy = self.is_busy(cx);
        let is_sound = |path: &CardPath| path.to_string().to_lowercase().starts_with("sounds/");
        let mut paths = plan.decisions.iter().map(|decision| &decision.file.path);
        let sounds = paths.clone().any(is_sound) && !card.knows_old_voice;
        let others = paths.any(|path| !is_sound(path)) && !card.knows_old_pack;
        let version = card.version.as_ref().filter(|_| others);
        if !sounds && version.is_none() {
            return None;
        }
        let voices = self.offered.as_ref().filter(|_| sounds);
        Some(
            notice(false, cx)
                .child(
                    "The app can download the packs that the card has now, to tell which of these \
                     files nobody changed. It doesn't keep those packs.",
                )
                .children(version.map(|version| {
                    h_flex().child(
                        Button::new("learn-pack")
                            .small()
                            .outline()
                            .label(format!("Check with the pack of version {version}"))
                            .disabled(is_busy)
                            .on_click(cx.listener(|this, _, _, cx| this.learn_pack(cx))),
                    )
                }))
                .children(voices.map(|offered| {
                    h_flex()
                        .items_end()
                        .gap_3()
                        .child(
                            labelled(
                                "Which voice does the card have?",
                                Select::new(&offered.old_voices)
                                    .small()
                                    .w_full()
                                    .accessibility_label("Voice on the card"),
                                cx,
                            )
                            .w(px(380.)),
                        )
                        .child(
                            Button::new("learn-voice")
                                .small()
                                .outline()
                                .label("Check with this voice")
                                .disabled(is_busy)
                                .on_click(cx.listener(|this, _, _, cx| this.learn_voice(cx))),
                        )
                }))
                .when(sounds && self.offered.is_none(), |part| {
                    part.child(hint(
                        "To check the sounds, first see above what EdgeTX offers.",
                        cx,
                    ))
                })
                .into_any_element(),
        )
    }

    /// Files to decide about, with one choice for all of them.
    fn group(
        &self,
        group: Group,
        plan: &Plan,
        text: String,
        (keep, change): (&'static str, &'static str),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = group.len(plan);
        let chosen = (0..count).filter(|index| group.get(plan, *index).is_some_and(|(_, on)| on));
        let chosen = chosen.count();
        let is_busy = self.is_busy(cx);
        let all = |id: &'static str, label, on: bool, is_so: bool| {
            Button::new(id)
                .small()
                .outline()
                .label(label)
                .debug_selector(move || id.into())
                .disabled(is_busy || is_so)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_all(group, 0..count, on, cx);
                }))
        };
        let (keep_id, change_id) = match group {
            Group::Decisions => ("keep-mine", "replace-all"),
            Group::Leftovers => ("keep-old", "remove-old"),
        };
        let buttons = h_flex()
            .gap_2()
            .child(all(keep_id, keep, false, chosen == 0))
            .child(all(change_id, change, true, chosen == count))
            .child(hint(format!("{chosen} of {count} ticked"), cx));
        let view = cx.entity();
        let rows = uniform_list(keep_id, count, move |range, _, cx| {
            let read = view.read(cx);
            let plan = read.card.as_ref().and_then(|card| card.plan.as_ref());
            let files: Vec<_> = range
                .filter_map(|index| {
                    let (path, on) = group.get(&plan?.plan, index)?;
                    Some((index, path.to_string(), on))
                })
                .collect();
            (files.into_iter())
                .map(|(index, path, on)| {
                    let view = view.clone();
                    div().h(ROW).px_2().child(
                        Checkbox::new((change_id, index))
                            .small()
                            .label(path)
                            .checked(on)
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| this.choose(group, index, !on, cx));
                            }),
                    )
                })
                .collect::<Vec<_>>()
        });
        v_flex()
            .gap_2()
            .child(text)
            .child(buttons)
            .child(boxed(count, rows, cx))
            .into_any_element()
    }

    /// The new and the newer files.
    fn file_list(&self, count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let rows = uniform_list("files", count, move |range, _, cx| {
            let card = view.read(cx).card.as_ref();
            let plan = card.and_then(|card| card.plan.as_ref());
            let files = plan.map(|plan| plan.plan.added.iter().chain(&plan.plan.replaced));
            let files = files.into_iter().flatten().skip(range.start);
            (files.take(range.len()))
                .map(|file| {
                    let size = megabytes(file.bytes);
                    (h_flex().h(ROW).px_2().text_xs()).child(format!("{}, {size}", file.path))
                })
                .collect::<Vec<_>>()
        });
        boxed(count, rows, cx)
    }
}

impl OnCard {
    /// The folder of the voice that the radio uses.
    fn language(&self, cx: &App) -> &'static str {
        let settings = self.radio.read(cx).settings();
        voice_folder(settings.voice_language().unwrap_or("en"))
    }

    fn fail(&mut self, error: Error) {
        match error {
            Error::Cancelled => {
                self.note = Some("Cancelled. The card is as it was.".into());
            }
            Error::Interrupted => self.is_interrupted = true,
            error => self.error = Some(sentence(&error)),
        }
    }
}

pub fn steps(reporter: &Reporter, steps: Steps) -> ControlFlow<()> {
    reporter.report(steps.done, Some(steps.total))
}

pub fn boxed(count: usize, rows: gpui::UniformList, cx: &App) -> gpui::Div {
    div()
        .py_1()
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .child(rows.h(ROW * count.min(MOST_ROWS) as f32))
}

pub fn section(title: &'static str, cx: &App) -> gpui::Div {
    div()
        .pt_3()
        .border_t_1()
        .border_color(cx.theme().border)
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(title)
}

pub fn notice(is_error: bool, cx: &App) -> gpui::Div {
    let theme = cx.theme();
    let color = match is_error {
        true => theme.danger.opacity(0.12),
        false => theme.accent,
    };
    v_flex().gap_2().p_2().rounded(theme.radius).bg(color)
}

impl Render for PacksView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let offers = self.offers(cx);
        let stored = self.stored.iter().enumerate();
        let stored: Vec<_> = stored
            .filter(|(_, pack)| self.shows(pack.kind))
            .map(|(index, pack)| self.stored_row(index, pack, cx))
            .collect();
        let card = self.card.as_ref().map(|card| self.card_part(card, cx));
        let packs = self.packs.clone();
        let packs = packs.read(cx);
        let error = packs.error.clone();
        let (is_checking, check_error) = (packs.is_checking, packs.check_error.clone());
        let check = check_line(&self.packs, is_checking, check_error, Packs::check, cx);
        let error = error.map(|error| notice(true, cx).child(error));
        let line = self.packs.update(cx, |packs, cx| {
            let job = packs.job.as_ref()?;
            Some(job.line(Packs::cancel, cx))
        });
        let all = match self.only {
            Some(Kind::Card) => Some(self.all_cards(cx)),
            // It keeps the buttons of this page from working.
            _ => download_all::progress(&self.packs, cx),
        };
        let page = |id: &'static str, label: &'static str, kind: Kind| {
            (Button::new(id).small().link().label(label))
                .on_click(move |_, _, cx| cx.open_url(&kind.page()))
        };
        let radios = self.radios.as_ref().map(|radios| {
            let radios = Select::new(radios).small().accessibility_label("Radio");
            labelled("Radio", radios, cx).w(px(235.))
        });
        let content = v_flex()
            .gap_3()
            .max_w(px(680.))
            .child(match self.only {
                None => {
                    "The EdgeTX project makes packs with the scripts, widgets, themes and \
                         voices that a radio's SD card should have. They aren't part of TX \
                         Workshop, and its licence doesn't cover them."
                }
                Some(Kind::Card) => {
                    "The EdgeTX project makes packs with the scripts, widgets and themes that \
                         a radio's SD card should have. They aren't part of TX Workshop, and its \
                         licence doesn't cover them. To put one on a card, open the card and go \
                         to its page “SD card”."
                }
                Some(Kind::Voice) => {
                    "The EdgeTX project makes the voices that the radio speaks with. They \
                         aren't part of TX Workshop, and its licence doesn't cover them. To put \
                         one on a card, open the card and go to its page “SD card”."
                }
            })
            .child(
                h_flex()
                    .gap_3()
                    .when(self.shows(Kind::Card), |line| {
                        line.child(page("card-page", "Page of the SD card packs", Kind::Card))
                    })
                    .when(self.shows(Kind::Voice), |line| {
                        line.child(page("voice-page", "Page of the voices", Kind::Voice))
                    }),
            )
            .children(radios)
            .child(offers)
            .children(all)
            .children(line)
            .children(error)
            .child(section("On this computer", cx))
            .when(stored.is_empty(), |page| {
                page.child(hint(
                    "Nothing downloaded yet. A pack has up to about 50 MB.",
                    cx,
                ))
            })
            .when(!stored.is_empty(), |page| {
                page.child(check).child(v_flex().children(stored))
            })
            .children(card);
        let page = div().size_full().text_sm().p_4().child(content);
        page.overflow_y_scrollbar()
    }
}
