//! CANopen (CiA 301) as a client of nodes 1–127: EDS dictionaries, SDO
//! transfers, NMT and PDO mapping. Responses are matched by COB-ID, so DAMIAO
//! frames on the same channel are traced but never taken as replies.
use can::StandardId;
use std::fmt;

mod eds;
pub use eds::{Access, Dictionary, EdsError, Entry, Object};
mod nmt;
pub use nmt::{NmtCommand, NmtState, heartbeat};
mod pdo;
pub use pdo::{
    Direction, MAX_BITS, Mapped, Pdo, PdoConfig, PdoError, TooLong, apply_writes, check_length,
};
mod sdo;
pub use sdo::{
    AbortCode, Failure, LENGTH_MISMATCH, PROTOCOL_TIMED_OUT, Progress, SDO_TIMEOUT, SdoError,
    TOGGLE_NOT_ALTERNATED, Transfer, UNKNOWN_COMMAND,
};
mod value;
pub use value::{ByteOrder, DataType, parse_integer};

/// A node ID from 1 to 127.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Node(u8);

impl Node {
    pub fn new(id: u8) -> Option<Self> {
        (1..=127).contains(&id).then_some(Self(id))
    }
    pub fn id(self) -> u8 {
        self.0
    }
    /// The COB-ID of a predefined connection set function code.
    pub fn cob(self, base: u16) -> StandardId {
        StandardId::new(base + u16::from(self.0)).expect("COB-ID below 0x800")
    }
}

impl fmt::Display for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node {}", self.0)
    }
}
