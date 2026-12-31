// SPDX-License-Identifier: GPL-3.0-or-later

//! The main window: opening a card, switching between screens, and saving.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable, IntoElement, ParentElement,
    PathPromptOptions, Pixels, PromptButton, PromptLevel, Render, ScrollHandle, SharedString,
    Styled, Subscription, Window, WindowHandle, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Root, Selectable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogFooter,
    h_flex,
    list::{List, ListState},
    menu::{DropdownMenu, PopupMenuItem},
    notification::Notification,
    popover::Popover,
    scroll::ScrollableElement,
    v_flex,
};
use tx_workshop_etx::{Error as EtxError, EtxFile};
use tx_workshop_model::{
    Card, DiskState, Error, Model, ModelBackup, ModelEntry, NewCard, Overwrite, Page, Part,
    RadioFile, RadioSettings, RadioType, SaveOutcome, SetupEdit, T15,
};
use tx_workshop_report::{Report, model_report, radio_report};
use tx_workshop_splash::Format;

use crate::app::{APP_NAME, Settings, open_preferences, open_window, window_with};
use crate::backups::CardBackups;
use crate::card_files::CardFiles;
use crate::compare_view::CompareView;
use crate::describe;
use crate::document::Document;
use crate::downloads::{self, DownloadsWindow};
use crate::entry_table::EntryTable;
use crate::etx::{self, Differences, OpenFile};
use crate::firmware_window;
use crate::input_table::InputTable;
use crate::labels::{self, LabelForm};
use crate::log_window;
use crate::main_screens::MainScreens;
use crate::mix_table::MixTable;
use crate::model_copies::{ModelCopies, PutBack};
use crate::model_picker::ModelList;
use crate::models::{self, Action, CardChange, CardModels, ModelForm};
use crate::moved_trims::{self, MovedTrim};
use crate::new_transmitter::{NewEvent, NewTransmitterForm};
use crate::output_table::OutputTable;
use crate::packs::Packs;
use crate::packs_view::{CardChanged, PacksView};
use crate::parts;
use crate::preferences;
use crate::previews::Previews;
use crate::profile;
use crate::radio_document::RadioDocument;
use crate::radio_group::RadioGroup;
use crate::radio_saving::{self, RadioSaving, SavingEvent};
use crate::report_window;
use crate::reports::{self, Subject};
use crate::sections::SectionPage;
use crate::session::{Places, RadioChanges};
use crate::simulator_panel::{PanelEvent, SimulatorPanel};
use crate::simulator_window::SimulatorWindow;
use crate::simulators::Simulators;
use crate::splash_window;
use crate::telemetry_screens;
use crate::themes::Themes;
use crate::themes_view::ThemesView;
use crate::to_card::{ToCard, ToCardEvent};
use crate::transmitters::{self, Found, Transmitter};
use crate::window_place::{Keeper, Which};
use crate::{buttons, checks, features, heli, model_settings, modules, telemetry, timers, usb};
use crate::{
    curves, flight_modes, global_variables, logical_switches, mixer_scripts, special_functions,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    OpenCard,
    OpenFile,
    Save,
    Undo,
    Redo,
    Quit,
}

/// What to do once there is nothing left to lose.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Next {
    Stay,
    Open {
        folder: PathBuf,
        /// The model's file name, or `None` for the one selected on the radio.
        model: Option<String>,
        /// The transmitter that the person chose to open.
        transmitter: Option<Transmitter>,
    },
    /// Open an `.etx` file.
    File(PathBuf),
    /// Save all of the open `.etx` file, to this place if there is one, and go on.
    SaveFile(Option<PathBuf>, Box<Next>),
    /// Compare the open `.etx` file with the card in this folder.
    Compare(PathBuf),
    /// Make a new model, and open it.
    Change(CardChange),
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    /// One page with a section for each part.
    Setup,
    FlightModes,
    Inputs,
    Mixes,
    Outputs,
    Curves,
    GlobalVariables,
    LogicalSwitches,
    SpecialFunctions,
    Scripts,
    Telemetry,
    MainScreens,
    TelemetryScreens,
    Models,
    Compare,
    Settings,
    Card,
    /// Puts an `.etx` file on a card.
    ToCard,
}

/// The screens in the order of the list at the side. A model's are in the
/// radio's order.
const SCREENS: [(&str, &[(&str, Screen)]); 4] = [
    (
        "Model",
        &[
            ("Manage models", Screen::Models),
            ("Model setup", Screen::Setup),
        ],
    ),
    (
        "Controls",
        &[
            ("Flight modes", Screen::FlightModes),
            ("Inputs", Screen::Inputs),
            ("Mixes", Screen::Mixes),
            ("Outputs", Screen::Outputs),
            ("Curves", Screen::Curves),
        ],
    ),
    (
        "Logic and telemetry",
        &[
            ("Global variables", Screen::GlobalVariables),
            ("Logical switches", Screen::LogicalSwitches),
            ("Special functions", Screen::SpecialFunctions),
            ("Mixer scripts", Screen::Scripts),
            ("Telemetry", Screen::Telemetry),
            ("Main screens", Screen::MainScreens),
            ("Telemetry screens", Screen::TelemetryScreens),
        ],
    ),
    (
        "Radio",
        &[
            ("Radio settings", Screen::Settings),
            ("SD card", Screen::Card),
        ],
    ),
];

/// The screens for jobs that one does now and then, which open from a menu.
const TOOLS: [(&str, Screen); 2] = [
    ("Compare models", Screen::Compare),
    ("Write to a card", Screen::ToCard),
];

fn tool(screen: Screen) -> Option<&'static str> {
    let tool = TOOLS.iter().find(|(_, other)| *other == screen)?;
    Some(tool.0)
}

/// Whether a radio has what a screen is for.
fn has_screen(radio: &RadioType, screen: Screen) -> bool {
    match screen {
        Screen::MainScreens => radio.has_colour_screen,
        Screen::TelemetryScreens => !radio.has_colour_screen,
        _ => true,
    }
}

/// Next to the simulator in a small window, a table scrolls sideways.
const SMALLEST_TABLE: Pixels = px(720.);
const SIDE_LIST_WIDTH: Pixels = px(184.);

/// A table of a part of the model, with a form to edit it.
trait ModelScreen {
    /// Whether the open form holds something that isn't valid.
    fn has_errors(&self, cx: &App) -> bool;
    /// Fills the open form again after the model changed outside it.
    fn refresh(&self, window: &mut Window, cx: &mut App);
    /// Brings the field that isn't valid into view.
    fn show_errors(&self, _: &mut Window, _: &mut App) {}
    /// Gets ready to come into view.
    fn show(&self, window: &mut Window, cx: &mut App);
    fn view(&self) -> AnyElement;
}

macro_rules! model_screen {
    ($($table:ty => $show:ident),*) => {$(
        impl ModelScreen for Entity<$table> {
            fn has_errors(&self, cx: &App) -> bool {
                self.read(cx).has_errors(cx)
            }

            fn refresh(&self, window: &mut Window, cx: &mut App) {
                self.update(cx, |table, cx| table.refresh_editor(window, cx));
            }

            fn show(&self, window: &mut Window, cx: &mut App) {
                self.update(cx, |table, cx| table.$show(window, cx));
            }

            fn view(&self) -> AnyElement {
                self.clone().into_any_element()
            }
        }
    )*};
}

model_screen!(
    InputTable => refresh_editor,
    MixTable => refresh_editor,
    OutputTable => refresh_editor,
    EntryTable => show,
    MainScreens => show
);

impl ModelScreen for Entity<SectionPage> {
    fn has_errors(&self, cx: &App) -> bool {
        self.read(cx).has_errors(cx)
    }

    fn refresh(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.refresh_editor(window, cx));
    }

    fn show_errors(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.show_errors(window, cx));
    }

    fn show(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |page, cx| page.show(window, cx));
    }

    fn view(&self) -> AnyElement {
        self.clone().into_any_element()
    }
}

struct OpenModel {
    document: Entity<Document>,
    setup: Entity<SectionPage>,
    screens: Rc<[(Screen, Box<dyn ModelScreen>)]>,
    _observer: Subscription,
}

impl OpenModel {
    /// The screen with a form that holds something that isn't valid.
    fn screen_with_errors(&self, cx: &App) -> Option<Screen> {
        let mut screens = self.screens.iter();
        let (screen, _) = screens.find(|(_, table)| table.has_errors(cx))?;
        Some(*screen)
    }

    fn table(&self, screen: Screen) -> Option<&dyn ModelScreen> {
        let mut screens = self.screens.iter();
        let (_, table) = screens.find(|(other, _)| *other == screen)?;
        Some(table.as_ref())
    }
}

struct Open {
    card: Card,
    /// The file that the card's folder belongs to, if it isn't a real card.
    file: Option<OpenFile>,
    radio: Entity<RadioDocument>,
    _radio_observer: Subscription,
    settings_page: Entity<SectionPage>,
    saving: Entity<RadioSaving>,
    _saving_observer: Subscription,
    /// The settings of the radio's list of models, for the Manage models screen.
    list_settings: Entity<RadioGroup>,
    compare: Entity<CompareView>,
    /// What EdgeTX's packs can add to the card.
    packs_page: Entity<PacksView>,
    _packs_observer: Subscription,
    /// The card's themes, if its radio has colours.
    themes_page: Option<Entity<ThemesView>>,
    _themes_observer: Option<Subscription>,
    /// Puts the open file on a card.
    to_card: Option<Entity<ToCard>>,
    _to_card_observer: Option<Subscription>,
    board: Option<String>,
    models: CardModels,
    /// The model that is selected on the radio.
    selected: Option<String>,
    /// Whether that one isn't there.
    lacks_selected: bool,
    /// The model that the person chose, if it isn't that one.
    chosen: Option<String>,
    /// The open model, or why it couldn't be read.
    model: Result<OpenModel, SharedString>,
}

/// The words of a question about which version to keep.
#[derive(Clone)]
struct Question {
    title: SharedString,
    text: &'static str,
    /// Above the other version.
    theirs: &'static str,
    keep_theirs: SharedString,
    keep_mine: SharedString,
}

/// Everything read from a card.
struct Contents {
    card: Card,
    /// A file that was just opened.
    file: Option<EtxFile>,
    models: CardModels,
    files: CardFiles,
    chosen: Option<String>,
    radio: RadioFile,
    settings: RadioSettings,
    model: Result<Model, Error>,
    /// Whether the model that is selected on the radio isn't there.
    lacks_selected: bool,
}

impl Contents {
    /// Reads the card with the chosen model, or with the one selected on the
    /// radio. Blocks while the files settle.
    fn read(folder: PathBuf, chosen: Option<String>, is_etx: bool) -> Result<Contents, Error> {
        let card = Card::open(folder)?;
        let radio = card.radio_file()?;
        let settings = radio.settings();
        let selected = settings.selected_model();
        let chosen = chosen.filter(|file| Some(file.as_str()) != selected);
        let model = (chosen.as_deref().or(selected))
            .ok_or(Error::NoSelectedModel)
            .and_then(|file| card.model_path(file))
            .and_then(Model::open);
        let selected = selected.and_then(|file| card.model_path(file).ok());
        let lacks_selected = !selected.is_some_and(|path| path.exists());
        let mut models = CardModels::read(&card, &settings);
        models.is_etx = is_etx;
        Ok(Contents {
            models,
            files: match is_etx {
                true => CardFiles::read_etx(&card, &settings),
                false => CardFiles::read(&card, &settings),
            },
            card,
            file: None,
            chosen,
            radio,
            settings,
            model,
            lacks_selected,
        })
    }
}

impl Contents {
    /// Reads the card to open it. That is with its first model if the person chose
    /// none and the selected one isn't there.
    fn open(folder: PathBuf, chosen: Option<String>, is_etx: bool) -> Result<Contents, Error> {
        let is_chosen = chosen.is_some();
        let contents = Contents::read(folder.clone(), chosen, is_etx)?;
        match contents.models.list.models.first() {
            Some(first) if contents.lacks_selected && !is_chosen => {
                Contents::read(folder, Some(first.file.clone()), is_etx)
            }
            _ => Ok(contents),
        }
    }

    /// Opens an `.etx` file. Also says what isn't in it.
    fn open_file(path: PathBuf, work: &Path) -> Result<(Contents, Option<Differences>), EtxError> {
        let file = EtxFile::open(path, work)?;
        let folder = file.card().folder().to_owned();
        hide_folder(&folder);
        let mut contents = Contents::open(folder, None, true)?;
        let differences = Differences::of(&file)?;
        contents.file = Some(file);
        Ok((contents, differences))
    }
}

