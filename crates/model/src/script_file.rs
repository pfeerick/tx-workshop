// SPDX-License-Identifier: GPL-3.0-or-later

//! The mixer scripts on a card, and what they ask for.
//!
//! A script says in its own text which inputs and outputs it has. This library
//! doesn't run scripts. It finds the lists if they are written out in the way
//! that is usual, and otherwise says that it can't tell.

use std::fs;
use std::ops::RangeInclusive;
use std::path::Path;

use crate::lua_text::{Table, Value, returned_value, script_text};

/// The most inputs and outputs that a radio uses of a script.
pub const SCRIPT_INPUTS: u8 = 6;
pub const SCRIPT_OUTPUTS: u8 = 6;
/// The longest name of a mixer script's file, without its extension.
pub const MAX_SCRIPT_FILE_BYTES: usize = 6;

/// A script in the card's `SCRIPTS/MIXES`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptFile {
    /// Without its extension.
    pub name: String,
    /// `None` if only running the script would tell. Some scripts are there
    /// only in the form that a radio makes of them, which isn't text.
    pub form: Option<ScriptForm>,
}

/// What a script asks for and what it gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptForm {
    /// Up to [`SCRIPT_INPUTS`].
    pub inputs: Vec<ScriptField>,
    /// The names of up to [`SCRIPT_OUTPUTS`] outputs. The radio shows only the
    /// first 6 letters.
    pub outputs: Vec<String>,
}

/// Something that a script asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptField {
    pub name: String,
    pub kind: ScriptFieldKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptFieldKind {
    Source,
    Number {
        limits: RangeInclusive<i32>,
        /// What it is until someone changes it. It can be outside the limits.
        usual: i32,
    },
}

impl ScriptFile {
    /// The scripts that a radio offers, by name. `None` if the folder can't be
    /// read.
    pub(crate) fn read_all(card: &Path) -> Option<Vec<ScriptFile>> {
        let folder = card.join("SCRIPTS").join("MIXES");
        if !folder.exists() {
            return card.is_dir().then(Vec::new);
        }
        let mut files: Vec<ScriptFile> = Vec::new();
        for entry in fs::read_dir(&folder).ok()? {
            let entry = entry.ok()?;
            let Ok(file) = entry.file_name().into_string() else {
                continue;
            };
            let Some((name, extension)) = file.rsplit_once('.') else {
                continue;
            };
            let is_text = extension.eq_ignore_ascii_case("lua");
            // macOS adds files that start with a dot to SD cards.
            if !(is_text || extension.eq_ignore_ascii_case("luac"))
                || name.starts_with('.')
                || !is_file_name(name)
                || !entry.path().is_file()
            {
                continue;
            }
            let text = is_text.then(|| script_text(&entry.path())).flatten();
            let form = text.and_then(|text| ScriptForm::read(&text));
            // The radio keeps the form that it runs next to the script itself.
            match files.iter_mut().find(|other| other.is_called(name)) {
                Some(other) if is_text => other.form = form,
                Some(_) => {}
                None => files.push(ScriptFile {
                    name: name.to_owned(),
                    form,
                }),
            }
        }
        files.sort_by_cached_key(|file| file.name.to_ascii_lowercase());
        Some(files)
    }

    /// SD cards don't tell small letters from capitals.
    pub(crate) fn is_called(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }
}

/// Whether a radio can use a script whose file has this name, without its
/// extension.
pub(crate) fn is_file_name(name: &str) -> bool {
    (1..=MAX_SCRIPT_FILE_BYTES).contains(&name.len())
        && (name.bytes()).all(|b| matches!(b, b' '..=b'~') && !b"\"*/:<>?\\|".contains(&b))
}

impl ScriptForm {
    /// Finds the lists of inputs and outputs in a script's text. `None` if it
    /// isn't certain what they are.
    pub(crate) fn read(script: &str) -> Option<ScriptForm> {
        let Value::Table(result) = returned_value(script)? else {
            return None;
        };
        let list = |name: &str| match result.get(name) {
            None | Some(Value::Nil) => Some(Vec::new()),
            Some(Value::Table(table)) if table.fields.is_empty() => Some(table.list.clone()),
            Some(_) => None,
        };
        let inputs = list("input")?.into_iter().map(read_field);
        let outputs = list("output")?.into_iter().map(|output| match output {
            Value::Text(name) => Some(name),
            _ => None,
        });
        let mut form = ScriptForm {
            inputs: inputs.collect::<Option<_>>()?,
            outputs: outputs.collect::<Option<_>>()?,
        };
        form.inputs.truncate(SCRIPT_INPUTS.into());
        form.outputs.truncate(SCRIPT_OUTPUTS.into());
        Some(form)
    }
}

