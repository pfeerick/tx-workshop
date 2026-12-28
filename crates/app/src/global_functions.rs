// SPDX-License-Identifier: GPL-3.0-or-later

//! The radio's global functions, which work with every model. They look like a
//! model's special functions, so their table shows a made-up model that has the
//! same ones, and changes in that go to the radio's settings.

use gpui::{AppContext, Context, Entity, Subscription};
use tx_workshop_model::{Error, RadioFile, SpecialFunction, SpecialFunctionEdit};

use crate::document::Document;
use crate::entry_table::EntryTable;
use crate::radio_document::RadioDocument;
use crate::special_functions::GLOBAL_PAGE;

pub struct GlobalFunctions {
    radio: Entity<RadioDocument>,
    document: Entity<Document>,
    pub table: Entity<EntryTable>,
    _observers: [Subscription; 2],
}

fn copy_of(radio: &RadioDocument) -> Document {
    let model = radio.file().global_functions_as_model();
    let mut document = Document::of_global_functions(model, radio.settings());
    document.set_files(radio.files().clone());
    document
}

/// Makes the radio's functions the same as these.
fn give(functions: &[SpecialFunction], file: &mut RadioFile) -> Result<(), Error> {
    for (new, old) in functions.iter().zip(file.global_functions()) {
        let number = new.number;
        if *new == old {
            continue;
        }
        if !new.is_used() && new.switch.is_none() {
            file.clear_global_function(number)?;
            continue;
        }
        if new.switch != old.switch {
            let switch = SpecialFunctionEdit::Switch(new.switch.clone());
            file.edit_global_function(number, switch)?;
        }
        if new.action != old.action {
            let action = SpecialFunctionEdit::Action(new.action.clone());
            file.edit_global_function(number, action)?;
        }
        let now = file.global_functions();
        let is_on = now.iter().find(|now| now.number == number);
        if is_on.is_some_and(|now| now.enabled != new.enabled) {
            file.edit_global_function(number, SpecialFunctionEdit::Enabled(new.enabled))?;
        }
    }
    Ok(())
}

impl GlobalFunctions {
    pub fn new(radio: Entity<RadioDocument>, cx: &mut Context<Self>) -> GlobalFunctions {
        let copy = copy_of(radio.read(cx));
        let document = cx.new(|_| copy);
        let table = cx.new(|cx| EntryTable::in_section(document.clone(), &GLOBAL_PAGE, cx));
        let observers = [
            cx.observe(&document, |this, _, cx| this.give_to_radio(cx)),
            cx.observe(&radio, |this, _, cx| this.follow_radio(cx)),
        ];
        GlobalFunctions {
            radio,
            document,
            table,
            _observers: observers,
        }
    }

    fn is_same(&self, cx: &Context<Self>) -> bool {
        let radio = self.radio.read(cx).file().global_functions();
        self.document.read(cx).described().special_functions == radio
    }

    fn give_to_radio(&mut self, cx: &mut Context<Self>) {
        if self.is_same(cx) {
            return;
        }
        let functions = (self.document.read(cx).described().special_functions).clone();
        self.radio.update(cx, |radio, cx| {
            let mut file = radio.file().clone();
            // The lists only offer what works, so this is a mistake in the app.
            match give(&functions, &mut file) {
                Ok(()) => {
                    let _ = radio.edit(|own| {
                        *own = file;
                        Ok(())
                    });
                }
                Err(error) => eprintln!("Could not change a global function: {error}"),
            }
            cx.notify();
        });
    }

    fn follow_radio(&mut self, cx: &mut Context<Self>) {
        let radio = self.radio.read(cx);
        let (settings, files) = (radio.settings().clone(), radio.files().clone());
        if self.is_same(cx) {
            // The names or the switches may be different.
            (self.document).update(cx, |document, _| {
                document.set_radio(&settings);
                document.set_files(files);
            });
            self.table.update(cx, |_, cx| cx.notify());
            return;
        }
        let copy = copy_of(self.radio.read(cx));
        self.table.update(cx, |table, cx| table.close(cx));
        self.document.update(cx, |document, cx| {
            *document = copy;
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use tx_workshop_model::{Action, PlainAction, Switch, SwitchKind};

    const FILE: &str = "board: tx16smk3\ncustomFn:\n   1:\n      swtch: \"ON\"\n      \
                        func: PLAY_TRACK\n      def: \"hello,1,1x\"\n";

    #[gpui::test]
    fn changes_go_both_ways(cx: &mut TestAppContext) {
        let file = RadioFile::from_bytes("radio.yml", FILE.as_bytes().to_vec());
        let radio = cx.new(|_| RadioDocument::new(file));
        let functions = cx.new(|cx| GlobalFunctions::new(radio.clone(), cx));
        let document = functions.read_with(cx, |functions, _| functions.document.clone());
        let used = |cx: &mut TestAppContext| {
            document.read_with(cx, |document, _| {
                let all = &document.described().special_functions;
                all.iter().filter(|one| one.is_used()).count()
            })
        };
        assert_eq!(used(cx), 1);

        // From the table to the radio.
        document.update(cx, |document, cx| {
            let radio = document.hardware().radio;
            for edit in [
                SpecialFunctionEdit::Switch(Switch::from(SwitchKind::On)),
                SpecialFunctionEdit::Action(Action::Plain(PlainAction::Vario)),
            ] {
                let change = |model: &mut tx_workshop_model::Model| {
                    model.edit_special_function(5, edit, radio)
                };
                document.edit(change).unwrap();
            }
            cx.notify();
        });
        cx.run_until_parked();
        let fifth = radio.read_with(cx, |radio, _| radio.file().global_functions()[4].clone());
        assert_eq!(fifth.action, Action::Plain(PlainAction::Vario));
        assert_eq!(used(cx), 2);
        radio.read_with(cx, |radio, _| assert!(radio.file().has_changes()));

        // And back.
        radio.update(cx, |radio, cx| {
            radio.discard();
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(used(cx), 1);
        radio.read_with(cx, |radio, _| assert!(!radio.file().has_changes()));
    }
}