/// The app's main window.
pub struct MainWindow {
    open: Option<Open>,
    screen: Screen,
    /// What to go back to from a tool.
    before_tool: Screen,
    /// Where the list of screens at the side is scrolled to.
    side_scroll: ScrollHandle,
    simulator: Entity<SimulatorPanel>,
    simulator_shown: bool,
    /// Reads the tracks of another voice.
    voice_files: Option<gpui::Task<()>>,
    /// The simulator's own window, while it has one.
    simulator_window: Option<WindowHandle<Root>>,
    _place: Entity<Keeper>,
    simulators: Entity<Simulators>,
    packs: Entity<Packs>,
    themes: Entity<Themes>,
    loading: bool,
    saving: bool,
    /// What to do once the radio's settings are saved.
    after_settings: Option<Next>,
    /// A card that can't be opened because its settings are empty or gone, while
    /// the app has copies of them.
    without_settings: Option<PathBuf>,
    /// Counts opened cards and saves, so that a slower read from before one of
    /// them can be told apart and dropped.
    changes: u64,
    error: Option<SharedString>,
    /// The list of models, while it is open.
    picker: Option<Entity<ListState<ModelList>>>,
    transmitters: Vec<transmitters::Entry>,
    /// The form for a new one, or the question about its values, while it is open.
    transmitter_form: Option<Subscription>,
    /// Values that go in the radio's settings once this transmitter's card is open.
    to_put: Option<(Transmitter, NewCard, Vec<profile::Part>)>,
    /// The form for a new model, while it is open.
    model_form: Option<Subscription>,
    /// The form for the name of a label, while it is open.
    label_form: Option<Subscription>,
    /// The labels that are ticked on the Manage models screen.
    ticked_labels: Vec<String>,
    /// Something changed on the card that will matter when saving.
    notice: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

/// A heading in the list at the side, which folds with the one on the page.
fn side_heading(
    page: &Entity<SectionPage>,
    heading: &'static str,
    folded: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let page = page.clone();
    let chevron = match folded {
        true => IconName::ChevronRight,
        false => IconName::ChevronDown,
    };
    h_flex()
        .id(SharedString::from(format!("side-heading-{heading}")))
        .debug_selector(move || format!("side-heading-{heading}"))
        .mt_1p5()
        .h_5()
        .pl_4()
        .pr_2()
        .gap_1()
        .rounded(cx.theme().radius)
        .cursor_pointer()
        .tab_index(0)
        .aria_label(heading)
        .aria_expanded(!folded)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .hover(|item| item.bg(cx.theme().accent.opacity(0.6)))
        .focus_visible(|item| item.bg(cx.theme().accent))
        .on_click(move |_, _, cx| {
            page.update(cx, |page, cx| page.set_folded(heading, !folded, cx));
        })
        .child(heading)
        .child(Icon::new(chevron).xsmall())
}

impl MainWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> MainWindow {
        let simulators = cx.new(|cx| Simulators::new(cx));
        let simulator = cx.new(|cx| SimulatorPanel::new(simulators.clone(), window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&simulator, window, |this, _, event, window, cx| {
                this.simulator_event(event.clone(), window, cx);
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                preferences::system_appearance_changed(window, cx);
            }),
            // The radio may have written to the card while the person was away.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.look_for_changes(window, cx);
                    this.look_for_transmitters(cx);
                }
            }),
            cx.observe_global::<transmitters::Changed>(Self::look_for_transmitters),
        ];
        let window_handle = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            window_handle
                .update(cx, |this, cx| this.may_leave(Next::Quit, window, cx))
                .unwrap_or(true)
        });
        let mut this = MainWindow {
            open: None,
            screen: Screen::Mixes,
            before_tool: Screen::Mixes,
            side_scroll: ScrollHandle::new(),
            simulator,
            simulator_shown: false,
            voice_files: None,
            simulator_window: None,
            _place: cx.new(|cx| Keeper::new(Which::Main, window, cx)),
            simulators,
            packs: cx.new(|cx| Packs::new(cx)),
            themes: cx.new(Themes::new),
            loading: false,
            saving: false,
            after_settings: None,
            without_settings: None,
            changes: 0,
            error: None,
            picker: None,
            transmitters: Vec::new(),
            to_put: None,
            transmitter_form: None,
            model_form: None,
            label_form: None,
            ticked_labels: Vec::new(),
            notice: None,
            _subscriptions: subscriptions,
        };
        this.look_for_transmitters(cx);
        this
    }

    /// Reads the list of transmitters again, and which of their cards are there.
    fn look_for_transmitters(&mut self, cx: &mut Context<Self>) {
        let list = cx.global::<Places>().transmitters.clone();
        let work = cx.background_spawn(async move { transmitters::look(&list) });
        cx.spawn(async move |this, cx| {
            let transmitters = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(page) = this.open.as_ref().and_then(|open| open.to_card.as_ref()) {
                    let cards = transmitters.clone();
                    page.update(cx, |page, cx| page.set_cards(cards, cx));
                }
                this.transmitters = transmitters;
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts the card that was opened in the list. If it is the first one of a
    /// transmitter with defaults, and has other values, asks which to use.
    fn note_opened(
        &mut self,
        folder: PathBuf,
        board: Option<String>,
        on_card: Option<NewCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = cx.global::<Places>().transmitters.clone();
        let at = folder.clone();
        let work = cx.background_spawn(async move {
            transmitters::opened(&list, &folder, board, on_card.as_ref())
        });
        cx.spawn_in(window, async move |this, cx| {
            let noted = work.await;
            this.update_in(cx, |this, window, cx| {
                cx.set_global(transmitters::Changed);
                match noted {
                    Ok(Some((transmitter, on_card))) => {
                        let is_open = |open: &Open| open.card.folder() == at;
                        // One that is waiting for its values has its answer.
                        if this.open.as_ref().is_some_and(is_open) && this.to_put.is_none() {
                            this.ask_about_values(transmitter, on_card, window, cx);
                        }
                    }
                    Ok(None) => {}
                    // The list is only a convenience, so go on without it.
                    Err(error) => eprintln!("The list of transmitters wasn't saved: {error}"),
                }
                this.put_waiting_values(window, cx);
            })
        })
        .detach_and_log_err(cx);
    }

    fn ask_about_values(
        &mut self,
        transmitter: Transmitter,
        on_card: NewCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = transmitter.clone();
        let Some(question) = profile::Question::new(transmitter, on_card) else {
            return;
        };
        let question = cx.new(|_| question);
        let answered = move |this: &mut MainWindow,
                             _: &Entity<profile::Question>,
                             answer: &profile::Answer,
                             window: &mut Window,
                             cx: &mut Context<Self>| {
            window.close_dialog(cx);
            this.transmitter_form = None;
            let new = answer.transmitter.clone();
            let list = &cx.global::<Places>().transmitters;
            if let Err(error) = transmitters::change(list, &old, Some(new.clone())) {
                eprintln!("The list of transmitters wasn't saved: {error}");
            }
            cx.set_global(transmitters::Changed);
            if let Some(values) = new.defaults.clone().filter(|_| !answer.to_card.is_empty()) {
                this.put_on_card(new, values, answer.to_card.clone(), window, cx);
            }
        };
        self.transmitter_form = Some(cx.subscribe_in(&question, window, answered));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("Which settings do you want to use?")
                .w(px(560.))
                .on_ok(stay_open)
                .overlay_closable(false)
                .child(question.clone())
        });
    }

    /// Changes the radio's settings to these values. They are on the card once the
    /// person saves them there.
    pub fn put_on_card(
        &mut self,
        transmitter: Transmitter,
        values: NewCard,
        parts: Vec<profile::Part>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_open = (self.open_transmitter(cx)).is_some_and(|open| open.is_same(&transmitter));
        self.to_put = Some((transmitter.clone(), values, parts));
        match is_open {
            true => self.put_waiting_values(window, cx),
            false => self.open_card_of(transmitter, window, cx),
        }
    }

    fn put_waiting_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((transmitter, values, parts)) = self.to_put.take() else {
            return;
        };
        let Some(open) = self.open.as_ref().filter(|open| open.file.is_none()) else {
            return;
        };
        let folder = std::path::absolute(open.card.folder()).unwrap_or_default();
        let board = transmitters::board(open.radio.read(cx).settings());
        if folder != transmitter.folder || board != transmitter.board {
            return;
        }
        let radio = open.radio.clone();
        let done = radio.update(cx, |radio, cx| {
            cx.notify();
            parts.iter().try_for_each(|part| {
                let (name, value) = part.setting(&values);
                radio.set(&[name.to_owned()], &value)
            })
        });
        self.show_screen(Screen::Settings, window, cx);
        let note = match done {
            Ok(()) => {
                let names: Vec<_> = parts.iter().map(|part| part.label()).collect();
                Notification::info(format!(
                    "{} changed here, but not on the card yet. To put that there, choose “Save \
                     settings”.",
                    names.join(", ")
                ))
            }
            Err(error) => Notification::error(sentence(&error)),
        };
        window.push_notification(note.autohide(false), cx);
    }

    /// The transmitter that the open card belongs to, once it is in the list.
    fn open_transmitter(&self, cx: &App) -> Option<&Transmitter> {
        let open = self.open.as_ref()?;
        let board = transmitters::board(open.radio.read(cx).settings());
        let folder = std::path::absolute(open.card.folder()).ok()?;
        let mut all = self.transmitters.iter().map(|entry| &entry.transmitter);
        all.find(|known| known.folder == folder && known.board == board)
    }

    /// Shows the form to make a card, for a transmitter in the list or for a new
    /// one.
    pub fn make_transmitter(
        &mut self,
        profile: Option<Transmitter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (simulators, packs) = (self.simulators.clone(), self.packs.clone());
        let form = cx.new(|cx| NewTransmitterForm::new(simulators, packs, profile, window, cx));
        let done = |this: &mut MainWindow,
                    _: &Entity<NewTransmitterForm>,
                    event: &NewEvent,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            window.close_dialog(cx);
            this.transmitter_form = None;
            if let NewEvent::Made(transmitter) = event {
                cx.set_global(transmitters::Changed);
                this.open_card_of(transmitter.clone(), window, cx);
            }
        };
        self.transmitter_form = Some(cx.subscribe_in(&form, window, done));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("New transmitter")
                .w(px(528.))
                .on_ok(stay_open)
                .child(form.clone())
        });
    }

    fn model(&self) -> Option<&OpenModel> {
        self.open.as_ref()?.model.as_ref().ok()
    }

    fn has_changes(&self, cx: &App) -> bool {
        self.model()
            .is_some_and(|model| model.document.read(cx).model().has_changes())
    }

    /// Whether there is anything that can be saved to the card.
    fn has_unsaved(&self, cx: &App) -> bool {
        let settings = self.open.as_ref();
        self.has_changes(cx)
            || settings.is_some_and(|open| open.saving.read(cx).has_unsaved(cx))
            || self.etx().is_some_and(|file| file.is_changed)
    }

    /// The open `.etx` file, if it isn't a card.
    fn etx(&self) -> Option<&OpenFile> {
        self.open.as_ref()?.file.as_ref()
    }

    /// Whether this is the working folder of the open `.etx` file.
    fn is_etx(&self, folder: &Path) -> bool {
        self.etx()
            .is_some_and(|open| open.file.card().folder() == folder)
    }

    fn is_saving(&self, cx: &App) -> bool {
        let settings = self.open.as_ref();
        self.saving
            || settings.is_some_and(|open| {
                let to_card = open.to_card.as_ref();
                open.saving.read(cx).is_busy() || to_card.is_some_and(|it| it.read(cx).is_busy())
            })
    }

    /// The open model as it would be saved.
    fn edited(&self, cx: &App) -> Option<Vec<u8>> {
        let open = self.model()?;
        Some(open.document.read(cx).model().to_bytes())
    }

    /// Whether nothing would be lost by doing `next` now. If something would,
    /// asks the person first and does `next` afterwards.
    fn may_leave(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_saving(cx) {
            // The file is being replaced. Let that finish, or fail and say so.
            window.push_notification(
                Notification::info("Still saving. Try again in a moment."),
                cx,
            );
            return false;
        }
        if matches!(next, Next::Quit) && firmware_window::is_writing(cx) {
            window.push_notification(
                Notification::warning(
                    "A radio's firmware is still being written. Quit when that is done.",
                ),
                cx,
            );
            return false;
        }
        if matches!(next, Next::Quit) && splash_window::asks_before_quitting(cx) {
            return false;
        }
        if self.etx().is_some() {
            return self.may_leave_file(next, window, cx);
        }
        if !self.has_changes(cx) {
            return self.may_leave_settings(next, window, cx);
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
                Ok(1) if this.may_leave_settings(next.clone(), window, cx) => {
                    this.go(next, window, cx);
                }
                _ => {}
            })
        })
        .detach_and_log_err(cx);
        false
    }

    /// Like [`may_leave`](Self::may_leave), for an `.etx` file. Within the file,
    /// changes to a model go to the working folder without a question, as they
    /// are only kept once the file is saved.
    fn may_leave_file(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let stays = match &next {
            Next::Quit | Next::File(_) => false,
            Next::Open { folder, .. } => self.is_etx(folder),
            Next::Stay | Next::SaveFile(..) | Next::Compare(_) | Next::Change(_) => true,
        };
        if stays {
            if self.has_changes(cx) {
                self.write_open_model(next, window, cx);
                return false;
            }
            return matches!(next, Next::SaveFile(..)) || self.may_leave_radio(next, window, cx);
        }
        if !self.has_unsaved(cx) {
            return self.may_leave_radio(next, window, cx);
        }
        let name = self.etx().map(OpenFile::name).unwrap_or_default();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Save your changes to {name}?"),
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

    /// Notes that something in the working folder of an `.etx` file is another
    /// thing now, and finds out whether that still differs from the file.
    fn working_folder_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.open.as_ref().and_then(|open| open.to_card.as_ref()) {
            page.update(cx, |page, cx| page.forget(cx));
        }
        let Some(open) = self.open.as_mut().and_then(|open| open.file.as_mut()) else {
            return;
        };
        open.is_changed = true;
        let file = open.file.clone();
        let check = cx.background_spawn(async move { file.has_changes() });
        open.check = Some(cx.spawn_in(window, async move |this, cx| {
            let has_changes = check.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(open) = this.open.as_mut().and_then(|open| open.file.as_mut()) {
                    open.is_changed = has_changes.unwrap_or(true);
                }
                window.set_window_edited(this.has_unsaved(cx));
                cx.notify();
            });
        }));
    }

    /// Saves the settings in the working folder if they changed, and then the
    /// file. The open model is there already.
    fn save_file(
        &mut self,
        to: Option<PathBuf>,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &self.open else { return };
        if open.saving.read(cx).has_unsaved(cx) {
            let next = Next::SaveFile(to, Box::new(next));
            self.save_settings(Some(next), window, cx);
            return;
        }
        let Some(mut file) = self.etx().map(|open| open.file.clone()) else {
            return;
        };
        self.saving = true;
        self.changes += 1;
        cx.notify();
        let write = cx.background_spawn(async move {
            let result = match to {
                Some(path) => file.save_as(path),
                None => file.save(),
            };
            (file, result)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (file, result) = write.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                match result {
                    Ok(()) => {
                        if let Some(open) = &mut this.open {
                            open.file = Some(OpenFile::new(file));
                        }
                        this.notice = None;
                        window.set_window_edited(this.has_unsaved(cx));
                        if next != Next::Stay && this.may_leave(next.clone(), window, cx) {
                            this.go(next, window, cx);
                        }
                    }
                    Err(EtxError::NoName) => this.save_file_as(next, window, cx),
                    Err(EtxError::ChangedOnDisk(path)) => {
                        this.ask_to_replace_file(path, next, window, cx);
                    }
                    Err(error) => {
                        let text = format!("{} The file wasn't saved.", sentence(&error));
                        window.push_notification(Notification::error(text).autohide(false), cx);
                    }
                }
            })
        })
        .detach_and_log_err(cx);
    }

    fn ask_to_replace_file(
        &mut self,
        path: PathBuf,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.etx().map(OpenFile::name).unwrap_or_default();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Replace {name}?"),
            Some(
                "Another program changed this file after you opened it. If you replace it, those \
                 changes are lost.",
            ),
            &[
                PromptButton::ok("Save under another name…"),
                PromptButton::new("Replace"),
                PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(0) => this.save_file_as(next, window, cx),
                Ok(1) => this.save_to(Some(path), next, window, cx),
                _ => {}
            })
        })
        .detach_and_log_err(cx);
    }

    /// Asks for a place, and saves the open `.etx` file there.
    fn save_file_as(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_for_place(window, cx, move |this, path, window, cx| {
            this.save_to(Some(path), next, window, cx);
        });
    }

    /// Saves everything in the open `.etx` file.
    fn save_to(
        &mut self,
        path: Option<PathBuf>,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_saving(cx) || self.loading || self.show_errors("Nothing was saved.", window, cx)
        {
            return;
        }
        let next = Next::SaveFile(path, Box::new(next));
        if self.may_leave(next.clone(), window, cx) {
            self.go(next, window, cx);
        }
    }

    /// Asks where to put an `.etx` file.
    fn ask_for_place(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let now = self.etx().and_then(|open| open.file.path());
        let folder = now.and_then(Path::parent).map(Path::to_owned);
        let folder = folder.or_else(dirs::document_dir).or_else(dirs::home_dir);
        let name = match self.etx() {
            Some(open) if open.file.path().is_some() => open.name().to_string(),
            _ => {
                let transmitter = self.open_transmitter(cx).map(Transmitter::label);
                etx::file_name(&transmitter.unwrap_or_default())
            }
        };
        let chosen = cx.prompt_for_new_path(&folder.unwrap_or_default(), Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(path))) => {
                    let path = reports::with_ending(path, tx_workshop_etx::EXTENSION);
                    then(this, path, window, cx);
                }
                Ok(Err(error)) => {
                    let text = format!("Couldn't ask for a place: {error}");
                    window.push_notification(Notification::error(text), cx);
                }
                _ => {}
            })
        })
        .detach_and_log_err(cx);
    }

    /// Puts what is on the card into a new `.etx` file.
    fn export_card(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        if self.is_saving(cx) || self.loading {
            let text = "The card is busy. Try again in a moment.";
            window.push_notification(Notification::info(text), cx);
            return;
        }
        let card = open.card.clone();
        let work = cx.global::<Places>().etx.clone();
        let has_unsaved = self.has_unsaved(cx);
        self.saving = true;
        cx.notify();
        let write = cx.background_spawn(async move {
            let mut file = EtxFile::of_card(&card, &work)?;
            file.save_as(path)?;
            let models = file.card().models()?.len();
            let differences = Differences::of(&file)?;
            Ok((OpenFile::new(file).name(), models, differences))
        });
        cx.spawn_in(window, async move |this, cx| {
            let written: Result<_, EtxError> = write.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                let (name, models, differences) = match written {
                    Ok(written) => written,
                    Err(error) => {
                        let text = format!("{} The file wasn't saved.", sentence(&error));
                        window.push_notification(Notification::error(text).autohide(false), cx);
                        return;
                    }
                };
                let models = match models {
                    1 => "1 model".to_owned(),
                    count => format!("{count} models"),
                };
                let mut text = format!("{name} now has {models} and the radio's settings.");
                if has_unsaved {
                    text += " Your changes that aren't saved on the card aren't in it.";
                }
                let stays = has_unsaved || differences.as_ref().is_some_and(|all| all.stays);
                if let Some(differences) = differences {
                    text = format!("{text} {}", differences.text);
                }
                let note = match stays {
                    true => Notification::warning(text).autohide(false),
                    false => Notification::success(text),
                };
                window.push_notification(note, cx);
            })
        })
        .detach_and_log_err(cx);
    }

    fn follow_to_card(&mut self, event: &ToCardEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ToCardEvent::Compare(folder) => {
                let next = Next::Compare(folder.clone());
                if self.is_saving(cx) || self.loading {
                    let text = "The file is busy. Try again in a moment.";
                    window.push_notification(Notification::info(text), cx);
                } else if self.has_unsaved(cx) {
                    self.ask_to_save_first(next, window, cx);
                } else {
                    self.go(next, window, cx);
                }
            }
            ToCardEvent::Write => {
                let page = self.open.as_ref().and_then(|open| open.to_card.clone());
                let has_unsaved = self.has_unsaved(cx);
                if let Some(page) = page {
                    page.update(cx, |page, cx| match has_unsaved {
                        true => page.forget(cx),
                        false => page.write(window, cx),
                    });
                }
            }
            ToCardEvent::Open(folder) => self.open_card(folder.clone(), window, cx),
        }
    }

    /// Asks to save the open `.etx` file before something that needs it as it is.
    fn ask_to_save_first(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.etx().map(OpenFile::name).unwrap_or_default();
        let answer = window.prompt(
            PromptLevel::Info,
            &format!("Save your changes to {name} first?"),
            Some("What goes on the card is what is in the saved file."),
            &[PromptButton::ok("Save"), PromptButton::cancel("Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                if answer == Ok(0) {
                    this.save(next, window, cx);
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Lets the person choose an `.etx` file to open.
    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |this, window, cx| match chosen {
                Ok(Ok(Some(mut files))) => {
                    if let Some(file) = files.pop() {
                        this.open_file(file, window, cx);
                    }
                }
                Ok(Err(error)) => {
                    this.error = Some(format!("Couldn't show the file picker: {error}").into());
                    cx.notify();
                }
                Ok(Ok(None)) | Err(_) => {}
            })
        })
        .detach_and_log_err(cx);
    }

    fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let next = Next::File(path);
        if self.may_leave(next.clone(), window, cx) {
            self.go(next, window, cx);
        }
    }

    fn load_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        self.changes += 1;
        self.error = None;
        self.without_settings = None;
        cx.notify();
        let started = self.changes;
        let before = self.edited(cx);
        let next = Next::File(path.clone());
        let work = cx.global::<Places>().etx.clone();
        let read = cx.background_spawn(async move { Contents::open_file(path, &work) });
        cx.spawn_in(window, async move |this, cx| {
            let contents = read.await;
            this.update_in(cx, |this, window, cx| {
                if this.changes != started {
                    return;
                }
                this.loading = false;
                cx.notify();
                match contents {
                    Ok((contents, differences)) => {
                        // Someone may have typed while it was loading.
                        if this.edited(cx) != before && !this.may_leave(next, window, cx) {
                            return;
                        }
                        this.show(contents, window, cx);
                        if let Some(differences) = differences {
                            let note = Notification::info(differences.text);
                            window.push_notification(note.autohide(!differences.stays), cx);
                        }
                    }
                    Err(error) => this.error = Some(sentence(&error)),
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Like [`may_leave`](Self::may_leave), for the radio's settings.
    fn may_leave_settings(
        &mut self,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(open) = &self.open else { return true };
        // They stay with the other models of the card.
        let leaves_card = match &next {
            Next::Quit => true,
            Next::Open { folder, .. } => folder != open.card.folder(),
            Next::File(_) => true,
            Next::Stay | Next::SaveFile(..) | Next::Compare(_) | Next::Change(_) => false,
        };
        if !leaves_card || !open.saving.read(cx).has_unsaved(cx) {
            return self.may_leave_radio(next, window, cx);
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Save your changes to the radio's settings?",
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
                Ok(0) => this.save_settings(Some(next), window, cx),
                Ok(1) if this.may_leave_radio(next.clone(), window, cx) => {
                    this.go(next, window, cx);
                }
                _ => {}
            })
        })
        .detach_and_log_err(cx);
        false
    }

    fn save_settings(&mut self, next: Option<Next>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let saving = open.saving.clone();
        let leaving = next.is_some();
        self.after_settings = next;
        saving.update(cx, |saving, cx| saving.save(leaving, window, cx));
    }

    fn settings_written(&mut self, leaving: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A slower read from before this is out of date.
        self.changes += 1;
        self.working_folder_changed(window, cx);
        window.set_window_edited(self.has_unsaved(cx));
        if let Some(open) = &mut self.open
            && open.chosen.is_none()
            && open.radio.read(cx).settings().selected_model() != open.selected.as_deref()
        {
            // Selecting another model for the radio doesn't open it here.
            open.chosen = open.file(cx);
        }
        if let Some(next) = self.after_settings.take().filter(|_| leaving) {
            if self.may_leave(next.clone(), window, cx) {
                self.go(next, window, cx);
            }
        } else {
            self.look_for_changes(window, cx);
        }
    }

    /// Offers the copies of a card's settings, if the card has none of its own.
    fn restore_settings(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let file = RadioFile::from_bytes(folder.join("RADIO/radio.yml"), Vec::new());
        let backups = CardBackups::of_card(&folder, cx).radio;
        let this = cx.entity().downgrade();
        let then = move |result: Result<RadioFile, Error>, window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| match result {
                Ok(_) => this.open_card(folder.clone(), window, cx),
                Err(error) => {
                    let text = radio_saving::explain(&error, "The copy wasn't put back.");
                    window.push_notification(Notification::error(text).autohide(false), cx);
                }
            });
        };
        radio_saving::choose_copy(file, backups, false, then, window, cx);
    }

    /// Like [`may_leave`](Self::may_leave), for changes that were made on the
    /// simulated radio and are nowhere else.
    fn may_leave_radio(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Changing labels leaves the radio and its changes as they are.
        let keeps_radio = matches!(&next, Next::Change(change) if change.is_about_labels());
        if keeps_radio || !self.simulator.read(cx).has_radio_changes() {
            return true;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Lose the changes made on the simulated radio?",
            Some("They are nowhere else. To keep them, cancel and use them in the app first."),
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
        if window.has_active_dialog(cx) || window.has_active_prompt() {
            return;
        }
        match command {
            Command::OpenCard => self.choose_card(window, cx),
            Command::OpenFile => self.choose_file(window, cx),
            Command::Save if self.etx().is_some() => self.save(Next::Stay, window, cx),
            Command::Save => {
                let settings =
                    (self.open.as_ref()).is_some_and(|o| o.saving.read(cx).has_unsaved(cx));
                if settings && (self.screen == Screen::Settings || !self.has_changes(cx)) {
                    self.save_settings(None, window, cx);
                } else {
                    self.save(Next::Stay, window, cx);
                }
            }
            Command::Undo => self.change_document(window, cx, Document::undo),
            Command::Redo => self.change_document(window, cx, Document::redo),
            Command::Quit => {
                if self.may_leave(Next::Quit, window, cx) {
                    cx.quit();
                } else {
                    window.activate_window();
                }
            }
        }
    }

    fn go(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        match next {
            Next::Stay => {}
            Next::Open {
                folder,
                model,
                transmitter,
            } => self.load(folder, model, transmitter, window, cx),
            Next::File(path) => self.load_file(path, window, cx),
            Next::SaveFile(to, next) => self.save_file(to, *next, window, cx),
            Next::Compare(folder) => {
                if let Some(open) = &self.open
                    && let (Some(file), Some(page)) = (&open.file, &open.to_card)
                {
                    let file = file.file.clone();
                    page.update(cx, |page, cx| page.compare(file, folder, window, cx));
                }
            }
            Next::Change(change) => self.change_card(change, window, cx),
            Next::Quit => cx.quit(),
        }
    }

    /// Does what the person asks for on the Manage models screen.
    pub fn model_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::New => self.make_model(None, window, cx),
            Action::Copy(entry) => self.make_model(Some(entry), window, cx),
            Action::Open(file) => self.open_model(file, window, cx),
            Action::Select(file) => {
                let Some(open) = &self.open else { return };
                let settings = open.list_settings.clone();
                settings.update(cx, |settings, cx| settings.select_model(&file, window, cx));
            }
            Action::ShowSettings => self.show_screen(Screen::Settings, window, cx),
            Action::Restore(file) => self.change_card(CardChange::Restore(file), window, cx),
            Action::ShowCopies => self.show_model_copies(window, cx),
            Action::ClickLabel(label) => {
                let Some(open) = &self.open else { return };
                let label_match = open.radio.read(cx).settings().label_match();
                self.ticked_labels = label_match.after_click(&self.ticked_labels, &label);
                cx.notify();
            }
            Action::NewLabel => self.name_label(None, window, cx),
            Action::RenameLabel(label) => self.name_label(Some(label), window, cx),
            Action::DeleteLabel(label) => {
                let Some(open) = &self.open else { return };
                let question = labels::delete_question(&label, &open.models);
                self.ask_to_change(
                    "Delete",
                    question,
                    CardChange::DeleteLabel(label),
                    window,
                    cx,
                );
            }
            Action::Change(change) => self.change_labels(change, window, cx),
            Action::Delete(entry) => {
                let Some(open) = &self.open else { return };
                let is_open = open.file(cx).as_ref() == Some(&entry.file);
                let has_changes = is_open && self.has_changes(cx);
                let (title, detail) =
                    models::delete_question(&entry, open.file.is_some(), has_changes);
                let buttons = [PromptButton::new("Delete"), PromptButton::cancel("Cancel")];
                let level = PromptLevel::Warning;
                let answer = window.prompt(level, &title, Some(&detail), &buttons, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let answer = answer.await;
                    this.update_in(cx, |this, window, cx| {
                        if answer == Ok(0) {
                            this.change_card(CardChange::Delete(entry.file), window, cx);
                        }
                    })
                })
                .detach_and_log_err(cx);
            }
        }
    }

    /// Shows the form for a new label, or for another name of `label`.
    fn name_label(&mut self, label: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let all = open.models.list.labels.clone();
        let language = open.models.label_match.language;
        let form = cx.new(|cx| LabelForm::new(label, all.clone(), language, window, cx));
        let title = SharedString::from(form.read(cx).title());
        let done = move |this: &mut MainWindow,
                         _: &Entity<LabelForm>,
                         event: &models::FormEvent,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            window.close_dialog(cx);
            this.label_form = None;
            let models::FormEvent::Done(change) = event else {
                return;
            };
            match change {
                CardChange::RenameLabel(label, new) if all.contains(new) => {
                    let question = labels::merge_question(label, new);
                    this.ask_to_change("Put together", question, change.clone(), window, cx);
                }
                _ => this.change_labels(change.clone(), window, cx),
            }
        };
        self.label_form = Some(cx.subscribe_in(&form, window, done));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(title.clone())
                .w(px(360.))
                .on_ok(stay_open)
                .child(form.clone())
        });
    }

    /// Changes labels on the card once the person agrees.
    fn ask_to_change(
        &mut self,
        yes: &'static str,
        (title, detail): (String, String),
        change: CardChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let buttons = [PromptButton::new(yes), PromptButton::cancel("Cancel")];
        let level = PromptLevel::Warning;
        let answer = window.prompt(level, &title, Some(&detail), &buttons, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                if answer == Ok(0) {
                    this.change_labels(change, window, cx);
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Changes labels on the card. The open model has to be saved first if that
    /// changes its file.
    fn change_labels(&mut self, change: CardChange, window: &mut Window, cx: &mut Context<Self>) {
        let open_file = self.open.as_ref().and_then(|open| open.file(cx));
        let changes_open_model = match &change {
            CardChange::Label(file, ..) => open_file.as_ref() == Some(file),
            CardChange::RenameLabel(..) | CardChange::DeleteLabel(_) => true,
            _ => false,
        };
        let next = Next::Change(change.clone());
        if !changes_open_model || self.may_leave(next, window, cx) {
            self.change_card(change, window, cx);
        }
    }

    /// Shows the form for a new model, or for a copy of `source`.
    fn make_model(
        &mut self,
        source: Option<ModelEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &self.open else { return };
        let card = open.models.clone();
        let form = cx.new(|cx| ModelForm::new(&card, source, window, cx));
        let title = SharedString::from(form.read(cx).title());
        let done = |this: &mut MainWindow,
                    _: &Entity<ModelForm>,
                    event: &models::FormEvent,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            window.close_dialog(cx);
            this.model_form = None;
            if let models::FormEvent::Done(change) = event {
                // The new model opens in place of this one, and a copy is made
                // from the file.
                let next = Next::Change(change.clone());
                if this.may_leave(next.clone(), window, cx) {
                    this.go(next, window, cx);
                }
            }
        };
        self.model_form = Some(cx.subscribe_in(&form, window, done));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(title.clone())
                .w(px(440.))
                .on_ok(stay_open)
                .child(form.clone())
        });
    }

    /// Changes which models are on the card.
    fn change_card(&mut self, change: CardChange, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.loading {
            let text = "The card is busy. Try again in a moment.";
            window.push_notification(Notification::info(text), cx);
            return;
        }
        let Some(open) = &self.open else { return };
        let (card, open_file) = (open.card.clone(), open.file(cx));
        // The person chose not to save these.
        let has_edits = self.has_changes(cx);
        let edited = open_file.clone().filter(|_| has_edits);
        let drops_edits = move |file: &str| edited.as_deref() == Some(file);
        // Nothing else touches the card's files until this is done.
        self.saving = true;
        self.changes += 1;
        cx.notify();
        let folder = card.folder().to_owned();
        let renamed = match &change {
            CardChange::RenameLabel(label, new) => Some((label.clone(), new.clone())),
            _ => None,
        };
        let opens = matches!(change, CardChange::Create(_) | CardChange::Copy(..));
        let puts_back = matches!(change, CardChange::PutBack(..));
        let backups = CardBackups::of_card(card.folder(), cx).radio;
        let work = cx.background_spawn(async move {
            // The model to open, or `None` to keep the open one.
            let mut next = None;
            match change {
                CardChange::Create(new) => next = Some(Some(card.create_model(&new)?)),
                CardChange::Copy(file, changes) => {
                    next = Some(Some(card.copy_model(&file, &changes)?));
                }
                CardChange::Delete(file) => {
                    card.delete_model(&file)?;
                    next = (open_file == Some(file)).then_some(None);
                }
                CardChange::Restore(file) => {
                    card.restore_model(&file)?;
                }
                CardChange::PutBack(backup, files) => {
                    let reloads = open_file.as_ref().is_some_and(|own| files.contains(own));
                    card.restore_models(&backup, &files, &backups)?;
                    next = reloads.then(|| open_file.clone());
                }
                CardChange::Label(file, label, on) => {
                    card.label_model(&file, &label, on)?;
                    next = drops_edits(&file).then(|| open_file.clone());
                }
                CardChange::RenameLabel(label, new) => {
                    card.rename_label(&label, &new)?;
                    next = has_edits.then(|| open_file.clone());
                }
                CardChange::DeleteLabel(label) => {
                    card.delete_label(&label)?;
                    next = has_edits.then(|| open_file.clone());
                }
                CardChange::AddLabel(name) => card.add_label(&name)?,
                CardChange::MoveLabel(label, place) => card.move_label(&label, place)?,
                CardChange::Sort(order) => card.set_model_order(order)?,
            }
            Ok(next)
        });
        cx.spawn_in(window, async move |this, cx| {
            let done: Result<_, Error> = work.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                if let (Ok(_), Some((old, new))) = (&done, renamed) {
                    let ticked = &mut this.ticked_labels;
                    if ticked.contains(&new) {
                        ticked.retain(|label| *label != old);
                    } else if let Some(label) = ticked.iter_mut().find(|label| **label == old) {
                        *label = new;
                    }
                }
                if done.is_ok() {
                    this.working_folder_changed(window, cx);
                }
                match done {
                    Ok(Some(model)) => {
                        if model.is_some() && opens {
                            this.screen = Screen::Setup;
                        }
                        this.load(folder, model, None, window, cx);
                    }
                    Ok(None) => this.look_for_changes(window, cx),
                    Err(error) => {
                        let text = match puts_back {
                            true => radio_saving::explain(&error, "No model was put back."),
                            false => sentence(&error),
                        };
                        window.push_notification(Notification::error(text).autohide(false), cx);
                        // Some files can be different all the same.
                        this.look_for_changes(window, cx);
                    }
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// Lists the copies of the card's models, to put some back.
    fn show_model_copies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let card = open.card.clone();
        let backups = CardBackups::of_card(card.folder(), cx);
        let is_kept = backups.are_kept();
        let folder = card.folder().to_owned();
        let read = cx.background_spawn(async move { card.model_backups(&backups.radio) });
        cx.spawn_in(window, async move |this, cx| {
            let all = read.await;
            this.update_in(cx, |this, window, cx| {
                let is_here = |open: &Open| open.card.folder() == folder;
                if !this.open.as_ref().is_some_and(is_here) {
                    return;
                }
                let all = match all {
                    Ok(all) => all,
                    Err(error) => {
                        let text = format!("The copies can't be read. {}", sentence(&error));
                        window.push_notification(Notification::error(text), cx);
                        return;
                    }
                };
                let copies = cx.new(|_| ModelCopies::new(all, is_kept));
                let chosen = |this: &mut MainWindow,
                              _: &Entity<ModelCopies>,
                              PutBack(backup, files): &PutBack,
                              window: &mut Window,
                              cx: &mut Context<Self>| {
                    window.close_dialog(cx);
                    this.put_back_models(backup.clone(), files.clone(), window, cx);
                };
                this.model_form = Some(cx.subscribe_in(&copies, window, chosen));
                window.open_dialog(cx, move |dialog, _, _| {
                    dialog
                        .title("Put back copies of models")
                        .w(px(640.))
                        .on_ok(stay_open)
                        .child(copies.clone())
                });
            })
        })
        .detach_and_log_err(cx);
    }

    fn put_back_models(
        &mut self,
        backup: ModelBackup,
        files: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open_file = self.open.as_ref().and_then(|open| open.file(cx));
        let replaces_open = open_file.is_some_and(|file| files.contains(&file));
        let change = CardChange::PutBack(backup, files);
        if !replaces_open || self.may_leave(Next::Change(change.clone()), window, cx) {
            self.change_card(change, window, cx);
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

    /// Opens a card's folder or an `.etx` file.
    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match etx::is_etx(&path) {
            true => self.open_file(path, window, cx),
            false => self.open_card(path, window, cx),
        }
    }

    pub fn open_card(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_for(folder, None, None, window, cx);
    }

    pub fn open_card_of(
        &mut self,
        transmitter: Transmitter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !transmitter.has_folder() {
            // Its page says how to get a card.
            edit_transmitter(transmitter, cx);
            return;
        }
        let folder = transmitter.folder.clone();
        self.leave_for(folder, None, Some(transmitter), window, cx);
    }

    /// Opens another model of the same card. This doesn't change which one is
    /// selected on the radio.
    fn open_model(&mut self, file: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        if open.file(cx).as_ref() != Some(&file) {
            let folder = open.card.folder().to_owned();
            self.leave_for(folder, Some(file), None, window, cx);
        }
    }

    fn leave_for(
        &mut self,
        folder: PathBuf,
        model: Option<String>,
        transmitter: Option<Transmitter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = Next::Open {
            folder,
            model,
            transmitter,
        };
        if self.may_leave(next.clone(), window, cx) {
            self.go(next, window, cx);
        }
    }

    fn load(
        &mut self,
        folder: PathBuf,
        model: Option<String>,
        transmitter: Option<Transmitter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loading = true;
        self.changes += 1;
        self.error = None;
        self.without_settings = None;
        cx.notify();
        let started = self.changes;
        let at = folder.clone();
        let next = Next::Open {
            folder: folder.clone(),
            model: model.clone(),
            transmitter: transmitter.clone(),
        };
        let before = self.edited(cx);
        let is_etx = self.is_etx(&folder);
        let read = cx.background_spawn(async move { Contents::open(folder, model, is_etx) });
        cx.spawn_in(window, async move |this, cx| {
            let contents = read.await;
            this.update_in(cx, |this, window, cx| {
                if this.changes != started {
                    return;
                }
                this.loading = false;
                match contents {
                    Ok(contents) => {
                        // Someone may have typed while it was loading.
                        if this.edited(cx) != before && !this.may_leave(next, window, cx) {
                            return;
                        }
                        let folder = contents.card.folder().to_owned();
                        let board = transmitters::board(&contents.settings);
                        this.warn_about_other_radio(transmitter, board.clone(), window, cx);
                        if !this.is_etx(&folder) {
                            let on_card = NewCard::on_card(&contents.settings);
                            this.show(contents, window, cx);
                            this.note_opened(folder, board, on_card, window, cx);
                        } else {
                            this.show(contents, window, cx);
                        }
                    }
                    Err(error) => {
                        this.error = Some(sentence(&error));
                        this.without_settings = Some(at).filter(|folder| {
                            let backups = CardBackups::of_card(folder, cx).radio;
                            matches!(error, Error::NotACard(_) | Error::StillChanging(_))
                                && folder.join("RADIO").is_dir()
                                && backups.all().is_ok_and(|all| !all.is_empty())
                        });
                        this.look_for_transmitters(cx);
                    }
                }
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    /// Card readers show every card in the same place, so the one that is there
    /// may be from another radio than the person chose.
    fn warn_about_other_radio(
        &self,
        chosen: Option<Transmitter>,
        board: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chosen) = chosen else { return };
        if let (Some(known), Some(there)) = (&chosen.board, &board)
            && known != there
        {
            let text = format!(
                "This isn't the card of {}. It is from a {}, so it has its own place in the list \
                 of transmitters.",
                chosen.label(),
                transmitters::radio_name(there)
            );
            window.push_notification(Notification::warning(text).autohide(false), cx);
        }
    }

    fn show(&mut self, contents: Contents, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let was_there = |open: &Open| open.card.folder() == contents.card.folder();
        if !self.open.as_ref().is_some_and(was_there) {
            self.ticked_labels.clear();
        }
        let compared = self.open.as_ref().filter(|open| was_there(open));
        let compared = compared.map(|open| open.compare.read(cx).chosen());
        // Changes to the radio's settings stay with another model of the card.
        let new_file = contents.file.map(OpenFile::new);
        let (radio, packs_page, themes_page, saving, file, to_card) = match self.open.take() {
            Some(open) if was_there(&open) => {
                (open.radio).update(cx, |radio, _| radio.take_from_disk(contents.radio));
                // It may be busy with the card.
                (
                    open.radio,
                    open.packs_page,
                    open.themes_page,
                    open.saving,
                    open.file,
                    open.to_card,
                )
            }
            _ => {
                let radio = cx.new(|_| RadioDocument::new(contents.radio));
                let folder = contents.card.folder();
                let simulators = self.simulators.clone();
                let is_etx = new_file.is_some();
                let saving =
                    cx.new(|cx| RadioSaving::new(folder, is_etx, radio.clone(), simulators, cx));
                let (packs, document) = (self.packs.clone(), radio.clone());
                let folder = contents.card.folder().to_owned();
                let page = cx.new(|cx| PacksView::of_card(packs, folder, document, window, cx));
                if page.read(cx).is_interrupted() {
                    self.screen = Screen::Card;
                }
                let to_card = (new_file.is_some())
                    .then(|| cx.new(|cx| ToCard::new(self.simulators.clone(), cx)));
                (radio, page, None, saving, new_file, to_card)
            }
        };
        let is_etx = file.is_some();
        if (is_etx && self.screen == Screen::Card) || (!is_etx && self.screen == Screen::ToCard) {
            self.screen = Screen::Setup;
        }
        if let Some(page) = &to_card {
            let cards = self.transmitters.clone();
            page.update(cx, |page, cx| page.set_cards(cards, cx));
        }
        labels::still_there(&mut self.ticked_labels, &contents.models);
        let card_labels = contents.models.list.labels.clone();
        let files = contents.files;
        let radio_type = contents.settings.hardware().radio;
        if !has_screen(radio_type, self.screen) {
            self.screen = Screen::Setup;
        }
        if (is_etx && self.before_tool == Screen::Card) || !has_screen(radio_type, self.before_tool)
        {
            self.before_tool = Screen::Setup;
        }
        radio.update(cx, |radio, cx| {
            radio.set_files(files.clone());
            cx.notify();
        });
        let settings = radio.read(cx).settings().clone();
        // The card in the same place can be another radio's now.
        let themes_page = themes_page.filter(|page| page.read(cx).is_for(radio_type));
        let themes_page = match themes_page {
            Some(page) => {
                page.update(cx, |page, cx| page.read_card(cx));
                Some(page)
            }
            None => (!is_etx && radio_type.has_colour_screen).then(|| {
                let (themes, card) = (self.themes.clone(), contents.card.clone());
                let (radio, packs) = (radio.clone(), packs_page.clone());
                cx.new(|cx| ThemesView::of_card(themes, card, radio, packs, cx))
            }),
        };
        let model = contents.model.map_err(|error| sentence(&error));
        let model = model.map(|model| {
            let document = cx.new(|_| {
                let mut document = Document::new(model, &settings);
                document.set_card_labels(card_labels);
                document.set_files(files);
                document
            });
            let setup = setup_page(&document, window, cx);
            OpenModel {
                screens: screens(&document, &setup, window, cx),
                setup,
                _observer: cx.observe_in(&document, window, |this, _, window, cx| {
                    window.set_window_edited(this.has_unsaved(cx));
                    cx.notify();
                }),
                document,
            }
        });
        let compare = {
            let document = model.as_ref().ok().map(|open| open.document.clone());
            let (card, models) = (contents.card.clone(), contents.models.list.models.clone());
            let radio = radio.clone();
            cx.new(|cx| CompareView::new(card, radio, document, models, compared, window, cx))
        };
        self.open = Some(Open {
            _packs_observer: cx.subscribe_in(
                &packs_page,
                window,
                |this, _, _: &CardChanged, window, cx| this.look_for_changes(window, cx),
            ),
            packs_page,
            _themes_observer: themes_page.as_ref().map(|page| {
                cx.subscribe_in(page, window, |this, _, _: &CardChanged, window, cx| {
                    this.look_for_changes(window, cx);
                })
            }),
            _to_card_observer: to_card.as_ref().map(|page| {
                cx.subscribe_in(page, window, |this, _, event, window, cx| {
                    this.follow_to_card(event, window, cx);
                })
            }),
            to_card,
            card: contents.card,
            file,
            board: contents.settings.board().map(str::to_owned),
            models: contents.models,
            selected: contents.settings.selected_model().map(str::to_owned),
            lacks_selected: contents.lacks_selected,
            chosen: contents.chosen,
            settings_page: cx.new(|cx| {
                let themes = themes_page.clone();
                SectionPage::of_radio(&radio, saving.clone(), themes, window, cx)
            }),
            themes_page,
            list_settings: cx
                .new(|cx| RadioGroup::new(radio.clone(), "Manage models", cx).only_editable()),
            _radio_observer: cx.observe_in(&radio, window, |this, _, window, cx| {
                window.set_window_edited(this.has_unsaved(cx));
                this.follow_radio(cx);
            }),
            _saving_observer: cx.subscribe_in(&saving, window, |this, _, event, window, cx| {
                let SavingEvent::Written { leaving } = event;
                this.settings_written(*leaving, window, cx);
            }),
            saving,
            radio: radio.clone(),
            model,
            compare,
        });
        let opened = self.open.as_ref().and_then(|open| {
            let model = open.model.as_ref().ok()?;
            Some((open.card.folder().to_owned(), model.document.clone()))
        });
        let file = self.etx().map(|open| open.file.clone());
        self.simulator.update(cx, |simulator, cx| {
            simulator.show_model(opened, file, &radio, cx);
        });
        window.set_window_edited(self.has_unsaved(cx));
    }

    /// Reads the card again. Shows what changed if that loses nothing, and says
    /// so otherwise.
    fn look_for_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.is_saving(cx) {
            return;
        }
        let Some(open) = &self.open else { return };
        let folder = open.card.folder().to_owned();
        let chosen = open.chosen.clone();
        let model = self.model().map(|m| m.document.read(cx).model().clone());
        let started = self.changes;
        let is_etx = open.file.is_some();
        let read = cx.background_spawn(async move {
            let on_disk = model.map(|model| model.check_disk());
            (Contents::read(folder, chosen, is_etx), on_disk)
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
        let Some(open) = &mut self.open else { return };
        open.models = contents.models.clone();
        open.selected = contents.settings.selected_model().map(str::to_owned);
        open.lacks_selected = contents.lacks_selected;
        labels::still_there(&mut self.ticked_labels, &open.models);
        let models = open.models.list.models.clone();
        (open.compare).update(cx, |compare, cx| compare.set_models(models, window, cx));
        open.radio.update(cx, |radio, cx| {
            radio.set_files(contents.files.clone());
            cx.notify();
        });
        if let Some(themes) = &open.themes_page {
            themes.update(cx, |themes, cx| themes.read_card(cx));
        }
        if let Ok(model) = &open.model {
            // The form shows them the next time it opens.
            let labels = open.models.list.labels.clone();
            let files = contents.files.clone();
            (model.document).update(cx, |document, _| {
                document.set_card_labels(labels);
                document.set_files(files);
            });
        }
        let same_model = match (&open.model, &contents.model) {
            (Ok(open), Ok(new)) => open.document.read(cx).model().path() == new.path(),
            _ => false,
        };
        if has_changes {
            self.notice = if let Err(error) = &contents.model {
                Some(
                    format!(
                        "This model can't be read from the card right now. Your changes are \
                         still here. {}",
                        sentence(error)
                    )
                    .into(),
                )
            } else if !same_model {
                Some(
                    "The card now has another model selected. Save or undo your changes to \
                     switch to it."
                        .into(),
                )
            } else if let Some(Ok(DiskState::Conflict(parts))) = &on_disk {
                Some(
                    format!(
                        "The {} on the card changed too. When you save, you can choose which \
                         to keep.",
                        parts::names(parts)
                    )
                    .into(),
                )
            } else {
                None
            };
            self.take_radio(contents.radio, cx);
        } else if same_model && matches!(on_disk, Some(Ok(DiskState::Same))) {
            self.take_radio(contents.radio, cx);
        } else {
            self.show(contents, window, cx);
        }
    }

    /// Goes on with the radio's settings that are on the card now.
    fn take_radio(&mut self, radio: RadioFile, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        open.radio.update(cx, |open, cx| {
            if open.take_from_disk(radio) {
                cx.notify();
            }
        });
    }

    /// Shows the model with the radio's settings after those changed.
    fn follow_radio(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        if let Ok(model) = &open.model {
            let settings = open.radio.read(cx).settings().clone();
            model.document.update(cx, |document, cx| {
                document.set_radio(&settings);
                cx.notify();
            });
        }
        self.follow_voice(cx);
        cx.notify();
    }

    /// Reads the list of tracks again if the radio's voice is another one now.
    fn follow_voice(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let radio = open.radio.read(cx);
        if !radio.files().is_for_another_voice(radio.settings()) {
            self.voice_files = None;
            return;
        }
        let (card, settings) = (open.card.clone(), radio.settings().clone());
        let is_etx = open.file.is_some();
        let read = cx.background_spawn(async move {
            match is_etx {
                true => CardFiles::read_etx(&card, &settings),
                false => CardFiles::read(&card, &settings),
            }
        });
        // A newer change replaces this task.
        self.voice_files = Some(cx.spawn(async move |this, cx| {
            let files = read.await;
            let _ = this.update(cx, |this, cx| {
                let Some(open) = &this.open else { return };
                if let Ok(model) = &open.model {
                    let files = files.clone();
                    (model.document).update(cx, |document, cx| {
                        document.set_files(files);
                        cx.notify();
                    });
                }
                open.radio.update(cx, |radio, cx| {
                    radio.set_files(files);
                    cx.notify();
                });
            });
        }));
    }

    /// Whether a form holds something that isn't valid. If so, shows it and says
    /// what hasn't happened because of it.
    fn show_errors(&mut self, result: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(screen) = (self.model()).and_then(|open| open.screen_with_errors(cx)) else {
            return false;
        };
        self.screen = screen;
        let screens = self.model().map(|open| open.screens.clone());
        for (_, table) in screens.iter().flat_map(|screens| screens.iter()) {
            table.show_errors(window, cx);
        }
        window.activate_window();
        let text = format!("Correct the value marked in red first. {result}");
        window.push_notification(Notification::error(text), cx);
        cx.notify();
        true
    }

    fn save(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        if self.etx().is_some() {
            return self.save_to(None, next, window, cx);
        }
        self.write_open_model(next, window, cx);
    }

    fn write_open_model(&mut self, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.loading || self.show_errors("Nothing was saved.", window, cx) {
            return;
        }
        let Some(open) = self.model() else { return };
        let model = open.document.read(cx).model().clone();
        self.write(model.clone(), model, next, window, cx);
    }

    /// Saves `model`. `sent` is what the document held when this started, which
    /// is not the same as `model` when the person chose to replace what
    /// is on the card.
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
                        this.working_folder_changed(window, cx);
                        // Edits made during the save would still be lost.
                        if next != Next::Stay && this.may_leave(next.clone(), window, cx) {
                            this.go(next, window, cx);
                        }
                    }
                    Ok(SaveOutcome::ChangedOnDisk { on_disk, parts }) => {
                        this.ask_which_to_keep(*on_disk, parts, next, window, cx);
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

    /// Asks about parts that differ between the table and the card.
    fn ask_which_to_keep(
        &mut self,
        on_disk: Model,
        parts: Vec<Part>,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (their_disk, their_next) = (on_disk.clone(), next.clone());
        let names = parts::names(&parts);
        let question = Question {
            title: format!("The {names} on the card changed too").into(),
            text: "Something else, probably the radio, changed this model after you opened it. \
                   Nothing has been saved yet. Which version do you want to keep?",
            theirs: "On the card",
            keep_theirs: format!("Use the card's {names}").into(),
            keep_mine: format!("Save my {names}").into(),
        };
        self.compare_parts(
            question,
            &on_disk.clone(),
            &parts.clone(),
            move |this, window, cx| {
                this.keep_theirs(&their_disk, &parts, their_next.clone(), window, cx);
            },
            move |this, window, cx| this.keep_mine(on_disk.clone(), next.clone(), window, cx),
            window,
            cx,
        );
    }

    /// Asks about parts that differ between the table and the simulated radio.
    fn ask_about_radio(
        &mut self,
        changes: RadioChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.model() else { return };
        // The question can come from the simulator's own window.
        window.activate_window();
        let table = open.document.read(cx).model();
        let mut parts = changes.parts.clone();
        parts.retain(|part| !table.has_same_part(*part, &changes.model));
        let names = parts::names(&parts);
        let question = Question {
            title: format!("The radio has other {names} than the table").into(),
            text: "They were changed on the simulated radio, and sending the table's version \
                   would replace them. Which version do you want to keep? Undo brings back what \
                   the table had.",
            theirs: "On the radio",
            keep_theirs: format!("Use the radio's {names}").into(),
            keep_mine: format!("Send my {names}").into(),
        };
        let theirs = changes.clone();
        self.compare_parts(
            question,
            &changes.model.clone(),
            &parts,
            move |this, window, cx| this.use_radio_changes(theirs.clone(), window, cx),
            move |this, window, cx| this.send_to_radio(Some(changes.model.clone()), window, cx),
            window,
            cx,
        );
    }

    /// Shows what differs in both versions, and does what the person chooses.
    #[allow(clippy::too_many_arguments)]
    fn compare_parts(
        &mut self,
        question: Question,
        other: &Model,
        parts: &[Part],
        keep_theirs: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
        keep_mine: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.model() else { return };
        let document = open.document.read(cx);
        let differences =
            describe::differences(document.described(), &document.describe(other), parts);
        // Channels are in more than one part.
        let name_parts = parts.len() > 1;
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let muted = cx.theme().muted_foreground;
            let column = |title: &'static str, part: Part, lines: &[String]| {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().text_xs().text_color(muted).child(title))
                    .children(lines.iter().cloned())
                    .when(lines.is_empty(), |column| {
                        column.child(div().text_color(muted).child(match part {
                            Part::Mixes => "No mixes",
                            _ => "Nothing",
                        }))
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
                            .w(px(64.))
                            .flex_none()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(difference.label.clone())
                            .when(name_parts, |label| {
                                let part = difference.part.to_string();
                                label.child(div().text_xs().text_color(muted).child(part))
                            }),
                    )
                    .child(column("Yours", difference.part, &difference.mine))
                    .child(column(question.theirs, difference.part, &difference.theirs))
            });
            let rows: Vec<_> = rows.collect();
            let hidden = rows.is_empty();
            let (mine, theirs) = (this.clone(), this.clone());
            let (keep_mine, keep_theirs) = (keep_mine.clone(), keep_theirs.clone());
            dialog
                .title(question.title.clone())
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
                                .label(question.keep_theirs.clone())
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
                                .label(question.keep_mine.clone())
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

    /// Shows the logs of the open card, if there is one.
    fn show_logs(&mut self, cx: &mut Context<Self>) {
        let open = self.open.as_ref().filter(|open| open.file.is_none());
        let card = open.map(|open| open.card.folder().to_owned());
        cx.defer(move |cx| log_window::open(card, cx));
    }

    /// Shows the window for a connected radio's firmware.
    fn show_firmware(&mut self, cx: &mut Context<Self>) {
        let open = self.open.as_ref();
        let board = open.and_then(|open| open.radio.read(cx).settings().board());
        let radio = board.and_then(RadioType::for_board);
        cx.defer(move |cx| firmware_window::open(radio, cx));
    }

    /// Shows everything that the app downloads.
    fn show_downloads(&mut self, part: downloads::Part, cx: &mut Context<Self>) {
        let (simulators, packs) = (self.simulators.clone(), self.packs.clone());
        let themes = self.themes.clone();
        // The open card's, or one that the person has a simulator for.
        let open = self.open.as_ref();
        let board = open.and_then(|open| open.radio.read(cx).settings().board());
        let radio = board.and_then(RadioType::for_board);
        let mut radios = RadioType::ALL.iter().copied();
        let radio = radio.or_else(|| radios.find(|radio| simulators.read(cx).has(radio)));
        let radio = radio.unwrap_or(&T15);
        cx.defer(move |cx| {
            if let Some(window) = window_with::<DownloadsWindow>(cx) {
                // This only fails if the window has just closed.
                let _ = window.update(cx, |root, window, cx| {
                    if let Ok(view) = root.view().clone().downcast::<DownloadsWindow>() {
                        view.update(cx, |view, cx| view.show(part, cx));
                    }
                    window.activate_window();
                });
                return;
            }
            let title = format!("{APP_NAME} Downloads");
            let opening = open_window(Which::Downloads, &title, cx, move |window, cx| {
                DownloadsWindow::new(part, simulators, packs, themes, radio, window, cx)
            });
            cx.spawn(async move |_| {
                if let Err(error) = opening.await {
                    eprintln!("The window with the downloads couldn't be opened: {error:#}");
                }
            })
            .detach();
        });
    }

    fn simulator_event(&mut self, event: PanelEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PanelEvent::Send => self.send_to_radio(None, window, cx),
            PanelEvent::Use(changes) => self.use_radio_changes(changes, window, cx),
            PanelEvent::UseTrims(changes, moved) => {
                self.use_moved_trims(changes, &moved, window, cx);
            }
            PanelEvent::Compare(changes) => self.ask_about_radio(changes, window, cx),
            PanelEvent::ShowSimulators => {
                self.show_downloads(downloads::Part::Simulators, cx);
            }
            PanelEvent::ShowPacks => {
                window.activate_window();
                self.show_screen(Screen::Card, window, cx);
            }
            PanelEvent::PopOut => self.pop_out_simulator(window, cx),
            PanelEvent::PutBack => {
                let own_window = self.simulator_window;
                self.put_simulator_back(window, cx);
                if let Some(own_window) = own_window {
                    let _ = own_window.update(cx, |_, window, _| window.remove_window());
                }
            }
        }
    }

    /// Moves the simulated radio to a window of its own.
    fn pop_out_simulator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.simulator.clone();
        if panel.read(cx).has_own_window {
            return;
        }
        // From here on, the main window doesn't show it any more.
        panel.update(cx, |panel, cx| panel.move_to(true, window, cx));
        cx.notify();
        let (main, main_window) = (cx.weak_entity(), window.window_handle());
        let shown = panel.clone();
        let opening = open_window(
            Which::Simulator,
            "Simulated radio",
            cx,
            move |window, cx| {
                shown.update(cx, |panel, cx| panel.move_to(true, window, cx));
                // Closing the window puts the radio back, and doesn't switch it off.
                window.on_window_should_close(cx, move |_, cx| {
                    let _ = main_window.update(cx, |_, window, cx| {
                        let _ = main.update(cx, |main, cx| main.put_simulator_back(window, cx));
                    });
                    true
                });
                SimulatorWindow::new(shown, window, cx)
            },
        );
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok(own_window) => this.simulator_window = Some(own_window),
                Err(error) => {
                    this.put_simulator_back(window, cx);
                    let text = format!("The window couldn't be opened: {error:#}");
                    window.push_notification(Notification::error(text), cx);
                }
            });
        })
        .detach();
    }

    fn put_simulator_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.simulator_window = None;
        self.simulator_shown = true;
        self.simulator
            .update(cx, |panel, cx| panel.move_to(false, window, cx));
        cx.notify();
    }

    fn send_to_radio(
        &mut self,
        approved: Option<Box<Model>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.show_errors("Nothing was sent.", window, cx) {
            return;
        }
        self.simulator
            .update(cx, |simulator, cx| simulator.send(approved, false, cx));
    }

    /// Puts the radio's changes in the table. They aren't saved to the card yet,
    /// and undo takes them out again.
    fn use_radio_changes(
        &mut self,
        changes: RadioChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The radio still has the labels from when it started. If they weren't
        // changed there, the ones on the card now are the right ones.
        let radio_labels = changes.model.labels();
        let has_old_labels = self.simulator.read(cx).sent_labels() == Some(radio_labels);
        let mut result = Ok(());
        self.change_document(window, cx, |document| {
            let labels = document.model().labels();
            let radio = document.hardware().radio;
            result = document.edit(|model| {
                parts::take(model, &changes.parts, &changes.model)?;
                match has_old_labels {
                    true => model.edit_setup(SetupEdit::Labels(labels), radio),
                    false => Ok(()),
                }
            });
        });
        match result {
            Ok(()) => (self.simulator).update(cx, |simulator, cx| {
                simulator.changes_used(*changes.model, cx);
            }),
            Err(error) => {
                window.push_notification(Notification::error(sentence(&error)), cx);
            }
        }
    }

    /// Moves the trims in the table as they were moved on the radio. It keeps
    /// everything else, and undo moves them back.
    fn use_moved_trims(
        &mut self,
        changes: RadioChanges,
        moved: &[MovedTrim],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut result = Ok(());
        self.change_document(window, cx, |document| {
            let radio = document.hardware().radio;
            result = document.edit(|model| moved_trims::put_in(model, moved, radio));
        });
        match result {
            Ok(()) => (self.simulator).update(cx, |simulator, cx| {
                simulator.changes_used(*changes.model, cx);
            }),
            Err(error) => {
                window.push_notification(Notification::error(sentence(&error)), cx);
            }
        }
    }

    /// Takes these parts from the card, and saves the other edits.
    fn keep_theirs(
        &mut self,
        on_disk: &Model,
        parts: &[Part],
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.changes += 1;
        self.change_document(window, cx, |document| {
            document.take_from_disk(on_disk, parts)
        });
        if self.has_changes(cx) {
            self.save(next, window, cx);
        } else {
            self.go(next, window, cx);
        }
    }

    /// Replaces only what the person was shown. If the file changes once more before it is written, this asks again.
    fn keep_mine(
        &mut self,
        mut on_disk: Model,
        next: Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.model() else { return };
        let mine = open.document.read(cx).model().clone();
        match parts::take(&mut on_disk, &mine.changed_parts(), &mine) {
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
        let screens = open.screens.clone();
        open.document.update(cx, |document, cx| {
            change(document);
            cx.notify();
        });
        for (_, table) in screens.iter() {
            table.refresh(window, cx);
        }
    }

    fn show_screen(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        if screen != self.screen {
            Previews::stop_all(cx);
        }
        if tool(screen).is_some() && tool(self.screen).is_none() {
            self.before_tool = self.screen;
        }
        self.screen = screen;
        if screen == Screen::ToCard {
            self.look_for_transmitters(cx);
        }
        // A long page adds its sections to the list, which can put them out of
        // view.
        let group = SCREENS
            .iter()
            .position(|(_, screens)| screens.iter().any(|(_, other)| *other == screen));
        if let Some(group) = group {
            self.side_scroll.scroll_to_item(group);
        }
        // Its form can show names and limits that were changed on another
        // screen. A field with an error keeps what was typed.
        let screens = self.model().map(|open| open.screens.clone());
        for (other, table) in screens.iter().flat_map(|screens| screens.iter()) {
            if *other == screen && !table.has_errors(cx) {
                table.show(window, cx);
            }
        }
        cx.notify();
    }

    /// Says so if the radio hides its page for scripts, with a way to change that.
    fn hidden_scripts(
        &self,
        model: &OpenModel,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let hidden = model.document.read(cx).is_hidden(Page::Scripts);
        hidden.then(|| {
            h_flex()
                .px_3()
                .py_2()
                .gap_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .text_sm()
                .child(
                    "The radio hides its page for these scripts with this model. They still run.",
                )
                .child(
                    Button::new("enabled-features")
                        .small()
                        .outline()
                        .label("Enabled features")
                        .debug_selector(|| "enabled-features".into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_setup("Enabled features", window, cx);
                        })),
                )
        })
    }

    /// Goes to a section of Model setup.
    fn show_setup(&mut self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_screen(Screen::Setup, window, cx);
        let Some(page) = self.model().map(|open| open.setup.clone()) else {
            return;
        };
        page.update(cx, |page, cx| {
            let titles = page.titles();
            if let Some(index) = titles.iter().position(|(_, other)| *other == title) {
                page.jump(index, window, cx);
            }
        });
    }

    /// Adds what is on a long page to the list at the side, to jump to.
    fn add_sections(&self, screen: Screen, items: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let page = match screen {
            Screen::Setup => self.model().map(|open| &open.setup),
            Screen::Settings => self.open.as_ref().map(|open| &open.settings_page),
            _ => None,
        };
        let Some(page) = page.cloned() else { return };
        let muted = cx.theme().muted_foreground;
        let mut folded = false;
        for (index, (heading, title)) in page.read(cx).titles().into_iter().enumerate() {
            let is_whole_page = heading == Some(title);
            if let Some(heading) = heading {
                folded = !is_whole_page && page.read(cx).is_folded(heading, cx);
                if !is_whole_page {
                    items.push(side_heading(&page, heading, folded, cx).into_any_element());
                }
            }
            if folded {
                continue;
            }
            let page = page.clone();
            let item = h_flex()
                .id(("jump", index))
                .debug_selector(move || format!("jump-{title}"))
                .h_5()
                .pl_4()
                .pr_2()
                .rounded(cx.theme().radius)
                .cursor_pointer()
                .tab_index(0)
                .aria_label(title)
                .text_color(muted)
                // Not one of those under the heading before it.
                .when(is_whole_page, |item| {
                    item.mt_1p5().text_color(cx.theme().foreground)
                })
                .hover(|item| item.bg(cx.theme().accent.opacity(0.6)))
                .focus_visible(|item| item.bg(cx.theme().accent))
                .on_click(cx.listener(move |_, _, window, cx| {
                    page.update(cx, |page, cx| page.jump(index, window, cx));
                }))
                .child(title);
            items.push(item.into_any_element());
        }
    }

    /// The list of screens at the side.
    fn side_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let mut groups = Vec::new();
        for (title, screens) in SCREENS {
            let mut items = Vec::new();
            let radio = self
                .open
                .as_ref()
                .map(|open| open.radio.read(cx).settings().hardware().radio);
            for (label, screen) in screens {
                if radio.is_some_and(|radio| !has_screen(radio, *screen)) {
                    continue;
                }
                // The packs are for a real card.
                if *screen == Screen::Card && self.etx().is_some() {
                    continue;
                }
                let (label, screen) = (*label, *screen);
                let selected = self.screen == screen;
                let item = h_flex()
                    .id(label)
                    .debug_selector(move || format!("screen-{label}"))
                    .h_7()
                    .px_2()
                    .rounded(cx.theme().radius)
                    .cursor_pointer()
                    .tab_index(0)
                    .aria_label(label)
                    .aria_selected(selected)
                    .hover(|item| item.bg(cx.theme().accent.opacity(0.6)))
                    .focus_visible(|item| item.bg(cx.theme().accent))
                    .when(selected, |item| {
                        item.bg(cx.theme().accent)
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_screen(screen, window, cx);
                    }))
                    .child(label);
                items.push(item.into_any_element());
                if selected {
                    self.add_sections(screen, &mut items, cx);
                }
            }
            groups.push(
                v_flex()
                    .gap_0p5()
                    .child(div().px_2().text_xs().text_color(muted).child(title))
                    .children(items),
            );
        }
        v_flex()
            .id("screens")
            .w(SIDE_LIST_WIDTH)
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.side_scroll)
            .gap_4()
            .p_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .children(groups)
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_changes = match self.etx() {
            Some(_) => self.has_unsaved(cx),
            None => self.has_changes(cx),
        };
        let has_own_window = self.simulator.read(cx).has_own_window;
        let (can_undo, can_redo) = self.model().map_or((false, false), |model| {
            let document = model.document.read(cx);
            (document.can_undo(), document.can_redo())
        });
        let folder = self.open.as_ref().map(|open| {
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(match &open.file {
                    Some(open) => etx::place(&open.file),
                    None => open.card.folder().display().to_string(),
                })
        });
        h_flex()
            .flex_none()
            .gap_3()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(self.card_menu(cx))
            .children(self.model_menu(cx))
            .children(folder)
            .child(div().flex_1())
            .children(self.report_menu(cx))
            .children(self.tools_menu(cx))
            .child(
                Button::new("simulator")
                    .debug_selector(|| "simulator".into())
                    .small()
                    .outline()
                    .label("Simulator")
                    .selected(self.simulator_shown || has_own_window)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(own_window) = this.simulator_window {
                            let _ = own_window.update(cx, |_, window, _| window.activate_window());
                        } else {
                            this.simulator_shown = !this.simulator_shown;
                        }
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

    /// The jobs that aren't about one part of the model. Those that can't be done
    /// now are there too, and say what they need.
    fn tools_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let open = self.open.as_ref()?;
        let is_etx = open.file.is_some();
        let has_copies = open.saving.read(cx).has_model_copies();
        let board = transmitters::board(open.radio.read(cx).settings());
        let has_splash = board.is_some_and(|board| has_splash(&board));
        let this = cx.entity().downgrade();
        let button = Button::new("tools")
            .small()
            .outline()
            .debug_selector(|| "tools".into())
            .label("Tools")
            .dropdown_caret(true)
            .selected(tool(self.screen).is_some())
            // Without this, a screen reader can't press the button.
            .on_click(|_, _, _| {});
        let menu = button.dropdown_menu(move |menu, _, _| {
            type Job = fn(&mut MainWindow, &mut Window, &mut Context<MainWindow>);
            let item = |label: &'static str, can: bool, job: Job| {
                let this = this.clone();
                let item = PopupMenuItem::new(label).disabled(!can);
                item.on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| job(this, window, cx));
                })
            };
            let write = match is_etx {
                true => "Write this file to a card…",
                false => "Write an .etx file to a card (open the file first)",
            };
            let export = match is_etx {
                true => "Copy a card to an .etx file (open the card first)",
                false => "Copy this card to a new .etx file…",
            };
            let put_back = match (is_etx, has_copies) {
                (true, _) => "Put back copies of models (open a card first)",
                (_, false) => "Put back copies of models (there are none yet)",
                _ => "Put back copies of models…",
            };
            menu.max_w(px(420.))
                .item(item("Compare models", true, |this, window, cx| {
                    this.show_screen(Screen::Compare, window, cx);
                }))
                .item(item(put_back, has_copies, |this, window, cx| {
                    this.show_model_copies(window, cx);
                }))
                .separator()
                .item(item(write, is_etx, |this, window, cx| {
                    this.show_screen(Screen::ToCard, window, cx);
                }))
                .item(item(export, !is_etx, |this, window, cx| {
                    this.ask_for_place(window, cx, |this, path, window, cx| {
                        this.export_card(path, window, cx);
                    });
                }))
                .separator()
                .item(item("Log files…", true, |this, _, cx| this.show_logs(cx)))
                .item(item("Firmware…", true, |this, _, cx| {
                    this.show_firmware(cx)
                }))
                .when(has_splash, |menu| {
                    menu.item(item("Splash screen…", true, |_, _, cx| {
                        cx.defer(splash_window::open);
                    }))
                })
                .item(item("Downloads…", true, |this, _, cx| {
                    this.show_downloads(downloads::Part::Simulators, cx);
                }))
        });
        Some(menu)
    }

    /// Above a tool, as it isn't in the list of screens.
    fn tool_title(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.open.as_ref()?;
        let title = tool(self.screen)?;
        let line = h_flex()
            .flex_none()
            .justify_between()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
            .child(
                Button::new("close-tool")
                    .small()
                    .ghost()
                    .icon(IconName::Close)
                    .debug_selector(|| "close-tool".into())
                    .accessibility_label("Close")
                    .tooltip("Close")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_screen(this.before_tool, window, cx);
                    })),
            );
        Some(line)
    }

    fn card_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entries = self.transmitters.clone();
        let current = self.open_transmitter(cx).cloned();
        let label = match self.etx() {
            Some(open) => open.name().to_string(),
            None => (current.as_ref()).map_or_else(|| "Open card".to_owned(), Transmitter::label),
        };
        let is_open = self.open.is_some();
        let is_etx = self.etx().is_some();
        let this = cx.entity().downgrade();
        Button::new("open")
            .small()
            .outline()
            .flex_none()
            .icon(IconName::FolderOpen)
            .label(label)
            .accessibility_label("Transmitter")
            .max_w(px(240.))
            .dropdown_caret(true)
            .loading(self.loading)
            // Without this, a screen reader can't press the button.
            .on_click(|_, _, _| {})
            .dropdown_menu(move |menu, _, _| {
                let (browse, new) = (this.clone(), this.clone());
                let mut menu = menu
                    .max_w(px(520.))
                    .item(
                        PopupMenuItem::new("Choose a folder…").on_click(move |_, window, cx| {
                            let _ = browse.update(cx, |this, cx| this.choose_card(window, cx));
                        }),
                    )
                    .item(
                        PopupMenuItem::new("New transmitter…").on_click(move |_, window, cx| {
                            let _ =
                                new.update(cx, |this, cx| this.make_transmitter(None, window, cx));
                        }),
                    );
                let (browse, save) = (this.clone(), this.clone());
                menu = menu.item(PopupMenuItem::new("Open .etx file…").on_click(
                    move |_, window, cx| {
                        let _ = browse.update(cx, |this, cx| this.choose_file(window, cx));
                    },
                ));
                if is_open {
                    let label = match is_etx {
                        true => "Save under another name…",
                        false => "Copy to a new .etx file…",
                    };
                    if is_etx {
                        let write = this.clone();
                        let item = PopupMenuItem::new("Write it to a radio's card…");
                        menu = menu.item(item.on_click(move |_, window, cx| {
                            let _ = write.update(cx, |this, cx| {
                                this.show_screen(Screen::ToCard, window, cx);
                            });
                        }));
                    }
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = save.update(cx, |this, cx| match is_etx {
                            true => this.save_file_as(Next::Stay, window, cx),
                            false => this.ask_for_place(window, cx, |this, path, window, cx| {
                                this.export_card(path, window, cx);
                            }),
                        });
                    }));
                }
                if let Some(current) = &current {
                    let transmitter = current.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("Edit {}…", current.label()))
                            .on_click(move |_, _, cx| edit_transmitter(transmitter.clone(), cx)),
                    );
                }
                // Not every system has a menu bar.
                menu = menu.item(
                    PopupMenuItem::new(format!("{APP_NAME} settings…"))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Settings), cx)),
                );
                if entries.is_empty() {
                    return menu;
                }
                menu = menu.separator().label("Your transmitters");
                for entry in &entries {
                    let (this, transmitter) = (this.clone(), entry.transmitter.clone());
                    let shown = entry.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            div().w_full().py_1().child(transmitter_line(&shown, cx))
                        })
                        .accessibility_label(transmitter.label())
                        .on_click(move |_, window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.open_card_of(transmitter.clone(), window, cx);
                            });
                        }),
                    );
                }
                menu
            })
    }

    /// Reports to save or print.
    fn report_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.open.as_ref()?;
        let name = self.model().map(|model| {
            let name = model.document.read(cx).model().name();
            if name.is_empty() {
                "This model".to_owned()
            } else {
                name
            }
        });
        let subjects = [
            (name, Subject::Model),
            (Some("Radio settings".to_owned()), Subject::Radio),
        ];
        let this = cx.entity().downgrade();
        let button = Button::new("report")
            .small()
            .outline()
            .debug_selector(|| "report".into())
            .label("Report")
            .dropdown_caret(true)
            // Without this, a screen reader can't press the button.
            .on_click(|_, _, _| {});
        let menu = button.dropdown_menu(move |mut menu, _, _| {
            menu = menu.label("Look at, print or save");
            for (name, subject) in &subjects {
                let (Some(name), subject, this) = (name, *subject, this.clone()) else {
                    continue;
                };
                menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| this.show_report(subject, cx));
                }));
            }
            menu
        });
        Some(menu)
    }

    /// Describes what is open, with the changes that aren't saved.
    fn make_report(&self, subject: Subject, cx: &App) -> Option<Report> {
        let open = self.open.as_ref()?;
        let today = jiff::ZonedDateTime::now().date();
        Some(match subject {
            Subject::Model => {
                let document = self.model()?.document.read(cx);
                let board = open.board.as_deref();
                model_report(document.model(), document.described(), board, today)
            }
            Subject::Radio => radio_report(open.radio.read(cx).file(), today),
        })
    }

    /// The file of the open model's picture.
    fn picture_file(&self, cx: &App) -> Option<PathBuf> {
        let document = self.model()?.document.read(cx);
        document
            .files()
            .picture(&document.described().setup.picture)
    }

    /// What tells two models or cards apart, even if their files have the same
    /// name.
    fn subject_id(&self, subject: Subject) -> Option<gpui::EntityId> {
        Some(match subject {
            Subject::Model => self.model()?.document.entity_id(),
            Subject::Radio => self.open.as_ref()?.radio.entity_id(),
        })
    }

    /// Shows a report in its window, which opens if it isn't there.
    fn show_report(&mut self, subject: Subject, cx: &mut Context<Self>) {
        let id = self.subject_id(subject);
        let this = cx.weak_entity();
        let source = move |cx: &App| {
            let this = this.upgrade()?;
            let this = this.read(cx);
            if this.subject_id(subject) != id {
                return None;
            }
            let picture = match subject {
                Subject::Model => this.picture_file(cx),
                Subject::Radio => None,
            };
            Some((this.make_report(subject, cx)?, picture))
        };
        cx.spawn(async move |this, cx| {
            let opened = cx.update(|cx| report_window::open(source, cx)).await;
            if let Err(error) = opened {
                let _ = this.update(cx, |this, cx| {
                    this.notice = Some(format!("The window couldn't be opened: {error:#}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The open model's name, with the card's other models to choose from.
    fn model_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let open = self.open.as_ref()?;
        let current = open.file(cx);
        let name = (open.model.as_ref()).map_or_else(
            |_| String::new(),
            |model| model.document.read(cx).model().name(),
        );
        let label = match (&current, name.is_empty()) {
            (_, false) => name,
            (Some(file), true) => file.clone(),
            (None, true) if open.models.list.models.is_empty() => "No models".into(),
            (None, true) => "Choose a model".into(),
        };
        let this = cx.entity().downgrade();
        let picker = self.picker.clone();
        Some(
            div().flex_none().debug_selector(|| "models".into()).child(
                Popover::new("models")
                    .p_0()
                    .open(picker.is_some())
                    .on_open_change(move |open, window, cx| {
                        let _ = this.update(cx, |this, cx| this.show_picker(*open, window, cx));
                    })
                    .when_some(picker.as_ref(), |popover, picker| {
                        popover.track_focus(&picker.focus_handle(cx))
                    })
                    .trigger(
                        Button::new("model")
                            .small()
                            .outline()
                            .label(label)
                            .accessibility_label("Choose a model")
                            .dropdown_caret(true)
                            .disabled(open.models.list.models.is_empty())
                            .on_click(|_, _, _| {}),
                    )
                    .content(move |_, _, _| {
                        div().w(px(340.)).children(picker.as_ref().map(|picker| {
                            List::new(picker)
                                .search_placeholder("Search by name")
                                .max_h(px(360.))
                        }))
                    }),
            ),
        )
    }

    fn show_picker(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.picker = (self.open.as_ref()).filter(|_| shown).map(|open| {
            let list = ModelList::new(
                open.models.shown(&[]).into_iter().cloned().collect(),
                open.file(cx),
                open.selected.clone(),
                cx.entity().downgrade(),
            );
            cx.new(|cx| {
                let place = list.place();
                let mut list = ListState::new(list, window, cx).searchable(true);
                list.set_selected_index(place, window, cx);
                list.scroll_to_selected_item(window, cx);
                list
            })
        });
        if let Some(picker) = self.picker.clone() {
            // The popover takes the focus as it opens, so do this after it.
            window.defer(cx, move |window, cx| {
                picker.update(cx, |list, cx| list.focus(window, cx));
            });
        }
        cx.notify();
    }

    /// Closes the list of models and opens the chosen one.
    pub fn model_picked(&mut self, file: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show_picker(false, window, cx);
        self.open_model(file, window, cx);
    }

    /// What is open, in words.
    fn place(open: &Open) -> &'static str {
        match open.file.is_some() {
            true => "this file",
            false => "this card",
        }
    }

    /// Stands in for a screen that needs a model.
    fn without_model(
        &self,
        open: &Open,
        error: &SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let place = Self::place(open);
        let is_empty = open.models.list.models.is_empty();
        let (title, text) = if is_empty {
            (
                format!("There are no models in {place}."),
                "The radio's settings are there. You can make a model, too.".into(),
            )
        } else if open.file(cx).is_none() {
            (
                "This model isn't there any more.".to_owned(),
                format!("There are other models in {place}.").into(),
            )
        } else {
            ("This model can't be shown.".to_owned(), error.clone())
        };
        let button = |id: &'static str, label: &'static str| {
            let button = Button::new(id).small().label(label);
            button.debug_selector(move || id.into())
        };
        v_flex()
            .p_6()
            .gap_3()
            .items_start()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .debug_selector(|| "without-model".into())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_color(cx.theme().muted_foreground).child(text)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .when(is_empty, |line| {
                        line.child(button("make-first-model", "New model…").primary().on_click(
                            cx.listener(|this, _, window, cx| {
                                this.show_screen(Screen::Models, window, cx);
                                this.model_action(Action::New, window, cx);
                            }),
                        ))
                    })
                    .child(
                        button("to-models", "Manage models")
                            .outline()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_screen(Screen::Models, window, cx)
                            })),
                    )
                    .child(button("to-settings", "Radio settings").outline().on_click(
                        cx.listener(|this, _, window, cx| {
                            this.show_screen(Screen::Settings, window, cx);
                        }),
                    )),
            )
    }

    /// Says that the radio's selected model isn't there, and offers to select the
    /// open one.
    fn selected_is_missing(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let open = self.open.as_ref().filter(|open| open.lacks_selected)?;
        let file = open.file(cx)?;
        // Another one may be selected already, but not saved.
        let next = open.radio.read(cx).settings().selected_model();
        if next != open.selected.as_deref() {
            return None;
        }
        let name = open.model.as_ref().ok()?.document.read(cx).model().name();
        let name = if name.is_empty() { file.clone() } else { name };
        let place = Self::place(open);
        let text = match &open.selected {
            Some(selected) => format!(
                "The radio's selected model, {selected}, isn't in {place}. You see {name} instead."
            ),
            None => format!("No model is selected in {place}. You see {name}."),
        };
        let button = Button::new("select-open")
            .small()
            .outline()
            .label(format!("Select {name}"))
            .debug_selector(|| "select-open".into())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.model_action(Action::Select(file.clone()), window, cx);
            }));
        Some(self.banner(text.into(), cx).child(button))
    }

    fn banner(&self, text: SharedString, cx: &App) -> gpui::Div {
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
        let muted = cx.theme().muted_foreground;
        let is_empty = self.transmitters.is_empty();
        let rows = self.transmitters.iter().enumerate().map(|(index, entry)| {
            let (open, edit) = (entry.transmitter.clone(), entry.transmitter.clone());
            let label = entry.transmitter.label();
            h_flex()
                .gap_2()
                .p_1()
                .when(index > 0, |row| {
                    row.border_t_1().border_color(cx.theme().border)
                })
                .child(
                    div().flex_1().min_w_0().child(
                        Button::new(("transmitter", index))
                            .ghost()
                            .w_full()
                            .h_auto()
                            .py_1p5()
                            .justify_start()
                            .debug_selector(move || format!("transmitter-{index}"))
                            .accessibility_label(format!("Open {label}"))
                            .child(transmitter_line(entry, cx))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_card_of(open.clone(), window, cx);
                            })),
                    ),
                )
                .child(
                    Button::new(("edit-transmitter", index))
                        .small()
                        .ghost()
                        .label("Edit")
                        .debug_selector(move || format!("edit-transmitter-{index}"))
                        .accessibility_label(format!("Edit {}", entry.transmitter.label()))
                        .on_click(move |_, _, cx| edit_transmitter(edit.clone(), cx)),
                )
        });
        let rows: Vec<_> = rows.collect();
        let mut boards =
            (self.transmitters.iter()).filter_map(|entry| entry.transmitter.board.as_deref());
        let any_splash = boards.any(has_splash);
        let open = Button::new("open-first")
            .label("Open card")
            .loading(self.loading)
            .on_click(cx.listener(|this, _, window, cx| this.choose_card(window, cx)));
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_4()
            .child(div().flex_none().text_2xl().child(APP_NAME))
            .when(!is_empty, |welcome| {
                welcome.child(
                    v_flex()
                        .w_full()
                        .max_w(px(560.))
                        .min_h_0()
                        .gap_1()
                        .child(div().text_xs().text_color(muted).child("Your transmitters"))
                        .child(
                            v_flex()
                                .id("transmitters")
                                .min_h_0()
                                .overflow_y_scroll()
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded(cx.theme().radius)
                                .children(rows),
                        ),
                )
            })
            .child(
                div()
                    .flex_none()
                    .max_w(px(460.))
                    .text_center()
                    .text_color(muted)
                    .child(if is_empty {
                        "Open the folder of your radio's SD card, or a copy of it. It has \
                         folders named RADIO and MODELS in it. Without a card, make a new \
                         transmitter."
                    } else {
                        "To add a transmitter, open the folder of its SD card, or a copy of it. \
                         Without a card, make a new one."
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(if is_empty {
                        open.primary()
                    } else {
                        open.outline()
                    })
                    .child(
                        Button::new("new-transmitter")
                            .outline()
                            .label("New transmitter")
                            .debug_selector(|| "new-transmitter".into())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.make_transmitter(None, window, cx);
                            })),
                    ),
            )
            .child(
                h_flex()
                    .mt_2()
                    .gap_2()
                    .child(
                        Button::new("open-file")
                            .small()
                            .ghost()
                            .label("Open .etx file")
                            .debug_selector(|| "open-file".into())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_file(window, cx);
                            })),
                    )
                    .child(
                        Button::new("downloads")
                            .small()
                            .ghost()
                            .label("Downloads")
                            .debug_selector(|| "downloads".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_downloads(downloads::Part::Simulators, cx);
                            })),
                    )
                    .child(
                        Button::new("log-files")
                            .small()
                            .ghost()
                            .label("Log files")
                            .debug_selector(|| "log-files".into())
                            .on_click(cx.listener(|this, _, _, cx| this.show_logs(cx))),
                    )
                    .child(
                        Button::new("firmware")
                            .small()
                            .ghost()
                            .label("Firmware")
                            .debug_selector(|| "firmware".into())
                            .on_click(cx.listener(|this, _, _, cx| this.show_firmware(cx))),
                    )
                    .when(any_splash, |tools| {
                        tools.child(
                            Button::new("splash-screen")
                                .small()
                                .ghost()
                                .label("Splash screen")
                                .debug_selector(|| "splash-screen".into())
                                .on_click(|_, _, cx| cx.defer(splash_window::open)),
                        )
                    }),
            )
    }
}

