// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::io::{ErrorKind, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tx_workshop_archive::{Archive, Limits};
use tx_workshop_download::{Received, Request, fetch};

use crate::file::FirmwareFile;
use crate::firmware::Firmware;
use crate::radio::Radio;
use crate::releases::{LIST, NEWEST, Release, Releases, file_for};

/// A release has about 37 MB, and the list about 1 MB. These are far above that,
/// to stop at if a server sends rubbish.
const LARGEST_RELEASE: u64 = 300 * 1024 * 1024;
const LARGEST_LIST: u64 = 20 * 1024 * 1024;
const LIMITS: Limits = Limits {
    files: 1000,
    file: 64 * 1024 * 1024,
    total: 1024 * 1024 * 1024,
};

/// GitHub answers only 60 questions an hour, so its answer is kept for a while.
const LIST_IS_FRESH: Duration = Duration::from_secs(60 * 60);
const LIST_FILE: &str = "releases.txt";

/// Why firmware couldn't be downloaded or opened.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("cancelled")]
    Cancelled,
    #[error("could not download from EdgeTX's page: {0}")]
    Download(#[source] tx_workshop_download::Error),
    #[error("this release has no firmware for the {0}")]
    NotOffered(&'static str),
    #[error("EdgeTX's list of releases can't be read: {0}")]
    BadList(String),
    /// Nothing of it was kept.
    #[error("the download isn't what it should be: {0}")]
    BadDownload(String),
    #[error("{path}: {source}")]
    File {
        path: PathBuf,
        source: std::io::Error,
    },
}

type Result<T, E = StoreError> = std::result::Result<T, E>;

impl From<tx_workshop_download::Error> for StoreError {
    fn from(error: tx_workshop_download::Error) -> StoreError {
        match error {
            tx_workshop_download::Error::Cancelled => StoreError::Cancelled,
            error => StoreError::Download(error),
        }
    }
}

fn at(path: &Path) -> impl Fn(std::io::Error) -> StoreError {
    move |source| StoreError::File {
        path: path.to_owned(),
        source,
    }
}

fn bad(why: impl ToString) -> StoreError {
    StoreError::BadDownload(why.to_string())
}

/// Called often during a download, which stops if this returns `Break`. It isn't
/// called while waiting for the server to answer, which can take half a minute
/// or longer, so show at once that the person cancelled.
pub type OnDownload<'a> = &'a mut dyn FnMut(tx_workshop_download::Progress) -> ControlFlow<()>;
type Fetch = dyn Fn(&Request, &mut dyn Write, OnDownload) -> FetchResult + Send + Sync;
type FetchResult = std::result::Result<Option<Received>, tx_workshop_download::Error>;

/// The place in which the app keeps EdgeTX's firmware that a person downloaded.
///
/// EdgeTX's firmware isn't part of TX Workshop. Never add it to the repository or
/// the builds. What takes a `progress` opens a connection, so call it only when the
/// person asked for it, and away from the user interface thread.
pub struct FirmwareStore {
    folder: PathBuf,
    fetch: Box<Fetch>,
}

/// Firmware for one radio on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredFirmware {
    /// The radio's short name.
    pub board: String,
    /// The name of its release, such as `v2.12.6`.
    pub release: String,
    pub bytes: u64,
    /// Whether it is the file for an x9e with hall sticks.
    #[serde(default)]
    pub is_for_hall_sticks: bool,
    file: String,
    sha256: String,
    /// The names of all firmware files in its release. Not a number of radios, because
    /// a later version of the app can know more of them. Empty if it was stored
    /// before this was noted.
    #[serde(default)]
    offered: Vec<String>,
}

impl StoredFirmware {
    fn description(&self) -> String {
        format!("{}.json", self.file)
    }

    /// Whether both are for the same radio with the same sticks.
    fn is_for_same(&self, other: &StoredFirmware) -> bool {
        (&self.board, self.is_for_hall_sticks) == (&other.board, other.is_for_hall_sticks)
    }
}

