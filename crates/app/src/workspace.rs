// SPDX-License-Identifier: GPL-3.0-or-later

//! The main window: opening a card, switching between screens, and saving.

use std::path::PathBuf;

use gpui::{
    App, Context, Entity, IntoElement, ParentElement, PathPromptOptions, PromptButton, PromptLevel,
    Render, SharedString, Styled, Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, Theme, WindowExt,
    button::{Button, ButtonGroup, ButtonVariants},
    dialog::DialogFooter,
    h_flex,
    notification::Notification,
    scroll::ScrollableElement,
    v_flex,
};
use tx_workshop_model::{Card, DiskState, Error, Model, Overwrite, RadioSettings, SaveOutcome};

use crate::app::APP_NAME;
use crate::describe;
use crate::document::Document;
use crate::mix_table::MixTable;
use crate::settings_view::SettingsView;
use crate::simulator_panel::{PanelEvent, SimulatorPanel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    OpenCard,
    Save,
    Undo,
    Redo,
    Quit,
}

/// What to do once there is nothing left to lose.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Next {
    Stay,
    Open(PathBuf),
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Mixes,
    Settings,
}

struct OpenModel {
    document: Entity<Document>,
    table: Entity<MixTable>,
    _observer: Subscription,
}

struct Open {
    card: Card,
    settings: Entity<SettingsView>,
    board: Option<String>,
    /// The selected model, or why it couldn't be read.
    model: Result<OpenModel, SharedString>,
}

/// The words of a question about which mixes to keep.
#[derive(Clone, Copy)]
struct Question {
    title: &'static str,
    text: &'static str,
    /// Above the other version.
    theirs: &'static str,
    keep_theirs: &'static str,
    keep_mine: &'static str,
}

/// Everything read from a card.
struct Contents {
    card: Card,
    settings: RadioSettings,
    model: Result<Model, Error>,
}

impl Contents {
    /// Blocks while the files settle.
    fn read(folder: PathBuf) -> Result<Contents, Error> {
        let card = Card::open(folder)?;
        let settings = card.radio_settings()?;
        let model = card.open_selected_model();
        Ok(Contents {
            card,
            settings,
            model,
        })
    }
}

