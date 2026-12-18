//! Registers of the legacy protocol. Ranges follow the DM3520-1EC manual.
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    U32,
    F32,
}

#[derive(Clone, Copy, Debug)]
pub struct Register {
    pub rid: u8,
    pub name: &'static str,
    pub kind: Kind,
    pub writable: bool,
}

const fn ro(rid: u8, name: &'static str, kind: Kind) -> Register {
    Register {
        rid,
        name,
        kind,
        writable: false,
    }
}
const fn rw(rid: u8, name: &'static str, kind: Kind) -> Register {
    Register {
        rid,
        name,
        kind,
        writable: true,
    }
}

use Kind::{F32, U32};
/// The registers DMTool transfers in bulk, in its order.
pub const REGISTERS: [Register; 39] = [
    rw(0, "UV_Value", F32),
    rw(1, "KT_Value", F32),
    rw(2, "OT_Value", F32),
    rw(3, "OC_Value", F32),
    rw(4, "ACC", F32),
    rw(5, "DEC", F32),
    rw(6, "MAX_SPD", F32),
    rw(7, "MST_ID", U32),
    rw(8, "ESC_ID", U32),
    rw(9, "TIMEOUT", U32),
    rw(10, "CTRL_MODE", U32),
    ro(11, "Damp", F32),
    ro(12, "Inertia", F32),
    ro(13, "hw_ver", U32),
    ro(14, "sw_ver", U32),
    ro(15, "SN", U32),
    ro(16, "NPP", U32),
    ro(17, "Rs", F32),
    ro(18, "Ls", F32),
    ro(19, "Flux", F32),
    ro(20, "Gr", F32),
    rw(21, "PMAX", F32),
    rw(22, "VMAX", F32),
    rw(23, "TMAX", F32),
    rw(24, "I_BW", F32),
    rw(25, "KP_ASR", F32),
    rw(26, "KI_ASR", F32),
    rw(27, "KP_APR", F32),
    rw(28, "KI_APR", F32),
    rw(29, "OV_Value", F32),
    rw(30, "GREF", F32),
    rw(31, "Deta", F32),
    rw(32, "V_BW", F32),
    rw(33, "IQ_c1", F32),
    rw(34, "VL_c1", F32),
    rw(35, "can_br", U32),
    ro(36, "sub_ver", U32),
    rw(39, "KP_MAX", F32),
    rw(40, "KD_MAX", F32),
];

impl Register {
    pub fn find(rid: u8) -> Option<&'static Self> {
        REGISTERS.iter().find(|r| r.rid == rid)
    }

    /// Show the value as text. Version and serial registers hold ASCII on
    /// many firmware versions; unprintable contents fall back to a number.
    pub fn text(&self, raw: [u8; 4]) -> String {
        let used = raw.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
        if matches!(self.rid, 13..=15 | 36)
            && used > 0
            && raw[..used].iter().all(u8::is_ascii_graphic)
        {
            return String::from_utf8_lossy(&raw[..used]).into_owned();
        }
        self.number(raw)
    }

    pub fn number(&self, raw: [u8; 4]) -> String {
        match self.kind {
            U32 => u32::from_le_bytes(raw).to_string(),
            F32 => f32::from_le_bytes(raw).to_string(),
        }
    }

    /// Missing on firmware that reports 37 registers or fewer.
    pub fn optional(&self) -> bool {
        matches!(self.rid, 39 | 40)
    }

    /// The values a write accepts. Read-only registers have no range.
    pub fn range(&self) -> Option<Range> {
        let (low, high) = match (self.writable, self.kind, self.rid) {
            (false, ..) => return None,
            (_, F32, 0) => (open(10.), None),
            (_, F32, 1 | 25..=28 | 39 | 40) => (closed(0.), None),
            (_, F32, 2) => (closed(80.), open(200.)),
            (_, F32, 3) => (open(0.), open(1.)),
            (_, F32, 4 | 6 | 21..=23) => (open(0.), None),
            (_, F32, 5) => (None, open(0.)),
            (_, F32, 24 | 33) => (closed(100.), closed(10000.)),
            (_, F32, 30) => (open(0.), closed(1.)),
            (_, F32, 31) => (closed(1.), closed(30.)),
            (_, F32, 32) => (open(0.), open(500.)),
            (_, F32, 34) => (open(0.), closed(10000.)),
            (_, F32, _) => (None, None),
            (_, U32, 7 | 8) => (closed(0.), closed(2047.)),
            (_, U32, 10) => (closed(1.), closed(7.)),
            (_, U32, 35) => (closed(0.), closed(9.)),
            (_, U32, _) => (closed(0.), closed(f64::from(u32::MAX))),
        };
        Some(Range { low, high })
    }

    fn accepts(&self, v: f64) -> bool {
        v.is_finite() && self.range().is_some_and(|r| r.contains(v))
    }
}

/// One end of a range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bound {
    pub value: f64,
    pub inclusive: bool,
}
fn closed(value: f64) -> Option<Bound> {
    Some(Bound {
        value,
        inclusive: true,
    })
}
fn open(value: f64) -> Option<Bound> {
    Some(Bound {
        value,
        inclusive: false,
    })
}

/// An interval. A missing end is unbounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub low: Option<Bound>,
    pub high: Option<Bound>,
}
impl Range {
    pub fn contains(&self, v: f64) -> bool {
        let low = self
            .low
            .is_none_or(|b| v > b.value || b.inclusive && v == b.value);
        let high = self
            .high
            .is_none_or(|b| v < b.value || b.inclusive && v == b.value);
        low && high
    }
}
/// Interval notation, such as `[80, 200)` or `(0, ∞)`.
impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (open, low) = match self.low {
            Some(b) => (if b.inclusive { '[' } else { '(' }, b.value.to_string()),
            None => ('(', "−∞".into()),
        };
        let (close, high) = match self.high {
            Some(b) => (if b.inclusive { ']' } else { ')' }, b.value.to_string()),
            None => (')', "∞".into()),
        };
        write!(f, "{open}{low}, {high}{close}")
    }
}

/// One value checked against the type and range of its register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegisterWrite {
    pub(crate) rid: u8,
    pub(crate) raw: [u8; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidValue {
    ReadOnly,
    NotANumber,
    OutOfRange,
}
impl fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ReadOnly => "register is read-only",
            Self::NotANumber => "not a number of the register type",
            Self::OutOfRange => "out of range",
        })
    }
}
impl std::error::Error for InvalidValue {}

impl RegisterWrite {
    pub fn parse(rid: u8, text: &str) -> Result<Self, InvalidValue> {
        let register = Register::find(rid)
            .filter(|r| r.writable)
            .ok_or(InvalidValue::ReadOnly)?;
        let (raw, valid) = match register.kind {
            U32 => {
                let v: u32 = text.trim().parse().map_err(|_| InvalidValue::NotANumber)?;
                (v.to_le_bytes(), register.accepts(f64::from(v)))
            }
            F32 => {
                let v: f32 = text.trim().parse().map_err(|_| InvalidValue::NotANumber)?;
                (v.to_le_bytes(), register.accepts(f64::from(v)))
            }
        };
        if !valid {
            return Err(InvalidValue::OutOfRange);
        }
        Ok(Self { rid, raw })
    }
    pub fn rid(self) -> u8 {
        self.rid
    }
    pub fn raw(self) -> [u8; 4] {
        self.raw
    }
}
