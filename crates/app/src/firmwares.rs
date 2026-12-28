// SPDX-License-Identifier: GPL-3.0-or-later

//! EdgeTX's firmware for radios, as far as the person downloaded it, and the list
//! to download more from.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use gpui::{
    App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme, Disableable, IconName, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    select::Select,
    v_flex,
};
use jiff::tz::TimeZone;
use tx_workshop_firmware::{
    DownloadedAll, FirmwareStore, Radio, Release, Releases, StoreError, StoredFirmware,
    StoredRelease,
};

use crate::connected::name;
use crate::form::{Choice, Choices, conflict, hint, on_choice, select};
use crate::job::{Counts, Job, Reporter, megabytes};
use crate::packs_view::counted;
use crate::session::Places;
use crate::workspace::sentence;

pub struct Firmwares {
    pub store: Arc<FirmwareStore>,
    /// The newest release first.
    pub stored: Vec<StoredRelease>,
    /// `None` until the person asks for them.
    releases: Option<Arc<Releases>>,
    job: Option<Job>,
    error: Option<SharedString>,
    /// What came of downloading the firmware for all radios.
    note: Option<SharedString>,
}

struct Shared(Entity<Firmwares>);

impl gpui::Global for Shared {}

impl Firmwares {
    /// The same for all windows.
    pub fn shared(cx: &mut App) -> Entity<Firmwares> {
        if let Some(Shared(firmwares)) = cx.try_global::<Shared>() {
            return firmwares.clone();
        }
        let firmwares = cx.new(|cx| Firmwares::new(cx));
        cx.set_global(Shared(firmwares.clone()));
        firmwares
    }

    fn new(cx: &App) -> Firmwares {
        let store = FirmwareStore::new(cx.global::<Places>().firmware.clone());
        Firmwares {
            stored: store.stored_releases(),
            store: Arc::new(store),
            releases: None,
            job: None,
            error: None,
            note: None,
        }
    }

    /// The number of files on this computer, and their size.
    pub fn size(&self) -> (usize, u64) {
        let stored = self.stored.iter();
        stored.fold((0, 0), |(count, bytes), release| {
            (count + release.firmware.len(), bytes + release.bytes())
        })
    }

