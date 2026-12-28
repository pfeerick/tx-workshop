// SPDX-License-Identifier: GPL-3.0-or-later

//! The small subset of YAML that model files use.
//!
//! A file is kept as its original lines. [`parse`] only builds an index into
//! them, so whatever nobody edits is written back byte for byte.

use std::collections::BTreeMap;
use std::ops::Range;

/// One line, with its line ending kept apart so that both survive unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub text: Vec<u8>,
    pub ending: &'static str,
}

/// A setting or a list item, pointing into the lines it was parsed from.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub line: usize,
    /// Column of the key, or of the dash for a list item.
    pub col: usize,
    /// `None` for a list item.
    pub key: Option<String>,
    /// Where the value is on the line, quotes included. `None` if it is empty.
    pub value: Option<Range<usize>>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn is_item(&self) -> bool {
        self.key.is_none()
    }

    /// If a setting appears twice, the last one counts.
    pub fn child(&self, key: &str) -> Option<&Node> {
        find(&self.children, key)
    }

    pub fn raw<'a>(&self, lines: &'a [Line]) -> &'a [u8] {
        match &self.value {
            Some(range) => &lines[self.line].text[range.clone()],
            None => b"",
        }
    }

    pub fn bytes(&self, lines: &[Line]) -> Vec<u8> {
        decode(self.raw(lines))
    }

    /// The key as it is in the file, also if it isn't text.
    pub fn key_bytes(&self, lines: &[Line]) -> Vec<u8> {
        let rest = &lines[self.line].text[self.col..];
        let colon = rest.iter().position(|&b| b == b':');
        decode(trim_end(&rest[..colon.unwrap_or_default()]))
    }

    pub fn text(&self, lines: &[Line]) -> String {
        String::from_utf8_lossy(&self.bytes(lines)).into_owned()
    }

    pub fn child_text(&self, lines: &[Line], key: &str) -> Option<String> {
        self.child(key).map(|node| node.text(lines))
    }

    pub fn last_line(&self) -> usize {
        self.children.last().map_or(self.line, Node::last_line)
    }
}

pub(crate) fn find<'a>(nodes: &'a [Node], key: &str) -> Option<&'a Node> {
    nodes.iter().rev().find(|n| n.key.as_deref() == Some(key))
}

/// One setting of every entry in a top-level list such as `switchConfig`, with
/// the entry's key. Leaves out empty ones.
pub(crate) fn in_each<'a>(
    lines: &'a [Line],
    nodes: &'a [Node],
    list: &str,
    setting: &'a str,
) -> impl Iterator<Item = (String, String)> + use<'a> {
    let entries = find(nodes, list).map_or(&[][..], |list| &list.children);
    entries.iter().filter_map(move |entry| {
        let text = entry.child_text(lines, setting)?;
        (!text.is_empty()).then_some((entry.key.clone()?, text))
    })
}

pub(crate) fn split_lines(bytes: &[u8]) -> Vec<Line> {
    bytes
        .split_inclusive(|&b| b == b'\n')
        .map(|line| {
            let (text, ending) = if let Some(text) = line.strip_suffix(b"\r\n") {
                (text, "\r\n")
            } else if let Some(text) = line.strip_suffix(b"\n") {
                (text, "\n")
            } else {
                (line, "")
            };
            Line {
                text: text.to_vec(),
                ending,
            }
        })
        .collect()
}

/// Joins lines, giving `ending` to any line but the last that has none.
pub(crate) fn join_lines<'a>(lines: impl Iterator<Item = &'a Line>, ending: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut unterminated = false;
    for line in lines {
        if unterminated {
            out.extend_from_slice(ending.as_bytes());
        }
        out.extend_from_slice(&line.text);
        out.extend_from_slice(line.ending.as_bytes());
        unterminated = line.ending.is_empty();
    }
    out
}

/// How many levels of settings and list items there can be inside each other. A
/// radio's files have fewer than ten. Without an end, a file made for that could
/// use up the stack.
const DEEPEST: usize = 64;

