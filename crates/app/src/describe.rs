// SPDX-License-Identifier: GPL-3.0-or-later

//! Mixes in words.

use tx_workshop_model::{Amount, Mix, Model, Multiplex, SourceNames, TimeUnit};

use crate::times::seconds;

/// A mix with the texts that need the names that the person gave to sources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub mix: Mix,
    /// The first line of its channel, which sets the value.
    pub first: bool,
    /// The source's own name, such as `I01`.
    pub source: String,
    /// The name that the person gave the source.
    pub source_name: Option<String>,
    pub weight: String,
    pub offset: String,
    /// The condition. `None` if the mix is always on.
    pub switch: Option<String>,
}

/// `radio_names` are the ones in the radio's settings.
pub fn lines(model: &Model, radio_names: &SourceNames) -> Vec<Line> {
    let names = model.source_names(radio_names);
    let amount = |amount: &Amount| match amount {
        Amount::Percent(percent) => format!("{percent}%"),
        Amount::Source(source) => names.label(source),
    };
    let mut previous = None;
    model
        .mixes()
        .into_iter()
        .map(|mix| Line {
            first: previous.replace(mix.channel) != Some(mix.channel),
            source: names.own_label(&mix.source),
            source_name: names.get(&mix.source.kind).map(str::to_owned),
            weight: amount(&mix.weight),
            offset: amount(&mix.offset),
            switch: (!mix.switch.is_none()).then(|| names.switch_label(&mix.switch)),
            mix,
        })
        .collect()
}

pub fn channel(channel: Option<u32>) -> String {
    channel.map_or("No channel".into(), |channel| format!("CH{}", channel + 1))
}

/// How a line combines with the ones above it.
pub fn combine(line: &Line) -> String {
    if line.first {
        return "Sets".into();
    }
    match &line.mix.multiplex {
        Multiplex::Add => "Adds".into(),
        Multiplex::Multiply => "Multiplies".into(),
        Multiplex::Replace => "Replaces".into(),
        Multiplex::Unknown(text) if text.is_empty() => "Not set".into(),
        Multiplex::Unknown(text) => text.clone(),
    }
}

/// The settings that most mixes leave alone, one text for each that is used.
pub fn extras(mix: &Mix) -> Vec<String> {
    let mut extras = Vec::new();
    extras.extend(flight_modes(&mix.flight_modes));
    let pair = |name, up, down, unit: TimeUnit| {
        let part = |label, time| (time != 0).then(|| format!("{label} {} s", seconds(time, unit)));
        let parts: Vec<_> = [part("up", up), part("down", down)]
            .into_iter()
            .flatten()
            .collect();
        (!parts.is_empty()).then(|| format!("{name} {}", parts.join(", ")))
    };
    extras.extend(pair("Delay", mix.delay_up, mix.delay_down, mix.delay_unit));
    extras.extend(pair("Slow", mix.speed_up, mix.speed_down, mix.speed_unit));
    if !mix.includes_trim {
        extras.push("No trim".into());
    }
    if mix.warning != 0 {
        extras.push(format!("Warning sound {}", mix.warning));
    }
    if mix.has_curve {
        extras.push("Curve".into());
    }
    extras
}

/// `None` if the mix works in every flight mode.
fn flight_modes(modes: &[bool]) -> Option<String> {
    let list = |wanted: bool| -> Vec<String> {
        (modes.iter().enumerate())
            .filter(|(_, on)| **on == wanted)
            .map(|(mode, _)| format!("FM{mode}"))
            .collect()
    };
    let (on, off) = (list(true), list(false));
    if off.is_empty() {
        None
    } else if on.is_empty() {
        Some("Off in every flight mode".into())
    } else if on.len() <= off.len() {
        Some(format!("Only in {}", on.join(", ")))
    } else {
        Some(format!("Not in {}", off.join(", ")))
    }
}

/// The whole mix on one line.
pub fn summary(line: &Line) -> String {
    let mix = &line.mix;
    let source = match &line.source_name {
        Some(name) => format!("{} {name}", line.source),
        None => line.source.clone(),
    };
    let mut parts = vec![format!("{} {source} × {}", combine(line), line.weight)];
    if mix.offset != Amount::Percent(0) {
        parts.push(format!("offset {}", line.offset));
    }
    if let Some(switch) = &line.switch {
        parts.push(format!("when {switch}"));
    }
    parts.extend(extras(mix));
    if !mix.name.is_empty() {
        parts.push(format!("“{}”", mix.name));
    }
    parts.join(", ")
}

/// A channel whose mixes differ between two copies of a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub channel: String,
    pub mine: Vec<String>,
    pub theirs: Vec<String>,
}

/// The channels that differ. Empty if the only difference is in something the
/// app doesn't show, such as the settings of a curve.
pub fn differences(mine: &[Line], theirs: &[Line]) -> Vec<Difference> {
    let summaries = |lines: &[Line], channel| -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.mix.channel == channel)
            .map(summary)
            .collect()
    };
    let mut channels: Vec<_> = mine.iter().chain(theirs).map(|l| l.mix.channel).collect();
    channels.sort_by_key(|channel| channel.unwrap_or(u32::MAX));
    channels.dedup();
    channels
        .into_iter()
        .map(|number| Difference {
            channel: channel(number),
            mine: summaries(mine, number),
            theirs: summaries(theirs, number),
        })
        .filter(|difference| difference.mine != difference.theirs)
        .collect()
}

#[cfg(test)]
mod tests {
    use tx_workshop_model::RadioSettings;

    use super::*;

    // Written for this test. Nothing in it comes from a radio.
    const MODEL: &str = "\
header:
  name: Test
expoData:
  - chn: 0
    name: A line
inputNames:
  0:
    val: Roll
mixData:
  - destCh: 0
    srcRaw: I0
    weight: 100
    mltpx: ADD
  - destCh: 0
    srcRaw: SA
    weight: gv(0)
    offset: -5
    mltpx: MUL
    swtch: SB2
    flightModes: 011111111
    delayUp: 5
    speedDown: 12
    speedPrec: 1
    carryTrim: 1
    mixWarn: 2
    name: Extra
";

    fn model(text: &str) -> Vec<Line> {
        let radio = "switchConfig:\n  SA:\n    name: Flaps\n  SB:\n    name: \"\"\n";
        let radio = RadioSettings::from_bytes(radio.as_bytes());
        lines(&Model::from_bytes("model1.yml", text.into()), radio.names())
    }

    #[test]
    fn describes_every_setting() {
        let lines = model(MODEL);
        assert_eq!(summary(&lines[0]), "Sets I01 Roll × 100%");
        assert_eq!(
            summary(&lines[1]),
            "Multiplies SA Flaps × GV1, offset -5%, when SB↓, Only in FM0, Delay up 0.5 s, \
             Slow down 0.12 s, No trim, Warning sound 2, “Extra”"
        );
    }

    #[test]
    fn lists_only_channels_that_differ() {
        let mine = model(MODEL);
        let theirs = model(&MODEL.replace("weight: 100", "weight: 80"));
        assert_eq!(differences(&mine, &mine), []);
        let differences = differences(&mine, &theirs);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].channel, "CH1");
        assert_eq!(differences[0].theirs[0], "Sets I01 Roll × 80%");
    }
}
