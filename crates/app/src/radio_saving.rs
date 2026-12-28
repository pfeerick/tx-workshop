// SPDX-License-Identifier: GPL-3.0-or-later

//! Saves the radio's settings to the card, and puts a copy of the file back. The
//! view is the line above the settings that says what can be done.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui::{
    App, ClickEvent, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogFooter,
    h_flex,
    notification::Notification,
    scroll::ScrollableElement,
    v_flex,
};
use tx_workshop_model::{
    Card, Error, ModelsOwnerId, ModelsWithoutId, Overwrite, RadioBackup, RadioBackups, RadioChange,
    RadioFile, RadioSaveOutcome, RadioType,
};
use tx_workshop_simulator::WorkingCard;

use crate::radio_document::{self, RadioDocument};
use crate::session::Places;
use crate::simulators::Simulators;
use crate::workspace::sentence;

const NO_SIMULATOR: &str = "Install the simulator for this radio first. New settings are tried in \
                            it before they go on your card.";

const HOW_TO_CONNECT: &str = "To save, connect the radio in USB storage mode or put the card in a \
                              reader. Eject the card before you pull the cable or take it out.";

pub enum SavingEvent {
    /// The file on the card is another one now. `leaving` is what
    /// [`RadioSaving::save`] was given.
    Written { leaving: bool },
}

/// Models that the person has seen, and the owner's ID that they chose for them.
type ChosenId = (ModelsWithoutId, ModelsOwnerId);

/// Why the settings aren't saved.
enum NotSaved {
    AsksAboutModels(ModelsWithoutId),
    Failed(SharedString),
}

impl From<Error> for NotSaved {
    fn from(error: Error) -> NotSaved {
        match error {
            Error::AsksAboutModels(models) => NotSaved::AsksAboutModels(models),
            error => NotSaved::Failed(explain(&error, "Nothing was saved.")),
        }
    }
}

pub struct RadioSaving {
    card: PathBuf,
    radio: Entity<RadioDocument>,
    /// New settings are tried in the radio's simulator before they are saved.
    simulators: Entity<Simulators>,
    backups: RadioBackups,
    has_backups: bool,
    has_model_copies: bool,
    /// Whether the settings are in the working folder of an `.etx` file. They
    /// are saved with the file then.
    is_etx: bool,
    busy: bool,
    /// What the last save or restore did.
    done: Option<SharedString>,
    _observers: [Subscription; 2],
}

impl EventEmitter<SavingEvent> for RadioSaving {}

/// The copies of this card's settings.
pub fn backups(card: &Path, cx: &App) -> RadioBackups {
    RadioBackups::new(backups_folder(card, cx))
}

pub fn backups_folder(card: &Path, cx: &App) -> PathBuf {
    cx.global::<Places>().radio_backups.join(folder_name(card))
}

/// A name for the card's own folder. The end tells cards with the same name in
/// different places apart, and must stay the same in later versions of the app.
fn folder_name(card: &Path) -> String {
    let name = card.file_name().unwrap_or_default().to_string_lossy();
    let is_plain = |letter: &char| letter.is_ascii_alphanumeric() || "-_".contains(*letter);
    let name: String = name.chars().filter(is_plain).take(40).collect();
    // FNV-1a
    let hash = (card.to_string_lossy().bytes()).fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{name}-{hash:016x}")
}

/// When a copy was made.
pub fn time_text(time: SystemTime) -> String {
    let zone = jiff::tz::TimeZone::system();
    jiff::Timestamp::try_from(time).map_or_else(
        |_| "At an unknown time".to_owned(),
        |time| {
            let time = time.to_zoned_datetime(zone);
            time.strftime("%-d %B %Y, %H:%M:%S").to_string()
        },
    )
}

/// One copy, in words.
struct Copy {
    backup: RadioBackup,
    made: String,
    about: String,
}

