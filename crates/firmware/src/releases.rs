// SPDX-License-Identifier: GPL-3.0-or-later

//! The firmware that EdgeTX offers to download.

use jiff::Timestamp;
use serde_json::Value;

use crate::file::Format;
use crate::radio::Radio;

const PAGE: &str = "https://github.com/EdgeTX/edgetx/releases";
pub(crate) const LIST: &str = "https://api.github.com/repos/EdgeTX/edgetx/releases?per_page=100";
/// Leads to the page of the newest release.
pub(crate) const NEWEST: &str = "https://github.com/EdgeTX/edgetx/releases/latest";

/// The numbers of a release, such as `v2.12.6`, or `v3.0.0-rc2` for a test
/// release, which is older than `v3.0.0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    numbers: [u32; 3],
    /// The largest number for a release that isn't a test.
    test: u32,
}

impl Version {
    fn read(tag: &str) -> Option<Version> {
        let (numbers, test) = match tag.strip_prefix('v')?.split_once("-rc") {
            Some((numbers, test)) => (numbers, number(test)?),
            None => (&tag[1..], u32::MAX),
        };
        let mut parts = numbers.split('.').map(number);
        let numbers = [parts.next()??, parts.next()??, parts.next()??];
        (parts.next().is_none()).then_some(Version { numbers, test })
    }
}

fn number(text: &str) -> Option<u32> {
    let is_number = text.bytes().all(|b| b.is_ascii_digit());
    is_number.then(|| text.parse().ok()).flatten()
}

/// One release of EdgeTX. Its download has the firmware for all radios.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Its name, such as `v2.12.6`.
    pub tag: String,
    /// Whether it is for people who try out what comes next. The newest radios
    /// can have firmware only in one of these.
    pub is_test: bool,
    pub published: Option<Timestamp>,
    /// The size of the download, if known.
    pub bytes: Option<u64>,
    /// The checksum of the download, if GitHub has one. It is missing for older
    /// releases.
    pub(crate) sha256: Option<String>,
    version: Version,
}

impl Release {
    fn new(tag: &str) -> Option<Release> {
        let version = Version::read(tag)?;
        Some(Release {
            tag: tag.to_owned(),
            is_test: version.test != u32::MAX,
            published: None,
            bytes: None,
            sha256: None,
            version,
        })
    }

    /// The page with what is new in it, for people to read.
    pub fn page(&self) -> String {
        format!("{PAGE}/tag/{}", self.tag)
    }

    fn file(&self) -> String {
        format!("edgetx-firmware-{}.zip", self.tag)
    }

    pub(crate) fn address(&self) -> String {
        format!("{PAGE}/download/{}/{}", self.tag, self.file())
    }
}

/// The releases that a person can choose from, the newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Releases {
    list: Vec<Release>,
    /// Whether only the newest is here, because the list of all of them couldn't
    /// be read.
    pub is_shortened: bool,
}

impl Releases {
    /// Reads GitHub's list. Leaves out builds without a number, and releases
    /// without firmware.
    pub(crate) fn read(json: &[u8]) -> Result<Releases, String> {
        let read: Vec<Value> = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        let release = |value: &Value| {
            let mut release = Release::new(value["tag_name"].as_str()?)?;
            if value["draft"] == Value::Bool(true) {
                return None;
            }
            release.is_test |= value["prerelease"].as_bool()?;
            let files = value["assets"].as_array()?;
            let file = files
                .iter()
                .find(|f| f["name"] == release.file().as_str())?;
            release.bytes = file["size"].as_u64();
            let digest = file["digest"].as_str();
            release.sha256 = digest
                .and_then(|digest| digest.strip_prefix("sha256:"))
                .map(str::to_lowercase);
            let published = value["published_at"].as_str();
            release.published = published.and_then(|time| time.parse().ok());
            Some(release)
        };
        Ok(Releases::sorted(read.iter().filter_map(release).collect()))
    }