/// Whether TX Workshop can change the splash screen of these radios.
fn has_splash(board: &str) -> bool {
    RadioType::for_board(board).and_then(Format::of).is_some()
}

impl Open {
    /// The card's models, where the open one has its labels as they are here.
    fn models_now(&self, cx: &App) -> CardModels {
        let mut models = self.models.clone();
        models.label_match = self.radio.read(cx).settings().label_match();
        models.has_copies = self.saving.read(cx).has_model_copies();
        if let (Some(file), Ok(open)) = (self.file(cx), &self.model)
            && let Some(entry) = models
                .list
                .models
                .iter_mut()
                .find(|entry| entry.file == file)
        {
            entry.labels = open.document.read(cx).model().labels();
        }
        models
    }

    /// The open model's file name, even if it can't be read. `None` if there is no
    /// such file.
    fn file(&self, cx: &App) -> Option<String> {
        match &self.model {
            Ok(model) => {
                let file = model.document.read(cx).model().path().file_name()?;
                Some(file.to_string_lossy().into_owned())
            }
            Err(_) => {
                let file = self.chosen.as_ref().or(self.selected.as_ref())?;
                let mut models = self.models.list.models.iter();
                models
                    .any(|entry| entry.file == *file)
                    .then(|| file.clone())
            }
        }
    }
}

