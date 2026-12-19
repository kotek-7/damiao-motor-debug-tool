//! Long-running maintenance over CAN: parameter identification, encoder
//! calibration and firmware update. Each procedure is a state machine without
//! I/O. `Controller::run` drives one on an owned channel.
use crate::v0::{self, HOST, Message, Pair, Reassembler};
use crate::{Controller, Traffic};
use can::{Channel, Format, Frame, Id, StandardId, TransportError};
use std::{
    fmt,
    time::{Duration, Instant},
};

pub mod analysis;
pub mod calibration;
pub mod identification;
pub mod image;
pub mod legacy;
pub mod modulation;
pub mod parameter;
pub mod special;
pub mod sweep;
pub mod update;

/// What a procedure asks of its driver next.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Send the frames in order, then wait for replies this long.
    Send(Vec<Frame>, Duration),
    /// Wait without sending.
    Wait(Duration),
    Finished,
}

pub trait Procedure {
    fn begin(&mut self, now: Instant) -> Step;
    /// A received frame. Some ends the current wait.
    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step>;
    /// The wait ended without a decisive frame.
    fn expire(&mut self, now: Instant) -> Step;
}

#[derive(Debug)]
pub enum RunError {
    Cancelled,
    Transport(TransportError),
}
impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::Transport(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for RunError {}
impl From<TransportError> for RunError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

/// Deadline for queueing one frame.
const SEND: Duration = Duration::from_secs(1);
/// How often a wait checks for cancellation.
const CHECK: Duration = Duration::from_millis(20);

impl<C: Channel> Controller<C> {
    /// Drive a procedure until it finishes. `changed` sees the procedure
    /// after every step.
    pub fn run<P: Procedure>(
        &mut self,
        procedure: &mut P,
        cancelled: impl Fn() -> bool,
        mut changed: impl FnMut(&P),
        mut trace: impl FnMut(Traffic),
    ) -> Result<(), RunError> {
        let mut step = procedure.begin(Instant::now());
        loop {
            changed(procedure);
            let deadline = match step {
                Step::Finished => return Ok(()),
                Step::Send(frames, wait) => {
                    self.drain(Instant::now() + SEND, &mut trace)?;
                    for frame in frames {
                        if cancelled() {
                            return Err(RunError::Cancelled);
                        }
                        self.channel().send(&frame, Instant::now() + SEND)?;
                        trace(Traffic::Submitted(frame));
                    }
                    Instant::now() + wait
                }
                Step::Wait(wait) => Instant::now() + wait,
            };
            step = self.next_step(procedure, deadline, &cancelled, &mut trace)?;
        }
    }

    fn next_step<P: Procedure>(
        &mut self,
        procedure: &mut P,
        deadline: Instant,
        cancelled: &impl Fn() -> bool,
        trace: &mut impl FnMut(Traffic),
    ) -> Result<Step, RunError> {
        loop {
            if cancelled() {
                return Err(RunError::Cancelled);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(procedure.expire(now));
            }
            match self.channel().receive(deadline.min(now + CHECK)) {
                Ok(rx) => {
                    let step = self
                        .eligible(&rx)
                        .then(|| procedure.receive(&rx.frame, Instant::now()))
                        .flatten();
                    trace(Traffic::Received(rx));
                    if let Some(step) = step {
                        return Ok(step);
                    }
                }
                Err(TransportError::Timeout) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// V0 requests to one motor and the replies addressed to this host
/// (docs/protocol/can-protocol.md#can-と論理メッセージの関係).
pub(crate) struct V0Link {
    replies: Vec<StandardId>,
    parser: Reassembler,
}

impl V0Link {
    pub fn new(esc: StandardId) -> Self {
        Self {
            replies: v0::reply_ids(esc),
            parser: Reassembler::default(),
        }
    }

    pub fn frames(
        to: StandardId,
        destination: Pair,
        command: Command,
        payload: &[u8],
    ) -> Vec<Frame> {
        Message::request(destination, command.0, command.1, payload)
            .frames(to)
            .expect("maintenance payloads fit the length field")
    }

    /// Complete replies to the command carried by this frame.
    pub fn replies(&mut self, frame: &Frame, command: Command, now: Instant) -> Vec<Message> {
        let Id::Standard(id) = frame.id() else {
            return vec![];
        };
        if !self.replies.contains(&id) || frame.format() != Format::Classic {
            return vec![];
        }
        self.parser
            .feed(frame.data(), now)
            .into_iter()
            .filter(|m| (m.set, m.command) == command && m.destination.0 == HOST.0)
            .collect()
    }
}

/// Command set and number, e.g. (0x01, 0x04) for 01/04.
pub type Command = (u8, u8);

/// The result byte of calibration, identification and their status replies
/// (docs/protocol/v0-fields.md#結果と詳細エラー).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status(pub u8);

impl Status {
    pub const RUNNING: Self = Self(3);

    /// A start command was accepted, or a status query reached its end.
    pub fn completed(self) -> bool {
        matches!(self.0, 0 | 4)
    }

    pub fn text(self) -> &'static str {
        match self.0 {
            0 => "success",
            1 => "failure",
            2 => "device busy",
            3 => "running",
            4 => "complete",
            5 => "not supported by the device",
            _ => "unknown result",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.text(), self.0)
    }
}

/// Why a calibration or identification ended without a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The start command was refused. The detail is present only in replies
    /// of 5 bytes or more.
    Refused { status: Status, detail: Option<i32> },
    /// A status reply reported an abnormal end.
    Abnormal { status: Status, detail: Option<i32> },
    /// No valid reply to this command within its wait.
    NoReply(Command),
    /// Still running when the monitoring period ended.
    Overran(Duration),
    /// A reply was received but its content cannot be used.
    Invalid(&'static str),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = |d: &Option<i32>| d.map_or(String::new(), |d| format!(", detail {d}"));
        match self {
            Self::Refused { status, detail: d } => write!(f, "refused: {status}{}", detail(d)),
            Self::Abnormal { status, detail: d } => {
                write!(f, "ended abnormally: {status}{}", detail(d))
            }
            Self::NoReply((set, number)) => write!(f, "no reply to {set:02X}/{number:02X}"),
            Self::Overran(limit) => write!(f, "still running after {} s", limit.as_secs()),
            Self::Invalid(what) => f.write_str(what),
        }
    }
}

/// The signed detail at P[at..at + 4], if the reply holds it.
pub(crate) fn detail(payload: &[u8], at: usize) -> Option<i32> {
    let bytes = payload.get(at..at + 4)?;
    Some(i32::from_le_bytes(bytes.try_into().unwrap()))
}

pub(crate) fn f32_at(payload: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(payload[at..at + 4].try_into().unwrap())
}

/// Status queries of calibration and identification share this pattern:
/// query, wait for a reply, pause while running, query again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Watch {
    Awaiting,
    Pausing,
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::v0::FLAG_BOOT;

    pub fn esc() -> StandardId {
        StandardId::new(1).unwrap()
    }

    /// The V0 message carried by the frames of a step.
    pub fn sent(step: &Step) -> Message {
        let Step::Send(frames, _) = step else {
            panic!("expected a send, got {step:?}");
        };
        let bytes: Vec<u8> = frames.iter().flat_map(|f| f.data().to_vec()).collect();
        Message::decode(&bytes).unwrap()
    }

    /// Frames of a reply from the motor's normal reply ID.
    pub fn reply(command: Command, payload: &[u8], boot: bool) -> Vec<Frame> {
        let message = Message {
            flags: if boot { FLAG_BOOT } else { 0 },
            source: Pair(1, 0),
            destination: HOST,
            set: command.0,
            command: command.1,
            payload: payload.to_vec(),
        };
        message.frames(StandardId::new(0x7b1).unwrap()).unwrap()
    }

    /// Feed reply frames and return the step the last one produced.
    pub fn feed(procedure: &mut impl Procedure, frames: Vec<Frame>, now: Instant) -> Option<Step> {
        let mut step = None;
        for f in frames {
            step = procedure.receive(&f, now);
        }
        step
    }
}