/// The app's main window.
pub struct MainWindow {
    open: Option<Open>,
    screen: Screen,
    simulator: Entity<SimulatorPanel>,
    simulator_shown: bool,
    loading: bool,
    saving: bool,
    /// Counts opened cards and saves, so that a slower read from before one of
    /// them can be told apart and dropped.
    changes: u64,
    error: Option<SharedString>,
    /// Something changed on the card that will matter when saving.
    notice: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> MainWindow {
        let simulator = cx.new(|cx| SimulatorPanel::new(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&simulator, window, |this, _, event, window, cx| {
                this.simulator_event(event.clone(), window, cx);
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
            }),
            // The radio may have written to the card while the person was away.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.look_for_changes(window, cx);
                }
            }),
        ];
        let window_handle = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            window_handle
                .update(cx, |this, cx| this.may_leave(Next::Quit, window, cx))
                .unwrap_or(true)
        });
        MainWindow {
            open: None,
            screen: Screen::Mixes,
            simulator,
            simulator_shown: false,
            loading: false,
            saving: false,
            changes: 0,
            error: None,
            notice: None,
            _subscriptions: subscriptions,
        }
    }

    fn model(&self) -> Option<&OpenModel> {
        self.open.as_ref()?.model.as_ref().ok()
    }

    fn has_changes(&self, cx: &App) -> bool {
        self.model()
            .is_some_and(|model| model.document.read(cx).model().has_changes())
    }

    /// Whether nothing would be lost by doing `next` now. If something would,
    /// asks the person first and does `next` afterwards.
    fn may_leave(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.saving {
            // The file is being replaced. Let that finish, or fail and say so.
            window.push_notification(
                Notification::info("Still saving. Try again in a moment."),
                cx,
            );
            return false;
        }
        if !self.has_changes(cx) {
            return self.may_leave_radio(next, window, cx);
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Save your changes?",
            Some("Otherwise they are lost."),
            &[
                PromptButton::ok("Save"),
                PromptButton::new("Don't save"),
                PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(0) => this.save(next, window, cx),
                Ok(1) if this.may_leave_radio(next.clone(), window, cx) => {
                    this.go(next, window, cx);
                }
                _ => {}
            })
        })
        .detach_and_log_err(cx);
        false
    }

    /// Like [`may_leave`](Self::may_leave), for mixes that were changed on the
    /// simulated radio and are nowhere else.
    fn may_leave_radio(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.simulator.read(cx).has_radio_changes() {
            return true;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Lose the mixes changed on the simulated radio?",
            Some("They aren't in the table. To keep them, cancel and choose Use in table."),
            &[
                PromptButton::new("Lose them"),
                PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                if answer == Ok(0) {
                    this.go(next, window, cx);
                }
            })
        })
        .detach_and_log_err(cx);
        false
    }

    /// Does what a menu item or shortcut asks for, unless a question is open.
    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        match command {
            Command::OpenCard => self.choose_card(window, cx),
            Command::Save => self.save(Next::Stay, window, cx),
            Command::Undo => self.change_document(window, cx, Document::undo),
            Command::Redo => self.change_document(window, cx, Document::redo),
            Command::Quit => {
                if self.may_leave(Next::Quit, window, cx) {
                    cx.quit();
                }
            }
        }
    }

    fn go(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        match next {
            Next::Stay => {}
            Next::Open(folder) => self.load(folder, window, cx),
            Next::Quit => cx.quit(),
        }
    }

    fn choose_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(mut folders))) => {
                    if let Some(folder) = folders.pop() {
                        this.open_card(folder, window, cx);
                    }
                }
                Ok(Err(error)) => {
                    this.error = Some(format!("Couldn't show the folder picker: {error}").into());
                    cx.notify();
                }
                Ok(Ok(None)) | Err(_) => {}
            })
        })
        .detach_and_log_err(cx);
    }

    pub fn open_card(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_leave(Next::Open(folder.clone()), window, cx) {
            self.load(folder, window, cx);
        }
    }

    fn load(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        self.changes += 1;
        self.error = None;
        cx.notify();
        let started = self.changes;
        let read = cx.background_spawn(async move { Contents::read(folder) });
        cx.spawn_in(window, async move |this, cx| {
            let contents = read.await;
            this.update_in(cx, |this, window, cx| {
                if this.changes != started {
                    return;
                }
                this.loading = false;
                match contents {
                    Ok(contents) => this.show(contents, window, cx),
                    Err(error) => this.error = Some(sentence(&error)),
                }
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    fn show(&mut self, contents: Contents, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let settings = contents.settings.clone();
        let model = contents.model.map_err(|error| sentence(&error));
        self.open = Some(Open {
            card: contents.card,
            board: contents.settings.board().map(str::to_owned),
            settings: cx.new(|_| SettingsView::new(contents.settings)),
            model: model.map(|model| {
                let document = cx.new(|_| Document::new(model, settings.names().clone()));
                OpenModel {
                    table: cx.new(|cx| MixTable::new(document.clone(), cx)),
                    _observer: cx.observe_in(&document, window, |this, _, window, cx| {
                        window.set_window_edited(this.has_changes(cx));
                        cx.notify();
                    }),
                    document,
                }
            }),
        });
        let opened = self.open.as_ref().and_then(|open| {
            let model = open.model.as_ref().ok()?;
            Some((open.card.folder().to_owned(), model.document.clone()))
        });
        self.simulator.update(cx, |simulator, cx| {
            simulator.show_model(opened, &settings, cx);
        });
        window.set_window_edited(false);
    }

    /// Reads the card again. Shows what changed if that loses nothing, and says
    /// so otherwise.
    fn look_for_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.saving {
            return;
        }
        let Some(open) = &self.open else { return };
        let folder = open.card.folder().to_owned();
        let model = self.model().map(|m| m.document.read(cx).model().clone());
        let started = self.changes;
        let read = cx.background_spawn(async move {
            let on_disk = model.map(|model| model.check_disk());
            (Contents::read(folder), on_disk)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (contents, on_disk) = read.await;
            this.update_in(cx, |this, window, cx| {
                if this.changes == started {
                    this.take_changes(contents, on_disk, window, cx);
                    cx.notify();
                }
            })
        })
        .detach_and_log_err(cx);
    }

    fn take_changes(
        &mut self,
        contents: Result<Contents, Error>,
        on_disk: Option<Result<DiskState, Error>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        let contents = match contents {
            Ok(contents) => contents,
            Err(error) => {
                self.notice = Some(
                    format!(
                        "The card can't be read right now. What you see is from before. {}",
                        sentence(&error)
                    )
                    .into(),
                );
                return;
            }
        };
        let has_changes = self.has_changes(cx);
        let Some(open) = &self.open else { return };
        let same_model = match (&open.model, &contents.model) {
            (Ok(open), Ok(new)) => open.document.read(cx).model().path() == new.path(),
            _ => false,
        };
        if has_changes {
            self.notice = if !same_model {
                Some(
                    "The card now has another model selected. Save or undo your changes to \
                     switch to it."
                        .into(),
                )
            } else if matches!(on_disk, Some(Ok(DiskState::Conflict(_)))) {
                Some(
                    "The mixes on the card changed too. When you save, you can choose which \
                     to keep."
                        .into(),
                )
            } else {
                None
            };
            self.show_settings(contents.settings, cx);
        } else if same_model && matches!(on_disk, Some(Ok(DiskState::Same))) {
            self.show_settings(contents.settings, cx);
        } else {
            self.show(contents, window, cx);
        }
    }

    /// Shows the radio's settings again after they changed on the card.
    fn show_settings(&mut self, settings: RadioSettings, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        if let Ok(model) = &open.model {
            model.document.update(cx, |document, cx| {
                document.set_radio_names(settings.names());
                cx.notify();
            });
        }
        self.simulator
            .update(cx, |simulator, cx| simulator.show_settings(&settings, cx));
        open.settings.update(cx, |view, cx| view.show(settings, cx));
    }

    fn save(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.model() else { return };
        if self.saving || self.loading {
            return;
        }
        if open.table.read(cx).has_errors(cx) {
            window.push_notification(
                Notification::error("Correct the value marked in red first. Nothing was saved."),
                cx,
            );
            return;
        }
        let model = open.document.read(cx).model().clone();
        self.write(model.clone(), model, next, window, cx);
    }

    /// Saves `model`. `sent` is what the document held when this started, which
    /// is not the same as `model` when the person chose to replace the mixes
    /// on the card.
    fn write(
        &mut self,
        mut model: Model,
        sent: Model,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = true;
        self.changes += 1;
        cx.notify();
        let write = cx.background_spawn(async move {
            let outcome = model.save(Overwrite::Ask);
            (model, outcome)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (model, outcome) = write.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                match outcome {
                    Ok(SaveOutcome::Saved | SaveOutcome::NothingToSave) => {
                        this.notice = None;
                        this.change_document(window, cx, |document| document.saved(model, &sent));
                        // Edits made during the save would still be lost.
                        if next != Next::Stay && this.may_leave(next.clone(), window, cx) {
                            this.go(next, window, cx);
                        }
                    }
                    Ok(SaveOutcome::ChangedOnDisk { on_disk, .. }) => {
                        this.ask_which_to_keep(*on_disk, next, window, cx);
                    }
                    Err(error) => {
                        let text = format!("{} Nothing was saved.", sentence(&error));
                        window.push_notification(Notification::error(text).autohide(false), cx);
                    }
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Asks about mixes that differ between the table and the card.
    fn ask_which_to_keep(
        &mut self,
        on_disk: Model,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (their_disk, their_next) = (on_disk.clone(), next.clone());
        let question = Question {
            title: "The mixes on the card changed too",
            text: "Something else, probably the radio, changed this model's mixes after you \
                   opened it. Nothing has been saved yet. Which mixes do you want to keep?",
            theirs: "On the card",
            keep_theirs: "Use the card's mixes",
            keep_mine: "Save my mixes",
        };
        self.compare_mixes(
            question,
            &on_disk.clone(),
            move |this, window, cx| {
                this.keep_theirs(their_disk.clone(), their_next.clone(), window, cx);
            },
            move |this, window, cx| this.keep_mine(on_disk.clone(), next.clone(), window, cx),
            window,
            cx,
        );
    }

    /// Asks about mixes that differ between the table and the simulated radio.
    fn ask_about_radio(&mut self, radio: Box<Model>, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: "The mixes on the radio changed too",
            text: "This model's mixes were changed on the simulated radio and in the table. \
                   Which ones do you want to keep? Undo brings back what the table had.",
            theirs: "On the radio",
            keep_theirs: "Use the radio's mixes",
            keep_mine: "Send my mixes",
        };
        let theirs = radio.clone();
        self.compare_mixes(
            question,
            &radio.clone(),
            move |this, window, cx| this.use_radio_mixes(theirs.clone(), window, cx),
            move |this, window, cx| this.send_to_radio(Some(radio.clone()), window, cx),
            window,
            cx,
        );
    }

    /// Shows the mixes that differ in both versions, and does what the person
    /// chooses.
    fn compare_mixes(
        &mut self,
        question: Question,
        other: &Model,
        keep_theirs: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
        keep_mine: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.model() else { return };
        let document = open.document.read(cx);
        let differences = describe::differences(document.lines(), &document.lines_of(other));
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let muted = cx.theme().muted_foreground;
            let column = |title: &'static str, lines: &[String]| {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(title))
                    .children(lines.iter().cloned())
                    .when(lines.is_empty(), |column| {
                        column.child(div().text_color(muted).child("No mixes"))
                    })
            };
            let rows = differences.iter().map(|difference| {
                h_flex()
                    .items_start()
                    .gap_4()
                    .py_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .w(px(48.))
                            .flex_none()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(difference.channel.clone()),
                    )
                    .child(column("Yours", &difference.mine))
                    .child(column(question.theirs, &difference.theirs))
            });
            let rows: Vec<_> = rows.collect();
            let hidden = rows.is_empty();
            let (mine, theirs) = (this.clone(), this.clone());
            let (keep_mine, keep_theirs) = (keep_mine.clone(), keep_theirs.clone());
            dialog
                .title(question.title)
                .w(px(720.))
                .overlay_closable(false)
                .child(
                    v_flex()
                        .gap_3()
                        .text_sm()
                        .child(question.text)
                        .when(hidden, |body| {
                            body.child(
                                "The difference is in something the app doesn't show, such as a \
                                 curve.",
                            )
                        })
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
                            Button::new("later")
                                .label("Decide later")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("keep-theirs")
                                .outline()
                                .label(question.keep_theirs)
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = theirs.update(cx, |this, cx| {
                                        keep_theirs(this, window, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("keep-mine")
                                .primary()
                                .label(question.keep_mine)
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = mine.update(cx, |this, cx| {
                                        keep_mine(this, window, cx);
                                    });
                                }),
                        ),
                )
        });
    }

    fn simulator_event(&mut self, event: PanelEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PanelEvent::Send => self.send_to_radio(None, window, cx),
            PanelEvent::Use(model) => self.use_radio_mixes(model, window, cx),
            PanelEvent::Compare(model) => self.ask_about_radio(model, window, cx),
        }
    }

    fn send_to_radio(
        &mut self,
        approved: Option<Box<Model>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_errors = (self.model()).is_some_and(|open| open.table.read(cx).has_errors(cx));
        if has_errors {
            window.push_notification(
                Notification::error("Correct the value marked in red first. Nothing was sent."),
                cx,
            );
            return;
        }
        self.simulator
            .update(cx, |simulator, cx| simulator.send(approved, cx));
    }

    /// Puts the radio's mixes in the table. They aren't saved to the card yet,
    /// and undo takes them out again.
    fn use_radio_mixes(&mut self, radio: Box<Model>, window: &mut Window, cx: &mut Context<Self>) {
        let mut result = Ok(());
        self.change_document(window, cx, |document| {
            result = document.edit(|model| model.replace_mixes(&radio));
        });
        match result {
            Ok(()) => (self.simulator).update(cx, |simulator, cx| simulator.mixes_used(*radio, cx)),
            Err(error) => {
                window.push_notification(Notification::error(sentence(&error)), cx);
            }
        }
    }

    fn keep_theirs(
        &mut self,
        on_disk: Model,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.changes += 1;
        self.change_document(window, cx, |document| document.take_from_disk(on_disk));
        self.go(next, window, cx);
    }

    /// Replaces only the mixes that the person was shown. If they change once
    /// more before the file is written, this asks again.
    fn keep_mine(
        &mut self,
        mut on_disk: Model,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.model() else { return };
        let mine = open.document.read(cx).model().clone();
        match on_disk.replace_mixes(&mine) {
            Ok(()) => self.write(on_disk, mine, next, window, cx),
            Err(error) => {
                let text = format!("{} Nothing was saved.", sentence(&error));
                window.push_notification(Notification::error(text).autohide(false), cx);
            }
        }
    }

    /// Changes the document from outside the open form, and fills that again.
    fn change_document(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Document),
    ) {
        let Some(open) = self.model() else { return };
        let table = open.table.clone();
        open.document.update(cx, |document, cx| {
            change(document);
            cx.notify();
        });
        table.update(cx, |table, cx| table.refresh_editor(window, cx));
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_changes = self.has_changes(cx);
        let (can_undo, can_redo) = self.model().map_or((false, false), |model| {
            let document = model.document.read(cx);
            (document.can_undo(), document.can_redo())
        });
        let title = self.open.as_ref().map(|open| {
            let name = match &open.model {
                Ok(model) => {
                    let model = model.document.read(cx).model();
                    let file = model.path().file_name().unwrap_or_default();
                    let file = file.to_string_lossy().into_owned();
                    match model.name() {
                        name if name.is_empty() => file,
                        name => format!("{name} ({file})"),
                    }
                }
                Err(_) => "No model".into(),
            };
            v_flex()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(open.card.folder().display().to_string()),
                )
        });
        let screens = [
            ("Mixes", Screen::Mixes),
            ("Radio settings", Screen::Settings),
        ];
        let this = cx.entity().downgrade();
        let tabs = ButtonGroup::new("screens")
            .outline()
            .small()
            .children(screens.map(|(label, screen)| {
                Button::new(label)
                    .label(label)
                    .selected(self.screen == screen)
            }))
            .on_click(move |selected: &Vec<usize>, _, cx| {
                if let Some((_, screen)) = selected.first().and_then(|index| screens.get(*index)) {
                    let _ = this.update(cx, |this, cx| {
                        this.screen = *screen;
                        cx.notify();
                    });
                }
            });

        h_flex()
            .flex_none()
            .gap_3()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("open")
                    .small()
                    .outline()
                    .icon(IconName::FolderOpen)
                    .label("Open card")
                    .loading(self.loading)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_card(window, cx))),
            )
            .children(title)
            .child(div().flex_1())
            .child(tabs)
            .child(
                Button::new("simulator")
                    .small()
                    .outline()
                    .label("Simulator")
                    .selected(self.simulator_shown)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.simulator_shown = !this.simulator_shown;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("undo")
                    .small()
                    .ghost()
                    .icon(IconName::Undo2)
                    .accessibility_label("Undo")
                    .tooltip("Undo")
                    .disabled(!can_undo)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.change_document(window, cx, Document::undo);
                    })),
            )
            .child(
                Button::new("redo")
                    .small()
                    .ghost()
                    .icon(IconName::Redo2)
                    .accessibility_label("Redo")
                    .tooltip("Redo")
                    .disabled(!can_redo)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.change_document(window, cx, Document::redo);
                    })),
            )
            .child(
                Button::new("save")
                    .small()
                    .primary()
                    .label(if has_changes || self.saving {
                        "Save"
                    } else {
                        "Saved"
                    })
                    .loading(self.saving)
                    .disabled(!has_changes)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save(Next::Stay, window, cx);
                    })),
            )
    }

    fn banner(&self, text: SharedString, cx: &App) -> impl IntoElement {
        h_flex()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().warning.opacity(0.12))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .small()
                    .text_color(cx.theme().warning),
            )
            .child(div().flex_1().min_w_0().child(text))
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().text_2xl().child(APP_NAME))
            .child(
                div()
                    .max_w(px(420.))
                    .text_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        "Open the folder of your radio's SD card, or a copy of it. It has \
                         folders named RADIO and MODELS in it.",
                    ),
            )
            .child(
                Button::new("open-first")
                    .primary()
                    .label("Open card")
                    .loading(self.loading)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_card(window, cx))),
            )
    }
}

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.open.as_ref().and_then(|open| open.board.clone());
        let other_radio = board.filter(|board| board != "t15").map(|board| {
            format!(
                "This card is from another radio ({board}). The app only knows the Jumper T15 so \
                 far, so some names and settings may be wrong."
            )
        });
        let banners: Vec<SharedString> = [
            self.error.clone(),
            self.notice.clone(),
            other_radio.map(Into::into),
        ]
        .into_iter()
        .flatten()
        .collect();
        let content = match (&self.open, self.screen) {
            (None, _) => self.welcome(cx).into_any_element(),
            (Some(open), Screen::Settings) => open.settings.clone().into_any_element(),
            (Some(open), Screen::Mixes) => match &open.model {
                Ok(model) => model.table.clone().into_any_element(),
                Err(error) => v_flex()
                    .p_6()
                    .gap_1()
                    .child("The selected model can't be shown.")
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(error.clone()),
                    )
                    .into_any_element(),
            },
        };
        let is_open = self.open.is_some();

        v_flex()
            .size_full()
            .text_sm()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .when(is_open, |window| window.child(self.toolbar(cx)))
            .children(banners.into_iter().map(|text| self.banner(text, cx)))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(div().flex_1().min_w_0().child(content))
                    .when(is_open && self.simulator_shown, |row| {
                        row.child(self.simulator.clone())
                    }),
            )
    }
}

