// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;

use crate::card::Card;
use crate::error::Error;
use crate::module_type::ModuleType;
use crate::radio::{RadioSettings, order_of_channels, with_settings};
use crate::radios::RadioType;

/// What to choose for a new card. The radio's own defaults are the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCard {
    /// What the sticks control, from 0 for mode 1 to 3 for mode 4. It means
    /// nothing on a radio for cars.
    pub stick_mode: u8,
    /// A place in [`NewCard::channel_orders`]. New models follow it too.
    pub channel_order: u8,
    /// One of [`RadioType::internal_modules`], or `None`. It has to be the one
    /// that is really in the radio. Models can turn on no other.
    pub internal_module: Option<ModuleType>,
}

impl NewCard {
    /// What the radio itself starts with.
    pub fn usual(radio: &RadioType) -> NewCard {
        NewCard {
            stick_mode: 0,
            channel_order: 0,
            internal_module: radio.modules.usual_internal,
        }
    }

    /// The orders that the sticks can have on the first channels, such as
    /// `TAER`.
    pub fn channel_orders(radio: &RadioType) -> Vec<String> {
        (0..).map_while(|n| order_of_channels(n, radio)).collect()
    }
}

impl Card {
    /// Sets up a card that a simulated radio has just made. The radio has to
    /// run with it once more, to make the first model in the chosen order.
    ///
    /// This removes the model that is there, so it refuses a card with more than
    /// one. Only use it on a temporary card.
    pub fn set_up_new(&self, radio: &RadioType, choices: &NewCard) -> Result<(), Error> {
        if choices.stick_mode > 3 {
            return Err(Error::BadValue("the stick mode must be from 1 to 4"));
        }
        if order_of_channels(choices.channel_order, radio).is_none() {
            return Err(Error::BadValue("the radio doesn't have this channel order"));
        }
        let offered = radio.internal_modules();
        if (choices.internal_module).is_some_and(|module| !offered.contains(&module)) {
            return Err(Error::BadValue(
                "the radio can't have this built-in transmitter",
            ));
        }
        let path = self.settings_path();
        let bytes = fs::read(&path).map_err(|e| Error::io(&path, e))?;
        if RadioSettings::from_bytes(&bytes).board() != Some(radio.board) {
            return Err(Error::BadValue("the card is another radio's"));
        }
        let models = self.model_files()?;
        if models.len() > 1 {
            return Err(Error::BadValue("this isn't a new card"));
        }
        let stick_mode = match radio.is_for_cars() {
            true => 0,
            false => choices.stick_mode,
        };
        let module = (choices.internal_module).map_or("TYPE_NONE", ModuleType::name_in_file);
        let changed = with_settings(
            &bytes,
            &[
                ("stickMode", &stick_mode.to_string()),
                ("templateSetup", &choices.channel_order.to_string()),
                ("internalModule", module),
            ],
        );
        fs::write(&path, changed).map_err(|e| Error::io(&path, e))?;
        for model in models {
            let path = self.model_path(&model)?;
            fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
        }
        Ok(())
    }
}
