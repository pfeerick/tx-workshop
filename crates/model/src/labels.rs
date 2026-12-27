// SPDX-License-Identifier: GPL-3.0-or-later

//! How a model's labels are written in its file, and how the radio reads them.
//!
//! They are one text with commas in between. In a label, `/c` stands for a comma
//! and `//` for a slash.

use crate::error::Error;
use crate::item::check_name;

/// The longest label.
pub const MAX_LABEL_BYTES: usize = 16;

/// The label that the radio itself makes on a new card. People can rename and
/// delete it like any other. See [`LabelMatch`](crate::LabelMatch) for what is
/// special about it.
pub const FAVORITES: &str = "Favorites";

/// What the radio lists after the labels, for the models without any. A label
/// can't have this name.
pub const UNLABELED: &str = "Unlabeled";

/// What the radio has room for in a model, with the commas and slashes.
const ROOM: usize = 99;

/// The radio takes these out of every label.
const LEFT_OUT: &[u8] = b"\"':-\\";

/// A label as the radio has it. The radio cuts long ones at a byte, which can be
/// in the middle of a letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Label(Vec<u8>);

impl Label {
    /// Checks a name that a person gives to a new label.
    pub fn new(name: &str) -> Result<Label, Error> {
        if name.trim() != name || name.is_empty() {
            return Err(Error::BadValue(
                "a label needs a name, without spaces before or after it",
            ));
        }
        check_name(
            name,
            MAX_LABEL_BYTES,
            "a label is too long for the radio, or has something else than unaccented letters, \
             digits and symbols",
        )?;
        Label::kept(name)
    }

    /// Checks only that the radio keeps a label as it is. The card can have some
    /// that [`Label::new`] refuses.
    pub fn kept(name: &str) -> Result<Label, Error> {
        if name.bytes().any(|letter| LEFT_OUT.contains(&letter)) {
            return Err(Error::BadValue(
                "a label can't have quotation marks, apostrophes, colons, hyphens or backslashes. \
                 The radio would take them out",
            ));
        }
        if name == UNLABELED {
            return Err(Error::BadValue(
                "the radio uses this name for the models without a label",
            ));
        }
        let label = Label(name.into());
        if name.contains("/c") {
            return Err(Error::BadValue(
                "a label can't have a slash before a small c. The radio would read them as a comma",
            ));
        }
        let is_odd = |letter: char| letter.is_control() || letter == char::REPLACEMENT_CHARACTER;
        if name.contains(is_odd) || read(&write(std::slice::from_ref(&label))) != [label.clone()] {
            return Err(Error::BadValue(
                "the radio can't keep a label with this name",
            ));
        }
        Ok(label)
    }

