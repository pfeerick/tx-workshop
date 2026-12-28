// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::io::{ErrorKind, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tx_workshop_archive::key;
use tx_workshop_download::{Progress, Received, Request, fetch, only_ask};

use crate::card::has_voice;
use crate::error::{AtPath, Error, Result};
use crate::known::Known;
use crate::pack::Pack;
use crate::plan::Plan;
use crate::releases::{
    Kind, Offer, RadioList, Release, Releases, Voice, is_plain, language_of, same_series,
    short_name, voice_folder, voices,
};

/// The largest pack has about 51 MB, and the lists have about 1 MB. These are
/// far above that, to stop at if a server sends rubbish.
const LARGEST_PACK: u64 = 200 * 1024 * 1024;
const LARGEST_LIST: u64 = 20 * 1024 * 1024;

/// GitHub answers only 60 questions an hour, so its answers are kept for a
/// while.
const LIST_IS_FRESH: Duration = Duration::from_secs(60 * 60);
const FOREVER: Duration = Duration::MAX;
const KNOWN_FILE: &str = "known.txt";

/// Called often during a download, which stops if this returns `Break`. It isn't
/// called while waiting for the server to answer, which can take half a minute
/// or longer, so show at once that the person cancelled.
pub type OnProgress<'a> = &'a mut dyn FnMut(Progress) -> ControlFlow<()>;
type Fetch = dyn Fn(&Request, &mut dyn Write, OnProgress) -> FetchResult + Send + Sync;
type FetchResult = std::result::Result<Option<Received>, tx_workshop_download::Error>;

/// The place in which the app keeps the packs that a person downloaded. They
/// can be used again without a connection.
///
/// What takes a `progress` opens a connection, so call it only when the person
/// asked for it, and away from the user interface thread.
pub struct PackStore {
    folder: PathBuf,
    fetch: Box<Fetch>,
}

/// A pack on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredPack {
    pub kind: Kind,
    /// EdgeTX's name for it, such as `c480x320` or `en_gb-libby`.
    pub name: String,
    /// The name of its release, such as `v2.12.3` or `latest`.
    pub release: String,
    pub bytes: u64,
    /// The short names of the radios that a card pack is for, such as `t15`.
    #[serde(default)]
    pub radios: Vec<String>,
    /// The server's name for this version of the file.
    tag: Option<String>,
    changed: Option<String>,
}

impl StoredPack {
    /// Whether a card pack is for a radio. `board` is the radio's name in its
    /// settings. A voice is for all radios.
    pub fn is_for(&self, board: &str) -> bool {
        self.kind == Kind::Voice || self.radios.contains(&short_name(board))
    }

    /// The folder in `SOUNDS` that a voice goes to, which is also the value of
    /// `ttsLanguage` in the radio's settings.
    pub fn language(&self) -> Option<&'static str> {
        let language = || language_of(&self.name).map(|(folder, _)| folder);
        (self.kind == Kind::Voice).then(language).flatten()
    }

    /// When EdgeTX published it. The release that follows development changes
    /// without a new name, so this tells people how old theirs is.
    pub fn published(&self) -> Option<jiff::Timestamp> {
        let changed = jiff::fmt::rfc2822::parse(self.changed.as_deref()?).ok()?;
        Some(changed.timestamp())
    }

    fn file(&self, ending: &str) -> String {
        let kind = match self.kind {
            Kind::Card => "card",
            Kind::Voice => "voice",
        };
        format!("{kind}-{}-{}.{ending}", self.name, self.release)
    }

    /// Whether only one of this pack and another is kept, because their releases
    /// have the same first two numbers.
    fn replaces(&self, other: &StoredPack) -> bool {
        (self.kind, &self.name) == (other.kind, &other.name)
            && same_series(&self.release, &other.release)
    }
}

impl PackStore {
    pub fn new(folder: impl Into<PathBuf>) -> PackStore {
        PackStore {
            folder: folder.into(),
            fetch: Box::new(fetch),
        }
    }

    /// Keeps other windows and copies of the app from changing the store until
    /// this is dropped.
    fn lock(&self) -> Result<fs::File> {
        fs::create_dir_all(&self.folder).at(&self.folder)?;
        let path = self.folder.join("lock");
        let lock = fs::File::create(&path).at(path)?;
        // Not every file system can lock. Then this protection is missing.
        let _ = lock.lock();
        Ok(lock)
    }