/// Shows the transmitter's page in the app's settings.
fn edit_transmitter(transmitter: Transmitter, cx: &mut App) {
    cx.defer(|cx| open_preferences(Some(transmitter), cx));
}

/// A transmitter: its name, the type of radio, and where its card is.
fn transmitter_line(entry: &transmitters::Entry, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let transmitter = &entry.transmitter;
    let folder = transmitter.folder.display();
    let place = match &entry.found {
        Found::Card => folder.to_string(),
        Found::OtherRadio(radio) => format!("Now a {radio}'s card is in {folder}"),
        Found::NoCard => format!("No radio's card in {folder}"),
        Found::NoFolder => "No card yet".to_owned(),
        Found::Nothing => format!("Not found now: {folder}"),
    };
    // Without a name of its own, its name is that of the radio.
    let radio = (!transmitter.name.is_empty()).then(|| {
        div()
            .flex_none()
            .text_xs()
            .text_color(theme.muted_foreground)
            .children(transmitter.board.as_deref().map(transmitters::radio_name))
    });
    v_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .child(
            h_flex()
                .max_w_full()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(entry.found != Found::Card, |name| {
                            name.text_color(theme.muted_foreground)
                        })
                        .child(transmitter.label()),
                )
                .children(radio),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(place),
        )
}

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.open.as_ref().and_then(|open| open.board.clone());
        let other_radio = board.filter(|board| RadioType::for_board(board).is_none()).map(|board| {
            format!(
                "This card is from a radio that the app doesn't know yet ({board}), so some names \
                 and settings may be wrong."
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
            (Some(open), Screen::Card) => open.packs_page.clone().into_any_element(),
            (Some(open), Screen::ToCard) => match &open.to_card {
                Some(page) => page.clone().into_any_element(),
                None => div().into_any_element(),
            },
            (Some(open), Screen::Compare) => open.compare.clone().into_any_element(),
            (Some(open), Screen::Settings) => open.settings_page.clone().into_any_element(),
            (Some(open), Screen::Models) => {
                let file = open.file(cx);
                let models = open.models_now(cx);
                let next = open.radio.read(cx).settings().selected_model();
                let next = next.map(str::to_owned);
                let settings = open.list_settings.clone();
                let has_some = settings.read(cx).has_some(cx);
                let note = match open.file.is_some() {
                    true => "Save writes these to the file too.",
                    false => "To save changes, go to Radio settings.",
                };
                models::screen(
                    &models,
                    models::Special {
                        open: file.as_deref(),
                        selected: open.selected.as_deref(),
                        next: next.as_deref(),
                    },
                    &self.ticked_labels,
                    has_some.then_some((settings, note)),
                    cx,
                )
                .into_any_element()
            }
            (Some(open), screen) => match &open.model {
                Ok(model) => match model.table(screen) {
                    Some(table) if screen == Screen::Scripts => v_flex()
                        .size_full()
                        .children(self.hidden_scripts(model, cx))
                        .child(div().flex_1().min_h_0().child(table.view()))
                        .into_any_element(),
                    Some(table) => table.view(),
                    None => div().into_any_element(),
                },
                Err(error) => self.without_model(open, error, cx).into_any_element(),
            },
        };
        let is_open = self.open.is_some();
        let has_own_window = self.simulator.read(cx).has_own_window;
        let shows_simulator = is_open && self.simulator_shown && !has_own_window;
        if !shows_simulator && !has_own_window {
            self.simulator
                .update(cx, |simulator, cx| simulator.leave_joysticks(cx));
        }

        v_flex()
            .size_full()
            .text_sm()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .when(is_open, |window| window.child(self.toolbar(cx)))
            .children(banners.into_iter().map(|text| self.banner(text, cx)))
            .children(self.selected_is_missing(cx))
            .children(self.without_settings.clone().map(|folder| {
                h_flex()
                    .flex_none()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        "The card's settings file, RADIO/radio.yml, is empty or gone. The app has \
                         copies of it.",
                    )
                    .child(
                        Button::new("restore-missing")
                            .small()
                            .outline()
                            .label("Put back a copy…")
                            .debug_selector(|| "restore-missing".into())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.restore_settings(folder.clone(), window, cx);
                            })),
                    )
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .when(is_open, |row| row.child(self.side_list(cx)))
                    .child(
                        div()
                            .id("content")
                            .flex_1()
                            .min_w_0()
                            .overflow_x_scroll()
                            .child(
                                v_flex()
                                    .size_full()
                                    .min_w(SMALLEST_TABLE)
                                    .children(self.tool_title(cx))
                                    .child(div().flex_1().min_h_0().w_full().child(content)),
                            ),
                    )
                    .when(shows_simulator, |row| row.child(self.simulator.clone())),
            )
    }
}