    fn run<T: Send + 'static>(
        &mut self,
        what: &'static str,
        work: impl FnOnce(&FirmwareStore, &Reporter) -> Result<T, StoreError> + Send + 'static,
        done: impl FnOnce(&mut Self, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.job.is_some() {
            return;
        }
        let job = Job::new(what, Counts::Bytes, cx);
        let reporter = job.reporter();
        self.job = Some(job);
        (self.error, self.note) = (None, None);
        cx.notify();
        let store = self.store.clone();
        let work = cx.background_spawn(async move {
            let result = work(&store, &reporter);
            (result, store.stored_releases())
        });
        cx.spawn(async move |this, cx| {
            let (result, stored) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.job = None;
                this.stored = stored;
                match result {
                    Ok(result) => done(this, result),
                    Err(StoreError::Cancelled) => {}
                    // Some new radios are only in a test release so far.
                    Err(error @ StoreError::NotOffered(_)) => {
                        let text = sentence(&error);
                        this.error = Some(
                            format!("{text} Another one may have it, or a test release.").into(),
                        );
                    }
                    Err(error) => this.error = Some(sentence(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks EdgeTX's page which releases there are.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.run(
            "Asking which releases there are",
            |store, reporter| {
                store.releases(&mut |step| reporter.report(step.received, step.expected))
            },
            |this, releases| this.releases = Some(Arc::new(releases)),
            cx,
        );
    }

    fn download(
        &mut self,
        release: Release,
        radio: &'static Radio,
        has_hall_sticks: bool,
        cx: &mut Context<Self>,
    ) {
        self.run(
            "Downloading the release",
            move |store, reporter| {
                store.download(&release, radio, has_hall_sticks, &mut |step| {
                    reporter.report(step.received, step.expected)
                })
            },
            |_, _| {},
            cx,
        );
    }

    /// Gets the firmware for all radios in one go.
    fn download_all(&mut self, release: Release, cx: &mut Context<Self>) {
        let tag = release.tag.clone();
        self.run(
            "Downloading the firmware for all radios",
            move |store, reporter| {
                store.download_all(&release, &mut |step| {
                    reporter.report(step.received, step.expected)
                })
            },
            move |this, all| {
                this.note = Some(all_text(&tag, &all).into());
                let wrong = all.wrong.iter();
                let wrong: Vec<_> = wrong
                    .map(|(radio, problem)| format!("{}: {problem}", name(radio)))
                    .collect();
                if !wrong.is_empty() {
                    let text = format!("Some files are wrong. {}", wrong.join(". "));
                    this.error = Some(sentence(&text));
                }
            },
            cx,
        );
    }

    fn remove(&mut self, stored: &[StoredFirmware], cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        self.note = None;
        self.error = (self.store.remove_all(stored).err()).map(|error| sentence(&error));
        self.stored = self.store.stored_releases();
        cx.notify();
    }
}

fn all_text(release: &str, all: &DownloadedAll) -> String {
    let radios = counted(radios_of(&all.stored), "radio");
    let mut text = format!("Downloaded the firmware of {release} for {radios}.");
    if !all.missing.is_empty() {
        let missing: Vec<_> = all.missing.iter().map(|radio| name(radio)).collect();
        text += &format!(" This release has none for: {}.", missing.join(", "));
    }
    text
}

/// How many radios these are for. The X9E can be there twice.
fn radios_of(stored: &[StoredFirmware]) -> usize {
    let boards: BTreeSet<_> = stored.iter().map(|stored| &stored.board).collect();
    boards.len()
}

/// The person wants to put this on the radio.
pub struct Use(pub StoredFirmware);

/// The releases for a radio, and what is on this computer.
pub struct FirmwaresView {
    firmwares: Entity<Firmwares>,
    radio: &'static Radio,
    /// To choose the radio here. Without it, the view is part of the window for one
    /// radio and offers to use its firmware.
    radios: Option<Choices<&'static Radio>>,
    releases: Option<Choices<SharedString>>,
    /// The name of the chosen release.
    release: Option<SharedString>,
    has_hall_sticks: bool,
    /// The releases whose radios are listed.
    unfolded: HashSet<String>,
    _choosing: Option<Subscription>,
    _choosing_release: Option<Subscription>,
    _changes: Subscription,
}

impl EventEmitter<Use> for FirmwaresView {}

/// Every radio by its name, to choose one.
pub fn radio_choices() -> Vec<Choice<&'static Radio>> {
    let mut all: Vec<_> = Radio::ALL.iter().collect();
    all.sort_by_key(|radio| name(radio).to_lowercase());
    let all = all.into_iter().map(|radio| Choice::new(name(radio), radio));
    all.collect()
}

fn release_name(release: &Release) -> String {
    let date = release.published.map(|time| {
        let date = time.to_zoned_datetime(TimeZone::system());
        date.strftime(", %-d %B %Y").to_string()
    });
    let kind = if release.is_test {
        ", test release"
    } else {
        ""
    };
    format!("{}{}{kind}", release.tag, date.unwrap_or_default())
}

impl FirmwaresView {
    /// With a list of all radios to choose from if `is_for_all`.
    pub fn new(
        firmwares: Entity<Firmwares>,
        radio: &'static Radio,
        is_for_all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FirmwaresView {
        let radios = is_for_all.then(|| select(radio_choices(), Some(radio), true, window, cx));
        let choosing = radios
            .as_ref()
            .map(|radios| on_choice(radios, cx, |this, radio, cx| this.set_radio(radio, cx)));
        let changes = cx.observe_in(&firmwares, window, |this, _, window, cx| {
            this.list_releases(window, cx);
            cx.notify();
        });
        let mut this = FirmwaresView {
            firmwares,
            radio,
            radios,
            releases: None,
            release: None,
            has_hall_sticks: false,
            unfolded: HashSet::new(),
            _choosing: choosing,
            _choosing_release: None,
            _changes: changes,
        };
        this.list_releases(window, cx);
        this
    }

    pub fn set_radio(&mut self, radio: &'static Radio, cx: &mut Context<Self>) {
        self.radio = radio;
        cx.notify();
    }

    /// Makes the list to choose from once the releases are known.
    fn list_releases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.releases.is_some() {
            return;
        }
        let Some(releases) = self.firmwares.read(cx).releases.clone() else {
            return;
        };
        let all = releases.all().iter();
        let all = all.map(|release| {
            Choice::new(
                release_name(release),
                SharedString::from(release.tag.clone()),
            )
        });
        let usual = releases.recommended().or(releases.all().first());
        self.release = usual.map(|release| release.tag.clone().into());
        let choices = select(all, self.release.clone(), true, window, cx);
        self._choosing_release = Some(on_choice(&choices, cx, |this, release, cx| {
            this.release = Some(release);
            cx.notify();
        }));
        self.releases = Some(choices);
    }

    fn chosen(&self, cx: &App) -> Option<Release> {
        let releases = self.firmwares.read(cx).releases.as_ref()?;
        let mut all = releases.all().iter();
        let tag = self.release.as_ref()?;
        all.find(|release| release.tag == tag.as_ref()).cloned()
    }

    fn offer(&self, cx: &mut Context<Self>) -> gpui::Div {
        let is_busy = self.firmwares.read(cx).job.is_some();
        let Some(releases) = &self.releases else {
            return h_flex().child(
                Button::new("look-for-releases")
                    .small()
                    .outline()
                    .label("Show EdgeTX’s releases")
                    .debug_selector(|| "look-for-releases".into())
                    .disabled(is_busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.firmwares.update(cx, Firmwares::look);
                    })),
            );
        };
        let release = self.chosen(cx);
        let page = release.as_ref().map(Release::page);
        let is_test = release.as_ref().is_some_and(|release| release.is_test);
        let size = release.as_ref().and_then(|release| release.bytes);
        let size = size.map_or(String::new(), |bytes| format!(" ({})", megabytes(bytes)));
        let is_shortened =
            (self.firmwares.read(cx).releases.as_ref()).is_some_and(|all| all.is_shortened);
        let has_all = release.as_ref().is_some_and(|release| {
            let mut stored = self.firmwares.read(cx).stored.iter();
            stored.any(|stored| stored.release == release.tag && stored.is_whole)
        });
        let about = match self.radios.is_some() {
            _ if has_all => "You have the firmware of this release for all radios.".to_owned(),
            true => format!(
                "Both get the same file{size}, because it has the firmware for all radios. The \
                 app keeps about 1 to 2 MB for the {}, or about 70 MB for all.",
                name(self.radio)
            ),
            false => format!(
                "The download has the firmware for all radios{size}. The app keeps only the file \
                 for the {}.",
                name(self.radio)
            ),
        };
        let line = h_flex()
            .gap_3()
            .flex_wrap()
            .child(
                div().w(px(300.)).child(
                    Select::new(releases)
                        .small()
                        .w_full()
                        .disabled(is_busy)
                        .accessibility_label("Release"),
                ),
            )
            .child(
                Button::new("download-firmware")
                    .small()
                    .outline()
                    .label("Download")
                    .debug_selector(|| "download-firmware".into())
                    .disabled(is_busy || release.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(release) = this.chosen(cx) {
                            let (radio, hall) = (this.radio, this.has_hall_sticks);
                            this.firmwares.update(cx, |firmwares, cx| {
                                firmwares.download(release, radio, hall, cx);
                            });
                        }
                    })),
            )
            .when(self.radios.is_some(), |line| {
                line.child(
                    Button::new("download-all-firmware")
                        .small()
                        .outline()
                        .label("Download for all radios")
                        .debug_selector(|| "download-all-firmware".into())
                        .disabled(is_busy || release.is_none() || has_all)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(release) = this.chosen(cx) {
                                this.firmwares.update(cx, |firmwares, cx| {
                                    firmwares.download_all(release, cx);
                                });
                            }
                        })),
                )
            })
            .children(page.map(|page| {
                Button::new("release-page")
                    .small()
                    .link()
                    .label("What is new in it")
                    .on_click(move |_, _, cx| cx.open_url(&page))
            }));
        v_flex()
            .gap_2()
            .child(line)
            .when(self.radio.board == "x9e", |offer| {
                offer.child(
                    Checkbox::new("hall-sticks")
                        .label("This X9E has hall sticks")
                        .checked(self.has_hall_sticks)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.has_hall_sticks = *checked;
                            cx.notify();
                        })),
                )
            })
            .child(hint(about, cx))
            .when(is_test, |offer| {
                offer.child(hint(
                    "A test release is for people who try out what comes next. It can have more \
                     mistakes.",
                    cx,
                ))
            })
            .when(is_shortened, |offer| {
                offer.child(hint(
                    "The list of all releases couldn't be read, so only some are here.",
                    cx,
                ))
            })
    }

    /// `names_release` if nothing above it does.
    fn row(
        &self,
        index: usize,
        stored: &StoredFirmware,
        names_release: bool,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let is_busy = self.firmwares.read(cx).job.is_some();
        let hall = if stored.is_for_hall_sticks {
            ", for hall sticks"
        } else {
            ""
        };
        let title = match &self.radios {
            Some(_) => {
                let radio = Radio::for_board(&stored.board);
                let radio = radio.map_or(stored.board.as_str(), |radio| name(radio));
                match names_release {
                    true => format!("{radio} {}{hall}", stored.release),
                    false => format!("{radio}{hall}"),
                }
            }
            None => format!("{}{hall}", stored.release),
        };
        let (to_use, to_remove) = (stored.clone(), stored.clone());
        h_flex()
            .gap_3()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .debug_selector(move || format!("firmware-{index}"))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(title.clone())
                    .child(hint(megabytes(stored.bytes), cx)),
            )
            .when(self.radios.is_none(), |row| {
                row.child(
                    Button::new(("use-firmware", index))
                        .small()
                        .outline()
                        .label("Choose")
                        .accessibility_label(format!("Choose {title}"))
                        .debug_selector(move || format!("use-firmware-{index}"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(Use(to_use.clone()));
                        })),
                )
            })
            .child(
                Button::new(("remove-firmware", index))
                    .small()
                    .ghost()
                    .label("Remove")
                    .accessibility_label(format!("Remove {title} from this computer"))
                    .debug_selector(move || format!("remove-firmware-{index}"))
                    .disabled(is_busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.firmwares.update(cx, |firmwares, cx| {
                            firmwares.remove(std::slice::from_ref(&to_remove), cx)
                        });
                    })),
            )
    }
}