/// What is on this computer of one release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredRelease {
    /// Its name, such as `v2.12.6`.
    pub release: String,
    /// Sorted by radio.
    pub firmware: Vec<StoredFirmware>,
    /// Whether this is all that the release has. It can also be `false` for firmware
    /// that an older version of the app stored.
    pub is_whole: bool,
}

impl StoredRelease {
    pub fn bytes(&self) -> u64 {
        self.firmware.iter().map(|stored| stored.bytes).sum()
    }
}

/// What came of [`FirmwareStore::download_all`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadedAll {
    pub stored: Vec<StoredFirmware>,
    /// The radios that this release has no firmware for.
    pub missing: Vec<&'static Radio>,
    /// The radios whose file in the release is wrong, and why. What was there before
    /// stays.
    pub wrong: Vec<(&'static Radio, String)>,
}

/// A release's download.
struct ReleaseFiles {
    tag: String,
    archive: Archive,
    /// The files' names without their folders, in the same order.
    names: Vec<String>,
}

/// All radios. The x9e is there twice, the second time with hall sticks.
fn every_kind() -> impl Iterator<Item = (&'static Radio, bool)> {
    let kinds = |radio: &'static Radio| {
        let hall = (radio.board == "x9e").then_some((radio, true));
        std::iter::once((radio, false)).chain(hall)
    };
    Radio::ALL.iter().flat_map(kinds)
}

impl FirmwareStore {
    pub fn new(folder: impl Into<PathBuf>) -> FirmwareStore {
        FirmwareStore {
            folder: folder.into(),
            fetch: Box::new(fetch),
        }
    }

