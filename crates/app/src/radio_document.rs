// SPDX-License-Identifier: GPL-3.0-or-later

//! The radio's own settings as they are in the app, with changes that aren't on
//! the card.

use crate::card_files::CardFiles;
use tx_workshop_model::{Error, RadioChange, RadioFile, RadioSettings, RadioValue};

pub struct RadioDocument {
    on_card: RadioFile,
    /// What is on the card now, if a change here would replace one of its, or if
    /// it is damaged.
    newer: Option<RadioFile>,
    file: RadioFile,
    /// What `file` says.
    settings: RadioSettings,
    /// The rest of the card.
    files: CardFiles,
}

impl RadioDocument {
    pub fn new(file: RadioFile) -> RadioDocument {
        let settings = file.settings();
        RadioDocument {
            files: CardFiles::none(settings.hardware().radio),
            settings,
            on_card: file.clone(),
            newer: None,
            file,
        }
    }

    pub fn file(&self) -> &RadioFile {
        &self.file
    }

    pub fn settings(&self) -> &RadioSettings {
        &self.settings
    }

    pub fn files(&self) -> &CardFiles {
        &self.files
    }

    pub fn set_files(&mut self, files: CardFiles) {
        self.files = files;
    }

    /// The file as the card has it now.
    pub fn on_card(&self) -> &RadioFile {
        self.newer.as_ref().unwrap_or(&self.on_card)
    }

    /// Settings that were changed both here and on the card, with the card's as
    /// the later ones.
    pub fn conflicts(&self) -> Vec<RadioChange> {
        let newer = self.newer.as_ref();
        newer.map_or_else(Vec::new, |newer| self.conflicts_with(newer))
    }

    fn conflicts_with(&self, new: &RadioFile) -> Vec<RadioChange> {
        let mut changes = self.file.changes_in_simulator(&self.on_card, new);
        changes.retain(|change| change.is_conflict);
        changes
    }

    /// Makes a change, after which other settings can have other limits.
    pub fn edit(
        &mut self,
        change: impl FnOnce(&mut RadioFile) -> Result<(), Error>,
    ) -> Result<(), Error> {
        change(&mut self.file)?;
        self.settings = self.file.settings();
        Ok(())
    }

    pub fn set(&mut self, path: &[String], value: &RadioValue) -> Result<(), Error> {
        self.edit(|file| file.set(path, value))
    }

    /// Goes on with what is on the card now, and makes the changes in that
    /// again. Those that no longer fit are lost. If the card has another change of
    /// the same setting, or is damaged, both stay as they are until the person
    /// decides. Returns whether anything is different.
    pub fn take_from_disk(&mut self, mut new: RadioFile) -> bool {
        let same_radio =
            new.is_damaged() || new.settings().board() == self.on_card.settings().board();
        let must_ask = new.is_damaged() || !self.conflicts_with(&new).is_empty();
        if self.file.has_changes() && same_radio && must_ask {
            let before = self.on_card().to_bytes();
            let is_other = before != new.to_bytes();
            self.newer = Some(new);
            return is_other;
        }
        let had_newer = self.newer.take().is_some();
        self.on_card = new.clone();
        let settings = new.settings();
        if settings.board() == self.settings.board() {
            let changes = self.file.changes();
            // Together first, as two ports can only swap in one go.
            let one_by_one = match new.take_over(&changes, &self.file) {
                Ok(()) => Vec::new(),
                Err(_) => changes,
            };
            for change in one_by_one {
                if let Err(error) = new.take_over(&[change], &self.file) {
                    eprintln!("Dropped a change to the radio's settings: {error}");
                }
            }
        }
        let settings = match new.has_changes() {
            true => new.settings(),
            false => settings,
        };
        let is_other = had_newer || settings != self.settings;
        self.file = new;
        self.settings = settings;
        is_other
    }

    /// Goes back to what is on the card.
    pub fn discard(&mut self) {
        if let Some(newer) = self.newer.take() {
            self.on_card = newer;
        }
        self.file = self.on_card.clone();
        self.settings = self.file.settings();
    }

    /// Goes on after `sent` was saved as `saved`. Changes made since then stay.
    pub fn saved(&mut self, saved: RadioFile, sent: &RadioFile) {
        let later = saved.changes_in_simulator(sent, &self.file);
        let mut file = saved.clone();
        if !later.is_empty()
            && let Err(error) = file.take_over(&later, &self.file)
        {
            eprintln!("Dropped changes to the radio's settings: {error}");
        }
        self.settings = file.settings();
        self.file = file;
        self.on_card = saved;
        self.newer = None;
    }

