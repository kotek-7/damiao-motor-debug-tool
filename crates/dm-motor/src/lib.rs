//! Pure codecs for DAMIAO motor frames.
use can::{Format, Frame, Id, StandardId};

/// A single register read on the legacy CAN protocol (docs/can-protocol.md).
#[derive(Clone, Copy, Debug)]
pub struct RegisterRead {
    pub esc: StandardId,
    pub master: StandardId,
    pub rid: u8,
}

impl RegisterRead {
    pub fn request(&self) -> Frame {
        let [lo, hi] = self.esc.as_raw().to_le_bytes();
        Frame::classic(StandardId::MAX, &[lo, hi, 0x33, self.rid, 0, 0, 0, 0])
            .expect("fixed eight-byte register request")
    }

    /// Match an incoming data frame on this motor's channel. The caller owns
    /// direction, channel, and timing. The four value bytes retain wire order.
    pub fn reply_value(&self, frame: &Frame) -> Option<[u8; 4]> {
        if frame.id() != Id::Standard(self.master) || frame.format() != Format::Classic {
            return None;
        }
        let [lo, hi, 0x33, rid, a, b, c, d] = *frame.data() else {
            return None;
        };
        (u16::from_le_bytes([lo, hi]) == self.esc.as_raw() && rid == self.rid)
            .then_some([a, b, c, d])
    }
}