    /// The firmware on this computer, sorted by radio, the newest release first.
    pub fn stored(&self) -> Vec<StoredFirmware> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let mut all: Vec<StoredFirmware> = entries
            .filter(|entry| entry.path().extension().is_some_and(|end| end == "json"))
            .filter_map(|entry| {
                let stored: StoredFirmware =
                    serde_json::from_slice(&fs::read(entry.path()).ok()?).ok()?;
                let is_here = entry.file_name().to_str() == Some(&stored.description())
                    && self.folder.join(&stored.file).is_file();
                is_here.then_some(stored)
            })
            .collect();
        all.sort_by_cached_key(|stored| {
            let version = Releases::age(&stored.release);
            (stored.board.clone(), stored.is_for_hall_sticks, version)
        });
        all
    }

    /// The same firmware by its release, the newest first.
    pub fn stored_releases(&self) -> Vec<StoredRelease> {
        let mut all = self.stored();
        all.sort_by_cached_key(|stored| (Releases::age(&stored.release), stored.release.clone()));
        let releases = all.chunk_by(|a, b| a.release == b.release);
        let releases = releases.map(|firmware| {
            let offered = firmware.iter().map(|stored| &stored.offered);
            let offered = offered.max_by_key(|offered| offered.len()).expect("one");
            let mut kinds = every_kind().filter(|(radio, hall)| {
                file_for(offered.iter().map(String::as_str), radio, *hall).is_some()
            });
            let is_here = |(radio, hall): (&Radio, bool)| {
                let mut firmware = firmware.iter();
                firmware.any(|stored| {
                    (&stored.board[..], stored.is_for_hall_sticks) == (radio.board, hall)
                })
            };
            StoredRelease {
                release: firmware[0].release.clone(),
                firmware: firmware.to_vec(),
                is_whole: !offered.is_empty() && kinds.all(is_here),
            }
        });
        releases.collect()
    }

    /// Reads firmware from this computer, and checks that it isn't damaged.
    pub fn open(&self, stored: &StoredFirmware) -> Result<Firmware> {
        let path = self.folder.join(&stored.file);
        let bytes = fs::read(&path).map_err(at(&path))?;
        if checksum(&bytes) != stored.sha256 {
            return Err(bad("the file was changed or is damaged"));
        }
        let firmware = Firmware::check(FirmwareFile::open(bytes).map_err(bad)?).map_err(bad)?;
        if firmware.radio().board != stored.board {
            return Err(bad("it is for another radio"));
        }
        Ok(firmware)
    }

    pub fn remove(&self, stored: &StoredFirmware) -> Result<()> {
        // If the first fails, it is still listed and can be removed later.
        for name in [stored.file.clone(), stored.description()] {
            let path = self.folder.join(name);
            match fs::remove_file(&path) {
                Err(error) if error.kind() != ErrorKind::NotFound => {
                    return Err(at(&path)(error));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Removes several, such as all of a [`StoredRelease`]. If one can't be removed,
    /// this still removes the others.
    pub fn remove_all<'a>(
        &self,
        stored: impl IntoIterator<Item = &'a StoredFirmware>,
    ) -> Result<()> {
        let results: Vec<_> = stored
            .into_iter()
            .map(|stored| self.remove(stored))
            .collect();
        results.into_iter().collect()
    }

    /// Removes those of `old` after an update for which there is a newer one in `new`
    /// for the same radio.
    pub fn remove_replaced(&self, old: &[StoredFirmware], new: &[StoredFirmware]) -> Result<()> {
        self.remove_all(old.iter().filter(|old| {
            let is_newer = |new: &StoredFirmware| {
                // The newest comes first.
                Releases::age(&new.release) < Releases::age(&old.release)
            };
            (new.iter()).any(|new| new.is_for_same(old) && is_newer(new))
        }))
    }

    /// Asks EdgeTX's page on GitHub which releases there are. Without a
    /// connection, this is the last answer, or an error if there never was one.
    pub fn releases(&self, progress: OnDownload) -> Result<Releases> {
        let path = self.folder.join(LIST_FILE);
        let kept = || Releases::read(&fs::read(&path).ok()?).ok();
        let age = path.metadata().and_then(|file| file.modified());
        // It can seem to be from the future, because the clock was set.
        let is_fresh = age.is_ok_and(|time| {
            time.elapsed().unwrap_or_else(|error| error.duration()) < LIST_IS_FRESH
        });
        if let Some(list) = is_fresh.then(kept).flatten() {
            return Ok(list);
        }
        let mut bytes = Vec::new();
        let result = self.get(LIST, LARGEST_LIST, &mut bytes, progress);
        let error = match result.map(|_| Releases::read(&bytes)) {
            Ok(Ok(list)) => {
                self.write(LIST_FILE, &bytes)?;
                return Ok(list);
            }
            Ok(Err(why)) => StoreError::BadList(why),
            Err(StoreError::Cancelled) => return Err(StoreError::Cancelled),
            Err(error) => error,
        };
        // GitHub may refuse to answer more questions for now, but still give the
        // files.
        let newest = match self.get(NEWEST, LARGEST_LIST, &mut Vec::new(), progress) {
            Err(StoreError::Cancelled) => return Err(StoreError::Cancelled),
            received => received
                .ok()
                .and_then(|r| Releases::newest_only(&r.redirects)),
        };
        match (kept(), newest) {
            (Some(old), Some(newest)) => Ok(old.with(newest)),
            (old, newest) => old.or(newest).ok_or(error),
        }
    }

    /// Gets a radio's firmware from a release. The download has the firmware for
    /// all radios, and only this one's is kept. [`download_all`](Self::download_all)
    /// gets just as much, and keeps all of it.
    ///
    /// Ask the person about the sticks of an x9e. For other radios it doesn't
    /// matter.
    pub fn download(
        &self,
        release: &Release,
        radio: &'static Radio,
        has_hall_sticks: bool,
        progress: OnDownload,
    ) -> Result<StoredFirmware> {
        let files = self.get_release(release, progress)?;
        self.keep(&files, radio, has_hall_sticks && radio.board == "x9e")
    }

    /// Gets the firmware for all radios from a release, for an x9e with either kind
    /// of sticks. This also replaces what is there of this release.
    ///
    /// It can't be cancelled any more once everything is received. If it then fails,
    /// for example because the disk is full, the radios that were done stay.
    pub fn download_all(&self, release: &Release, progress: OnDownload) -> Result<DownloadedAll> {
        let files = self.get_release(release, progress)?;
        let mut all = DownloadedAll::default();
        for (radio, is_for_hall_sticks) in every_kind() {
            match self.keep(&files, radio, is_for_hall_sticks) {
                Ok(stored) => all.stored.push(stored),
                Err(StoreError::NotOffered(_)) if is_for_hall_sticks => {}
                Err(StoreError::NotOffered(_)) => all.missing.push(radio),
                Err(StoreError::BadDownload(why)) => all.wrong.push((radio, why)),
                Err(error) => return Err(error),
            }
        }
        match all.stored.is_empty() && all.wrong.is_empty() {
            true => Err(bad("it has no firmware")),
            false => Ok(all),
        }
    }

    /// Downloads a release and looks into it.
    fn get_release(&self, release: &Release, progress: OnDownload) -> Result<ReleaseFiles> {
        let mut zip = Vec::new();
        self.get(&release.address(), LARGEST_RELEASE, &mut zip, progress)?;
        if release
            .sha256
            .as_ref()
            .is_some_and(|sum| *sum != checksum(&zip))
        {
            return Err(bad("its checksum is wrong"));
        }
        let archive = Archive::read(zip, &LIMITS).map_err(bad)?;
        // Some have the files in a folder.
        let name = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
        let names = (archive.files().iter())
            .map(|file| name(file.path.as_str()))
            .collect();
        Ok(ReleaseFiles {
            tag: release.tag.clone(),
            archive,
            names,
        })
    }

    /// Checks and stores the firmware for one radio.
    fn keep(
        &self,
        files: &ReleaseFiles,
        radio: &'static Radio,
        is_for_hall_sticks: bool,
    ) -> Result<StoredFirmware> {
        let names = files.names.iter();
        let found = file_for(names.clone().map(String::as_str), radio, is_for_hall_sticks);
        let index = names.clone().position(|name| Some(&name[..]) == found);
        let index = index.ok_or(StoreError::NotOffered(radio.board))?;
        let is_firmware = |name: &&String| name.ends_with(".bin") || name.ends_with(".uf2");
        let archive = &files.archive;
        let bytes = archive.contents(&archive.files()[index]).map_err(bad)?;
        let file = FirmwareFile::open(bytes.clone()).map_err(bad)?;
        let firmware = Firmware::check(file).map_err(bad)?;
        if firmware.radio() != radio {
            return Err(bad(format!("it is for the {}", firmware.radio().board)));
        }
        let hall = if is_for_hall_sticks { "-hall" } else { "" };
        let end = radio.format().extension();
        let stored = StoredFirmware {
            board: radio.board.to_owned(),
            release: files.tag.clone(),
            bytes: bytes.len() as u64,
            is_for_hall_sticks,
            file: format!("{}{hall}-{}.{end}", radio.board, files.tag),
            sha256: checksum(&bytes),
            offered: names.filter(is_firmware).cloned().collect(),
        };
        // If the second doesn't get there, the old one's checksum is wrong, and
        // opening it says so.
        self.write(&stored.file, &bytes)?;
        let description = serde_json::to_vec_pretty(&stored).expect("a plain structure");
        self.write(&stored.description(), &description)?;
        Ok(stored)
    }

    fn get(
        &self,
        address: &str,
        limit: u64,
        bytes: &mut Vec<u8>,
        progress: OnDownload,
    ) -> Result<Received> {
        let request = Request {
            address,
            limit,
            unless_tag: None,
        };
        let received = (self.fetch)(&request, bytes, progress)?;
        received.ok_or_else(|| bad("the server sent nothing"))
    }

    /// Writes a file so that it is never half there.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let path = self.folder.join(name);
        let write = || {
            fs::create_dir_all(&self.folder)?;
            let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
            file.write_all(bytes)?;
            file.as_file().sync_all()?;
            file.persist(&path)?;
            Ok(())
        };
        write().map_err(at(&path))
    }
}

fn checksum(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use tx_workshop_archive::NewFile;

    use super::*;
    use crate::test_files::TestFirmware;

    /// Stands in for GitHub. An address that isn't there gives an error.
    type Site = Arc<Mutex<HashMap<String, Vec<u8>>>>;

    fn go_on(_: tx_workshop_download::Progress) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn store(folder: &Path) -> (FirmwareStore, Site) {
        let site = Site::default();
        let shared = site.clone();
        let fetch = move |request: &Request, to: &mut dyn Write, progress: OnDownload| {
            let bytes = shared.lock().unwrap().get(request.address).cloned();
            let bytes = bytes
                .ok_or_else(|| tx_workshop_download::Error::NotThere(request.address.to_owned()))?;
            let so_far = tx_workshop_download::Progress {
                received: 0,
                expected: Some(bytes.len() as u64),
            };
            if progress(so_far).is_break() {
                return Err(tx_workshop_download::Error::Cancelled);
            }
            to.write_all(&bytes)?;
            Ok(Some(Received {
                bytes: bytes.len() as u64,
                redirects: vec![format!(
                    "{}/tag/v2.12.6",
                    NEWEST.trim_end_matches("/latest")
                )],
                ..Received::default()
            }))
        };
        let store = FirmwareStore {
            fetch: Box::new(fetch),
            ..FirmwareStore::new(folder.join("firmware"))
        };
        (store, site)
    }

    fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let files: Vec<_> = (files.iter())
            .map(|(name, bytes)| NewFile {
                path: tx_workshop_archive::CardPath::parse(name).unwrap(),
                name: None,
                contents: bytes.clone(),
                changed: std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
            })
            .collect();
        Archive::write(&files).unwrap()
    }

    /// Publishes releases with firmware for three radios. The newest, v3.0.0, has one
    /// file for both kinds of an x9e, and nothing for the tx15.
    fn publish(site: &Site, tags: &[&str]) {
        let mut list = Vec::new();
        let mut site = site.lock().unwrap();
        for tag in tags {
            let hall = TestFirmware {
                seed: 3,
                ..TestFirmware::new("x9e")
            };
            let mut files = vec![
                ("fw.json", b"{}".to_vec()),
                ("gx12-0123abc.bin", TestFirmware::new("gx12").bin(32 * 1024)),
                ("x9e-0123abc.bin", TestFirmware::new("x9e").bin(32 * 1024)),
            ];
            if *tag != "v3.0.0" {
                files.extend([
                    ("tx15-0123abc.uf2", TestFirmware::new("tx15").uf2()),
                    ("x9e-hall-0123abc.bin", hall.bin(32 * 1024)),
                    // By mistake.
                    (
                        "zorro-0123abc.bin",
                        TestFirmware::new("pocket").bin(32 * 1024),
                    ),
                ]);
            }
            let zip = zip(&files);
            let digest = format!("sha256:{}", checksum(&zip));
            let name = format!("edgetx-firmware-{tag}.zip");
            list.push(serde_json::json!({
                "tag_name": tag, "prerelease": false,
                "assets": [{"name": name, "size": zip.len(), "digest": digest}],
            }));
            let page = NEWEST.trim_end_matches("/latest");
            site.insert(format!("{page}/download/{tag}/{name}"), zip);
        }
        site.insert(
            LIST.into(),
            serde_json::Value::Array(list).to_string().into(),
        );
    }

    fn radio(board: &str) -> &'static Radio {
        Radio::for_board(board).unwrap()
    }

    #[test]
    fn downloads_keeps_and_removes_firmware() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        assert!(store.stored().is_empty());
        publish(&site, &["v2.12.6", "v2.12.2"]);
        let releases = store.releases(&mut go_on).unwrap();
        let get = |tag: &str, board, hall| {
            let release = releases.all().iter().find(|r| r.tag == tag).unwrap();
            store
                .download(release, radio(board), hall, &mut go_on)
                .unwrap()
        };
        let older = get("v2.12.2", "gx12", true);
        let newer = get("v2.12.6", "gx12", false);
        let other = get("v2.12.6", "tx15", false);
        assert!(!older.is_for_hall_sticks);
        assert_eq!(
            store.stored(),
            [newer.clone(), older.clone(), other.clone()]
        );
        assert_eq!(store.open(&other).unwrap().radio(), radio("tx15"));
        assert_eq!(newer.bytes, 32 * 1024 + 150_001);

        let usual = store.open(&get("v2.12.6", "x9e", false)).unwrap();
        let hall = get("v2.12.6", "x9e", true);
        assert!(hall.is_for_hall_sticks && store.open(&hall).unwrap() != usual);

        store.remove(&newer).unwrap();
        store.remove(&newer).unwrap();
        assert!(!store.stored().contains(&newer) && store.stored().contains(&older));
        assert!(store.open(&newer).is_err());
    }

    /// The radios of stored firmware. The x9e with hall sticks has a star.
    fn boards(stored: &[StoredFirmware]) -> Vec<String> {
        let name = |stored: &StoredFirmware| {
            let star = if stored.is_for_hall_sticks { "*" } else { "" };
            format!("{}{star}", stored.board)
        };
        stored.iter().map(name).collect()
    }

    #[test]
    fn downloads_and_removes_a_whole_release() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["v3.0.0", "v2.12.6"]);
        let releases = store.releases(&mut go_on).unwrap();
        let [new, old] = releases.all() else {
            panic!("{releases:?}");
        };
        let one = store.download(new, radio("gx12"), false, &mut go_on);
        assert!(!store.stored_releases()[0].is_whole);
        let all = store.download_all(new, &mut go_on).unwrap();
        assert_eq!(boards(&all.stored), ["gx12", "x9e", "x9e*"]);
        assert_eq!(all.missing.len(), Radio::ALL.len() - 2);
        assert!(all.missing.contains(&radio("tx15")) && all.wrong.is_empty());
        let [x9e, hall] = [1, 2].map(|index| store.open(&all.stored[index]).unwrap());
        assert_eq!(x9e, hall);

        // One of its files is for another radio.
        let all = store.download_all(old, &mut go_on).unwrap();
        assert_eq!(all.stored.len(), 4);
        let [(wrong, why)] = &all.wrong[..] else {
            panic!("{all:?}");
        };
        assert_eq!((wrong.board, &why[..]), ("zorro", "it is for the pocket"));
        for stored in &all.stored {
            assert_eq!(store.open(stored).unwrap().radio().board, stored.board);
        }

        let stored = store.stored_releases();
        let about = |release: &StoredRelease| (release.release.clone(), release.is_whole);
        let expected = [("v3.0.0".into(), true), ("v2.12.6".into(), false)];
        assert_eq!(stored.iter().map(about).collect::<Vec<_>>(), expected);
        let [new, old] = &stored[..] else { panic!() };
        assert_eq!(new.bytes(), 3 * new.firmware[0].bytes);
        assert_eq!(boards(&old.firmware), ["gx12", "tx15", "x9e", "x9e*"]);

        // After an update, a radio without newer firmware keeps what it has.
        store.remove_replaced(&old.firmware, &new.firmware).unwrap();
        let stored = store.stored_releases();
        assert_eq!(boards(&stored[1].firmware), ["tx15"]);
        // It never removes what isn't older.
        for older in [&new.firmware, &old.firmware] {
            store.remove_replaced(&new.firmware, older).unwrap();
            assert_eq!(store.stored_releases()[0], *new);
        }

        store.remove(&one.unwrap()).unwrap();
        assert!(!store.stored_releases()[0].is_whole);
        store.remove_all(&new.firmware).unwrap();
        assert_eq!(boards(&store.stored()), ["tx15"]);
    }

    /// Changes the description of stored firmware.
    fn describe(store: &FirmwareStore, stored: &StoredFirmware, offered: Option<Vec<&str>>) {
        let path = store.folder.join(stored.description());
        let mut about: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        match offered {
            Some(names) => about["offered"] = names.into(),
            None => assert!(about.as_object_mut().unwrap().remove("offered").is_some()),
        }
        fs::write(&path, about.to_string()).unwrap();
    }

    #[test]
    fn a_release_is_whole_only_if_nothing_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["v3.0.0"]);
        let releases = store.releases(&mut go_on).unwrap();
        let all = store.download_all(&releases.all()[0], &mut go_on).unwrap();
        let whole = || {
            let releases = store.stored_releases();
            let [release] = &releases[..] else {
                panic!("{releases:?}");
            };
            assert_eq!(boards(&release.firmware), ["gx12", "x9e", "x9e*"]);
            store.open(&release.firmware[0]).unwrap();
            release.is_whole
        };
        assert!(whole());
        // One that was there before this was noted.
        describe(&store, &all.stored[0], None);
        assert!(whole());
        // The app didn't know this radio when it was downloaded.
        for stored in &all.stored {
            let names = ["gx12-0123abc.bin", "x9e-0123abc.bin", "tx15-0123abc.uf2"];
            describe(&store, stored, Some(names.into()));
        }
        assert!(!whole());
        for stored in &all.stored {
            describe(&store, stored, None);
        }
        assert!(!whole());
    }

    #[test]
    fn an_update_takes_nothing_else_away() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["v2.12.6", "v2.9.4", "v3.0.0-rc2"]);
        let releases = store.releases(&mut go_on).unwrap();
        let get = |tag: &str, hall| {
            let release = releases.all().iter().find(|r| r.tag == tag).unwrap();
            let progress = &mut go_on;
            (store.download(release, radio("x9e"), hall, progress)).unwrap()
        };
        let test = get("v3.0.0-rc2", false);
        let old = [get("v2.9.4", false), get("v2.9.4", true)];
        let new = [get("v2.12.6", false)];
        let tags = |store: &FirmwareStore| {
            let releases = store.stored_releases().into_iter();
            releases.map(|release| release.release).collect::<Vec<_>>()
        };
        assert_eq!(tags(&store), ["v3.0.0-rc2", "v2.12.6", "v2.9.4"]);
        store.remove_replaced(&store.stored(), &new).unwrap();
        // The other one has other sticks.
        assert_eq!(store.stored(), [test, new[0].clone(), old[1].clone()]);
    }

    #[test]
    fn problems_with_one_file_are_told() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["v3.0.0"]);
        let releases = store.releases(&mut go_on).unwrap();
        let release = &releases.all()[0];
        let all = store.download_all(release, &mut go_on).unwrap();
        // Something that can't be removed or replaced like a file.
        let place = store.folder.join(&all.stored[1].file);
        fs::remove_file(&place).unwrap();
        fs::create_dir_all(place.join("folder")).unwrap();
        let result = store.remove_all(&all.stored);
        assert!(matches!(result, Err(StoreError::File { .. })));
        assert!(store.stored().is_empty());
        assert!(store.folder.join(all.stored[1].description()).exists());
        let result = store.download_all(release, &mut go_on);
        assert!(matches!(result, Err(StoreError::File { .. })));
        // Those before it are there.
        assert_eq!(boards(&store.stored()), ["gx12"]);
    }

    #[test]
    fn a_release_can_have_only_wrong_files_or_none() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["v3.0.0"]);
        let mut releases = store.releases(&mut go_on).unwrap().all().to_vec();
        let release = &mut releases[0];
        release.sha256 = None;
        let get = |files: &[(&str, Vec<u8>)]| {
            (site.lock().unwrap()).insert(release.address(), zip(files));
            store.download_all(release, &mut go_on)
        };
        let wrong = TestFirmware::new("pocket").bin(32 * 1024);
        let all = get(&[("x9e-0123abc.bin", wrong)]).unwrap();
        assert!(all.stored.is_empty() && all.missing.len() == Radio::ALL.len() - 1);
        assert_eq!(all.wrong[0].1, "it is for the pocket");
        let none = get(&[("fw.json", b"{}".to_vec())]);
        assert!(matches!(none, Err(StoreError::BadDownload(_))));
    }

    #[test]
    fn keeps_nothing_that_is_wrong() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["v2.12.6"]);
        let releases = store.releases(&mut go_on).unwrap();
        let release = releases.recommended().unwrap();
        let get = |board| store.download(release, radio(board), false, &mut go_on);
        assert!(matches!(
            get("pocket"),
            Err(StoreError::NotOffered("pocket"))
        ));
        assert!(matches!(get("zorro"), Err(StoreError::BadDownload(_))));
        let cancelled = store.download(release, radio("gx12"), false, &mut |_| {
            ControlFlow::Break(())
        });
        assert!(matches!(cancelled, Err(StoreError::Cancelled)));
        let cancelled = store.download_all(release, &mut |_| ControlFlow::Break(()));
        assert!(matches!(cancelled, Err(StoreError::Cancelled)));
        site.lock().unwrap().get_mut(&release.address()).unwrap()[100] ^= 1;
        assert!(matches!(get("gx12"), Err(StoreError::BadDownload(_))));
        let all = store.download_all(release, &mut go_on);
        assert!(matches!(all, Err(StoreError::BadDownload(_))));
        assert!(store.stored().is_empty());
    }

    #[test]
    fn notices_files_that_were_changed() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["v2.12.6"]);
        let releases = store.releases(&mut go_on).unwrap();
        let release = releases.recommended().unwrap();
        let stored = store
            .download(release, radio("gx12"), false, &mut go_on)
            .unwrap();
        let path = store.folder.join(&stored.file);
        let mut bytes = fs::read(&path).unwrap();
        bytes[40_000] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(matches!(
            store.open(&stored),
            Err(StoreError::BadDownload(_))
        ));
    }

    #[test]
    fn lists_releases_also_without_a_connection() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        assert!(store.releases(&mut go_on).is_err());
        // The list is refused, but the newest can be found.
        site.lock()
            .unwrap()
            .insert(NEWEST.into(), b"a page".to_vec());
        let newest = store.releases(&mut go_on).unwrap();
        assert!(newest.is_shortened);
        assert_eq!(newest.recommended().unwrap().tag, "v2.12.6");
        // An answer is kept for a while, and used later if there is no other.
        publish(&site, &["v2.12.2"]);
        assert_eq!(store.releases(&mut go_on).unwrap().all().len(), 1);
        site.lock().unwrap().clear();
        assert_eq!(store.releases(&mut go_on).unwrap().all().len(), 1);
        let list = fs::File::options()
            .write(true)
            .open(store.folder.join(LIST_FILE));
        let old = std::time::SystemTime::now() - 2 * LIST_IS_FRESH;
        list.unwrap().set_modified(old).unwrap();
        assert_eq!(store.releases(&mut go_on).unwrap().all().len(), 1);
        site.lock()
            .unwrap()
            .insert(NEWEST.into(), b"a page".to_vec());
        assert_eq!(store.releases(&mut go_on).unwrap().all().len(), 2);
    }
}
