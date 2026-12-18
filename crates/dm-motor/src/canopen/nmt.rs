use super::Node;
use can::{Format, Frame, Id, StandardId};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NmtCommand {
    Start = 0x01,
    Stop = 0x02,
    PreOperational = 0x80,
    ResetNode = 0x81,
    ResetCommunication = 0x82,
}

impl NmtCommand {
    pub const ALL: [Self; 5] = [
        Self::Start,
        Self::Stop,
        Self::PreOperational,
        Self::ResetNode,
        Self::ResetCommunication,
    ];

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|c| *c as u8 == code)
    }

    /// None addresses every node (node ID 0).
    pub fn frame(self, target: Option<Node>) -> Frame {
        let node = target.map_or(0, Node::id);
        Frame::classic(StandardId::ZERO, &[self as u8, node]).expect("two-byte NMT frame")
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Stop => "Stop",
            Self::PreOperational => "Pre-operational",
            Self::ResetNode => "Reset node",
            Self::ResetCommunication => "Reset communication",
        }
    }
}

/// The state a node reports in its heartbeat or boot-up message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NmtState {
    BootUp,
    Stopped,
    PreOperational,
    Operational,
    Unknown(u8),
}

impl NmtState {
    pub fn from_code(code: u8) -> Self {
        match code & 0x7f {
            0x00 => Self::BootUp,
            0x04 => Self::Stopped,
            0x05 => Self::Operational,
            0x7f => Self::PreOperational,
            other => Self::Unknown(other),
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::BootUp => 0x00,
            Self::Stopped => 0x04,
            Self::Operational => 0x05,
            Self::PreOperational => 0x7f,
            Self::Unknown(code) => code,
        }
    }
}

impl fmt::Display for NmtState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BootUp => f.write_str("Boot-up"),
            Self::Stopped => f.write_str("Stopped"),
            Self::Operational => f.write_str("Operational"),
            Self::PreOperational => f.write_str("Pre-operational"),
            Self::Unknown(code) => write!(f, "State 0x{code:02X}"),
        }
    }
}

/// A heartbeat or boot-up message: one data byte on 0x700 + node ID. A
/// longer frame on these IDs is another protocol and is not read as a state.
pub fn heartbeat(frame: &Frame) -> Option<(Node, NmtState)> {
    let Id::Standard(id) = frame.id() else {
        return None;
    };
    let node = Node::new(id.as_raw().checked_sub(0x700)?.try_into().ok()?)?;
    let [state] = *frame.data() else {
        return None;
    };
    (frame.format() == Format::Classic).then_some((node, NmtState::from_code(state)))
}
