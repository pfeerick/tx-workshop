// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::Range;
use std::sync::Arc;

use crate::connection::{Connection, Half, OnProgress, Timing, quietly};
use crate::error::{Error, Result, WriteError};
use crate::file::FirmwareFile;
use crate::firmware::{Firmware, MESSAGE_PLACE, STAY_IN_DFU, external_length, first_name};
use crate::names::{NAME_IS_WITHIN, Name};
use crate::radio::{EXTERNAL, INTERNAL, Processor, Radio};
use crate::usb::{Bus, Usb};

/// A radio in DFU mode. Other programs can't use it until this is dropped.
///
/// The radio stays in DFU mode until it is unplugged.
pub struct ConnectedRadio {
    connection: Connection,
    name: Option<Name>,
    radio: Option<&'static Radio>,
    /// What an STM32H7 radio had behind its bootloader before that was erased.
    rest_of_block: Option<Vec<u8>>,
}

impl ConnectedRadio {
    /// Connects to the only device in DFU mode, and reads which radio it is. This
    /// changes nothing in it. `None` if there is no device.
    pub fn find() -> Result<Option<ConnectedRadio>> {
        ConnectedRadio::find_on(Arc::new(Usb::new()), false)
    }

    /// Like [`find`](Self::find), but reads nothing before it writes, not even the
    /// radio's name, and erases all memory for firmware. Only for a radio whose
    /// firmware was damaged while it was written, if `find`, [`read`](Self::read) or
    /// [`write`](Self::write) then fails each time: some memory can't be read any more
    /// after that until it is erased. Start the radio's DFU mode again before this.
    pub fn find_to_repair() -> Result<Option<ConnectedRadio>> {
        ConnectedRadio::find_on(Arc::new(Usb::new()), true)
    }

    pub(crate) fn find_on(
        bus: Arc<dyn Bus>,
        writes_blindly: bool,
    ) -> Result<Option<ConnectedRadio>> {
        let mut devices = bus.devices()?;
        let Some(device) = devices.pop() else {
            return Ok(None);
        };
        if !devices.is_empty() {
            return Err(Error::SeveralDevices);
        }
        let mut connection = Connection::open(bus, device)?;
        if connection.half() != Half::Internal {
            return Err(Error::NeedsNewStart);
        }
        if writes_blindly {
            connection.write_blindly();
        }
        let start = INTERNAL..INTERNAL + NAME_IS_WITHIN as u32;
        let start = match writes_blindly {
            true => None,
            false => connection.read_sound(start)?,
        };
        let name = start.and_then(|start| first_name(&start));
        let radio = (name.as_ref())
            .and_then(|name| Radio::for_board(&name.board))
            .filter(|radio| radio.fits(connection.memory()));
        Ok(Some(ConnectedRadio {
            connection,
            name,
            radio,
            rest_of_block: None,
        }))
    }

    /// What its bootloader says. `None` if it has other firmware or none, or if it
    /// isn't a radio at all. Flight controllers look the same in DFU mode.
    pub fn name(&self) -> Option<&Name> {
        self.name.as_ref()
    }

