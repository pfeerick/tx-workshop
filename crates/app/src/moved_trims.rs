// SPDX-License-Identifier: GPL-3.0-or-later

//! The trims that were moved on the simulated radio. It saves its model after
//! each press of a trim button, so asking what to do about it as for other
//! changes would be in the way.

use tx_workshop_model::{Error, FlightModeEdit, MAX_EXTENDED_TRIM, MAX_TRIM, Model, RadioType};

use crate::session::RadioChanges;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovedTrim {
    flight_mode: u8,
    trim: usize,
    from: i32,
    to: i32,
}

impl MovedTrim {
    /// Where the trim is in this model.
    fn value(self, model: &Model) -> Option<i32> {
        let modes = model.flight_modes();
        let trims = &modes.get(usize::from(self.flight_mode))?.trims;
        Some(trims.get(self.trim)?.value)
    }

    /// Whether this model has it where it was moved to.
    pub fn is_in(self, model: &Model) -> bool {
        self.value(model) == Some(self.to)
    }

    /// Whether this model still has it where it was before.
    pub fn is_untouched_in(self, model: &Model) -> bool {
        self.value(model) == Some(self.from)
    }
}

/// The trims that were moved since the radio got `sent`, if nothing else was
/// changed on the radio.
pub fn only_moved(sent: &Model, changes: &RadioChanges) -> Vec<MovedTrim> {
    if !sent.only_trims_differ(&changes.model) {
        return Vec::new();
    }
    let modes = sent.flight_modes().into_iter();
    let modes = (0..).zip(modes.zip(changes.model.flight_modes()));
    let trims = modes.flat_map(|(flight_mode, (sent, now))| {
        let trims = sent.trims.into_iter().zip(now.trims).enumerate();
        trims.map(move |(trim, (sent, now))| MovedTrim {
            flight_mode,
            trim,
            from: sent.value,
            to: now.value,
        })
    });
    trims.filter(|trim| trim.from != trim.to).collect()
}

/// Moves the trims in this model too, as far as it lets them go. It may no longer
/// have the extended trims that the radio's copy has.
pub fn put_in(model: &mut Model, moved: &[MovedTrim], radio: &RadioType) -> Result<(), Error> {
    let furthest = match model.extended_trims() {
        true => MAX_EXTENDED_TRIM,
        false => MAX_TRIM,
    };
    moved.iter().try_for_each(|moved| {
        let to = moved.to.clamp(-furthest, furthest);
        let edit = FlightModeEdit::TrimValue(moved.trim, to);
        model.edit_flight_mode(moved.flight_mode, edit, radio)
    })
}
