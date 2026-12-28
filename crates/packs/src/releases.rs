// SPDX-License-Identifier: GPL-3.0-or-later

//! What EdgeTX offers to download, and which of it fits a radio.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};

const SITE: &str = "https://github.com/EdgeTX";
const VOICE_FILE: &str = "edgetx-sdcard-sounds-";
/// The name of the release that follows EdgeTX's development.
pub(crate) const DEVELOPMENT: &str = "latest";

/// The languages that a radio can speak, by their value for `ttsLanguage`,
/// which is also their folder in `SOUNDS`. Not all have a voice to download.
pub const LANGUAGES: [(&str, &str); 22] = [
    ("ar", "Arabic"),
    ("cn", "Chinese"),
    ("cz", "Czech"),
    ("da", "Danish"),
    ("de", "German"),
    ("en", "English"),
    ("es", "Spanish"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("he", "Hebrew"),
    ("hu", "Hungarian"),
    ("it", "Italian"),
    ("jp", "Japanese"),
    ("ko", "Korean"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("se", "Swedish"),
    ("sk", "Slovak"),
    ("tw", "Chinese (Taiwan)"),
    ("ua", "Ukrainian"),
];

/// The voices of release 2.12.3, for when the list of files can't be read.
const VOICES: [&str; 25] = [
    "cn",
    "cz",
    "da",
    "de",
    "en",
    "en_gb-glados",
    "en_gb-libby",
    "en_gb-ryan",
    "en_us-guy",
    "en_us-joshua-bardwell",
    "en_us-michelle",
    "en_us-sara",
    "es",
    "es_cl-catalina",
    "fr",
    "it",
    "jp",
    "ko",
    "pl",
    "pt",
    "ru",
    "se",
    "tw",
    "ua-ostap",
    "ua-polina",
];

/// The folder in `SOUNDS` that a radio reads with this `ttsLanguage`. It speaks
/// English if it doesn't know the language.
pub fn voice_folder(language: &str) -> &'static str {
    let known = LANGUAGES.iter().find(|(code, _)| *code == language);
    known.map_or("en", |(code, _)| code)
}

/// The two kinds of packs. Each has its own page and its own release numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Scripts, widgets, themes and templates for one size of screen.
    Card,
    /// The spoken messages in one language, by one speaker.
    Voice,
}

impl Kind {
    fn project(self) -> &'static str {
        match self {
            Kind::Card => "edgetx-sdcard",
            Kind::Voice => "edgetx-sdcard-sounds",
        }
    }

    /// The page that the packs come from, for people to look at.
    pub fn page(self) -> String {
        format!("{SITE}/{}/releases", self.project())
    }

    /// The list of all releases and their files.
    pub(crate) fn list_address(self) -> String {
        let project = self.project();
        format!("https://api.github.com/repos/EdgeTX/{project}/releases")
    }

    /// Leads to the same file in the newest numbered release.
    pub(crate) fn newest_address(self) -> String {
        format!("{}/latest/download/{}", self.page(), self.index())
    }

    pub(crate) fn address(self, tag: &str, file: &str) -> String {
        format!("{}/download/{tag}/{file}", self.page())
    }

    /// The file in each release that describes the others.
    pub(crate) fn index(self) -> &'static str {
        match self {
            Kind::Card => "sdcard.json",
            Kind::Voice => "sounds.json",
        }
    }
}

/// The first three numbers of a version, such as `v2.12.3` or `3.1.0-dev`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version(u32, u32, u32);

impl Version {
    /// Numbers that aren't there count as 0. The first has to be there.
    fn read(text: &str) -> Option<Version> {
        let mut numbers = text.trim().trim_start_matches('v').split('.').map(|part| {
            let end = part.find(|c: char| !c.is_ascii_digit());
            part[..end.unwrap_or(part.len())].parse().ok()
        });
        let first = numbers.next()??;
        let mut next = || numbers.next().flatten().unwrap_or(0);
        Some(Version(first, next(), next()))
    }

    fn series(self) -> (u32, u32) {
        (self.0, self.1)
    }
}

/// One release of packs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub kind: Kind,
    /// Its name, such as `v2.12.3`, or `latest` for the one that follows
    /// EdgeTX's development.
    pub tag: String,
    /// Names and sizes. Empty if the list couldn't be read.
    files: Vec<(String, Option<u64>)>,
}

impl Release {
    pub fn is_development(&self) -> bool {
        self.tag == DEVELOPMENT
    }