    /// One that a file has, whatever it is like.
    pub fn known(name: &str) -> Label {
        Label(name.into())
    }

    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }

    pub fn is(&self, name: &str) -> bool {
        String::from_utf8_lossy(&self.0) == name
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The labels in a model's text that the radio takes over.
pub(crate) fn read(text: &[u8]) -> Vec<Label> {
    let mut pieces: Vec<&[u8]> = text[..text.len().min(ROOM + 1)]
        .split(|&letter| letter == b',')
        .collect();
    if text.len() > ROOM {
        // It has only a part of this one.
        pieces.pop();
    }
    let mut labels = Vec::new();
    for piece in pieces {
        // In this order. So `a//c` is a comma too, not a slash and a c.
        let mut name = replace(&replace(piece, b"//", b'/'), b"/c", b',');
        name.retain(|letter| !LEFT_OUT.contains(letter));
        name.truncate(MAX_LABEL_BYTES);
        let label = Label(name);
        if !label.0.is_empty() && !label.is(UNLABELED) && !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels
}

fn replace(text: &[u8], pair: &[u8; 2], single: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.first() {
        let is_pair = rest.starts_with(pair);
        out.push(if is_pair { single } else { *first });
        rest = &rest[if is_pair { 2 } else { 1 }..];
    }
    out
}

pub(crate) fn write(labels: &[Label]) -> Vec<u8> {
    let mut out = Vec::new();
    for (index, label) in labels.iter().enumerate() {
        if index > 0 {
            out.push(b',');
        }
        for letter in label.bytes() {
            match letter {
                b'/' => out.extend(b"//"),
                b',' => out.extend(b"/c"),
                _ => out.push(*letter),
            }
        }
    }
    out
}

/// [`write`] for a model, which has only so much room.
pub(crate) fn write_in_model(labels: &[Label]) -> Result<Vec<u8>, Error> {
    let text = write(labels);
    match text.len() <= ROOM {
        true => Ok(text),
        false => Err(Error::BadValue(
            "the radio has no room for this many labels in one model, or for ones this long",
        )),
    }
}

/// The labels with these names, once each. Keeps those of the model that can't be
/// read as text.
pub(crate) fn replaced(labels: &[Label], names: &[String]) -> Result<Vec<Label>, Error> {
    let mut chosen: Vec<Label> = Vec::new();
    for name in names {
        if !chosen.iter().any(|label| label.is(name)) {
            let old = labels.iter().find(|label| label.is(name)).cloned();
            chosen.push(old.map_or_else(|| Label::kept(name), Ok)?);
        }
    }
    Ok(chosen)
}

/// Checks the name of a new label that a person types. Editing a model takes any
/// label that the radio keeps, because the card may have others already.
pub fn check_label_name(name: &str) -> Result<(), Error> {
    Label::new(name).map(drop)
}

/// Whether a model with these labels has room for another one. If not, the radio
/// doesn't let people add it either.
pub fn label_fits(labels: &[String], new: &str) -> bool {
    let all = labels.iter().map(String::as_str).chain([new]);
    let all: Vec<_> = all.map(Label::known).collect();
    write_in_model(&all).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<String> {
        read(text.as_bytes()).iter().map(Label::name).collect()
    }

    /// Each of these is what the simulated T15 made of the text.
    #[test]
    fn reads_what_the_radio_reads() {
        assert_eq!(names("Planes,Gliders"), ["Planes", "Gliders"]);
        assert_eq!(names(""), [""; 0]);
        assert_eq!(names("a/cb,d//e,f/g,m/"), ["a,b", "d/e", "f/g", "m/"]);
        assert_eq!(names("a//c,a///cb,x//,//c"), ["a,", "a/,b", "x/", ","]);
        assert_eq!(names("n/qo/dp"), ["n/qo/dp"]);
        assert_eq!(
            names(" lead,trail ,dup,dup,,planes"),
            [" lead", "trail ", "dup", "planes"]
        );
        assert_eq!(names("Ab-_.+=!?*()[]{}|~^%$@;"), ["Ab_.+=!?*()[]{}|"]);
        assert_eq!(names("\"q\",a:b,'s,h\\i"), ["q", "ab", "s", "hi"]);
        assert_eq!(names("Unlabeled,ok,unlabeled"), ["ok", "unlabeled"]);
        assert_eq!(names("ABCDEFGHIJKLMNOPQRSTUVWXYZ"), ["ABCDEFGHIJKLMNOP"]);
        assert_eq!(names("aaaaaaaaaaaaaaa/cbcd"), ["aaaaaaaaaaaaaaa,"]);
        assert_eq!(names("aaaaaaaaaaaaaaaé"), ["aaaaaaaaaaaaaaa\u{FFFD}"]);
    }

    #[test]
    fn drops_the_label_that_does_not_fit() {
        let five: Vec<_> = (0..5).map(|n| format!("ABCDEFGHIJKLMN{n:02}")).collect();
        let with = |last: &str| names(&format!("{},{last}", five.join(","))).split_off(5);
        assert_eq!(with(&"z".repeat(14)), ["z".repeat(14)]);
        assert_eq!(with(&"z".repeat(15)), [""; 0]);
        assert_eq!(with("yyyyyyyyyyyyy,w"), ["yyyyyyyyyyyyy"]);
        assert_eq!(with("vvvvvvvvvvvv,w"), ["vvvvvvvvvvvv", "w"]);
        assert_eq!(names(&"A".repeat(200)), [""; 0]);
    }

    #[test]
    fn takes_only_names_that_the_radio_keeps() {
        for good in [
            "a",
            "Two words",
            "a,b",
            "a/b",
            "/,",
            "//",
            "c/",
            "Sixteen letters!",
        ] {
            let label = Label::new(good).unwrap();
            assert_eq!(read(&write(&[label.clone(), label])).len(), 1, "{good}");
        }
        for bad in [
            "",
            " ",
            " a",
            "a ",
            "a-b",
            "a:b",
            "a\"b",
            "it's",
            "a\\b",
            "a\tb",
            "café",
            "Unlabeled",
            "km/cell",
            "Seventeen letters",
        ] {
            assert!(check_label_name(bad).is_err(), "{bad}");
        }
        for on_a_card in [" a", "café"] {
            assert!(Label::kept(on_a_card).is_ok(), "{on_a_card}");
        }
        for changed in [
            "",
            "a:b",
            "a\tb",
            "km/cell",
            "Unlabeled",
            "Seventeen letters",
        ] {
            assert!(Label::kept(changed).is_err(), "{changed}");
        }
    }
}
