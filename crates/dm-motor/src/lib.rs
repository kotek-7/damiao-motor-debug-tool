//! Pure codecs for DAMIAO motor frames.
use can::{Format, Frame, Id, StandardId};

/// A single register read on the legacy CAN protocol (docs/protocol/can-protocol.md).
#[derive(Clone, Copy, Debug)]
pub struct RegisterRead {
    pub esc: StandardId,
    pub master: StandardId,
    pub rid: u8,
}

impl RegisterRead {
    pub fn request(&self) -> Frame {
        self.command(0x33, [0; 4])
    }

    fn command(&self, op: u8, value: [u8; 4]) -> Frame {
        let [lo, hi] = self.esc.as_raw().to_le_bytes();
        let [a, b, c, d] = value;
        Frame::classic(StandardId::MAX, &[lo, hi, op, self.rid, a, b, c, d])
            .expect("fixed eight-byte register request")
    }

    /// Match an incoming data frame on this motor's channel. The caller owns
    /// direction, channel, and timing. The four value bytes retain wire order.
    pub fn reply_value(&self, frame: &Frame) -> Option<[u8; 4]> {
        self.match_reply(frame, 0x33)
    }

    fn match_reply(&self, frame: &Frame, op: u8) -> Option<[u8; 4]> {
        if frame.id() != Id::Standard(self.master) || frame.format() != Format::Classic {
            return None;
        }
        let [lo, hi, actual_op, rid, a, b, c, d] = *frame.data() else {
            return None;
        };
        (actual_op == op && u16::from_le_bytes([lo, hi]) == self.esc.as_raw() && rid == self.rid)
            .then_some([a, b, c, d])
    }
}

mod batch;
pub mod canopen;
pub use batch::{BatchRow, RowResult, WriteError};
mod control;
pub use control::{Action, Limits, Mode, Setpoint};
mod controller;
pub use controller::{Controller, ReadError, Traffic};
mod detect;
pub use detect::{Detection, Protocol, Side};
mod discovery;
pub use discovery::{Candidate, Discovery};
mod feedback;
pub use feedback::{Feedback, FeedbackError, STATES, state_text};
mod layout;
pub use layout::{Encoding, FEEDBACK, Field, Scale};
mod registers;
pub use registers::{Bound, InvalidValue, Kind, REGISTERS, Range, Register, RegisterWrite};
pub mod maintenance;
pub mod v0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Motor {
    pub esc: StandardId,
    pub master: StandardId,
}

impl Motor {
    pub fn read(self, rid: u8) -> RegisterRead {
        RegisterRead {
            esc: self.esc,
            master: self.master,
            rid,
        }
    }
}
