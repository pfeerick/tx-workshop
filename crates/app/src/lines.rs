// SPDX-License-Identifier: GPL-3.0-or-later

//! Copies, duplicates and pastes the lines of the tables, such as mixes and
//! logical switches. Copied lines stay with the app, so they can go to another
//! model.

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Global, IntoElement, KeyBinding, ParentElement,
    PromptButton, PromptLevel, Render, SharedString, Stateful, Styled, WeakEntity, Window, actions,
    div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    v_flex,
};
use tx_workshop_model::{
    CHANNELS, CopiedLines, Error, INPUTS, LineId, LineKind, PasteOutcome, PastePlace, Pasted,
    SourceKind,
};

use crate::app::command_key;
use crate::describe;
use crate::document::Document;
use crate::form;
use crate::parts::joined;
use crate::workspace::sentence;

/// The keys only work on a row, so that they don't get in the way of typing.
const CONTEXT: &str = "Line";

actions!(
    lines,
    [CopyLines, DuplicateLines, PasteLines, PasteLinesAbove]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(command_key!("c"), CopyLines, Some(CONTEXT)),
        KeyBinding::new(command_key!("d"), DuplicateLines, Some(CONTEXT)),
        KeyBinding::new(command_key!("v"), PasteLines, Some(CONTEXT)),
        KeyBinding::new(command_key!("shift-v"), PasteLinesAbove, Some(CONTEXT)),
    ]);
}

/// What was copied last.
struct Copied(CopiedLines);

impl Global for Copied {}

/// What was copied last, if it can go among lines of this kind.
pub fn copied(kind: LineKind, cx: &App) -> Option<&CopiedLines> {
    let copied = &cx.try_global::<Copied>()?.0;
    (copied.kind() == kind).then_some(copied)
}

/// The lines of a table that are selected, and what there is to say about those
/// that were pasted last.
#[derive(Default)]
pub struct Selection {
    lines: Vec<LineId>,
    /// Where a range starts.
    anchor: Option<LineId>,
    /// The line to show the notes under.
    notes: Option<(LineId, Vec<Note>)>,
}

struct Note {
    text: String,
    is_warning: bool,
}

impl Selection {
    pub fn clear(&mut self) {
        *self = Selection::default();
    }
}

