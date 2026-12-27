// SPDX-License-Identifier: GPL-3.0-or-later

//! How a model's labels are written in its file, and how the radio reads them.
//!
//! They are one text with commas in between. In a label, `/c` stands for a comma
//! and `//` for a slash.

use crate::error::Error;

/// The longest label.
pub const MAX_LABEL_BYTES: usize = 16;

pub(crate) const IS_UNLABELED: &str = "the radio uses this name for the models without a label";
const HAS_LEFT_OUT: &str = "a label can't have quotation marks, apostrophes, colons, hyphens or \
                            backslashes. The radio would take them out";
pub(crate) const CANT_KEEP: &str = "the radio can't keep a label with this name";

/// What the radio has room for in a model, with the commas and slashes.
const ROOM: usize = 99;

/// The radio takes these out of every label.
const LEFT_OUT: &[u8] = b"\"':-\\";

/// The text language that a radio is set to. The radio knows two labels only by
/// their names in it, and can't show the letters of most others. After a change
/// of language, the old names stay on the card as ordinary labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelLanguage {
    /// The label that the radio adds when it has none at all. People can rename
    /// and delete it. See [`LabelMatch`](crate::LabelMatch) for what is special
    /// about it. The Russian one is too long, so a Russian radio adds a shorter
    /// one and then treats it like any other.
    pub favorites: &'static str,
    /// What the radio lists after the labels, for the models without any. It
    /// ignores a label with this name.
    pub unlabeled: &'static str,
    /// The letters that the radio can show besides Latin ones.
    letters: &'static str,
}

impl Default for LabelLanguage {
    /// English.
    fn default() -> Self {
        ENGLISH
    }
}

impl LabelLanguage {
    /// The language of a radio with this `uiLanguage`. English for others, as on
    /// the radio.
    pub(crate) fn of(code: &str) -> LabelLanguage {
        let found = OTHERS.iter().find(|(other, _)| *other == code);
        found.map_or(ENGLISH, |(_, language)| *language)
    }

    /// Checks the name of a new label that a person types. Editing a model takes
    /// any label that the radio keeps, because the card may have others already.
    pub fn check_label(&self, name: &str) -> Result<(), Error> {
        Label::new(name, self).map(drop)
    }

    /// Whether the radio can show a letter.
    pub fn shows(&self, letter: char) -> bool {
        matches!(letter, ' '..='~' | '°' | 'À'..='ſ') || self.letters.contains(letter)
    }
}

/// [`LabelLanguage::unlabeled`] in English. It goes once the screens use the
/// radio's own name.
pub const UNLABELED: &str = ENGLISH.unlabeled;

/// [`LabelLanguage::check_label`] in English. It goes with [`UNLABELED`].
pub fn check_label_name(name: &str) -> Result<(), Error> {
    ENGLISH.check_label(name)
}

const fn language(
    favorites: &'static str,
    unlabeled: &'static str,
    letters: &'static str,
) -> LabelLanguage {
    LabelLanguage {
        favorites,
        unlabeled,
        letters,
    }
}

const ENGLISH: LabelLanguage = language("Favorites", "Unlabeled", "");

/// By `uiLanguage`. Finnish and Dutch radios use the English names.
///
/// The simulated T15 of version 3.1 has these names. Its Chinese, Japanese and
/// Korean fonts have only a few letters, so those aren't offered.
const OTHERS: &[(&str, LabelLanguage)] = &[
    ("ar", language("المفضلة", "بدون تصنيف", ARABIC)),
    ("cn", language("收藏夹", "未分组", "")),
    ("cz", language("Oblíbené", "Bez štítku", "")),
    ("da", language("Favoritter", "Typeløs", "")),
    ("de", language("Favoriten", "Kein Label", "")),
    ("es", language("Favoritos", "Sin categoría", "")),
    ("fr", language("Favoris", "Non catégorisé", "")),
    ("he", language("מועדפים", "ללא שם", HEBREW)),
    ("it", language("Favoriti", "Senza etic.", "")),
    ("jp", language("お気に入り", "ラベルなし", "")),
    ("ko", language("즐겨찾기", "이름 없음", "")),
    ("pl", language("Ulubione", "Bez etyk.", "")),
    ("pt", language("Favoritos", "Sem Etiqueta", "")),
    ("ru", language("Избранное", "Без названия", RUSSIAN)),
    ("se", language("Favoriter", "Utan etikett", "")),
    ("sk", language("Obľúbené", "Bez štítku", "")),
    ("tw", language("收藏夾", "未分組", "")),
    ("ua", language("Обрані", "Без назви", UKRAINIAN)),
];