    /// Takes these settings from the card, and keeps the other changes.
    pub fn use_theirs(
        &mut self,
        conflicts: &[RadioChange],
        on_card: RadioFile,
    ) -> Result<(), Error> {
        self.edit(|file| file.take_over(conflicts, &on_card))?;
        self.take_from_disk(on_card);
        Ok(())
    }
}

/// The settings in some changes, in words.
pub fn names(changes: &[RadioChange]) -> String {
    let mut names = changes.iter().map(|change| {
        let labels = change.differences.iter().map(|d| d.label.as_str());
        let labels = labels.collect::<Vec<_>>().join(", ");
        match &change.name {
            Some(name) => format!("{name} ({labels})"),
            None => format!("{} ({labels})", change.group),
        }
    });
    let shown: Vec<_> = names.by_ref().take(4).collect();
    match names.count() {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "board: t15\nspeakerVolume: 9\nbeepVolume: 0\ncurrModelFilename: m.yml\n";

    fn file(text: &str) -> RadioFile {
        RadioFile::from_bytes("radio.yml", text.as_bytes().to_vec())
    }

    fn set_volume(radio: &mut RadioDocument, volume: i32) {
        let path = ["speakerVolume".to_owned()];
        radio.set(&path, &RadioValue::Number(volume)).unwrap();
    }

    #[test]
    fn changes_stay_when_the_card_changes() {
        let mut radio = RadioDocument::new(file(FILE));
        set_volume(&mut radio, 12);
        assert_eq!(names(&radio.file().changes()), "Sound (Volume)");
        assert!(!radio.take_from_disk(file(FILE)));

        assert!(radio.take_from_disk(file(&FILE.replace("m.yml", "n.yml"))));
        assert_eq!(radio.settings().selected_model(), Some("n.yml"));
        assert_eq!(names(&radio.file().changes()), "Sound (Volume)");
        radio.discard();
        assert!(!radio.file().has_changes());
        assert_eq!(radio.settings().selected_model(), Some("n.yml"));

        // Two ports can only swap together.
        let ports = "serialPort:\n   AUX1:\n      mode: LUA\n   AUX2:\n      mode: GPS\n";
        let two = FILE.replace("t15", "tx16smk3") + ports;
        let mut swapped = RadioDocument::new(file(&two));
        for (port, mode) in [("AUX2", "NONE"), ("AUX1", "GPS"), ("AUX2", "LUA")] {
            let path = ["serialPort", port, "mode"].map(str::to_owned);
            let mode = RadioValue::Choice(mode.into());
            swapped.set(&path, &mode).unwrap();
        }
        assert!(swapped.take_from_disk(file(&two.replace("m.yml", "n.yml"))));
        assert_eq!(swapped.file().changes().len(), 2);

        // The card has another change of the same setting.
        set_volume(&mut radio, 12);
        let louder = FILE.replace("Volume: 9", "Volume: 20");
        assert!(radio.take_from_disk(file(&louder)));
        assert!(!radio.take_from_disk(file(&louder)));
        assert_eq!(names(&radio.conflicts()), "Sound (Volume)");
        assert_eq!(names(&radio.file().changes()), "Sound (Volume)");
        radio.use_theirs(&radio.conflicts(), file(&louder)).unwrap();
        assert!(!radio.file().has_changes() && radio.conflicts().is_empty());
        set_volume(&mut radio, 12);
        assert!(radio.take_from_disk(file("board: t15\nspeakerVol\0")));
        assert!(radio.on_card().is_damaged() && radio.file().has_changes());
        assert!(radio.take_from_disk(file(FILE)));
        radio.discard();
        assert!(!radio.on_card().is_damaged());

        // A change made while another one is being saved.
        set_volume(&mut radio, 12);
        let sent = radio.file().clone();
        let path = ["beepVolume".to_owned()];
        radio.set(&path, &RadioValue::Number(1)).unwrap();
        let saved = file(&FILE.replace("Volume: 9", "Volume: 12"));
        radio.saved(saved, &sent);
        assert_eq!(names(&radio.file().changes()), "Sound (Beep volume)");
        radio.discard();

        // Another radio's card in the same place.
        set_volume(&mut radio, 12);
        assert!(radio.take_from_disk(file(&FILE.replace("t15", "gx12"))));
        assert!(!radio.file().has_changes());
    }
}