    /// The packs on this computer, sorted by kind and name.
    pub fn stored(&self) -> Vec<StoredPack> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let mut packs: Vec<StoredPack> = entries
            .filter(|entry| entry.path().extension().is_some_and(|end| end == "json"))
            .filter_map(|entry| {
                let pack: StoredPack =
                    serde_json::from_slice(&fs::read(entry.path()).ok()?).ok()?;
                let is_here = entry.file_name().to_str() == Some(&pack.file("json"))
                    && self.folder.join(pack.file("zip")).is_file();
                is_here.then_some(pack)
            })
            .collect();
        packs.sort_by_key(|pack| pack.file(""));
        packs
    }

    /// Reads a pack from this computer, and checks that it isn't damaged.
    pub fn open(&self, pack: &StoredPack) -> Result<Pack> {
        let path = self.folder.join(pack.file("zip"));
        let opened = Pack::read(fs::read(&path).at(path)?)?;
        opened.check()?;
        Ok(opened)
    }

    pub fn remove(&self, pack: &StoredPack) -> Result<()> {
        let _lock = self.lock()?;
        self.remove_files(pack)
    }

    fn remove_files(&self, pack: &StoredPack) -> Result<()> {
        // Without its description, the zip isn't used any more.
        for ending in ["json", "zip"] {
            let path = self.folder.join(pack.file(ending));
            match fs::remove_file(&path) {
                Err(error) if error.kind() != ErrorKind::NotFound => {
                    return Err(error).at(path);
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The files of all packs that this computer has had.
    pub fn known(&self) -> Known {
        self.read_known().unwrap_or_default()
    }

    fn read_known(&self) -> Result<Known> {
        let path = self.folder.join(KNOWN_FILE);
        match fs::read(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Known::default()),
            bytes => Ok(Known::from_text(&String::from_utf8_lossy(&bytes.at(path)?))),
        }
    }

    /// Asks EdgeTX's page on GitHub which releases there are. Without a
    /// connection, this is the last answer, or an error if there never was one.
    pub fn releases(&self, kind: Kind, progress: OnProgress) -> Result<Releases> {
        let name = match kind {
            Kind::Card => "releases-card.txt",
            Kind::Voice => "releases-voice.txt",
        };
        let address = format!("{}?per_page=100", kind.list_address());
        let read = |bytes: &[u8]| Releases::read(kind, bytes);
        let old = match self.list(name, &address, LIST_IS_FRESH, &read, progress) {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Ok((list, true)) => return Ok(list),
            Ok((list, false)) => Ok(list),
            Err(error) => Err(error),
        };
        // GitHub may refuse to answer more questions for now, but still give
        // the files.
        let mut ignored = Vec::new();
        let received = self.get(
            &kind.newest_address(),
            LARGEST_LIST,
            None,
            &mut ignored,
            progress,
        );
        let newest = match received {
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            received => (received.ok().flatten())
                .and_then(|received| Releases::newest_only(kind, &received.redirects)),
        };
        match (old, newest) {
            (Ok(old), Some(newest)) => Ok(old.with(newest)),
            (Err(_), Some(newest)) => Ok(newest),
            (old, None) => old,
        }
    }

    /// The pack for a radio's screen in a release. `board` is the radio's name
    /// in its settings.
    pub fn card(&self, release: &Release, board: &str, progress: OnProgress) -> Result<Offer> {
        let list = self.index(release, &RadioList::read, progress)?;
        let name = list.zip_for(board).ok_or(Error::NotOffered)?;
        Ok(release.card(name, list.radios_of(name)))
    }

    /// The voices of a release, sorted by language.
    pub fn voices(&self, release: &Release, progress: OnProgress) -> Result<Vec<Voice>> {
        let read = |bytes: &[u8]| {
            serde_json::from_slice::<Vec<Value>>(bytes)
                .map_err(|error| Error::BadList(Kind::Voice.index().into(), error.to_string()))
        };
        match self.index(release, &read, progress) {
            Err(Error::Cancelled) => Err(Error::Cancelled),
            // Without the descriptions, the names have to do.
            descriptions => Ok(voices(release, &descriptions.unwrap_or_default())),
        }
    }

    /// Downloads a pack, or keeps the one that is here if it is still the same.
    /// Fails without a connection, also if the pack is here: use
    /// [`stored`](Self::stored) and [`open`](Self::open) then. Of releases with
    /// the same first two numbers, only the one downloaded last is kept, also if
    /// it is the older one.
    pub fn download(&self, offer: &Offer, progress: OnProgress) -> Result<StoredPack> {
        if !is_plain(&offer.name) || !is_plain(&offer.release) || !is_plain(&offer.file) {
            return Err(Error::NotOffered);
        }
        let new = StoredPack {
            kind: offer.kind,
            name: offer.name.clone(),
            release: offer.release.clone(),
            bytes: 0,
            radios: offer.radios.clone(),
            tag: None,
            changed: None,
        };
        let is_here = |old: &StoredPack| {
            old.file("") == new.file("") && old.radios == new.radios && self.open(old).is_ok()
        };
        let old = self.stored().into_iter().find(is_here);
        let old_tag = old.as_ref().and_then(|old| old.tag.as_deref());
        let Some((bytes, received, pack)) = self.get_pack(offer, old_tag, progress)? else {
            return old.ok_or(Error::NotOffered);
        };
        let new = StoredPack {
            bytes: received.bytes,
            tag: received.tag,
            changed: received.changed,
            ..new
        };

        let _lock = self.lock()?;
        self.remember(&pack)?;
        // Each takes the place of the old one only when it is whole. If the
        // second doesn't get there, the next download notices the wrong tag.
        self.write(&new.file("zip"), &bytes)?;
        let description = serde_json::to_vec_pretty(&new).expect("a plain structure");
        self.write(&new.file("json"), &description)?;
        for old in self.stored() {
            if new.replaces(&old) && old.release != new.release {
                self.remove_files(&old)?;
            }
        }
        Ok(new)
    }

    /// Gets a newer version of a pack, if there is one in `releases`.
    pub fn update(
        &self,
        pack: &StoredPack,
        releases: &Releases,
        progress: OnProgress,
    ) -> Result<Option<StoredPack>> {
        let Some(offer) = self.newest(pack, releases, progress)? else {
            return Ok(None);
        };
        let new = self.download(&offer, progress)?;
        Ok(Some(new).filter(|new| new != pack))
    }

    /// The newest pack that can take the place of this one. It may be the same.
    fn newest(
        &self,
        pack: &StoredPack,
        releases: &Releases,
        progress: OnProgress,
    ) -> Result<Option<Offer>> {
        let Some(release) = releases.newest_like(&pack.release) else {
            return Ok(None);
        };
        Ok(Some(match pack.kind {
            Kind::Card => {
                let list = self.index(release, &RadioList::read, progress)?;
                release.card(&pack.name, list.radios_of(&pack.name))
            }
            Kind::Voice => (voices(release, &[]).into_iter())
                .find(|voice| voice.offer.name == pack.name)
                .map(|voice| voice.offer)
                .ok_or(Error::NotOffered)?,
        }))
    }

    /// The card packs of a release, one for each size of screen, that aren't
    /// here yet, and newer ones of all card packs that are here. `releases` are
    /// those of card packs.
    pub fn missing_cards(
        &self,
        release: &Release,
        releases: &Releases,
        progress: OnProgress,
    ) -> Result<Vec<Offer>> {
        let list = self.index(release, &RadioList::read, progress)?;
        let mut stored = self.stored();
        stored.retain(|pack| pack.kind == Kind::Card);
        let is_here = |name: &str| {
            let mut stored = stored.iter();
            stored.any(|pack| pack.name == name && pack.release == release.tag)
        };
        let missing = list.zips().into_iter().filter(|name| !is_here(name));
        let mut offers: Vec<_> = missing
            .map(|name| release.card(name, list.radios_of(name)))
            .collect();
        for pack in &stored {
            let is_replaced = |offer: &Offer| {
                offer.name == pack.name && same_series(&offer.release, &pack.release)
            };
            if !offers.iter().any(is_replaced) && self.has_newer(pack, releases)? {
                offers.extend(self.newest(pack, releases, progress)?);
            }
        }
        Ok(offers)
    }

    /// Whether [`update`](Self::update) would get another version of a pack. The
    /// pack itself isn't downloaded.
    pub fn has_newer(&self, pack: &StoredPack, releases: &Releases) -> Result<bool> {
        if releases.newer_than(&pack.release).is_some() {
            return Ok(true);
        }
        // Only the release that follows development changes under its name.
        let release = releases.newest_like(&pack.release);
        let Some(release) = release.filter(|release| release.is_development()) else {
            return Ok(false);
        };
        let offer = release.card(&pack.name, Vec::new());
        let address = offer.kind.address(&offer.release, &offer.file);
        let tag = pack.tag.as_deref();
        let (mut ignored, mut ask) = (Vec::new(), only_ask());
        match self.get(&address, LARGEST_PACK, tag, &mut ignored, &mut ask) {
            Ok(None) => Ok(false),
            Ok(Some(_)) | Err(Error::Cancelled) => Ok(true),
            Err(error) => Err(error),
        }
    }

    /// Downloads a pack only to recognise its files on a card, and doesn't keep
    /// it. This tells EdgeTX's own files from those that the person changed, on
    /// a card with a pack that this computer never had. For scripts,
    /// [`card_version`](crate::card_version) and [`Releases::named`] tell which
    /// one that is. For a voice, only the person knows.
    pub fn learn(&self, offer: &Offer, progress: OnProgress) -> Result<()> {
        if let Some((_, _, pack)) = self.get_pack(offer, None, progress)? {
            let _lock = self.lock()?;
            self.remember(&pack)?;
        }
        Ok(())
    }

    /// Adds a downloaded voice to the simulated radio's copy of a card, if that
    /// has no voice in this language. Never call this for the person's own card.
    /// If the card has sounds, copy those first.
    /// Returns whether the radio can speak now. `language` is the value of
    /// `ttsLanguage` in the radio's settings.
    pub fn lend_voice(&self, copy: &Path, language: &str) -> Result<bool> {
        if has_voice(copy, language) {
            return Ok(true);
        }
        let folder = voice_folder(language);
        let downloaded = |pack: &StoredPack| {
            let path = self.folder.join(pack.file("json"));
            path.metadata().and_then(|file| file.modified()).ok()
        };
        let voices = self.stored().into_iter();
        let last = voices
            .filter(|pack| pack.language() == Some(folder))
            .max_by_key(downloaded);
        let Some(voice) = last else {
            return Ok(false);
        };
        let go_on = &mut |_| ControlFlow::Continue(());
        let plan = Plan::new(copy, vec![self.open(&voice)?], &Known::default(), go_on)?;
        // It only adds files, so nothing needs a backup.
        plan.write(&self.folder, go_on)?;
        Ok(true)
    }

    fn remember(&self, pack: &Pack) -> Result<()> {
        let mut known = self.read_known()?;
        known.add(pack);
        self.write(KNOWN_FILE, known.to_text().as_bytes())
    }

    /// `None` if the server still has the pack with this tag.
    fn get_pack(
        &self,
        offer: &Offer,
        unless_tag: Option<&str>,
        progress: OnProgress,
    ) -> Result<Option<(Vec<u8>, Received, Pack)>> {
        let address = offer.kind.address(&offer.release, &offer.file);
        let mut bytes = Vec::new();
        let received = self.get(&address, LARGEST_PACK, unless_tag, &mut bytes, progress)?;
        let Some(received) = received else {
            return Ok(None);
        };
        let pack = Pack::read(bytes.as_slice())?;
        pack.check()?;
        if offer.kind == Kind::Voice {
            let (folder, _) = language_of(&offer.name).ok_or(Error::NotOffered)?;
            let folder = key(&format!("SOUNDS/{folder}/"));
            let is_stray = |file: &&crate::PackFile| !file.path.key().starts_with(&folder);
            if let Some(file) = pack.files().iter().find(is_stray) {
                return Err(Error::BadPack(format!(
                    "{} isn't part of a voice",
                    file.path
                )));
            }
        }
        Ok(Some((bytes, received, pack)))
    }

    /// Reads the file in a release that describes its packs.
    fn index<T>(
        &self,
        release: &Release,
        read: &dyn Fn(&[u8]) -> Result<T>,
        progress: OnProgress,
    ) -> Result<T> {
        let kind = release.kind;
        let name = format!("{}-{}", release.tag, kind.index().replace(".json", ".txt"));
        // Only the release that follows development changes.
        let fresh = if release.is_development() {
            LIST_IS_FRESH
        } else {
            FOREVER
        };
        let address = kind.address(&release.tag, kind.index());
        let (list, _) = self.list(&name, &address, fresh, read, progress)?;
        Ok(list)
    }

    /// Gets a list, unless the last answer is still fresh. An old answer has to
    /// do if there is no new one. Says whether the answer is fresh.
    fn list<T>(
        &self,
        name: &str,
        address: &str,
        fresh: Duration,
        read: &dyn Fn(&[u8]) -> Result<T>,
        progress: OnProgress,
    ) -> Result<(T, bool)> {
        let path = self.folder.join(name);
        let kept = || read(&fs::read(&path).ok()?).ok();
        let changed = path.metadata().and_then(|file| file.modified());
        // It can seem to be from the future, because the clock was set or because
        // some file systems round times up.
        let age = |time: SystemTime| time.elapsed().unwrap_or_else(|error| error.duration());
        let is_fresh = changed.is_ok_and(|time| age(time) < fresh);
        if let Some(list) = is_fresh.then(kept).flatten() {
            return Ok((list, true));
        }
        let mut bytes = Vec::new();
        let result = self
            .get(address, LARGEST_LIST, None, &mut bytes, progress)
            .and_then(|_| read(&bytes));
        match result {
            Ok(list) => {
                self.write(name, &bytes)?;
                Ok((list, true))
            }
            Err(Error::Cancelled) => Err(Error::Cancelled),
            Err(error) => kept().map(|list| (list, false)).ok_or(error),
        }
    }

    fn get(
        &self,
        address: &str,
        limit: u64,
        unless_tag: Option<&str>,
        bytes: &mut Vec<u8>,
        progress: OnProgress,
    ) -> Result<Option<Received>> {
        let request = Request {
            address,
            limit,
            unless_tag,
        };
        Ok((self.fetch)(&request, bytes, progress)?)
    }

    /// Writes a file so that it is never half there.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        fs::create_dir_all(&self.folder).at(&self.folder)?;
        let path = self.folder.join(name);
        write_whole(&self.folder, &path, bytes).at(path)
    }
}

fn write_whole(folder: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::test_files::{card, zip};

    /// Stands in for GitHub. Each file's tag is its contents' checksum.
    #[derive(Default)]
    struct Site {
        files: HashMap<String, Vec<u8>>,
        /// What was sent.
        log: Vec<String>,
        is_offline: bool,
        has_no_list: bool,
    }

    type Shared = Arc<Mutex<Site>>;

    fn store(folder: &Path) -> (PackStore, Shared) {
        let site = Shared::default();
        let shared = site.clone();
        let fetch = move |request: &Request, to: &mut dyn Write, progress: OnProgress| {
            let mut site = shared.lock().unwrap();
            let refused = |text| Err(tx_workshop_download::Error::Io(std::io::Error::other(text)));
            if site.is_offline {
                return refused("offline");
            }
            if site.has_no_list && request.address.starts_with("https://api.") {
                return refused("too many questions");
            }
            let moved = request
                .address
                .replace("/latest/download/", "/download/v2.12.3/");
            let Some(bytes) = site.files.get(&moved).cloned() else {
                return Err(tx_workshop_download::Error::NotThere(moved));
            };
            let tag = format!("{:x}", crc32fast::hash(&bytes));
            if request.unless_tag == Some(&tag) {
                return Ok(None);
            }
            let received = bytes.len() as u64;
            let so_far = Progress {
                received,
                expected: None,
            };
            if progress(so_far).is_break() {
                return Err(tx_workshop_download::Error::Cancelled);
            }
            to.write_all(&bytes)?;
            site.log.push(moved.rsplit('/').next().unwrap().to_owned());
            Ok(Some(Received {
                bytes: received,
                tag: Some(tag),
                changed: Some("Sun, 30 Aug 2026 05:30:46 GMT".into()),
                redirects: vec![moved],
            }))
        };
        let store = PackStore {
            fetch: Box::new(fetch),
            ..PackStore::new(folder.join("packs"))
        };
        (store, site)
    }

    const RADIOS: &str = r#"{"targets": [["A", "t15-", "c480x320"], ["B", "tx15-", "c480x320"]]}"#;

    fn publish(site: &Shared, tags: &[&str]) {
        let mut site = site.lock().unwrap();
        for kind in [Kind::Card, Kind::Voice] {
            let release = |tag: &&str| {
                let numbers = tag.trim_start_matches('v');
                let assets = ["c480x320", "edgetx-sdcard-sounds-de"].map(|name| {
                    let voice = format!("{name}-{numbers}.zip");
                    let file = if kind == Kind::Card {
                        format!("{name}.zip")
                    } else {
                        voice
                    };
                    serde_json::json!({"name": file, "size": 5})
                });
                let is_test = *tag == "latest";
                serde_json::json!({"tag_name": tag, "prerelease": is_test, "assets": assets})
            };
            let list = serde_json::Value::Array(tags.iter().map(release).collect());
            let address = format!("{}?per_page=100", kind.list_address());
            site.files.insert(address, list.to_string().into());
        }
        for tag in tags {
            let radios = Kind::Card.address(tag, "sdcard.json");
            site.files.insert(radios, RADIOS.into());
            let address = Kind::Card.address(tag, "c480x320.zip");
            site.files.insert(address, zip(&[("SCRIPTS/a.lua", tag)]));
            let sounds = format!(
                "edgetx-sdcard-sounds-de-{}.zip",
                tag.trim_start_matches('v')
            );
            let address = Kind::Voice.address(tag, &sounds);
            site.files.insert(address, zip(&[("SOUNDS/de/a.wav", tag)]));
            let descriptions = br#"[{"directory": "de", "description": "Katja"}]"#;
            let address = Kind::Voice.address(tag, "sounds.json");
            site.files.insert(address, descriptions.to_vec());
        }
    }

    fn go_on(_: Progress) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn make_old(store: &PackStore, name: &str) {
        let file = fs::File::options()
            .write(true)
            .open(store.folder.join(name));
        let time = SystemTime::now() - 2 * LIST_IS_FRESH;
        file.unwrap().set_modified(time).unwrap();
    }

    fn sent(site: &Shared) -> Vec<String> {
        std::mem::take(&mut site.lock().unwrap().log)
    }

    #[test]
    fn downloads_and_updates_a_card_pack() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["latest", "v2.11.5", "v2.12.2"]);
        assert_eq!(store.stored(), []);

        let releases = store.releases(Kind::Card, &mut go_on).unwrap();
        let release = releases.fitting(Some("2.12.0")).unwrap();
        let offer = store.card(release, "t15", &mut go_on).unwrap();
        assert_eq!((offer.name.as_str(), offer.bytes), ("c480x320", Some(5)));
        let not_offered = store.card(release, "x7", &mut go_on);
        assert!(matches!(not_offered, Err(Error::NotOffered)));
        let first = store.download(&offer, &mut go_on).unwrap();
        assert!(first.is_for("t15") && first.is_for("tx15") && !first.is_for("x7"));
        assert_eq!(
            first.published().unwrap().to_string(),
            "2026-08-30T05:30:46Z"
        );
        assert_eq!(store.stored(), std::slice::from_ref(&first));
        assert!(store.open(&first).unwrap().files().len() == 1);
        assert_eq!(sent(&site).len(), 3);

        // The lists are still fresh, and the pack is the same.
        assert_eq!(store.update(&first, &releases, &mut go_on).unwrap(), None);
        assert_eq!(sent(&site), Vec::<String>::new());

        // A damaged one is downloaded again.
        fs::write(store.folder.join(first.file("zip")), "rubbish").unwrap();
        assert_eq!(store.download(&offer, &mut go_on).unwrap(), first);
        assert_eq!(sent(&site), ["c480x320.zip"]);

        // Another series stays beside it, and a newer one takes its place.
        let old = releases.fitting(Some("2.11.0")).unwrap();
        let old = store.card(old, "t15", &mut go_on).unwrap();
        store.download(&old, &mut go_on).unwrap();
        publish(&site, &["latest", "v2.11.5", "v2.12.2", "v2.12.3"]);
        fs::remove_file(store.folder.join("releases-card.txt")).unwrap();
        let releases = store.releases(Kind::Card, &mut go_on).unwrap();
        let second = store
            .update(&first, &releases, &mut go_on)
            .unwrap()
            .unwrap();
        let tags = || Vec::from_iter(store.stored().into_iter().map(|pack| pack.release));
        assert_eq!(second.release, "v2.12.3");
        assert_eq!(tags(), ["v2.11.5", "v2.12.3"]);

        // Everything that it had is still recognised.
        let known = store.known();
        for tag in ["v2.11.5", "v2.12.2", "v2.12.3"] {
            let crc = crc32fast::hash(tag.as_bytes());
            assert!(known.has("SCRIPTS/a.lua", tag.len() as u64, crc), "{tag}");
        }
        store.remove(&second).unwrap();
        assert_eq!(tags(), ["v2.11.5"]);
    }

    #[test]
    fn works_without_a_connection_or_the_list() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["latest", "v2.12.3"]);
        site.lock().unwrap().is_offline = true;
        assert!(matches!(
            store.releases(Kind::Voice, &mut go_on),
            Err(Error::Download(_))
        ));

        site.lock().unwrap().is_offline = false;
        site.lock().unwrap().has_no_list = true;
        let shortened = store.releases(Kind::Voice, &mut go_on).unwrap();
        assert!(shortened.is_shortened);
        let release = shortened.fitting(Some("3.1.0")).unwrap();
        let german = |voices: Vec<Voice>| voices.into_iter().find(|v| v.language == "de").unwrap();
        let voice = german(store.voices(release, &mut go_on).unwrap());
        assert_eq!(voice.description.as_deref(), Some("Katja"));
        let stored = store.download(&voice.offer, &mut go_on).unwrap();
        assert_eq!((stored.language(), stored.is_for("x7")), (Some("de"), true));

        site.lock().unwrap().has_no_list = false;
        assert!(
            !store
                .releases(Kind::Voice, &mut go_on)
                .unwrap()
                .is_shortened
        );
        // Once downloaded, all of it works offline, also when the list is old.
        site.lock().unwrap().is_offline = true;
        make_old(&store, "releases-voice.txt");
        let releases = store.releases(Kind::Voice, &mut go_on).unwrap();
        german(store.voices(&releases.all()[0], &mut go_on).unwrap());
        store.open(&store.stored()[0]).unwrap();
    }

    #[test]
    fn lends_the_simulated_radio_a_voice() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        let voices = [("de", "de"), ("en", "en"), ("en_gb-libby", "en")];
        for (name, folder) in voices {
            let file = format!("{name}.zip");
            let voice = zip(&[
                (&format!("SOUNDS/{folder}/SYSTEM/a.wav"), name),
                (&format!("SOUNDS/{folder}/b.wav"), name),
            ]);
            let address = Kind::Voice.address("v2.12.3", &file);
            site.lock().unwrap().files.insert(address, voice);
            let offer = Offer {
                kind: Kind::Voice,
                name: name.into(),
                release: "v2.12.3".into(),
                bytes: None,
                radios: Vec::new(),
                file,
            };
            let voice = store.download(&offer, &mut go_on).unwrap();
            if name != "en_gb-libby" {
                make_old(&store, &voice.file("json"));
            }
        }
        let card = card(&[("SOUNDS/en/b.wav", "own")]);
        assert!(!store.lend_voice(card.path(), "fr").unwrap());
        // The radio speaks English if it doesn't know the language.
        assert!(store.lend_voice(card.path(), "xx").unwrap());
        let read = |path: &str| fs::read_to_string(card.path().join(path)).unwrap();
        assert_eq!(read("SOUNDS/en/SYSTEM/a.wav"), "en_gb-libby");
        assert_eq!(read("SOUNDS/en/b.wav"), "own");
        assert!(!card.path().join("SOUNDS/de").exists());
        assert!(store.lend_voice(card.path(), "en").unwrap());
    }

    #[test]
    fn an_old_list_still_leads_to_the_newest_release() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["latest", "v2.11.5"]);
        store.releases(Kind::Card, &mut go_on).unwrap();
        make_old(&store, "releases-card.txt");

        publish(&site, &["latest", "v2.11.5", "v2.12.3"]);
        site.lock().unwrap().has_no_list = true;
        let releases = store.releases(Kind::Card, &mut go_on).unwrap();
        assert!(!releases.is_shortened);
        for (firmware, tag) in [("2.11.0", "v2.11.5"), ("2.12.3", "v2.12.3")] {
            assert_eq!(releases.fitting(Some(firmware)).unwrap().tag, tag);
        }
    }

    #[test]
    fn finds_the_packs_that_are_missing_or_have_a_newer_one() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["latest", "v2.11.5", "v2.12.2", "v2.12.3"]);
        let radios = r#"{"targets": [["A", "t15-", "c480x320"], ["B", "tx15-", "c480x320"],
            ["C", "x7-", "bw128x64"]]}"#;
        let address = Kind::Card.address("v2.12.3", "sdcard.json");
        (site.lock().unwrap().files).insert(address, radios.into());
        let releases = store.releases(Kind::Card, &mut go_on).unwrap();
        let release = |tag| releases.named(tag).unwrap();
        let find = |tag| {
            let offers = store.missing_cards(release(tag), &releases, &mut go_on);
            let offers = offers.unwrap().into_iter();
            Vec::from_iter(offers.map(|offer| format!("{} {}", offer.name, offer.release)))
        };
        assert_eq!(find("v2.12.3"), ["bw128x64 v2.12.3", "c480x320 v2.12.3"]);

        // An older one of the same series, and one of another series.
        for tag in ["v2.12.2", "v2.11.5"] {
            let offer = store.card(release(tag), "t15", &mut go_on).unwrap();
            store.download(&offer, &mut go_on).unwrap();
        }
        assert_eq!(find("v2.12.3"), ["bw128x64 v2.12.3", "c480x320 v2.12.3"]);
        assert_eq!(find("v2.11.5"), ["c480x320 v2.12.3"]);

        let newest = store.card(release("v2.12.3"), "t15", &mut go_on).unwrap();
        store.download(&newest, &mut go_on).unwrap();
        assert_eq!(find("v2.12.3"), ["bw128x64 v2.12.3"]);
        assert_eq!(find("v2.11.5"), [""; 0]);
    }

    #[test]
    fn asks_for_newer_ones_without_getting_them() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["latest", "v2.12.2"]);
        let releases = store.releases(Kind::Card, &mut go_on).unwrap();
        let get = |release| {
            let offer = store.card(release, "t15", &mut go_on).unwrap();
            store.download(&offer, &mut go_on).unwrap()
        };
        let packs: Vec<_> = releases.all().iter().map(get).collect();
        let has_newer = |releases: &Releases| {
            let packs = packs.iter();
            let newer = packs.map(|pack| store.has_newer(pack, releases).unwrap());
            newer.collect::<Vec<_>>()
        };
        assert_eq!(has_newer(&releases), [false, false]);

        // The numbered one gets another release, the other one other contents.
        let numbered = ["v2.12.2", "v2.12.3"]
            .map(|tag| serde_json::json!({"tag_name": tag, "prerelease": false, "assets": []}));
        let list = serde_json::to_vec(&numbered).unwrap();
        let newer = Releases::read(Kind::Card, &list).unwrap();
        assert!(store.has_newer(&packs[0], &newer).unwrap());
        let address = Kind::Card.address("latest", "c480x320.zip");
        site.lock()
            .unwrap()
            .files
            .insert(address, zip(&[("new", "new")]));
        let before = store.stored();
        assert_eq!(has_newer(&releases), [false, true]);
        assert_eq!(store.stored(), before);
    }

    #[test]
    fn two_windows_take_turns() {
        let folder = tempfile::tempdir().unwrap();
        let (one, _) = store(folder.path());
        let (two, site) = store(folder.path());
        publish(&site, &["latest", "v2.12.3"]);
        let releases = two.releases(Kind::Card, &mut go_on).unwrap();
        let offer = (two.card(&releases.all()[0], "t15", &mut go_on)).unwrap();
        let lock = one.lock().unwrap();
        std::thread::scope(|scope| {
            let other = scope.spawn(|| two.download(&offer, &mut go_on).unwrap());
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!((one.stored(), one.known()), (vec![], Known::default()));
            drop(lock);
            let new = other.join().unwrap();
            assert_eq!(one.stored(), [new]);
        });
    }

    #[test]
    fn damage_costs_only_the_damaged_line() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["latest", "v2.11.5", "v2.12.3"]);
        let releases = store.releases(Kind::Card, &mut go_on).unwrap();
        for release in releases.all() {
            let offer = store.card(release, "t15", &mut go_on).unwrap();
            store.learn(&offer, &mut go_on).unwrap();
        }
        let path = store.folder.join(KNOWN_FILE);
        let mut bytes = fs::read(&path).unwrap();
        bytes[0] = 0xff;
        fs::write(&path, bytes).unwrap();
        assert_eq!(store.known().paths().count(), 2);
    }

    #[test]
    fn keeps_what_it_has_if_a_download_fails() {
        let folder = tempfile::tempdir().unwrap();
        let (store, site) = store(folder.path());
        publish(&site, &["latest", "v2.12.3"]);
        let releases = store.releases(Kind::Voice, &mut go_on).unwrap();
        let voice = &store.voices(&releases.all()[0], &mut go_on).unwrap()[0];
        let stored = store.download(&voice.offer, &mut go_on).unwrap();

        let address = Kind::Voice.address(&voice.offer.release, &voice.offer.file);
        let replace = |bytes: Vec<u8>| {
            site.lock().unwrap().files.insert(address.clone(), bytes);
        };
        replace(b"<html>".to_vec());
        assert!(matches!(
            store.download(&voice.offer, &mut go_on),
            Err(Error::BadPack(_))
        ));
        // A voice has no business elsewhere on the card.
        replace(zip(&[("SOUNDS/de/a.wav", ""), ("MODELS/model00.yml", "")]));
        assert!(matches!(
            store.download(&voice.offer, &mut go_on),
            Err(Error::BadPack(_))
        ));
        replace(zip(&[("SOUNDS/de/a.wav", "new")]));
        let cancelled = store.download(&voice.offer, &mut |_| ControlFlow::Break(()));
        assert!(matches!(cancelled, Err(Error::Cancelled)));
        assert_eq!(store.stored(), std::slice::from_ref(&stored));
        store.open(&stored).unwrap();

        // Only recognised, not kept.
        store.learn(&voice.offer, &mut go_on).unwrap();
        assert_eq!(store.stored(), std::slice::from_ref(&stored));
        assert!(
            store
                .known()
                .has("sounds/de/a.wav", 3, crc32fast::hash(b"new"))
        );
    }
}
