//! Encoder modulation over V0 (docs/protocol/can-protocol.md#コマンド一覧,
//! docs/protocol/v0-fields.md#校正と同定): 01/0C starts modulation on the motor side
//! or output shaft and 01/0D polls its status until completion.
use super::{Command, Failure, Procedure, Status, Step, V0Link, Watch, calibration::Axis, detail};
use crate::v0::{self, Pair};
use can::{Frame, StandardId};
use std::time::{Duration, Instant};

pub const START: Command = (0x01, 0x0c);
pub const STATE: Command = (0x01, 0x0d);
const START_WAIT: Duration = Duration::from_millis(3000);
const STATE_WAIT: Duration = Duration::from_millis(1000);
const POLL: Duration = Duration::from_millis(200);
/// DMTool watches modulation for about this long.
pub const LIMIT: Duration = Duration::from_secs(60);
const REPLY_LENGTH: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Starting,
    Running { since: Instant },
    Finished,
}

/// Completed modulation reply: the selected axis and the preserved P1–4 detail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modulated {
    pub axis: Axis,
    pub detail: i32,
}

pub struct Modulation {
    axis: Axis,
    request: StandardId,
    destination: Pair,
    link: V0Link,
    stage: Stage,
    watch: Watch,
    last_detail: i32,
    outcome: Option<Result<Modulated, Failure>>,
}

impl Modulation {
    /// None when the motor ID has no V0 request ID.
    pub fn new(esc: StandardId, destination: Pair, axis: Axis) -> Option<Self> {
        Some(Self {
            axis,
            request: v0::request_id(esc)?,
            destination,
            link: V0Link::new(esc),
            stage: Stage::Starting,
            watch: Watch::Awaiting,
            last_detail: 0,
            outcome: None,
        })
    }

    pub fn axis(&self) -> Axis {
        self.axis
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn last_detail(&self) -> i32 {
        self.last_detail
    }

    pub fn outcome(&self) -> Option<&Result<Modulated, Failure>> {
        self.outcome.as_ref()
    }

    fn send(&mut self, command: Command, payload: &[u8], wait: Duration) -> Step {
        self.watch = Watch::Awaiting;
        let frames = V0Link::frames(self.request, self.destination, command, payload);
        Step::Send(frames, wait)
    }

    fn finish(&mut self, outcome: Result<Modulated, Failure>) -> Step {
        self.stage = Stage::Finished;
        self.outcome = Some(outcome);
        Step::Finished
    }
}

/// The 5-byte payload of 01/0C: fixed `0x01` followed by the axis flag as LE u32.
pub fn start_payload(axis: Axis) -> [u8; 5] {
    let flag = u32::from(axis == Axis::Output).to_le_bytes();
    [0x01, flag[0], flag[1], flag[2], flag[3]]
}

/// A 5-byte reply payload for 01/0C or 01/0D.
pub fn reply_payload(status: Status, detail: i32) -> [u8; 5] {
    let d = detail.to_le_bytes();
    [status.0, d[0], d[1], d[2], d[3]]
}

impl Procedure for Modulation {
    fn begin(&mut self, _: Instant) -> Step {
        let payload = start_payload(self.axis);
        self.send(START, &payload, START_WAIT)
    }

    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step> {
        if self.watch != Watch::Awaiting {
            return None;
        }
        let command = match self.stage {
            Stage::Starting => START,
            Stage::Running { .. } => STATE,
            Stage::Finished => return None,
        };
        let reply = self
            .link
            .replies(frame, command, now)
            .into_iter()
            .find(|m| m.payload.len() >= REPLY_LENGTH)?;
        let status = Status(reply.payload[0]);
        let code = detail(&reply.payload, 1).expect("five bytes checked");
        self.last_detail = code;
        Some(match self.stage {
            Stage::Starting => {
                if !status.completed() {
                    return Some(self.finish(Err(Failure::Refused {
                        status,
                        detail: Some(code),
                    })));
                }
                self.stage = Stage::Running { since: now };
                self.send(STATE, &[], STATE_WAIT)
            }
            Stage::Running { .. } => {
                if status == Status::RUNNING {
                    self.watch = Watch::Pausing;
                    Step::Wait(POLL)
                } else if status.completed() {
                    self.finish(Ok(Modulated {
                        axis: self.axis,
                        detail: code,
                    }))
                } else {
                    self.finish(Err(Failure::Abnormal {
                        status,
                        detail: Some(code),
                    }))
                }
            }
            Stage::Finished => Step::Finished,
        })
    }

