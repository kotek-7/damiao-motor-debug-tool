use crate::Motor;
use can::{Frame, StandardId};

/// Control modes by their CTRL_MODE (RID 10) value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Mit = 1,
    PositionVelocity = 2,
    Velocity = 3,
    /// Position with velocity and current limits.
    Pvt = 4,
    /// Cyclic synchronous position, velocity and torque.
    Csp = 5,
    Csv = 6,
    Cst = 7,
}
impl Mode {
    pub const ALL: [Self; 7] = [
        Self::Mit,
        Self::PositionVelocity,
        Self::Velocity,
        Self::Pvt,
        Self::Csp,
        Self::Csv,
        Self::Cst,
    ];
    pub fn from_register(value: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|m| *m as u32 == value)
    }
}

/// Full-scale values of the packed MIT command and of the feedback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub position: f32,
    pub velocity: f32,
    pub torque: f32,
    pub kp: f32,
    pub kd: f32,
}
impl Limits {
    /// KP_MAX and KD_MAX read as zero or NaN on firmware without them.
    pub fn new(position: f32, velocity: f32, torque: f32, kp: f32, kd: f32) -> Self {
        let or = |v: f32, default| if v.is_finite() && v > 0. { v } else { default };
        Self {
            position,
            velocity,
            torque,
            kp: or(kp, 500.),
            kd: or(kd, 5.),
        }
    }
}

/// Units are rad, rad/s and N·m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setpoint {
    Mit {
        position: f32,
        velocity: f32,
        kp: f32,
        kd: f32,
        torque: f32,
    },
    PositionVelocity {
        position: f32,
        velocity: f32,
    },
    Velocity {
        velocity: f32,
    },
    Pvt {
        position: f32,
        velocity: f32,
        /// Fraction of the maximum current.
        current: f32,
    },
    Csp {
        position: f32,
        velocity: f32,
    },
    Csv {
        velocity: f32,
    },
    Cst {
        torque: f32,
    },
}
impl Setpoint {
    pub fn mode(&self) -> Mode {
        match self {
            Self::Mit { .. } => Mode::Mit,
            Self::PositionVelocity { .. } => Mode::PositionVelocity,
            Self::Velocity { .. } => Mode::Velocity,
            Self::Pvt { .. } => Mode::Pvt,
            Self::Csp { .. } => Mode::Csp,
            Self::Csv { .. } => Mode::Csv,
            Self::Cst { .. } => Mode::Cst,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Enable,
    Disable,
    SaveZero,
    ClearError,
}

/// Clamp to [low, high], then truncate like DMTool and the Motor SDK.
fn pack(value: f32, low: f32, high: f32, bits: u32) -> u64 {
    let span = f64::from(high) - f64::from(low);
    let ratio = (f64::from(value.clamp(low, high)) - f64::from(low)) / span;
    (ratio * f64::from((1u32 << bits) - 1)) as u64
}

fn pair(a: f32, b: f32) -> Vec<u8> {
    [a.to_le_bytes(), b.to_le_bytes()].concat()
}

impl Motor {
    /// Four-byte state request. Some firmware versions do not answer it and
    /// report their state only in reply to a control frame.
    pub fn status_request(self) -> Frame {
        let [lo, hi] = self.esc.as_raw().to_le_bytes();
        Frame::classic(StandardId::MAX, &[lo, hi, 0xcc, 0]).unwrap()
    }

    /// None if the mode offset leaves the 11-bit identifier range.
    fn control_id(self, mode: Mode) -> Option<StandardId> {
        StandardId::new(self.esc.as_raw() + 0x100 * (mode as u16 - 1))
    }

    pub fn command(self, setpoint: Setpoint, limits: Limits) -> Option<Frame> {
        let data = match setpoint {
            Setpoint::Mit {
                position,
                velocity,
                kp,
                kd,
                torque,
            } => {
                let l = limits;
                let word = pack(position, -l.position, l.position, 16) << 48
                    | pack(velocity, -l.velocity, l.velocity, 12) << 36
                    | pack(kp, 0., l.kp, 12) << 24
                    | pack(kd, 0., l.kd, 12) << 12
                    | pack(torque, -l.torque, l.torque, 12);
                word.to_be_bytes().to_vec()
            }
            Setpoint::PositionVelocity { position, velocity }
            | Setpoint::Csp { position, velocity } => pair(position, velocity),
            Setpoint::Velocity { velocity } | Setpoint::Csv { velocity } => {
                velocity.to_le_bytes().to_vec()
            }
            Setpoint::Cst { torque } => torque.to_le_bytes().to_vec(),
            Setpoint::Pvt {
                position,
                velocity,
                current,
            } => {
                let scaled = |v: f32, scale: f32| ((v * scale) as u16).min(10000).to_le_bytes();
                let mut data = position.to_le_bytes().to_vec();
                data.extend(scaled(velocity, 100.));
                data.extend(scaled(current, 10000.));
                data
            }
        };
        Frame::classic(self.control_id(setpoint.mode())?, &data).ok()
    }

    pub fn action(self, mode: Mode, action: Action) -> Option<Frame> {
        let mut data = [0xff; 8];
        data[7] = match action {
            Action::Enable => 0xfc,
            Action::Disable => 0xfd,
            Action::SaveZero => 0xfe,
            Action::ClearError => 0xfb,
        };
        Frame::classic(self.control_id(mode)?, &data).ok()
    }
}
