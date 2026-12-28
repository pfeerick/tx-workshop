// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use tx_workshop_archive::{Archive, BadArchive, CardPath, Limits, NewFile};
use tx_workshop_model::{Card, is_blank};

use crate::checklists::{beside, from_zip, name_by_file, name_by_model, safe_path};
use crate::contents::{Contents, Files, are_same, number_models, path_in, put, rename_pictures};
use crate::error::{AtPath, Error, Result};
use crate::work_folder::WorkFolder;

/// What the name of such a file ends in, after the dot.
pub const EXTENSION: &str = "etx";

const MEGABYTE: u64 = 1024 * 1024;
/// Far above what a card can have in models and small pictures.
const LIMITS: Limits = Limits {
    files: 2_000,
    file: 16 * MEGABYTE,
    total: 64 * MEGABYTE,
};
/// A radio's own files have less than a fifth of these. More could be made to take
/// minutes to read.
const LARGEST_SETTINGS: u64 = MEGABYTE / 8;
const LARGEST_YML: u64 = MEGABYTE / 2;
const ALL_YML: u64 = 8 * MEGABYTE;

/// The folders of an `.etx` file.
const FOLDERS: [&str; 3] = ["RADIO", "MODELS", "IMAGES"];
pub(crate) const SETTINGS: &str = "radio/radio.yml";

/// The most bytes that a file can have to go into an `.etx` file.
pub(crate) fn limit(path: &Path) -> u64 {
    let name = path.file_name().unwrap_or_default();
    match is_yml(&name.to_string_lossy()) {
        _ if name.eq_ignore_ascii_case("radio.yml") => LARGEST_SETTINGS,
        true => LARGEST_YML,
        false => LIMITS.file,
    }
}

fn is_yml(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".yml")
}

/// An open `.etx` file, or one that isn't saved yet.
///
/// A copy has the same working folder. Take one to save it in the background,
/// and keep that one if saving works.
#[derive(Clone, Debug)]
pub struct EtxFile {
    path: Option<PathBuf>,
    /// The bytes of the file when it was last read or written.
    on_disk: Arc<[u8]>,
    /// What those bytes have in them.
    saved: Arc<Files>,
    /// The files in the working folder that belong to no model, but stay in the
    /// file.
    others: Arc<[CardPath]>,
    left_out: Vec<String>,
    renamed_pictures: Vec<(String, String)>,
    card: Card,
    folder: Arc<WorkFolder>,
}

/// What happened to the file since it was last read or written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState {
    Same,
    /// Another program changed it.
    Changed,
    /// It was moved or deleted, or its disk isn't there.
    Gone,
}

impl EtxFile {
    /// Opens a file. `work` is a folder of the app for the working folders of
    /// these files and nothing else.
    pub fn open(path: impl Into<PathBuf>, work: &Path) -> Result<EtxFile> {
        let path = path.into();
        let bytes: Arc<[u8]> = read_file(&path)?.into();
        let archive = read_zip(&path, bytes.clone())?;
        let mut files = Vec::new();
        let mut left_out = Vec::new();
        let mut renamed_pictures = HashMap::new();
        for file in archive.files() {
            let contents = archive.contents(file).map_err(unusable(&path))?;
            let new_path = usual_path(&file.path);
            let name_in_card = new_path.names().last().unwrap_or_default();
            if is_blank(&contents) && is_model(&new_path) {
                left_out.push(name_in_card.to_owned());
                continue;
            }
            // Companion writes these for models without a checklist.
            if is_blank(&contents) && from_zip(&file.name).is_some() {
                continue;
            }
            let has_new_name = file.name != file.path.as_str();
            if has_new_name && let Some(picture) = picture_name(&file.name) {
                renamed_pictures.insert(picture.to_owned(), name_in_card.to_owned());
            }
            files.push(NewFile {
                path: new_path,
                name: has_new_name.then(|| file.name.clone()),
                contents,
                changed: file.changed.unwrap_or_else(SystemTime::now),
            });
        }
        number_models(&mut files);
        if !renamed_pictures.is_empty() {
            let bad = |name| BadArchive(format!("it has two pictures named {name}"));
            rename_pictures(&mut files, &renamed_pictures)
                .map_err(bad)
                .map_err(unusable(&path))?;
        }
        let mut file = EtxFile::unpack(files, Some((path, bytes)), left_out, work)?;
        file.renamed_pictures = renamed_pictures.into_iter().collect();
        file.renamed_pictures.sort();
        Ok(file)
    }