    fn expire(&mut self, now: Instant) -> Step {
        match (self.stage, self.watch) {
            (Stage::Starting, _) => self.finish(Err(Failure::NoReply(START))),
            (Stage::Running { since }, _) if now - since >= LIMIT => {
                self.finish(Err(Failure::Overran(LIMIT)))
            }
            (Stage::Running { .. }, Watch::Pausing) => self.send(STATE, &[], STATE_WAIT),
            (Stage::Running { .. }, Watch::Awaiting) => self.finish(Err(Failure::NoReply(STATE))),
            (Stage::Finished, _) => Step::Finished,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{esc, feed, reply, sent};
    use super::*;

    #[test]
    fn start_payload_matches_documented_bytes() {
        assert_eq!(start_payload(Axis::Motor), [1, 0, 0, 0, 0]);
        assert_eq!(start_payload(Axis::Output), [1, 1, 0, 0, 0]);
    }

    #[test]
    fn runs_until_complete_and_preserves_detail() {
        let now = Instant::now();
        let mut m = Modulation::new(esc(), Pair(1, 0), Axis::Output).unwrap();
        let start = sent(&m.begin(now));
        assert_eq!(
            (start.set, start.command, start.payload),
            (1, 0x0c, vec![1, 1, 0, 0, 0])
        );
        let poll = sent(
            &feed(
                &mut m,
                reply(START, &reply_payload(Status(4), 0), false),
                now,
            )
            .unwrap(),
        );
        assert_eq!((poll.set, poll.command, poll.payload), (1, 0x0d, vec![]));
        assert_eq!(
            feed(
                &mut m,
                reply(STATE, &reply_payload(Status::RUNNING, 42), false),
                now
            ),
            Some(Step::Wait(POLL))
        );
        assert_eq!(m.last_detail(), 42);
        let next = sent(&m.expire(now + POLL));
        assert_eq!((next.set, next.command), (1, 0x0d));
        assert_eq!(
            feed(
                &mut m,
                reply(STATE, &reply_payload(Status(0), 7), false),
                now + POLL
            ),
            Some(Step::Finished)
        );
        assert_eq!(
            m.outcome(),
            Some(&Ok(Modulated {
                axis: Axis::Output,
                detail: 7
            }))
        );
    }

    #[test]
    fn refusal_abnormal_and_overrun_are_reported() {
        let now = Instant::now();
        let mut m = Modulation::new(esc(), Pair(1, 0), Axis::Motor).unwrap();
        m.begin(now);
        feed(
            &mut m,
            reply(START, &reply_payload(Status(2), -5), false),
            now,
        );
        assert_eq!(
            m.outcome(),
            Some(&Err(Failure::Refused {
                status: Status(2),
                detail: Some(-5)
            }))
        );

        let mut m = Modulation::new(esc(), Pair(1, 0), Axis::Output).unwrap();
        m.begin(now);
        feed(
            &mut m,
            reply(START, &reply_payload(Status(0), 0), false),
            now,
        );
        feed(
            &mut m,
            reply(STATE, &reply_payload(Status(1), -9), false),
            now,
        );
        assert_eq!(
            m.outcome(),
            Some(&Err(Failure::Abnormal {
                status: Status(1),
                detail: Some(-9)
            }))
        );

        let mut m = Modulation::new(esc(), Pair(1, 0), Axis::Output).unwrap();
        m.begin(now);
        feed(
            &mut m,
            reply(START, &reply_payload(Status(0), 0), false),
            now,
        );
        feed(
            &mut m,
            reply(STATE, &reply_payload(Status::RUNNING, 0), false),
            now,
        );
        assert_eq!(m.expire(now + LIMIT), Step::Finished);
        assert_eq!(m.outcome(), Some(&Err(Failure::Overran(LIMIT))));
    }
}