impl FirmwaresView {
    /// A release with firmware for several radios, which are listed on demand.
    fn release_row(
        &self,
        index: usize,
        stored: &StoredRelease,
        first: usize,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let is_busy = self.firmwares.read(cx).job.is_some();
        let tag = stored.release.clone();
        let is_open = self.unfolded.contains(&tag);
        let radios = counted(radios_of(&stored.firmware), "radio");
        let icon = match is_open {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let all = stored.firmware.clone();
        let title = h_flex()
            .gap_3()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(v_flex().flex_1().min_w_0().child(tag.clone()).child(hint(
                format!("For {radios}, {}", megabytes(stored.bytes())),
                cx,
            )))
            .child(
                Button::new(("unfold-release", index))
                    .small()
                    .ghost()
                    .icon(icon)
                    .label("Radios")
                    .accessibility_label(format!("Radios of {tag}"))
                    .debug_selector(move || format!("unfold-release-{index}"))
                    .on_click(cx.listener({
                        let tag = tag.clone();
                        move |this, _, _, cx| {
                            if !this.unfolded.remove(&tag) {
                                this.unfolded.insert(tag.clone());
                            }
                            cx.notify();
                        }
                    })),
            )
            .child(
                Button::new(("remove-release", index))
                    .small()
                    .ghost()
                    .label("Remove all")
                    .accessibility_label(format!("Remove all of {tag} from this computer"))
                    .debug_selector(move || format!("remove-release-{index}"))
                    .disabled(is_busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.firmwares
                            .update(cx, |firmwares, cx| firmwares.remove(&all, cx));
                    })),
            );
        v_flex().child(title).when(is_open, |row| {
            let radios = stored.firmware.iter().enumerate();
            let radios = radios.map(|(own, stored)| self.row(first + own, stored, false, cx));
            row.child(v_flex().pl_4().children(radios))
        })
    }
}

