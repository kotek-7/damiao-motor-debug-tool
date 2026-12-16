use crate::{Controller, Motor, ReadError, Traffic};
use can::Channel;
use std::{error::Error, fmt, time::Instant};

/// DM3520-1EC manual, RID 24 (I_BW). The supported range is inclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurrentBandwidth(f32);
impl CurrentBandwidth {
    pub const RID: u8 = 24;
    pub fn new(value: f32) -> Option<Self> {
        (100.0..=10000.0).contains(&value).then_some(Self(value))
    }
    pub fn value(self) -> f32 {
        self.0
    }
}

#[derive(Debug)]
pub enum VerificationError {
    BeforeWrite(ReadError),
    InvalidCurrent([u8; 4]),
    Write(ReadError),
    EchoMismatch([u8; 4]),
    Readback(ReadError),
    ReadbackMismatch([u8; 4]),
}
impl fmt::Display for VerificationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BeforeWrite(e) => write!(f, "failed to read current I_BW: {e}"),
            Self::InvalidCurrent(v) => write!(f, "current I_BW is invalid: {v:02X?}"),
            Self::Write(e) => write!(f, "write unconfirmed: {e}"),
            Self::EchoMismatch(v) => write!(f, "write echo differs: {v:02X?}"),
            Self::Readback(e) => write!(f, "write acknowledged, readback failed: {e}"),
            Self::ReadbackMismatch(v) => {
                write!(f, "write acknowledged, readback differs: {v:02X?}")
            }
        }
    }
}
impl Error for VerificationError {}

impl<C: Channel> Controller<C> {
    /// Read the current value, check the 55 echo, then compare a fresh 33
    /// reply byte for byte. No flash-save command is issued.
    pub fn set_current_bandwidth(
        &mut self,
        motor: Motor,
        bandwidth: CurrentBandwidth,
        deadline: Instant,
        mut trace: impl FnMut(Traffic),
    ) -> Result<[u8; 4], VerificationError> {
        let reg = motor.read(CurrentBandwidth::RID);
        let previous = self
            .read(reg, deadline, &mut trace)
            .map_err(VerificationError::BeforeWrite)?;
        if CurrentBandwidth::new(f32::from_le_bytes(previous)).is_none() {
            return Err(VerificationError::InvalidCurrent(previous));
        }
        let value = bandwidth.value().to_le_bytes();
        let echo = self
            .exchange(reg, 0x55, value, deadline, &mut trace)
            .map_err(VerificationError::Write)?;
        if echo != value {
            return Err(VerificationError::EchoMismatch(echo));
        }
        let verified = self
            .read(reg, deadline, trace)
            .map_err(VerificationError::Readback)?;
        if verified != value {
            return Err(VerificationError::ReadbackMismatch(verified));
        }
        Ok(previous)
    }
}
