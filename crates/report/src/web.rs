// SPDX-License-Identifier: GPL-3.0-or-later

//! Writes a report as a web page, all in one file.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use tx_workshop_model::CustomCurve;

use crate::choices::Choices;
use crate::content::{Block, Cell, Drawing, Fact, Report, Section, Table, curve_line};
use crate::picture::Picture;
use crate::text::is_number;

/// The app's style sheet, with help for changing it.
pub const LOOK: &str = include_str!("web/look.css");

/// Text for between two tags or in an attribute with double quotes. Names come
/// from files, so nothing in them may become a part of the page.
struct Safe<'a>(&'a str);

impl std::fmt::Display for Safe<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for letter in self.0.chars() {
            match letter {
                '&' => f.write_str("&amp;")?,
                '<' => f.write_str("&lt;")?,
                '>' => f.write_str("&gt;")?,
                '"' => f.write_str("&quot;")?,
                '\'' => f.write_str("&#39;")?,
                letter if letter.is_control() => f.write_char(' ')?,
                letter => f.write_char(letter)?,
            }
        }
        Ok(())
    }
}

macro_rules! add {
    ($page:expr, $($text:tt)*) => {{
        // Writing to a `String` doesn't fail.
        let _ = write!($page, $($text)*);
    }};
}

/// `own_look` is a style sheet of the person, which goes after the app's.
pub fn write(report: &Report, choices: &Choices, own_look: &str, title: &str) -> String {
    let mut page = String::new();
    // Nothing in the page can run or be loaded from elsewhere, whatever the names
    // and the person's style sheet say.
    add!(
        page,
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         img-src data:; font-src data:; style-src 'unsafe-inline'; base-uri 'none'; \
         form-action 'none'\">\n\
         <meta name=\"viewport\" content=\"width=device-width\">\n\
         <title>{}</title>\n<style>\n{LOOK}\n:root {{ --accent: {}; --scale: {}; }}\n\
         @page {{ size: {}; }}\n</style>\n",
        Safe(title),
        choices.colour,
        choices.text_size.scale(),
        choices.paper.name(),
    );
    if !own_look.trim().is_empty() {
        // The slash means the same in a style sheet with the other sign before it,
        // but can't end the element.
        let own_look = own_look.replace("</", "<\\/");
        add!(page, "<style>\n{own_look}\n</style>\n");
    }
    add!(page, "</head>\n<body>\n<main>\n<header>\n");
    if let Some(file) = report.picture.as_ref().and_then(Picture::to_png) {
        let file = BASE64_STANDARD.encode(file);
        add!(
            page,
            "<img alt=\"The model's picture\" src=\"data:image/png;base64,{file}\">\n"
        );
    }
    if !report.title.is_empty() {
        add!(page, "<h1>{}</h1>\n", Safe(&report.title));
    }
    if !report.subtitle.is_empty() {
        add!(
            page,
            "<p class=\"subtitle\">{}</p>\n",
            Safe(&report.subtitle)
        );
    }
    facts(&mut page, "", &report.facts);
    add!(page, "</header>\n");
    for own in &report.sections {
        section(&mut page, own);
    }
    add!(page, "</main>\n</body>\n</html>\n");
    page
}

/// A name for a section that a style sheet can use, such as `global-variables`.
fn id(title: &str) -> String {
    let words = title.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").to_ascii_lowercase()
}

fn section(page: &mut String, section: &Section) {
    match id(&section.title).as_str() {
        "" => add!(page, "<section>\n"),
        id => add!(page, "<section id=\"{id}\">\n"),
    }
    if !section.title.is_empty() {
        add!(page, "<h2>{}</h2>\n", Safe(&section.title));
    }
    for block in &section.blocks {
        match block {
            Block::Facts { title, facts: own } => facts(page, title, own),
            Block::Table(own) => table(page, own),
            Block::Curves(own) => curves(page, own),
            Block::Note(text) => {
                add!(page, "<p class=\"note\">{}</p>\n", Safe(text));
            }
        }
    }
    add!(page, "</section>\n");
}

fn facts(page: &mut String, title: &str, facts: &[Fact]) {
    if facts.is_empty() {
        return;
    }
    add!(page, "<div class=\"group\">\n");
    if !title.is_empty() {
        add!(page, "<h3>{}</h3>\n", Safe(title));
    }
    add!(page, "<dl>\n");
    for Fact { label, value } in facts {
        add!(
            page,
            "<div><dt>{}</dt><dd>{}</dd></div>\n",
            Safe(label),
            Safe(value)
        );
    }
    add!(page, "</dl>\n</div>\n");
}

