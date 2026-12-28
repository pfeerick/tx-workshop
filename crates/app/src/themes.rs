// SPDX-License-Identifier: GPL-3.0-or-later

//! EdgeTX's collection of themes, as far as the person looked at it or
//! downloaded something from it.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{Context, SharedString, Task, prelude::*};
use tx_workshop_themes::{Error, Gallery, GalleryTheme, Progress, Result, ThemeStore};

use crate::download_all::{All, Everything, Item};
use crate::job::{Counts, Job, Reporter};
use crate::session::Places;
use crate::workspace::sentence;

pub struct Themes {
    pub store: Arc<ThemeStore>,
    folder: PathBuf,
    /// The themes that there were when the app last asked.
    pub gallery: Option<Arc<Gallery>>,
    /// How many whole themes are on this computer, and the size of all that is.
    size: (usize, u64),
    pub job: Option<Job>,
    /// Gets all themes.
    pub all: All<GalleryTheme>,
    pub error: Option<SharedString>,
    reading: Option<Task<()>>,
}

fn bytes_in(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let sizes = entries.map(|entry| match entry.metadata() {
        Ok(about) if about.is_dir() => bytes_in(&entry.path()),
        Ok(about) => about.len(),
        Err(_) => 0,
    });
    sizes.sum()
}

fn size_of(store: &ThemeStore, folder: &Path, gallery: Option<&Gallery>) -> (usize, u64) {
    let themes = gallery.iter().flat_map(|gallery| &gallery.themes);
    let count = themes.filter(|theme| store.has(theme)).count();
    (count, bytes_in(folder))
}

impl Themes {
    /// Reads what is here in the background.
    pub fn new(cx: &mut Context<Self>) -> Themes {
        let folder = cx.global::<Places>().themes.clone();
        let mut themes = Themes {
            store: Arc::new(ThemeStore::new(&folder)),
            folder,
            gallery: None,
            size: (0, 0),
            job: None,
            all: All::default(),
            error: None,
            reading: None,
        };
        let store = themes.store.clone();
        themes.read(move || store.kept(), cx);
        themes
    }

