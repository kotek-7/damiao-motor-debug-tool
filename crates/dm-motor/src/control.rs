use crate::Motor;
use can::{Frame, StandardId};
/// Four-byte state request from the current SDK. The older padded variant is
/// not selected from the firmware version alone.
impl Motor {
    pub fn status_request(self) -> Frame {
        let [lo, hi] = self.esc.as_raw().to_le_bytes();
        Frame::classic(StandardId::MAX, &[lo, hi, 0xcc, 0]).unwrap()
    }
    fn velocity_id(self) -> Option<StandardId> {
        StandardId::new(self.esc.as_raw() + 0x200)
    }
    pub fn velocity_command(self, speed: f32, limit: f32) -> Option<Frame> {
        if !speed.is_finite() || !limit.is_finite() || limit <= 0. || speed.abs() > limit {
            return None;
        }
        Frame::classic(self.velocity_id()?, &speed.to_le_bytes()).ok()
    }
    pub fn velocity_enable(self, enabled: bool) -> Option<Frame> {
        let mut bytes = [0xff; 8];
        bytes[7] = if enabled { 0xfc } else { 0xfd };
        Frame::classic(self.velocity_id()?, &bytes).ok()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FeedbackRequest {
    Status,
    Velocity { rad_per_sec: f32, max: f32 },
    VelocityEnable(bool),
}
impl FeedbackRequest {
    pub(crate) fn frame(self, motor: Motor) -> Option<Frame> {
        match self {
            Self::Status => Some(motor.status_request()),
            Self::Velocity { rad_per_sec, max } => motor.velocity_command(rad_per_sec, max),
            Self::VelocityEnable(enable) => motor.velocity_enable(enable),
        }
    }
}