/// A table with lines that can be copied.
pub trait LineTable: Render + Sized {
    fn document(&self) -> &Entity<Document>;
    fn selection(&self) -> &Selection;
    fn selection_mut(&mut self) -> &mut Selection;
    /// All of them, in the order of the table.
    fn lines(&self, cx: &App) -> Vec<LineId>;
    /// Brings a line into view.
    fn reveal(&self, line: LineId, cx: &App);
    /// Opens the form of a line.
    fn open_form(&mut self, line: LineId, window: &mut Window, cx: &mut Context<Self>);
    /// Fills the open form again.
    fn refill(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

fn one_and_more(kind: LineKind) -> (&'static str, &'static str) {
    match kind {
        LineKind::Mix => ("mix", "mixes"),
        LineKind::Curve => ("curve", "curves"),
        LineKind::LogicalSwitch => ("switch", "switches"),
        LineKind::Function => ("function", "functions"),
        LineKind::Sensor => ("sensor", "sensors"),
        _ => ("line", "lines"),
    }
}

/// Such as "3 mixes".
pub fn count(lines: &[LineId]) -> String {
    let (one, more) = lines
        .first()
        .map_or(("line", "lines"), |line| one_and_more(line.kind()));
    match lines.len() {
        1 => format!("1 {one}"),
        number => format!("{number} {more}"),
    }
}

/// The channel or the input of a line, counted from 0, and its place in there.
fn group(line: LineId, document: &Document) -> Option<(u32, usize)> {
    match line {
        LineId::Mix(id) => Some((document.line(id)?.mix.channel?, document.place(id)?.0)),
        LineId::InputLine(id) => {
            Some((document.input(id)?.line.input?, document.input_place(id)?.0))
        }
        _ => None,
    }
}

/// All lines of the same channel or input.
fn whole_group(line: LineId, document: &Document) -> Vec<LineId> {
    let Some((own, _)) = group(line, document) else {
        return Vec::new();
    };
    match line {
        LineId::Mix(_) => (document.lines().iter())
            .filter(|line| line.mix.channel == Some(own))
            .map(|line| LineId::Mix(line.mix.id))
            .collect(),
        _ => (document.inputs().iter())
            .filter(|row| row.line.input == Some(own))
            .map(|row| LineId::InputLine(row.line.id))
            .collect(),
    }
}

/// The name of a channel or an input, as the radio shows it.
fn group_name(kind: LineKind, group: u32, document: &Document) -> String {
    match kind {
        LineKind::Mix => document.channel_label(group),
        _ => match u8::try_from(group) {
            Ok(input) => (document.source_names()).label(&SourceKind::Input(input).into()),
            Err(_) => describe::input(None, document.source_names()),
        },
    }
}

/// Every channel or input with its name, and whether it has lines.
pub fn groups(kind: LineKind, document: &Document) -> Vec<(u32, String)> {
    let most = match kind {
        LineKind::Mix => CHANNELS,
        _ => INPUTS,
    };
    let groups = (0..most).map(|group| {
        let name = group_name(kind, group, document);
        let used = match kind {
            LineKind::Mix => (document.lines().iter()).any(|line| line.mix.channel == Some(group)),
            _ => (document.inputs().iter()).any(|row| row.line.input == Some(group)),
        };
        match used {
            true => (group, name),
            false => (group, format!("{name} (unused)")),
        }
    });
    groups.collect()
}

fn line_name(line: LineId, document: &Document) -> String {
    match line {
        LineId::Mix(_) | LineId::InputLine(_) => match group(line, document) {
            Some((own, place)) => {
                let name = group_name(line.kind(), own, document);
                format!("{name}, {} {}", one_and_more(line.kind()).0, place + 1)
            }
            None => one_and_more(line.kind()).0.into(),
        },
        LineId::Curve(number) => format!("CV{number}"),
        LineId::LogicalSwitch(number) => format!("L{number:02}"),
        LineId::Function(number) if document.is_global() => format!("GF{number}"),
        LineId::Function(number) => format!("SF{number}"),
        LineId::Sensor(number) => {
            let sensors = describe::telemetry::summaries(document.described());
            let own = sensors.into_iter().find(|(own, ..)| *own == number);
            own.map_or(format!("sensor {number}"), |(_, label, _)| label)
        }
        _ => "line".into(),
    }
}

/// Whether there is something to copy.
fn is_filled(line: LineId, document: &Document) -> bool {
    let model = document.described();
    match line {
        LineId::Curve(number) => {
            (model.curves.iter()).any(|curve| curve.number == number && curve.is_used())
        }
        LineId::LogicalSwitch(number) => (model.logical_switches.iter())
            .any(|switch| switch.number == number && switch.is_used()),
        LineId::Function(number) => (model.special_functions.iter())
            .any(|function| function.number == number && function.is_used()),
        _ => true,
    }
}

/// What a command on this line is for: all selected lines if it is one of them.
/// Empty ones don't count.
fn meant<T: LineTable>(table: &T, line: LineId, cx: &App) -> Vec<LineId> {
    let document = table.document().read(cx);
    let selected = &table.selection().lines;
    let mut lines = match selected.contains(&line) {
        true => table.lines(cx),
        false => vec![line],
    };
    lines.retain(|own| (*own == line || selected.contains(own)) && is_filled(*own, document));
    lines
}

/// Selects lines if a key is held for that. Otherwise nothing is selected any
/// more, and this returns false: the click is for the form.
pub fn click<T: LineTable>(
    table: &mut T,
    line: LineId,
    event: &ClickEvent,
    cx: &mut Context<T>,
) -> bool {
    let keys = event.modifiers();
    let all = table.lines(cx);
    let selection = table.selection_mut();
    let place = |line| all.iter().position(|own| *own == line);
    if keys.shift {
        let ends = (place(selection.anchor.unwrap_or(line)), place(line));
        if let (Some(start), Some(end)) = ends {
            selection.lines = all[start.min(end)..=start.max(end)].to_vec();
        }
    } else if keys.secondary(cx) {
        selection.anchor = Some(line);
        match selection.lines.iter().position(|own| *own == line) {
            Some(place) => {
                selection.lines.remove(place);
            }
            None => selection.lines.push(line),
        }
    } else {
        selection.lines.clear();
        selection.anchor = Some(line);
        return false;
    }
    cx.notify();
    true
}

/// Says why something didn't work.
fn refuse<T: 'static>(title: &str, error: &Error, window: &mut Window, cx: &mut Context<T>) {
    let answers = [PromptButton::ok("OK")];
    let detail = sentence(error);
    let answer = window.prompt(PromptLevel::Info, title, Some(&detail), &answers, cx);
    cx.spawn(async move |_, _| {
        let _ = answer.await;
    })
    .detach();
}

pub fn copy<T: LineTable>(
    table: &mut T,
    lines: &[LineId],
    window: &mut Window,
    cx: &mut Context<T>,
) {
    if lines.is_empty() {
        return;
    }
    let document = table.document().read(cx);
    match document.model().copy_lines(lines, document.hardware()) {
        Ok(copied) => {
            cx.set_global(Copied(copied));
            cx.notify();
        }
        Err(error) => refuse("This can't be copied", &error, window, cx),
    }
}

/// Shows the new lines, and what there is to say about them.
fn show_new<T: LineTable>(
    table: &mut T,
    pasted: Pasted,
    open: bool,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let document = table.document().read(cx);
    let notes = pasted.notes.into_iter().map(|note| Note {
        text: match pasted.lines.len() {
            1 => note.text,
            _ => {
                let names = note.lines.iter().map(|line| line_name(*line, document));
                format!("{}: {}", joined(&names.collect::<Vec<_>>()), note.text)
            }
        },
        is_warning: note.kind.is_warning(),
    });
    let notes: Vec<_> = notes.collect();
    let first = pasted.lines.first().copied();
    *table.selection_mut() = Selection {
        notes: first
            .filter(|_| !notes.is_empty())
            .map(|line| (line, notes)),
        anchor: first,
        lines: pasted.lines,
    };
    table.refill(window, cx);
    if let Some(first) = first {
        table.reveal(first, cx);
    }
    if let (true, [line]) = (open, table.selection().lines.as_slice()) {
        table.open_form(*line, window, cx);
    }
    cx.notify();
}

fn duplicate<T: LineTable>(
    table: &mut T,
    lines: &[LineId],
    window: &mut Window,
    cx: &mut Context<T>,
) {
    if lines.is_empty() {
        return;
    }
    let result = table.document().clone().update(cx, |document, cx| {
        cx.notify();
        let hardware = document.hardware().clone();
        document.edit(|model| model.duplicate_lines(lines, &hardware))
    });
    match result {
        // An exact copy is rarely of use, so the next thing is to change it.
        Ok(pasted) => show_new(table, pasted, true, window, cx),
        Err(error) => refuse("There is no copy", &error, window, cx),
    }
}

/// Copies all lines of an input to one that is free.
fn duplicate_input<T: LineTable>(
    table: &mut T,
    lines: &[LineId],
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let result = table.document().clone().update(cx, |document, cx| {
        cx.notify();
        let hardware = document.hardware().clone();
        document.edit(|model| {
            let copied = model.copy_lines(lines, &hardware)?;
            let free = model.free_input();
            let group = free.ok_or(Error::BadValue("every input is in use"))?;
            let place = PastePlace::In { group, position: 0 };
            model.paste_lines(&copied, place, false, &hardware)
        })
    });
    match result {
        Ok(PasteOutcome::Pasted(pasted)) => show_new(table, pasted, false, window, cx),
        Ok(PasteOutcome::Filled(_)) => {}
        Err(error) => refuse("There is no copy", &error, window, cx),
    }
}

/// Pastes what was copied last. Asks first if that replaces something.
pub fn paste<T: LineTable>(
    table: &mut T,
    place: PastePlace,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    if let Some(Copied(copied)) = cx.try_global() {
        let copied = copied.clone();
        paste_these(table, copied, place, false, window, cx);
    }
}

fn paste_these<T: LineTable>(
    table: &mut T,
    copied: CopiedLines,
    place: PastePlace,
    replace: bool,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let result = table.document().clone().update(cx, |document, cx| {
        let hardware = document.hardware().clone();
        let result = document.edit(|model| model.paste_lines(&copied, place, replace, &hardware));
        cx.notify();
        result
    });
    let filled = match result {
        Ok(PasteOutcome::Pasted(pasted)) => {
            return show_new(table, pasted, false, window, cx);
        }
        Ok(PasteOutcome::Filled(filled)) => filled,
        Err(error) => return refuse("This can't be pasted here", &error, window, cx),
    };
    let document = table.document().read(cx);
    let names = filled.iter().map(|line| line_name(*line, document));
    let title = format!("Replace {}?", joined(&names.collect::<Vec<_>>()));
    let detail = match filled.len() {
        1 => "It already has something. What uses it gets the pasted one instead.",
        _ => "They already have something. What uses them gets the pasted ones instead.",
    };
    let answers = [PromptButton::ok("Replace"), PromptButton::cancel("Cancel")];
    let answer = window.prompt(PromptLevel::Warning, &title, Some(detail), &answers, cx);
    cx.spawn_in(window, async move |this, cx| {
        if answer.await == Ok(0) {
            let _ = this.update_in(cx, |table, window, cx| {
                paste_these(table, copied, place, true, window, cx);
            });
        }
    })
    .detach();
}

/// Where lines go that are pasted with the menu of this one.
fn place_at(line: LineId, document: &Document) -> Option<PastePlace> {
    match line {
        LineId::Curve(number) | LineId::LogicalSwitch(number) | LineId::Function(number) => {
            Some(PastePlace::At(number))
        }
        // A sensor is found by what it is, so its place says nothing.
        LineId::Sensor(_) => Some(PastePlace::Own),
        _ => {
            let (group, place) = group(line, document)?;
            let position = place + 1;
            Some(PastePlace::In { group, position })
        }
    }
}

/// The same place, but before the line. `None` if that makes no difference.
fn above(place: PastePlace) -> Option<PastePlace> {
    match place {
        PastePlace::In { group, position } => Some(PastePlace::In {
            group,
            position: position.saturating_sub(1),
        }),
        _ => None,
    }
}

type Command<T> = fn(&mut T, &[LineId], &mut Window, &mut Context<T>);

fn item<T: LineTable>(
    label: impl Into<SharedString>,
    table: &WeakEntity<T>,
    lines: &[LineId],
    command: Command<T>,
) -> PopupMenuItem {
    let (table, lines) = (table.clone(), lines.to_vec());
    let is_empty = lines.is_empty();
    PopupMenuItem::new(label)
        .disabled(is_empty)
        .on_click(move |_, window, cx| {
            let _ = table.update(cx, |table, cx| command(table, &lines, window, cx));
        })
}

pub fn paste_item<T: LineTable>(
    label: impl Into<SharedString>,
    table: &WeakEntity<T>,
    place: PastePlace,
) -> PopupMenuItem {
    let table = table.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = table.update(cx, |table, cx| paste(table, place, window, cx));
    })
}