// What the simulated T15 shows in these languages. The rest stays empty, even
// some letters of the same alphabet.
const ARABIC: &str = "ءآأؤإئابةتثجحخدذرزسشصضطظعغفقكلمنهوىي";
const HEBREW: &str = "אבגדהוזחטיךכלםמןנסעףפץצקרשת";
const RUSSIAN: &str = "АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюяё";
const UKRAINIAN: &str = "ЄІЇАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЬЯабвгдежзийклмнопрстуфхцчшщьюяєії";

/// A label as the radio has it. The radio cuts long ones at a byte, which can be
/// in the middle of a letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Label(Vec<u8>);

impl Label {
    /// Checks a name that a person gives to a new label.
    pub fn new(name: &str, language: &LabelLanguage) -> Result<Label, Error> {
        if name.trim() != name || name.is_empty() {
            return Err(Error::BadValue(
                "a label needs a name, without spaces before or after it",
            ));
        }
        if name == language.unlabeled {
            return Err(Error::BadValue(IS_UNLABELED));
        }
        if name.bytes().any(|letter| LEFT_OUT.contains(&letter)) {
            return Err(Error::BadValue(HAS_LEFT_OUT));
        }
        // It can always show this one, also if it has few others like it.
        if name != language.favorites && !name.chars().all(|letter| language.shows(letter)) {
            return Err(Error::BadValue(
                "the radio can't show some of these letters in the language that it is set to",
            ));
        }
        Label::kept(name)
    }

    /// Checks only that the radio keeps a label as it is. The card can have some
    /// that [`Label::new`] refuses.
    pub fn kept(name: &str) -> Result<Label, Error> {
        let label = Label::known(name);
        if label.0.len() > MAX_LABEL_BYTES {
            return Err(Error::BadValue(
                "a label is too long for the radio. It has room for 16 letters, and one with an \
                 accent or from another alphabet counts as two or more",
            ));
        }
        if label.0.iter().any(|letter| LEFT_OUT.contains(letter)) {
            return Err(Error::BadValue(HAS_LEFT_OUT));
        }
        if name.contains("/c") {
            return Err(Error::BadValue(
                "a label can't have a slash before a small c. The radio would read them as a comma",
            ));
        }
        if name.contains(char::is_control) || label.name() != name || !label.is_kept() {
            return Err(Error::BadValue(CANT_KEEP));
        }
        Ok(label)
    }

