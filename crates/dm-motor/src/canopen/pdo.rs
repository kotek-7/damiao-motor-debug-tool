use super::{Node, SdoError, Transfer};
use crate::{Controller, Traffic};
use can::Channel;
use std::{fmt, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// RPDO: the node receives.
    Receive,
    /// TPDO: the node transmits.
    Transmit,
}

/// One of the four PDOs of each direction in the predefined connection set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pdo {
    pub direction: Direction,
    /// 1 to 4.
    pub number: u8,
}

/// A PDO carries at most eight bytes.
pub const MAX_BITS: u32 = 64;
/// Bit 31 of the COB-ID entry marks the PDO as not valid.
const INVALID: u32 = 1 << 31;

impl Pdo {
    pub fn all() -> impl Iterator<Item = Self> {
        [Direction::Receive, Direction::Transmit]
            .into_iter()
            .flat_map(|direction| (1..=4).map(move |number| Self { direction, number }))
    }

    pub fn communication(self) -> u16 {
        let base = match self.direction {
            Direction::Receive => 0x1400,
            Direction::Transmit => 0x1800,
        };
        base + u16::from(self.number - 1)
    }

    pub fn mapping(self) -> u16 {
        self.communication() + 0x200
    }
}

impl fmt::Display for Pdo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.direction {
            Direction::Receive => "RPDO",
            Direction::Transmit => "TPDO",
        };
        write!(f, "{kind}{}", self.number)
    }
}

/// One mapping entry: the object and its width in bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mapped {
    pub index: u16,
    pub sub: u8,
    pub bits: u8,
}

impl Mapped {
    pub fn encode(self) -> u32 {
        u32::from(self.index) << 16 | u32::from(self.sub) << 8 | u32::from(self.bits)
    }
    pub fn decode(raw: u32) -> Self {
        Self {
            index: (raw >> 16) as u16,
            sub: (raw >> 8) as u8,
            bits: raw as u8,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdoConfig {
    pub enabled: bool,
    pub entries: Vec<Mapped>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong {
    pub bits: u32,
}

impl fmt::Display for TooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} bits mapped; a PDO carries at most {MAX_BITS} bits (8 bytes)",
            self.bits
        )
    }
}

pub fn check_length(entries: &[Mapped]) -> Result<u32, TooLong> {
    let bits = entries.iter().map(|e| u32::from(e.bits)).sum();
    if bits > MAX_BITS {
        return Err(TooLong { bits });
    }
    Ok(bits)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdoError {
    TooLong(TooLong),
    /// The step that failed and why. Earlier steps took effect.
    Step {
        index: u16,
        sub: u8,
        error: SdoError,
    },
    /// A value read back has the wrong length.
    Length {
        index: u16,
        sub: u8,
    },
}

impl fmt::Display for PdoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong(e) => e.fmt(f),
            Self::Step { index, sub, error } => write!(f, "{index:04X} sub {sub:02X}: {error}"),
            Self::Length { index, sub } => {
                write!(f, "{index:04X} sub {sub:02X}: unexpected length")
            }
        }
    }
}

/// The SDO writes of CiA 301 §7.5.2.36: invalidate the PDO, clear the count,
/// write the entries, set the count, then validate it again if enabled.
/// `cob_id` is the current COB-ID entry; only its validity bit changes.
pub fn apply_writes(
    pdo: Pdo,
    cob_id: u32,
    config: &PdoConfig,
) -> Result<Vec<(u16, u8, Vec<u8>)>, TooLong> {
    check_length(&config.entries)?;
    let (communication, mapping) = (pdo.communication(), pdo.mapping());
    let count = config.entries.len() as u8;
    let mut writes = vec![
        (communication, 1, (cob_id | INVALID).to_le_bytes().to_vec()),
        (mapping, 0, vec![0]),
    ];
    for (sub, entry) in (1..).zip(&config.entries) {
        writes.push((mapping, sub, entry.encode().to_le_bytes().to_vec()));
    }
    writes.push((mapping, 0, vec![count]));
    if config.enabled {
        writes.push((communication, 1, (cob_id & !INVALID).to_le_bytes().to_vec()));
    }
    Ok(writes)
}

impl<C: Channel> Controller<C> {
    fn upload(
        &mut self,
        node: Node,
        index: u16,
        sub: u8,
        timeout: Duration,
        trace: &mut impl FnMut(Traffic),
    ) -> Result<Vec<u8>, PdoError> {
        self.sdo(Transfer::upload(node, index, sub), timeout, &mut *trace)
            .map_err(|error| PdoError::Step { index, sub, error })
    }

    fn upload_u32(
        &mut self,
        node: Node,
        index: u16,
        sub: u8,
        timeout: Duration,
        trace: &mut impl FnMut(Traffic),
    ) -> Result<u32, PdoError> {
        let raw = self.upload(node, index, sub, timeout, trace)?;
        let raw: [u8; 4] = raw
            .try_into()
            .map_err(|_| PdoError::Length { index, sub })?;
        Ok(u32::from_le_bytes(raw))
    }

    /// The validity and mapping of one PDO, and its COB-ID entry.
    pub fn read_pdo(
        &mut self,
        node: Node,
        pdo: Pdo,
        timeout: Duration,
        mut trace: impl FnMut(Traffic),
    ) -> Result<(PdoConfig, u32), PdoError> {
        let cob_id = self.upload_u32(node, pdo.communication(), 1, timeout, &mut trace)?;
        let mapping = pdo.mapping();
        let count = match self.upload(node, mapping, 0, timeout, &mut trace)?[..] {
            [n] => n,
            _ => {
                return Err(PdoError::Length {
                    index: mapping,
                    sub: 0,
                });
            }
        };
        let mut entries = vec![];
        for sub in 1..=count {
            let raw = self.upload_u32(node, mapping, sub, timeout, &mut trace)?;
            entries.push(Mapped::decode(raw));
        }
        let enabled = cob_id & INVALID == 0;
        Ok((PdoConfig { enabled, entries }, cob_id))
    }

    /// Apply a mapping and read it back. Nothing is sent if it is too long.
    pub fn apply_pdo(
        &mut self,
        node: Node,
        pdo: Pdo,
        config: &PdoConfig,
        timeout: Duration,
        mut trace: impl FnMut(Traffic),
    ) -> Result<PdoConfig, PdoError> {
        check_length(&config.entries).map_err(PdoError::TooLong)?;
        let cob_id = self.upload_u32(node, pdo.communication(), 1, timeout, &mut trace)?;
        let writes = apply_writes(pdo, cob_id, config).map_err(PdoError::TooLong)?;
        for (index, sub, data) in writes {
            self.sdo(
                Transfer::download(node, index, sub, data),
                timeout,
                &mut trace,
            )
            .map_err(|error| PdoError::Step { index, sub, error })?;
        }
        Ok(self.read_pdo(node, pdo, timeout, trace)?.0)
    }
}
