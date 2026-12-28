// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use crate::connection::{Connection, Half, OnProgress, quietly};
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
}

impl ConnectedRadio {
    /// Connects to the only device in DFU mode, and reads which radio it is. This
    /// changes nothing in it. `None` if there is no device.
    pub fn find() -> Result<Option<ConnectedRadio>> {
        ConnectedRadio::find_on(Arc::new(Usb))
    }

    pub(crate) fn find_on(bus: Arc<dyn Bus>) -> Result<Option<ConnectedRadio>> {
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
        let start = INTERNAL..INTERNAL + NAME_IS_WITHIN as u32;
        let start = connection.read(start, &mut quietly)?;
        let name = first_name(&start);
        let radio = (name.as_ref())
            .and_then(|name| Radio::for_board(&name.board))
            .filter(|radio| radio.fits(connection.memory()));
        Ok(Some(ConnectedRadio {
            connection,
            name,
            radio,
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

    /// Reads all that writing firmware could change. [`Backups`](crate::Backups)
    /// keeps it.
    ///
    /// For an STM32H7 radio, this restarts the radio. It needs its bootloader for
    /// that, and its DFU mode has to be started again afterwards.
    pub fn read(&mut self, progress: OnProgress) -> Result<FirmwareFile> {
        let radio = self.radio.ok_or(Error::UnknownRadio)?;
        if self.connection.half() != Half::Internal {
            return Err(Error::NeedsNewStart);
        }
        if radio.processor != Processor::H7 {
            let whole = INTERNAL..radio.firmware().end;
            let bytes = self.connection.read(whole, progress)?;
            return Ok(FirmwareFile::from_radio(INTERNAL, bytes));
        }
        // Another program there wouldn't know the message.
        if self
            .name
            .as_ref()
            .is_none_or(|name| name.board != radio.board)
        {
            return Err(Error::NoFirmware);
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

    /// Writes firmware and checks it. If this fails after the radio was changed,
    /// start its DFU mode and write again. Its name can be gone then, so remember
    /// which radio it was for [`say_which`](Self::say_which).
    ///
    /// An STM32H7 radio restarts by itself in the end. Others have to be unplugged
    /// and switched on.
    pub fn write(&mut self, firmware: &Firmware, progress: OnProgress) -> Result<(), WriteError> {
        let result = self.write_all(firmware, progress);
        result.map_err(|error| WriteError {
            error,
            is_changed: self.connection.is_changed,
        })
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
        self.connection
            .write(INTERNAL, firmware.internal(), progress)?;
        let Some(external) = firmware.external() else {
            return Ok(());
        };
        let place = firmware.message_place();
        (self.connection).go_to_other_half(STAY_IN_DFU, place, INTERNAL, progress)?;
        self.connection.write(EXTERNAL, external, progress)?;
        // Everything is written and checked. If this fails, unplugging does it.
        let _ = self.connection.start(EXTERNAL);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