/// Builds the tree of settings. Lines that aren't settings, or are too deep, are
/// left out of the tree, but stay in `lines`.
pub(crate) fn parse(lines: &[Line]) -> Vec<Node> {
    // A stand-in parent for everything at the top level.
    let mut stack = vec![Node {
        line: 0,
        col: 0,
        key: None,
        value: None,
        children: Vec::new(),
    }];
    for (index, line) in lines.iter().enumerate() {
        let text = &line.text;
        let mut col = indent(text);
        while text.get(col) == Some(&b'-') && matches!(text.get(col + 1), None | Some(b' ')) {
            // A list may start in the same column as the setting that holds it.
            close(&mut stack, |open| {
                open.col > col || (open.col == col && (open.is_item() || open.value.is_some()))
            });
            if stack.len() > DEEPEST {
                break;
            }
            stack.push(Node {
                line: index,
                col,
                key: None,
                value: None,
                children: Vec::new(),
            });
            col += 1 + indent(&text[col + 1..]);
        }
        let rest = &text[col..];
        if rest.is_empty() || rest[0] == b'#' {
            continue;
        }
        let Some(colon) = rest.iter().position(|&b| b == b':') else {
            let on_dash_line = stack.last().is_some_and(|n| n.is_item() && n.line == index);
            if on_dash_line && stack.len() > 1 {
                stack.last_mut().expect("not empty").value = value_range(text, col);
            }
            continue;
        };
        close(&mut stack, |open| open.col >= col);
        if stack.len() > DEEPEST {
            continue;
        }
        stack.push(Node {
            line: index,
            col,
            key: Some(String::from_utf8_lossy(&decode(trim_end(&rest[..colon]))).into_owned()),
            value: value_range(text, col + colon + 1),
            children: Vec::new(),
        });
    }
    close(&mut stack, |_| true);
    stack.pop().expect("the top level stays open").children
}

fn close(stack: &mut Vec<Node>, ends: impl Fn(&Node) -> bool) {
    while stack.len() > 1 && ends(&stack[stack.len() - 1]) {
        let node = stack.pop().expect("checked above");
        stack.last_mut().expect("checked above").children.push(node);
    }
}

fn indent(text: &[u8]) -> usize {
    text.iter().take_while(|&&b| b == b' ').count()
}

fn trim_end(text: &[u8]) -> &[u8] {
    text.trim_ascii_end()
}

fn value_range(text: &[u8], from: usize) -> Option<Range<usize>> {
    let start = from + text[from..].len() - text[from..].trim_ascii_start().len();
    let end = start + trim_end(&text[start..]).len();
    if start == end {
        return None;
    }
    let end = match closing_quote(&text[start..end]) {
        Some(quote) => start + quote + 1,
        None => end,
    };
    Some(start..end)
}

