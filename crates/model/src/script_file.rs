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
use crate::mix::shorten;

/// The most inputs and outputs that a radio uses of a script.
pub const SCRIPT_INPUTS: u8 = 6;
pub const SCRIPT_OUTPUTS: u8 = 6;
/// The longest name of a mixer script's file, without its extension.
pub const MAX_SCRIPT_FILE_BYTES: usize = 6;
/// How much the radio keeps of the name of an output.
const OUTPUT_NAME_BYTES: usize = 6;

/// A script in the card's `SCRIPTS/MIXES`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptFile {
    /// Without its extension.
    pub name: String,
    /// `None` if only running the script would tell. Some scripts are there
    /// only in the form that a radio makes of them, which isn't text.
    pub form: Option<ScriptForm>,
    /// Whether its list of inputs or outputs has a mistake that makes the radio
    /// stop all scripts, also the good ones. It has no `form` then.
    pub is_faulty: bool,
}

/// What a script asks for and what it gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptForm {
    /// Up to [`SCRIPT_INPUTS`].
    pub inputs: Vec<ScriptField>,
    /// The names of up to [`SCRIPT_OUTPUTS`] outputs, cut to 6 letters as the
    /// radio does.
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

/// Why it isn't known what a script asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoForm {
    /// Only running it would tell.
    Unclear,
    /// See [`ScriptFile::is_faulty`].
    Faulty,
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
            let form = text.map_or(Err(NoForm::Unclear), |text| ScriptForm::read(&text));
            let file = ScriptFile {
                name: name.to_owned(),
                is_faulty: form == Err(NoForm::Faulty),
                form: form.ok(),
            };
            // The radio keeps the form that it runs next to the script itself.
            match files.iter_mut().find(|other| other.is_called(name)) {
                Some(other) if is_text => *other = file,
                Some(_) => {}
                None => files.push(file),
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
    /// How many inputs and outputs it has.
    pub(crate) fn links(&self) -> usize {
        self.inputs.len() + self.outputs.len()
    }

    /// Finds the lists of inputs and outputs in a script's text.
    pub(crate) fn read(script: &str) -> Result<ScriptForm, NoForm> {
        let Some(Value::Table(result)) = returned_value(script) else {
            return Err(NoForm::Unclear);
        };
        if stops_all_scripts(&result) {
            return Err(NoForm::Faulty);
        }
        ScriptForm::find(&result).ok_or(NoForm::Unclear)
    }

    /// `None` if it isn't certain what the lists are.
    fn find(result: &Table) -> Option<ScriptForm> {
        let list = |name: &str| match result.get(name) {
            None | Some(Value::Nil) => Some(Vec::new()),
            Some(Value::Table(table)) if table.fields.is_empty() => Some(table.list.clone()),
            Some(_) => None,
        };
        // The radio doesn't look at any more inputs than this.
        let inputs = list("input")?.into_iter().take(SCRIPT_INPUTS.into());
        let outputs = list("output")?.into_iter().map(|output| match output {
            Value::Text(mut name) => {
                shorten(&mut name, OUTPUT_NAME_BYTES);
                Some(name)
            }
            _ => None,
        });
        let mut form = ScriptForm {
            inputs: inputs.map(read_field).collect::<Option<_>>()?,
            outputs: outputs.collect::<Option<_>>()?,
        };
        form.outputs.truncate(SCRIPT_OUTPUTS.into());
        Some(form)
    }
}

/// Whether the lists have a mistake that is known to stop all scripts. What
/// counts as one was found by trying each on simulated radios.
fn stops_all_scripts(result: &Table) -> bool {
    let is_bad = |name: &str, is_bad: fn(&Table) -> bool| match result.get(name) {
        Some(Value::Table(list)) => has_named_values(list) || is_bad(list),
        _ => false,
    };
    is_bad("input", |inputs| {
        let mut used = certain(&inputs.list).iter().take(SCRIPT_INPUTS.into());
        used.any(is_bad_input)
    }) || is_bad("output", |outputs| {
        let mut outputs = outputs.list.iter();
        outputs.any(|output| is_known(output) && !matches!(output, Value::Text(_)))
    })
}

fn is_bad_input(input: &Value) -> bool {
    let Value::Table(input) = input else {
        return is_known(input);
    };
    has_named_values(input)
        || match certain(&input.list).split_first() {
            None | Some((Value::Name(_), _)) => false,
            Some((Value::Text(_), others)) => {
                let mut others = others.iter();
                others.any(|value| is_known(value) && !matches!(value, Value::Number(_)))
            }
            Some(_) => true,
        }
}

