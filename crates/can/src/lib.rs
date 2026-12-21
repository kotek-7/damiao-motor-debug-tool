//! CAN bus frames independent of an operating system or transport.
pub use embedded_can::{ExtendedId, Id, StandardId};
use std::{error::Error, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Classic,
    Remote,
    Fd { brs: bool, esi: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    id: Id,
    format: Format,
    dlc: u8,
    data: [u8; 64],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidLength {
    pub format: Format,
    pub length: usize,
}

impl fmt::Display for InvalidLength {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid length {} for {:?} CAN frame",
            self.length, self.format
        )
    }
}

impl Error for InvalidLength {}

const DLC_LENGTHS: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

impl Frame {
    pub fn classic(id: impl Into<Id>, data: &[u8]) -> Result<Self, InvalidLength> {
        Self::new(id.into(), Format::Classic, data.len(), data)
    }

    /// The DLC requests a length. An RTR frame carries no payload.
    pub fn remote(id: impl Into<Id>, requested_length: usize) -> Result<Self, InvalidLength> {
        Self::new(id.into(), Format::Remote, requested_length, &[])
    }

    /// Exact wire length is required. Callers choosing padding must supply the bytes.
    pub fn fd(id: impl Into<Id>, data: &[u8], brs: bool, esi: bool) -> Result<Self, InvalidLength> {
        Self::new(id.into(), Format::Fd { brs, esi }, data.len(), data)
    }

    fn new(id: Id, format: Format, length: usize, data: &[u8]) -> Result<Self, InvalidLength> {
        let dlc = match format {
            Format::Classic | Format::Remote => (length <= 8).then_some(length),
            Format::Fd { .. } => DLC_LENGTHS.iter().position(|&n| n == length),
        }
        .ok_or(InvalidLength { format, length })?;
        let mut bytes = [0; 64];
        bytes[..data.len()].copy_from_slice(data);
        Ok(Self {
            id,
            format,
            dlc: dlc as u8,
            data: bytes,
        })
    }

    pub fn id(&self) -> Id {
        self.id
    }
    pub fn format(&self) -> Format {
        self.format
    }
    pub fn dlc(&self) -> u8 {
        self.dlc
    }
    pub fn data(&self) -> &[u8] {
        if self.format == Format::Remote {
            return &[];
        }
        &self.data[..DLC_LENGTHS[self.dlc as usize]]
    }

    pub fn with_id(mut self, id: Id) -> Self {
        self.id = id;
        self
    }
    /// Replace the first bytes. The length stays, so excess bytes are dropped.
    pub fn with_prefix(mut self, prefix: &[u8]) -> Self {
        let n = prefix.len().min(self.data().len());
        self.data[..n].copy_from_slice(&prefix[..n]);
        self
    }

    /// Bits sent at the nominal and at the data bit rate, including the
    /// interframe space. Data-dependent stuff bits are not counted.
    pub fn bits(&self) -> (u32, u32) {
        let extended = matches!(self.id, Id::Extended(_));
        let payload = self.data().len() as u32 * 8;
        match self.format {
            Format::Classic | Format::Remote => (if extended { 67 } else { 47 } + payload, 0),
            Format::Fd { brs, .. } => {
                let nominal = if extended { 49 } else { 30 };
                // ESI, DLC, stuff count, CRC and its fixed stuff bits.
                let data = 1 + 4 + payload + 4 + if payload <= 128 { 17 + 6 } else { 21 + 7 };
                if brs {
                    (nominal, data)
                } else {
                    (nominal + data, 0)
                }
            }
        }
    }
}

pub mod gs_usb;
pub mod timing;
mod transport;
pub use transport::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{Connection, Interface, interfaces};
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{Connection, Interface, interfaces};