impl Copy {
    fn new(backup: RadioBackup, on_card: &RadioFile) -> Copy {
        let made = time_text(backup.made_at);
        let about = match RadioFile::open(&backup.path) {
            Ok(copy) => describe(&copy, on_card),
            Err(error) => format!("This copy can't be read. {}", sentence(&error)),
        };
        Copy {
            backup,
            made,
            about,
        }
    }
}

/// Says how a copy differs from the file on the card.
fn describe(copy: &RadioFile, on_card: &RadioFile) -> String {
    if copy.is_damaged() {
        return "This copy is damaged too.".into();
    }
    if on_card.is_damaged() {
        return String::new();
    }
    let calibration = |file: &RadioFile| {
        let settings = file.settings();
        let mut groups = settings.groups().iter();
        let group = groups.find(|group| group.title == "Calibration");
        group.map(|group| {
            let values = group.settings.iter().flat_map(|stick| &stick.children);
            values.map(|v| v.value.clone()).collect::<Vec<_>>()
        })
    };
    let changes = on_card.changes_in_simulator(on_card, copy);
    let mut about = match changes.is_empty() {
        true => "Has the same settings as the card.".to_owned(),
        false => format!("Differs in {}.", radio_document::names(&changes)),
    };
    if calibration(copy) != calibration(on_card) {
        about += " Its stick calibration is another one, so make sure that it is of this radio.";
    }
    about
}