impl Render for FirmwaresView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let firmwares = self.firmwares.read(cx);
        let error = firmwares.error.clone();
        let note = firmwares.note.clone();
        let mut rows = Vec::new();
        let mut count = 0;
        for (index, release) in firmwares.stored.iter().enumerate() {
            let first = count;
            count += release.firmware.len();
            if self.radios.is_some() && release.firmware.len() > 1 {
                rows.push(self.release_row(index, release, first, cx));
                continue;
            }
            let shown = release.firmware.iter().enumerate();
            let shown = shown
                .filter(|(_, stored)| self.radios.is_some() || stored.board == self.radio.board);
            rows.extend(shown.map(|(own, stored)| self.row(first + own, stored, true, cx)));
        }
        let job = self.firmwares.update(cx, |firmwares, cx| {
            let job = firmwares.job.as_ref();
            job.map(|job| {
                job.line(
                    |firmwares: &mut Firmwares| {
                        if let Some(job) = &firmwares.job {
                            job.cancel();
                        }
                    },
                    cx,
                )
            })
        });
        v_flex()
            .gap_3()
            .children(self.radios.as_ref().map(|radios| {
                div().w(px(300.)).child(
                    Select::new(radios)
                        .small()
                        .w_full()
                        .accessibility_label("Radio"),
                )
            }))
            .child(self.offer(cx))
            .children(job)
            .children(error.map(|error| conflict(error, cx)))
            .children(note.map(|note| div().debug_selector(|| "all-firmware".into()).child(note)))
            .when(!rows.is_empty(), |view| view.child(v_flex().children(rows)))
    }
}