    /// Makes one from a card, with its models, settings and labels, and the
    /// checklists and pictures of the models. It isn't saved yet, and doesn't
    /// belong to the card any more. `work` is as for [`open`](EtxFile::open).
    pub fn of_card(card: &Card, work: &Path) -> Result<EtxFile> {
        let contents = Contents::of_card(card)?;
        let files = contents.files.into_values().collect();
        EtxFile::unpack(files, None, contents.left_out, work)
    }

    /// Puts files into a new working folder. `on_disk` is the file that they come
    /// from.
    fn unpack(
        files: Vec<NewFile>,
        on_disk: Option<(PathBuf, Arc<[u8]>)>,
        left_out: Vec<String>,
        work: &Path,
    ) -> Result<EtxFile> {
        let folder = WorkFolder::new(work)?;
        for name in FOLDERS {
            let path = folder.card().join(name);
            fs::create_dir_all(&path).at(path)?;
        }
        for file in &files {
            put(&folder.card(), file)?;
        }
        let card = Card::open(folder.card())?;
        // In case someone made the file from a working folder.
        card.set_checklists_by_file(false)?;
        let mut contents =
            Contents::of_new_folder(&card, &files).map_err(|error| match (error, &on_disk) {
                (Error::NoSettings(_), Some((path, _))) => Error::NoSettings(path.clone()),
                (error, _) => error,
            })?;
        let mut others: Vec<_> = files.into_iter().map(|file| file.path).collect();
        others.retain(|path| {
            let is_there = card.folder().join(path.as_str()).exists();
            is_there && !contents.places.contains(&path.key())
        });
        name_by_file(&card, &contents.models, &mut others)?;
        contents.add_others(&card, &others)?;
        let is_saved = on_disk.is_some();
        let (path, on_disk) = on_disk.unzip();
        Ok(EtxFile {
            path,
            on_disk: on_disk.unwrap_or_default(),
            saved: Arc::new(if is_saved {
                contents.files
            } else {
                Files::new()
            }),
            others: others.into(),
            left_out,
            renamed_pictures: Vec::new(),
            card,
            folder: Arc::new(folder),
        })
    }

    /// Where the file is. `None` until it is saved for the first time.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The working folder. Changes to it are in the file only after
    /// [`save`](EtxFile::save).
    ///
    /// Each checklist there is named after the file of its model, such as
    /// `MODELS/model1.txt`. The file has the models, their checklists, the pictures
    /// that they name, and what it had before that belongs to no model. Anything
    /// else that is put into the folder isn't saved.
    pub fn card(&self) -> &Card {
        &self.card
    }

    /// The models that were left out because their files have nothing in them. A radio leaves
    /// such a file behind if it loses power, and other programs refuse all of an
    /// `.etx` file with one.
    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// The old and new names of pictures that got another name, because the file has
    /// two with names that differ only in capitals. A card can't have both. The
    /// models have the new names too.
    pub fn renamed_pictures(&self) -> &[(String, String)] {
        &self.renamed_pictures
    }

    /// The names of pictures that models have, but this file doesn't. That is
    /// normal, because most versions of Companion leave them out. They may still be
    /// on the radio's card.
    pub fn missing_pictures(&self) -> Result<Vec<String>> {
        let contents = Contents::of_folder(&self.card, &self.others)?;
        Ok(contents.missing_pictures.into_iter().collect())
    }

    /// Names the checklists in a copy of the working folder as in the file, for a
    /// simulated radio to find the right ones.
    pub fn name_checklists_for_radio(&self, copy: &Path) -> Result<()> {
        let card = Card::open(copy)?;
        name_by_model(&card, &Contents::of_folder(&card, &[])?.models)
    }

    /// Whether [`save`](EtxFile::save) has anything to write. Reads the whole
    /// working folder.
    pub fn has_changes(&self) -> Result<bool> {
        self.folder.touch();
        let contents = Contents::of_folder(&self.card, &self.others)?;
        Ok(self.path.is_none() || !are_same(&contents.files, &self.saved))
    }