/// Lets the person choose a copy to put in place of the file of `file`, and tells
/// `then` what is there afterwards, or why nothing changed.
pub fn choose_copy(
    file: RadioFile,
    backups: RadioBackups,
    loses_changes: bool,
    then: impl Fn(Result<RadioFile, Error>, &mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let all = match backups.all() {
        Ok(all) => all,
        Err(error) => {
            let text = format!("The copies can't be read. {}", sentence(&error));
            window.push_notification(Notification::error(text), cx);
            return;
        }
    };
    let copies: Vec<_> = all.into_iter().map(|copy| Copy::new(copy, &file)).collect();
    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let rows =
            copies.iter().enumerate().map(|(index, copy)| {
                let (file, backups, then) = (file.clone(), backups.clone(), then.clone());
                let backup = copy.backup.clone();
                h_flex()
                    .gap_3()
                    .py_2()
                    .pr_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(v_flex().flex_1().min_w_0().child(copy.made.clone()).when(
                        !copy.about.is_empty(),
                        |row| {
                            row.child(div().text_xs().text_color(muted).child(copy.about.clone()))
                        },
                    ))
                    .child(
                        Button::new(("put-back", index))
                            .small()
                            .outline()
                            .label("Put back")
                            .debug_selector(move || format!("put-back-{index}"))
                            .accessibility_label(format!("Put back the copy of {}", copy.made))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let (file, backups) = (file.clone(), backups.clone());
                                put_back(file, backup.clone(), backups, then.clone(), window, cx);
                            }),
                    )
            });
        let rows: Vec<_> = rows.collect();
        dialog
            .title("Put back a copy of the radio's settings")
            .w(px(600.))
            .child(
                v_flex()
                    .gap_3()
                    .text_sm()
                    .child(
                        "The app made these copies before it changed the file on the card. One \
                         that you put back replaces all of the radio's settings, with the stick \
                         calibration. The file that is there now is kept as a copy too.",
                    )
                    .when(loses_changes, |body| {
                        body.child("Your changes that aren't saved yet are lost.")
                    })
                    .child(
                        v_flex()
                            .max_h(px(320.))
                            .overflow_y_scrollbar()
                            .children(rows),
                    ),
            )
            .footer(
                DialogFooter::new().child(
                    Button::new("no-copy")
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

/// What to say about an error, with `unchanged` if the card is still as it was.
pub fn explain(error: &Error, unchanged: &str) -> SharedString {
    let text = sentence(error);
    match error {
        // It says itself that nothing changed.
        Error::NotTried(_) => text,
        Error::NotAsWritten(_) | Error::PartlyChanged { .. } => {
            format!("{text} Copies of the old files are on this computer.").into()
        }
        _ => format!("{text} {unchanged}").into(),
    }
}

/// Puts a copy in place of the file, perhaps after a question about the models.
fn put_back(
    file: RadioFile,
    backup: RadioBackup,
    backups: RadioBackups,
    then: impl Fn(Result<RadioFile, Error>, &mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let work = cx.background_spawn({
        let (mut file, backup, backups) = (file.clone(), backup.clone(), backups.clone());
        async move { file.restore(&backup, &backups).map(|()| file) }
    });
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let result = work.await;
        handle.update(cx, |_, window, cx| match result {
            Err(Error::AsksAboutModels(models)) => {
                let go_on = move |(seen, id): ChosenId, window: &mut Window, cx: &mut App| {
                    let (mut file, then) = (file.clone(), then.clone());
                    file.set_models_owner_id(seen, id);
                    put_back(file, backup.clone(), backups.clone(), then, window, cx);
                };
                ask_about_models(models, go_on, window, cx);
            }
            result => then(result, window, cx),
        })
    })
    .detach_and_log_err(cx);
}

/// Asks which owner's ID these models get, and goes on if the person chooses one.
fn ask_about_models(
    question: ModelsWithoutId,
    go_on: impl Fn(ChosenId, &mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let rows = question.models.iter().map(|model| {
            h_flex()
                .gap_3()
                .py_1()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(match model.name.is_empty() {
                    true => "No name".to_owned(),
                    false => model.name.clone(),
                })
                .child(div().text_color(muted).child(model.file.clone()))
        });
        let rows: Vec<_> = rows.collect();
        let choose = |id: ModelsOwnerId| {
            let (question, go_on) = (question.clone(), go_on.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                go_on((question.clone(), id), window, cx);
            }
        };
        let old = &question.old;
        let (new, use_new) = match question.new.is_empty() {
            true => (
                "one that the radio makes up".into(),
                "Use the new one".into(),
            ),
            false => (question.new.clone(), format!("Use {}", question.new)),
        };
        dialog
            .title("Which owner ID are these models for?")
            .w(px(640.))
            .overlay_closable(false)
            .child(
                v_flex()
                    .gap_3()
                    .text_sm()
                    .child(format!(
                        "The radio's owner ID changes from {old} to {new}. These models use FrSky \
                         ACCESS and have no ID of their own yet. Choose the ID that their \
                         receivers were registered with. With another one, you may have to \
                         register them again before you can bind them again."
                    ))
                    .child(format!(
                        "If you keep {old}, the app writes it into these model files. It first \
                         makes a copy of each on this computer. Otherwise the radio gives them \
                         the new ID. Nothing has been saved yet."
                    ))
                    .child(
                        v_flex()
                            .max_h(px(320.))
                            .overflow_y_scrollbar()
                            .children(rows),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("no-owner-id")
                            .label("Cancel")
                            .debug_selector(|| "no-owner-id".into())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("new-owner-id")
                            .outline()
                            .label(use_new)
                            .debug_selector(|| "new-owner-id".into())
                            .on_click(choose(ModelsOwnerId::New)),
                    )
                    .child(
                        Button::new("old-owner-id")
                            .primary()
                            .label(format!("Keep {old}"))
                            .debug_selector(|| "old-owner-id".into())
                            .on_click(choose(ModelsOwnerId::Old)),
                    ),
            )
    });
}