fn cell(page: &mut String, tag: &str, class: &str, cell: &Cell) {
    let quiet = if cell.is_quiet { " quiet" } else { "" };
    let class = format!("{class}{quiet}");
    let class = match class.trim() {
        "" => String::new(),
        class => format!(" class=\"{class}\""),
    };
    add!(page, "<{tag}{class}>{}", Safe(&cell.text));
    if !cell.name.is_empty() {
        let space = if cell.text.is_empty() { "" } else { " " };
        add!(
            page,
            "{space}<span class=\"name\">{}</span>",
            Safe(&cell.name)
        );
    }
    let end = tag.split(' ').next().unwrap_or(tag);
    add!(page, "</{end}>");
}

fn table(page: &mut String, table: &Table) {
    add!(page, "<table>\n");
    if !table.title.is_empty() {
        add!(page, "<caption>{}</caption>\n", Safe(&table.title));
    }
    add!(page, "<thead><tr>");
    for title in &table.columns {
        // A heading without text would be read out as one.
        match title.is_empty() {
            true => add!(page, "<td></td>"),
            false => add!(page, "<th scope=\"col\">{}</th>", Safe(title)),
        }
    }
    add!(page, "</tr></thead>\n");
    // One body for each thing, so that its rows stay together on paper.
    let mut rows = table.rows.iter().peekable();
    while let Some(first) = rows.next() {
        let mut own = vec![first];
        while let Some(next) = rows.next_if(|next| next.continues) {
            own.push(next);
        }
        add!(page, "<tbody>\n");
        for (place, row) in own.iter().enumerate() {
            add!(page, "<tr>");
            let mut cells = row.cells.iter();
            if place == 0
                && let Some(title) = cells.next()
            {
                let tag = format!("th scope=\"rowgroup\" rowspan=\"{}\"", own.len());
                cell(page, &tag, "", title);
            } else {
                cells.next();
            }
            for own in cells {
                // A number stays on one line with its sign and unit.
                let class = if is_number(&own.text) { "number" } else { "" };
                cell(page, "td", class, own);
            }
            add!(page, "</tr>\n");
        }
        add!(page, "</tbody>\n");
    }
    add!(page, "</table>\n");
}

fn curves(page: &mut String, curves: &[Drawing]) {
    add!(page, "<div class=\"curves\">\n");
    for drawing in curves {
        add!(page, "<figure><figcaption>");
        cell(page, "strong", "", &drawing.title);
        add!(page, "</figcaption>");
        curve(page, &drawing.curve);
        for note in &drawing.notes {
            add!(page, "<p class=\"note\">{}</p>", Safe(note));
        }
        add!(page, "</figure>\n");
    }
    add!(page, "</div>\n");
}

/// A curve from -100% to 100% in both directions.
fn curve(page: &mut String, curve: &CustomCurve) {
    add!(
        page,
        "<svg viewBox=\"-106 -106 212 212\" aria-hidden=\"true\">"
    );
    for part in [-100, -50, 0, 50, 100] {
        let class = if part == 0 { "middle" } else { "grid" };
        add!(
            page,
            "<path class=\"{class}\" d=\"M-100 {part}H100M{part} -100V100\"/>"
        );
    }
    let place = |(across, up): (f64, f64)| (across.clamp(-100., 100.), -up.clamp(-100., 100.));
    let (points, line) = curve_line(curve);
    add!(page, "<polyline points=\"");
    for (x, y) in line.into_iter().map(place) {
        add!(page, "{x:.1},{y:.1} ");
    }
    add!(page, "\"/>");
    for (x, y) in points.into_iter().map(place) {
        add!(page, "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3.5\"/>");
    }
    add!(page, "</svg>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_is_a_whole_style_sheet() {
        let mut rules = String::new();
        for part in LOOK.split("/*") {
            let rest = part.split_once("*/").map_or(part, |(_, rest)| rest);
            rules.push_str(rest);
        }
        // A comment that ends too late or too early would hide rules.
        assert!(!rules.contains("*/"));
        assert!(rules.trim_start().starts_with(":root {"));
        for rule in ["body {", "table {", "@media screen {", "@media print {"] {
            assert!(rules.contains(&format!("\n{rule}")), "{rule}");
        }
        assert_eq!(rules.matches('{').count(), rules.matches('}').count());
        assert!(!LOOK.contains("</"));
    }
}
