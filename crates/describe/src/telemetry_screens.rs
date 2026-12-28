// SPDX-License-Identifier: GPL-3.0-or-later

//! Telemetry screens in words.

use tx_workshop_model::{TelemetryScreen, TelemetryScreenKind};

use crate::Described;
use crate::number::Format;

pub fn kind_name(kind: Option<TelemetryScreenKind>) -> &'static str {
    match kind {
        Some(TelemetryScreenKind::None) => "None",
        Some(TelemetryScreenKind::Values) => "Values",
        Some(TelemetryScreenKind::Bars) => "Bars",
        Some(TelemetryScreenKind::Script) => "Script",
        None => "Unknown",
    }
}

pub fn contents(screen: &TelemetryScreen, model: &Described) -> String {
    let texts: Vec<_> = match screen {
        TelemetryScreen::Values(lines) => {
            let sources = lines.iter().flatten().filter(|source| !source.is_none());
            sources.map(|source| model.names.label(source)).collect()
        }
        TelemetryScreen::Bars(bars) => {
            let bars = bars.iter().filter(|bar| !bar.source.is_none());
            bars.map(|bar| {
                let format = Format::of_source(&bar.source, model);
                format!(
                    "{} from {} to {}",
                    model.names.label(&bar.source),
                    format.with_unit(bar.left),
                    format.with_unit(bar.right)
                )
            })
            .collect()
        }
        TelemetryScreen::Script(file) if !file.is_empty() => vec![file.clone()],
        _ => Vec::new(),
    };
    match texts.is_empty() {
        true => "---".into(),
        false => texts.join(", "),
    }
}

pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let screens = (1..).zip(&model.telemetry_screens);
    let texts = screens.map(|(number, screen)| {
        let text = match screen {
            TelemetryScreen::None => "None".into(),
            _ => format!("{}: {}", kind_name(screen.kind()), contents(screen, model)),
        };
        (number, format!("Screen {number}"), text)
    });
    texts.collect()
}
