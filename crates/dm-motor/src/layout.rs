//! Where each value sits in the data of a control frame or its feedback.
use crate::{Action, Limits, Mode};

/// The full-scale value a packed field spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Position,
    Velocity,
    Torque,
    Kp,
    Kd,
}
impl Scale {
    /// The register that sets the full-scale value.
    pub fn register(self) -> u8 {
        match self {
            Self::Position => 21,
            Self::Velocity => 22,
            Self::Torque => 23,
            Self::Kp => 39,
            Self::Kd => 40,
        }
    }
    pub fn span(self, l: Limits) -> (f32, f32) {
        match self {
            Self::Position => (-l.position, l.position),
            Self::Velocity => (-l.velocity, l.velocity),
            Self::Torque => (-l.torque, l.torque),
            Self::Kp => (0., l.kp),
            Self::Kd => (0., l.kd),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Encoding {
    /// An unsigned big-endian code spread linearly over the span.
    Linear(Scale),
    /// Little-endian IEEE 754.
    F32,
    /// A little-endian u16 of the value times the factor, at most 10000.
    Scaled(f32),
    /// An unsigned integer as is.
    Integer,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub name: &'static str,
    pub unit: &'static str,
    /// Counted from the most significant bit of the first byte.
    pub start: u8,
    pub bits: u8,
    pub encoding: Encoding,
}
const fn field(
    name: &'static str,
    unit: &'static str,
    start: u8,
    bits: u8,
    encoding: Encoding,
) -> Field {
    Field {
        name,
        unit,
        start,
        bits,
        encoding,
    }
}

impl Field {
    /// The values the field can carry. Linear fields need the limits.
    pub fn range(&self, limits: Option<Limits>) -> Option<(f32, f32)> {
        match self.encoding {
            Encoding::Linear(scale) => limits.map(|l| scale.span(l)),
            Encoding::F32 => None,
            Encoding::Scaled(factor) => Some((0., 10000. / factor)),
            Encoding::Integer => Some((0., ((1u32 << self.bits) - 1) as f32)),
        }
    }

    /// The bytes the field occupies, such as `D0–D1` or `D3[3:0] D4`.
    pub fn bytes(&self) -> String {
        let (start, end) = (usize::from(self.start), usize::from(self.start + self.bits));
        // The most and least significant bit of the field within a byte.
        let bits = |byte: usize| {
            let first = start.max(byte * 8) - byte * 8;
            let last = end.min(byte * 8 + 8) - 1 - byte * 8;
            (7 - first, 7 - last)
        };
        let full = |byte| bits(byte) == (7, 0);
        let last = (end - 1) / 8;
        let mut parts = vec![];
        let mut byte = start / 8;
        while byte <= last {
            if !full(byte) {
                let (high, low) = bits(byte);
                parts.push(format!("D{byte}[{high}:{low}]"));
                byte += 1;
                continue;
            }
            let mut to = byte;
            while to < last && full(to + 1) {
                to += 1;
            }
            parts.push(if to == byte {
                format!("D{byte}")
            } else {
                format!("D{byte}–D{to}")
            });
            byte = to + 1;
        }
        parts.join(" ")
    }
}

use Encoding::{F32, Integer, Linear, Scaled};
const MIT: [Field; 5] = [
    field("Position", "rad", 0, 16, Linear(Scale::Position)),
    field("Velocity", "rad/s", 16, 12, Linear(Scale::Velocity)),
    field("Kp", "", 28, 12, Linear(Scale::Kp)),
    field("Kd", "", 40, 12, Linear(Scale::Kd)),
    field("Torque", "N·m", 52, 12, Linear(Scale::Torque)),
];
const POSITION_VELOCITY: [Field; 2] = [
    field("Position", "rad", 0, 32, F32),
    field("Velocity", "rad/s", 32, 32, F32),
];
const VELOCITY: [Field; 1] = [field("Velocity", "rad/s", 0, 32, F32)];
const PVT: [Field; 3] = [
    field("Position", "rad", 0, 32, F32),
    field("Velocity limit", "rad/s", 32, 16, Scaled(100.)),
    field("Current limit", "× maximum", 48, 16, Scaled(10000.)),
];
const TORQUE: [Field; 1] = [field("Torque", "N·m", 0, 32, F32)];

impl Mode {
    /// Added to the ESC ID to address this mode's commands.
    pub fn id_offset(self) -> u16 {
        0x100 * (self as u16 - 1)
    }
    /// The fields of a setpoint frame, in byte order.
    pub fn fields(self) -> &'static [Field] {
        match self {
            Self::Mit => &MIT,
            Self::PositionVelocity | Self::Csp => &POSITION_VELOCITY,
            Self::Velocity | Self::Csv => &VELOCITY,
            Self::Pvt => &PVT,
            Self::Cst => &TORQUE,
        }
    }
}

impl Action {
    pub const ALL: [Self; 4] = [
        Self::Enable,
        Self::Disable,
        Self::SaveZero,
        Self::ClearError,
    ];
    /// The last byte of the frame. The first seven bytes are FF.
    pub fn code(self) -> u8 {
        match self {
            Self::Enable => 0xfc,
            Self::Disable => 0xfd,
            Self::SaveZero => 0xfe,
            Self::ClearError => 0xfb,
        }
    }
}

/// The eight bytes of the normal feedback, sent with the master ID.
pub const FEEDBACK: [Field; 7] = [
    field("State", "", 0, 4, Integer),
    field("ESC ID, low 4 bits", "", 4, 4, Integer),
    field("Position", "rad", 8, 16, Linear(Scale::Position)),
    field("Velocity", "rad/s", 24, 12, Linear(Scale::Velocity)),
    field("Torque", "N·m", 36, 12, Linear(Scale::Torque)),
    field("MOS temperature", "°C", 48, 8, Integer),
    field("Winding temperature", "°C", 56, 8, Integer),
];