    /// Looks whether another program changed the file.
    pub fn check_disk(&self) -> Result<DiskState> {
        let Some(path) = &self.path else {
            return Ok(DiskState::Gone);
        };
        let metadata = match fs::metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(DiskState::Gone),
            metadata => metadata.at(path)?,
        };
        let is_same = metadata.len() == self.on_disk.len() as u64
            && fs::read(path).at(path)? == *self.on_disk;
        Ok(match is_same {
            true => DiskState::Same,
            false => DiskState::Changed,
        })
    }

    /// Writes the file with what is in the working folder now. Until all of it is
    /// written, the old file stays as it is.
    pub fn save(&mut self) -> Result<()> {
        let path = self.path.clone().ok_or(Error::NoName)?;
        let state = self.check_disk()?;
        if state == DiskState::Changed {
            return Err(Error::ChangedOnDisk(path));
        }
        let contents = Contents::of_folder(&self.card, &self.others)?;
        if state == DiskState::Same && are_same(&contents.files, &self.saved) {
            return Ok(());
        }
        let is_unchanged = |file: &EtxFile| match file.check_disk()? {
            DiskState::Changed => Err(Error::ChangedOnDisk(path.clone())),
            _ => Ok(()),
        };
        self.write(path.clone(), contents, is_unchanged)
    }

    /// Writes everything to another file, which this one then belongs to.
    /// Replaces a file that is already there, so ask first.
    pub fn save_as(&mut self, path: impl Into<PathBuf>) -> Result<()> {
        let contents = Contents::of_folder(&self.card, &self.others)?;
        self.write(path.into(), contents, |_| Ok(()))
    }

    /// `check` is asked at the last moment.
    fn write(
        &mut self,
        path: PathBuf,
        contents: Contents,
        check: impl FnOnce(&EtxFile) -> Result<()>,
    ) -> Result<()> {
        self.folder.touch();
        let files = &contents.files;
        let bytes: Arc<[u8]> = Archive::write(files.values())
            .map_err(unusable(&path))?
            .into();
        // Better no new file than one that nothing can open.
        let written = read_zip(&path, bytes.clone())?;
        let is_same = written.files().len() == files.len()
            && (written.files().iter().zip(files.values())).all(|(written_file, file)| {
                let contents = written.contents(written_file);
                written_file.name == file.name_in_zip()
                    && contents.is_ok_and(|now| now == file.contents)
            });
        if !is_same {
            return Err(Error::NotAsWritten(path));
        }
        replace(&path, &bytes, || check(self))?;
        self.path = Some(path);
        self.on_disk = bytes;
        self.saved = Arc::new(contents.files);
        Ok(())
    }
}