    /// The card pack for a screen, by the zip's name without its ending.
    pub(crate) fn card(&self, name: &str, radios: Vec<String>) -> Offer {
        let file = format!("{name}.zip");
        let bytes = self.files.iter().find(|(other, _)| *other == file);
        Offer {
            kind: Kind::Card,
            name: name.to_owned(),
            release: self.tag.clone(),
            bytes: bytes.and_then(|(_, bytes)| *bytes),
            radios,
            file,
        }
    }

    fn version(&self) -> Option<Version> {
        Version::read(&self.tag)
    }
}

/// Whether one release takes the place of the other: both have the same first
/// two numbers.
pub(crate) fn same_series(one: &str, other: &str) -> bool {
    match (Version::read(one), Version::read(other)) {
        (Some(one), Some(other)) => one.series() == other.series(),
        _ => one == other,
    }
}

/// A pack that EdgeTX offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub kind: Kind,
    /// EdgeTX's name for it, such as `c480x320` or `en_gb-libby`.
    pub name: String,
    /// The name of its [`Release`].
    pub release: String,
    /// The size of the download, if known.
    pub bytes: Option<u64>,
    /// The short names of the radios that a card pack is for, such as `t15`.
    pub radios: Vec<String>,
    pub(crate) file: String,
}

/// A person's choice of voice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    pub offer: Offer,
    /// The value that `ttsLanguage` in the radio's settings needs, and the
    /// voice's folder. A card holds one voice for each.
    pub language: &'static str,
    /// The language in English.
    pub language_name: &'static str,
    /// EdgeTX's description, such as `British English Female Voice
    /// (en-GB-Libby)`. Some have none.
    pub description: Option<String>,
}

/// The releases of one kind that a person can choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Releases {
    /// The numbered ones with the newest first, then the one that follows
    /// EdgeTX's development.
    list: Vec<Release>,
    /// Whether only the newest are here, because the list of all of them
    /// couldn't be read.
    pub is_shortened: bool,
}

impl Releases {
    /// Reads GitHub's list. Leaves out what people shouldn't use: test releases,
    /// and the voices that follow development, which are older than the others.
    pub(crate) fn read(kind: Kind, json: &[u8]) -> Result<Releases> {
        let read: Vec<Value> = serde_json::from_slice(json)
            .map_err(|error| Error::BadList(kind.list_address(), error.to_string()))?;
        let release = |value: &Value| {
            let tag = value["tag_name"].as_str()?;
            let is_test = value["prerelease"].as_bool()? || value["draft"] == Value::Bool(true);
            let is_numbered = is_numbered(tag) && !is_test;
            if !is_numbered && !(tag == DEVELOPMENT && kind == Kind::Card) {
                return None;
            }
            let file = |asset: &Value| {
                let name = asset["name"].as_str().filter(|name| is_plain(name))?;
                Some((name.to_owned(), asset["size"].as_u64()))
            };
            Some(Release {
                kind,
                tag: tag.to_owned(),
                files: value["assets"]
                    .as_array()?
                    .iter()
                    .filter_map(file)
                    .collect(),
            })
        };
        Ok(Releases::sorted(read.iter().filter_map(release).collect()))
    }

    /// The newest numbered release, whose name is in an address that
    /// [`Kind::newest_address`] led to.
    pub(crate) fn newest_only(kind: Kind, redirects: &[String]) -> Option<Releases> {
        let start = kind.address("", "");
        let start = start.trim_end_matches('/');
        let tag = (redirects.iter())
            .filter_map(|address| address.strip_prefix(start)?.strip_prefix('/'))
            .find_map(|rest| rest.split('/').next().filter(|tag| is_numbered(tag)))?;
        let files = match kind {
            Kind::Card => Vec::new(),
            Kind::Voice => (VOICES.iter())
                .map(|voice| (format!("{VOICE_FILE}{voice}-{}.zip", &tag[1..]), None))
                .collect(),
        };
        let mut list = vec![Release {
            kind,
            tag: tag.to_owned(),
            files,
        }];
        if kind == Kind::Card {
            list.push(Release {
                kind,
                tag: DEVELOPMENT.to_owned(),
                files: Vec::new(),
            });
        }
        Some(Releases {
            is_shortened: true,
            ..Releases::sorted(list)
        })
    }

    /// Adds releases that the list doesn't have.
    pub(crate) fn with(self, others: Releases) -> Releases {
        let mut list = self.list;
        for other in others.list {
            if !list.iter().any(|release| release.tag == other.tag) {
                list.push(other);
            }
        }
        Releases::sorted(list)
    }

    fn sorted(mut list: Vec<Release>) -> Releases {
        // Development has no version, which counts as the oldest.
        list.sort_by_key(|release| std::cmp::Reverse(release.version()));
        Releases {
            list,
            is_shortened: false,
        }
    }

