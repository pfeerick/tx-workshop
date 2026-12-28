// SPDX-License-Identifier: GPL-3.0-or-later

//! Trying a new `radio.yml` in a simulated radio before a card gets it.

use crate::error::Error;
use crate::radio::{MODEL_NUMBER, RadioSettings, Setting, with_settings};
use crate::radio_fields::{Kind, kind_of};
use crate::radio_file::{RadioChange, RadioDifference, RadioFile, is_selected_model};
use crate::special_function::SPECIAL_FUNCTION_DATA;

/// Starts a simulated radio with the contents of a `radio.yml`, and returns what
/// the radio saved, or `None` if it refused the file. `WorkingCard::try_settings`
/// in the simulator crate does this.
pub type RadioTrial<'a> =
    dyn Fn(&[u8]) -> Result<Option<Vec<u8>>, Box<dyn std::error::Error + Send + Sync>> + 'a;

/// What the radio writes for itself, and what depends on the model in the trial.
const WRITTEN_BY_RADIO: [&str; 7] = [
    "checksum",
    "manuallyEdited",
    "semver",
    "board",
    "globalTimer",
    "currModelFilename",
    MODEL_NUMBER,
];

impl RadioFile {
    /// What a simulated radio changes by itself in `new`, or `None` if it refuses
    /// that. Leaves out what it also changes in `old`: the simulator can have
    /// other firmware than the radio, so that doesn't come from the new settings.
    pub(crate) fn changed_by_radio(
        &self,
        new: &[u8],
        old: &[u8],
        trial: &RadioTrial,
    ) -> Result<Option<Vec<RadioChange>>, Error> {
        let Some((mut changes, new_saved)) = self.changed_in(new, trial)? else {
            return Ok(None);
        };
        if !changes.is_empty() {
            // Without its checksum, because the simulator can refuse one that the
            // radio accepts.
            let old = with_settings(old, &[]);
            let Some((usual, old_saved)) = self.changed_in(&old, trial)? else {
                return Ok(Some(changes));
            };
            for usual in usual {
                let is_same =
                    |it: &&mut RadioChange| it.group == usual.group && it.unit == usual.unit;
                for change in changes.iter_mut().filter(is_same) {
                    let is_new = |it: &RadioDifference| !usual.differences.contains(it);
                    change.differences.retain(is_new);
                }
            }
            // The same lines can have another readable text, for example with the
            // new name of a knob.
            let [new, old] = [new, &old].map(|file| self.with_bytes(file.to_vec()));
            let is_usual = |change: &RadioChange| {
                let is_same = |one: &RadioFile, other: &RadioFile| {
                    one.written(&change.unit) == other.written(&change.unit)
                };
                !change.unit.is_empty() && is_same(&new, &old) && is_same(&new_saved, &old_saved)
            };
            changes.retain(|change| !change.differences.is_empty() && !is_usual(change));
        }
        Ok(Some(changes))
    }

    /// What a simulated radio changes in a file, and the file that it saves.
    fn changed_in(
        &self,
        file: &[u8],
        trial: &RadioTrial,
    ) -> Result<Option<(Vec<RadioChange>, RadioFile)>, Error> {
        let Some(saved) = trial(file).map_err(Error::NotTried)? else {
            return Ok(None);
        };
        let settings = RadioSettings::from_bytes(file);
        let saved_settings = RadioSettings::from_bytes(&saved);
        let given = self.with_bytes(file.to_vec());
        let saved = self.with_bytes(saved);
        if saved.board() != given.board() {
            let reason = "the simulator is of another radio";
            return Err(Error::NotTried(reason.into()));
        }
        if saved.is_damaged() {
            let reason = "the simulated radio didn't save its settings in full";
            return Err(Error::NotTried(reason.into()));
        }
        let mut changes = given.changes_in_simulator(&given, &saved);
        // No model is on the card for the trial.
        changes.retain(|change| !is_selected_model(&change.unit));
        for change in &mut changes {
            change.is_conflict = false;
        }
        for group in settings.groups() {
            compare(
                &group.settings,
                None,
                group.title,
                &saved_settings,
                &mut changes,
            );
        }
        Ok(Some((changes, saved)))
    }
}

/// Adds what `saved` has another value for, or none, of the settings that this
/// library doesn't change, such as the calibration.
fn compare(
    settings: &[Setting],
    parent: Option<&Setting>,
    group: &'static str,
    saved: &RadioSettings,
    all: &mut Vec<RadioChange>,
) {
    let mut differences = Vec::new();
    for setting in settings {
        compare(&setting.children, Some(setting), group, saved, all);
        let path: Vec<_> = setting.path.iter().map(String::as_str).collect();
        let is_compared = path[0] == SPECIAL_FUNCTION_DATA.key
            || kind_of(&path).is_some_and(|kind| !matches!(kind, Kind::Shown(_)));
        let after = saved.setting(&path).map(|setting| &*setting.value);
        if !setting.children.is_empty()
            || is_compared
            || WRITTEN_BY_RADIO.contains(&path[0])
            || after == Some(&setting.value)
        {
            continue;
        }
        let (before, after) = match setting.is_private() {
            true => ("(private)", "(another)"),
            false => (&*setting.value, after.unwrap_or_default()),
        };
        differences.push(RadioDifference {
            label: setting.label.clone(),
            before: before.to_owned(),
            after: after.to_owned(),
        });
    }
    if !differences.is_empty() {
        all.push(RadioChange {
            group,
            name: parent.map(|parent| parent.label.clone()),
            differences,
            is_conflict: false,
            unit: parent.map(|parent| parent.path.clone()).unwrap_or_default(),
        });
    }
}
