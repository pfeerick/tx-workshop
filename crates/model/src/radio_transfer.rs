// SPDX-License-Identifier: GPL-3.0-or-later

//! Giving a card's `radio.yml` the settings of another one, for a change that
//! replaces more files than this one.

use std::fmt;

use crate::card_models::with_owner_id;
use crate::checksum;
use crate::error::Error;
use crate::radio::{RadioSettings, top_setting, with_selected_model};
use crate::radio_fields::OWNER_ID;
use crate::radio_file::{RadioChange, RadioFile, differences, is_selected_model};
use crate::radio_trial::RadioTrial;
use crate::text::{Meaning, find, meaning, parse, split_lines};

/// How far each stick and knob goes.
const CALIBRATION: &str = "calib";
/// Settings that only fit the radio that they are from, or say whose it is.
const OF_ONE_RADIO: [&str; 4] = [
    CALIBRATION,
    "txVoltageCalibration",
    OWNER_ID,
    "bluetoothName",
];

/// What another radio also doesn't get together with all other settings: how long
/// this one has been on, and the choice of an external antenna. Transmitting without
/// one can damage the module, so someone has to choose it for each radio.
const ALSO_OWN: [&str; 2] = ["globalTimer", "antennaMode"];

/// What [`RadioFile::contents_with`] gives.
#[derive(Clone, PartialEq, Eq)]
pub enum RadioContents {
    /// The contents of the new file.
    Good(Vec<u8>),
    /// The simulated radio refused them and started with its default settings.
    Refused,
    /// The simulated radio changed these settings by itself. `before` is what it
    /// was given, and `after` what it made of that.
    NotKept(Vec<RadioChange>),
}

/// Leaves out the contents, which can identify a person.
impl fmt::Debug for RadioContents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RadioContents::Good(_) => f.write_str("Good"),
            RadioContents::Refused => f.write_str("Refused"),
            RadioContents::NotKept(changes) => f.debug_tuple("NotKept").field(changes).finish(),
        }
    }
}

impl RadioFile {
    /// What another `radio.yml` has different, for
    /// [`take_over`](Self::take_over). Leaves out the selected model, and what
    /// belongs to one radio: its calibration, its owner's ID and its Bluetooth
    /// name.
    pub fn differences_in(&self, other: &RadioFile) -> Vec<RadioChange> {
        let mut changes = differences(&self.facts(), &other.facts());
        changes.retain(|change| {
            let is_of_one_radio =
                matches!(&*change.unit, [key] if OF_ONE_RADIO.contains(&key.as_str()));
            !is_of_one_radio && !is_selected_model(&change.unit)
        });
        changes
    }

    /// Whether both seem to be of the same radio, and not only of the same type:
    /// they have the same calibration and no different owner's IDs. The same ID
    /// alone says little, because people give it to all their radios, so that each
    /// works with the same receivers.
    pub fn is_of_same_radio(&self, other: &RadioFile) -> bool {
        let [own, theirs] = [self, other].map(|file| file.to_bytes());
        if self.board() != other.board() {
            return false;
        }
        let [id, other_id] = [&own, &theirs].map(|bytes| top_setting(bytes, OWNER_ID));
        if !id.is_empty() && !other_id.is_empty() && id != other_id {
            return false;
        }
        let [calibration, other] = [&own, &theirs].map(|bytes| calibration(bytes));
        !calibration.is_empty() && calibration == other
    }

    /// Whether it says how far each stick and knob goes. If not, the radio uses
    /// standard values without asking for a calibration, and the sticks may be off
    /// centre.
    pub fn has_calibration(&self) -> bool {
        !calibration(&self.to_bytes()).is_empty()
    }

    /// The same settings for another radio of this type, without those that belong
    /// to one radio. A radio uses its standard values for the calibration then,
    /// without asking for a new one, and makes an owner's ID of its own. The antenna
    /// and the running time are left out too.
    pub fn without_own_parts(&self) -> RadioFile {
        let mut new = self.clone();
        let nodes = parse(&new.lines);
        for node in nodes.iter().rev() {
            let is_own = |key| OF_ONE_RADIO.contains(&key) || ALSO_OWN.contains(&key);
            if node.key.as_deref().is_some_and(is_own) {
                new.lines.drain(node.line..=node.last_line());
            }
        }
        new
    }

    /// The new contents for a model of this radio, for the card of another one with
    /// the settings `other`. `None` if it can stay as it is.
    ///
    /// A model for FrSky's ACCESS needs the owner's ID that its receivers are
    /// registered with. If it has none, it uses the one of its radio, and another
    /// radio would give it another one.
    pub fn model_for(&self, other: &RadioFile, model: &[u8]) -> Option<Vec<u8>> {
        let [id, other] = [self, other].map(|file| top_setting(&file.to_bytes(), OWNER_ID));
        let needs_id = !id.is_empty() && id != other;
        needs_id.then(|| with_owner_id(model, &id)).flatten()
    }

    /// What [`save`](Self::save) would write, but with this model selected, for a
    /// card that gets the file together with others. `trial` tries it, as for
    /// `save`. The card doesn't need to have the model yet.
    pub fn contents_with(
        &self,
        model: Option<&str>,
        trial: Option<&RadioTrial>,
    ) -> Result<RadioContents, Error> {
        if self.is_damaged() {
            return Err(Error::Damaged(self.path().to_owned()));
        }
        let mut bytes = self.to_bytes();
        let selected = |bytes: &[u8]| {
            let settings = RadioSettings::from_bytes(bytes);
            settings.selected_model().map(str::to_owned)
        };
        if let Some(model) = model
            && !selected(&bytes).is_some_and(|selected| selected.eq_ignore_ascii_case(model))
        {
            let reason = "the radio can't select a model whose file has this name";
            bytes = with_selected_model(&bytes, model).ok_or(Error::BadValue(reason))?;
        }
        if bytes != self.disk {
            bytes = checksum::renewed(&self.disk, bytes);
        }
        if let Some(trial) = trial {
            match self.changed_by_radio(&bytes, &self.disk, trial)? {
                None => return Ok(RadioContents::Refused),
                Some(changes) if !changes.is_empty() => {
                    return Ok(RadioContents::NotKept(changes));
                }
                Some(_) => {}
            }
        }
        Ok(RadioContents::Good(bytes))
    }
}

fn calibration(bytes: &[u8]) -> Meaning {
    let lines = split_lines(bytes);
    let nodes = parse(&lines);
    let calibration = find(&nodes, CALIBRATION).map_or(&[][..], |node| &node.children);
    meaning(calibration, &lines, &|_, value| Some(value))
}
