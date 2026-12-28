// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use tx_workshop_archive::{CardPath, key};

use crate::error::{AtPath, Error, Result};
use crate::known::Known;
use crate::lookup::{Contents, Lookup, Place};
use crate::pack::{Pack, PackFile, VERSION_FILE};

/// How far something is: files when comparing, bytes when writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Steps {
    pub done: u64,
    pub total: u64,
}

/// Called often. The work stops if this returns `Break`, and leaves the card as
/// it was. After the last step, there can still be some work to do.
pub type OnStep<'a> = &'a mut dyn FnMut(Steps) -> ControlFlow<()>;

/// What putting packs on a card would do. Making a plan changes nothing. Show it
/// to the person, let them choose, then [`write`](Self::write) it.
///
/// Files on the card that aren't in a pack are the person's own, and aren't
/// touched. Neither are models and radio settings. Only the `.luac` that a radio
/// compiles from a script goes when that script is replaced or removed.
#[derive(Debug)]
pub struct Plan {
    pub(crate) card: PathBuf,
    pub(crate) packs: Vec<Pack>,
    /// Files that the card doesn't have.
    pub added: Vec<NewFile>,
    /// Files that are on the card as an older pack had them. Replacing them
    /// loses nothing.
    pub replaced: Vec<NewFile>,
    /// Files that differ from the packs', and that this computer doesn't know.
    /// The person may have changed them, or they come from a pack that this
    /// computer never had. All files of an old voice can be here, so ask about
    /// many at once. [`PackStore::learn`](crate::PackStore::learn) gets to know
    /// a pack.
    pub decisions: Vec<Decision>,
    /// Files that an older pack or another voice put there, and that these packs
    /// don't have. A model may still use them. They are only found if this
    /// computer knows that pack.
    pub leftovers: Vec<Leftover>,
    /// How many files are on the card already.
    pub unchanged: usize,
}

/// A file that a pack puts on a card.
#[derive(Clone, Debug)]
pub struct NewFile {
    pub path: CardPath,
    pub bytes: u64,
    /// Its place in the list of packs.
    pub(crate) pack: usize,
    pub(crate) file: PackFile,
    /// What it replaces.
    pub(crate) old: Option<Contents>,
    /// Where the radio puts the copy that it compiles of a script. A radio could
    /// take an old copy for the new script's, so it goes if it is there.
    pub(crate) compiled: Option<CardPath>,
}

/// A file on the card that differs from the pack's.
#[derive(Clone, Debug)]
pub struct Decision {
    pub file: NewFile,
    /// Whether to replace the person's file. A copy of it is kept on the
    /// computer. `false` at first.
    pub replace: bool,
}

/// A file that came from a pack.
#[derive(Clone, Debug)]
pub struct Leftover {
    pub path: CardPath,
    /// `false` at first.
    pub remove: bool,
    pub(crate) contents: Contents,
    pub(crate) compiled: Option<CardPath>,
}