    /// Which radio it is, from its name or from [`say_which`](Self::say_which).
    pub fn radio(&self) -> Option<&'static Radio> {
        self.radio
    }

    /// The person says which radio it is. Ask this if the radio doesn't say it, or
    /// if it has firmware for another radio by mistake, and let the person confirm
    /// it: a wrong answer leads to the wrong firmware.
    pub fn say_which(&mut self, radio: &'static Radio) -> Result<()> {
        if !radio.fits(self.connection.memory()) {
            return Err(Error::OtherProcessor(radio.board));
        }
        self.radio = Some(radio);
        Ok(())
    }

    /// Reads the radio's bootloader and firmware. [`Backups`](crate::Backups) keeps
    /// them.
    ///
    /// For an STM32H7 radio, this restarts the radio. It needs its bootloader for
    /// that, and its DFU mode has to be started again afterwards.
    pub fn read(&mut self, progress: OnProgress) -> Result<FirmwareFile> {
        self.connection.start_timing();
        let result = self.read_all(progress);
        self.connection.end_stage();
        result
    }

    /// How long the stages of the last [`read`](Self::read) or
    /// [`write`](Self::write) took. It is also there if that failed.
    pub fn timings(&self) -> &[Timing] {
        self.connection.timings()
    }

    fn read_all(&mut self, progress: OnProgress) -> Result<FirmwareFile> {
        let radio = self.radio.ok_or(Error::UnknownRadio)?;
        if self.connection.half() != Half::Internal {
            return Err(Error::NeedsNewStart);
        }
        // What an unfinished change left there is nothing to go back to.
        if self.connection.is_changed {
            return Err(Error::NoFirmware);
        }
        if radio.processor != Processor::H7 {
            let whole = INTERNAL..radio.firmware().end;
            let bytes = self.connection.read(whole, progress)?;
            return Ok(FirmwareFile::from_radio(INTERNAL, bytes));
        }
        // Only EdgeTX's bootloader knows the message, and without that the other
        // half can't be reached.
        let name = self.name.as_ref();
        if name.is_none_or(|name| name.board != radio.board) {
            return Err(Error::CannotCopy);
        }
        let bootloader = self.connection.read(radio.bootloader(), progress)?;
        let place = MESSAGE_PLACE;
        (self.connection).go_to_other_half(STAY_IN_DFU, place, INTERNAL, progress)?;
        let program = self.read_external(progress);
        // The radio shows that it is well again.
        let started = self.connection.start(EXTERNAL);
        let program = program?;
        started?;
        let firmware = Firmware::uf2(radio, &bootloader, &program);
        Ok(firmware.map_err(|_| Error::NoFirmware)?.file().clone())
    }

    fn read_external(&mut self, progress: OnProgress) -> Result<Vec<u8>> {
        let quietly = &mut quietly;
        let start = self.connection.read(EXTERNAL..EXTERNAL + 16, quietly)?;
        let length = external_length(&start).ok_or(Error::NoFirmware)?;
        let end = EXTERNAL + length.next_multiple_of(256) as u32;
        self.connection.read(EXTERNAL..end, progress)
    }

    /// Writes firmware and checks it. This keeps no copy of what was there, so offer
    /// [`read`](Self::read) first.
    ///
    /// If this fails after the radio was changed, start its DFU mode and write
    /// again. Remember until that worked that this radio isn't complete, also when
    /// the app is closed: which one it is for [`say_which`](Self::say_which),
    /// because its name can be gone, and not to keep a copy of what is there.
    ///
    /// An STM32H7 radio restarts by itself in the end. Others have to be unplugged
    /// and switched on.
    pub fn write(&mut self, firmware: &Firmware, progress: OnProgress) -> Result<(), WriteError> {
        self.connection.start_timing();
        let result = self.write_all(firmware, progress);
        self.connection.end_stage();
        match result {
            Ok(()) => {
                // All of it is there and was checked.
                self.connection.is_changed = false;
                Ok(())
            }
            Err(error) => Err(WriteError {
                error,
                is_changed: self.connection.is_changed,
            }),
        }
    }

    /// The bootloader of an STM32H7 radio fills only half of the block that is erased
    /// for it. EdgeTX has nothing in the other half. If somebody else has, it goes
    /// back to its place.
    fn with_rest_of_block(&mut self, bootloader: &[u8], radio: &Radio) -> Result<Vec<u8>> {
        let place = radio.bootloader();
        let block = self.connection.memory().to_erase(&place);
        let end = block.and_then(|blocks| Some(blocks.last()?.end));
        if let Some(end) = end
            && self.rest_of_block.is_none()
            && !self.connection.writes_blindly()
        {
            self.rest_of_block = self.connection.read_sound(place.end..end)?;
        }
        let rest = self.rest_of_block.as_deref().unwrap_or_default();
        let is_empty = rest.iter().all(|byte| *byte == 0xff);
        Ok([bootloader, if is_empty { &[] } else { rest }].concat())
    }

    fn write_all(&mut self, firmware: &Firmware, progress: OnProgress) -> Result<()> {
        let radio = self.radio.ok_or(Error::UnknownRadio)?;
        if firmware.radio() != radio {
            return Err(Error::OtherRadio {
                firmware: firmware.radio().board,
                radio: radio.board,
            });
        }
        if self.connection.half() != Half::Internal {
            return Err(Error::NeedsNewStart);
        }
        let internal = firmware.internal();
        let Some(external) = firmware.external() else {
            let Range { start, end } = radio.firmware();
            return (self.connection).write(INTERNAL, internal, Some(start), end, progress);
        };
        let internal = self.with_rest_of_block(internal, radio)?;
        let end = INTERNAL + internal.len() as u32;
        (self.connection).write(INTERNAL, &internal, None, end, progress)?;
        let place = firmware.message_place();
        (self.connection).go_to_other_half(STAY_IN_DFU, place, INTERNAL, progress)?;
        let (start, end) = (Some(EXTERNAL), EXTERNAL + external.len() as u32);
        (self.connection).write(EXTERNAL, external, start, end, progress)?;
        // Everything is written and checked. If this fails, unplugging does it.
        let _ = self.connection.start(EXTERNAL);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
