//! Motor parameter identification over V0: 01/03 starts it and 01/04 reports
//! its state and values (docs/protocol/v0-fields.md#0104-返信-54-b).
use super::{Command, Failure, Procedure, Status, Step, V0Link, Watch, detail, f32_at};
use crate::v0::{self, Pair};
use can::{Frame, StandardId};
use std::time::{Duration, Instant};

pub const START: Command = (0x01, 0x03);
pub const STATE: Command = (0x01, 0x04);
const START_WAIT: Duration = Duration::from_millis(3000);
const STATE_WAIT: Duration = Duration::from_millis(5000);
/// DMTool watches identification for about this long.
pub const LIMIT: Duration = Duration::from_secs(60);
/// Pause between state queries while the motor reports it is running.
const POLL: Duration = Duration::from_millis(200);
const STATE_LENGTH: usize = 54;

/// The values of a finished identification. Their units and scales are not
/// documented; they are shown as received.
#[derive(Clone, Debug, PartialEq)]
pub struct Identified {
    pub dead_voltage: f32,
    pub resistance: f32,
    pub inductance: f32,
    pub flux: f32,
    pub damping: f32,
    pub inertia: f32,
    /// A float on the wire.
    pub pole_pairs: f32,
    pub friction_positive: f32,
    pub friction_negative: f32,
    pub electrical_direction: i8,
}

impl Identified {
    fn parse(p: &[u8]) -> Self {
        Self {
            dead_voltage: f32_at(p, 1),
            resistance: f32_at(p, 5),
            inductance: f32_at(p, 9),
            flux: f32_at(p, 13),
            damping: f32_at(p, 17),
            inertia: f32_at(p, 21),
            pole_pairs: f32_at(p, 25),
            friction_positive: f32_at(p, 29),
            friction_negative: f32_at(p, 33),
            electrical_direction: p[37] as i8,
        }
    }

    /// The 54-byte 01/04 payload with result `status`.
    pub fn encode(&self, status: Status) -> Vec<u8> {
        let mut p = vec![status.0];
        for v in [
            self.dead_voltage,
            self.resistance,
            self.inductance,
            self.flux,
            self.damping,
            self.inertia,
            self.pole_pairs,
            self.friction_positive,
            self.friction_negative,
        ] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        p.push(self.electrical_direction as u8);
        p.resize(STATE_LENGTH, 0);
        p
    }