#[cfg(test)]
pub mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    #[test]
    fn says_what_came_of_all_radios() {
        let folder = crate::session::tests::own_folder();
        seed_firmware(&folder);
        seed_another(&folder);
        let all = DownloadedAll {
            stored: FirmwareStore::new(&folder).stored(),
            missing: vec![Radio::for_board("v14").unwrap()],
            wrong: Vec::new(),
        };
        assert_eq!(
            all_text("v2.12.6", &all),
            "Downloaded the firmware of v2.12.6 for 2 radios. This release has none for: \
             HelloRadioSky V14."
        );
        let _ = std::fs::remove_dir_all(folder);
    }

    fn about(board: &str, bytes: usize, sum: &str) -> String {
        format!(
            r#"{{"board": "{board}", "release": "v3.0.0-rc1", "bytes": {bytes}, "file": "{board}-v3.0.0-rc1.bin", "sha256": "{sum}"}}"#
        )
    }

    /// Adds made-up firmware for another radio to the same release.
    pub fn seed_another(folder: &std::path::Path) {
        std::fs::write(folder.join("x7-v3.0.0-rc1.bin"), "bytes").unwrap();
        std::fs::write(folder.join("x7-v3.0.0-rc1.bin.json"), about("x7", 5, "")).unwrap();
    }

    /// Puts made-up firmware for the GX12 in the place of a download, and a list
    /// with two releases.
    pub fn seed_firmware(folder: &std::path::Path) {
        std::fs::create_dir_all(folder).unwrap();
        let bytes = crate::splash_files::tests::made_up_firmware();
        let sum = format!("{:x}", Sha256::digest(&bytes));
        let about = about("gx12", bytes.len(), &sum);
        std::fs::write(folder.join("gx12-v3.0.0-rc1.bin"), &bytes).unwrap();
        std::fs::write(folder.join("gx12-v3.0.0-rc1.bin.json"), about).unwrap();
    }
}