    pub fn all(&self) -> &[Release] {
        &self.list
    }

    /// The release to recommend for a firmware version, as `semver` in the
    /// radio's settings gives it. For the simulated radio, use its module's
    /// version. Without one, this is the newest numbered release.
    pub fn fitting(&self, firmware: Option<&str>) -> Option<&Release> {
        let numbered = || (self.list.iter()).filter_map(|r| Some((r, r.version()?)));
        let newest = numbered().next();
        let Some(firmware) = firmware.and_then(Version::read) else {
            return newest.map(|(release, _)| release).or(self.list.first());
        };
        let same = numbered().find(|(_, version)| version.series() == firmware.series());
        if let Some((release, _)) = same {
            return Some(release);
        }
        if newest.is_none_or(|(_, version)| version < firmware) {
            // The firmware is newer than every numbered release.
            let development = self.list.iter().find(|release| release.is_development());
            return development.or(newest.map(|(release, _)| release));
        }
        // The nearest one that is newer than the firmware.
        let mut newer = numbered().filter(|(_, version)| *version > firmware);
        newer.next_back().map(|(release, _)| release)
    }

    /// The release to offer as an update for a pack of the release named `tag`.
    /// There is none for the one that follows development, which changes without
    /// a new name.
    pub fn newer_than(&self, tag: &str) -> Option<&Release> {
        let release = self.newest_like(tag)?;
        (release.version() > Version::read(tag)).then_some(release)
    }

    /// The newest release that takes the place of the one named `tag`.
    pub(crate) fn newest_like(&self, tag: &str) -> Option<&Release> {
        self.list
            .iter()
            .find(|release| same_series(&release.tag, tag))
    }

    /// The release that a card's or pack's own version, such as `2.12.3`, stands
    /// for. EdgeTX doesn't keep this exact.
    pub fn named(&self, version: &str) -> Option<&Release> {
        let version = Version::read(version)?;
        self.list.iter().find(|r| r.version() == Some(version))
    }
}

fn is_numbered(tag: &str) -> bool {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let parts = tag.strip_prefix('v').map(|numbers| numbers.split('.'));
    parts.is_some_and(|mut parts| parts.clone().count() == 3 && parts.all(is_number))
}

/// Whether a name can go into an address and a file's name as it is.
pub(crate) fn is_plain(name: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-+".contains(c);
    !name.is_empty() && name.len() <= 100 && !name.starts_with('.') && name.chars().all(is_plain)
}

/// The folder of a voice and its language in English. The folder is the first
/// two letters of its name. The radio has no language for some, such as `hk`,
/// and couldn't play them.
pub(crate) fn language_of(voice: &str) -> Option<(&'static str, &'static str)> {
    let mut languages = LANGUAGES.iter();
    languages
        .find(|(code, _)| Some(*code) == voice.get(..2))
        .copied()
}

/// The voices of a release, sorted by language. `descriptions` is its
/// `sounds.json`, which doesn't say to which file an item belongs.
pub(crate) fn voices(release: &Release, descriptions: &[Value]) -> Vec<Voice> {
    let mut voices: Vec<Voice> = (release.files.iter())
        .filter_map(|(file, bytes)| {
            let (name, version) = file.strip_prefix(VOICE_FILE)?.rsplit_once('-')?;
            Version::read(version.strip_suffix(".zip")?)?;
            let (language, language_name) = language_of(name)?;
            Some(Voice {
                offer: Offer {
                    kind: Kind::Voice,
                    name: name.to_owned(),
                    release: release.tag.clone(),
                    bytes: *bytes,
                    radios: Vec::new(),
                    file: file.clone(),
                },
                language,
                language_name,
                description: None,
            })
        })
        .collect();
    voices.sort_by(|a, b| (a.language_name, &a.offer.name).cmp(&(b.language_name, &b.offer.name)));
    describe(&mut voices, descriptions);
    voices
}

/// Finds each voice's description: the one that names its speaker, or the only
/// one left for its language.
fn describe(voices: &mut [Voice], descriptions: &[Value]) {
    let mut left: Vec<(&str, &str)> = (descriptions.iter())
        .filter_map(|item| Some((item["directory"].as_str()?, item["description"].as_str()?)))
        .collect();
    for voice in voices.iter_mut() {
        let Some((_, speaker)) = voice.offer.name.split_once('-') else {
            continue;
        };
        let found = left.iter().position(|(language, text)| {
            *language == voice.language && text.to_lowercase().contains(speaker)
        });
        voice.description = found.map(|place| left.remove(place).1.to_owned());
    }
    for voice in voices
        .iter_mut()
        .filter(|voice| voice.description.is_none())
    {
        let mut fitting = left
            .iter()
            .filter(|(language, _)| *language == voice.language);
        if let (Some((_, text)), None) = (fitting.next(), fitting.next()) {
            voice.description = Some((*text).to_owned());
        }
    }
}

