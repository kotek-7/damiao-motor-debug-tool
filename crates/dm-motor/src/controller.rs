use crate::RegisterRead;
use can::{Channel, Frame, Origin, Reception, TransportError};
use std::{collections::HashSet, error::Error, fmt, time::Instant};

#[derive(Debug, Clone)]
pub enum Traffic {
    Submitted(Frame),
    Received(Reception),
}

#[derive(Debug)]
pub enum ReadError {
    Transport(TransportError),
    UnresolvedPreviousRead,
    UnresolvedPreviousWrite,
    UnresolvedFeedback,
    DisableSentUnconfirmed,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => e.fmt(f),
            Self::DisableSentUnconfirmed => {
                f.write_str("disable submitted twice; motor state unconfirmed")
            }
            Self::UnresolvedFeedback => f.write_str("previous feedback wait is unresolved"),
            Self::UnresolvedPreviousRead | Self::UnresolvedPreviousWrite => f.write_str(
                "previous register operation is unresolved; identical replies cannot be correlated",
            ),
        }
    }
}
impl Error for ReadError {}
impl From<TransportError> for ReadError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

/// Serial register reads on one owned channel. A timed-out reply has no
/// transaction ID; keep its key unresolved for this session.
#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
enum Key {
    Register(u16, u16, u8, u8),
    Feedback(crate::Motor),
}

pub struct Controller<C> {
    channel: C,
    accept_local_peer: bool,
    unresolved: HashSet<Key>,
    disconnected: bool,
}

impl<C: Channel> Controller<C> {
    pub fn new(channel: C) -> Self {
        Self {
            channel,
            accept_local_peer: false,
            unresolved: HashSet::new(),
            disconnected: false,
        }
    }

    /// For an explicitly simulated bus whose other endpoint is a local process.
    pub fn simulated(channel: C) -> Self {
        Self {
            accept_local_peer: true,
            ..Self::new(channel)
        }
    }

    /// Receive unsolicited traffic while this single-owner connection is idle.
    pub fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        if self.disconnected {
            return Err(TransportError::Disconnected);
        }
        let result = self.channel.receive(deadline);
        if matches!(result, Err(TransportError::Disconnected)) {
            self.disconnected = true;
        }
        result
    }

    pub fn read(
        &mut self,
        read: RegisterRead,
        deadline: Instant,
        trace: impl FnMut(Traffic),
    ) -> Result<[u8; 4], ReadError> {
        self.exchange(read, 0x33, [0; 4], deadline, trace)
    }

    pub(crate) fn exchange(
        &mut self,
        read: RegisterRead,
        op: u8,
        payload: [u8; 4],
        deadline: Instant,
        trace: impl FnMut(Traffic),
    ) -> Result<[u8; 4], ReadError> {
        let key = Key::Register(read.master.as_raw(), read.esc.as_raw(), read.rid, op);
        self.transaction(key, read.command(op, payload), deadline, None, trace, |f| {
            read.match_reply(f, op)
        })
    }

    /// Observe feedback after a command on this channel. Feedback carries no
    /// transaction ID, so this does not prove that a command was executed.
    pub fn observe_feedback(
        &mut self,
        motor: crate::Motor,
        motors: &[crate::Motor],
        request: crate::FeedbackRequest,
        deadline: Instant,
        trace: impl FnMut(Traffic),
    ) -> Result<crate::Feedback, ReadError> {
        if !motors.contains(&motor)
            || motors.iter().any(|other| {
                *other != motor
                    && (other.esc == motor.esc
                        || (other.master == motor.master
                            && other.esc.as_raw() & 15 == motor.esc.as_raw() & 15))
            })
        {
            return Err(
                TransportError::Unsupported("ambiguous or undiscovered feedback target").into(),
            );
        }
        let command = request.frame(motor).ok_or(TransportError::Unsupported(
            "invalid velocity or command CAN ID",
        ))?;
        let key = Key::Feedback(motor);
        let repeat = match request {
            crate::FeedbackRequest::VelocityEnable(enabled) => Some(enabled),
            _ => None,
        };
        self.transaction(key, command, deadline, repeat, trace, |f| {
            crate::Feedback::decode(f, motors)
                .ok()
                .filter(|v| v.motor == motor)
        })
    }

    fn transaction<T>(
        &mut self,
        key: Key,
        frame: Frame,
        deadline: Instant,
        enable_pair: Option<bool>,
        mut trace: impl FnMut(Traffic),
        decode: impl Fn(&Frame) -> Option<T>,
    ) -> Result<T, ReadError> {
        if self.disconnected {
            return Err(TransportError::Disconnected.into());
        }
        let unresolved = self.unresolved.contains(&key);
        // An explicit disable can still be submitted after a feedback timeout.
        // This session can no longer associate any feedback with that command.
        if unresolved && enable_pair != Some(false) {
            return Err(match key {
                Key::Register(_, _, _, 0x33) => ReadError::UnresolvedPreviousRead,
                Key::Register(..) => ReadError::UnresolvedPreviousWrite,
                Key::Feedback(_) => ReadError::UnresolvedFeedback,
            });
        }
        if Instant::now() >= deadline {
            return Err(TransportError::Timeout.into());
        }
        // Record old packets before submitting the next request. A duplicate
        // already queued after a successful read cannot answer the next read.
        loop {
            if Instant::now() >= deadline {
                return Err(TransportError::Timeout.into());
            }
            match self.channel.try_receive() {
                Ok(Some(rx)) => trace(Traffic::Received(rx)),
                Ok(None) => break,
                Err(e) => {
                    self.disconnected = matches!(e, TransportError::Disconnected);
                    return Err(e.into());
                }
            }
        }
        if let Err(error) = self.channel.send(&frame, deadline) {
            self.disconnected = matches!(error, TransportError::Disconnected);
            return Err(error.into());
        }
        trace(Traffic::Submitted(frame.clone()));
        // Any failure after send leaves the reply outstanding, even an I/O error.
        self.unresolved.insert(key);
        if enable_pair.is_some() {
            let delay = std::time::Duration::from_millis(10);
            if Instant::now() + delay >= deadline {
                return Err(TransportError::Timeout.into());
            }
            std::thread::sleep(delay);
            if Instant::now() >= deadline {
                return Err(TransportError::Timeout.into());
            }
            if let Err(e) = self.channel.send(&frame, deadline) {
                self.disconnected = matches!(e, TransportError::Disconnected);
                return Err(e.into());
            }
            trace(Traffic::Submitted(frame));
            if unresolved {
                return Err(ReadError::DisableSentUnconfirmed);
            }
        }
        loop {
            if Instant::now() >= deadline {
                return Err(TransportError::Timeout.into());
            }
            let rx = match self.channel.receive(deadline) {
                Ok(rx) => rx,
                Err(e) => {
                    self.disconnected = matches!(e, TransportError::Disconnected);
                    return Err(e.into());
                }
            };
            let eligible = rx.origin == Origin::Bus
                || (self.accept_local_peer && rx.origin == Origin::LocalPeer);
            let value = eligible.then(|| decode(&rx.frame)).flatten();
            let arrived = Instant::now();
            trace(Traffic::Received(rx));
            if arrived >= deadline {
                return Err(TransportError::Timeout.into());
            }
            if let Some(value) = value {
                self.unresolved.remove(&key);
                return Ok(value);
            }
        }
    }
}