fn closing_quote(value: &[u8]) -> Option<usize> {
    if value.first() != Some(&b'"') {
        return None;
    }
    let mut i = 1;
    while i < value.len() {
        match value[i] {
            b'"' => return Some(i),
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    (1..value.len()).rev().find(|&i| value[i] == b'"')
}

/// What the radio makes of the rest of a line, which can differ from
/// [`decode`]: spaces at its end belong to the text, and so does a `#`. `None`
/// if the text starts with a quote and has no other one.
pub(crate) fn as_radio_reads(rest: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(rest.len());
    let mut is_quoted = rest.first() == Some(&b'"');
    let mut i = usize::from(is_quoted);
    while i < rest.len() {
        match rest[i] {
            b'"' if is_quoted => is_quoted = false,
            b'\\'
                if is_quoted
                    && matches!(rest.get(i + 1), Some(b'b' | b't' | b'n' | b'f' | b'r')) =>
            {
                out.extend(decode(&[b"\"", &rest[i..i + 2], b"\""].concat()));
                i += 1;
            }
            b'\\' if is_quoted && rest.get(i + 1) == Some(&b'x') && i + 4 <= rest.len() => {
                out.extend(decode(&[b"\"", &rest[i..i + 4], b"\""].concat()));
                i += 3;
            }
            b'\\' => {
                out.extend(rest.get(i + 1));
                i += 1;
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    (!is_quoted).then_some(out)
}

/// The value without its quotes. An escape that the specification doesn't
/// describe is kept as it is written.
pub(crate) fn decode(raw: &[u8]) -> Vec<u8> {
    let Some(inner) = raw.strip_prefix(b"\"").and_then(|r| r.strip_suffix(b"\"")) else {
        return raw.to_vec();
    };
    let mut out = Vec::with_capacity(inner.len());
    let mut i = 0;
    while i < inner.len() {
        let simple = match inner[i..] {
            [b'\\', b'b', ..] => Some(0x08),
            [b'\\', b't', ..] => Some(b'\t'),
            [b'\\', b'n', ..] => Some(b'\n'),
            [b'\\', b'f', ..] => Some(0x0c),
            [b'\\', b'r', ..] => Some(b'\r'),
            [b'\\', byte @ (b'"' | b'\\'), ..] => Some(byte),
            [b'\\', b'x', high, low, ..] => {
                let hex = |b: u8| (b as char).to_digit(16);
                if let (Some(high), Some(low)) = (hex(high), hex(low)) {
                    out.push((high * 16 + low) as u8);
                    i += 4;
                    continue;
                }
                None
            }
            _ => None,
        };
        match simple {
            Some(byte) => {
                out.push(byte);
                i += 2;
            }
            None => {
                out.push(inner[i]);
                i += 1;
            }
        }
    }
    out
}

/// Writes a value, with quotes if asked or if it needs them.
pub(crate) fn encode(value: impl AsRef<[u8]>, quoted: bool) -> Vec<u8> {
    let value = value.as_ref();
    let plain = |b: &u8| b.is_ascii_alphanumeric() || b"_()+-.".contains(b);
    if !quoted && !value.is_empty() && value != b"-" && value.iter().all(plain) {
        return value.to_vec();
    }
    let mut out = vec![b'"'];
    for &byte in value {
        if matches!(byte, b' '..=b'~') && byte != b'"' && byte != b'\\' {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("\\x{byte:02X}").as_bytes());
        }
    }
    out.push(b'"');
    out
}

/// Sets the value at `path` below the first setting or list item in `lines`,
/// and adds whatever is missing on the way there. `step` is the indentation of
/// its direct settings, and `nested` that of everything deeper, for where there
/// is nothing yet to copy it from.
pub(crate) fn set_value(
    lines: &mut Vec<Line>,
    path: &[&str],
    value: Vec<u8>,
    style: &Style,
    (step, nested): (usize, usize),
) {
    let nodes = parse(lines);
    let Some(mut node) = nodes.first() else {
        return;
    };
    for (depth, key) in path.iter().enumerate() {
        if let Some(child) = node.child(key) {
            node = child;
            continue;
        }
        let step = if depth == 0 { step } else { nested };
        // The last one's column, because a new setting usually follows it.
        let mut col = node.children.last().map_or(node.col + step, |n| n.col);
        let mut added = Vec::new();
        for (index, key) in path[depth..].iter().enumerate() {
            let mut text = vec![b' '; col];
            text.extend_from_slice(format!("{key}:").as_bytes());
            if depth + index + 1 == path.len() {
                text.push(b' ');
                text.extend_from_slice(&value);
            }
            added.push(style.line(text));
            col += nested;
        }
        // A setting with settings of its own can't have a value too.
        if let Some(range) = &node.value {
            lines[node.line].text.truncate(range.start);
        }
        let at = place_for(node, key);
        insert_lines(lines, at, added, style);
        return;
    }
    let text = &mut lines[node.line].text;
    match &node.value {
        Some(range) => {
            text.splice(range.clone(), value);
        }
        None => {
            text.truncate(text.trim_ascii_end().len());
            text.push(b' ');
            text.extend(value);
        }
    }
}

/// The line where a new setting goes: numbers in order, anything else last.
pub(crate) fn place_for(node: &Node, key: &str) -> usize {
    let number = |key: &str| key.parse::<u32>().ok();
    let after_it = |child: &&Node| match (child.key.as_deref().and_then(number), number(key)) {
        (Some(other), Some(new)) => other > new,
        _ => false,
    };
    match node.children.iter().find(after_it) {
        Some(child) => child.line,
        None => node.last_line() + 1,
    }
}

pub(crate) fn insert_lines(lines: &mut Vec<Line>, at: usize, added: Vec<Line>, style: &Style) {
    if let Some(before) = at.checked_sub(1).and_then(|index| lines.get_mut(index))
        && before.ending.is_empty()
    {
        before.ending = style.ending;
    }
    lines.splice(at..at, added);
}

/// Indents a setting and everything below it again, keeping each line's own
/// content.
pub(crate) fn indent_again(lines: &[Line], col: usize, nested: usize, style: &Style) -> Vec<Line> {
    fn visit(nodes: &[Node], depth: usize, depths: &mut [Option<(usize, usize)>]) {
        for node in nodes {
            depths[node.line].get_or_insert((depth, node.col));
            visit(&node.children, depth + 1, depths);
        }
    }
    let mut depths = vec![None; lines.len()];
    visit(&parse(lines), 0, &mut depths);
    let mut depth = 0;
    let lines = lines.iter().zip(depths).filter_map(|(line, own)| {
        let content = match own {
            Some((own_depth, col)) => {
                depth = own_depth;
                &line.text[col..]
            }
            None => line.text.trim_ascii(),
        };
        let mut text = vec![b' '; col + depth * nested];
        text.extend_from_slice(content);
        (!content.is_empty()).then(|| style.line(text))
    });
    lines.collect()
}

/// Settings by their path, such as `curve.type`, without anything that is only
/// a matter of writing style.
pub(crate) type Meaning = BTreeMap<String, Vec<u8>>;

/// Gives a value's usual form, or `None` if leaving it out means the same.
pub(crate) type Normal<'a> = dyn Fn(&str, Vec<u8>) -> Option<Vec<u8>> + 'a;

/// Two settings mean the same if this gives the same for both.
pub(crate) fn meaning(nodes: &[Node], lines: &[Line], normal: &Normal) -> Meaning {
    fn visit(nodes: &[Node], prefix: &str, lines: &[Line], normal: &Normal, out: &mut Meaning) {
        let mut seen: Vec<&str> = Vec::new();
        // Backwards, because the last of two equal settings counts.
        for (index, node) in nodes.iter().enumerate().rev() {
            let position = index.to_string();
            let key = node.key.as_deref().unwrap_or(&position);
            if let Some(key) = node.key.as_deref() {
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key);
            }
            let path = format!("{prefix}{key}");
            visit(&node.children, &format!("{path}."), lines, normal, out);
            if let Some(value) = normal(&path, decode(node.raw(lines))) {
                out.insert(path, value);
            }
        }
    }
    let mut out = Meaning::new();
    visit(nodes, "", lines, normal, &mut out);
    out
}

/// How a file lays out its lists. Columns are relative to the list's own key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    pub ending: &'static str,
    pub dash: usize,
    pub content: usize,
    /// The first setting of an item is on the dash's line.
    pub inline: bool,
    /// Extra indentation of settings nested in an item.
    pub nested: usize,
}

impl Style {
    /// How the radio itself writes.
    pub const RADIO: Style = Style {
        ending: "\r\n",
        dash: 1,
        content: 3,
        inline: false,
        nested: 3,
    };

    /// Copies the style of a file, preferring that of the list named `key`.
    pub fn detect(lines: &[Line], nodes: &[Node], key: &str) -> Style {
        let ending = match lines.first() {
            Some(line) if !line.ending.is_empty() => line.ending,
            _ => Style::RADIO.ending,
        };
        let from_list = |list: &Node| {
            let has_settings = |n: &&Node| n.is_item() && !n.children.is_empty();
            let item = list.children.iter().find(has_settings)?;
            let first = item.children.first()?;
            let content = first.col.checked_sub(list.col)?;
            Some(Style {
                ending,
                dash: item.col - list.col,
                content,
                inline: first.line == item.line,
                nested: if content == Style::RADIO.content {
                    3
                } else {
                    2
                },
            })
        };
        let own_list = find(nodes, key);
        if let Some(style) = own_list.and_then(from_list) {
            return style;
        }
        let mut style = (nodes.iter().find_map(from_list))
            .unwrap_or_else(|| Style::without_lists(ending, nodes));
        // Items without settings still say where the dashes go.
        if let Some((list, item)) = own_list.and_then(|n| Some((n, n.children.first()?))) {
            style.dash = item.col.saturating_sub(list.col);
            style.content = style.content.max(style.dash + 2);
        }
        style
    }

    fn without_lists(ending: &'static str, nodes: &[Node]) -> Style {
        let two_spaces = nodes
            .iter()
            .find_map(|n| n.children.first())
            .is_some_and(|child| child.col == 2);
        if two_spaces {
            Style {
                ending,
                dash: 2,
                content: 4,
                inline: true,
                nested: 2,
            }
        } else {
            Style {
                ending,
                ..Style::RADIO
            }
        }
    }

    /// The line that opens an item, up to where its first setting goes.
    fn dash_line(&self, base: usize) -> Vec<u8> {
        let mut text = vec![b' '; base + self.dash];
        text.push(b'-');
        text
    }

    pub fn line(&self, text: Vec<u8>) -> Line {
        Line {
            text,
            ending: self.ending,
        }
    }

    /// Lays out a new item from its settings.
    pub fn item(&self, base: usize, settings: &[(&str, Vec<u8>)]) -> Vec<Line> {
        let settings = settings.iter().map(|(key, value)| {
            let mut text = format!("{key}: ").into_bytes();
            text.extend_from_slice(value);
            (0, text)
        });
        self.lay_out(base, settings)
    }

    /// Lays out an existing item again, keeping every line's own content.
    pub fn restyle(&self, base: usize, lines: &[Line]) -> Vec<Line> {
        let nodes = parse(lines);
        let mut starts = vec![None; lines.len()];
        if let Some(item) = nodes.first() {
            fn visit(node: &Node, depth: usize, starts: &mut [Option<(usize, usize)>]) {
                for child in &node.children {
                    // For a nested item on one line, the outermost column wins.
                    if starts[child.line].is_none() {
                        starts[child.line] = Some((depth, child.col));
                    }
                    visit(child, depth + 1, starts);
                }
            }
            visit(item, 0, &mut starts);
        }
        let mut depth = 0;
        let settings = lines.iter().enumerate().filter_map(|(index, line)| {
            if let Some((own_depth, col)) = starts[index] {
                depth = own_depth;
                return Some((depth, line.text[col..].to_vec()));
            }
            let text = line.text.trim_ascii();
            // The opening dash is written by `lay_out`.
            (index > 0 && !text.is_empty()).then(|| (depth, text.to_vec()))
        });
        self.lay_out(base, settings)
    }

    fn lay_out(&self, base: usize, content: impl Iterator<Item = (usize, Vec<u8>)>) -> Vec<Line> {
        let mut open = Some(self.dash_line(base));
        let mut out = Vec::new();
        for (depth, content) in content {
            let col = base + self.content + depth * self.nested;
            let mut text = match open.take() {
                Some(dash) if self.inline => dash,
                Some(dash) => {
                    out.push(self.line(dash));
                    Vec::new()
                }
                None => Vec::new(),
            };
            text.resize(text.len().max(col), b' ');
            text.extend_from_slice(&content);
            out.push(self.line(text));
        }
        out.extend(open.map(|dash| self.line(dash)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(text: &str) -> (Vec<Line>, Vec<Node>) {
        let lines = split_lines(text.as_bytes());
        let nodes = parse(&lines);
        (lines, nodes)
    }

    #[test]
    fn stops_at_a_depth_that_no_radio_uses() {
        let deeper = (0..200).map(|n| format!("{}a:\n", " ".repeat(n)));
        let deeper: String = deeper.chain(["b: 1".to_owned()]).collect();
        for text in [
            "- ".repeat(500_000) + "\nb: 1",
            "- ".repeat(99) + "a: 1\nb: 1",
            deeper,
        ] {
            let (lines, nodes) = tree(&text);
            assert_eq!(find(&nodes, "b").unwrap().text(&lines), "1");
            assert_eq!(join_lines(lines.iter(), "\n"), text.as_bytes());
            let mut depth = 0;
            let mut level = &nodes;
            while let Some(first) = level.first() {
                level = &first.children;
                depth += 1;
            }
            assert_eq!(depth, DEEPEST);
        }
    }

    #[test]
    fn reads_both_list_styles() {
        for text in [
            "a: 1\r\nlist:\r\n -\r\n   x: 5\r\n   sub:\r\n      y: 6\r\n -\r\n   x: 7\r\nb: 2\r\n",
            "a: 1\nlist:\n  - x: 5\n    sub:\n      y: 6\n  - x: 7\nb: 2",
            "a: 1\nlist:\n- x: 5\n  sub:\n    y: 6\n- x: 7\nb: 2\n",
        ] {
            let (lines, nodes) = tree(text);
            let list = find(&nodes, "list").unwrap();
            assert_eq!(list.children.len(), 2, "{text:?}");
            let first = &list.children[0];
            assert_eq!(first.child_text(&lines, "x").unwrap(), "5");
            let sub = first.child("sub").unwrap();
            assert_eq!(sub.child_text(&lines, "y").unwrap(), "6");
            assert_eq!(list.children[1].child_text(&lines, "x").unwrap(), "7");
            assert_eq!(find(&nodes, "b").unwrap().text(&lines), "2");
            assert_eq!(join_lines(lines.iter(), "\n"), text.as_bytes());
        }
    }

    #[test]
    fn last_duplicate_counts() {
        let (lines, nodes) = tree("a: 1\na: 2\n");
        assert_eq!(find(&nodes, "a").unwrap().text(&lines), "2");
    }

    #[test]
    fn quotes_and_escapes() {
        assert_eq!(decode(br#""a\x42\t: c""#), b"aB\t: c");
        assert_eq!(decode(br#""\q\x4""#), br"\q\x4");
        assert_eq!(decode(b"plain"), b"plain");
        // Each of these was tried in a simulated radio.
        for (rest, read) in [
            (r#"Plain"#, Some("Plain")),
            (r#"With # hash "#, Some("With # hash ")),
            (r#"Say "hi""#, Some(r#"Say "hi""#)),
            (r#"back\slash \n"#, Some("backslash n")),
            (r#""Quoted"  # hi"#, Some("Quoted  # hi")),
            (r#""a"b"c""#, Some(r#"ab"c""#)),
            (r#""a \"b\" \\ \'c \z""#, Some(r#"a "b" \ 'c z"#)),
            (r#""\x41\t\xC3\x84""#, Some("A\tÄ")),
            (r#""not closed"#, None),
            (r#""not closed \"#, None),
        ] {
            let text = as_radio_reads(rest.as_bytes());
            assert_eq!(text.as_deref(), read.map(str::as_bytes), "{rest}");
        }
        assert_eq!(encode("I0", false), b"I0");
        assert_eq!(encode("!SA0", false), br#""!SA0""#);
        assert_eq!(encode("a\"\\\u{1}", true), br#""a\x22\x5C\x01""#);
        for text in ["", "a b", "\"", "\\x41", "é", "-"] {
            assert_eq!(decode(&encode(text, false)), text.as_bytes());
        }
        let (lines, nodes) = tree("a: \"x: y\"  \n");
        assert_eq!(nodes[0].text(&lines), "x: y");
        let (lines, nodes) = tree(r#"a: "My \"Big\" \\" # "x""#);
        assert_eq!(nodes[0].text(&lines), r#"My "Big" \"#);
    }

    #[test]
    fn restyles_an_item() {
        let radio = split_lines(b" -\r\n   x: 5\r\n   sub:\r\n      y: 6\r\n   z: \"q\"\r\n");
        let other = Style {
            ending: "\n",
            dash: 2,
            content: 4,
            inline: true,
            nested: 2,
        };
        let restyled = other.restyle(0, &radio);
        assert_eq!(
            join_lines(restyled.iter(), "\n"),
            b"  - x: 5\n    sub:\n      y: 6\n    z: \"q\"\n"
        );
        assert_eq!(Style::RADIO.restyle(0, &restyled), radio);
    }
}