/// Whether it is certain that there is a value.
fn is_known(value: &Value) -> bool {
    !matches!(value, Value::Nil | Value::Name(_) | Value::Other)
}

fn has_named_values(table: &Table) -> bool {
    table.fields.iter().any(|(_, value)| is_known(value))
}

/// The values whose place in the list is certain, which ends at the first one
/// that only running the script would tell.
fn certain(list: &[Value]) -> &[Value] {
    let end = list.iter().position(|value| *value == Value::Other);
    &list[..end.unwrap_or(list.len())]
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

    fn form(inputs: Vec<ScriptField>, outputs: &[&str]) -> Result<ScriptForm, NoForm> {
        Ok(ScriptForm {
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
        // No more than six of each, whatever comes after them.
        let many = format!("return {{ output = {{ {} }} }}", "\"x\", ".repeat(8));
        assert_eq!(ScriptForm::read(&many).unwrap().outputs.len(), 6);
        let many = r#"{ "A", SOURCE }, "#.repeat(6);
        let expected = || form(vec![source("A"); 6], &[]);
        for seventh in ["", "5", "make()", "{ 5, 5 }"] {
            assert_eq!(read(&format!("{many}{seventh}")), expected());
        }
        let long = "return { output = { 'Aileron', 'Höhe12' } }";
        assert_eq!(
            ScriptForm::read(long),
            form(Vec::new(), &["Ailero", "Höhe1"])
        );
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
            "return { input = { nil, { \"A\", SOURCE } } }",
            "return { input = { { \"A\", nil } } }",
            "return { input = { { \"A\", make(), \"a\" } } }",
            "return { input = { { NAME, SOURCE } } }",
            "return { input = { make(), 5 } }",
            "return { input = { { \"A\", SOURCE }, extra = make() } }",
            "return { output = { \"a\", nil } }",
            "return { output = { \"a\", make() } }",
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
            assert_eq!(read, Err(NoForm::Unclear), "{script}");
        }
    }

    /// Each of these made the simulated T15 and GX12 stop all scripts.
    #[test]
    fn finds_mistakes_that_stop_all_scripts() {
        for lists in [
            r#"input = { { 5, VALUE, 0, 9, 3 } }"#,
            r#"input = { { nil, VALUE, 0, 9, 3 } }"#,
            r#"input = { { true, VALUE, 0, 9, 3 } }"#,
            r#"input = { { "A", "VALUE", 0, 9, 3 } }"#,
            r#"input = { { "A", true, 0, 9, 3 } }"#,
            r#"input = { { "A", {}, 0, 9, 3 } }"#,
            r#"input = { { "A", VALUE, "0", 9, 3 } }"#,
            r#"input = { { "A", VALUE, false, 9, 3 } }"#,
            r#"input = { { "A", VALUE, {}, 9, 3 } }"#,
            r#"input = { { "A", VALUE, 0, 9, "3" } }"#,
            r#"input = { { "A", VALUE, 0, 9, 3, "x" } }"#,
            r#"input = { { "A", SOURCE, "x" } }"#,
            r#"input = { "A", { "B", SOURCE } }"#,
            r#"input = { { "A", VALUE, 0, 9, 3 }, 5 }"#,
            r#"input = { { "A", VALUE, 0, 9, 3 }, a = 5 }"#,
            r#"input = { a = { "A", VALUE, 0, 9, 3 } }"#,
            r#"input = { { "A", VALUE, 0, 9, 3, x = 5 } }"#,
            r#"input = { { name = "A", type = VALUE } }"#,
            r#"output = { 5 }"#,
            r#"output = { { "X" } }"#,
            r#"output = { true }"#,
            r#"output = { "X", a = 5 }"#,
            r#"output = { a = "X" }"#,
            r#"output = { "X", "X", "X", "X", "X", "X", 5 }"#,
        ] {
            let read = ScriptForm::read(&format!("return {{ {lists}, run = run }}"));
            assert_eq!(read, Err(NoForm::Faulty), "{lists}");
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
            ("faulty.lua", "return { output = { 5 } }"),
        ] {
            fs::write(folder.join(file), text).unwrap();
        }
        let files = ScriptFile::read_all(&card).unwrap();
        fs::remove_dir_all(&card).unwrap();
        let names: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["Alone", "bad", "faulty", "gain"]);
        let faulty: Vec<_> = files.iter().map(|file| file.is_faulty).collect();
        assert_eq!(faulty, [false, false, true, false]);
        assert!(files[..3].iter().all(|file| file.form.is_none()));
        assert_eq!(files[3].form, form(Vec::new(), &["a"]).ok());
    }
}
