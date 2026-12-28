// SPDX-License-Identifier: GPL-3.0-or-later

/// What can go wrong between the computer and a radio in DFU mode.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("cancelled")]
    Cancelled,
    #[error("the radio was unplugged or switched off")]
    Gone,
    #[error("the radio doesn't answer")]
    NoAnswer,
    /// It restarted for the second half of its firmware, and can't be found.
    #[error("the radio didn't come back after it restarted")]
    DidNotReturn,
    /// Linux needs a rule for it: [`LINUX_RULE`](crate::LINUX_RULE).
    #[error("this computer doesn't allow access to the radio")]
    NoPermission,
    /// Windows needs the WinUSB driver for it.
    #[error("this computer has no driver for the radio in DFU mode")]
    NoDriver,
    #[error("another program is using the radio")]
    InUse,
    /// The processor refuses to read and write until everything is erased. This
    /// library never does that.
    #[error("the radio's memory is locked")]
    Locked,
    #[error("more than one device is in DFU mode. Unplug all but the radio")]
    SeveralDevices,
    /// Something is in DFU mode, but it doesn't have the memory of a radio.
    #[error("the device in DFU mode isn't a radio that TX Workshop knows")]
    NotARadio,
    /// EdgeTX's own DFU mode reaches only half of the memory.
    #[error("the radio's DFU mode has to be started again")]
    NeedsNewStart,
    /// Neither its bootloader nor the person says which radio it is.
    #[error("it isn't known which radio this is")]
    UnknownRadio,
    /// The radio that it is said to be has another processor.
    #[error("this can't be a {0}, because it has another processor")]
    OtherProcessor(&'static str),
    #[error("the firmware is for the {firmware}, and this is a {radio}")]
    OtherRadio {
        firmware: &'static str,
        radio: &'static str,
    },
    /// There is nothing to go back to later.
    #[error("the radio has no complete firmware that could be written back")]
    NoFirmware,
    /// This needs EdgeTX's own bootloader. Writing works without it, and what the
    /// radio has now is lost then.
    #[error(
        "this radio's firmware can't be copied, because its bootloader isn't EdgeTX's or is damaged"
    )]
    CannotCopy,
    #[error("the radio doesn't let its memory be read")]
    CannotRead,
    #[error("the radio doesn't let its memory be written")]
    CannotWrite,
    /// What it answered to a request, in the words of the DFU standard.
    #[error("the radio reported a problem: {0}")]
    Refused(&'static str),
    /// Reading it back gave something else.
    #[error("the radio has something else at {0:#010x} than what was written")]
    Differs(u32),
    #[error("{0}")]
    Usb(String),
    /// A radio's UF2 drive can be full when its firmware is damaged. DFU still
    /// works then.
    #[error("the radio's drive has no room for the firmware")]
    DriveFull,
    #[error("{0}")]
    File(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why writing stopped.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{error}")]
pub struct WriteError {
    #[source]
    pub error: Error,
    /// Whether the radio's memory had already changed. If so, the radio needs to
    /// be written again before it works. The processor's DFU mode is still there.
    pub is_changed: bool,
}
