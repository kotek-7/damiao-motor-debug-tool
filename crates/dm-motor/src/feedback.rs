use crate::Motor;
use can::{Format, Frame, Id};

/// Full eight-byte DM3520 feedback. Position, velocity and torque retain
/// their integer codes until the target's PMAX, VMAX and TMAX are known.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Feedback {
    pub motor: Motor,
    pub state: u8,
    pub position: u16,
    pub velocity: u16,
    pub torque: u16,
    pub mos_celsius: u8,
    pub winding_celsius: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FeedbackError {
    UnsupportedFrame,
    UnknownTarget,
    AmbiguousTarget,
    PossibleRegisterReply,
}

impl Feedback {
    /// Candidates must be the known motors on the capture's channel. The
    /// low four bits cannot disambiguate two motors sharing a master ID.
    pub fn decode(frame: &Frame, motors: &[Motor]) -> Result<Self, FeedbackError> {
        let Id::Standard(master) = frame.id() else {
            return Err(FeedbackError::UnsupportedFrame);
        };
        let [header, p1, p2, v1, packed, t2, mos_celsius, winding_celsius] = *frame.data() else {
            return Err(FeedbackError::UnsupportedFrame);
        };
        if frame.format() != Format::Classic {
            return Err(FeedbackError::UnsupportedFrame);
        }
        let mut matches = motors
            .iter()
            .copied()
            .filter(|m| m.master == master && m.esc.as_raw() & 15 == u16::from(header & 15));
        let motor = matches.next().ok_or(FeedbackError::UnknownTarget)?;
        if matches.any(|other| other != motor) {
            return Err(FeedbackError::AmbiguousTarget);
        }
        if matches!(p2, 0x33 | 0x55 | 0xaa)
            && motors
                .iter()
                .any(|m| m.master == master && m.esc.as_raw() == u16::from_le_bytes([header, p1]))
        {
            return Err(FeedbackError::PossibleRegisterReply);
        }
        Ok(Self {
            motor,
            state: header >> 4,
            position: u16::from_be_bytes([p1, p2]),
            velocity: (u16::from(v1) << 4) | u16::from(packed >> 4),
            torque: (u16::from(packed & 15) << 8) | u16::from(t2),
            mos_celsius,
            winding_celsius,
        })
    }
}

/// Names from the DM3520-1EC manual.
pub fn state_text(state: u8) -> &'static str {
    match state {
        0 => "Disabled",
        1 => "Enabled",
        5 => "Sensor read error",
        6 => "Parameter read error",
        8 => "Overvoltage",
        9 => "Undervoltage",
        0xa => "Overcurrent",
        0xb => "MOS overtemperature",
        0xc => "Winding overtemperature",
        0xd => "Communication lost",
        0xe => "Overload",
        _ => "Unknown state",
    }
}