impl Plan {
    /// Compares packs with a card, which can be an empty folder. `known` is
    /// [`PackStore::known`](crate::PackStore::known). Reads many files, so call
    /// it away from the user interface thread.
    pub fn new(card: &Path, packs: Vec<Pack>, known: &Known, progress: OnStep) -> Result<Plan> {
        // If two packs have the same file, the later one counts.
        let mut files = BTreeMap::new();
        for (index, pack) in packs.iter().enumerate() {
            files
                .extend((pack.files().iter()).map(|file| (file.path.key(), (index, file.clone()))));
        }
        let areas: HashSet<Option<&str>> = files.keys().map(|path| area(path)).collect();
        let is_old = |path: &&str| {
            !files.contains_key(*path) && areas.contains(&area(path)) && !is_personal(path)
        };
        let old_paths: BTreeSet<&str> = known.paths().filter(is_old).collect();

        let mut plan = Plan {
            card: card.to_owned(),
            packs,
            added: Vec::new(),
            replaced: Vec::new(),
            decisions: Vec::new(),
            leftovers: Vec::new(),
            unchanged: 0,
        };
        let mut lookup = Lookup::new(card);
        let total = (files.len() + old_paths.len()) as u64;
        let mut done = 0;
        let mut step = || {
            let steps = Steps { done, total };
            done += 1;
            let is_cancelled = progress(steps).is_break();
            if is_cancelled {
                Err(Error::Cancelled)
            } else {
                Ok(())
            }
        };
        for (path, (pack, file)) in &files {
            step()?;
            if is_the_radios(path) {
                continue;
            }
            let new = |path: CardPath, old, compiled| NewFile {
                path,
                bytes: file.size,
                pack: *pack,
                file: file.clone(),
                old,
                compiled,
            };
            let there = match lookup.find(&file.path)? {
                Place::Free(path) => {
                    plan.added.push(new(path, None, None));
                    continue;
                }
                Place::File(there) => there,
            };
            let on_card = card.join(there.as_str());
            let old = Contents::of(&on_card).at(&on_card)?;
            if old == Contents::from(file) || is_personal(path) {
                plan.unchanged += 1;
                continue;
            }
            let compiled = lookup.compiled(&file.path, |path| files.contains_key(path))?;
            let file = new(there, Some(old), compiled);
            if path == VERSION_FILE || known.has(path, old.size, old.crc) {
                plan.replaced.push(file);
            } else {
                plan.decisions.push(Decision {
                    file,
                    replace: false,
                });
            }
        }
        for path in old_paths {
            step()?;
            // Something else can be there by now, which is no reason to stop.
            let Some(Ok(Place::File(there))) = CardPath::parse(path).map(|path| lookup.find(&path))
            else {
                continue;
            };
            let on_card = card.join(there.as_str());
            let contents = Contents::of(&on_card).at(&on_card)?;
            if known.has(path, contents.size, contents.crc) {
                let compiled = lookup.compiled(&there, |path| files.contains_key(path))?;
                plan.leftovers.push(Leftover {
                    path: there,
                    remove: false,
                    contents,
                    compiled,
                });
            }
        }
        Ok(plan)
    }

    /// The files to write, as the person chose. The version comes last, so that
    /// a card never claims more than it has.
    pub(crate) fn new_files(&self) -> Vec<&NewFile> {
        let chosen = self.decisions.iter().filter(|decision| decision.replace);
        let mut files: Vec<&NewFile> = (self.added.iter())
            .chain(&self.replaced)
            .chain(chosen.map(|decision| &decision.file))
            .collect();
        files.sort_by_key(|file| file.path.key() == VERSION_FILE);
        files
    }

    /// How much free space the card needs, and how much it has, in bytes. The
    /// old files stay until all new ones are there.
    pub fn space(&self) -> Result<(u64, u64)> {
        // A file takes up whole clusters, up to 64 KB each. Small files on a
        // large card need far more space than their sizes say.
        let cluster = fs4::allocation_granularity(&self.card)
            .at(&self.card)?
            .max(512);
        let files = self.new_files();
        let folders: HashSet<_> = files.iter().filter_map(|file| file.path.folder()).collect();
        let clusters = files
            .iter()
            .map(|file| file.bytes.div_ceil(cluster))
            .sum::<u64>();
        let needed = (clusters + folders.len() as u64 + 8) * cluster;
        let free = fs4::available_space(&self.card).at(&self.card)?;
        Ok((needed, free))
    }
}

impl Lookup {
    /// Where a script's compiled copy goes, unless a pack has a file there.
    fn compiled(
        &mut self,
        script: &CardPath,
        is_in_pack: impl Fn(&str) -> bool,
    ) -> Result<Option<CardPath>> {
        let path = format!("{script}c");
        if !script.key().ends_with(".lua") || is_in_pack(&key(&path)) {
            return Ok(None);
        }
        let Some(path) = CardPath::parse(&path) else {
            return Ok(None);
        };
        let (Place::File(path) | Place::Free(path)) = self.find(&path)?;
        Ok(Some(path))
    }
}

/// The part of a card that one kind of pack fills: a language, or everything
/// else.
fn area(path: &str) -> Option<&str> {
    let (language, _) = path.strip_prefix("sounds/")?.split_once('/')?;
    Some(language)
}

