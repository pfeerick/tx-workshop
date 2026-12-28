// SPDX-License-Identifier: GPL-3.0-or-later

//! Putting back the copies of models that were made before the app changed them.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::card::{Card, ModelEntry, yml_files};
use crate::error::Error;
use crate::model::Model;
use crate::radio_backup::RadioBackups;
use crate::storage::{Replacement, read_all_settled, replace_all_and_check};

/// Copies of models that were made together, for example before the radio's
/// settings got another owner's ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelBackup {
    pub folder: PathBuf,
    pub made_at: SystemTime,
    /// By the number of their files.
    pub models: Vec<CopiedModel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiedModel {
    /// As it was then, except that nothing says when it was last selected.
    pub model: ModelEntry,
    pub on_card: CopyState,
}

/// What the card has now in the file that a copy was made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyState {
    /// The same as the copy, so there is nothing to put back.
    Same,
    /// Another version of the model, or another one whose file has that name now.
    Changed {
        model: ModelEntry,
        /// Whether the file has an ID for the model's receivers and the copy has
        /// none. The radio gives the model its owner's ID then.
        loses_id: bool,
    },
    /// Nothing, for example because the model was deleted.
    Missing,
}

impl Card {
    /// The copies of this card's models, those that were made last first. Fails
    /// only if none of them can be read.
    pub fn model_backups(&self, backups: &RadioBackups) -> Result<Vec<ModelBackup>, Error> {
        let on_card = match self.models() {
            Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => Vec::new(),
            models => models?,
        };
        let language = self.label_language();
        let (mut all, mut failed) = (Vec::new(), None);
        for (made_at, folder) in backups.model_folders()? {
            let files = match yml_files(&folder) {
                Ok(files) => files,
                Err(error) => {
                    failed.get_or_insert(error);
                    continue;
                }
            };
            let models: Vec<_> = ModelEntry::read_all(&folder, files, language)
                .into_iter()
                .map(|model| CopiedModel {
                    on_card: self.state_of(&folder.join(&model.file), &on_card),
                    model,
                })
                .collect();
            if !models.is_empty() {
                all.push(ModelBackup {
                    folder,
                    made_at,
                    models,
                });
            }
        }
        match failed {
            Some(error) if all.is_empty() => Err(error),
            _ => Ok(all),
        }
    }

    fn state_of(&self, copy: &Path, on_card: &[ModelEntry]) -> CopyState {
        let is_same_file = |now: &&ModelEntry| copy.ends_with(&now.file);
        let Some(now) = on_card.iter().find(is_same_file) else {
            return CopyState::Missing;
        };
        let files = [copy, &self.models_folder().join(&now.file)].map(|path| fs::read(path).ok());
        let loses_id = match files {
            [Some(copy), Some(now)] if copy == now => return CopyState::Same,
            [Some(copy), Some(now)] => {
                let [copy, now] = [copy, now].map(|bytes| Model::from_bytes("", bytes));
                copy.registers_receivers()
                    && copy.registration_id().is_none()
                    && now.registration_id().is_some()
            }
            // Putting it back says what is wrong with the file.
            _ => false,
        };
        CopyState::Changed {
            model: now.clone(),
            loses_id,
        }
    }

    /// Puts some copies back, each in place of the card's file with the same name
    /// or as a new file. `files` has these names, such as `model1.yml`. What was
    /// changed in the models since then is lost, so this keeps a copy of each file
    /// that it replaces in `backups` too, unless there is nothing in it.
    ///
    /// Do this only while the radio is off or connected as a USB drive.
    pub fn restore_models(
        &self,
        backup: &ModelBackup,
        files: &[String],
        backups: &RadioBackups,
    ) -> Result<(), Error> {
        let files: BTreeSet<_> = files.iter().collect();
        let paths = files.iter().map(|file| self.model_path(file));
        let paths = paths.collect::<Result<Vec<_>, _>>()?;
        let there: Vec<_> = paths.iter().filter(|path| path.exists()).cloned().collect();
        let mut on_card = there.iter().zip(read_all_settled(&there)?).peekable();
        let mut changed = Vec::new();
        for path in &paths {
            let copy = backup.folder.join(path.file_name().unwrap_or_default());
            let bytes = fs::read(&copy).map_err(|e| Error::io(&copy, e))?;
            let expected = on_card.next_if(|(there, _)| *there == path);
            let expected = expected.map(|(_, bytes)| bytes);
            if expected.as_ref() != Some(&bytes) {
                changed.push(Replacement {
                    path: path.clone(),
                    bytes,
                    expected,
                });
            }
        }
        let now = SystemTime::now();
        let kept = backups.before(None, &changed, now)?;
        replace_all_and_check(&changed)?;
        backups.after(&kept, now);
        Ok(())
    }
}