fn unusable(path: &Path) -> impl Fn(BadArchive) -> Error {
    move |problem| Error::Unusable {
        path: path.to_owned(),
        problem: problem.0,
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    let metadata = fs::metadata(path).at(path)?;
    if !metadata.is_file() {
        return Err(Error::NotAFile(path.to_owned()));
    }
    let mut bytes = Vec::new();
    let file = File::open(path).at(path)?;
    // It could grow while this reads it.
    let mut file = file.take(LIMITS.total + 1);
    if metadata.len() <= LIMITS.total {
        file.read_to_end(&mut bytes).at(path)?;
    }
    match bytes.len() as u64 > LIMITS.total || metadata.len() > LIMITS.total {
        true => Err(Error::TooLarge(path.to_owned())),
        false => Ok(bytes),
    }
}

/// Looks through a zip that says to be an `.etx` file.
fn read_zip(path: &Path, bytes: Arc<[u8]>) -> Result<Archive> {
    let archive = Archive::read_with_names(bytes, &LIMITS, other_name).map_err(unusable(path))?;
    let files = archive.files();
    let has = |test: &dyn Fn(&str) -> bool| files.iter().any(|file| test(&file.path.key()));
    if !has(&|key| key == SETTINGS) {
        let is_old = |key: &str| {
            (key.starts_with("radio/") || key.starts_with("models/")) && key.ends_with(".bin")
        };
        return Err(match has(&is_old) {
            true => Error::TooOld(path.to_owned()),
            false => Error::NoSettings(path.to_owned()),
        });
    }
    let bad = |problem| Err(unusable(path)(BadArchive(problem)));
    let mut all_yml = 0;
    for file in files {
        if FOLDERS
            .iter()
            .any(|name| name.eq_ignore_ascii_case(file.path.as_str()))
        {
            return bad(format!("{} should be a folder", file.path));
        }
        if is_yml(file.path.as_str()) {
            all_yml += file.size;
        }
        if file.size > limit(Path::new(file.path.as_str())) || all_yml > ALL_YML {
            return bad(format!("{} is too large", file.path));
        }
    }
    Ok(archive)
}

/// The path with capital and small letters as on a radio's card, for file systems
/// that tell them apart.
fn usual_path(path: &CardPath) -> CardPath {
    let usual = || {
        let (folder, name) = path.as_str().split_once('/')?;
        let folder = FOLDERS
            .iter()
            .find(|usual| usual.eq_ignore_ascii_case(folder))?;
        let small = name.to_ascii_lowercase();
        let is_radios_own = match *folder {
            "RADIO" => small == "radio.yml",
            "MODELS" => small == "labels.yml" || small.starts_with("model") && is_yml(&small),
            _ => false,
        };
        let name = if is_radios_own { &small } else { name };
        CardPath::parse(&format!("{folder}/{name}"))
    };
    usual().unwrap_or_else(|| path.clone())
}

/// The name of a picture from its whole name in a zip. `None` for other files.
fn picture_name(name: &str) -> Option<&str> {
    let (folder, name) = name.split_once('/')?;
    (folder.eq_ignore_ascii_case("IMAGES") && !name.contains('/')).then_some(name)
}

/// The place for a file that can't have its own name, because a card can't store
/// that, or because another file has it with other capitals.
fn other_name(name: &str, is_free: &dyn Fn(&CardPath) -> bool) -> Option<CardPath> {
    let Some(path) = CardPath::parse(name) else {
        return safe_path(from_zip(name)?, is_free);
    };
    if let Some(picture) = picture_name(name) {
        let mut names = pictures_beside(picture);
        return names.find_map(|name| path_in("IMAGES", &name).filter(is_free));
    }
    // Nothing tells which of two models or settings is the right one.
    if is_yml(name) {
        return None;
    }
    let mut paths = beside(path.as_str()).map_while(|name| CardPath::parse(&name));
    paths.find(is_free)
}

/// Other names like that of a picture, that a radio's models have room for.
fn pictures_beside(name: &str) -> impl Iterator<Item = String> {
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, "bmp"));
    (2..1000).filter_map(move |number| {
        let ending = format!("-{number}.{ending}");
        let room = 14_usize.checked_sub(ending.len())?;
        let stem = stem.chars().filter(char::is_ascii).take(room);
        Some(stem.collect::<String>() + &ending)
    })
}

/// Whether a file from [`usual_path`] is a model for the radio.
pub(crate) fn is_model(path: &CardPath) -> bool {
    let number = path.as_str().strip_prefix("MODELS/model");
    let number = number.and_then(|rest| rest.strip_suffix(".yml"));
    number.is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Puts a file in the place of another in one step, or where there was none.
fn replace(path: &Path, bytes: &[u8], check: impl FnOnce() -> Result<()>) -> Result<()> {
    // Follows a link rather than replacing it.
    let target = match fs::canonicalize(path) {
        Err(e) if e.kind() == ErrorKind::NotFound && !path.is_symlink() => path.to_owned(),
        target => target.at(path)?,
    };
    let old = fs::metadata(&target).ok();
    if let Some(old) = &old {
        if !old.is_file() {
            return Err(Error::NotAFile(path.to_owned()));
        }
        if old.permissions().readonly() {
            let source = io::Error::new(ErrorKind::PermissionDenied, "the file is read-only");
            return Err(source).at(path);
        }
    }
    let folder = match target.parent() {
        Some(folder) if folder != Path::new("") => folder,
        _ => Path::new("."),
    };
    let mut builder = tempfile::Builder::new();
    builder.prefix(".tx-workshop-").suffix(".tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Like any new file, and not only for this person.
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut new = builder.tempfile_in(folder).at(folder)?;
    new.write_all(bytes).at(path)?;
    if let Some(old) = old {
        // Not every file system has any.
        let _ = new.as_file().set_permissions(old.permissions());
    }
    new.as_file().sync_all().at(path)?;
    if fs::read(new.path()).at(path)? != bytes {
        return Err(Error::NotAsWritten(path.to_owned()));
    }
    check()?;
    new.persist(&target).map_err(|e| e.error).at(path)?;
    Ok(())
}