/// The menu of a line.
fn menu<T: LineTable>(menu: PopupMenu, table: &WeakEntity<T>, line: LineId, cx: &App) -> PopupMenu {
    let Some(open) = table.upgrade() else {
        return menu;
    };
    let own = open.read(cx);
    let document = own.document().read(cx);
    let lines = meant(own, line, cx);
    let named = |verb: &str| match lines.len() {
        0 | 1 => verb.to_owned(),
        _ => format!("{verb} {}", count(&lines)),
    };
    let menu = menu
        .item(item(named("Copy"), table, &lines, copy))
        .item(item(named("Duplicate"), table, &lines, duplicate));

    let menu = match (copied(line.kind(), cx), place_at(line, document)) {
        (Some(copied), Some(place)) => {
            let what = count(copied.lines());
            let menu = menu.separator();
            match place {
                PastePlace::At(_) => menu
                    .item(paste_item(format!("Paste {what} here"), table, place))
                    .item(paste_item(
                        format!("Paste {what} where there is room"),
                        table,
                        PastePlace::Own,
                    )),
                PastePlace::In { .. } => menu
                    .when_some(above(place), |menu, place| {
                        menu.item(paste_item(format!("Paste {what} above"), table, place))
                    })
                    .item(paste_item(format!("Paste {what} below"), table, place)),
                PastePlace::Own => menu.item(paste_item(format!("Paste {what}"), table, place)),
            }
        }
        _ => menu,
    };

    let all = whole_group(line, document);
    let Some((group, _)) = group(line, document) else {
        return menu;
    };
    let name = group_name(line.kind(), group, document);
    let label = format!("Copy all of {name} ({})", count(&all));
    let menu = match all.len() {
        0 | 1 => menu,
        _ => menu.separator().item(item(label, table, &all, copy)),
    };
    match line {
        LineId::InputLine(_) => menu.when(all.len() < 2, PopupMenu::separator).item(item(
            format!("Duplicate {name} as a new input"),
            table,
            &all,
            duplicate_input,
        )),
        _ => menu,
    }
}

