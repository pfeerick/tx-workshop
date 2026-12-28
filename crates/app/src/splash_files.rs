// SPDX-License-Identifier: GPL-3.0-or-later

//! The files of the window for the splash screen: firmware with one in it, and
//! pictures.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tx_workshop_firmware::{Firmware, FirmwareFile};
use tx_workshop_model::RadioType;
use tx_workshop_report::Picture as AnyPicture;
use tx_workshop_splash::{Conversion, Format, Original, Picture, read_picture, write_picture};

/// Whether this firmware has a splash screen that can be changed here.
pub fn has_splash(firmware: &Firmware) -> bool {
    let radio = RadioType::for_board(firmware.radio().board);
    let format = radio.and_then(Format::of);
    format.is_some_and(|format| read_picture(firmware.file(), format).is_ok())
}

/// The largest firmware has 16 MB, and is about twice that as a UF2 file.
const LARGEST: u64 = 64 << 20;

/// Firmware of a radio without colour. It stays as it was opened.
pub struct Opened {
    firmware: Firmware,
    pub radio: &'static RadioType,
    pub path: PathBuf,
}

impl Opened {
    /// Also gives the picture in it. An error is for the person.
    pub fn read(path: PathBuf) -> Result<(Opened, Picture), String> {
        let bytes = read_file(&path).map_err(|error| format!("it can't be read: {error}"))?;
        let file = FirmwareFile::open(bytes).map_err(|error| error.to_string())?;
        let firmware = Firmware::check(file).map_err(|error| error.to_string())?;
        Opened::new(firmware, path)
    }

    /// With firmware that the app has already. `path` is its file, or only a name
    /// if the person has no file of it.
    pub fn new(firmware: Firmware, path: PathBuf) -> Result<(Opened, Picture), String> {
        let board = firmware.radio().board;
        let radio = RadioType::for_board(board)
            .ok_or_else(|| format!("TX Workshop doesn't know the radio that it is for: {board}"))?;
        let format = Format::of(radio).ok_or_else(|| {
            format!(
                "it is for the {}, which has a colour screen. Only radios without colour have \
                 their splash screen in the firmware",
                radio.name
            )
        })?;
        let picture = read_picture(firmware.file(), format).map_err(|error| error.to_string())?;
        let opened = Opened {
            firmware,
            radio,
            path,
        };
        Ok((opened, picture))
    }

    pub fn version(&self) -> &str {
        self.firmware.version()
    }

    /// The ending of its files.
    pub fn ending(&self) -> &'static str {
        self.firmware.file().format().extension()
    }

    /// For the new firmware, or with another ending for the picture.
    pub fn new_name(&self, ending: &str) -> String {
        let name = self.path.file_stem().unwrap_or_default();
        format!("{}-picture.{ending}", name.to_string_lossy())
    }

    /// What to do for a new file with this picture.
    pub fn with_picture(&self, picture: &Picture, to: PathBuf) -> NewFirmware {
        NewFirmware {
            firmware: self.firmware.clone(),
            opened: self.path.clone(),
            picture: picture.clone(),
            to,
        }
    }
}

pub struct NewFirmware {
    firmware: Firmware,
    opened: PathBuf,
    picture: Picture,
    to: PathBuf,
}

impl NewFirmware {
    /// Writes the file. The one that was opened is never replaced.
    pub fn write(self) -> Result<PathBuf, String> {
        if is_same_file(&self.opened, &self.to) {
            return Err(
                "that is the file you opened, which stays as it is. Choose another name".into(),
            );
        }
        let mut file = self.firmware.file().clone();
        write_picture(&mut file, &self.picture).map_err(|error| error.to_string())?;
        let firmware = Firmware::check(file).map_err(|error| error.to_string())?;
        let found = read_picture(firmware.file(), self.picture.format());
        if firmware.radio() != self.firmware.radio() || found.as_ref() != Ok(&self.picture) {
            return Err("the picture can't be put in this firmware".into());
        }
        write_file(&self.to, firmware.file().to_bytes()).map_err(|error| error.to_string())?;
        Ok(self.to)
    }
}

/// A picture from a file, for a radio's screen.
pub enum Found {
    /// It already has the right size and shades.
    Fits(Picture),
    /// It has to be changed, for example like this.
    Other(Box<Original>, Conversion),
}

