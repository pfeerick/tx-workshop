// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads what a script on the card returns to the radio, without running it.
//!
//! This only works for what is written out in the usual way. For anything else
//! it says that it can't tell.

use std::cell::Cell;
use std::fs;
use std::path::Path;

/// Larger scripts, or those with more inside each other, aren't read, so that
/// no file can keep the app busy for long.
const MOST_BYTES: usize = 1 << 18;
const MOST_INSIDE: usize = 50;
const MOST_VALUES: usize = 1000;

/// What an expression gives, as far as that is certain.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Nil,
    Bool(bool),
    Number(i32),
    Text(String),
    /// Something that the script uses but doesn't set, such as `SOURCE`.
    Name(String),
    Table(Table),
    /// Only running the script would tell.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Table {
    /// The values without a name, in order.
    pub list: Vec<Value>,
    pub fields: Vec<(String, Value)>,
}

impl Table {
    /// The value of a field with this name.
    pub fn get(&self, name: &str) -> Option<&Value> {
        let mut fields = self.fields.iter().rev();
        fields.find(|(own, _)| own == name).map(|(_, value)| value)
    }
}

/// The text of a script's file, unless it is too large or can't be read.
pub(crate) fn script_text(path: &Path) -> Option<String> {
    if fs::metadata(path).ok()?.len() > MOST_BYTES as u64 {
        return None;
    }
    let text = fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// What a script returns to the radio. `None` if that depends on something,
/// or if the text doesn't look like a script.
pub(crate) fn returned_value(script: &str) -> Option<Value> {
    if script.len() > MOST_BYTES {
        return None;
    }
    let tokens = tokens(script)?;
    Script::new(&tokens)?.result()
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// A name or a word of the language.
    Word(String),
    Text(String),
    /// `None` for one that isn't whole or is very large.
    Number(Option<i32>),
    Symbol(&'static str),
}

const SYMBOLS: [&str; 33] = [
    "...", "..", "==", "~=", "<=", ">=", "//", "::", "<<", ">>", "+", "-", "*", "/", "%", "^", "#",
    "&", "~", "|", "<", ">", "=", "(", ")", "{", "}", "[", "]", ";", ":", ",", ".",
];

/// Splits a script into its words and symbols, without its comments. `None` if
/// it has something that doesn't belong in a script.
fn tokens(script: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut rest = script.trim_start_matches('\u{feff}');
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            return Some(tokens);
        };
        if let Some(comment) = rest.strip_prefix("--") {
            rest = match long_text(comment) {
                Some((_, after)) => after,
                None => comment.split_once('\n').map_or("", |(_, after)| after),
            };
        } else if let Some((text, after)) = long_text(rest) {
            tokens.push(Token::Text(text.to_owned()));
            rest = after;
        } else if matches!(first, '"' | '\'') {
            let (text, after) = quoted_text(&rest[1..], first)?;
            tokens.push(Token::Text(text));
            rest = after;
        } else if first.is_ascii_digit()
            || (first == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit()))
        {
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '.');
            let (number, after) = rest.split_at(end.unwrap_or(rest.len()));
            tokens.push(Token::Number(whole_number(number)));
            // The sign of an exponent, as in 1e-3, belongs to the number.
            let has_exponent = number.ends_with(['e', 'E']) && !number.starts_with("0x");
            rest = match has_exponent {
                true => after.trim_start_matches(['+', '-']),
                false => after,
            };
        } else if first.is_ascii_alphabetic() || first == '_' {
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            let (word, after) = rest.split_at(end.unwrap_or(rest.len()));
            tokens.push(Token::Word(word.to_owned()));
            rest = after;
        } else {
            let symbol = SYMBOLS.iter().find(|symbol| rest.starts_with(**symbol))?;
            tokens.push(Token::Symbol(symbol));
            rest = &rest[symbol.len()..];
        }
    }
}

/// Splits off text between brackets such as `[[` and `]]` or `[==[` and `]==]`.
fn long_text(script: &str) -> Option<(&str, &str)> {
    let inner = script.strip_prefix('[')?;
    let level = inner.len() - inner.trim_start_matches('=').len();
    let inner = inner[level..].strip_prefix('[')?;
    let (text, after) = inner.split_once(&format!("]{}]", "=".repeat(level)))?;
    Some((text.strip_prefix('\n').unwrap_or(text), after))
}

/// Splits off text that ends with a quotation mark.
fn quoted_text(script: &str, quote: char) -> Option<(String, &str)> {
    let mut text = String::new();
    let mut letters = script.char_indices();
    while let Some((place, letter)) = letters.next() {
        match letter {
            '\n' => return None,
            '\\' => match letters.next()?.1 {
                same @ ('\\' | '"' | '\'') => text.push(same),
                // Not worth reading: names have no such letters.
                _ => return None,
            },
            _ if letter == quote => return Some((text, &script[place + 1..])),
            _ => text.push(letter),
        }
    }
    None
}

fn whole_number(text: &str) -> Option<i32> {
    match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(digits) => i32::from_str_radix(digits, 16).ok(),
        None => {
            let number: f64 = text.parse().ok()?;
            (number.fract() == 0.0 && number < f64::from(i32::MAX)).then_some(number as i32)
        }
    }
}

