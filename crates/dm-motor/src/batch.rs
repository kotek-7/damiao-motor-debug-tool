//! Legacy bulk register order and DM3520 gain edits. A row records only what
//! its own reply established; missing optional registers do not imply success.
use crate::{Controller, CurrentBandwidth, Motor, ReadError, Traffic, VerificationError};
use can::{Channel, TransportError};
use std::{
    fmt,
    time::{Duration, Instant},
};

pub const BULK_RIDS: [u8; 39] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 39, 40,
];
const NAMES: [&str; 39] = [
    "UV_Value",
    "KT_Value",
    "OT_Value",
    "OC_Value",
    "ACC",
    "DEC",
    "MAX_SPD",
    "MST_ID",
    "ESC_ID",
    "TIMEOUT",
    "CTRL_MODE",
    "Damp",
    "Inertia",
    "hw_ver",
    "sw_ver",
    "SN",
    "NPP",
    "Rs",
    "Ls",
    "Flux",
    "Gr",
    "PMAX",
    "VMAX",
    "TMAX",
    "I_BW",
    "KP_ASR",
    "KI_ASR",
    "KP_APR",
    "KI_APR",
    "OV_Value",
    "GREF",
    "Deta",
    "V_BW",
    "IQ_c1",
    "VL_c1",
    "can_br",
    "sub_ver",
    "KP_MAX",
    "KD_MAX",
];

pub fn register_name(rid: u8) -> Option<&'static str> {
    BULK_RIDS.iter().position(|v| *v == rid).map(|i| NAMES[i])
}
pub fn register_text(rid: u8, raw: [u8; 4]) -> String {
    match rid {
        14 if raw.iter().all(u8::is_ascii_graphic) => {
            format!("{} (ASCII)", String::from_utf8_lossy(&raw))
        }
        7..=10 | 13..=16 | 35 | 36 => u32::from_le_bytes(raw).to_string(),
        _ => f32::from_le_bytes(raw).to_string(),
    }
}
#[derive(Clone, Copy, Debug)]
pub struct GainEdit {
    rid: u8,
    value: f32,
}
impl GainEdit {
    pub fn new(rid: u8, value: f32) -> Option<Self> {
        let valid = match rid {
            24 => CurrentBandwidth::new(value).is_some(),
            25..=28 => value.is_finite() && value >= 0.,
            _ => false,
        };
        valid.then_some(Self { rid, value })
    }
    pub fn rid(self) -> u8 {
        self.rid
    }
    pub fn value(self) -> f32 {
        self.value
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum RowResult {
    Read([u8; 4]),
    Verified { previous: [u8; 4], value: [u8; 4] },
    InvalidFloat([u8; 4]),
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
        BULK_RIDS
            .into_iter()
            .map(|rid| {
                interrupted |= stop();
                let result = if interrupted {
                    RowResult::Skipped
                } else {
                    match self.read(
                        m.read(rid),
                        Instant::now() + Duration::from_millis(200),
                        &mut trace,
                    ) {
                        Ok(bytes)
                            if !matches!(rid,7..=10|13..=16|35|36)
                                && !f32::from_le_bytes(bytes).is_finite() =>
                        {
                            RowResult::InvalidFloat(bytes)
                        }
                        Ok(bytes) => RowResult::Read(bytes),
                        Err(e) => {
                            interrupted =
                                matches!(e, ReadError::Transport(TransportError::Disconnected));
                            RowResult::Failed(e.to_string())
                        }
                    }
                };
                BatchRow { rid, result }
            })
            .collect()
    }

    pub fn write_batch(
        &mut self,
        m: Motor,
        edits: &[GainEdit],
        mut stop: impl FnMut() -> bool,
        mut trace: impl FnMut(Traffic),
    ) -> Result<Vec<BatchRow>, DuplicateRegister> {
        if let Some(e) = edits
            .iter()
            .enumerate()
            .find(|(i, e)| edits[..*i].iter().any(|a| a.rid == e.rid))
        {
            return Err(DuplicateRegister(e.1.rid));
        }
        let mut interrupted = false;
        Ok(edits
            .iter()
            .map(|&edit| {
                interrupted |= stop();
                let result = if interrupted {
                    RowResult::Skipped
                } else {
                    match self.verify_gain(
                        m,
                        edit,
                        Instant::now() + Duration::from_millis(600),
                        &mut trace,
                    ) {
                        Ok(previous) => RowResult::Verified {
                            previous,
                            value: edit.value.to_le_bytes(),
                        },
                        Err(e) => {
                            interrupted = true;
                            RowResult::Failed(e.to_string())
                        }
                    }
                };
                BatchRow {
                    rid: edit.rid,
                    result,
                }
            })
            .collect())
    }
    pub(crate) fn verify_gain(
        &mut self,
        m: Motor,
        edit: GainEdit,
        deadline: Instant,
        mut trace: impl FnMut(Traffic),
    ) -> Result<[u8; 4], VerificationError> {
        let reg = m.read(edit.rid);
        let old = self
            .read(reg, deadline, &mut trace)
            .map_err(VerificationError::BeforeWrite)?;
        if GainEdit::new(edit.rid, f32::from_le_bytes(old)).is_none() {
            return Err(VerificationError::InvalidCurrent(old));
        }
        let bytes = edit.value.to_le_bytes();
        let echo = self
            .exchange(reg, 0x55, bytes, deadline, &mut trace)
            .map_err(VerificationError::Write)?;
        if echo != bytes {
            return Err(VerificationError::EchoMismatch(echo));
        }
        let actual = self
            .read(reg, deadline, trace)
            .map_err(VerificationError::Readback)?;
        if actual != bytes {
            return Err(VerificationError::ReadbackMismatch(actual));
        }
        Ok(old)
    }
}
#[derive(Debug)]
pub struct DuplicateRegister(pub u8);
impl fmt::Display for DuplicateRegister {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "duplicate RID {:02X}", self.0)
    }
}
impl std::error::Error for DuplicateRegister {}
