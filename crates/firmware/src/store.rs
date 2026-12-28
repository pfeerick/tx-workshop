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
}

impl StoredFirmware {
    fn description(&self) -> String {
        format!("{}.json", self.file)
    }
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
        // Without its description, the file isn't used any more.
        for name in [stored.description(), stored.file.clone()] {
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
    /// all radios, and only this one's is kept.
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
        let is_for_hall_sticks = has_hall_sticks && radio.board == "x9e";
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
        let names: Vec<_> = (archive.files().iter())
            .map(|file| name(file.path.as_str()))
            .collect();
        let found = file_for(names.iter().map(String::as_str), radio, is_for_hall_sticks);
        let index = names.iter().position(|name| Some(&name[..]) == found);
        let index = index.ok_or(StoreError::NotOffered(radio.board))?;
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
            release: release.tag.clone(),
            bytes: bytes.len() as u64,
            is_for_hall_sticks,
            file: format!("{}{hall}-{}.{end}", radio.board, release.tag),
            sha256: checksum(&bytes),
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

    /// Publishes releases with firmware for three radios.
    fn publish(site: &Site, tags: &[&str]) {
        let mut list = Vec::new();
        let mut site = site.lock().unwrap();
        for tag in tags {
            let hall = TestFirmware {
                seed: 3,
                ..TestFirmware::new("x9e")
            };
            let zip = zip(&[
                ("fw.json", b"{}".to_vec()),
                ("gx12-0123abc.bin", TestFirmware::new("gx12").bin(32 * 1024)),
                ("tx15-0123abc.uf2", TestFirmware::new("tx15").uf2()),
                ("x9e-0123abc.bin", TestFirmware::new("x9e").bin(32 * 1024)),
                ("x9e-hall-0123abc.bin", hall.bin(32 * 1024)),
                // By mistake.
                (
                    "zorro-0123abc.bin",
                    TestFirmware::new("pocket").bin(32 * 1024),
                ),
            ]);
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
        site.lock().unwrap().get_mut(&release.address()).unwrap()[100] ^= 1;
        assert!(matches!(get("gx12"), Err(StoreError::BadDownload(_))));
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