/// The words of a script, with what each of them is inside of.
struct Script<'a> {
    tokens: &'a [Token],
    /// For each word, the places of the words that opened a bracket or block
    /// around it.
    inside: Vec<Vec<usize>>,
    /// How much more it may do. A value costs [`VALUE_COST`].
    work_left: Cell<usize>,
}

/// The words of the language that can start a longer expression.
const WORDS: [&str; 2] = ["function", "not"];

const VALUE_COST: usize = 1000;

/// Variables that stand for other variables, at most this many times. It stops
/// one that stands for itself.
const DEEPEST: u8 = 8;

impl<'a> Script<'a> {
    /// `None` if its brackets and blocks don't match up.
    fn new(tokens: &'a [Token]) -> Option<Script<'a>> {
        let mut script = Script {
            tokens,
            inside: Vec::with_capacity(tokens.len()),
            work_left: Cell::new(MOST_VALUES * VALUE_COST),
        };
        let mut open: Vec<usize> = Vec::new();
        for (place, token) in tokens.iter().enumerate() {
            let word = match token {
                Token::Word(word) => word.as_str(),
                Token::Symbol(symbol) => symbol,
                _ => "",
            };
            let closes: &[&str] = match word {
                "end" => &["function", "if", "do"],
                "until" => &["repeat"],
                ")" => &["("],
                "}" => &["{"],
                "]" => &["["],
                _ => &[],
            };
            if !closes.is_empty() {
                let opening = open.pop()?;
                if !closes.iter().any(|word| script.is(opening, word)) {
                    return None;
                }
            }
            script.inside.push(open.clone());
            if ["function", "if", "do", "repeat", "(", "{", "["].contains(&word) {
                open.push(place);
            }
            if open.len() > MOST_INSIDE {
                return None;
            }
        }
        open.is_empty().then_some(script)
    }

    fn is(&self, place: usize, text: &str) -> bool {
        match self.tokens.get(place) {
            Some(Token::Word(word)) => word == text,
            Some(Token::Symbol(symbol)) => *symbol == text,
            _ => false,
        }
    }

    fn has_time(&self, cost: usize) -> bool {
        let left = self.work_left.get().checked_sub(cost);
        self.work_left.set(left.unwrap_or(0));
        left.is_some()
    }

    /// What the script returns to the radio.
    fn result(&self) -> Option<Value> {
        let is_in_function = |place: usize| {
            let mut around = self.inside[place].iter();
            around.any(|opening| self.is(*opening, "function"))
        };
        let mut returns = (0..self.tokens.len())
            // One inside a function is that function's own.
            .filter(|place| self.is(*place, "return") && !is_in_function(*place));
        let place = returns.next()?;
        // With another one, it depends on something.
        if returns.next().is_some() || !self.inside[place].is_empty() {
            return None;
        }
        let (value, end) = self.value(place + 1, DEEPEST);
        let end = if self.is(end, ";") { end + 1 } else { end };
        (end == self.tokens.len()).then_some(value)
    }

    /// Reads the expression that starts at a place, as far as it is a simple
    /// one, and says where it stopped. The caller checks that nothing follows.
    fn value(&self, place: usize, deepest: u8) -> (Value, usize) {
        if !self.has_time(VALUE_COST) {
            return (Value::Other, place);
        }
        match self.tokens.get(place) {
            Some(Token::Text(text)) => (Value::Text(text.clone()), place + 1),
            Some(Token::Number(number)) => (number.map_or(Value::Other, Value::Number), place + 1),
            Some(Token::Symbol("-")) => match self.tokens.get(place + 1) {
                Some(Token::Number(Some(number))) => (Value::Number(-number), place + 2),
                _ => (Value::Other, place + 1),
            },
            Some(Token::Symbol("{")) => self.table(place, deepest),
            Some(Token::Word(word)) => {
                let value = match word.as_str() {
                    "nil" => Value::Nil,
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    word if WORDS.contains(&word) => Value::Other,
                    name => self.variable(name, deepest),
                };
                (value, place + 1)
            }
            _ => (Value::Other, place),
        }
    }

    fn table(&self, start: usize, deepest: u8) -> (Value, usize) {
        let around = self.inside[start].len();
        let is_end = |place: usize| self.is(place, "}") && self.inside[place].len() == around;
        let ends_value = |place: usize| {
            let is_separator = self.is(place, ",") || self.is(place, ";");
            is_end(place) || (is_separator && self.inside[place].len() == around + 1)
        };
        let mut table = Table::default();
        let mut place = start + 1;
        while !is_end(place) {
            let field = match self.tokens.get(place) {
                Some(Token::Word(name)) if self.is(place + 1, "=") => Some(name),
                _ => None,
            };
            let start = if field.is_some() { place + 2 } else { place };
            let (mut value, mut end) = self.value(start, deepest);
            // Such as a calculation, a function or a field with a calculated
            // name.
            while !ends_value(end) {
                value = Value::Other;
                end += 1;
            }
            match field {
                Some(name) => table.fields.push((name.clone(), value)),
                None => table.list.push(value),
            }
            place = if is_end(end) { end } else { end + 1 };
        }
        (Value::Table(table), place + 1)
    }

    /// The value of a variable that the script sets once, outside everything,
    /// and doesn't change later, or that it doesn't set at all.
    fn variable(&self, name: &str, deepest: u8) -> Value {
        let mut set_at = None;
        let mut is_handed_on = false;
        for place in (0..self.tokens.len()).filter(|place| self.is(*place, name)) {
            let before = |text| place > 0 && self.is(place - 1, text);
            let followed_by = |text| self.is(place + 1, text);
            let around = &self.inside[place];
            if !self.has_time(1 + around.len()) {
                return Value::Other;
            }
            let is_in = |text| around.last().is_some_and(|opening| self.is(*opening, text));
            let is_field = before(".") || before(":") || (is_in("{") && followed_by("="));
            // A function's own variable with the same name.
            let is_other = (around.iter()).any(|opening| self.has_parameter(*opening, name));
            if is_field || is_other {
                continue;
            }
            let is_one_of_many = !is_in("{") && !is_in("(") && (before(",") || followed_by(","));
            if is_one_of_many || before("function") {
                return Value::Other;
            }
            if followed_by("=") {
                if set_at.is_some() || !around.is_empty() {
                    return Value::Other;
                }
                set_at = Some(place + 2);
            } else {
                let is_kept = is_in("{") || before("#") || (before("return") && around.is_empty());
                is_handed_on |= !is_kept || [".", "[", ":"].into_iter().any(followed_by);
            }
        }
        let Some(start) = set_at else {
            return Value::Name(name.to_owned());
        };
        if deepest == 0 {
            return Value::Other;
        }
        let (value, end) = self.value(start, deepest - 1);
        let is_whole = match self.tokens.get(end) {
            None | Some(Token::Symbol(";")) => true,
            Some(Token::Word(word)) => word != "and" && word != "or",
            _ => false,
        };
        // Something else could have changed what is in a table.
        let is_changed = is_handed_on && matches!(value, Value::Table(_));
        if is_whole && !is_changed {
            value
        } else {
            Value::Other
        }
    }

    /// Whether a function starts at this place that takes something with this
    /// name.
    fn has_parameter(&self, place: usize, name: &str) -> bool {
        let mut words = (place..self.tokens.len()).take(100);
        self.is(place, "function")
            && words.any(|place| self.is(place, "("))
            && words
                .take_while(|place| !self.is(*place, ")"))
                .any(|place| self.is(place, name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Value {
        Value::Text(text.to_owned())
    }

    #[test]
    fn reads_every_kind_of_value() {
        let script = r#"
            local name = "Clock" -- shown
            local options = { { "Size", SIZE, most, 1, -5 }, { "On", BOOL, true } }
            local most = 0x10
            local function create(zone, options) return { zone = zone, options = options } end
            return {
              name = name, options = options, create = create, refresh = function() end;
              [1] = 5, sum = 1 + 2, none = nil, not_on = not on, half = 0.5,
            }
        "#;
        let Some(Value::Table(table)) = returned_value(script) else {
            panic!("{:?}", returned_value(script));
        };
        assert_eq!(table.get("name"), Some(&text("Clock")));
        assert_eq!(table.get("none"), Some(&Value::Nil));
        for name in ["create", "refresh", "sum", "not_on", "half"] {
            assert_eq!(table.get(name), Some(&Value::Other), "{name}");
        }
        assert_eq!(table.get("zone"), None);
        assert_eq!(table.list, [Value::Other]);
        let list = |values: Vec<Value>| {
            let fields = Vec::new();
            Value::Table(Table {
                list: values,
                fields,
            })
        };
        let name = |name: &str| Value::Name(name.to_owned());
        let numbers = [16, 1, -5].map(Value::Number);
        let size = [vec![text("Size"), name("SIZE")], numbers.to_vec()].concat();
        let on = vec![text("On"), name("BOOL"), Value::Bool(true)];
        let options = list(vec![list(size), list(on)]);
        assert_eq!(table.get("options"), Some(&options));
    }

    #[test]
    fn says_when_it_can_not_tell() {
        for script in [
            "",
            "return {",
            "return { ( }",
            "return 5 return 5",
            "return 5, 5",
            "return 'a' .. 'b'",
            "if a then return 5 end",
            "return \"a\\n\"",
            "return \"a",
            "return $",
            &format!("return {}{}", "{".repeat(500), "}".repeat(500)),
            &format!("return 5 --{}", " ".repeat(MOST_BYTES)),
        ] {
            assert_eq!(returned_value(script), None, "{script}");
        }
        // Reading everything that these stand for would take forever.
        let mut script = "local a = { 5, 5 }".to_owned();
        for (new, old) in "bcdefg".chars().zip("abcdef".chars()) {
            script += &format!(" local {new} = {{ {} }}", format!("{old}, ").repeat(50));
        }
        assert!(returned_value(&(script + " return g")).is_some());
    }
}