/// The button that opens the menu of a line, for in its row.
pub fn button<T: LineTable>(
    id: &str,
    line: LineId,
    cx: &mut Context<T>,
) -> impl IntoElement + use<T> {
    let table = cx.entity().downgrade();
    let selector = format!("menu-{id}");
    let tip = match cfg!(target_os = "macos") {
        true => "Copy, duplicate or paste. Select more with ⌘ or Shift and a click.",
        false => "Copy, duplicate or paste. Select more with Ctrl or Shift and a click.",
    };
    Button::new(SharedString::from(selector.clone()))
        .xsmall()
        .ghost()
        .flex_none()
        .icon(IconName::Ellipsis)
        .accessibility_label("Copy, duplicate or paste")
        .tooltip(tip)
        .debug_selector(move || selector)
        // So that the row doesn't open.
        .on_click(|_, _, _| {})
        .dropdown_menu(move |popup, _, cx| menu(popup, &table, line, cx))
}

/// Gives a row the menu on a right click, the keys, and its looks when it is
/// selected.
pub fn row<T: LineTable>(
    table: &T,
    row: Stateful<gpui::Div>,
    line: LineId,
    cx: &mut Context<T>,
) -> AnyElement {
    let is_selected = table.selection().lines.contains(&line);
    let this = cx.entity().downgrade();
    row.when(is_selected, |row| {
        row.bg(cx.theme().primary.opacity(0.18))
            .aria_selected(is_selected)
    })
    .key_context(CONTEXT)
    .on_action(cx.listener(move |table, _: &CopyLines, window, cx| {
        let lines = meant(table, line, cx);
        copy(table, &lines, window, cx);
    }))
    .on_action(cx.listener(move |table, _: &DuplicateLines, window, cx| {
        let lines = meant(table, line, cx);
        duplicate(table, &lines, window, cx);
    }))
    .on_action(cx.listener(move |table, _: &PasteLines, window, cx| {
        let place = place_at(line, table.document().read(cx));
        if let Some(place) = place.filter(|_| copied(line.kind(), cx).is_some()) {
            paste(table, place, window, cx);
        }
    }))
    .on_action(cx.listener(move |table, _: &PasteLinesAbove, window, cx| {
        let place = place_at(line, table.document().read(cx)).and_then(above);
        if let Some(place) = place.filter(|_| copied(line.kind(), cx).is_some()) {
            paste(table, place, window, cx);
        }
    }))
    .context_menu(move |popup, _, cx| menu(popup, &this, line, cx))
    .into_any_element()
}

