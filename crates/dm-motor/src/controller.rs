use crate::{Feedback, Motor, RegisterRead, RegisterWrite};
use can::{Channel, Format, Frame, Id, Origin, Reception, TransportError};
use std::{error::Error, fmt, time::Instant};

#[derive(Debug, Clone)]
pub enum Traffic {
    Submitted(Frame),
    Received(Reception),
}

#[derive(Debug)]
pub struct ReadError(pub TransportError);
impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl Error for ReadError {}
impl From<TransportError> for ReadError {
    fn from(e: TransportError) -> Self {
        Self(e)
    }
}

/// Request and reply on one owned channel. Replies carry no transaction ID:
/// a late reply to a request that timed out can complete an identical one.
pub struct Controller<C> {
    channel: C,
    accept_local_peer: bool,
}

impl<C: Channel> Controller<C> {
    pub fn new(channel: C) -> Self {
        Self {
            channel,
            accept_local_peer: false,
        }
    }

    /// For a virtual bus whose motors are other processes on this host.
    pub fn simulated(channel: C) -> Self {
        Self {
            channel,
            accept_local_peer: true,
        }
    }

    pub fn channel(&mut self) -> &mut C {
        &mut self.channel
    }

    pub fn read(
        &mut self,
        read: RegisterRead,
        deadline: Instant,
        trace: impl FnMut(Traffic),
    ) -> Result<[u8; 4], ReadError> {
        self.transaction(read.request(), deadline, trace, |f| read.reply_value(f))
    }

    /// The reply to an ID change may carry the IDs before or after it.
    pub(crate) fn write_raw(
        &mut self,
        before: Motor,
        after: Motor,
        write: RegisterWrite,
        deadline: Instant,
        trace: impl FnMut(Traffic),
    ) -> Result<[u8; 4], ReadError> {
        let request = before.read(write.rid).command(0x55, write.raw);
        self.transaction(request, deadline, trace, |f| {
            [before, after].into_iter().find_map(|m| {
                let mixed = Motor {
                    esc: before.esc,
                    master: m.master,
                };
                m.read(write.rid)
                    .match_reply(f, 0x55)
                    .or_else(|| mixed.read(write.rid).match_reply(f, 0x55))
            })
        })
    }

    pub(crate) fn save_until(
        &mut self,
        motor: Motor,
        deadline: Instant,
        trace: impl FnMut(Traffic),
    ) -> Result<(), ReadError> {
        let request = motor.read(0).command(0xaa, [0; 4]);
        let esc = motor.esc.as_raw().to_le_bytes();
        self.transaction(request, deadline, trace, |f| {
            (f.id() == Id::Standard(motor.master)
                && f.format() == Format::Classic
                && f.data().len() >= 4
                && f.data()[..2] == esc
                && f.data()[2] == 0xaa)
                .then_some(())
        })
    }

    /// Send a control frame and wait for the feedback of the same motor. The
    /// feedback does not prove that this very frame was executed.
    pub fn control(
        &mut self,
        motor: Motor,
        motors: &[Motor],
        frame: Frame,
        deadline: Instant,
        trace: impl FnMut(Traffic),
    ) -> Result<Feedback, ReadError> {
        self.transaction(frame, deadline, trace, |f| {
            Feedback::decode(f, motors)
                .ok()
                .filter(|v| v.motor == motor)
        })
    }

    pub(crate) fn transaction<T>(
        &mut self,
        frame: Frame,
        deadline: Instant,
        mut trace: impl FnMut(Traffic),
        mut decode: impl FnMut(&Frame) -> Option<T>,
    ) -> Result<T, ReadError> {
        self.drain(deadline, &mut trace)?;
        self.channel.send(&frame, deadline)?;
        trace(Traffic::Submitted(frame));
        loop {
            let rx = self.channel.receive(deadline)?;
            let value = self.eligible(&rx).then(|| decode(&rx.frame)).flatten();
            trace(Traffic::Received(rx));
            if let Some(value) = value {
                return Ok(value);
            }
        }
    }

    /// Packets queued before a request cannot answer it.
    pub(crate) fn drain(
        &mut self,
        deadline: Instant,
        mut trace: impl FnMut(Traffic),
    ) -> Result<(), TransportError> {
        loop {
            if Instant::now() >= deadline {
                return Err(TransportError::Timeout);
            }
            match self.channel.try_receive()? {
                Some(rx) => trace(Traffic::Received(rx)),
                None => return Ok(()),
            }
        }
    }

    pub(crate) fn eligible(&self, rx: &Reception) -> bool {
        rx.origin == Origin::Bus || (self.accept_local_peer && rx.origin == Origin::LocalPeer)
    }
}