    /// Name and value in DMTool's display order.
    pub fn rows(&self) -> [(&'static str, String); 10] {
        let n = |v: f32| format!("{v}");
        [
            ("Phase resistance", n(self.resistance)),
            ("Phase inductance", n(self.inductance)),
            ("Flux linkage", n(self.flux)),
            ("Viscous damping", n(self.damping)),
            ("Inertia", n(self.inertia)),
            ("Pole pairs", n(self.pole_pairs)),
            ("Friction +", n(self.friction_positive)),
            ("Friction −", n(self.friction_negative)),
            ("Dead-time voltage", n(self.dead_voltage)),
            (
                "Electrical direction",
                self.electrical_direction.to_string(),
            ),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Starting,
    Running { since: Instant },
    Finished,
}

pub struct Identification {
    request: StandardId,
    destination: Pair,
    link: V0Link,
    stage: Stage,
    watch: Watch,
    outcome: Option<Result<Identified, Failure>>,
}

impl Identification {
    /// None when the motor ID has no V0 request ID.
    pub fn new(esc: StandardId, destination: Pair) -> Option<Self> {
        Some(Self {
            request: v0::request_id(esc)?,
            destination,
            link: V0Link::new(esc),
            stage: Stage::Starting,
            watch: Watch::Awaiting,
            outcome: None,
        })
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn outcome(&self) -> Option<&Result<Identified, Failure>> {
        self.outcome.as_ref()
    }

    fn send(&mut self, command: Command, wait: Duration) -> Step {
        self.watch = Watch::Awaiting;
        Step::Send(
            V0Link::frames(self.request, self.destination, command, &[]),
            wait,
        )
    }

    fn finish(&mut self, outcome: Result<Identified, Failure>) -> Step {
        self.stage = Stage::Finished;
        self.outcome = Some(outcome);
        Step::Finished
    }

    fn started(&mut self, p: &[u8], now: Instant) -> Step {
        let status = Status(p[0]);
        if !status.completed() {
            let detail = detail(p, 1);
            return self.finish(Err(Failure::Refused { status, detail }));
        }
        self.stage = Stage::Running { since: now };
        self.send(STATE, STATE_WAIT)
    }

    fn reported(&mut self, p: &[u8]) -> Step {
        let status = Status(p[0]);
        if status == Status::RUNNING {
            self.watch = Watch::Pausing;
            return Step::Wait(POLL);
        }
        if status.completed() {
            return self.finish(Ok(Identified::parse(p)));
        }
        let detail = detail(p, 38);
        self.finish(Err(Failure::Abnormal { status, detail }))
    }
}

impl Procedure for Identification {
    fn begin(&mut self, _: Instant) -> Step {
        self.send(START, START_WAIT)
    }

    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step> {
        if self.watch != Watch::Awaiting {
            return None;
        }
        let (command, length) = match self.stage {
            Stage::Starting => (START, 1),
            Stage::Running { .. } => (STATE, STATE_LENGTH),
            Stage::Finished => return None,
        };
        let reply = self
            .link
            .replies(frame, command, now)
            .into_iter()
            .find(|m| m.payload.len() >= length)?;
        Some(match self.stage {
            Stage::Starting => self.started(&reply.payload, now),
            _ => self.reported(&reply.payload),
        })
    }

    fn expire(&mut self, now: Instant) -> Step {
        match (self.stage, self.watch) {
            (Stage::Starting, _) => self.finish(Err(Failure::NoReply(START))),
            (Stage::Running { .. }, Watch::Awaiting) => self.finish(Err(Failure::NoReply(STATE))),
            (Stage::Running { since }, Watch::Pausing) if now - since >= LIMIT => {
                self.finish(Err(Failure::Overran(LIMIT)))
            }
            (Stage::Running { .. }, Watch::Pausing) => self.send(STATE, STATE_WAIT),
            (Stage::Finished, _) => Step::Finished,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{esc, feed, reply, sent};
    use super::*;

    fn values() -> Identified {
        Identified {
            dead_voltage: 0.25,
            resistance: 0.85,
            inductance: 0.000345,
            flux: 0.0045,
            damping: 0.000093,
            inertia: 0.000018,
            pole_pairs: 14.,
            friction_positive: 0.02,
            friction_negative: -0.02,
            electrical_direction: -1,
        }
    }

    #[test]
    fn starts_polls_while_running_and_reads_the_values() {
        let now = Instant::now();
        let mut id = Identification::new(esc(), Pair(1, 0)).unwrap();
        let start = id.begin(now);
        let Step::Send(frames, _) = &start else {
            panic!()
        };
        assert_eq!(
            frames[0].id(),
            can::Id::Standard(StandardId::new(0x771).unwrap())
        );
        assert_eq!(
            frames[0].data(),
            Message::request(Pair(1, 0), 1, 3, &[]).encode().unwrap()
        );
        let poll = feed(&mut id, reply(START, &[0], false), now).unwrap();
        assert_eq!((sent(&poll).set, sent(&poll).command), STATE);
        let running = values().encode(Status::RUNNING);
        assert_eq!(running.len(), 54);
        assert_eq!(
            feed(&mut id, reply(STATE, &running, false), now),
            Some(Step::Wait(POLL))
        );
        assert_eq!(sent(&id.expire(now)).command, 4);
        let done = values().encode(Status(4));
        assert_eq!(
            feed(&mut id, reply(STATE, &done, false), now),
            Some(Step::Finished)
        );
        assert_eq!(id.outcome(), Some(&Ok(values())));
        // The pole pairs travel as a float: 14.0 is 00 00 60 41.
        assert_eq!(done[25..29], [0, 0, 0x60, 0x41]);
    }

    #[test]
    fn reports_refusal_abnormal_end_and_short_replies() {
        let now = Instant::now();
        let mut id = Identification::new(esc(), Pair(1, 0)).unwrap();
        id.begin(now);
        feed(
            &mut id,
            reply(START, &[2, 0xfe, 0xff, 0xff, 0xff], false),
            now,
        );
        assert_eq!(
            id.outcome(),
            Some(&Err(Failure::Refused {
                status: Status(2),
                detail: Some(-2)
            }))
        );

        let mut id = Identification::new(esc(), Pair(1, 0)).unwrap();
        id.begin(now);
        feed(&mut id, reply(START, &[4], false), now);
        assert_eq!(feed(&mut id, reply(STATE, &[3; 53], false), now), None);
        let mut abnormal = values().encode(Status(1));
        abnormal[38..42].copy_from_slice(&(-7i32).to_le_bytes());
        feed(&mut id, reply(STATE, &abnormal, false), now);
        assert_eq!(
            id.outcome(),
            Some(&Err(Failure::Abnormal {
                status: Status(1),
                detail: Some(-7)
            }))
        );
    }

    #[test]
    fn gives_up_without_replies_or_after_the_limit() {
        let now = Instant::now();
        let mut id = Identification::new(esc(), Pair(1, 0)).unwrap();
        id.begin(now);
        assert_eq!(id.expire(now), Step::Finished);
        assert_eq!(id.outcome(), Some(&Err(Failure::NoReply(START))));

        let mut id = Identification::new(esc(), Pair(1, 0)).unwrap();
        id.begin(now);
        feed(&mut id, reply(START, &[0], false), now);
        feed(
            &mut id,
            reply(STATE, &values().encode(Status::RUNNING), false),
            now,
        );
        assert_eq!(id.expire(now + LIMIT), Step::Finished);
        assert_eq!(id.outcome(), Some(&Err(Failure::Overran(LIMIT))));
    }

    use crate::v0::Message;
}
