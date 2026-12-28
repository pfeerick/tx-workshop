// SPDX-License-Identifier: GPL-3.0-or-later

//! The packs for SD cards that a person downloaded, and what EdgeTX offers.

use gpui::{App, Context, SharedString, Task, prelude::*};
use tx_workshop_model::RadioType;
use tx_workshop_packs::{
    Error, Kind, LANGUAGES, Offer, PackStore, Progress, Release, Releases, Result, StoredPack,
    Voice,
};

use crate::download_all::{All, Everything, Item};
use crate::job::{Counts, Job, Reporter};
use crate::session::Places;
use crate::workspace::sentence;

/// What EdgeTX offers for one version of the radio's firmware.
pub struct Offers {
    pub firmware: Option<String>,
    pub cards: Releases,
    pub voices: Vec<Voice>,
}

pub struct Packs {
    places: Places,
    pub stored: Vec<StoredPack>,
    pub offers: Option<Offers>,
    /// Counts the times that `offers` changed.
    pub looks: u64,
    pub job: Option<Job>,
    /// Gets the card packs for all sizes of screen.
    pub all: All<Offer>,
    /// The release to get them from. `None` is the newest one.
    pub all_from: Option<String>,
    pub error: Option<SharedString>,
    /// Whether EdgeTX had a newer one of these when the app last asked.
    newer: Vec<(StoredPack, bool)>,
    pub is_checking: bool,
    /// Why the app doesn't know whether there are newer ones.
    pub check_error: Option<SharedString>,
}

/// The name of a language that a voice has a folder for.
pub fn language_name(folder: &str) -> &str {
    let known = LANGUAGES.iter().find(|(code, _)| *code == folder);
    known.map_or(folder, |(_, name)| name)
}

/// What a pack is, in a few words.
pub fn title(pack: &StoredPack) -> String {
    match pack.language() {
        Some(language) => format!("{} voice, {}", language_name(language), pack.name),
        None if pack.kind == Kind::Voice => format!("Voice, {}", pack.name),
        None => format!("SD card pack, {}", pack.name),
    }
}

/// Its release, and when that was published.
pub fn release_line(pack: &StoredPack) -> String {
    let release = match pack.release.as_str() {
        "latest" => "Follows EdgeTX's development",
        release => release,
    };
    let zone = jiff::tz::TimeZone::system();
    let published = pack.published().map(|time| {
        let date = time.to_zoned_datetime(zone).strftime("%-d %B %Y");
        format!(", published {date}")
    });
    format!("{release}{}", published.unwrap_or_default())
}

impl Packs {
    pub fn new(cx: &App) -> Packs {
        let places = cx.global::<Places>().clone();
        Packs {
            stored: PackStore::new(&places.packs).stored(),
            places,
            offers: None,
            looks: 0,
            job: None,
            all: All::default(),
            all_from: None,
            error: None,
            newer: Vec::new(),
            is_checking: false,
            check_error: None,
        }
    }

    /// `None` if the app didn't ask yet.
    pub fn has_newer(&self, pack: &StoredPack) -> Option<bool> {
        let mut newer = self.newer.iter();
        Some(newer.find(|(other, _)| other == pack)?.1)
    }

    /// The number of packs of one kind on this computer, and their size.
    pub fn size(&self, kind: Kind) -> (usize, u64) {
        let packs = self.stored.iter().filter(|pack| pack.kind == kind);
        packs.fold((0, 0), |(count, bytes), pack| {
            (count + 1, bytes + pack.bytes)
        })
    }

