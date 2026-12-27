// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::io::{Read, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use tx_workshop_download::{Request, fetch};

use crate::error::{AtPath, Error, Result};

/// Far above the 5 to 7 MB of a real module, to stop at if a server sends rubbish.
const LARGEST_MODULE: u64 = 100 * 1024 * 1024;

/// The place in which the app keeps the simulator module of one type of radio.
///
/// A new module first goes next to the one in use. Once it has started
/// properly, [`accept`](Self::accept) puts it in the other's place; if it
/// doesn't start, [`reject`](Self::reject) removes it.
pub struct ModuleStore {
    folder: PathBuf,
    name: String,
}

impl ModuleStore {
    /// The files' names start with `name`, so modules for several radios can
    /// share a folder.
    pub fn new(folder: impl Into<PathBuf>, name: impl Into<String>) -> Self {
        Self {
            folder: folder.into(),
            name: name.into(),
        }
    }

    fn accepted_path(&self) -> PathBuf {
        self.folder.join(format!("{}.wasm", self.name))
    }

    fn new_path(&self) -> PathBuf {
        self.folder.join(format!("{}-new.wasm", self.name))
    }

    /// Removes the module in use.
    pub fn remove(&self) -> Result<()> {
        let path = self.accepted_path();
        fs::remove_file(&path).at(path)
    }

    /// The module in use, if there is one.
    pub fn current(&self) -> Option<PathBuf> {
        Some(self.accepted_path()).filter(|path| path.is_file())
    }

    /// Downloads a module, and returns the path to try it from. Blocks until it
    /// is done.
    pub fn download(&self, address: &str) -> Result<PathBuf> {
        let request = Request {
            address,
            limit: LARGEST_MODULE,
            unless_tag: None,
        };
        let mut bytes = Vec::new();
        fetch(&request, &mut bytes, &mut |_| ControlFlow::Continue(()))
            .map_err(|error| Error::Download(error.to_string()))?;
        self.add(&bytes)
    }

    /// Copies a module that the person chose, and returns the path to try it
    /// from.
    pub fn import(&self, file: &Path) -> Result<PathBuf> {
        let mut bytes = Vec::new();
        fs::File::open(file)
            .and_then(|opened| opened.take(LARGEST_MODULE).read_to_end(&mut bytes))
            .at(file)?;
        self.add(&bytes)
    }

    fn add(&self, bytes: &[u8]) -> Result<PathBuf> {
        if !bytes.starts_with(b"\0asm") {
            return Err(Error::NotAModule("it isn't a WebAssembly file".into()));
        }
        fs::create_dir_all(&self.folder).at(&self.folder)?;
        let path = self.new_path();
        // Written under another name first, so that a half-written file is
        // never taken for a module.
        let mut file = tempfile::NamedTempFile::new_in(&self.folder).at(&self.folder)?;
        file.write_all(bytes).at(file.path())?;
        file.persist(&path).map_err(|error| error.error).at(&path)?;
        Ok(path)
    }

    /// Replaces the module in use with the new one. Call this once the new one
    /// has started properly.
    pub fn accept(&self) -> Result<PathBuf> {
        let path = self.accepted_path();
        fs::rename(self.new_path(), &path).at(&path)?;
        Ok(path)
    }

    /// Removes the new module, and keeps the one in use.
    pub fn reject(&self) -> Result<()> {
        let path = self.new_path();
        fs::remove_file(&path).at(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_old_module_until_the_new_one_is_accepted() {
        let folder = tempfile::tempdir().unwrap();
        let store = ModuleStore::new(folder.path().join("modules"), "simulator");
        assert_eq!(store.current(), None);

        let chosen = folder.path().join("chosen.wasm");
        for (content, accept) in [("\0asm one", true), ("\0asm two", false)] {
            fs::write(&chosen, content).unwrap();
            let new = store.import(&chosen).unwrap();
            assert_eq!(fs::read_to_string(new).unwrap(), content);
            if accept {
                store.accept().unwrap();
            } else {
                store.reject().unwrap();
            }
        }
        let current = store.current().unwrap();
        assert_eq!(fs::read_to_string(current).unwrap(), "\0asm one");

        store.remove().unwrap();
        assert_eq!(store.current(), None);
    }

    #[test]
    fn refuses_other_files() {
        let folder = tempfile::tempdir().unwrap();
        let chosen = folder.path().join("page.html");
        fs::write(&chosen, "<html>").unwrap();
        let store = ModuleStore::new(folder.path(), "simulator");
        assert!(matches!(store.import(&chosen), Err(Error::NotAModule(_))));
    }
}