/// Whether a file of a pack, by its path in small letters, is in a folder that
/// belongs to the person. The packs only have notes there. They are added if
/// they are missing, and never replaced or removed.
fn is_personal(path: &str) -> bool {
    let mut names = path.split('/');
    match names.next().unwrap_or_default() {
        "radio" | "models" | "logs" | "screenshots" | "images" | "firmware" => true,
        "templates" => names.next().is_some_and(|name| name.contains("personal")),
        _ => false,
    }
}

/// Settings and models come from the radio, never from a pack, even if one had
/// them. Only notes for people are welcome in their folders.
fn is_the_radios(path: &str) -> bool {
    let is_note = path.ends_with(".txt") || path.ends_with(".md");
    (path.starts_with("radio/") || path.starts_with("models/")) && !is_note
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_files::{card, no_steps, pack, zip};

    /// The app makes and writes plans on other threads.
    #[test]
    fn can_go_to_another_thread() {
        fn check<T: Send + Sync>() {}
        check::<Plan>();
        check::<crate::PackStore>();
    }

    fn paths<'a>(files: impl IntoIterator<Item = &'a CardPath>) -> Vec<&'a str> {
        files.into_iter().map(CardPath::as_str).collect()
    }

    fn new_paths(files: &[NewFile]) -> Vec<&str> {
        paths(files.iter().map(|file| &file.path))
    }

    #[test]
    fn fills_an_empty_card() {
        let card = card(&[]);
        let voice = pack(&[("SOUNDS/en/SYSTEM/a.wav", "a")]);
        let scripts = pack(&[
            ("SCRIPTS/a.lua", "a"),
            ("RADIO/readme.txt", "note"),
            ("RADIO/radio.yml", "never"),
            ("MODELS/model00.yml", "never"),
            (VERSION_FILE, "2.12.3"),
        ]);
        let plan = Plan::new(
            card.path(),
            vec![scripts, voice],
            &Known::default(),
            no_steps(),
        );
        let plan = plan.unwrap();
        let added = [
            "RADIO/readme.txt",
            "SCRIPTS/a.lua",
            "SOUNDS/en/SYSTEM/a.wav",
            VERSION_FILE,
        ];
        assert_eq!(BTreeSet::from_iter(new_paths(&plan.added)), added.into());
        assert_eq!(plan.new_files().last().unwrap().path.as_str(), VERSION_FILE);
        assert!(plan.replaced.is_empty() && plan.decisions.is_empty());
        let (needed, free) = plan.space().unwrap();
        assert!(needed > 4 * 512 && free > needed);
        assert!(std::fs::read_dir(card.path()).unwrap().next().is_none());
    }

    #[test]
    fn tells_the_persons_files_from_the_packs() {
        let card = card(&[
            ("scripts/Same.lua", "same"),
            ("scripts/Old.lua", "old"),
            ("scripts/OLD.luac", "compiled"),
            ("SCRIPTS2/own.lua", "own"),
            ("scripts/mine.lua", "changed by me"),
            ("scripts/gone.lua", "old"),
            ("scripts/gone.luac", "compiled"),
            ("scripts/gone2.lua", "changed by me"),
            ("scripts/own.lua", "own"),
            ("scripts/only.luac", "own"),
            ("IMAGES/readme.txt", "my list"),
            ("Templates/2.Personal/readme.txt", "my list"),
            ("SOUNDS/en/old.wav", "old"),
            (VERSION_FILE, "2.10\n"),
        ]);
        let mut known = Known::default();
        known.add(&pack(&[
            ("SCRIPTS/old.lua", "old"),
            ("SCRIPTS/mine.lua", "old"),
            ("SCRIPTS/gone.lua", "old"),
            ("SCRIPTS/gone2.lua", "old"),
            ("SOUNDS/en/old.wav", "old"),
        ]));
        let new = pack(&[
            ("SCRIPTS/same.lua", "same"),
            ("SCRIPTS/old.lua", "new"),
            ("SCRIPTS/mine.lua", "new"),
            ("SCRIPTS/only.lua", "new"),
            ("IMAGES/readme.txt", "note"),
            ("TEMPLATES/2.Personal/readme.txt", "note"),
            ("SOUNDS/readme.txt", "note"),
            (VERSION_FILE, "2.12.3\n"),
        ]);
        let mut plan = Plan::new(card.path(), vec![new], &known, no_steps()).unwrap();
        let added = ["SCRIPTS/only.lua", "SOUNDS/readme.txt"]
            .map(|path| path.replace("SCRIPTS", "scripts"));
        assert_eq!(new_paths(&plan.added), added);
        assert_eq!(new_paths(&plan.replaced), [VERSION_FILE, "scripts/Old.lua"]);
        let compiled = plan.replaced[1].compiled.as_ref().unwrap();
        assert_eq!(compiled.as_str(), "scripts/OLD.luac");
        assert_eq!(plan.decisions.len(), 1);
        assert_eq!(plan.decisions[0].file.path.as_str(), "scripts/mine.lua");
        // The voice isn't part of this pack, so its files aren't left over.
        assert_eq!(
            paths(plan.leftovers.iter().map(|file| &file.path)),
            ["scripts/gone.lua"]
        );
        assert!(plan.leftovers[0].compiled.is_some());
        assert_eq!(plan.unchanged, 3);

        assert_eq!(plan.new_files().len(), 4);
        plan.decisions[0].replace = true;
        assert_eq!(plan.new_files().len(), 5);
    }

    #[test]
    fn packs_come_before_the_radio_and_later_packs_before_earlier_ones() {
        let script = |text| [("A/a.lua", text), ("A/a.luac", text)];
        let card = card(&script("old"));
        let mut known = Known::default();
        known.add(&pack(&script("old")));
        let packs = vec![pack(&script("new")), pack(&[("a/A.LUA", "newest")])];
        let plan = Plan::new(card.path(), packs, &known, no_steps()).unwrap();
        assert_eq!(new_paths(&plan.replaced), ["A/a.lua", "A/a.luac"]);
        // The pack has its own compiled copy, so that one stays.
        assert_eq!(
            (plan.replaced[0].bytes, &plan.replaced[0].compiled),
            (6, &None)
        );
    }

    #[test]
    fn a_new_voice_leaves_the_other_languages_alone() {
        let files = [("SOUNDS/en/a.wav", "old"), ("SOUNDS/en/b.wav", "old")];
        let german = ("SOUNDS/de/b.wav", "old");
        let card = card(&[files[0], files[1], german, ("SOUNDS/en/my.wav", "own")]);
        let mut known = Known::default();
        known.add(&pack(&[files[0], files[1], german]));
        let new = pack(&[("SOUNDS/en/a.wav", "new")]);
        let plan = Plan::new(card.path(), vec![new], &known, no_steps()).unwrap();
        assert_eq!(new_paths(&plan.replaced), ["SOUNDS/en/a.wav"]);
        assert_eq!(
            paths(plan.leftovers.iter().map(|file| &file.path)),
            ["SOUNDS/en/b.wav"]
        );
    }

    #[test]
    fn stops_at_folders_in_the_way_and_when_cancelled() {
        let card = card(&[("SCRIPTS/a.lua/x", ""), ("SOUNDS", "a file")]);
        let plan = |files: &[(&str, &str)]| {
            Plan::new(
                card.path(),
                vec![pack(files)],
                &Known::default(),
                no_steps(),
            )
        };
        for path in ["SCRIPTS/A.lua", "SOUNDS/en/a.wav"] {
            assert!(
                matches!(plan(&[(path, "")]), Err(Error::InTheWay(_))),
                "{path}"
            );
        }
        let packs = vec![Pack::read(zip(&[("a", "")])).unwrap()];
        let mut stop = |_| ControlFlow::Break(());
        let cancelled = Plan::new(card.path(), packs, &Known::default(), &mut stop);
        assert!(matches!(cancelled, Err(Error::Cancelled)));
    }
}