/// What there is to say about lines that were just pasted, for under the row of
/// the first one.
pub fn notes<T: LineTable>(table: &T, line: LineId, cx: &mut Context<T>) -> Option<AnyElement> {
    let (_, notes) = (table.selection().notes.as_ref()).filter(|(own, _)| *own == line)?;
    let texts = notes.iter().map(|note| match note.is_warning {
        true => form::notice(note.text.clone(), cx),
        false => h_flex()
            .gap_1()
            .text_sm()
            .child(Icon::new(IconName::Info).small().flex_none())
            .child(div().min_w_0().child(note.text.clone())),
    });
    let texts: Vec<_> = texts.collect();
    let element = h_flex()
        .items_start()
        .gap_2()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .debug_selector(|| "paste-notes".into())
        .child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Different from where this was copied"),
                )
                .children(texts),
        )
        .child(
            Button::new("close-notes")
                .xsmall()
                .ghost()
                .icon(IconName::Close)
                .accessibility_label("Close these notes")
                .on_click(cx.listener(|table, _, _, cx| {
                    table.selection_mut().notes = None;
                    cx.notify();
                })),
        );
    Some(element.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry_table::EntryTable;
    use crate::input_table::InputTable;
    use crate::mix_table::MixTable;
    use crate::{logical_switches, special_functions, telemetry};
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use tx_workshop_model::{Model, RadioSettings};

    // Written for this test.
    const MODEL: &str = "\
semver: 3.1.0
header:
   name: \"Kite\"
expoData:
 -
   chn: 0
   srcRaw: Ail
   weight: 80
 -
   chn: 0
   srcRaw: Ail
   weight: 40
inputNames:
   0:
      val: \"Bank\"
mixData:
 -
   destCh: 0
   srcRaw: I0
   weight: 100
 -
   destCh: 0
   srcRaw: SA
   weight: 50
 -
   destCh: 2
   srcRaw: ls(1)
   weight: 30
logicalSw:
   0:
      func: FUNC_AND
      def: \"SA0,SB0\"
   1:
      func: FUNC_AND
      def: \"L1,SC2\"
";

    fn model(text: &str) -> Document {
        let model = Model::from_bytes("model1.yml", text.as_bytes().to_vec());
        Document::new(model, &RadioSettings::from_bytes(b"board: t15\n"))
    }

    fn set_up(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(crate::session::Places::in_folder(
                &std::env::current_exe().unwrap(),
            ));
            crate::app::set_up(cx);
        });
    }

    fn click(row: &'static str, keys: Modifiers, cx: &mut VisualTestContext) {
        let place = cx.debug_bounds(row).expect(row).center();
        cx.simulate_click(place, keys);
        cx.run_until_parked();
    }

    fn press(keys: &str, cx: &mut VisualTestContext) {
        let keys = match cfg!(target_os = "macos") {
            true => keys.replace("secondary", "cmd"),
            false => keys.replace("secondary", "ctrl"),
        };
        cx.simulate_keystrokes(&keys);
        cx.run_until_parked();
    }

    /// The channel and the weight of each mix.
    fn mixes(document: &Entity<Document>, cx: &mut VisualTestContext) -> Vec<String> {
        document.read_with(cx, |document, _| {
            let lines = document.lines().iter();
            let texts = lines.map(|line| {
                let channel = describe::channel(line.mix.channel);
                format!("{channel} {}", line.weight)
            });
            texts.collect()
        })
    }

    #[gpui::test]
    fn copies_and_duplicates_mixes(cx: &mut TestAppContext) {
        set_up(cx);
        let document = cx.new(|_| model(MODEL));
        let own = document.clone();
        let (table, cx) = cx.add_window_view(|_, cx| MixTable::new(own, cx));
        cx.run_until_parked();

        // Two at once, to the end of another channel.
        let hold = cx.update(|_, cx| Modifiers::secondary_key(cx));
        click("mix-0", hold, cx);
        click("mix-1", Modifiers::shift(), cx);
        assert!(!table.read_with(cx, |table, cx| table.has_errors(cx)));
        press("secondary-c", cx);
        click("mix-2", Modifiers::none(), cx);
        press("secondary-v", cx);
        let all = ["CH1 100%", "CH1 50%", "CH3 30%", "CH3 100%", "CH3 50%"];
        assert_eq!(mixes(&document, cx), all);
        // The new ones are selected, and there is nothing to say about them.
        table.read_with(cx, |table, _| {
            assert_eq!(table.selection().lines.len(), 2);
            assert!(table.selection().notes.is_none());
        });

        // It is one step to undo.
        document.update(cx, |document, cx| {
            document.undo();
            cx.notify();
        });
        assert_eq!(mixes(&document, cx).len(), 3);

        // Or before the line, also if that is the first one.
        click("mix-0", Modifiers::none(), cx);
        press("secondary-shift-v", cx);
        let all = ["CH1 100%", "CH1 50%", "CH1 100%", "CH1 50%", "CH3 30%"];
        assert_eq!(mixes(&document, cx), all);
        let new = table.read_with(cx, |table, _| table.selection().lines.clone());
        let first = table.read_with(cx, |table, cx| table.lines(cx)[..2].to_vec());
        assert_eq!(new, first);
        document.update(cx, |document, cx| {
            document.undo();
            cx.notify();
        });
        // Close the form again, so that the rows are where they were.
        click("mix-0", Modifiers::none(), cx);

        // A copy goes after its original.
        click("mix-0", Modifiers::none(), cx);
        press("secondary-d", cx);
        let all = ["CH1 100%", "CH1 100%", "CH1 50%", "CH3 30%"];
        assert_eq!(mixes(&document, cx), all);
    }

    #[gpui::test]
    fn says_what_is_different_in_another_model(cx: &mut TestAppContext) {
        set_up(cx);
        let document = cx.new(|_| model(MODEL));
        let (_, first) = cx.add_window_view(|_, cx| MixTable::new(document, cx));
        first.run_until_parked();
        click("mix-2", Modifiers::none(), first);
        press("secondary-c", first);

        // This one has no logical switches.
        let end = MODEL.find("logicalSw").unwrap();
        let other = cx.new(|_| model(&MODEL[..end]));
        let own = other.clone();
        let (table, cx) = cx.add_window_view(|_, cx| MixTable::new(own, cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            table.update(cx, |table, cx| paste(table, PastePlace::Own, window, cx));
        });
        cx.run_until_parked();
        assert_eq!(mixes(&other, cx).len(), 4);
        assert!(cx.debug_bounds("paste-notes").is_some());
        table.read_with(cx, |table, _| {
            let (_, notes) = table.selection().notes.as_ref().unwrap();
            assert!(notes[0].is_warning);
        });
    }

    #[gpui::test]
    fn duplicates_a_whole_input(cx: &mut TestAppContext) {
        set_up(cx);
        let document = cx.new(|_| model(MODEL));
        let own = document.clone();
        let (table, cx) = cx.add_window_view(|_, cx| InputTable::new(own, cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            table.update(cx, |table, cx| {
                let first = table.lines(cx)[0];
                let all = whole_group(first, table.document().read(cx));
                duplicate_input(table, &all, window, cx);
            });
        });
        let inputs = document.read_with(cx, |document, _| {
            let rows = document.inputs().iter();
            rows.map(|row| (row.line.input, row.weight.clone()))
                .collect::<Vec<_>>()
        });
        let inputs: Vec<_> = (inputs.iter())
            .map(|(input, weight)| (input.unwrap(), weight.as_str()))
            .collect();
        assert_eq!(inputs, [(0, "80%"), (0, "40%"), (1, "80%"), (1, "40%")]);
    }

    #[gpui::test]
    fn asks_before_it_replaces_a_logical_switch(cx: &mut TestAppContext) {
        set_up(cx);
        let document = cx.new(|_| model(MODEL));
        let own = document.clone();
        let (table, cx) =
            cx.add_window_view(|_, cx| EntryTable::new(own, &logical_switches::PAGE, cx));
        cx.run_until_parked();
        let switches = |cx: &mut VisualTestContext| {
            document.read_with(cx, |document, _| {
                let all = document.described().logical_switches.iter();
                let used = all.filter(|switch| switch.is_used());
                used.map(|switch| switch.number).collect::<Vec<_>>()
            })
        };
        let second = |cx: &mut VisualTestContext| {
            document.read_with(cx, |document, _| {
                document.described().logical_switches[1].condition.clone()
            })
        };
        let before = second(cx);

        click("logical-switch-1", Modifiers::none(), cx);
        press("secondary-c", cx);
        // Close the form again, so that the rows are where they were.
        click("logical-switch-1", Modifiers::none(), cx);
        for answer in ["Cancel", "Replace"] {
            click("logical-switch-2", Modifiers::none(), cx);
            press("secondary-v", cx);
            assert!(cx.has_pending_prompt());
            assert_eq!(second(cx), before);
            cx.simulate_prompt_answer(answer);
            cx.run_until_parked();
            assert_eq!(second(cx) == before, answer == "Cancel");
            click("logical-switch-2", Modifiers::none(), cx);
        }
        assert_eq!(switches(cx), [1, 2]);

        // An empty one has nothing to copy, and takes a paste without asking.
        click("logical-switch-5", Modifiers::none(), cx);
        press("secondary-d", cx);
        assert_eq!(switches(cx), [1, 2]);
        press("secondary-v", cx);
        assert!(!cx.has_pending_prompt());
        assert_eq!(switches(cx), [1, 2, 5]);

        // Lines only go among others of their kind.
        table.read_with(cx, |_, cx| {
            assert!(copied(LineKind::LogicalSwitch, cx).is_some());
            assert!(copied(LineKind::Mix, cx).is_none());
        });
    }

    #[gpui::test]
    fn only_sensors_and_functions_have_a_menu(cx: &mut TestAppContext) {
        set_up(cx);
        let document = cx.new(|_| model(&format!("{MODEL}{}", telemetry::TEST_SENSORS)));
        let own = document.clone();
        let (table, cx) = cx.add_window_view(|_, cx| EntryTable::new(own, &telemetry::PAGE, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("menu-telemetry-1").is_some());
        assert!(cx.debug_bounds("menu-telemetry-101").is_none());
        let lines = |table: &EntryTable, cx: &App| table.lines(cx).len();
        let sensors = document.read_with(cx, |document, _| document.described().sensors.len());
        assert_eq!(table.read_with(cx, lines), sensors);

        let page = &special_functions::PAGE;
        let (_, cx) = cx.add_window_view(|_, cx| EntryTable::new(document, page, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("menu-special-function-1").is_some());
    }
}
