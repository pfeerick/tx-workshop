// SPDX-License-Identifier: GPL-3.0-or-later

//! Main screens and the top bar in words.

use tx_workshop_model::{MainScreen, ScreenBar, ScreenLayout, Widget, WidgetValue};

use crate::Described;

pub fn layout_name(layout: Option<ScreenLayout>) -> &'static str {
    layout.map_or("Unknown", ScreenLayout::label)
}

pub fn value_text(value: &WidgetValue, model: &Described) -> String {
    match value {
        WidgetValue::Number(number) => number.to_string(),
        WidgetValue::Count(number) => number.to_string(),
        WidgetValue::OnOff(on) => if *on { "on" } else { "off" }.into(),
        WidgetValue::Text(text) => format!("“{text}”"),
        WidgetValue::Source(source) => model.names.label(source),
        WidgetValue::Colour(colour) => colour.label(),
        WidgetValue::Unknown => "?".into(),
    }
}

pub fn widget_text(widget: Option<&Widget>, model: &Described) -> String {
    let Some(widget) = widget else {
        return "---".into();
    };
    let values = widget.values.iter().flatten();
    let values: Vec<_> = values.map(|value| value_text(value, model)).collect();
    match values.is_empty() {
        true => widget.name.clone(),
        false => format!("{} ({})", widget.name, values.join(", ")),
    }
}

/// Everything on the page in words, to compare two versions of a model.
pub fn summaries(model: &Described) -> Vec<(u8, String, String)> {
    let screens = (1..).zip(&model.main_screens).map(|(number, screen)| {
        let mut texts = vec![layout_name(screen.layout).to_owned()];
        let bars = ScreenBar::ALL.into_iter();
        texts.extend(
            bars.filter(|bar| is_on(screen, *bar))
                .map(|bar| bar_name(bar).into()),
        );
        let panels = screen.options.panels.iter().filter(|panel| panel.is_on);
        texts.extend(panels.map(|panel| format!("Background {}", panel.colour.label())));
        let widgets = screen.widgets.iter();
        texts.extend(widgets.map(|widget| widget_text(widget.as_ref(), model)));
        if screen.hidden_widgets > 0 {
            texts.push(format!("{} hidden", screen.hidden_widgets));
        }
        (number, format!("Screen {number}"), texts.join(", "))
    });
    let top = model.top_bar.iter().map(|place| {
        let text = widget_text(place.widget.as_ref(), model);
        match place.size {
            1 => text,
            size => format!("{text} over {size} places"),
        }
    });
    let top: Vec<_> = top.collect();
    let top = (!top.is_empty()).then(|| (u8::MAX, "Top bar".into(), top.join(", ")));
    screens.chain(top).collect()
}

pub fn bar_name(bar: ScreenBar) -> &'static str {
    match bar {
        ScreenBar::TopBar => "Top bar",
        ScreenBar::FlightMode => "Flight mode",
        ScreenBar::Sliders => "Sliders",
        ScreenBar::Trims => "Trims",
        ScreenBar::Mirrored => "Mirror",
    }
}

pub fn is_on(screen: &MainScreen, bar: ScreenBar) -> bool {
    let options = &screen.options;
    match bar {
        ScreenBar::TopBar => options.top_bar,
        ScreenBar::FlightMode => options.flight_mode,
        ScreenBar::Sliders => options.sliders,
        ScreenBar::Trims => options.trims,
        ScreenBar::Mirrored => options.is_mirrored,
    }
}