pub fn find_picture(path: &Path, format: Format) -> Result<Found, String> {
    let picture = AnyPicture::open(path).map_err(|error| error.to_string())?;
    let (width, height, rgba) = (picture.width(), picture.height(), picture.rgba());
    if let Some(picture) = Picture::from_rgba(format, width, height, rgba) {
        return Ok(Found::Fits(picture));
    }
    let original = Original::new(width, height, rgba).ok_or("there is nothing in it")?;
    let conversion = original.suggestion(format);
    Ok(Found::Other(Box::new(original), conversion))
}

pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    let data = fs::metadata(path)?;
    // Something else, such as a pipe, could take forever.
    if !data.is_file() {
        return Err(io::Error::other("it isn't a file"));
    }
    if data.len() > LARGEST {
        return Err(io::Error::other("it is too large for firmware"));
    }
    fs::read(path)
}

fn is_same_file(one: &Path, other: &Path) -> bool {
    match (one.canonicalize(), other.canonicalize()) {
        (Ok(one), Ok(other)) => one == other,
        _ => one == other,
    }
}

/// Leaves either all of the new file or what was there before.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    let mut builder = tempfile::Builder::new();
    // Others may read it, as for files from other programs.
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut file = builder.tempfile_in(folder.unwrap_or(Path::new(".")))?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    if fs::read(file.path())? != bytes {
        return Err(io::Error::other("what was written differs"));
    }
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Made-up firmware for the GX12, with the names and the marks where the
    /// specification has them. Its picture is white, with a black dot in the
    /// corner.
    pub fn made_up_firmware() -> Vec<u8> {
        made_up("gx12", 1)
    }

    fn made_up(board: &str, pictures: usize) -> Vec<u8> {
        let mut bytes: Vec<u8> = (0..150_000u32).map(|at| (at * 7 % 251) as u8).collect();
        let mut put = |at: usize, what: &[u8]| bytes[at..at + what.len()].copy_from_slice(what);
        let name = format!("edgetx-{board}-3.0.0 (0123abcd)\0");
        put(0x100, b"BOOT10");
        // The program comes after 32 KB, or 128 KB with more memory.
        for place in [0x1a0, 0x8190, 0x2_0190] {
            put(place, name.as_bytes());
        }
        let mut picture = b"SPS\0\x80\x40\x01".to_vec();
        picture.resize(6 + 1_024, 0);
        picture.extend(b"SPE\0");
        for index in 0..pictures {
            put(100_001 + index * 2_000, &picture);
        }
        let end = format!("FW\x1f\x1b: edgetx-{board}\x1eVERS\x1f\x1b: v3.0.0-rc1\x1e");
        put(149_800, end.as_bytes());
        bytes
    }

    #[test]
    fn makes_a_new_file() {
        let folder = crate::session::tests::own_folder();
        let path = folder.join("gx12-0123abc.bin");
        fs::write(&path, made_up_firmware()).unwrap();
        let (opened, mut picture) = Opened::read(path.clone()).unwrap();
        assert_eq!(opened.radio.short_name, "GX12");
        assert_eq!(opened.version(), "v3.0.0-rc1 (0123abcd)");
        assert_eq!(opened.new_name("bin"), "gx12-0123abc-picture.bin");
        assert_eq!((picture.dot(0, 0), picture.dot(1, 0)), (Some(1), Some(0)));

        picture.invert();
        let error = opened.with_picture(&picture, path.clone()).write();
        assert!(error.unwrap_err().contains("Choose another name"));
        let new = folder.join("new.bin");
        fs::write(&new, "older").unwrap();
        opened.with_picture(&picture, new.clone()).write().unwrap();
        assert_eq!(fs::read(&path).unwrap(), made_up_firmware());
        let bytes = fs::read(&new).unwrap();
        let place = 100_001 + 6..100_001 + 6 + 1_024;
        for (at, (new, old)) in bytes.iter().zip(made_up_firmware()).enumerate() {
            let is_picture = place.contains(&at);
            assert_eq!(*new, if is_picture { !old } else { old }, "{at}");
        }
        assert_eq!(Opened::read(new).unwrap().1, picture);
        // Nothing is left of the work.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn says_what_is_wrong_with_a_file() {
        let folder = crate::session::tests::own_folder();
        let path = folder.join("some.bin");
        let error = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            Opened::read(path.clone()).err().unwrap()
        };
        assert!(error(&made_up("t15", 1)).contains("colour screen"));
        assert!(error(&made_up("gx12", 2)).contains("more than one splash screen"));
        assert!(error(&made_up("gx12", 0)).contains("splash screen is missing"));
        assert!(error(b"text").len() > 10);
        assert!(Opened::read(folder.clone()).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