/// Which card pack each radio needs, from a release's `sdcard.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RadioList(Vec<(String, String)>);

impl RadioList {
    pub fn read(json: &[u8]) -> Result<RadioList> {
        let bad = |reason: &str| Error::BadList(Kind::Card.index().into(), reason.into());
        let read: Value = serde_json::from_slice(json).map_err(|e| bad(&e.to_string()))?;
        let targets = read["targets"].as_array().ok_or(bad("it has no radios"))?;
        let radio = |target: &Value| {
            let short_name = target[1].as_str()?.strip_suffix('-')?.to_owned();
            let zip = target[2].as_str().filter(|zip| is_plain(zip))?.to_owned();
            Some((short_name, zip))
        };
        Ok(RadioList(targets.iter().filter_map(radio).collect()))
    }

    /// The zip's name without its ending. `board` is the radio's name in its
    /// settings.
    pub fn zip_for(&self, board: &str) -> Option<&str> {
        let name = short_name(board);
        let (_, zip) = self.0.iter().find(|(radio, _)| *radio == name)?;
        Some(zip)
    }

    /// The names of all zips, each once.
    pub fn zips(&self) -> BTreeSet<&str> {
        self.0.iter().map(|(_, zip)| zip.as_str()).collect()
    }

    pub fn radios_of(&self, zip: &str) -> Vec<String> {
        let radios = self.0.iter().filter(|(_, other)| other == zip);
        radios.map(|(radio, _)| radio.clone()).collect()
    }
}

