//! Register transfers. A row records only what its own reply established.
use crate::{Controller, Kind, Motor, REGISTERS, ReadError, RegisterWrite, Traffic};
use can::{Channel, StandardId, TransportError};
use std::{
    error::Error,
    fmt,
    time::{Duration, Instant},
};

const REPLY: Duration = Duration::from_millis(200);
const SAVE: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub enum WriteError {
    Write(ReadError),
    EchoMismatch([u8; 4]),
    Readback(ReadError),
    ReadbackMismatch([u8; 4]),
}
impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Write(e) => write!(f, "write unconfirmed: {e}"),
            Self::EchoMismatch(v) => write!(f, "write echo differs: {v:02X?}"),
            Self::Readback(e) => write!(f, "write acknowledged, readback failed: {e}"),
            Self::ReadbackMismatch(v) => {
                write!(f, "write acknowledged, readback differs: {v:02X?}")
            }
        }
    }
}
impl Error for WriteError {}

#[derive(Debug, Clone, PartialEq)]
pub enum RowResult {
    Read([u8; 4]),
    /// The reply and a later readback both carry the written value.
    Verified([u8; 4]),
    /// The motor acknowledged a bit rate it now uses instead of this link's.
    Acknowledged([u8; 4]),
    InvalidFloat([u8; 4]),
    /// The motor answered with another value than requested.
    Refused {
        requested: [u8; 4],
        answered: [u8; 4],
    },
    Failed(String),
    Skipped,
}
#[derive(Debug, Clone, PartialEq)]
pub struct BatchRow {
    pub rid: u8,
    pub result: RowResult,
}

impl<C: Channel> Controller<C> {
    pub fn read_batch(
        &mut self,
        m: Motor,
        mut stop: impl FnMut() -> bool,
        mut trace: impl FnMut(Traffic),
    ) -> Vec<BatchRow> {
        let mut interrupted = false;
        REGISTERS
            .iter()
            .map(|register| {
                interrupted |= stop();
                let result = if interrupted {
                    RowResult::Skipped
                } else {
                    match self.read(m.read(register.rid), Instant::now() + REPLY, &mut trace) {
                        Ok(raw)
                            if register.kind == Kind::F32
                                && !f32::from_le_bytes(raw).is_finite() =>
                        {
                            RowResult::InvalidFloat(raw)
                        }
                        Ok(raw) => RowResult::Read(raw),
                        Err(e) => {
                            interrupted = e.ends_session();
                            RowResult::Failed(e.to_string())
                        }
                    }
                };
                BatchRow {
                    rid: register.rid,
                    result,
                }
            })
            .collect()
    }

    /// Write every value. Returns the motor with the IDs it answers on after
    /// MST_ID or ESC_ID changed.
    pub fn write_batch(
        &mut self,
        mut m: Motor,
        writes: &[RegisterWrite],
        mut stop: impl FnMut() -> bool,
        mut trace: impl FnMut(Traffic),
    ) -> (Motor, Vec<BatchRow>) {
        let mut interrupted = false;
        let rows = writes
            .iter()
            .map(|&write| {
                interrupted |= stop();
                let result = if interrupted {
                    RowResult::Skipped
                } else {
                    match self.write(m, write, &mut trace) {
                        Ok(changed) => {
                            m = changed;
                            if write.rid == 35 {
                                RowResult::Acknowledged(write.raw)
                            } else {
                                RowResult::Verified(write.raw)
                            }
                        }
                        Err(
                            WriteError::EchoMismatch(answered)
                            | WriteError::ReadbackMismatch(answered),
                        ) => RowResult::Refused {
                            requested: write.raw,
                            answered,
                        },
                        Err(e) => {
                            interrupted = matches!(&e, WriteError::Write(e) | WriteError::Readback(e) if e.ends_session());
                            RowResult::Failed(e.to_string())
                        }
                    }
                };
                BatchRow {
                    rid: write.rid,
                    result,
                }
            })
            .collect();
        (m, rows)
    }

    /// Check the 55 reply, then compare a fresh 33 reply byte for byte. The
    /// value is volatile until `save`.
    pub fn write(
        &mut self,
        m: Motor,
        write: RegisterWrite,
        mut trace: impl FnMut(Traffic),
    ) -> Result<Motor, WriteError> {
        let id = StandardId::new(u16::from_le_bytes([write.raw[0], write.raw[1]]));
        let after = match (write.rid, id) {
            (7, Some(master)) => Motor { master, ..m },
            (8, Some(esc)) => Motor { esc, ..m },
            _ => m,
        };
        let echo = self
            .write_raw(m, after, write, Instant::now() + REPLY, &mut trace)
            .map_err(WriteError::Write)?;
        if echo != write.raw {
            return Err(WriteError::EchoMismatch(echo));
        }
        if write.rid == 35 {
            return Ok(after);
        }
        let actual = self
            .read(after.read(write.rid), Instant::now() + REPLY, trace)
            .map_err(WriteError::Readback)?;
        if actual != write.raw {
            return Err(WriteError::ReadbackMismatch(actual));
        }
        Ok(after)
    }

    /// Store all parameters in flash. The manual requires a disabled motor.
    pub fn save(&mut self, m: Motor, trace: impl FnMut(Traffic)) -> Result<(), ReadError> {
        self.save_until(m, Instant::now() + SAVE, trace)
    }
}

impl ReadError {
    fn ends_session(&self) -> bool {
        !matches!(
            self.0,
            TransportError::Timeout | TransportError::Unsupported(_)
        )
    }
}