/// An error as a sentence of its own.
fn sentence(error: &Error) -> SharedString {
    let text = error.to_string();
    let mut letters = text.chars();
    let Some(first) = letters.next() else {
        return "Something went wrong.".into();
    };
    let end = if text.ends_with('.') { "" } else { "." };
    format!("{}{}{end}", first.to_uppercase(), letters.as_str()).into()
}

#[cfg(test)]
pub(crate) mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use tx_workshop_model::{Amount, MixEdit};

    use super::*;
    use crate::session::Places;
    use crate::test_card::TestCard;

    fn start(cx: &mut TestAppContext) -> (Entity<MainWindow>, &mut VisualTestContext) {
        cx.update(|cx| {
            if !cx.has_global::<Places>() {
                // Never the person's own module.
                cx.set_global(Places {
                    modules: "/no/such/folder".into(),
                    cache: "/no/such/folder".into(),
                });
            }
            crate::app::set_up(cx);
        });
        let (root, cx) = cx.add_window_view(|window, cx| {
            let main = cx.new(|cx| MainWindow::new(window, cx));
            Root::new(main, window, cx)
        });
        let main = root.read_with(cx, |root, _| root.view().clone().downcast().unwrap());
        (main, cx)
    }

    pub fn open<'a>(
        card: &TestCard,
        cx: &'a mut TestAppContext,
    ) -> (Entity<MainWindow>, &'a mut VisualTestContext) {
        let (main, cx) = start(cx);
        let folder = card.folder.clone();
        cx.update(|window, cx| main.update(cx, |main, cx| main.open_card(folder, window, cx)));
        cx.run_until_parked();
        (main, cx)
    }

    pub fn document(main: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Entity<Document> {
        main.read_with(cx, |main, _| main.model().unwrap().document.clone())
    }

    pub fn set_first_weight(main: &Entity<MainWindow>, percent: i32, cx: &mut VisualTestContext) {
        document(main, cx).update(cx, |document, cx| {
            let id = document.lines()[0].mix.id;
            let edit = MixEdit::Weight(Amount::Percent(percent));
            document.edit(|model| model.edit_mix(id, edit)).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
    }

    pub fn weights(main: &Entity<MainWindow>, cx: &mut VisualTestContext) -> Vec<String> {
        document(main, cx).read_with(cx, |document, _| {
            document.lines().iter().map(|l| l.weight.clone()).collect()
        })
    }

    pub fn look_for_changes(main: &Entity<MainWindow>, cx: &mut VisualTestContext) {
        cx.update(|window, cx| main.update(cx, |main, cx| main.look_for_changes(window, cx)));
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn new_names_on_the_card_show_in_the_table(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        let names = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| {
                let names = document.lines().iter().map(|l| l.source_name.clone());
                names.collect::<Vec<_>>()
            })
        };
        let named = |name: &str| Some(name.to_owned());
        assert_eq!(names(cx), [named("Roll"), named("Flaps"), None]);
        // Unsaved changes keep the mixes, but not the old names.
        set_first_weight(&main, 60, cx);
        card.change_radio("Flaps", "Brakes");
        look_for_changes(&main, cx);
        assert_eq!(names(cx), [named("Roll"), named("Brakes"), None]);
        assert_eq!(weights(&main, cx)[0], "60%");
    }

    pub fn has_dialog(cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| window.has_active_dialog(cx))
    }

    pub fn simulator(
        main: &Entity<MainWindow>,
        cx: &mut VisualTestContext,
    ) -> Entity<SimulatorPanel> {
        main.update(cx, |main, cx| {
            main.simulator_shown = true;
            cx.notify();
            main.simulator.clone()
        })
    }

    pub fn use_radio_mixes(
        main: &Entity<MainWindow>,
        radio: Box<Model>,
        cx: &mut VisualTestContext,
    ) {
        cx.update(|window, cx| {
            main.update(cx, |main, cx| main.use_radio_mixes(radio, window, cx));
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn edits_and_saves_a_mix(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let original = card.read();
        let (main, cx) = open(&card, cx);
        let row = cx.debug_bounds("mix-0").expect("the first mix is shown");
        cx.simulate_click(row.center(), Modifiers::none());
        cx.run_until_parked();
        let next = cx.debug_bounds("mix-1").expect("the second mix is shown");
        assert!(next.top() > row.bottom() + px(100.), "the form is open");

        set_first_weight(&main, 80, cx);
        assert_eq!(card.read(), original);
        cx.dispatch_action(crate::app::Save);
        cx.run_until_parked();
        assert_eq!(
            card.read(),
            original.replacen("weight: 100", "weight: 80", 1)
        );
        assert!(!has_dialog(cx));
        assert!(!main.read_with(cx, |main, cx| main.has_changes(cx)));
    }

    #[gpui::test]
    async fn asks_before_replacing_mixes_changed_on_the_card(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        set_first_weight(&main, 80, cx);
        let changed = card.read().replace("weight: 50", "weight: 25");
        card.write(&changed);
        cx.dispatch_action(crate::app::Save);
        cx.run_until_parked();
        assert!(has_dialog(cx));
        assert_eq!(card.read(), changed);

        // They change once more while the question is open, so it asks again.
        let shown = card.model();
        let changed = changed.replace("weight: 25", "weight: 26");
        card.write(&changed);
        let keep_mine = |on_disk: Model, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.close_all_dialogs(cx);
                main.update(cx, |main, cx| {
                    main.keep_mine(on_disk, Next::Stay, window, cx);
                });
            });
            cx.run_until_parked();
        };
        keep_mine(shown, cx);
        assert!(has_dialog(cx));
        assert_eq!(card.read(), changed);

        keep_mine(card.model(), cx);
        assert_eq!(
            card.read(),
            changed
                .replacen("weight: 100", "weight: 80", 1)
                .replace("weight: 26", "weight: 50")
        );
    }

    #[gpui::test]
    async fn using_the_cards_mixes_writes_nothing(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        set_first_weight(&main, 80, cx);
        let changed = card.read().replace("weight: 50", "weight: 25");
        card.write(&changed);
        let on_disk = card.model();
        cx.update(|window, cx| {
            main.update(cx, |main, cx| {
                main.keep_theirs(on_disk, Next::Stay, window, cx);
            });
        });
        assert_eq!(weights(&main, cx), ["100%", "25%", "100%"]);
        assert_eq!(card.read(), changed);
    }

    #[gpui::test]
    async fn picks_up_changes_unless_that_loses_edits(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        let look = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                main.update(cx, |main, cx| main.look_for_changes(window, cx));
            });
            cx.run_until_parked();
        };
        card.write(&card.read().replace("weight: 50", "weight: 25"));
        look(cx);
        assert_eq!(weights(&main, cx), ["100%", "25%", "100%"]);

        set_first_weight(&main, 80, cx);
        card.write(&card.read().replace("weight: 25", "weight: 26"));
        look(cx);
        assert_eq!(weights(&main, cx), ["80%", "25%", "100%"]);
        assert!(main.read_with(cx, |main, _| main.notice.is_some()));
    }

    #[gpui::test]
    async fn asks_about_unsaved_changes_before_closing(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        set_first_weight(&main, 80, cx);
        assert!(!cx.simulate_close());
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(weights(&main, cx)[0], "80%");
        cx.update(|window, cx| {
            main.update(cx, |main, cx| {
                main.change_document(window, cx, Document::undo);
            });
        });
        assert!(cx.simulate_close());
    }

    #[gpui::test]
    async fn says_why_a_folder_cannot_be_opened(cx: &mut TestAppContext) {
        let (main, cx) = start(cx);
        cx.update(|window, cx| {
            main.update(cx, |main, cx| {
                main.open_card("/no/such/card".into(), window, cx);
            });
        });
        cx.run_until_parked();
        assert!(main.read_with(cx, |main, _| main.error.is_some() && main.open.is_none()));
    }
}
