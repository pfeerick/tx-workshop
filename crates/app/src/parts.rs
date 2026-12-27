// SPDX-License-Identifier: GPL-3.0-or-later

//! Comparing and copying the editable parts of a model.

use tx_workshop_model::{Error, Model, Part};

/// The parts in which two copies differ. This leaves out those that can't be
/// edited in one of them, since nobody can have changed them here.
pub fn differing(a: &Model, b: &Model) -> Vec<Part> {
    let mut parts = a.differences(b);
    parts.retain(|part| a.problem(*part).is_none() && b.problem(*part).is_none());
    parts
}

/// The parts that the app can edit in this model.
pub fn editable(model: &Model) -> Vec<Part> {
    let mut parts = Part::ALL.to_vec();
    parts.retain(|part| model.problem(*part).is_none());
    parts
}

/// Takes over these parts of another copy, and nothing else.
pub fn take(model: &mut Model, parts: &[Part], from: &Model) -> Result<(), Error> {
    (parts.iter()).try_for_each(|part| model.replace_part(*part, from))
}

/// A list for in a sentence, such as `mixes and outputs`.
pub fn names(parts: &[Part]) -> String {
    joined(&parts.iter().map(Part::to_string).collect::<Vec<_>>())
}

pub fn joined(texts: &[String]) -> String {
    match texts {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}
