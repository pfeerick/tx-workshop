// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use tx_workshop_archive::{Archive, ArchiveFile, Limits};

use crate::error::Result;
use crate::lookup::Contents;

/// Far above what a real pack has.
const LIMITS: Limits = Limits {
    files: 20_000,
    file: 64 * 1024 * 1024,
    total: 1024 * 1024 * 1024,
};

/// The file at the top of a card with the version of its contents. Only people
/// and programs read it. The radio doesn't.
pub(crate) const VERSION_FILE: &str = "edgetx.sdcard.version";

/// A zip with files to put at the top of a card. A copy shares its memory.
#[derive(Clone, Debug)]
pub struct Pack(Archive);

/// One file of a pack. A radio compares its date with that of a script's
/// compiled copy.
pub type PackFile = ArchiveFile;

impl From<&PackFile> for Contents {
    fn from(file: &PackFile) -> Contents {
        Contents {
            size: file.size,
            crc: file.crc,
        }
    }
}

impl Pack {
    /// Looks through a zip. Refuses all of it if any name could lead out of the
    /// card or can't be stored on one.
    pub fn read(bytes: impl Into<Arc<[u8]>>) -> Result<Pack> {
        Ok(Pack(Archive::read(bytes, &LIMITS)?))
    }

    pub fn files(&self) -> &[PackFile] {
        self.0.files()
    }

    /// Unpacks one of [`files`](Self::files), and checks it.
    pub fn contents(&self, file: &PackFile) -> Result<Vec<u8>> {
        Ok(self.0.contents(file)?)
    }

    /// Unpacks everything once, to find out if the zip is damaged.
    pub fn check(&self) -> Result<()> {
        Ok(self.0.check()?)
    }

    /// The version that a card pack gives itself, such as `2.12.3`.
    pub fn version(&self) -> Option<String> {
        let file = (self.files().iter()).find(|file| file.path.key() == VERSION_FILE)?;
        version_in(&self.contents(file).ok()?)
    }
}

/// Reads the file with the version, on a card or in a pack.
pub(crate) fn version_in(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?.lines().next()?.trim();
    let is_sound = !text.is_empty() && text.len() <= 32 && !text.contains(char::is_control);
    is_sound.then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::test_files::zip;

    #[test]
    fn reads_a_pack_and_its_version() {
        let pack = Pack::read(zip(&[
            ("SCRIPTS/a.lua", "return 1"),
            ("edgetx.sdcard.version", "2.12.3\n"),
        ]))
        .unwrap();
        pack.check().unwrap();
        assert_eq!(pack.contents(&pack.files()[0]).unwrap(), b"return 1");
        assert_eq!(pack.version().as_deref(), Some("2.12.3"));
        assert!(matches!(
            Pack::read(b"<html>".to_vec()),
            Err(Error::BadPack(_))
        ));
    }
}