/// Both values of each setting that differs.
pub fn differences(
    changes: &[RadioChange],
    before: &'static str,
    after: &'static str,
    cx: &App,
) -> impl IntoElement + use<> {
    let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
    let column = |title: &'static str, value: &str| {
        v_flex()
            .flex_1()
            .min_w_0()
            .child(div().text_xs().text_color(muted).child(title))
            .child(value.to_owned())
    };
    let rows = changes.iter().flat_map(|change| {
        change.differences.iter().map(move |difference| {
            let name = change.name.as_deref().unwrap_or(change.group);
            h_flex()
                .items_start()
                .gap_4()
                .py_2()
                .border_t_1()
                .border_color(border)
                .child(
                    v_flex()
                        .w(px(170.))
                        .flex_none()
                        .child(div().text_xs().text_color(muted).child(name.to_owned()))
                        .child(difference.label.clone()),
                )
                .child(column(before, &difference.before))
                .child(column(after, &difference.after))
        })
    });
    let rows: Vec<_> = rows.collect();
    v_flex()
        .max_h(px(320.))
        .overflow_y_scrollbar()
        .children(rows)
}

/// Says which settings the simulated radio didn't keep as they were given.
fn say_not_kept(changes: Vec<RadioChange>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title("The radio changes these settings by itself")
            .w(px(640.))
            .child(
                v_flex()
                    .gap_3()
                    .text_sm()
                    .child(
                        "The app tried the new settings in the simulator, and the radio didn't \
                         keep them as they are here. So nothing was saved. Choose \
                         something else for these, then save again.",
                    )
                    .child(differences(
                        &changes,
                        "Yours",
                        "What the radio makes of it",
                        cx,
                    )),
            )
            .footer(
                DialogFooter::new().child(
                    Button::new("not-kept")
                        .primary()
                        .label("OK")
                        .debug_selector(|| "not-kept".into())
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

impl RadioSaving {
    pub fn new(
        card: &Path,
        is_etx: bool,
        radio: Entity<RadioDocument>,
        simulators: Entity<Simulators>,
        cx: &mut Context<Self>,
    ) -> RadioSaving {
        let backups = match is_etx {
            // They go with the working folder.
            true => RadioBackups::new(card.with_file_name("settings-copies")),
            false => backups(card, cx),
        };
        let mut this = RadioSaving {
            is_etx,
            card: card.to_owned(),
            has_backups: false,
            has_model_copies: false,
            busy: false,
            done: None,
            _observers: [
                cx.observe(&simulators, |_, _, cx| cx.notify()),
                cx.observe(&radio, |this, radio, cx| {
                    // It is about the changes before these.
                    if radio.read(cx).file().has_changes() {
                        this.done = None;
                    }
                    cx.notify();
                }),
            ],
            simulators,
            radio,
            backups,
        };
        this.look_for_backups();
        this
    }

    pub fn look_for_backups(&mut self) {
        self.has_model_copies = !self.is_etx && self.backups.has_models();
        self.has_backups = !self.is_etx && self.backups.all().is_ok_and(|all| !all.is_empty());
    }

    /// Whether there are copies of this card's models.
    pub fn has_model_copies(&self) -> bool {
        self.has_model_copies
    }

    /// Whether the card's file is being replaced.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    fn radio_type(&self, cx: &App) -> Option<&'static RadioType> {
        RadioType::for_board(self.radio.read(cx).settings().board()?)
    }

    /// Whether new settings can be tried.
    fn has_simulator(&self, cx: &App) -> bool {
        let radio = self.radio_type(cx);
        radio.is_some_and(|radio| self.simulators.read(cx).has(radio))
    }

    /// Whether there are changes that the person can save.
    pub fn has_unsaved(&self, cx: &App) -> bool {
        self.radio_type(cx).is_some() && self.radio.read(cx).file().has_changes()
    }

    /// `leaving` says that the person wants to do something else afterwards.
    pub fn save(&mut self, leaving: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.write(Overwrite::Ask, None, leaving, window, cx);
    }

    fn write(
        &mut self,
        overwrite: Overwrite,
        chosen: Option<ChosenId>,
        leaving: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.has_unsaved(cx) {
            return;
        }
        let has_simulator = self.has_simulator(cx);
        // A real card gets nothing that wasn't tried.
        let Some(radio) = (self.radio_type(cx)).filter(|_| has_simulator || self.is_etx) else {
            return fail(NO_SIMULATOR, window, cx);
        };
        let (firmware, changes) = self.simulators.read(cx).firmware(radio);
        let places = cx.global::<Places>().clone();
        self.busy = true;
        self.done = None;
        cx.notify();
        let sent = self.radio.read(cx).file().clone();
        let (mut file, backups) = (sent.clone(), self.backups.clone());
        if let Some((seen, id)) = chosen {
            file.set_models_owner_id(seen, id);
        }
        let card = self.card.clone();
        let write = cx.background_spawn(async move {
            let firmware = match has_simulator {
                true => firmware.map_or_else(|| places.load(radio), Ok).map(Some),
                false => Ok(None),
            };
            let (firmware, outcome) = match firmware {
                Ok(None) => {
                    let outcome = file.save(overwrite, &backups, None);
                    (None, outcome.map_err(NotSaved::from))
                }
                Ok(Some(firmware)) => {
                    let trial = |file: &[u8]| Ok(WorkingCard::try_settings(&firmware, file)?);
                    let outcome = file.save(overwrite, &backups, Some(&trial));
                    (Some(firmware), outcome.map_err(NotSaved::from))
                }
                Err(error) => {
                    let text = format!("{} Nothing was saved.", sentence(&error));
                    (None, Err(NotSaved::Failed(text.into())))
                }
            };
            // For a question about what is there.
            let on_card = match &outcome {
                Ok(RadioSaveOutcome::ChangedOnDisk(_)) => {
                    Card::open(card).and_then(|card| card.radio_file()).ok()
                }
                _ => None,
            };
            (file, firmware, outcome, on_card)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (file, firmware, outcome, on_card) = write.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                if let Some(firmware) = firmware {
                    this.simulators.update(cx, |simulators, _| {
                        simulators.keep(radio, &firmware, changes);
                    });
                }
                this.look_for_backups();
                cx.notify();
                match outcome {
                    Ok(RadioSaveOutcome::Saved | RadioSaveOutcome::NothingToSave) => {
                        let changes = sent.changes();
                        this.radio.update(cx, |radio, cx| {
                            radio.saved(file, &sent);
                            cx.notify();
                        });
                        if !this.is_etx {
                            this.done = Some(after_saving(&changes));
                        }
                        cx.emit(SavingEvent::Written { leaving });
                    }
                    Ok(RadioSaveOutcome::ChangedOnDisk(conflicts)) => {
                        if let Some(on_card) = on_card {
                            this.ask_which_to_keep(conflicts, on_card, leaving, window, cx);
                        } else {
                            fail("The card can't be read right now.", window, cx);
                        }
                    }
                    Ok(RadioSaveOutcome::Refused) => {
                        let text = "The simulated radio refused these settings, so nothing was \
                                    saved.";
                        window.push_notification(Notification::error(text).autohide(false), cx);
                    }
                    Ok(RadioSaveOutcome::NotKept(changes)) => say_not_kept(changes, window, cx),
                    Err(NotSaved::AsksAboutModels(models)) => {
                        let this = cx.entity().downgrade();
                        let go_on = move |chosen, window: &mut Window, cx: &mut App| {
                            let _ = this.update(cx, |this, cx| {
                                this.write(overwrite, Some(chosen), leaving, window, cx);
                            });
                        };
                        ask_about_models(models, go_on, window, cx);
                    }
                    Err(NotSaved::Failed(error)) => {
                        let error = Notification::error(error).autohide(false);
                        window.push_notification(error, cx);
                    }
                }
            })
        })
        .detach_and_log_err(cx);
    }

    fn ask_which_to_keep(
        &mut self,
        conflicts: Vec<RadioChange>,
        on_card: RadioFile,
        leaving: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let rows = differences(&conflicts, "Yours", "On the card", cx);
            let (mine, theirs) = (this.clone(), this.clone());
            let (conflicts, on_card) = (conflicts.clone(), on_card.clone());
            dialog
                .title("The card has other settings too")
                .w(px(640.))
                .overlay_closable(false)
                .child(
                    v_flex()
                        .gap_3()
                        .text_sm()
                        .child(
                            "Something else, probably the radio, changed these settings after \
                             you opened the card, or gave another one the same use, such as a \
                             port. Nothing has been saved yet. Which do you want to keep? Your \
                             other changes are saved either way.",
                        )
                        .child(rows),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("later")
                                .label("Decide later")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("keep-theirs")
                                .outline()
                                .label("Use the card's")
                                .debug_selector(|| "keep-theirs".into())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let on_card = on_card.clone();
                                    let _ = theirs.update(cx, |this, cx| {
                                        this.keep_theirs(&conflicts, on_card, leaving, window, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("keep-mine")
                                .primary()
                                .label("Save mine")
                                .debug_selector(|| "keep-mine".into())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = mine.update(cx, |this, cx| {
                                        this.write(
                                            Overwrite::ChangedParts,
                                            None,
                                            leaving,
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        ),
                )
        });
    }

    fn keep_theirs(
        &mut self,
        conflicts: &[RadioChange],
        on_card: RadioFile,
        leaving: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.radio.update(cx, |radio, cx| {
            cx.notify();
            radio.use_theirs(conflicts, on_card)
        });
        match result {
            Err(error) => fail(&sentence(&error), window, cx),
            Ok(()) if self.has_unsaved(cx) => self.save(leaving, window, cx),
            Ok(()) => cx.emit(SavingEvent::Written { leaving }),
        }
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let radio = self.radio.read(cx);
        let (file, has_changes) = (radio.on_card().clone(), radio.file().has_changes());
        let this = cx.entity().downgrade();
        choose_copy(
            file,
            self.backups.clone(),
            has_changes,
            move |result, window, cx| {
                let _ = this.update(cx, |this, cx| this.restored(result, window, cx));
            },
            window,
            cx,
        );
    }

    fn restored(
        &mut self,
        result: Result<RadioFile, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.look_for_backups();
        cx.notify();
        match result {
            Ok(file) => {
                self.radio.update(cx, |radio, cx| {
                    *radio = RadioDocument::new(file);
                    cx.notify();
                });
                self.done = Some(
                    "The copy is back on the card. Eject the card before you pull the cable or \
                     take it out, and switch the radio off and on."
                        .into(),
                );
                cx.emit(SavingEvent::Written { leaving: false });
            }
            Err(error) => {
                let text = explain(&error, "The copy wasn't put back.");
                window.push_notification(Notification::error(text).autohide(false), cx);
            }
        }
    }

    fn text(&self, radio: &RadioDocument, cx: &App) -> SharedString {
        if radio.on_card().is_damaged() {
            let next = match self.has_backups {
                _ if self.is_etx => "The models can still be edited.",
                true => "Put back one of the copies that the app made.",
                false => "If you have a copy of the file, put it on the card in place of this one.",
            };
            let text = format!(
                "The radio's settings file, RADIO/radio.yml, is damaged: a part of it is \
                 missing, or it was changed without a new checksum. So nothing can be changed \
                 here. {next}"
            );
            return text.into();
        }
        if self.radio_type(cx).is_none() {
            return "The app doesn't know this radio, so it can't try new settings or save them. \
                    Changes here are gone when you close the app."
                .into();
        }
        if self.is_etx {
            return match self.has_simulator(cx) {
                true => {
                    "Save writes these settings to the file, with its models. New settings are \
                         tried in the simulator first."
                }
                false => "Save writes these settings to the file, with its models.",
            }
            .into();
        }
        if !self.has_simulator(cx) {
            let simulators = self.simulators.read(cx);
            let kind = self.radio_type(cx);
            let news = kind.and_then(|kind| simulators.busy(kind).or(simulators.error(kind)));
            return match news {
                Some(news) => format!("{NO_SIMULATOR} {news}").into(),
                None => NO_SIMULATOR.into(),
            };
        }
        let done = self.done.clone();
        done.unwrap_or_else(|| HOW_TO_CONNECT.into())
    }
}

fn fail(reason: &str, window: &mut Window, cx: &mut App) {
    let text = format!("{reason} Nothing was saved.");
    window.push_notification(Notification::error(text).autohide(false), cx);
}

/// What the person has to do once these are on the card.
fn after_saving(changes: &[RadioChange]) -> SharedString {
    let has_port = changes.iter().any(|change| change.group == "Serial port");
    let port = match has_port {
        true => " Then switch the radio off and on, as the serial ports change only then.",
        false => "",
    };
    format!(
        "Saved, with a copy of the old file on this computer. Eject the card before you pull the \
         cable or take it out.{port}"
    )
    .into()
}

impl Render for RadioSaving {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let radio = self.radio.read(cx);
        let is_damaged = radio.on_card().is_damaged();
        let changes = radio.file().changes();
        let conflicts = radio.conflicts();
        let has_simulator = self.has_simulator(cx);
        let kind = self.radio_type(cx).filter(|_| !has_simulator);
        let knows_radio = kind.is_some() || has_simulator;
        let is_getting = kind.is_some_and(|kind| self.simulators.read(cx).busy(kind).is_some());
        let line = v_flex()
            .flex_1()
            .min_w_0()
            .text_color(match is_damaged || self.done.is_some() {
                true => cx.theme().foreground,
                false => cx.theme().muted_foreground,
            })
            .child(self.text(radio, cx))
            .when(!changes.is_empty(), |line| {
                line.child(format!("Changed: {}", radio_document::names(&changes)))
            })
            .when(!conflicts.is_empty(), |line| {
                let names = radio_document::names(&conflicts);
                line.child(format!(
                    "The card has another change of {names}. When you save, you can choose which \
                     to keep."
                ))
            });
        h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(line)
            .when(self.has_backups, |row| {
                row.child(
                    Button::new("restore-radio-settings")
                        .small()
                        .outline()
                        .label("Put back a copy…")
                        .disabled(self.busy)
                        .debug_selector(|| "restore-radio-settings".into())
                        .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx))),
                )
            })
            .when(!changes.is_empty(), |row| {
                row.child(
                    Button::new("discard-radio-settings")
                        .small()
                        .outline()
                        .label("Undo all")
                        .disabled(self.busy)
                        .debug_selector(|| "discard-radio-settings".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.radio.update(cx, |radio, cx| {
                                radio.discard();
                                cx.notify();
                            });
                        })),
                )
            })
            .when(!is_damaged && knows_radio && !self.is_etx, |row| {
                row.children(kind.map(|kind| {
                    Button::new("get-simulator")
                        .small()
                        .primary()
                        .label("Get the simulator")
                        .loading(is_getting)
                        .debug_selector(|| "get-simulator".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.simulators
                                .update(cx, |simulators, cx| simulators.download(kind, cx));
                        }))
                }))
                .child(
                    Button::new("save-radio-settings")
                        .small()
                        .primary()
                        .label("Save settings")
                        .loading(self.busy)
                        .disabled(changes.is_empty() || !has_simulator)
                        .debug_selector(|| "save-radio-settings".into())
                        .on_click(cx.listener(|this, _, window, cx| this.save(false, window, cx))),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_card_has_its_own_folder() {
        let name = |path: &str| folder_name(Path::new(path));
        assert_eq!(name("a"), "a-af63dc4c8601ec8c");
        assert!(name("/Volumes/NO NAME").starts_with("NONAME-"));
        assert_ne!(name("/Volumes/NO NAME"), name("/Volumes/NONAME"));
        assert_ne!(name("/a/card"), name("/b/card"));
    }
}