    /// The newest release, whose name is in an address that [`NEWEST`] led to.
    pub(crate) fn newest_only(redirects: &[String]) -> Option<Releases> {
        let start = format!("{PAGE}/tag/");
        let mut tags = redirects.iter().filter_map(|a| a.strip_prefix(&start));
        let release = tags.find_map(Release::new)?;
        Some(Releases {
            list: vec![release],
            is_shortened: true,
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
        list.sort_by_key(|release| std::cmp::Reverse(release.version));
        Releases {
            list,
            is_shortened: false,
        }
    }

    /// Sorts the names of releases, the newest first.
    pub(crate) fn age(tag: &str) -> impl Ord + use<> {
        std::cmp::Reverse(Version::read(tag))
    }

    pub fn all(&self) -> &[Release] {
        &self.list
    }

    /// The newest one that isn't a test.
    pub fn recommended(&self) -> Option<&Release> {
        self.list.iter().find(|release| !release.is_test)
    }

    /// The release to offer as an update for the one named `tag`, or for firmware
    /// with the [version](crate::Firmware::version) `tag`. A test release is only
    /// offered in place of another one.
    pub fn newer_than(&self, tag: &str) -> Option<&Release> {
        let old = Release::new(tag.split(' ').next()?)?;
        let mut newer = self.list.iter().filter(|new| new.version > old.version);
        newer.find(|new| old.is_test || !new.is_test)
    }
}

/// Whether a file in a release's zip is for this radio. All are named by the
/// radio, the first 7 characters of the commit, and the kind of file.
///
/// `has_hall_sticks` only matters for the x9e, which had two files until 2.12.6.
/// Later there is one for both.
pub(crate) fn file_for<'a>(
    names: impl Iterator<Item = &'a str> + Clone,
    radio: &Radio,
    has_hall_sticks: bool,
) -> Option<&'a str> {
    // The older names of some come after the ones of today.
    let starts: &[&str] = match radio.board {
        "x9d+2019" => &["x9dp2019"],
        "x10express" => &["x10express", "x10-access"],
        "x7access" => &["x7access", "x7-access"],
        "x9e" if has_hall_sticks => &["x9e-hall", "x9e"],
        board => &[board],
    };
    let end = match radio.format() {
        Format::Bin => ".bin",
        Format::Uf2 => ".uf2",
    };
    starts.iter().find_map(|start| {
        names.clone().find(|name| {
            let commit = (name.strip_prefix(start))
                .and_then(|rest| rest.strip_prefix('-')?.strip_suffix(end));
            commit.is_some_and(|commit| {
                commit.len() == 7 && commit.bytes().all(|b| b.is_ascii_hexdigit())
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(tags: &[&str]) -> Releases {
        let release = |tag: &&str| {
            serde_json::json!({
                "tag_name": tag,
                "prerelease": tag.contains("-rc"),
                "published_at": "2026-10-12T05:30:46Z",
                "assets": [
                    {"name": "other.zip", "size": 1},
                    {"name": format!("edgetx-firmware-{tag}.zip"), "size": 5, "digest": "sha256:AB"},
                ],
            })
        };
        let json = Value::Array(tags.iter().map(release).collect());
        Releases::read(json.to_string().as_bytes()).unwrap()
    }

    fn tags(releases: &Releases) -> Vec<&str> {
        releases.all().iter().map(|r| r.tag.as_str()).collect()
    }

    #[test]
    fn sorts_releases_and_leaves_out_others() {
        let all = [
            "v2.9.4",
            "v2.12.6",
            "v3.0.0-rc2",
            "nightly",
            "v3.0.0-rc10",
            "2.12",
            "v2.12.10",
        ];
        let releases = list(&all);
        let expected = ["v3.0.0-rc10", "v3.0.0-rc2", "v2.12.10", "v2.12.6", "v2.9.4"];
        assert_eq!(tags(&releases), expected);
        let recommended = releases.recommended().unwrap();
        assert_eq!(recommended.tag, "v2.12.10");
        assert_eq!(recommended.sha256.as_deref(), Some("ab"));
        assert_eq!(recommended.bytes, Some(5));
        assert!(
            recommended
                .address()
                .ends_with("/download/v2.12.10/edgetx-firmware-v2.12.10.zip")
        );
        // Without firmware, and rubbish.
        assert!(
            Releases::read(br#"[{"tag_name": "v2.1.0", "prerelease": false, "assets": []}]"#)
                .unwrap()
                .all()
                .is_empty()
        );
        assert!(Releases::read(b"{}").is_err());
    }

    #[test]
    fn offers_updates() {
        let releases = list(&["v2.12.6", "v3.0.0-rc1", "v3.0.0-rc2"]);
        let newer = |tag| releases.newer_than(tag).map(|release| &release.tag[..]);
        assert_eq!(newer("v2.11.5"), Some("v2.12.6"));
        assert_eq!(newer("v2.11.5 (2273bda7)"), Some("v2.12.6"));
        assert_eq!(newer("v2.12.6"), None);
        assert_eq!(newer("v3.0.0-rc1"), Some("v3.0.0-rc2"));
        assert_eq!(newer("v3.0.0-rc2"), None);
        assert_eq!(newer("rubbish"), None);
        let releases = list(&["v3.0.0-rc2", "v3.0.0"]);
        assert_eq!(releases.newer_than("v3.0.0-rc2").unwrap().tag, "v3.0.0");
    }

    #[test]
    fn the_newest_can_be_found_without_the_list() {
        let page = "https://github.com/EdgeTX/edgetx/releases/tag/v2.12.6".to_owned();
        let newest = Releases::newest_only(&[page]).unwrap();
        assert!(newest.is_shortened);
        assert_eq!(tags(&newest), ["v2.12.6"]);
        assert_eq!(
            tags(&list(&["v2.12.6", "v2.12.2"]).with(newest)),
            ["v2.12.6", "v2.12.2"]
        );
        assert_eq!(
            Releases::newest_only(&["https://example.com/tag/v2.12.6".into()]),
            None
        );
    }

    #[test]
    fn finds_the_file_for_each_radio() {
        let file = |names: &[&'static str], board, hall| {
            let radio = Radio::for_board(board).unwrap();
            file_for(names.iter().copied(), radio, hall)
        };
        let names = [
            "fw.json",
            "t15pro-651ae12.uf2",
            "t15-651ae12.bin",
            "x9dp-651ae12.bin",
            "x9dp2019-651ae12.bin",
            "x9e-hall-651ae12.bin",
            "x9e-651ae12.bin",
            "x10-651ae12.bin",
            "x10-access-651ae12.bin",
            "v12-651ae12.bin",
        ];
        assert_eq!(file(&names, "t15", false), Some("t15-651ae12.bin"));
        assert_eq!(file(&names, "t15pro", false), Some("t15pro-651ae12.uf2"));
        assert_eq!(
            file(&names, "x9d+2019", false),
            Some("x9dp2019-651ae12.bin")
        );
        assert_eq!(file(&names, "x9e", false), Some("x9e-651ae12.bin"));
        assert_eq!(file(&names, "x9e", true), Some("x9e-hall-651ae12.bin"));
        assert_eq!(
            file(&["x9e-651ae12.bin"], "x9e", true),
            Some("x9e-651ae12.bin")
        );
        assert_eq!(file(&names, "x10", false), Some("x10-651ae12.bin"));
        assert_eq!(
            file(&names, "x10express", false),
            Some("x10-access-651ae12.bin")
        );
        // The old v12, and a radio that wasn't there yet.
        assert_eq!(file(&names, "v12", false), None);
        assert_eq!(file(&names, "gx12", false), None);
    }
}