    fn read(
        &mut self,
        gallery: impl FnOnce() -> Option<Gallery> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let (store, folder) = (self.store.clone(), self.folder.clone());
        let work = cx.background_spawn(async move {
            let gallery = gallery();
            let size = size_of(&store, &folder, gallery.as_ref());
            (gallery, size)
        });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let (gallery, size) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.gallery = gallery.map(Arc::new);
                this.size = size;
                cx.notify();
            });
        }));
    }

    /// Something was downloaded.
    pub fn measure(&mut self, cx: &mut Context<Self>) {
        let gallery = self.gallery.clone();
        let (store, folder) = (self.store.clone(), self.folder.clone());
        let work = cx.background_spawn(async move { size_of(&store, &folder, gallery.as_deref()) });
        cx.spawn(async move |this, cx| {
            let size = work.await;
            let _ = this.update(cx, |this, cx| {
                this.size = size;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn size(&self) -> (usize, u64) {
        self.size
    }

    fn run<T: Send + 'static>(
        &mut self,
        what: &'static str,
        work: impl FnOnce(&ThemeStore, &Reporter) -> Result<T> + Send + 'static,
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
        // An older list must not replace the new one.
        self.reading = None;
        cx.notify();
        let store = self.store.clone();
        let work = cx.background_spawn(async move { work(&store, &reporter) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.job = None;
                match result {
                    Ok(result) => done(this, result),
                    Err(Error::Cancelled) => {}
                    Err(error) => this.error = Some(sentence(&error)),
                }
                this.measure(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks EdgeTX's page which themes there are.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.run(
            "Asking which themes there are",
            |store, reporter| store.gallery(&mut |step| report(reporter, step)),
            |this, gallery| this.gallery = Some(Arc::new(gallery)),
            cx,
        );
    }

    /// Gets all of a theme, to put it on a card later without a connection.
    pub fn download(&mut self, theme: GalleryTheme, cx: &mut Context<Self>) {
        self.run(
            "Downloading the theme",
            move |store, reporter| store.download(&theme, &mut |step| report(reporter, step)),
            |_, ()| {},
            cx,
        );
    }

    /// Removes the list and all themes from this computer.
    pub fn remove_all(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        self.run(
            "Removing the themes",
            move |_, _| match fs::remove_dir_all(&folder) {
                Err(source) if source.kind() != std::io::ErrorKind::NotFound => Err(Error::File {
                    path: folder,
                    source,
                }),
                _ => Ok(()),
            },
            |this, ()| this.gallery = None,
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

impl Everything for Themes {
    type What = GalleryTheme;
    const ONE: &'static str = "theme";
    const SIZE: &'static str = "up to a few MB each";

    fn all(&self) -> &All<GalleryTheme> {
        &self.all
    }

    fn all_mut(&mut self) -> &mut All<GalleryTheme> {
        &mut self.all
    }

    fn is_working(&self) -> bool {
        self.job.is_some()
    }

    fn find(
        &mut self,
        reporter: Reporter,
        cx: &mut Context<Self>,
    ) -> Task<std::result::Result<Vec<Item<GalleryTheme>>, SharedString>> {
        self.error = None;
        // An older list must not replace the new one.
        self.reading = None;
        let store = self.store.clone();
        let work = cx.background_spawn(async move {
            let gallery = store.gallery(&mut |step| report(&reporter, step))?;
            let missing = gallery.themes.iter().filter(|theme| !store.has(theme));
            let items: Vec<_> = missing
                .map(|own| Item {
                    name: own.theme.name.clone().into(),
                    bytes: Some(own.bytes()),
                    what: own.clone(),
                })
                .collect();
            Result::Ok((gallery, items))
        });
        cx.spawn(async move |this, cx| {
            let (gallery, items) = work.await.map_err(|error| sentence(&error))?;
            let _ = this.update(cx, |this, cx| {
                this.gallery = Some(Arc::new(gallery));
                this.measure(cx);
            });
            Ok(items)
        })
    }

    fn get(
        &mut self,
        theme: GalleryTheme,
        reporter: Reporter,
        cx: &mut Context<Self>,
    ) -> Task<std::result::Result<(), SharedString>> {
        let store = self.store.clone();
        cx.background_spawn(async move {
            let result = store.download(&theme, &mut |step| report(&reporter, step));
            result.map_err(|error| sentence(&error))
        })
    }

    fn finished(&mut self, cx: &mut Context<Self>) {
        self.measure(cx);
    }
}

pub fn report(reporter: &Reporter, step: Progress) -> ControlFlow<()> {
    reporter.report(step.received, step.expected)
}

#[cfg(test)]
pub mod tests {
    use std::io::Write;

    use tx_workshop_card::Contents;

    use super::*;

    pub fn made_up_theme(name: &str, colour: &str) -> String {
        format!(
            "---\nsummary:\n  name: {name}\n  author: Us\n  info: Made up\ncolors:\n  \
             SECONDARY3: 0x{colour}\n"
        )
    }

    pub fn made_up_picture() -> Vec<u8> {
        let mut file = std::io::Cursor::new(Vec::new());
        let picture = image::RgbaImage::from_pixel(8, 6, image::Rgba([200, 30, 30, 255]));
        picture
            .write_to(&mut file, image::ImageFormat::Png)
            .unwrap();
        file.into_inner()
    }

    /// Puts a collection with two themes there, as if the app had downloaded all
    /// of it. Its files were made up for this project.
    pub fn seed_themes(folder: &Path) {
        let files: Vec<(&str, Vec<u8>)> = vec![
            (
                "THEMES/Sky/theme.yml",
                made_up_theme("Blue Sky", "0010F0").into(),
            ),
            ("THEMES/Sky/background.png", made_up_picture()),
            ("THEMES/Sky/screenshot1.png", made_up_picture()),
            ("THEMES/Sky/readme.txt", b"Do what you like.".into()),
            (
                "THEMES/Earth/theme.yml",
                made_up_theme("Brown Earth", "804010").into(),
            ),
        ];
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        fs::create_dir_all(folder.join("files")).unwrap();
        for (path, bytes) in &files {
            zip.start_file(*path, options).unwrap();
            zip.write_all(bytes).unwrap();
            let own = Contents::of_bytes(bytes);
            let name = format!("files/{:08x}-{}", own.crc, own.size);
            fs::write(folder.join(name), bytes).unwrap();
        }
        let zip = zip.finish().unwrap().into_inner();
        let end = Contents::of_bytes(&zip);
        let mut list = format!(
            r#"{{"version": {{"tag": "1", "length": {}, "changed": null}}, "end": {{"size": {}, "crc": {}}}}}"#,
            zip.len(),
            end.size,
            end.crc
        )
        .replace('\n', " ")
        .into_bytes();
        list.push(b'\n');
        list.extend(zip);
        fs::write(folder.join("collection"), list).unwrap();
    }

    #[gpui::test]
    async fn knows_what_was_downloaded(cx: &mut gpui::TestAppContext) {
        let place = crate::session::tests::own_folder();
        seed_themes(&place.join("themes"));
        cx.update(|cx| cx.set_global(Places::in_folder(&place)));
        let themes = cx.new(Themes::new);
        cx.run_until_parked();
        themes.read_with(cx, |themes, _| {
            let gallery = themes.gallery.as_ref().unwrap();
            let names = gallery.themes.iter().map(|own| own.theme.name.as_str());
            assert_eq!(names.collect::<Vec<_>>(), ["Blue Sky", "Brown Earth"]);
            assert_eq!(themes.size().0, 2);
        });
        themes.update(cx, |themes, cx| themes.remove_all(cx));
        cx.run_until_parked();
        themes.read_with(cx, |themes, _| {
            assert!(themes.gallery.is_none() && themes.error.is_none());
            assert_eq!(themes.size(), (0, 0));
        });
        let _ = fs::remove_dir_all(place);
    }
}