    /// Asks EdgeTX's pages whether there are newer packs than those that are here.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        if self.is_checking || self.stored.is_empty() {
            return;
        }
        self.is_checking = true;
        self.check_error = None;
        cx.notify();
        let (folder, packs) = (self.places.packs.clone(), self.stored.clone());
        let work = cx.background_spawn(async move {
            let store = PackStore::new(folder);
            let mut newer = Vec::new();
            for kind in [Kind::Card, Kind::Voice] {
                let mut packs = packs.iter().filter(|pack| pack.kind == kind).peekable();
                if packs.peek().is_none() {
                    continue;
                }
                let go_on = &mut |_| std::ops::ControlFlow::Continue(());
                let releases = store.releases(kind, go_on)?;
                for pack in packs {
                    newer.push((pack.clone(), store.has_newer(pack, &releases)?));
                }
            }
            Result::Ok(newer)
        });
        cx.spawn(async move |this, cx| {
            let newer = work.await;
            let _ = this.update(cx, |this, cx| {
                this.is_checking = false;
                match newer {
                    Ok(newer) => this.newer = newer,
                    Err(error) => this.check_error = Some(sentence(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Those that can go on this radio's card.
    pub fn for_radio(&self, board: &str) -> Vec<StoredPack> {
        let packs = self.stored.iter().filter(|pack| pack.is_for(board));
        packs.cloned().collect()
    }

    fn run<T: Send + 'static>(
        &mut self,
        what: &'static str,
        work: impl FnOnce(&PackStore, &Reporter) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() {
            return;
        }
        let job = Job::new(what, Counts::Bytes, cx);
        let reporter = job.reporter();
        self.job = Some(job);
        self.error = None;
        cx.notify();
        let folder = self.places.packs.clone();
        let work = cx.background_spawn(async move {
            let store = PackStore::new(folder);
            let result = work(&store, &reporter);
            (result, store.stored())
        });
        cx.spawn(async move |this, cx| {
            let (result, stored) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.job = None;
                this.stored = stored;
                match result {
                    Ok(result) => done(this, result),
                    Err(Error::Cancelled) => {}
                    Err(error) => this.error = Some(sentence(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks EdgeTX's pages what there is for a radio with this firmware.
    pub fn look(&mut self, firmware: Option<String>, cx: &mut Context<Self>) {
        self.run(
            "Asking what EdgeTX offers",
            move |store, reporter| {
                let progress = &mut |step| report(reporter, step);
                let cards = store.releases(Kind::Card, progress)?;
                let releases = store.releases(Kind::Voice, progress)?;
                let voices = match releases.fitting(firmware.as_deref()) {
                    Some(release) => store.voices(release, progress)?,
                    None => Vec::new(),
                };
                Ok(Offers {
                    firmware,
                    cards,
                    voices,
                })
            },
            |this, offers| {
                this.offers = Some(offers);
                this.looks += 1;
            },
            cx,
        );
    }

    pub fn download_card(&mut self, release: Release, board: String, cx: &mut Context<Self>) {
        self.run(
            "Downloading the SD card pack",
            move |store, reporter| {
                let progress = &mut |step| report(reporter, step);
                let offer = store.card(&release, &board, progress)?;
                store.download(&offer, progress)
            },
            |_, _| {},
            cx,
        );
    }

    pub fn download_voice(&mut self, voice: Voice, cx: &mut Context<Self>) {
        self.run(
            "Downloading the voice",
            move |store, reporter| store.download(&voice.offer, &mut |step| report(reporter, step)),
            |_, _| {},
            cx,
        );
    }

    pub fn update(&mut self, pack: StoredPack, cx: &mut Context<Self>) {
        self.run(
            "Looking for a newer version",
            move |store, reporter| {
                let progress = &mut |step| report(reporter, step);
                let releases = store.releases(pack.kind, progress)?;
                store.update(&pack, &releases, progress)
            },
            |this, new| {
                if new.is_none() {
                    this.error = Some("There is no newer version of this pack.".into());
                }
            },
            cx,
        );
    }

    pub fn remove(&mut self, pack: StoredPack, cx: &mut Context<Self>) {
        self.run(
            "Removing the pack",
            move |store, _| store.remove(&pack),
            |_, ()| {},
            cx,
        );
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some() || self.all.is_busy()
    }

    pub fn cancel(&mut self) {
        if let Some(job) = &self.job {
            job.cancel();
        }
    }
}

impl Everything for Packs {
    type What = Offer;
    const ONE: &'static str = "SD card pack";
    const SIZE: &'static str = "up to about 50 MB each";

    fn all(&self) -> &All<Offer> {
        &self.all
    }

    fn all_mut(&mut self) -> &mut All<Offer> {
        &mut self.all
    }

    fn is_working(&self) -> bool {
        self.job.is_some()
    }

    fn find(
        &mut self,
        reporter: Reporter,
        cx: &mut Context<Self>,
    ) -> Task<std::result::Result<Vec<Item<Offer>>, SharedString>> {
        let (folder, tag) = (self.places.packs.clone(), self.all_from.clone());
        cx.background_spawn(async move {
            let store = PackStore::new(folder);
            let progress = &mut |step| report(&reporter, step);
            let find = || {
                let releases = store.releases(Kind::Card, progress)?;
                let release = match tag {
                    Some(tag) => releases.all().iter().find(|release| release.tag == tag),
                    None => releases.fitting(None),
                };
                store.missing_cards(release.ok_or(Error::NotOffered)?, &releases, progress)
            };
            let offers: Vec<Offer> = find().map_err(|error: Error| sentence(&error))?;
            let items = offers.into_iter().map(|offer| Item {
                name: format!("{} {}", offer.name, offer.release).into(),
                bytes: offer.bytes,
                what: offer,
            });
            Ok(items.collect())
        })
    }

    fn get(
        &mut self,
        offer: Offer,
        reporter: Reporter,
        cx: &mut Context<Self>,
    ) -> Task<std::result::Result<(), SharedString>> {
        let folder = self.places.packs.clone();
        let work = cx.background_spawn(async move {
            let store = PackStore::new(folder);
            let result = store.download(&offer, &mut |step| report(&reporter, step));
            (result, store.stored())
        });
        cx.spawn(async move |this, cx| {
            let (result, stored) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.stored = stored;
                cx.notify();
            });
            result.map(|_| ()).map_err(|error| sentence(&error))
        })
    }
}

pub fn report(reporter: &Reporter, step: Progress) -> std::ops::ControlFlow<()> {
    reporter.report(step.received, step.expected)
}

/// The names of the radios that a card pack is for, as far as the app knows them.
pub fn radio_names(pack: &StoredPack) -> String {
    let known = RadioType::ALL
        .iter()
        .filter(|radio| pack.is_for(radio.board));
    let names: Vec<_> = known.map(|radio| radio.name).collect();
    match names.as_slice() {
        [] => "other radios".into(),
        names => names.join(", "),
    }
}

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::io::Write;
    use std::path::Path;

    use super::*;

    /// Puts a pack where a download would. Its files were written for this
    /// project, and nothing comes from EdgeTX's packs.
    pub fn seed(folder: &Path, kind: &str, name: &str, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (path, text) in files {
            zip.start_file(*path, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let about = format!(
            r#"{{"kind": "{kind}", "name": "{name}", "release": "v3.1.0", "bytes": {},
                "radios": ["t15"], "tag": null, "changed": "Tue, 03 Mar 2026 12:00:00 GMT"}}"#,
            bytes.len()
        );
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join(format!("{kind}-{name}-v3.1.0.zip")), bytes).unwrap();
        fs::write(folder.join(format!("{kind}-{name}-v3.1.0.json")), about).unwrap();
    }

    /// Puts answers of EdgeTX's pages there, so that nothing asks for them.
    pub fn seed_lists(folder: &Path) {
        let release = |tag: &str, file: &str| {
            format!(
                r#"{{"tag_name": "{tag}", "prerelease": false,
                    "assets": [{{"name": "{file}", "size": 5000000}}]}}"#
            )
        };
        let voice = |tag: &str| {
            let file = format!("edgetx-sdcard-sounds-en_gb-made-up-{}.zip", &tag[1..]);
            release(tag, &file)
        };
        let two = |one: String, other: String| format!("[{one}, {other}]");
        let cards = two(
            release("v3.1.0", "c480x320.zip"),
            release("v2.12.3", "c480x320.zip"),
        );
        fs::create_dir_all(folder).unwrap();
        let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
        write("releases-card.txt", &cards);
        write(
            "releases-voice.txt",
            &two(voice("v3.1.0"), voice("v2.12.3")),
        );
        write(
            "v3.1.0-sounds.txt",
            r#"[{"directory": "en", "description": "Made-up voice"}]"#,
        );
    }

    #[test]
    fn says_what_a_pack_is() {
        let folder = crate::session::tests::own_folder();
        seed(&folder, "card", "c480x320", &[]);
        seed(&folder, "voice", "de-made-up", &[]);
        let stored = PackStore::new(&folder).stored();
        assert_eq!(title(&stored[0]), "SD card pack, c480x320");
        assert_eq!(radio_names(&stored[0]), "Jumper T15");
        assert_eq!(title(&stored[1]), "German voice, de-made-up");
        assert_eq!(release_line(&stored[1]), "v3.1.0, published 3 March 2026");
        let _ = fs::remove_dir_all(folder);
    }
}