    /// The label with a name that [`Label::name`] gave.
    pub fn known(name: &str) -> Label {
        let mut bytes = Vec::with_capacity(name.len());
        let mut rest = name;
        while let Some(first) = rest.chars().next() {
            let part = rest.strip_prefix("\\x").and_then(|rest| rest.get(..2));
            let part = part.and_then(|digits| u8::from_str_radix(digits, 16).ok());
            match part.filter(|byte| !byte.is_ascii()) {
                Some(byte) => {
                    bytes.push(byte);
                    rest = &rest[4..];
                }
                None => {
                    bytes.extend_from_slice(&rest.as_bytes()[..first.len_utf8()]);
                    rest = &rest[first.len_utf8()..];
                }
            }
        }
        Label(bytes)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Label {
        Label(bytes)
    }

    /// Different for different labels. What is left of a letter that the radio
    /// cut is written like `\xC3`. No label has a backslash of its own.
    pub fn name(&self) -> String {
        let mut name = String::with_capacity(self.0.len());
        for part in self.0.utf8_chunks() {
            name.push_str(part.valid());
            for byte in part.invalid() {
                name.push_str(&format!("\\x{byte:02X}"));
            }
        }
        name
    }

    pub fn is(&self, name: &str) -> bool {
        *self == Label::known(name)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Whether the radio reads this label from a model as it is.
    pub fn is_kept(&self) -> bool {
        let label = std::slice::from_ref(self);
        read(&write(label)) == label
    }
}

/// The labels in a model's text that the radio takes over. It also leaves out
/// [`LabelLanguage::unlabeled`].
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
        if !label.0.is_empty() && !labels.contains(&label) {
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

/// [`write`] for a model, which has only so much room. Refuses labels that the
/// radio would read as others.
pub(crate) fn write_in_model(labels: &[Label]) -> Result<Vec<u8>, Error> {
    let text = write(labels);
    if text.len() > ROOM {
        return Err(Error::BadValue(
            "the radio has no room for this many labels in one model, or for ones this long",
        ));
    }
    if read(&text) != labels {
        return Err(Error::BadValue(
            "the radio can't keep one of the labels, because of a slash before a small c. Take \
             that label off first",
        ));
    }
    Ok(text)
}

/// The labels with these names, once each. Only those that `labels` doesn't have
/// are checked.
pub(crate) fn replaced(labels: &[Label], names: &[String]) -> Result<Vec<Label>, Error> {
    let mut chosen: Vec<Label> = Vec::new();
    for name in names {
        let mut label = Label::known(name);
        if !labels.contains(&label) {
            label = Label::kept(name)?;
        }
        if !chosen.contains(&label) {
            chosen.push(label);
        }
    }
    Ok(chosen)
}

/// Whether a model with these labels has room for `new`, or has it already. If
/// not, the radio doesn't let people add it either.
pub fn label_fits(labels: &[String], new: &str) -> bool {
    let all = labels.iter().map(String::as_str).chain([new]);
    let all: Vec<_> = all.map(Label::known).collect();
    labels.iter().any(|label| label == new) || write(&all).len() <= ROOM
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
        assert_eq!(
            names("Unlabeled,ok,unlabeled"),
            ["Unlabeled", "ok", "unlabeled"]
        );
        assert_eq!(names("ABCDEFGHIJKLMNOPQRSTUVWXYZ"), ["ABCDEFGHIJKLMNOP"]);
        assert_eq!(names("aaaaaaaaaaaaaaa/cbcd"), ["aaaaaaaaaaaaaaa,"]);
        assert_eq!(names("aaaaaaaaaaaaaaaé"), ["aaaaaaaaaaaaaaa\\xC3"]);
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
        let english = LabelLanguage::default();
        for good in [
            "a",
            "Two words",
            "a,b",
            "a/b",
            "/,",
            "//",
            "c/",
            "Sixteen letters!",
            "Łódź, café",
            "Kein Label",
        ] {
            let label = Label::new(good, &english).unwrap();
            assert_eq!(read(&write(&[label.clone(), label])).len(), 1, "{good}");
        }
        for changed in [
            "",
            "a-b",
            "a:b",
            "a\"b",
            "it's",
            "a\\b",
            "a\tb",
            "km/cell",
            "Seventeen letters",
            "Sixteen létters!",
            "\\x41",
            "\\xC3\\xA9",
        ] {
            assert!(english.check_label(changed).is_err(), "{changed}");
            assert!(Label::kept(changed).is_err(), "{changed}");
        }
        for on_a_card in [" ", " a", "a ", "Unlabeled", "Планер", "機"] {
            assert!(english.check_label(on_a_card).is_err(), "{on_a_card}");
            assert!(Label::kept(on_a_card).is_ok(), "{on_a_card}");
        }
        // The radio cut these. Nobody can type them.
        for cut in [&b"\xC3"[..], b"a\xF0\x9F", b"\xC3\xC3x"] {
            let name = Label(cut.to_vec()).name();
            assert_eq!(Label::kept(&name).unwrap().bytes(), cut);
            assert!(english.check_label(&name).is_err());
        }
    }

    /// The simulated T15 adds and ignores these names.
    #[test]
    fn follows_the_language_of_the_radio() {
        let german = LabelLanguage::of("de");
        assert_eq!(german.favorites, "Favoriten");
        assert!(german.check_label("Unlabeled").is_ok());
        assert!(german.check_label("Kein Label").is_err());
        for unknown in ["", "xx", "DE", "nl", "fi", "en"] {
            assert_eq!(LabelLanguage::of(unknown), LabelLanguage::default());
        }
        for (code, language) in OTHERS {
            let result = language.check_label(language.favorites);
            assert_eq!(result.is_ok(), *code != "ru");
            let result = language.check_label(language.unlabeled);
            assert!(matches!(result, Err(Error::BadValue(IS_UNLABELED))));
            assert!(!language.shows('Ω'));
        }
        let russian = LabelLanguage::of("ru");
        assert!(russian.check_label("Планер").is_ok());
        assert!(russian.check_label("Планер1").is_ok());
        assert!(russian.check_label("Їжак").is_err());
        assert!(LabelLanguage::of("ua").check_label("Їжак").is_ok());
    }
}
