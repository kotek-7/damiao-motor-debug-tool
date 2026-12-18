use crate::Frame;
use std::{
    io,
    time::{Duration, Instant},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("CAN I/O deadline expired")]
    Timeout,
    #[error("CAN interface disconnected or down")]
    Disconnected,
    /// No other node acknowledges the queued frames.
    #[error("CAN frames are not acknowledged; check motor power, wiring and bit rate")]
    Unacknowledged,
    #[error("CAN controller is bus-off; restart the link")]
    BusOff,
    #[error("{0}")]
    Unsupported(&'static str),
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Bus,
    OwnEcho,
    LocalPeer,
}

/// The clock that timed a received frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSource {
    /// The clock of the CAN controller. Its origin belongs to the device, so
    /// times of different devices cannot be compared.
    Hardware,
    /// The real-time clock of the host when the driver passed the frame on.
    Kernel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp {
    pub time: Duration,
    pub source: TimeSource,
}

#[derive(Debug, Clone)]
pub struct Reception {
    pub origin: Origin,
    pub frame: Frame,
    /// None when the transport does not time frames.
    pub timestamp: Option<Timestamp>,
}

/// One owner per channel. Both operations use an absolute monotonic deadline.
pub trait Channel {
    /// A transport may restrict formats beyond those enforced by Frame.
    fn validate_transmit(&self, _frame: &Frame) -> Result<(), TransportError> {
        Ok(())
    }

    fn send(&mut self, frame: &Frame, deadline: Instant) -> Result<(), TransportError>;
    /// Pop one queued frame without blocking. None means the queue is empty.
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError>;
    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError>;
}
