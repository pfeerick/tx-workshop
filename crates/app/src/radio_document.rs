// SPDX-License-Identifier: GPL-3.0-or-later

//! The radio's own settings as they are in the app, with changes that aren't on
//! the card.

use tx_workshop_model::{Error, RadioChange, RadioFile, RadioSettings, RadioValue};

pub struct RadioDocument {
    on_card: RadioFile,
    file: RadioFile,
    /// What `file` says.
    settings: RadioSettings,
}

impl RadioDocument {
    pub fn new(file: RadioFile) -> RadioDocument {
        RadioDocument {
            settings: file.settings(),
            on_card: file.clone(),
            file,
        }
    }

    pub fn file(&self) -> &RadioFile {
        &self.file
    }

    pub fn settings(&self) -> &RadioSettings {
        &self.settings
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
    /// again. Those that no longer fit are lost. Returns whether anything is
    /// different.
    pub fn take_from_disk(&mut self, mut new: RadioFile) -> bool {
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
        let is_other = settings != self.settings;
        self.file = new;
        self.settings = settings;
        is_other
    }

    /// Goes back to what is on the card.
    pub fn discard(&mut self) {
        self.file = self.on_card.clone();
        self.settings = self.file.settings();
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

        // Another radio's card in the same place.
        set_volume(&mut radio, 12);
        assert!(radio.take_from_disk(file(&FILE.replace("t15", "gx12"))));
        assert!(!radio.file().has_changes());
    }
}