/// EdgeTX writes `x9d+2019` as `x9dp2019` where a plus sign is awkward.
pub(crate) fn short_name(board: &str) -> String {
    board.replace('+', "p")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn releases(kind: Kind, tags: &[&str]) -> Releases {
        let json: Vec<Value> = (tags.iter())
            .map(|tag| {
                let is_test = tag.contains("rc") || *tag == DEVELOPMENT;
                serde_json::json!({"tag_name": tag, "prerelease": is_test, "assets": []})
            })
            .collect();
        Releases::read(kind, Value::Array(json).to_string().as_bytes()).unwrap()
    }

    #[test]
    fn recommends_the_release_that_fits_the_firmware() {
        let tags = [
            "latest",
            "v2.12.10",
            "v2.12.9",
            "v3.0.0-rc1",
            "v2.10.5",
            "v2.11.5",
            "nightly",
        ];
        let card = releases(Kind::Card, &tags);
        let voice = releases(Kind::Voice, &tags);
        let tag = |releases: &Releases, firmware| {
            releases
                .fitting(firmware)
                .map(|release| release.tag.clone())
        };
        for (firmware, card_tag, voice_tag) in [
            (Some("2.10.0"), "v2.10.5", "v2.10.5"),
            (Some("2.11.9"), "v2.11.5", "v2.11.5"),
            (Some("2.12.2"), "v2.12.10", "v2.12.10"),
            (Some("3.1.0"), "latest", "v2.12.10"),
            (Some("2.13.0-dev"), "latest", "v2.12.10"),
            // Older than every release: the nearest.
            (Some("2.8.1"), "v2.10.5", "v2.10.5"),
            (Some("?"), "v2.12.10", "v2.12.10"),
            (None, "v2.12.10", "v2.12.10"),
        ] {
            assert_eq!(
                tag(&card, firmware).as_deref(),
                Some(card_tag),
                "{firmware:?}"
            );
            assert_eq!(
                tag(&voice, firmware).as_deref(),
                Some(voice_tag),
                "{firmware:?}"
            );
        }
        assert_eq!(card.all().len(), 5);
        assert_eq!(voice.all().len(), 4);
        assert_eq!(
            tag(&releases(Kind::Card, &["latest"]), None).unwrap(),
            "latest"
        );
        assert_eq!(releases(Kind::Voice, &["latest"]).fitting(None), None);

        assert_eq!(card.named("2.11.5\n").unwrap().tag, "v2.11.5");
        assert_eq!(card.named("2.11.6"), None);
        let newer = |tag| card.newer_than(tag).map(|release| release.tag.as_str());
        assert_eq!(
            (newer("v2.12.9"), newer("v2.12.10")),
            (Some("v2.12.10"), None)
        );
        assert_eq!((newer("latest"), newer("v2.9.0")), (None, None));
        assert!(same_series("v2.12.3", "v2.12.10") && !same_series("v2.1.0", "v2.12.0"));
        assert!(same_series("latest", "latest") && !same_series("latest", "v2.12.0"));
    }

    #[test]
    fn finds_the_newest_release_without_the_list() {
        let redirects = |kind: Kind| {
            [
                kind.address("v2.12.3", kind.index()),
                "https://files.example/v9.9.9/x".to_owned(),
            ]
        };
        let card = Releases::newest_only(Kind::Card, &redirects(Kind::Card)).unwrap();
        assert!(card.is_shortened);
        assert_eq!(card.fitting(None).unwrap().tag, "v2.12.3");
        assert_eq!(card.fitting(Some("3.1.0")).unwrap().tag, "latest");
        let voice = Releases::newest_only(Kind::Voice, &redirects(Kind::Voice)).unwrap();
        let found = voices(voice.fitting(Some("3.1.0")).unwrap(), &[]);
        assert_eq!(found.len(), 25);
        let libby = found
            .iter()
            .find(|voice| voice.offer.name == "en_gb-libby")
            .unwrap();
        assert_eq!(
            libby.offer.file,
            "edgetx-sdcard-sounds-en_gb-libby-2.12.3.zip"
        );
        assert_eq!(
            Releases::newest_only(Kind::Voice, &redirects(Kind::Card)),
            None
        );
    }

    #[test]
    fn lists_the_voices_that_a_radio_can_use() {
        let files = [
            "en-2.12.3",
            "en_gb-libby-2.12.3",
            "en_us-ann-marie-2.12.3",
            "hk-2.12.3",
            "pl-2.12.3",
            "es-2.12.3",
            "ua-ostap-2.12.3",
            "ua-new-2.12.3",
        ];
        let mut assets: Vec<Value> = (files.iter())
            .map(|file| serde_json::json!({"name": format!("{VOICE_FILE}{file}.zip"), "size": 7}))
            .collect();
        assets.push(serde_json::json!({"name": "sounds.json", "size": 9}));
        assets.push(serde_json::json!({"name": "../../evil-1.zip"}));
        let json = serde_json::json!([
            {"tag_name": "v2.12.3", "prerelease": false, "assets": assets}
        ]);
        let releases = Releases::read(Kind::Voice, json.to_string().as_bytes()).unwrap();
        let item = |directory: &str, description: &str| serde_json::json!({"directory": directory, "description": description});
        let descriptions = serde_json::json!([
            item("en", "Irish"),
            item("en", "Female (en-GB-Libby)"),
            item("en", "US-Ann-Marie"),
            item("es", "One"),
            item("es", "Two"),
            item("ua", "Male (OstapNeural)"),
            item("ua", "Other"),
        ]);
        let found = voices(&releases.all()[0], descriptions.as_array().unwrap());
        let found: Vec<_> = (found.iter())
            .map(|v| {
                (
                    v.offer.name.as_str(),
                    v.language,
                    v.description.as_deref(),
                    v.offer.bytes,
                )
            })
            .collect();
        let size = Some(7);
        assert_eq!(
            found,
            [
                ("en", "en", Some("Irish"), size),
                ("en_gb-libby", "en", Some("Female (en-GB-Libby)"), size),
                ("en_us-ann-marie", "en", Some("US-Ann-Marie"), size),
                ("pl", "pl", None, size),
                // Two are left for it, so nothing says which is right.
                ("es", "es", None, size),
                ("ua-new", "ua", Some("Other"), size),
                ("ua-ostap", "ua", Some("Male (OstapNeural)"), size),
            ]
        );
        assert_eq!((voice_folder("de"), voice_folder("xx")), ("de", "en"));
    }

    #[test]
    fn finds_the_pack_for_a_radio() {
        let list = RadioList::read(
            br#"{"targets": [["One", "x9dp2019-", "bw212x64"], ["Two", "t15-", "c480x320"],
                ["Three", "tx15-", "c480x320"], ["Bad", "bad-", "../x"], ["Short"], 7]}"#,
        )
        .unwrap();
        assert_eq!(list.zip_for("x9d+2019"), Some("bw212x64"));
        assert_eq!(list.zip_for("t15"), Some("c480x320"));
        assert_eq!((list.zip_for("bad"), list.zip_for("t1")), (None, None));
        assert_eq!(list.radios_of("c480x320"), ["t15", "tx15"]);
        assert!(RadioList::read(b"[]").is_err() && RadioList::read(b"<html>").is_err());
    }
}
