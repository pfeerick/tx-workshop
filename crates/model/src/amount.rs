// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::Error;
use crate::item::normal_number;
use crate::names::{Source, SourceKind, Support};
use crate::radios::RadioType;
use crate::source_number::misread_output;

/// A setting that is either a percentage or the value of a source, such as a
/// weight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Amount {
    Percent(i32),
    Source(Source),
}

impl Amount {
    pub(crate) fn parse(text: &str) -> Self {
        if text.is_empty() {
            return Amount::Percent(0);
        }
        match text.parse() {
            Ok(percent) => Amount::Percent(percent),
            Err(_) => Amount::Source(Source::parse_amount(text)),
        }
    }

    pub(crate) fn code(&self) -> String {
        match self {
            Amount::Percent(percent) => percent.to_string(),
            Amount::Source(source) => source.to_string(),
        }
    }

    /// `error` is for a percentage that is further than `limit` from 0.
    pub(crate) fn check(&self, limit: i32, error: &'static str) -> Result<(), Error> {
        match self {
            Amount::Percent(p) if !(-limit..=limit).contains(p) => Err(Error::BadValue(error)),
            Amount::Source(source) => check_amount_source(source),
            _ => Ok(()),
        }
    }

    pub(crate) fn missing_source(&self, radio: &RadioType) -> Option<String> {
        match self {
            Amount::Source(source) if source.support(radio) == Support::Missing => {
                Some(source.to_string())
            }
            _ => None,
        }
    }

    /// Whether `saved` is what the radio makes of this when it saves it.
    pub(crate) fn is_after_saving(&self, saved: &Amount, radio: &RadioType) -> bool {
        match (self, saved) {
            (Amount::Source(given), Amount::Source(saved)) => {
                source_after_saving(given, saved, radio)
            }
            _ => self == saved,
        }
    }
}

pub(crate) fn check_amount_source(source: &Source) -> Result<(), Error> {
    if source.is_none() || !source.is_writable() {
        return Err(Error::BadValue("not a source to take a value from"));
    }
    Ok(())
}

pub(crate) fn source_after_saving(given: &Source, saved: &Source, radio: &RadioType) -> bool {
    given == saved
        || match given.support(radio) {
            Support::Available => false,
            // It becomes a source of another kind, such as a timer.
            Support::Missing if matches!(given.kind, SourceKind::GlobalVariable(_)) => {
                matches!(
                    saved.kind,
                    SourceKind::Unknown(_)
                        | SourceKind::Battery
                        | SourceKind::Clock
                        | SourceKind::Timer(_)
                )
            }
            // The radio goes by its number, so it becomes what has that number here.
            Support::Missing if matches!(given.kind, SourceKind::ScriptOutput { .. }) => {
                misread_output(given, radio).as_ref() == Some(saved) || saved.is_empty()
            }
            _ => saved.is_none() || saved.is_empty(),
        }
}

/// The usual form of an amount. `None` if leaving it out means the same.
pub(crate) fn normal_amount(text: &str) -> Option<Vec<u8>> {
    match Amount::parse(text) {
        Amount::Source(Source {
            kind: SourceKind::Unknown(_),
            ..
        }) => normal_number(text),
        amount => normal_number(&amount.code()),
    }
}