/// The parts of Model setup, in the radio's order.
fn setup_page(
    document: &Entity<Document>,
    window: &mut Window,
    cx: &mut Context<MainWindow>,
) -> Entity<SectionPage> {
    let radio = document.read(cx).hardware().radio;
    let name = match radio.has_labels() {
        true => "Name and labels",
        false => "Name",
    };
    let mut parts = vec![
        (name, &model_settings::NAME),
        ("RF modules", &modules::PAGE),
        ("Trainer", &modules::TRAINER_PAGE),
        ("Timers", &timers::PAGE),
        ("Pre-start checks", &checks::PAGE),
        ("Trims", &model_settings::TRIM),
    ];
    if radio.button_count() > 0 {
        parts.push(("Customizable switches", &buttons::PAGE));
    }
    parts.extend([
        ("Throttle", &model_settings::THROTTLES),
        ("Enabled features", &features::PAGE),
        ("USB joystick", &usb::PAGE),
        ("Other", &model_settings::OTHERS),
    ]);
    if radio.has_helicopter {
        parts.push(("Heli", &heli::PAGE));
    }
    cx.new(|cx| SectionPage::of_model(document, &parts, window, cx))
}

/// The screens for the parts of a model.
fn screens(
    document: &Entity<Document>,
    setup: &Entity<SectionPage>,
    window: &mut Window,
    cx: &mut Context<MainWindow>,
) -> Rc<[(Screen, Box<dyn ModelScreen>)]> {
    let entries = [
        (Screen::Curves, &curves::PAGE),
        (Screen::FlightModes, &flight_modes::PAGE),
        (Screen::GlobalVariables, &global_variables::PAGE),
        (Screen::LogicalSwitches, &logical_switches::PAGE),
        (Screen::SpecialFunctions, &special_functions::PAGE),
        (Screen::Scripts, &mixer_scripts::PAGE),
        (Screen::Telemetry, &telemetry::PAGE),
        (Screen::TelemetryScreens, &telemetry_screens::PAGE),
    ];
    let inputs = cx.new(|cx| InputTable::new(document.clone(), cx));
    let mixes = cx.new(|cx| MixTable::new(document.clone(), cx));
    let outputs = cx.new(|cx| OutputTable::new(document.clone(), cx));
    let main_screens = cx.new(|cx| MainScreens::new(document.clone(), window, cx));
    let mut screens: Vec<(Screen, Box<dyn ModelScreen>)> = vec![
        (Screen::Setup, Box::new(setup.clone())),
        (Screen::Inputs, Box::new(inputs)),
        (Screen::Mixes, Box::new(mixes)),
        (Screen::Outputs, Box::new(outputs)),
        (Screen::MainScreens, Box::new(main_screens)),
    ];
    for (screen, page) in entries {
        let table = cx.new(|cx| EntryTable::new(document.clone(), page, cx));
        screens.push((screen, Box::new(table)));
    }
    screens.into()
}

/// Keeps a dialog open after Enter. The form in it closes it once all is well.
fn stay_open(_: &ClickEvent, _: &mut Window, _: &mut App) -> bool {
    false
}

/// The working folders of `.etx` files. They say nothing to a person.
static HIDDEN_FOLDERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Leaves a folder out of messages, so that they name a file as it is in the
/// `.etx` file.
fn hide_folder(folder: &Path) {
    let start = format!("{}{}", folder.display(), std::path::MAIN_SEPARATOR);
    let mut hidden = HIDDEN_FOLDERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if !hidden.contains(&start) {
        hidden.push(start);
    }
}

fn without_hidden_folders(text: String) -> String {
    let hidden = HIDDEN_FOLDERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    hidden
        .iter()
        .fold(text, |text, folder| text.replace(folder, ""))
}