/// Reads an input such as `{ "Gain", VALUE, -100, 100, 25 }`.
fn read_field(input: Value) -> Option<ScriptField> {
    let Value::Table(Table { list, fields }) = input else {
        return None;
    };
    let mut values = list.into_iter();
    let (Value::Text(name), kind) = (values.next()?, values.next()?) else {
        return None;
    };
    let mut number = |usual| match values.next() {
        None => Some(usual),
        Some(Value::Number(number)) => Some(number),
        Some(_) => None,
    };
    // A few scripts have numbers instead of these names.
    let is = |name: &str, number| match &kind {
        Value::Name(own) => own == name,
        kind => *kind == Value::Number(number),
    };
    let kind = match () {
        () if is("SOURCE", 1) => ScriptFieldKind::Source,
        () if is("VALUE", 0) => {
            let (low, high) = (number(-100)?, number(100)?);
            let usual = number(0)?;
            // The radio has room for no more than this.
            let fits = [low, high, usual].iter().all(|n| i16::try_from(*n).is_ok());
            if !fits || low > high {
                return None;
            }
            ScriptFieldKind::Number {
                limits: low..=high,
                usual,
            }
        }
        () => return None,
    };
    fields.is_empty().then_some(ScriptField { name, kind })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(name: &str, limits: RangeInclusive<i32>, usual: i32) -> ScriptField {
        ScriptField {
            name: name.to_owned(),
            kind: ScriptFieldKind::Number { limits, usual },
        }
    }

    fn source(name: &str) -> ScriptField {
        ScriptField {
            name: name.to_owned(),
            kind: ScriptFieldKind::Source,
        }
    }

    fn form(inputs: Vec<ScriptField>, outputs: &[&str]) -> Option<ScriptForm> {
        Some(ScriptForm {
            inputs,
            outputs: outputs.iter().map(|name| (*name).to_owned()).collect(),
        })
    }

    #[test]
    fn reads_what_a_script_asks_for() {
        let expected = || {
            form(
                vec![source("Src"), number("Gain", -100..=100, 25)],
                &["OutA", "OutB"],
            )
        };
        let usual = r#"
            --[[ An example. return { input = {} } ]]
            local inputs = {
              { "Src", SOURCE }, -- what to follow
              { "Gain", VALUE, -100, 100, 25 },
            }
            local outputs = { "OutA", "OutB" }
            local last = 0
            local function run(src, gain)
              if gain > last then last = gain end
              for i = 1, 3 do last = last + i end
              while last > 5 do last = last - 1 end
              repeat last = last + 1 until last > 0
              return src * gain / 100, last
            end
            return { input = inputs, output = outputs, run = run }
        "#;
        assert_eq!(ScriptForm::read(usual), expected());
        // Written out where it is returned, with numbers for the types.
        let short = "return{run=function(a,b)return a,b end;output={'OutA',[[OutB]]};\
                     input={{'Src',1},{'Gain',0,-1e2,0x64,25.0}}};";
        assert_eq!(ScriptForm::read(short), expected());
        // Names that stand for something else, and a function's own variables.
        let named = r#"
            local most = 100
            local gain = { "Gain", VALUE, -100, most, 25 }
            local input = { { "Src", SOURCE }, gain }
            local output = { "OutA", "OutB" }
            local function init() end
            local function run(input, gain) return other(input[1], gain), input.x end
            local script = { init = init, run = run, input = input, output = output }
            return script
        "#;
        assert_eq!(ScriptForm::read(named), expected());
    }

    #[test]
    fn fills_in_what_the_radio_does() {
        let read = |input: &str| ScriptForm::read(&format!("return {{ input = {{ {input} }} }}"));
        let field = |low, high, usual| form(vec![number("A", low..=high, usual)], &[]);
        assert_eq!(read(r#"{ "A", VALUE }"#), field(-100, 100, 0));
        assert_eq!(read(r#"{ "A", VALUE, 5 }"#), field(5, 100, 0));
        assert_eq!(read(r#"{ "A", VALUE, 5, 10 }"#), field(5, 10, 0));
        assert_eq!(read(r#"{ "A", VALUE, 0, 10, 20 }"#), field(0, 10, 20));
        assert_eq!(
            read(r#"{ "A", SOURCE, 1, 2, 3 }"#),
            form(vec![source("A")], &[])
        );
        assert_eq!(read(""), form(Vec::new(), &[]));
        // No more than six of each.
        let many = format!("return {{ output = {{ {} }} }}", "\"x\", ".repeat(8));
        assert_eq!(ScriptForm::read(&many).unwrap().outputs.len(), 6);
    }

    #[test]
    fn does_not_guess() {
        let returned = "return { input = inputs }";
        for script in [
            "",
            "return 5",
            "local inputs = { return { input = inputs }",
            "return { input = 5 }",
            "return { input = make() }",
            "return { input = { { \"A\", VALUE, 0, 2 * 5 } } }",
            "return { input = { { \"A\" .. 1, SOURCE } } }",
            "return { input = { { \"A\", VALUE, 0, 40000 } } }",
            "return { input = { { \"A\", VALUE, 0, 1.5 } } }",
            "return { input = { { \"A\", VALUE, nil, 5 } } }",
            "return { input = { { \"A\", 2 } } }",
            "return { input = { { name = \"A\", SOURCE } } }",
            "return { output = { \"a\", 5 } }",
            "return { output = { [1] = \"a\" } }",
            "if color then return { input = {} } end return { input = {} }",
            "if color then return { input = {} } end",
            "return { input = {} }, 5",
            "return { input = {} } .. 5",
            returned,
            &format!("inputs = inputs {returned}"),
            &format!("local inputs = {{}} inputs = {{ }} {returned}"),
            &format!("local inputs = {{}} inputs[1] = {{ \"A\", SOURCE }} {returned}"),
            &format!("local inputs = {{}} table.insert(inputs, {{ \"A\", SOURCE }}) {returned}"),
            &format!("local inputs, b = {{}}, 5 {returned}"),
            &format!("local b, inputs = 5, {{}} {returned}"),
            &format!("local inputs = {{}} or 5 {returned}"),
            &format!("if color then inputs = {{}} end {returned}"),
            &format!("local inputs = {{}} function inputs() end {returned}"),
            &format!("local inputs = {{}} local a = inputs a[1] = 5 {returned}"),
            // Too much to read.
            &format!("return {}", "{".repeat(500) + &"}".repeat(500)),
            &format!("return {{ output = {{ {} }} }}", "'a', ".repeat(5000)),
        ] {
            let read = ScriptForm::read(script);
            assert_eq!(read, None, "{script}");
        }
    }

    #[test]
    fn finds_the_scripts_on_a_card() {
        let card = std::env::temp_dir().join(format!("txw-{}-scripts", std::process::id()));
        fs::create_dir_all(&card).unwrap();
        assert_eq!(ScriptFile::read_all(&card), Some(Vec::new()));
        assert_eq!(ScriptFile::read_all(&card.join("none")), None);
        let folder = card.join("SCRIPTS/MIXES");
        fs::create_dir_all(folder.join("sub.lua")).unwrap();
        let script = "return { output = { \"a\" } }";
        for (file, text) in [
            ("gain.lua", script),
            ("gain.luac", "\u{1b}Lua"),
            ("Alone.LUAC", "\u{1b}Lua"),
            ("toolong.lua", script),
            ("._gain.lua", script),
            ("notes.txt", script),
            ("bad.lua", "return"),
        ] {
            fs::write(folder.join(file), text).unwrap();
        }
        let files = ScriptFile::read_all(&card).unwrap();
        fs::remove_dir_all(&card).unwrap();
        let names: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["Alone", "bad", "gain"]);
        assert_eq!(files[0].form, None);
        assert_eq!(files[1].form, None);
        assert_eq!(files[2].form, form(Vec::new(), &["a"]));
    }
}