/// An error as a sentence of its own.
pub fn sentence(error: &impl std::fmt::Display) -> SharedString {
    let text = without_hidden_folders(error.to_string());
    let mut letters = text.chars();
    let Some(first) = letters.next() else {
        return "Something went wrong.".into();
    };
    let end = if text.ends_with('.') { "" } else { "." };
    format!("{}{}{end}", first.to_uppercase(), letters.as_str()).into()
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::report_window::ReportWindow;
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point};
    use tx_workshop_model::{
        Amount, Limit, MixEdit, ModelOrder, OutputEdit, PageChoice, ScreenEdit, ScreenLayout,
        SetupEdit, T15, TopBarEdit, TrimStep, WidgetEdit, WidgetValue,
    };

    use super::*;
    use crate::packs::tests::{seed, seed_lists};
    use crate::session::Places;
    use crate::test_card::TestCard;
    use std::time::Duration;
    use tx_workshop_sound::{PreviewStatus, TrackProblem};

    fn start(cx: &mut TestAppContext) -> (Entity<MainWindow>, &mut VisualTestContext) {
        cx.update(|cx| {
            if !cx.has_global::<Places>() {
                // Never the person's own files. Nobody can make a folder in a
                // file, not even root.
                let nowhere = std::env::current_exe().unwrap();
                cx.set_global(Places::in_folder(&nowhere));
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

    pub fn use_radio_changes(
        main: &Entity<MainWindow>,
        changes: RadioChanges,
        cx: &mut VisualTestContext,
    ) {
        cx.update(|window, cx| {
            main.update(cx, |main, cx| main.use_radio_changes(changes, window, cx));
        });
        cx.run_until_parked();
    }

    pub fn open_model(main: &Entity<MainWindow>, file: &str, cx: &mut VisualTestContext) {
        let file = file.to_owned();
        cx.update(|window, cx| main.update(cx, |main, cx| main.open_model(file, window, cx)));
        cx.run_until_parked();
    }

    fn open_file(main: &Entity<MainWindow>, cx: &mut VisualTestContext) -> String {
        main.read_with(cx, |main, cx| main.open.as_ref().unwrap().file(cx).unwrap())
    }

    #[gpui::test]
    async fn edits_a_model_that_is_not_selected_on_the_radio(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_model("model12.yml", "Other");
        let radio = card.folder.join("RADIO/radio.yml");
        let settings = std::fs::read(&radio).unwrap();
        let first = card.read();
        let (main, cx) = open(&card, cx);
        assert_eq!(open_file(&main, cx), "model1.yml");
        open_model(&main, "model12.yml", cx);
        let name = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| document.model().name())
        };
        assert_eq!(name(cx), "Other");
        set_first_weight(&main, 40, cx);
        cx.dispatch_action(crate::app::Save);
        cx.run_until_parked();
        let saved = std::fs::read_to_string(card.folder.join("MODELS/model12.yml")).unwrap();
        assert_eq!(
            saved,
            first
                .replace("Glider", "Other")
                .replacen("weight: 100", "weight: 40", 1)
        );
        assert_eq!(card.read(), first);
        assert_eq!(std::fs::read(&radio).unwrap(), settings);

        // The list opens with a click, and choosing the first one goes back.
        let button = cx.debug_bounds("models").expect("the list's button");
        cx.simulate_click(button.center(), Modifiers::none());
        cx.run_until_parked();
        cx.simulate_input("model");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(open_file(&main, cx), "model12.yml", "files aren't searched");
        cx.simulate_keystrokes("backspace backspace backspace backspace backspace");
        cx.simulate_input("glid");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(open_file(&main, cx), "model1.yml");
        open_model(&main, "model12.yml", cx);

        // It stays open when the card is read again, and shows a change.
        card.add_model("model12.yml", "Renamed");
        look_for_changes(&main, cx);
        assert_eq!(name(cx), "Renamed");
        assert_eq!(open_file(&main, cx), "model12.yml");

        // Unsaved changes are asked about first.
        set_first_weight(&main, 30, cx);
        open_model(&main, "model1.yml", cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(open_file(&main, cx), "model12.yml");
        assert_eq!(weights(&main, cx)[0], "30%");
        open_model(&main, "model1.yml", cx);
        cx.simulate_prompt_answer("Don't save");
        cx.run_until_parked();
        assert_eq!(open_file(&main, cx), "model1.yml");

        // So are changes made while the other model is loading.
        cx.update(|window, cx| {
            main.update(cx, |main, cx| {
                main.open_model("model12.yml".into(), window, cx);
                let document = main.model().unwrap().document.clone();
                document.update(cx, |document, _| {
                    let id = document.lines()[0].mix.id;
                    let edit = MixEdit::Weight(Amount::Percent(20));
                    document.edit(|model| model.edit_mix(id, edit)).unwrap();
                });
            });
        });
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        assert_eq!(open_file(&main, cx), "model1.yml");
        assert_eq!(weights(&main, cx)[0], "20%");
    }

    #[gpui::test]
    async fn puts_back_copies_of_models(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        card.add_model("model3.yml", "Kite");
        let first = card.read();
        let places = Places::in_folder(&place);
        let folder =
            CardBackups::of(&card.folder, &preferences::Preferences::default(), &places).radio;
        let folder = folder.folder();
        let copies = folder.join("models-20260102-120000");
        std::fs::create_dir_all(&copies).unwrap();
        let old = first.replace("weight: 50", "weight: 35");
        std::fs::write(copies.join("model1.yml"), &old).unwrap();
        std::fs::write(copies.join("model2.yml"), first.replace("Glider", "Gone")).unwrap();
        let kite = card.folder.join("MODELS/model3.yml");
        std::fs::copy(&kite, copies.join("model3.yml")).unwrap();

        let (main, cx) = open(&card, cx);
        set_first_weight(&main, 60, cx);
        show(&main, Screen::Models, cx);
        click("model-copies", cx);
        assert!(has_dialog(cx));
        // Without a tick there is nothing to do, and the same model can't have one.
        click("put-back-models", cx);
        click("copy-0-model3.yml", cx);
        click("put-back-models", cx);
        assert!(has_dialog(cx));

        // The open model has changes, so it asks first.
        click("all-copies-0", cx);
        click("put-back-models", cx);
        assert!(!has_dialog(cx));
        assert!(cx.has_pending_prompt());
        assert_eq!(card.read(), first);
        cx.simulate_prompt_answer("Don't save");
        cx.run_until_parked();
        assert_eq!(card.read(), old);
        assert_eq!(weights(&main, cx), ["100%", "35%", "100%"]);
        main.read_with(cx, |main, cx| {
            assert!(main.screen == Screen::Models);
            assert!(!main.has_changes(cx));
            let models = main.open.as_ref().unwrap().models.list.models.iter();
            let names: Vec<_> = models.map(|entry| entry.name.clone()).collect();
            assert!(names.contains(&"Gone".to_owned()), "{names:?}");
        });

        // What was replaced is a copy now.
        click("model-copies", cx);
        click("copy-0-model1.yml", cx);
        click("put-back-models", cx);
        assert_eq!(card.read(), first);
        assert_eq!(weights(&main, cx), ["100%", "50%", "100%"]);
    }

    #[gpui::test]
    async fn creates_copies_deletes_and_restores_models(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let first = card.read();
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Models, cx);
        // The only one is selected on the radio, so it can't be deleted.
        click("delete-model1.yml", cx);
        assert!(!cx.has_pending_prompt());

        click("new-model", cx);
        type_in("model-name", "Wing", cx);
        click("make-model", cx);
        assert!(!has_dialog(cx));
        assert_eq!(open_file(&main, cx), "model2.yml");
        let name = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| document.model().name())
        };
        assert_eq!(name(cx), "Wing");

        // A copy of the open model first asks about its changes.
        let edit = SetupEdit::Name("Wing 2".into());
        document(&main, cx).update(cx, |document, _| {
            let radio = document.hardware().radio;
            document
                .edit(|model| model.edit_setup(edit, radio))
                .unwrap();
        });
        show(&main, Screen::Models, cx);
        click("copy-model2.yml", cx);
        click("reset-values", cx);
        click("make-model", cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        assert_eq!(open_file(&main, cx), "model3.yml");
        let copied = |file: &str| {
            let path = card.folder.join("MODELS").join(file);
            std::fs::read_to_string(path).unwrap()
        };
        assert!(copied("model2.yml").contains("Wing 2"));
        assert!(copied("model3.yml").contains("Wing"));

        // Deleting the open one goes back to the one on the radio.
        show(&main, Screen::Models, cx);
        click("delete-model3.yml", cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(open_file(&main, cx), "model3.yml");
        click("delete-model3.yml", cx);
        cx.simulate_prompt_answer("Delete");
        cx.run_until_parked();
        assert_eq!(open_file(&main, cx), "model1.yml");
        click("delete-model2.yml", cx);
        cx.simulate_prompt_answer("Delete");
        cx.run_until_parked();
        let files = |cx: &mut VisualTestContext| {
            main.read_with(cx, |main, _| {
                let models = main.open.as_ref().unwrap().models.list.models.iter();
                models.map(|entry| entry.file.clone()).collect::<Vec<_>>()
            })
        };
        assert_eq!(files(cx), ["model1.yml"]);
        click("restore-model3.yml", cx);
        assert_eq!(files(cx), ["model1.yml", "model3.yml"]);
        assert_eq!(open_file(&main, cx), "model1.yml");
        assert_eq!(card.read(), first);
    }

    fn change_labels(main: &Entity<MainWindow>, change: CardChange, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            main.update(cx, |main, cx| {
                main.model_action(Action::Change(change), window, cx);
            });
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn sorts_and_filters_models_by_label(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_model("model2.yml", "Big Wing");
        card.add_model("model3.yml", "Acro");
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Models, cx);
        let shown = |cx: &mut VisualTestContext| -> Vec<String> {
            main.read_with(cx, |main, _| {
                let models = &main.open.as_ref().unwrap().models;
                let shown = models.shown(&main.ticked_labels).into_iter();
                shown.map(|entry| entry.name.clone()).collect()
            })
        };
        assert_eq!(shown(cx), ["Acro", "Big Wing", "Glider"]);

        // A new label, with a name that the radio can't keep at first.
        click("new-label", cx);
        type_in("label-name", "a-b", cx);
        click("save-label", cx);
        assert!(has_dialog(cx));
        type_in("label-name", "Planes", cx);
        click("save-label", cx);
        assert!(!has_dialog(cx));
        let label = |file: &str, name: &str| CardChange::Label(file.into(), name.into(), true);
        change_labels(&main, label("model2.yml", "Planes"), cx);
        change_labels(&main, CardChange::Sort(ModelOrder::NameDown), cx);
        assert_eq!(shown(cx), ["Glider", "Big Wing", "Acro"]);
        click("label-Planes", cx);
        assert_eq!(shown(cx), ["Big Wing"]);
        click("label-Unlabeled", cx);
        assert_eq!(shown(cx), ["Glider", "Acro"]);
        click("label-Unlabeled", cx);
        assert_eq!(shown(cx).len(), 3);

        // Renaming keeps the tick.
        click("label-Planes", cx);
        change_labels(
            &main,
            CardChange::RenameLabel("Planes".into(), "Wings".into()),
            cx,
        );
        assert_eq!(shown(cx), ["Big Wing"]);
        let index = std::fs::read_to_string(card.folder.join("MODELS/labels.yml")).unwrap();
        assert!(
            index.contains("Wings") && !index.contains("Planes"),
            "{index}"
        );
        change_labels(&main, CardChange::DeleteLabel("Wings".into()), cx);
        assert_eq!(shown(cx).len(), 3);
        assert_eq!(open_file(&main, cx), "model1.yml");
    }

    #[gpui::test]
    async fn sets_up_main_screens(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_widgets();
        let (main, cx) = open(&card, cx);
        assert!(cx.debug_bounds("screen-Main screens").is_some());
        assert!(cx.debug_bounds("screen-Telemetry screens").is_none());
        click("screen-Main screens", cx);

        let screens = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| {
                let screens = document.described().main_screens.iter();
                screens.map(|own| own.layout.unwrap()).collect::<Vec<_>>()
            })
        };
        assert_eq!(screens(cx), [ScreenLayout::TwoAndOne]);
        click("add-screen", cx);
        assert_eq!(
            screens(cx),
            [ScreenLayout::TwoAndOne, ScreenLayout::TwoByTwo]
        );
        click("screen-earlier", cx);
        assert_eq!(
            screens(cx),
            [ScreenLayout::TwoByTwo, ScreenLayout::TwoAndOne]
        );

        // Its first two places have the numbers 0 and 1.
        document(&main, cx).update(cx, |document, cx| {
            let types = document.files().widgets.clone();
            let edit = ScreenEdit::Widget(0, WidgetEdit::Choose("Cells".into()));
            (document.edit(|model| model.edit_main_screen(0, &edit, &types))).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        let names = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| {
                let widgets = document.described().main_screens[0].widgets.iter();
                let names = widgets.map(|own| own.as_ref().map(|own| own.name.clone()));
                names.collect::<Vec<_>>()
            })
        };
        let cells = Some("Cells".to_owned());
        assert_eq!(names(cx), [cells.clone(), None, None, None]);
        let [from, to] = ["place-0", "place-1"].map(|id| cx.debug_bounds(id).unwrap().center());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            from + point(px(9.), px(9.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(names(cx), [None, cells, None, None]);

        // The form shows the place that the widget went to.
        type_in("field-Setting 2", "13", cx);
        assert!(main.read_with(cx, |main, cx| {
            main.model().unwrap().screen_with_errors(cx) == Some(Screen::MainScreens)
        }));
        type_in("field-Setting 2", "6", cx);
        let value = document(&main, cx).read_with(cx, |document, _| {
            let widget = document.described().main_screens[0].widgets[1].clone();
            widget.unwrap().values[1].clone()
        });
        assert_eq!(value, Some(WidgetValue::Number(6)));

        click("remove-screen", cx);
        assert_eq!(screens(cx), [ScreenLayout::TwoAndOne]);
        cx.dispatch_action(crate::app::Undo);
        cx.run_until_parked();
        assert_eq!(screens(cx).len(), 2);
    }

    #[gpui::test]
    async fn a_place_in_the_top_bar_stays_chosen_when_it_grows(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        click("screen-Main screens", cx);
        let sizes = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| {
                let places = document.described().top_bar.iter();
                places.map(|own| own.size).collect::<Vec<_>>()
            })
        };
        let last = 80 + u8::try_from(sizes(cx).len()).unwrap() - 1;
        click(format!("place-{last}").leak(), cx);
        document(&main, cx).update(cx, |document, cx| {
            let types = document.files().widgets.clone();
            let edit = TopBarEdit::Size(usize::from(last - 80), 2);
            (document.edit(|model| model.edit_top_bar(&edit, &types))).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(sizes(cx), [1, 1, 1, 1, 2]);
        assert!(cx.debug_bounds("choice-Size").is_some());
    }

    #[gpui::test]
    async fn a_radio_without_colour_has_telemetry_screens(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.change_radio("board: t15", "board: gx12");
        let (_main, cx) = open(&card, cx);
        assert!(cx.debug_bounds("screen-Main screens").is_none());
        click("screen-Telemetry screens", cx);
        click("telemetry-screen-1", cx);
        assert!(cx.debug_bounds("choice-Type").is_some());
    }

    #[gpui::test]
    async fn lists_mixer_scripts_and_says_when_the_radio_hides_them(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_scripts();
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Scripts, cx);
        assert!(cx.debug_bounds("enabled-features").is_none());
        let first = document(&main, cx).read_with(cx, |document, _| {
            let rows = (mixer_scripts::PAGE.rows)(document);
            assert_eq!(rows.len(), 9);
            rows[0].summary.clone()
        });
        assert_eq!(first, "LUA1: gain: Src ---, Gain 100 → OutA, “Tail”");

        click("script-1", cx);
        type_in("field-Input 2", "150", cx);
        document(&main, cx).read_with(cx, |document, _| {
            let script = &document.described().scripts[0];
            assert!(
                (mixer_scripts::PAGE.rows)(document)[0]
                    .summary
                    .contains("Gain 150")
            );
            assert_eq!(script.name, "Tail");
        });
        type_in("field-Input 2", "300", cx);
        assert!(main.read_with(cx, |main, cx| {
            main.model().unwrap().screen_with_errors(cx) == Some(Screen::Scripts)
        }));
        cx.dispatch_action(crate::app::Undo);
        cx.run_until_parked();

        document(&main, cx).update(cx, |document, cx| {
            let hide = |model: &mut Model| model.set_page(Page::Scripts, PageChoice::Hide);
            document.edit(hide).unwrap();
            cx.notify();
        });
        cx.run_until_parked();
        click("enabled-features", cx);
        main.read_with(cx, |main, _| assert!(main.screen == Screen::Setup));

        // The script goes from the card while the model still has it.
        std::fs::remove_file(card.folder.join("SCRIPTS/MIXES/gain.lua")).unwrap();
        look_for_changes(&main, cx);
        document(&main, cx).read_with(cx, |document, _| {
            let warnings = &(mixer_scripts::PAGE.rows)(document)[0].warnings;
            assert!(warnings[0].contains("gain.lua"), "{warnings:?}");
        });
    }

    #[gpui::test]
    async fn labels_follow_the_radios_language(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.change_radio("stickMode: 1", "stickMode: 1\nuiLanguage: de");
        card.add_model("model2.yml", "Big Wing");
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Models, cx);
        assert!(cx.debug_bounds("label-Unlabeled").is_none());
        let change = CardChange::Label("model2.yml".into(), "Käse".into(), true);
        change_labels(&main, change, cx);
        click("label-Kein Label", cx);
        let shown = main.read_with(cx, |main, _| {
            let models = &main.open.as_ref().unwrap().models;
            let shown = models.shown(&main.ticked_labels).into_iter();
            shown.map(|entry| entry.name.clone()).collect::<Vec<_>>()
        });
        assert_eq!(shown, ["Glider"]);
        show(&main, Screen::Setup, cx);
        type_in("field-New label", "Größe", cx);
        click("add-New label", cx);
        let labels = document(&main, cx).read_with(cx, |document, _| document.model().labels());
        assert_eq!(labels, ["Größe"]);
    }

    #[gpui::test]
    async fn a_question_blocks_the_window_behind_it(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_model("model2.yml", "Big Wing");
        let (main, cx) = open(&card, cx);
        cx.update(|_, cx| crate::question::use_own(cx));
        show(&main, Screen::Models, cx);
        let add = |name: &str| CardChange::Label("model2.yml".into(), name.into(), true);
        change_labels(&main, add("Planes"), cx);
        change_labels(&main, add("Wings"), cx);
        let labels = |cx: &mut VisualTestContext| {
            main.read_with(cx, |main, _| {
                main.open.as_ref().unwrap().models.list.labels.clone()
            })
        };
        let ask = |cx: &mut VisualTestContext| {
            main.update_in(cx, |main, window, cx| {
                main.model_action(Action::DeleteLabel("Planes".into()), window, cx);
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("question").is_some());
        };
        ask(cx);
        // A click behind it, and a shortcut of the main window.
        click("label-Wings", cx);
        assert!(main.read_with(cx, |main, _| main.ticked_labels.is_empty()));
        assert!(cx.update(|window, _| window.has_active_prompt()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!cx.update(|window, _| window.has_active_prompt()));
        assert_eq!(labels(cx), ["Planes", "Wings"]);

        // Enter gives the safe answer, until the person marks the other one.
        ask(cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(labels(cx), ["Planes", "Wings"]);
        ask(cx);
        cx.simulate_keystrokes("tab enter");
        cx.run_until_parked();
        assert_eq!(labels(cx), ["Wings"]);
    }

    #[gpui::test]
    async fn label_forms_say_what_is_wrong(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_model("model2.yml", "Big Wing");
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Models, cx);
        let labels = |cx: &mut VisualTestContext| {
            main.read_with(cx, |main, _| {
                main.open.as_ref().unwrap().models.list.labels.clone()
            })
        };
        click("new-label", cx);
        type_in("label-name", "a-b", cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(has_dialog(cx), "it stays open with the error");
        type_in("label-name", "Planes", cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!has_dialog(cx));
        assert_eq!(labels(cx), ["Planes"]);

        // The list of a model's labels stays open for another one.
        change_labels(&main, CardChange::AddLabel("Wings".into()), cx);
        click("labels-model2.yml", cx);
        click("label-of-Planes", cx);
        click("label-of-Wings", cx);
        let of_model = main.read_with(cx, |main, _| {
            let models = &main.open.as_ref().unwrap().models.list.models;
            let model = models.iter().find(|model| model.file == "model2.yml");
            model.unwrap().labels.clone()
        });
        assert_eq!(of_model, ["Planes", "Wings"]);
        cx.simulate_keystrokes("escape");

        // Typing a new name replaces the old one.
        main.update_in(cx, |main, window, cx| {
            main.model_action(Action::RenameLabel("Wings".into()), window, cx);
        });
        cx.run_until_parked();
        cx.simulate_input("Gliders");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(labels(cx), ["Planes", "Gliders"]);

        // A label that has no room stays in the field.
        show(&main, Screen::Setup, cx);
        let count = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| document.model().labels().len())
        };
        let is_full = (10..99).any(|number| {
            let before = count(cx);
            type_in("field-New label", &format!("Long label no {number}"), cx);
            click("add-New label", cx);
            count(cx) == before
        });
        assert!(is_full);
        // The text is still there, to make it shorter.
        let before = count(cx);
        cx.simulate_keystrokes("end");
        for _ in 0..15 {
            cx.simulate_keystrokes("backspace");
        }
        click("add-New label", cx);
        assert_eq!(count(cx), before + 1);
        let labels = document(&main, cx).read_with(cx, |d, _| d.model().labels());
        assert_eq!(labels.last().map(String::as_str), Some("L"));
    }

    #[gpui::test]
    async fn shows_saves_and_prints_reports(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        set_first_weight(&main, 35, cx);
        main.update(cx, |main, cx| main.show_report(Subject::Model, cx));
        cx.run_until_parked();
        let window = |cx: &mut VisualTestContext| {
            let window = cx.update(|_, cx| crate::app::window_with::<ReportWindow>(cx));
            window.expect("a window with the report")
        };
        let window = window(cx);
        let mut own = VisualTestContext::from_window(window.into(), cx);
        let own = &mut own;
        let root = window.root(own).unwrap();
        let view = root.read_with(own, |root, _| root.view().clone());
        let view = view.downcast::<ReportWindow>().unwrap();
        let pages = view.read_with(own, |view, _| view.pages_shown());
        assert!(pages.0 > 0 && pages.1 > 0, "{pages:?}");
        assert!(own.debug_bounds("report-page-0").is_some());
        assert!(view.read_with(own, |view, _| view.says("35%")));

        // The choices make other pages, and are kept.
        click("report-colour-Green", own);
        click("report-section-Mixes", own);
        own.run_until_parked();
        let look = own.update(|_, cx| cx.global::<report_window::Look>().clone());
        assert_eq!(look.choices.colour, tx_workshop_report::Colour::NAMED[1].1);
        assert!(look.choices.left_out.contains("Mixes"));
        let kept = std::fs::read_to_string(place.join("report.txt")).unwrap();
        assert!(kept.contains("leave-out Mixes"), "{kept}");

        let chosen = card.folder.join("My model");
        click("save-pdf", own);
        own.simulate_new_path_selection(|_| Some(chosen.clone()));
        own.run_until_parked();
        let is_pdf = |file: &Path| std::fs::read(file).unwrap().starts_with(b"%PDF");
        assert!(is_pdf(&chosen.with_extension("pdf")));

        let style = card.folder.join("own.css");
        std::fs::write(&style, "h1 { color: teal; }").unwrap();
        own.update(|_, cx| cx.global_mut::<report_window::Look>().style = Some(style.clone()));
        click("save-web-page", own);
        own.simulate_new_path_selection(|_| Some(chosen.clone()));
        own.run_until_parked();
        let page = std::fs::read_to_string(chosen.with_extension("html")).unwrap();
        assert!(page.contains("color: teal") && page.contains("Glider"));
        std::fs::remove_file(style).unwrap();
        click("save-web-page", own);
        own.simulate_new_path_selection(|_| Some(card.folder.join("other")));
        own.run_until_parked();
        let error = view.read_with(own, |view, _| view.error_text()).unwrap();
        assert!(error.contains("the style sheet can't be read"), "{error}");
        assert!(!card.folder.join("other.html").exists());

        // The same window shows another report.
        main.update(own, |main, cx| main.show_report(Subject::Radio, cx));
        own.run_until_parked();
        assert_eq!(view.read_with(own, |view, _| view.error_text()), None);
        assert!(!view.read_with(own, |view, _| view.says("35%")));
        click("print-report", own);
        own.run_until_parked();
        let printed = std::fs::read_dir(place.join("print/1")).unwrap();
        assert!(is_pdf(&printed.flatten().next().unwrap().path()));
        std::fs::remove_dir_all(place).unwrap();
    }

    #[gpui::test]
    async fn compares_two_models(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_model("model12.yml", "Other");
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Compare, cx);
        let view = main.read_with(cx, |main, _| main.open.as_ref().unwrap().compare.clone());
        let read = |view: &Entity<CompareView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| (view.outcome_text().to_string(), view.text()))
        };
        assert!(read(&view, cx).0.starts_with("Choose two models"));
        view.update(cx, |view, cx| view.choose(1, "model12.yml", cx));
        cx.run_until_parked();
        let (outcome, text) = read(&view, cx);
        assert_eq!(outcome, "1 difference");
        assert!(text.contains("Name | Glider | Other"), "{text}");

        // It has the changes that aren't saved.
        set_first_weight(&main, 35, cx);
        let (outcome, text) = read(&view, cx);
        assert_eq!(outcome, "2 differences");
        assert!(text.contains("## CH1\nLine 1 |"), "{text}");
        assert!(text.contains("Weight | 35% | 100%"), "{text}");
        click("compare-swap", cx);
        let (_, text) = read(&view, cx);
        assert!(text.contains("Weight | 100% | 35%"), "{text}");

        // The file against what is open here.
        view.update(cx, |view, cx| view.choose(0, "model1.yml", cx));
        cx.run_until_parked();
        let (outcome, text) = read(&view, cx);
        assert_eq!(outcome, "1 difference");
        assert!(!text.contains("Glider"), "{text}");
        click("compare-all", cx);
        let (_, text) = read(&view, cx);
        assert!(text.contains("Glider"), "{text}");

        // From another card.
        let other = TestCard::new();
        other.add_model("model30.yml", "Far");
        let folder = other.folder.clone();
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.open_card(0, folder, window, cx));
        });
        cx.run_until_parked();
        assert!(read(&view, cx).0.starts_with("Choose two models"));
        view.update(cx, |view, cx| view.choose(0, "model30.yml", cx));
        cx.run_until_parked();
        assert_eq!(read(&view, cx).0, "2 differences");
    }

    #[gpui::test]
    async fn gets_and_uses_a_theme(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        crate::themes::tests::seed_themes(&place.join("themes"));
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        card.change_radio("board: t15\n", "board: t15\nselectedTheme: Gone\n");
        // The card has an older one with the same name in another folder.
        let sky = card.folder.join("THEMES/MySky");
        std::fs::create_dir_all(&sky).unwrap();
        let old = crate::themes::tests::made_up_theme("Blue Sky", "FFFFFF");
        std::fs::write(sky.join("theme.yml"), &old).unwrap();
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Settings, cx);
        cx.update(|window, cx| {
            let page = main.read(cx).open.as_ref().unwrap().settings_page.clone();
            page.update(cx, |page, cx| {
                let titles = page.titles();
                let themes = titles.iter().position(|(_, title)| *title == "Themes");
                page.jump(themes.unwrap(), window, cx);
            });
        });
        cx.simulate_resize(gpui::size(px(1280.), px(3000.)));
        cx.run_until_parked();
        let theme = |cx: &mut VisualTestContext| {
            main.read_with(cx, |main, cx| {
                let radio = main.open.as_ref().unwrap().radio.read(cx);
                let setting = radio.settings().setting(&["selectedTheme"]).unwrap();
                setting.value.clone()
            })
        };
        assert!(theme(cx).starts_with("Gone"));
        assert!(cx.debug_bounds("theme-1").is_some());
        assert!(cx.debug_bounds("gallery-0").is_none());

        click("show-collection", cx);
        click("gallery-1", cx);
        click("add-theme", cx);
        let earth = card.folder.join("THEMES/Earth/theme.yml");
        assert!(earth.exists());
        assert!(cx.debug_bounds("add-theme").is_none());
        click("use-theme-Brown Earth", cx);
        assert_eq!(theme(cx), "Brown Earth");
        // It isn't saved yet.
        main.read_with(cx, |main, cx| assert!(main.has_unsaved(cx)));

        // The old one gets the new files, and its own are kept on the computer.
        click("back-to-themes", cx);
        click("gallery-0", cx);
        click("add-theme", cx);
        let new = std::fs::read_to_string(sky.join("theme.yml")).unwrap();
        assert!(new != old && sky.join("background.png").exists());
        let backups = CardBackups::of(
            &card.folder,
            &Default::default(),
            &Places::in_folder(&place),
        );
        let copies = std::fs::read_dir(backups.files()).unwrap();
        assert_eq!(copies.count(), 1);
        assert_eq!(theme(cx), "Brown Earth");
        click("back-to-themes", cx);
        click("use-theme-EdgeTX Default", cx);
        assert_eq!(theme(cx), "EdgeTX Default");
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn selects_another_model_for_the_radio(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        card.add_model("model12.yml", "Other");
        let file = card.folder.join("RADIO/radio.yml");
        let on_card = || std::fs::read_to_string(&file).unwrap();
        let first = on_card();
        let (main, cx) = open(&card, cx);
        let module = place.join("chosen.wasm");
        std::fs::write(&module, &*crate::session::tests::STAND_IN).unwrap();
        main.update(cx, |main, cx| {
            (main.simulators).update(cx, |all, cx| all.import(&T15, module, cx));
        });
        cx.run_until_parked();
        let selected = |cx: &mut VisualTestContext| {
            main.read_with(cx, |main, cx| {
                let open = main.open.as_ref().unwrap();
                let next = open.radio.read(cx).settings().selected_model();
                (open.selected.clone().unwrap(), next.unwrap().to_owned())
            })
        };

        // One that is new since the card was opened.
        card.add_model("model13.yml", "Newer");
        look_for_changes(&main, cx);
        show(&main, Screen::Models, cx);
        click("select-model13.yml", cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Change");
        cx.run_until_parked();
        let now = selected(cx);
        assert_eq!((&*now.0, &*now.1), ("model1.yml", "model13.yml"));
        // Nothing is written yet, and the settings show the same change.
        assert_eq!(on_card(), first);
        click("show-settings", cx);
        assert!(cx.debug_bounds("save-radio-settings").is_some());
        click("save-radio-settings", cx);
        assert_eq!(on_card(), first.replace("model1.yml", "model13.yml"));
        let now = selected(cx);
        assert_eq!((&*now.0, &*now.1), ("model13.yml", "model13.yml"));
        assert_eq!(open_file(&main, cx), "model1.yml", "the open one stays");
        show(&main, Screen::Models, cx);
        assert!(cx.debug_bounds("show-settings").is_none());
    }

    #[gpui::test]
    async fn radio_settings_are_saved_to_a_marked_copy(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        card.change_radio(
            "stickMode: 1",
            "stickMode: 1\nspeakerVolume: 9\nbeepVolume: 0",
        );
        let file = card.folder.join("RADIO/radio.yml");
        let on_card = || std::fs::read_to_string(&file).unwrap();
        let first = on_card();

        let (main, cx) = open(&card, cx);
        show(&main, Screen::Settings, cx);
        let radio = |main: &Entity<MainWindow>, cx: &mut VisualTestContext| {
            main.read_with(cx, |main, _| main.open.as_ref().unwrap().radio.clone())
        };
        let set = |key: &str, value: i32, cx: &mut VisualTestContext| {
            radio(&main, cx).update(cx, |radio, cx| {
                let value = match key {
                    "stickMode" => tx_workshop_model::RadioValue::Choice(value.to_string()),
                    _ => tx_workshop_model::RadioValue::Number(value),
                };
                radio.set(&[key.to_owned()], &value).unwrap();
                cx.notify();
            });
            cx.run_until_parked();
        };
        assert!(cx.debug_bounds("restore-radio-settings").is_none());
        set("speakerVolume", 12, cx);
        // New settings are tried in the simulator first.
        assert!(cx.debug_bounds("get-simulator").is_some());
        click("save-radio-settings", cx);
        assert_eq!(on_card(), first);
        let module = place.join("chosen.wasm");
        std::fs::write(&module, &*crate::session::tests::STAND_IN).unwrap();
        main.update(cx, |main, cx| {
            (main.simulators).update(cx, |all, cx| all.import(&T15, module, cx));
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("get-simulator").is_none());
        click("save-radio-settings", cx);
        let second = first.replace("speakerVolume: 9", "speakerVolume: 12");
        assert_eq!(on_card(), second);
        assert!(!main.read_with(cx, |main, cx| main.has_unsaved(cx)));

        // The stand-in for the simulator refuses a file with this comment, and
        // changes one with the other.
        for (comment, has_question) in [("# refuse", false), ("# one stick mode", true)] {
            let marked = format!("{second}{comment}\n");
            std::fs::write(&file, &marked).unwrap();
            look_for_changes(&main, cx);
            set("stickMode", 2, cx);
            click("save-radio-settings", cx);
            assert_eq!(on_card(), marked);
            assert_eq!(has_dialog(cx), has_question, "{comment}");
            if has_question {
                click("not-kept", cx);
            }
            assert!(main.read_with(cx, |main, cx| main.has_unsaved(cx)));
            click("discard-radio-settings", cx);
        }
        std::fs::write(&file, &second).unwrap();
        look_for_changes(&main, cx);

        // Both the radio and the person changed the volume.
        set("speakerVolume", 14, cx);
        set("beepVolume", 1, cx);
        let theirs = second.replace("speakerVolume: 12", "speakerVolume: 20");
        for (button, volume) in [("keep-theirs", 20), ("keep-mine", 14)] {
            std::fs::write(&file, &theirs).unwrap();
            if button == "keep-mine" {
                look_for_changes(&main, cx);
                set("speakerVolume", 14, cx);
                set("beepVolume", 1, cx);
                std::fs::write(
                    &file,
                    theirs.replace("speakerVolume: 20", "speakerVolume: 21"),
                )
                .unwrap();
                look_for_changes(&main, cx);
            }
            click("save-radio-settings", cx);
            assert!(has_dialog(cx));
            click(button, cx);
            assert!(!has_dialog(cx));
            let expected = theirs
                .replace("speakerVolume: 20", &format!("speakerVolume: {volume}"))
                .replace("beepVolume: 0", "beepVolume: 1");
            assert_eq!(on_card(), expected, "{button}");
        }

        // The person is asked before leaving, and what comes next is done after
        // saving.
        set("speakerVolume", 5, cx);
        let other = TestCard::new();
        cx.update(|window, cx| {
            main.update(cx, |main, cx| {
                main.leave_for(other.folder.clone(), None, None, window, cx);
            });
        });
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        assert!(on_card().contains("speakerVolume: 5\n"));
        let folder = main.read_with(cx, |main, _| {
            main.open.as_ref().unwrap().card.folder().to_owned()
        });
        assert_eq!(folder, other.folder);

        // The latest copy goes back in place of a damaged file, and of none.
        let open_again = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                main.update(cx, |main, cx| {
                    main.open = None;
                    main.open_card(card.folder.clone(), window, cx);
                });
            });
            cx.run_until_parked();
        };
        std::fs::write(&file, "board: t15\nspeakerVol\0").unwrap();
        open_again(cx);
        assert!(cx.debug_bounds("save-radio-settings").is_none());
        click("restore-radio-settings", cx);
        click("put-back-0", cx);
        assert!(on_card().contains("speakerVolume: 14\n"));
        let settings = radio(&main, cx);
        assert!(!settings.read_with(cx, |radio, _| radio.file().is_damaged()));

        std::fs::remove_file(&file).unwrap();
        open_again(cx);
        assert!(main.read_with(cx, |main, _| main.open.is_none()));
        click("restore-missing", cx);
        click("put-back-1", cx);
        assert!(on_card().contains("speakerVolume: 14\n"));
        assert!(main.read_with(cx, |main, _| main.open.is_some()));
        std::fs::remove_dir_all(place).unwrap();
    }

    #[gpui::test]
    async fn asks_which_owner_id_models_get(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        card.change_radio("stickMode: 1", "stickMode: 1\nownerRegistrationID: OLD");
        let model = card.folder.join("MODELS/model7.yml");
        let without = "header:\n   name: FrSky\nmoduleData:\n   1:\n      type: TYPE_R9M_PXX2\n";
        std::fs::write(&model, without).unwrap();
        let file = card.folder.join("RADIO/radio.yml");
        let on_card = || [&file, &model].map(|file| std::fs::read_to_string(file).unwrap());
        let [first, _] = on_card();
        let (main, cx) = open(&card, cx);
        let module = place.join("chosen.wasm");
        std::fs::write(&module, &*crate::session::tests::STAND_IN).unwrap();
        main.update(cx, |main, cx| {
            (main.simulators).update(cx, |all, cx| all.import(&T15, module, cx));
        });
        show(&main, Screen::Settings, cx);
        let radio = main.read_with(cx, |main, _| main.open.as_ref().unwrap().radio.clone());
        let set = |id: &str, cx: &mut VisualTestContext| {
            radio.update(cx, |radio, cx| {
                let id = tx_workshop_model::RadioValue::Text(id.into());
                radio.set(&["ownerRegistrationID".into()], &id).unwrap();
                cx.notify();
            });
            cx.run_until_parked();
            click("save-radio-settings", cx);
        };
        set("NEW", cx);
        assert!(has_dialog(cx));
        click("no-owner-id", cx);
        assert!(!has_dialog(cx));
        assert_eq!(
            on_card(),
            [&first, without],
            "nothing changes without an answer"
        );
        click("save-radio-settings", cx);
        click("old-owner-id", cx);
        assert!(!has_dialog(cx));
        let second = first.replace("OLD", "NEW");
        let with_own = format!("{without}modelRegistrationID: \"OLD\"\n");
        assert_eq!(on_card(), [second.clone(), with_own]);
        assert!(!main.read_with(cx, |main, cx| main.has_unsaved(cx)));

        // The model has its own now, until another file takes its place.
        set("NEWER", cx);
        assert!(!has_dialog(cx));
        std::fs::write(&model, without).unwrap();
        click("restore-radio-settings", cx);
        click("put-back-0", cx);
        assert!(has_dialog(cx));
        assert_eq!(on_card(), [&first.replace("OLD", "NEWER"), without]);
        click("new-owner-id", cx);
        assert_eq!(on_card(), [&second, without]);
        // The settings still know the models on the card.
        let has_names = radio.read_with(cx, |radio, _| {
            let selected = radio.settings().setting(&["currModelFilename"]).unwrap();
            selected.value.clone()
        });
        assert_eq!(has_names, "Glider");
        std::fs::remove_dir_all(place).unwrap();
    }

    #[gpui::test]
    async fn radio_settings_change_for_the_simulated_radio(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.change_radio(
            "stickMode: 1",
            "stickMode: 1\nspeakerVolume: 9\nbeepVolume: 0\nlabelMultiMode: 0\nview: 0",
        );
        let (main, cx) = open(&card, cx);
        let on_card = std::fs::read(card.folder.join("RADIO/radio.yml")).unwrap();
        let radio = main.read_with(cx, |main, _| main.open.as_ref().unwrap().radio.clone());
        let names = |cx: &mut VisualTestContext| {
            radio.read_with(cx, |radio, _| {
                crate::radio_document::names(&radio.file().changes())
            })
        };
        // A list that the Manage models screen shares with the settings.
        show(&main, Screen::Models, cx);
        assert!(cx.debug_bounds("radio-labelMultiMode").is_some());
        assert!(cx.debug_bounds("radio-currModelFilename").is_some());

        // A slider, with the mouse and then the keyboard.
        show(&main, Screen::Settings, cx);
        assert_eq!(names(cx), "");
        click("section-Sound", cx);
        let volume = |cx: &mut VisualTestContext| {
            radio.read_with(cx, |radio, _| {
                let path = ["speakerVolume"];
                radio.settings().setting(&path).unwrap().value.clone()
            })
        };
        let slider = cx.debug_bounds("radio-speakerVolume").unwrap();
        let at = |x: f32| gpui::point(slider.left() + px(x), slider.center().y);
        let left = gpui::MouseButton::Left;
        cx.simulate_mouse_down(at(120.), left, Modifiers::none());
        cx.simulate_mouse_move(at(140.), left, Modifiers::none());
        cx.simulate_mouse_move(at(239.), left, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(volume(cx), "9 of 23", "until the slider is let go");
        cx.simulate_mouse_up(at(239.), left, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(volume(cx), "23 of 23");
        // The line above that names the changes has moved it.
        let slider = cx.debug_bounds("radio-speakerVolume").unwrap();
        let start = gpui::point(slider.left() + px(1.), slider.center().y);
        cx.simulate_click(start, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(volume(cx), "0 of 23");
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        assert_eq!(volume(cx), "2 of 23");
        assert_eq!(names(cx), "Sound (Volume)");
        // The file has it, but the radio has no menu for it.
        let titles = main.read_with(cx, |main, cx| {
            main.open.as_ref().unwrap().settings_page.read(cx).titles()
        });
        assert!(titles.iter().all(|(_, title)| *title != "Other settings"));
        click("discard-radio-settings", cx);
        assert_eq!(names(cx), "");
        click("section-Sound", cx);

        // A change that matters in the air is asked about first.
        let page = main.read_with(cx, |main, _| {
            main.open.as_ref().unwrap().settings_page.clone()
        });
        let group = page.read_with(cx, |page, _| page.group("General").unwrap());
        let change = |cx: &mut VisualTestContext| {
            group.update_in(cx, |group, window, cx| {
                let mode = tx_workshop_model::RadioValue::Choice("0".into());
                group.set(vec!["stickMode".into()], mode, window, cx);
            });
            cx.run_until_parked();
        };
        change(cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(names(cx), "");
        change(cx);
        cx.simulate_prompt_answer("Change");
        cx.run_until_parked();
        assert!(names(cx).starts_with("General ("), "{}", names(cx));

        // A search shows only what it finds, without opening it for good.
        let field = page.read_with(cx, |page, _| page.search_field().unwrap());
        let search = |text: &'static str, cx: &mut VisualTestContext| {
            field.update_in(cx, |field, window, cx| {
                field.set_value("", window, cx);
                field.focus(window, cx);
            });
            cx.simulate_input(text);
            cx.run_until_parked();
        };
        search("sound volume", cx);
        assert!(cx.debug_bounds("radio-speakerVolume").is_some());
        assert!(cx.debug_bounds("section-General").is_none());
        search("nothing like this", cx);
        assert!(cx.debug_bounds("section-Sound").is_none());
        assert!(cx.debug_bounds("nothing-found").is_some());
        search("global", cx);
        assert!(cx.debug_bounds("section-Global functions").is_some());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("section-General").is_some());
        assert!(cx.debug_bounds("radio-speakerVolume").is_none());
        // A heading folds what is below it, here and in the list at the side.
        click("heading-Radio setup", cx);
        assert!(cx.debug_bounds("section-General").is_none());
        assert!(cx.debug_bounds("jump-General").is_none());
        assert!(cx.debug_bounds("section-Trainer").is_some());
        search("volume", cx);
        assert!(cx.debug_bounds("radio-speakerVolume").is_some());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("section-Sound").is_none());
        click("side-heading-Radio setup", cx);
        assert!(cx.debug_bounds("section-General").is_some());
        click("side-heading-Radio setup", cx);
        assert!(cx.debug_bounds("section-General").is_none());
        // Going to one of its sections unfolds it.
        page.update_in(cx, |page, window, cx| {
            let titles = page.titles();
            let place = titles.iter().position(|(_, title)| *title == "Sound");
            page.jump(place.unwrap(), window, cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("radio-speakerVolume").is_some());
        click("section-Sound", cx);
        // The list at the side leaves the search.
        search("volume", cx);
        click("jump-General", cx);
        assert!(cx.debug_bounds("section-General").is_some());
        assert!(field.read_with(cx, |field, _| field.value().is_empty()));

        // The table of global functions is there, though the card has none.
        page.update_in(cx, |page, window, cx| {
            let titles = page.titles();
            let place = titles.iter().position(|(_, t)| *t == "Global functions");
            page.jump(place.unwrap(), window, cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("global-function-1").is_some());
        let now = std::fs::read(card.folder.join("RADIO/radio.yml")).unwrap();
        assert_eq!(now, on_card, "nothing is written to the card");
    }

    /// Whatever the person can press on this screen has to be in the window.
    #[gpui::test]
    async fn the_buttons_of_models_stay_in_reach(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_model("model2.yml", "A name of 15 ch");
        let (main, cx) = open(&card, cx);
        change_labels(
            &main,
            CardChange::Label("model2.yml".into(), "Planes".into(), true),
            cx,
        );
        show(&main, Screen::Models, cx);
        main.update(cx, |main, cx| {
            main.simulator_shown = true;
            cx.notify();
        });
        cx.simulate_resize(gpui::size(px(1280.), px(800.)));
        cx.run_until_parked();
        let panel = cx.debug_bounds("move-simulator").unwrap();
        for button in [
            "open-model2.yml",
            "labels-model2.yml",
            "delete-model1.yml",
            "delete-model2.yml",
        ] {
            let bounds = cx.debug_bounds(button).expect(button);
            assert!(
                bounds.right() <= px(1280. - 380.),
                "{button} {bounds:?} {panel:?}"
            );
        }
    }

    #[gpui::test]
    async fn labels_of_the_open_model_are_saved_first(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Setup, cx);
        type_in("field-New label", "Planes", cx);
        click("add-New label", cx);
        let labels = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| document.model().labels())
        };
        assert_eq!(labels(cx), ["Planes"]);
        click("tick-Planes", cx);
        assert_eq!(labels(cx), [""; 0]);
        cx.dispatch_action(crate::app::Undo);
        cx.run_until_parked();
        assert_eq!(labels(cx), ["Planes"]);

        let rename = |old: &str, new: &str| CardChange::RenameLabel(old.into(), new.into());
        change_labels(&main, rename("Planes", "Wings"), cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(labels(cx), ["Planes"]);
        change_labels(&main, rename("Planes", "Wings"), cx);
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        assert_eq!(labels(cx), ["Wings"]);
        assert!(card.read().contains("Wings"));
        document(&main, cx).read_with(cx, |document, _| {
            assert_eq!(document.card_labels(), ["Wings"]);
        });

        // Without saving, the other edits are gone and the label is renamed.
        set_first_weight(&main, 40, cx);
        change_labels(&main, rename("Wings", "Gliders"), cx);
        cx.simulate_prompt_answer("Don't save");
        cx.run_until_parked();
        assert_eq!(labels(cx), ["Gliders"]);
        assert_eq!(weights(&main, cx)[0], "100%");
        document(&main, cx).read_with(cx, |document, _| {
            assert!(!document.model().has_changes());
        });
    }

    #[gpui::test]
    async fn the_radios_changes_do_not_bring_back_an_old_label(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.write(
            &card
                .read()
                .replace("\"Glider\"", "\"Glider\"\n   labels: \"Old\""),
        );
        let (main, cx) = open(&card, cx);
        let sent = document(&main, cx).read_with(cx, |document, _| document.model().clone());
        simulator(&main, cx).update(cx, |panel, _| panel.prepare(&card.folder, &sent));
        change_labels(
            &main,
            CardChange::RenameLabel("Old".into(), "New".into()),
            cx,
        );
        let mut on_radio = sent;
        let step = SetupEdit::TrimStep(TrimStep::Coarse);
        on_radio.edit_setup(step, &T15).unwrap();
        let changes = RadioChanges {
            model: Box::new(on_radio),
            parts: vec![Part::Setup],
        };
        use_radio_changes(&main, changes, cx);
        document(&main, cx).read_with(cx, |document, _| {
            let setup = &document.described().setup;
            assert_eq!(setup.labels, ["New"]);
            assert_eq!(setup.trim_step, Some(TrimStep::Coarse));
        });
    }

    #[gpui::test]
    async fn keeps_a_list_of_transmitters(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        let list = place.join("transmitters.txt");
        cx.update(|cx| {
            cx.set_global(Places::in_folder(&place));
        });
        let card = TestCard::new();
        let t15 = Some("t15".to_owned());
        let mk3 = Some("tx16smk3".to_owned());
        transmitters::opened(&list, &card.folder, t15, None).unwrap();
        transmitters::opened(&list, &card.folder, mk3, None).unwrap();
        let gone = place.join("gone");
        transmitters::opened(&list, &gone, None, None).unwrap();
        let (main, cx) = start(cx);
        cx.run_until_parked();
        let labels = |cx: &mut VisualTestContext| {
            main.read_with(cx, |main, _| {
                let all = main.transmitters.iter();
                all.map(|entry| entry.transmitter.label())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(labels(cx), ["gone", "RadioMaster TX16S MK3", "Jumper T15"]);

        // Give one a name, and take one out, as the app's settings do.
        let change = |place: usize, name: Option<&str>, cx: &mut VisualTestContext| {
            let old = transmitters::read(&list).swap_remove(place);
            let new = name.map(|name| Transmitter {
                name: name.to_owned(),
                ..old.clone()
            });
            transmitters::change(&list, &old, new).unwrap();
            cx.update(|_, cx| cx.set_global(transmitters::Changed));
            cx.run_until_parked();
        };
        change(2, Some("Glider radio"), cx);
        assert_eq!(
            labels(cx),
            ["gone", "RadioMaster TX16S MK3", "Glider radio"]
        );
        change(0, None, cx);
        assert_eq!(labels(cx), ["RadioMaster TX16S MK3", "Glider radio"]);

        // The MK3's folder has the T15's card now. The T15 is what opens.
        click("transmitter-0", cx);
        assert_eq!(labels(cx), ["Glider radio", "RadioMaster TX16S MK3"]);
        main.read_with(cx, |main, cx| {
            assert_eq!(main.open_transmitter(cx).unwrap().name, "Glider radio");
            let other = Found::OtherRadio("Jumper T15".into());
            assert_eq!(main.transmitters[1].found, other);
        });
        let notifications = cx.update(|window, cx| window.notifications(cx).len());
        assert_eq!(notifications, 1);

        // One that isn't there says so, and leaves the open card as it is.
        cx.update(|window, cx| main.update(cx, |main, cx| main.open_card(gone, window, cx)));
        cx.run_until_parked();
        main.read_with(cx, |main, _| {
            assert!(main.error.as_ref().unwrap().contains("isn't there"));
            assert!(main.open.is_some());
            assert_eq!(main.transmitters.len(), 2);
        });
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn asks_which_values_a_new_radio_gets(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        let list = Places::in_folder(&place).transmitters;
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        card.change_radio(
            "stickMode: 1",
            "stickMode: 1\ntemplateSetup: 0\ninternalModule: TYPE_CROSSFIRE",
        );
        let settings = Card::open(&card.folder).unwrap().radio_settings().unwrap();
        let on_card = NewCard::on_card(&settings).unwrap();
        let profile = Transmitter {
            name: "New toy".into(),
            defaults: Some(NewCard {
                stick_mode: 3,
                channel_order: 17,
                internal_module: None,
            }),
            asks: transmitters::Asks::Yes,
            ..Transmitter::new(Some("t15".into()), PathBuf::new())
        };
        transmitters::add(&list, &profile).unwrap();
        let own = || transmitters::read(&list).swap_remove(0);

        let (main, cx) = open(&card, cx);
        assert!(has_dialog(cx));
        assert_eq!(own().folder, card.folder);
        click("decide-later", cx);
        assert!(!has_dialog(cx));
        assert_eq!(own().defaults, profile.defaults);
        let reopen = |cx: &mut VisualTestContext| {
            let folder = card.folder.clone();
            main.update_in(cx, |main, window, cx| main.open_card(folder, window, cx));
            cx.run_until_parked();
        };
        reopen(cx);
        assert!(!has_dialog(cx));

        // It asks again after the radio changed one of them.
        card.change_radio("stickMode: 1", "stickMode: 0");
        reopen(cx);
        assert!(has_dialog(cx));
        click("radio-Channel order", cx);
        click("use-values", cx);
        assert!(!has_dialog(cx));
        let defaults = own().defaults.unwrap();
        assert_eq!(defaults.internal_module, on_card.internal_module);
        assert_eq!(defaults.channel_order, on_card.channel_order);
        assert_eq!(defaults.stick_mode, 3);
        // The card gets it once the person saves the radio's settings.
        main.read_with(cx, |main, cx| {
            assert!(main.screen == Screen::Settings);
            let radio = main.open.as_ref().unwrap().radio.read(cx);
            assert_eq!(radio.settings().stick_mode(), Some(3));
            assert_eq!(radio.file().changes().len(), 1);
            assert_eq!(radio.on_card().settings().stick_mode(), Some(0));
        });
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn a_new_transmitter_needs_the_radios_simulator(cx: &mut TestAppContext) {
        let (main, cx) = start(cx);
        cx.run_until_parked();
        click("new-transmitter", cx);
        assert!(has_dialog(cx));
        assert!(cx.debug_bounds("download-for-new").is_some());
        type_in("new-name", "Glider radio", cx);
        // This does nothing without the simulator.
        click("make-new", cx);
        assert!(has_dialog(cx));
        main.read_with(cx, |main, _| {
            assert!(main.error.is_none());
            assert!(main.open.is_none());
        });
    }

    /// A main window with a card, and with packs in a place of its own.
    fn open_with_packs<'a>(
        card: &TestCard,
        place: &Path,
        cx: &'a mut TestAppContext,
    ) -> (Entity<MainWindow>, &'a mut VisualTestContext) {
        let place = place.to_owned();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let (main, cx) = open(card, cx);
        // The page is long.
        cx.simulate_resize(gpui::size(px(1280.), px(2000.)));
        cx.run_until_parked();
        (main, cx)
    }

    #[gpui::test]
    async fn puts_packs_on_a_card(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let place = crate::session::tests::own_folder();
        let packs = place.join("packs");
        seed(
            &packs,
            "card",
            "c480x320",
            &[
                ("SCRIPTS/new.lua", "new"),
                ("SCRIPTS/mine.lua", "theirs"),
                ("edgetx.sdcard.version", "3.1.0"),
            ],
        );
        seed(
            &packs,
            "voice",
            "en_gb-made-up",
            &[("SOUNDS/en/SYSTEM/hello.wav", "hello")],
        );
        seed(&packs, "voice", "de-made-up", &[("SOUNDS/de/x.wav", "x")]);
        let on_card = |path: &str| std::fs::read_to_string(card.folder.join(path)).ok();
        std::fs::create_dir_all(card.folder.join("SCRIPTS")).unwrap();
        std::fs::write(card.folder.join("SCRIPTS/mine.lua"), "mine").unwrap();
        let settings = on_card("RADIO/radio.yml");
        let model = card.read();

        let (main, cx) = open_with_packs(&card, &place, cx);
        click("screen-SD card", cx);
        click("compare", cx);
        assert!(cx.debug_bounds("plan").is_some());
        // Looking changes nothing.
        assert_eq!(on_card("SCRIPTS/new.lua"), None);
        click("write-packs", cx);
        assert!(cx.debug_bounds("plan").is_none());
        assert_eq!(on_card("SCRIPTS/new.lua").as_deref(), Some("new"));
        assert_eq!(on_card("SCRIPTS/mine.lua").as_deref(), Some("mine"));
        let hello = on_card("SOUNDS/en/SYSTEM/hello.wav");
        assert_eq!(hello.as_deref(), Some("hello"));
        // The radio doesn't speak German.
        assert_eq!(on_card("SOUNDS/de/x.wav"), None);

        // Now with the file that differs. The person's stays on the computer.
        click("compare", cx);
        click("write-packs", cx);
        assert_eq!(on_card("SCRIPTS/mine.lua").as_deref(), Some("mine"));
        click("replace-all", cx);
        click("write-packs", cx);
        assert_eq!(on_card("SCRIPTS/mine.lua").as_deref(), Some("theirs"));
        let backups = cx.update(|_, cx| CardBackups::of_card(&card.folder, cx));
        let backups = std::fs::read_dir(backups.files()).unwrap();
        let backups: Vec<_> = backups.map(|entry| entry.unwrap().path()).collect();
        assert_eq!(backups.len(), 1);
        let kept = std::fs::read_to_string(backups[0].join("SCRIPTS/mine.lua"));
        assert_eq!(kept.unwrap(), "mine");
        assert_eq!(on_card("RADIO/radio.yml"), settings);
        assert_eq!(card.read(), model);
        main.read_with(cx, |main, cx| assert!(!main.has_changes(cx)));

        // Packs can go from the computer. The card keeps its files.
        click("remove-pack-0", cx);
        main.read_with(cx, |main, cx| {
            assert_eq!(main.packs.read(cx).stored.len(), 2);
        });
        assert_eq!(on_card("SCRIPTS/new.lua").as_deref(), Some("new"));
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn shows_what_edgetx_offers(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let place = crate::session::tests::own_folder();
        seed_lists(&place.join("packs"));
        let (main, cx) = open_with_packs(&card, &place, cx);
        click("screen-SD card", cx);
        // It only asks when the person wants to know.
        assert!(cx.debug_bounds("download-card").is_none());
        click("look", cx);
        assert!(cx.debug_bounds("download-card").is_some());
        assert!(cx.debug_bounds("download-voice").is_some());
        main.read_with(cx, |main, cx| {
            let packs = main.packs.read(cx);
            assert_eq!(packs.error, None);
            let offers = packs.offers.as_ref().unwrap();
            let fitting = offers.cards.fitting(offers.firmware.as_deref());
            assert_eq!(fitting.unwrap().tag, "v3.1.0");
            let about = offers.voices[0].description.as_deref();
            assert_eq!(about, Some("Made-up voice"));
        });
        let _ = std::fs::remove_dir_all(place);
    }

    #[gpui::test]
    async fn an_interrupted_change_comes_first(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let place = crate::session::tests::own_folder();
        let work = card.folder.join(".tx-workshop");
        std::fs::create_dir_all(&work).unwrap();
        let (main, cx) = open_with_packs(&card, &place, cx);
        main.read_with(cx, |main, _| assert_eq!(main.screen, Screen::Card));
        assert!(cx.debug_bounds("compare").is_none());
        click("recover", cx);
        assert!(!work.exists());
        assert!(cx.debug_bounds("compare").is_some());
        let _ = std::fs::remove_dir_all(place);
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
                main.keep_theirs(&on_disk, &[Part::Mixes], Next::Stay, window, cx);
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

    fn show(main: &Entity<MainWindow>, screen: Screen, cx: &mut VisualTestContext) {
        main.update(cx, |main, cx| {
            main.screen = screen;
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn click(selector: &'static str, cx: &mut VisualTestContext) {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    }

    /// Types in the field with the keyboard, in place of what it has.
    fn type_in(selector: &'static str, text: &str, cx: &mut VisualTestContext) {
        click(selector, cx);
        let all = if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        };
        cx.simulate_keystrokes(all);
        cx.simulate_input(text);
        cx.run_until_parked();
    }

    fn save(cx: &mut VisualTestContext) {
        cx.dispatch_action(crate::app::Save);
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn edits_and_saves_an_input(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Inputs, cx);
        click("input-line-0", cx);
        type_in("field-Weight", "45", cx);
        type_in("field-Input's name", "Bank", cx);
        type_in("field-Name", "Slow", cx);
        document(&main, cx).read_with(cx, |document, _| {
            let row = &document.inputs()[0];
            assert_eq!(row.weight, "45%");
            assert_eq!(row.line.name, "Slow");
            assert_eq!(document.model().input_name(0), "Bank");
            // The mix table goes by the new name at once.
            assert_eq!(document.lines()[0].source_name.as_deref(), Some("Bank"));
        });
        save(cx);
        let saved = card.model();
        assert_eq!(saved.input_name(0), "Bank");
        assert_eq!(saved.input_lines()[0].weight, Amount::Percent(45));

        // Each field that was typed in is one step.
        for _ in 0..3 {
            cx.dispatch_action(crate::app::Undo);
        }
        cx.run_until_parked();
        document(&main, cx).read_with(cx, |document, _| {
            assert!(!document.can_undo());
            assert_eq!(document.inputs()[0].weight, "0%");
            assert_eq!(document.model().input_name(0), "Roll");
        });
    }

    /// The narrowest that these windows are likely to be.
    #[gpui::test]
    async fn the_forms_fit_next_to_the_simulator(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        simulator(&main, cx);
        cx.simulate_resize(gpui::size(px(1000.), px(900.)));
        for (screen, first, fields) in [
            (
                Screen::Inputs,
                "input-line-0",
                &["field-Weight", "field-Offset", "field-Curve", "field-Name"][..],
            ),
            (
                Screen::Outputs,
                "output-0",
                &["field-Min", "field-Max", "field-Subtrim", "field-Centre"][..],
            ),
            (
                Screen::FlightModes,
                "flight-mode-0",
                &["field-Fade out", "choice-Trim Ail"][..],
            ),
            (
                Screen::GlobalVariables,
                "variable-0",
                &["field-Highest", "choice-FM8"][..],
            ),
        ] {
            show(&main, screen, cx);
            click(first, cx);
            let table = cx.debug_bounds(first).unwrap();
            for field in fields {
                let place = cx.debug_bounds(field).expect(field);
                assert!(
                    place.left() >= table.left() && place.right() <= table.right(),
                    "{field} doesn't fit: {place:?} in {table:?}"
                );
            }
        }
    }

    #[gpui::test]
    async fn the_simulator_can_have_its_own_window(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        cx.simulate_resize(gpui::size(px(1280.), px(800.)));
        let panel = simulator(&main, cx);
        cx.run_until_parked();
        let own_window = |cx: &mut VisualTestContext| {
            assert_eq!(cx.windows().len(), 2);
            assert!(panel.read_with(cx, |panel, _| panel.has_own_window));
            let own_window = main.read_with(cx, |main, _| main.simulator_window);
            VisualTestContext::from_window(own_window.unwrap().into(), cx)
        };
        let is_back = |cx: &mut VisualTestContext| {
            assert_eq!(cx.windows().len(), 1);
            assert!(!panel.read_with(cx, |panel, _| panel.has_own_window));
            assert!(main.read_with(cx, |main, _| main.simulator_window.is_none()));
            assert!(cx.debug_bounds("move-simulator").is_some());
        };

        click("move-simulator", cx);
        let mut other = own_window(cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("move-simulator").is_none());
        // Closing the window puts the panel back.
        assert!(other.simulate_close());
        other.update(|window, _| window.remove_window());
        cx.run_until_parked();
        is_back(cx);

        // So does its button.
        click("move-simulator", cx);
        let mut other = own_window(cx);
        other.simulate_resize(gpui::size(px(500.), px(700.)));
        click("move-simulator", &mut other);
        cx.run_until_parked();
        is_back(cx);

        // The app's shortcuts work in both windows.
        click("move-simulator", cx);
        let mut other = own_window(cx);
        set_first_weight(&main, 33, cx);
        other.dispatch_action(crate::app::Undo);
        cx.run_until_parked();
        assert_ne!(weights(&main, cx)[0], "33%");
    }

    #[gpui::test]
    async fn quitting_asks_about_the_splash_screen(cx: &mut TestAppContext) {
        let (main, cx) = start(cx);
        // Only with a transmitter that has one to change.
        let mut show = |board: &str| {
            main.update(cx, |main, cx| {
                let folder = PathBuf::from("/nowhere");
                main.transmitters = vec![transmitters::Entry {
                    transmitter: Transmitter::new(Some(board.to_owned()), folder),
                    found: Found::Nothing,
                }];
                cx.notify();
            });
            cx.run_until_parked();
            cx.debug_bounds("splash-screen").is_some()
        };
        assert!(!show("t15"));
        assert!(show("gx12"));
        cx.update(|_, cx| cx.defer(splash_window::open));
        cx.run_until_parked();
        let splash = cx.update(|_, cx| window_with::<splash_window::SplashWindow>(cx));
        let splash = splash.expect("its window");
        let folder = crate::session::tests::own_folder();
        let file = folder.join("some.bin");
        std::fs::write(&file, crate::splash_files::tests::made_up_firmware()).unwrap();
        splash
            .update(cx, |root, _, cx| {
                let view = root
                    .view()
                    .clone()
                    .downcast::<splash_window::SplashWindow>();
                view.unwrap()
                    .update(cx, |view, cx| view.read_firmware(file, cx));
            })
            .unwrap();
        cx.run_until_parked();
        let asks = |cx: &mut VisualTestContext| {
            let asks = cx.update(|_, cx| splash_window::asks_before_quitting(cx));
            cx.run_until_parked();
            asks
        };
        assert!(!asks(cx));
        splash
            .update(cx, |root, _, cx| {
                let view = root
                    .view()
                    .clone()
                    .downcast::<splash_window::SplashWindow>();
                view.unwrap().update(cx, |view, cx| view.invert(cx));
            })
            .unwrap();
        assert!(asks(cx));
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert!(asks(cx));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui::test]
    async fn only_closing_the_main_window_quits(cx: &mut TestAppContext) {
        struct Quits(usize);
        impl gpui::Global for Quits {}

        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        cx.update(|_, cx| {
            cx.set_global(Quits(0));
            crate::app::when_main_window_closes(cx, |cx| cx.global_mut::<Quits>().0 += 1);
        });
        let quits = |cx: &mut VisualTestContext| cx.cx.read(|cx| cx.global::<Quits>().0);
        cx.simulate_resize(gpui::size(px(1280.), px(800.)));
        simulator(&main, cx);
        cx.run_until_parked();
        click("move-simulator", cx);
        let own_window = cx.windows()[1];
        let mut other = VisualTestContext::from_window(own_window, cx);
        other.simulate_resize(gpui::size(px(500.), px(700.)));
        click("move-simulator", &mut other);
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
        assert_eq!(quits(cx), 0);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        assert_eq!(quits(cx), 1);
    }

    /// Chooses the first item of a list that has this text in it.
    fn choose(selector: &'static str, text: &str, cx: &mut VisualTestContext) {
        let bounds = cx.debug_bounds(selector).expect(selector);
        let list = gpui::point(bounds.left() + px(20.), bounds.center().y);
        cx.simulate_click(list, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_input(text);
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn a_name_takes_only_what_the_radio_can_have(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        cx.simulate_resize(gpui::size(px(1200.), px(900.)));
        let paste = if cfg!(target_os = "macos") {
            "cmd-v"
        } else {
            "ctrl-v"
        };
        let name = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| {
                document.model().flight_modes()[1].name.clone()
            })
        };
        click("screen-Flight modes", cx);
        click("flight-mode-1", cx);
        type_in("field-Name", "", cx);
        for letter in "Länding gear down".chars() {
            cx.simulate_input(&letter.to_string());
        }
        assert_eq!(name(cx), "Lnding gea");
        cx.simulate_keystrokes("backspace backspace backspace");
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Höhe 12".into()));
        cx.simulate_keystrokes(paste);
        assert_eq!(name(cx), "Lnding Hhe");
        // In place of what is selected.
        type_in("field-Name", "Up", cx);
        cx.simulate_keystrokes(paste);
        assert_eq!(name(cx), "UpHhe 12");

        // The same in the other kind of form.
        show(&main, Screen::Outputs, cx);
        click("output-1", cx);
        type_in("field-Name", "", cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Aileron left".into()));
        cx.simulate_keystrokes(paste);
        let output = document(&main, cx)
            .read_with(cx, |document, _| document.model().outputs()[1].name.clone());
        assert_eq!(output, "Ailero");
    }

    #[gpui::test]
    async fn adds_copies_and_deletes_sensors(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let original = card.read();
        card.write(&format!("{original}{}", telemetry::TEST_SENSORS));
        let (_, cx) = open(&card, cx);
        cx.simulate_resize(gpui::size(px(1200.), px(900.)));
        click("screen-Telemetry", cx);
        click("telemetry-1", cx);
        type_in("field-Offset", "1.5", cx);

        // The form of the new one opens, and so does that of the copy.
        click("add-entry", cx);
        type_in("field-Name", "Total", cx);
        choose("choice-Formula", "average", cx);
        choose("choice-Source 1", "Volt", cx);
        click("action-Duplicate", cx);
        type_in("field-Name", "Two", cx);
        click("telemetry-2", cx);
        click("action-Delete sensor", cx);
        assert!(cx.debug_bounds("telemetry-2").is_none());
        assert!(cx.debug_bounds("action-Delete sensor").is_none());

        click("telemetry-101", cx);
        type_in("field-Low alarm", "60", cx);
        save(cx);

        let saved = card.model();
        let names: Vec<_> = (saved.sensors().into_iter())
            .map(|sensor| (sensor.number, sensor.name))
            .collect();
        let expected = [
            (1, "Volt"),
            (3, "Watt"),
            (4, "GPS"),
            (5, "Tota"),
            (6, "Two"),
        ];
        assert_eq!(names, expected.map(|(number, name)| (number, name.into())));
        let sensors = saved.sensors();
        assert!(matches!(
            sensors[0].kind,
            tx_workshop_model::SensorKind::Received { offset: 15, .. }
        ));
        assert_eq!(sensors[3].kind, sensors[4].kind);
        assert_eq!(saved.telemetry().low_alarm, 60);
        assert!(card.read().starts_with(&original));
    }

    #[gpui::test]
    async fn edits_and_saves_the_logic(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let original = card.read();
        let (main, cx) = open(&card, cx);
        cx.simulate_resize(gpui::size(px(1200.), px(900.)));

        click("screen-Flight modes", cx);
        click("flight-mode-1", cx);
        type_in("field-Name", "Land", cx);
        type_in("field-Fade in", "1.5", cx);

        click("screen-Global variables", cx);
        click("variable-0", cx);
        type_in("field-Highest", "50", cx);
        type_in("field-Value in FM0", "40", cx);

        click("screen-Logical switches", cx);
        click("logical-switch-1", cx);
        choose("choice-Function", "a>x", cx);
        type_in("field-Number", "35", cx);
        type_in("field-Delay", "0.5", cx);

        click("screen-Special functions", cx);
        click("special-function-1", cx);
        choose("choice-Function", "override", cx);
        choose("choice-Switch", "L01", cx);
        type_in("field-Value", "-60", cx);
        save(cx);

        let saved = card.model();
        assert_eq!(saved.flight_modes()[1].name, "Land");
        assert_eq!(saved.flight_modes()[1].fade_in, 15);
        let variable = &saved.global_variables(&tx_workshop_model::T15)[0];
        assert_eq!(variable.max, 50);
        assert_eq!(variable.values[0], tx_workshop_model::GlobalValue::Own(40));
        document(&main, cx).read_with(cx, |document, _| {
            let model = document.described();
            let logical = describe::logical_switches::summary(&model.logical_switches[0], model);
            assert_eq!(logical, "a>x: --- is above 35%, delay 0.5 s");
            let special = describe::special_functions::summary(&model.special_functions[0], model);
            assert_eq!(special, "Override: CH1 with -60%, when L01");
        });
        assert!(!main.read_with(cx, |main, cx| main.has_changes(cx)));
        assert!(card.read().starts_with(original.trim_end()));

        // A value that isn't valid keeps everything from being saved.
        type_in("field-Value", "101", cx);
        click("screen-Mixes", cx);
        set_first_weight(&main, 80, cx);
        let before = card.read();
        save(cx);
        assert_eq!(card.read(), before);
        let screen = main.read_with(cx, |main, _| main.screen);
        assert_eq!(screen, Screen::SpecialFunctions);
    }

    #[gpui::test]
    async fn a_preview_plays_until_it_is_over_or_out_of_sight(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let folder = card.folder.join("SOUNDS/en");
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["hello.wav", "bye.wav"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let (_, cx) = open(&card, cx);
        cx.simulate_resize(gpui::size(px(1200.), px(900.)));
        let previews = cx.update(|_, cx| Previews::of_app(cx).unwrap());
        let owner = |cx: &mut VisualTestContext| previews.read_with(cx, |all, _| all.owner());
        let wait = |cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_millis(250));
            cx.run_until_parked();
        };
        let set = |status, cx: &mut VisualTestContext| {
            previews.read_with(cx, |all, _| *all.status.borrow_mut() = status);
        };

        click("screen-Special functions", cx);
        click("special-function-1", cx);
        choose("choice-Function", "play track", cx);
        // There is no file yet.
        click("preview", cx);
        assert!(owner(cx).is_none());
        choose("choice-File", "hello", cx);
        click("preview", cx);
        wait(cx);
        assert!(owner(cx).is_some());
        // The same button stops it.
        click("preview", cx);
        assert!(owner(cx).is_none());

        // Another file isn't what is playing.
        click("preview", cx);
        choose("choice-File", "bye", cx);
        assert!(owner(cx).is_none());

        click("preview", cx);
        wait(cx);
        set(PreviewStatus::Finished, cx);
        wait(cx);
        assert!(owner(cx).is_none());

        set(PreviewStatus::BadTrack(TrackProblem::Empty), cx);
        click("preview", cx);
        wait(cx);
        let form = owner(cx).unwrap();
        previews.read_with(cx, |all, _| {
            assert!(!all.is_playing(form));
            assert_eq!(all.problem(form).unwrap(), "This file has no sound in it.");
        });

        // A sound of the radio needs no file.
        set(PreviewStatus::Playing, cx);
        choose("choice-Function", "play sound", cx);
        click("preview", cx);
        wait(cx);
        assert!(owner(cx).is_some());
        click("screen-Mixes", cx);
        assert!(owner(cx).is_none());
    }

    #[gpui::test]
    async fn model_setup_is_one_page(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        cx.simulate_resize(gpui::size(px(1200.), px(700.)));
        click("screen-Model setup", cx);
        // The name is ready to change, and the rest is folded.
        type_in("field-Name", "Glider", cx);
        assert!(cx.debug_bounds("choice-Trim step").is_none());
        click("section-Name and labels", cx);
        assert!(cx.debug_bounds("field-Name").is_none());
        click("section-Trims", cx);
        assert!(cx.debug_bounds("choice-Trim step").is_some());

        // The list at the side opens a section and brings it to the top.
        click("jump-Timers", cx);
        let timers = cx.debug_bounds("section-Timers").unwrap();
        let top = cx.debug_bounds("section-Trims").unwrap().top();
        assert!(timers.top() < px(120.) && top > timers.top(), "{timers:?}");
        click("timer-1", cx);
        type_in("field-Start", "nonsense", cx);

        // Saving shows the field that isn't valid, also in a folded section.
        click("section-Timers", cx);
        assert!(cx.debug_bounds("field-Start").is_none());
        click("screen-Mixes", cx);
        save(cx);
        assert_eq!(main.read_with(cx, |main, _| main.screen), Screen::Setup);
        assert!(cx.debug_bounds("field-Start").is_some());

        // The list scrolls to the sections that come up below the last screens.
        click("screen-Mixes", cx);
        click("screen-Radio settings", cx);
        click("jump-General", cx);
        assert!(cx.debug_bounds("section-General").is_some());
    }

    #[gpui::test]
    async fn edits_and_saves_curves(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let original = card.read();
        let (main, cx) = open(&card, cx);
        cx.simulate_resize(gpui::size(px(1200.), px(900.)));

        click("screen-Curves", cx);
        click("curve-1", cx);
        type_in("field-Name", "Exp", cx);
        // A short list has no field to search in.
        let list = cx.debug_bounds("choice-Type").unwrap().center();
        cx.simulate_click(list, Modifiers::none());
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        type_in("field-Y1", "-80", cx);

        // Drag the middle point, further than the drawing goes.
        let drawing = cx.debug_bounds("drawing").unwrap();
        let start = drawing.center();
        let quarter = drawing.size.width / 8.;
        let end = gpui::point(start.x + quarter, drawing.top() - px(30.));
        let none = Modifiers::none();
        let left = gpui::MouseButton::Left;
        cx.simulate_mouse_down(start, left, none);
        cx.simulate_mouse_move(end, left, none);
        cx.simulate_mouse_up(end, left, none);
        cx.simulate_mouse_move(start, None, none);
        cx.run_until_parked();
        let curve = |main: &Entity<MainWindow>, cx: &mut VisualTestContext| {
            let document = document(main, cx);
            document.read_with(cx, |document, _| document.described().curves[0].clone())
        };
        let dragged = curve(&main, cx);
        assert_eq!(dragged.heights, [-80, 0, 100, 0, 0]);
        let across = dragged.positions.unwrap()[2];
        assert!((20..=30).contains(&across), "{across}");

        // The fields follow, and typing in one starts from there.
        type_in("field-Y3", "90", cx);
        document(&main, cx).update(cx, |document, _| document.undo());
        assert_eq!(curve(&main, cx).heights[2], 100);
        // The whole drag is one step.
        document(&main, cx).update(cx, |document, _| document.undo());
        assert_eq!(curve(&main, cx).heights[2], 0);
        document(&main, cx).update(cx, |document, _| document.redo());

        let id = document(&main, cx).read_with(cx, |document, _| {
            assert!(document.lines()[0].mix.curve.is_none());
            document.lines()[0].mix.id
        });
        document(&main, cx).update(cx, |document, cx| {
            let edit = MixEdit::Curve(tx_workshop_model::Curve::Custom(1));
            document.edit(|model| model.edit_mix(id, edit)).unwrap();
            cx.notify();
        });
        save(cx);
        assert_eq!(card.model().custom_curves()[0].heights[..3], [-80, 0, 100]);
        document(&main, cx).read_with(cx, |document, _| {
            let summary = crate::describe::summary(&document.lines()[0]);
            assert!(summary.contains("Curve CV1 Exp"), "{summary}");
        });
        assert_eq!(card.read().lines().next(), original.lines().next());
    }

    #[gpui::test]
    async fn edits_and_saves_an_output(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let original = card.read();
        let (main, cx) = open(&card, cx);
        show(&main, Screen::Outputs, cx);
        click("output-1", cx);
        type_in("field-Max", "82.5", cx);
        type_in("field-Name", "Flap", cx);
        save(cx);
        let output = card.model().outputs()[1].clone();
        assert_eq!(output.max, Limit::Tenths(825));
        assert_eq!(output.name, "Flap");
        document(&main, cx).read_with(cx, |document, _| {
            assert_eq!(document.channel_name(1).as_deref(), Some("Flap"));
            assert_eq!(document.channel_label(1), "CH2 Flap");
            assert_eq!(document.channel_label(0), "CH1");
        });
        assert!(card.read().starts_with(original.trim_end()));

        // A value that the radio wouldn't offer isn't saved, and is shown.
        type_in("field-Max", "120", cx);
        let max = |cx: &mut VisualTestContext| {
            document(&main, cx).read_with(cx, |document, _| document.outputs()[1].max.clone())
        };
        assert_eq!(max(cx), "82.5%");
        show(&main, Screen::Mixes, cx);
        set_first_weight(&main, 80, cx);
        let before = card.read();
        save(cx);
        assert_eq!(card.read(), before);
        assert_eq!(main.read_with(cx, |main, _| main.screen), Screen::Outputs);

        // It is fine once the model allows it.
        document(&main, cx).update(cx, |document, cx| {
            (document.edit(|model| model.set_extended_limits(true))).unwrap();
            cx.notify();
        });
        type_in("field-Max", "120", cx);
        save(cx);
        assert_eq!(card.model().outputs()[1].max, Limit::Tenths(1200));
    }

    #[gpui::test]
    async fn taking_the_cards_outputs_saves_the_mixes(cx: &mut TestAppContext) {
        let card = TestCard::new();
        let (main, cx) = open(&card, cx);
        set_first_weight(&main, 80, cx);
        document(&main, cx).update(cx, |document, cx| {
            let edit = OutputEdit::Reversed(true);
            document.edit(|model| model.edit_output(0, edit)).unwrap();
            cx.notify();
        });
        card.write(&format!(
            "{}limitData:\n   0:\n      max: -300\n",
            card.read()
        ));
        look_for_changes(&main, cx);
        let notice = main.read_with(cx, |main, _| main.notice.clone()).unwrap();
        assert!(notice.contains("The outputs on the card"), "{notice}");
        save(cx);
        assert!(has_dialog(cx));
        assert!(card.read().contains("weight: 100"));
        let on_disk = card.model();
        cx.update(|window, cx| {
            window.close_all_dialogs(cx);
            main.update(cx, |main, cx| {
                main.keep_theirs(&on_disk, &[Part::Outputs], Next::Stay, window, cx);
            });
        });
        cx.run_until_parked();
        let saved = card.model();
        assert_eq!(saved.mixes()[0].weight, Amount::Percent(80));
        assert_eq!(saved.outputs()[0].max, Limit::Tenths(700));
        assert!(!saved.outputs()[0].reversed);
        assert!(!has_dialog(cx));
    }

    fn open_path(main: &Entity<MainWindow>, path: &Path, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            main.update(cx, |main, cx| main.open_path(path.to_owned(), window, cx));
        });
        cx.run_until_parked();
    }

    fn has_unsaved(main: &Entity<MainWindow>, cx: &mut VisualTestContext) -> bool {
        main.read_with(cx, |main, cx| main.has_unsaved(cx))
    }

    #[gpui::test]
    async fn opens_edits_and_saves_etx_files(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        card.change_radio("stickMode: 1", "stickMode: 1\nspeakerVolume: 9");
        card.add_model("model2.yml", "Wing");
        std::fs::write(card.folder.join("MODELS/model3.yml"), "").unwrap();
        let first = card.read();
        let radio_file = std::fs::read(card.folder.join("RADIO/radio.yml")).unwrap();
        let (main, cx) = open(&card, cx);
        let known = |cx: &mut VisualTestContext| main.read_with(cx, |m, _| m.transmitters.len());
        assert_eq!(known(cx), 1);

        // From a card. That stays open, and what isn't saved isn't in the file.
        set_first_weight(&main, 35, cx);
        let chosen = place.join("My radio");
        let path = place.join("My radio.etx");
        cx.update(|window, cx| {
            main.update(cx, |main, cx| {
                main.ask_for_place(window, cx, |main, path, window, cx| {
                    main.export_card(path, window, cx);
                });
            });
        });
        cx.simulate_new_path_selection(|_| Some(chosen));
        cx.run_until_parked();
        assert!(path.is_file());
        assert!(main.read_with(cx, |main, _| main.etx().is_none() && !main.saving));
        assert_eq!(weights(&main, cx)[0], "35%");

        // Opening it asks about the card's changes, and it isn't a transmitter.
        open_path(&main, &path, cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Don't save");
        cx.run_until_parked();
        assert_eq!(known(cx), 1);
        assert_eq!(weights(&main, cx)[0], "100%");
        assert!(!has_unsaved(&main, cx));
        let name = main.read_with(cx, |main, _| main.etx().unwrap().name());
        assert_eq!(name, "My radio.etx");

        // Another model of the file opens without a question, and nothing is in
        // the file before it is saved.
        let before = std::fs::read(&path).unwrap();
        set_first_weight(&main, 60, cx);
        open_model(&main, "model2.yml", cx);
        assert!(!cx.has_pending_prompt());
        assert_eq!(open_file(&main, cx), "model2.yml");
        assert!(has_unsaved(&main, cx));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        set_first_weight(&main, 70, cx);
        main.update(cx, |main, cx| {
            main.open.as_ref().unwrap().radio.update(cx, |radio, cx| {
                let volume = tx_workshop_model::RadioValue::Number(12);
                radio.set(&["speakerVolume".to_owned()], &volume).unwrap();
                cx.notify();
            });
        });
        cx.run_until_parked();

        // Without a simulator, all of it is saved at once.
        save(cx);
        assert!(!has_unsaved(&main, cx));
        let saved = |path: &Path| {
            let file = EtxFile::open(path, &place.join("look")).unwrap();
            let folder = file.card().folder().to_owned();
            let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
            (
                read("MODELS/model1.yml"),
                read("MODELS/model2.yml"),
                read("RADIO/radio.yml"),
            )
        };
        let (one, two, radio) = saved(&path);
        assert!(one.contains("weight: 60"), "{one}");
        assert!(two.contains("weight: 70"), "{two}");
        assert!(radio.contains("speakerVolume: 12"), "{radio}");

        // Someone else's change to the file isn't lost by accident.
        std::fs::write(&path, &before).unwrap();
        set_first_weight(&main, 80, cx);
        save(cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(has_unsaved(&main, cx));
        save(cx);
        let other = place.join("Other.etx");
        cx.simulate_prompt_answer("Save under another name…");
        cx.run_until_parked();
        cx.simulate_new_path_selection(|_| Some(other.clone()));
        cx.run_until_parked();
        assert!(saved(&other).1.contains("weight: 80"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::write(&other, &before).unwrap();
        set_first_weight(&main, 90, cx);
        save(cx);
        cx.simulate_prompt_answer("Replace");
        cx.run_until_parked();
        assert!(saved(&other).1.contains("weight: 90"));
        assert!(!has_unsaved(&main, cx));

        // Going back to the card asks once for all of the file.
        set_first_weight(&main, 20, cx);
        open_model(&main, "model1.yml", cx);
        let folder = card.folder.clone();
        open_path(&main, &folder, cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt());
        assert!(main.read_with(cx, |main, _| main.etx().is_none()));
        assert!(saved(&other).1.contains("weight: 20"));
        assert_eq!(known(cx), 1);

        // The card never changed.
        assert_eq!(card.read(), first);
        let radio_now = std::fs::read(card.folder.join("RADIO/radio.yml")).unwrap();
        assert_eq!(radio_now, radio_file);
    }

    #[gpui::test]
    async fn writes_an_etx_file_to_a_card(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        card.add_model("model2.yml", "Wing");
        let path = place.join("My radio.etx");
        let mut file = EtxFile::of_card(
            &Card::open(&card.folder).unwrap(),
            &cx.update(|cx| cx.global::<Places>().etx.clone()),
        )
        .unwrap();
        file.save_as(&path).unwrap();
        drop(file);
        // The card goes its own way after that.
        card.change_radio("stickMode: 1", "stickMode: 2");
        card.add_model("model3.yml", "Ship");
        let read = |file: &str| std::fs::read_to_string(card.folder.join(file)).unwrap();
        let settings = read("RADIO/radio.yml");

        let (main, cx) = open(&card, cx);
        open_path(&main, &path, cx);
        assert!(cx.debug_bounds("screen-SD card").is_none());
        set_first_weight(&main, 35, cx);
        let page = main.read_with(cx, |main, _| {
            main.open.as_ref().unwrap().to_card.clone().unwrap()
        });
        let plan = |cx: &mut VisualTestContext| page.read_with(cx, |page, _| page.shown_plan());
        show(&main, Screen::ToCard, cx);

        // It is about the saved file.
        click("to-card-0", cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(plan(cx), None);
        click("to-card-0", cx);
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        assert!(!has_unsaved(&main, cx));
        // Nothing says that it is the very same radio, so that one keeps its settings.
        assert_eq!(plan(cx).as_deref(), Some("MODELS/model1.yml"));
        click("take-changes", cx);
        let both = "MODELS/model1.yml, RADIO/radio.yml";
        assert_eq!(plan(cx).as_deref(), Some(both));

        // Settings need a trial, and there is no simulator.
        page.update_in(cx, |page, window, cx| page.write(window, cx));
        cx.run_until_parked();
        assert!(!card.read().contains("weight: 35"));
        page.update(cx, |page, cx| {
            page.leave_settings_and_remove("model3.yml", cx)
        });
        cx.run_until_parked();
        let wanted = "MODELS/model1.yml, MODELS/model3.yml";
        assert_eq!(plan(cx).as_deref(), Some(wanted));

        // A change to the file makes it out of date.
        set_first_weight(&main, 40, cx);
        cx.update(|_, cx| page.update(cx, |_, cx| cx.emit(ToCardEvent::Write)));
        cx.run_until_parked();
        assert_eq!(plan(cx), None);
        assert!(!card.read().contains("weight: 35"));
        click("to-card-0", cx);
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        page.update(cx, |page, cx| {
            page.leave_settings_and_remove("model3.yml", cx)
        });
        cx.run_until_parked();
        assert_eq!(plan(cx).as_deref(), Some(wanted));
        cx.update(|_, cx| page.update(cx, |_, cx| cx.emit(ToCardEvent::Write)));
        cx.run_until_parked();
        assert_eq!(plan(cx), None);
        assert!(card.read().contains("weight: 40"));
        assert!(!card.folder.join("MODELS/model3.yml").exists());
        assert_eq!(read("RADIO/radio.yml"), settings);
        let backups = std::fs::read_dir(Places::in_folder(&place).backups)
            .unwrap()
            .count();
        assert_eq!(backups, 1);

        cx.update(|_, cx| {
            let folder = card.folder.clone();
            page.update(cx, |_, cx| cx.emit(ToCardEvent::Open(folder)));
        });
        cx.run_until_parked();
        assert!(main.read_with(cx, |main, _| main.etx().is_none()));
        assert_eq!(weights(&main, cx)[0], "40%");
    }

    #[gpui::test]
    async fn opens_an_etx_file_without_models(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        std::fs::write(card.folder.join("MODELS/labels.yml"), "Labels: {}\n").unwrap();
        std::fs::remove_file(card.folder.join("MODELS/model1.yml")).unwrap();
        card.change_radio("model1.yml", "model34.yml");
        let path = place.join("Empty.etx");
        let from = Card::open(&card.folder).unwrap();
        let mut file = EtxFile::of_card(&from, &place.join("made")).unwrap();
        file.save_as(&path).unwrap();

        for is_etx in [true, false] {
            let (main, cx) = start(cx);
            open_path(&main, if is_etx { &path } else { &card.folder }, cx);
            assert_eq!(main.read_with(cx, |main, _| main.error.clone()), None);
            // Every screen can be shown, and so can the radio's report.
            for (screen, _) in SCREENS.iter().flat_map(|(_, all)| all.iter()) {
                let selector: &'static str = format!("screen-{screen}").leak();
                if cx.debug_bounds(selector).is_some() {
                    click(selector, cx);
                }
            }
            main.update_in(cx, |main, window, cx| {
                main.show_screen(Screen::Settings, window, cx);
                main.show_screen(Screen::Compare, window, cx);
            });
            cx.run_until_parked();
            click("close-tool", cx);
            assert!(cx.debug_bounds("close-tool").is_none());
            assert_eq!(main.read_with(cx, |main, _| main.screen), Screen::Settings);
            main.read_with(cx, |main, cx| {
                assert!(main.make_report(Subject::Model, cx).is_none());
                assert!(main.make_report(Subject::Radio, cx).is_some());
                let open = main.open.as_ref().unwrap();
                assert_eq!(open.file(cx), None);
                let error = open.model.as_ref().err().unwrap();
                let place = place.display().to_string();
                assert!(!is_etx || !error.contains(&place), "{error}");
            });
            show(&main, Screen::Mixes, cx);
            assert!(cx.debug_bounds("without-model").is_some());
            assert!(cx.debug_bounds("select-open").is_none());

            click("make-first-model", cx);
            type_in("model-name", "Jet", cx);
            click("make-model", cx);
            assert_eq!(open_file(&main, cx), "model1.yml");
            assert!(cx.debug_bounds("without-model").is_none());
            // The radio's settings still name the other one.
            click("select-open", cx);
            cx.simulate_prompt_answer("Change");
            cx.run_until_parked();
            assert!(cx.debug_bounds("select-open").is_none());
            let next = main.read_with(cx, |main, cx| {
                let radio = main.open.as_ref().unwrap().radio.read(cx);
                radio.settings().selected_model().map(str::to_owned)
            });
            assert_eq!(next.as_deref(), Some("model1.yml"));
        }
        std::fs::remove_dir_all(place).unwrap();
    }

    #[gpui::test]
    async fn shows_another_model_if_the_selected_one_is_missing(cx: &mut TestAppContext) {
        let card = TestCard::new();
        card.add_model("model2.yml", "Wing");
        std::fs::remove_file(card.folder.join("MODELS/model1.yml")).unwrap();
        let (main, cx) = open(&card, cx);
        assert_eq!(open_file(&main, cx), "model2.yml");
        assert!(cx.debug_bounds("select-open").is_some());
        // The card gets it back.
        card.write(&card.model_text("Glider"));
        main.update_in(cx, |main, window, cx| main.look_for_changes(window, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("select-open").is_none());
        assert_eq!(open_file(&main, cx), "model2.yml");
    }

    #[gpui::test]
    async fn changes_the_list_of_models_of_an_etx_file(cx: &mut TestAppContext) {
        let place = crate::session::tests::own_folder();
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let card = TestCard::new();
        // The radio's settings name a model that isn't there.
        card.add_model("model2.yml", "Wing");
        std::fs::remove_file(card.folder.join("MODELS/model1.yml")).unwrap();
        let path = place.join("Models.etx");
        let from = Card::open(&card.folder).unwrap();
        let mut file = EtxFile::of_card(&from, &place.join("made")).unwrap();
        file.save_as(&path).unwrap();
        let before = std::fs::read(&path).unwrap();

        let (main, cx) = start(cx);
        main.update(cx, |main, _| main.screen = Screen::Card);
        open_path(&main, &path, cx);
        let shown = main.read_with(cx, |main, _| (main.screen, main.error.clone()));
        assert_eq!(shown, (Screen::Setup, None));
        assert_eq!(open_file(&main, cx), "model2.yml");
        show(&main, Screen::Models, cx);
        click("new-model", cx);
        type_in("model-name", "Jet", cx);
        click("make-model", cx);
        assert!(has_unsaved(&main, cx));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        save(cx);
        assert!(!has_unsaved(&main, cx));
        let models = || {
            let file = EtxFile::open(&path, &place.join("look")).unwrap();
            let models = file.card().models().unwrap().into_iter();
            models.map(|entry| entry.name).collect::<Vec<_>>()
        };
        assert_eq!(models().len(), 2);
        assert!(models().contains(&"Jet".to_owned()));

        // A file that isn't one says so, and the open one stays.
        let bad = place.join("bad.etx");
        std::fs::write(&bad, "no").unwrap();
        open_path(&main, &bad, cx);
        assert!(main.read_with(cx, |main, _| main.error.is_some() && main.etx().is_some()));
        assert!(!has_unsaved(&main, cx));
    }
}
