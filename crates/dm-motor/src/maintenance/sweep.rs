//! Frequency sweep over V0 (docs/protocol/can-protocol.md#コマンド一覧,
//! docs/protocol/v0-fields.md#周波数掃引): 01/05 starts the sweep, 01/06 polls its
//! status, and 01/07 collects each frequency point from 0 to count - 1.
use super::{Command, Failure, Procedure, Status, Step, V0Link, Watch, detail, f32_at};
use crate::v0::{self, Pair};
use can::{Frame, StandardId};
use std::fmt;
use std::time::{Duration, Instant};

pub const START: Command = (0x01, 0x05);
pub const STATE: Command = (0x01, 0x06);
pub const POINT: Command = (0x01, 0x07);
const START_WAIT: Duration = Duration::from_millis(3000);
const STATE_WAIT: Duration = Duration::from_millis(5000);
const POINT_WAIT: Duration = Duration::from_millis(5000);
const POLL: Duration = Duration::from_millis(200);
/// DMTool watches frequency sweep for about this long.
pub const LIMIT: Duration = Duration::from_secs(120);
const START_REPLY_LENGTH: usize = 4;
const STATE_REPLY_LENGTH: usize = 5;
const POINT_REPLY_LENGTH: usize = 17;

/// Control loop targeted by the sweep (01/05 P0–1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Loop {
    Position = 0,
    #[default]
    Current = 1,
    Velocity = 2,
}

impl Loop {
    pub const ALL: [Self; 3] = [Self::Position, Self::Current, Self::Velocity];

    pub fn name(self) -> &'static str {
        match self {
            Self::Position => "Position (POS)",
            Self::Current => "Current (CUR)",
            Self::Velocity => "Velocity (SPD)",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Position => "rad",
            Self::Current => "A",
            Self::Velocity => "rad/s",
        }
    }

    pub fn from_code(code: u16) -> Option<Self> {
        match code {
            0 => Some(Self::Position),
            1 => Some(Self::Current),
            2 => Some(Self::Velocity),
            _ => None,
        }
    }
}

/// Parameters of a 01/05 sweep request (30 bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub target: Loop,
    pub start_hz: f32,
    pub end_hz: f32,
    pub count: u32,
    pub amplitude: f32,
    pub dc_offset: f32,
    pub transient_periods: u32,
    pub measure_periods: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            target: Loop::Current,
            start_hz: 10.,
            end_hz: 500.,
            count: 30,
            amplitude: 0.5,
            dc_offset: 0.,
            transient_periods: 5,
            measure_periods: 10,
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.start_hz.is_finite() || self.start_hz <= 0. {
            return Err("start frequency must be greater than 0 Hz");
        }
        if !self.end_hz.is_finite() || self.end_hz < self.start_hz {
            return Err("end frequency must be at least the start frequency");
        }
        if self.count == 0 {
            return Err("point count must be at least 1");
        }
        if !self.amplitude.is_finite() || self.amplitude <= 0. {
            return Err("injection amplitude must be greater than 0");
        }
        if !self.dc_offset.is_finite() {
            return Err("DC offset must be finite");
        }
        if self.measure_periods == 0 {
            return Err("measurement periods must be at least 1");
        }
        Ok(())
    }

    pub fn encode(&self) -> [u8; 30] {
        let mut p = [0u8; 30];
        p[0..2].copy_from_slice(&(self.target as u16).to_le_bytes());
        p[2..6].copy_from_slice(&self.start_hz.to_le_bytes());
        p[6..10].copy_from_slice(&self.end_hz.to_le_bytes());
        p[10..14].copy_from_slice(&self.count.to_le_bytes());
        p[14..18].copy_from_slice(&self.amplitude.to_le_bytes());
        p[18..22].copy_from_slice(&self.dc_offset.to_le_bytes());
        p[22..26].copy_from_slice(&(self.transient_periods as f32).to_le_bytes());
        p[26..30].copy_from_slice(&(self.measure_periods as f32).to_le_bytes());
        p
    }

    pub fn decode(p: &[u8]) -> Option<Self> {
        if p.len() < 30 {
            return None;
        }
        let target = Loop::from_code(u16::from_le_bytes([p[0], p[1]]))?;
        Some(Self {
            target,
            start_hz: f32_at(p, 2),
            end_hz: f32_at(p, 6),
            count: u32::from_le_bytes(p[10..14].try_into().unwrap()),
            amplitude: f32_at(p, 14),
            dc_offset: f32_at(p, 18),
            transient_periods: f32_at(p, 22).max(0.).round() as u32,
            measure_periods: f32_at(p, 26).max(0.).round() as u32,
        })
    }
}

/// Per-point classification in 01/07 P16 (docs/protocol/v0-fields.md#0107-返信-17-b).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointStatus {
    /// Positive values (1..=127): valid point included in the curve.
    Valid(i8),
    /// 0: solver failed (×).
    SolveFailed,
    /// -1: position limit reached (□).
    PositionLimit,
    /// -2: velocity limit reached (△).
    VelocityLimit,
    /// -3: current limit reached (○).
    CurrentLimit,
    /// -4: voltage limit reached (◇).
    VoltageLimit,
    /// -128..=-5: unknown negative flag (＋).
    Unknown(i8),
}

impl PointStatus {
    pub fn from_raw(raw: i8) -> Self {
        match raw {
            1..=127 => Self::Valid(raw),
            0 => Self::SolveFailed,
            -1 => Self::PositionLimit,
            -2 => Self::VelocityLimit,
            -3 => Self::CurrentLimit,
            -4 => Self::VoltageLimit,
            other => Self::Unknown(other),
        }
    }

    pub fn is_valid(self) -> bool {
        matches!(self, Self::Valid(_))
    }

    pub fn raw(self) -> i8 {
        match self {
            Self::Valid(v) => v,
            Self::SolveFailed => 0,
            Self::PositionLimit => -1,
            Self::VelocityLimit => -2,
            Self::CurrentLimit => -3,
            Self::VoltageLimit => -4,
            Self::Unknown(v) => v,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Valid(_) => "Valid",
            Self::SolveFailed => "Solve failed",
            Self::PositionLimit => "Position limit",
            Self::VelocityLimit => "Velocity limit",
            Self::CurrentLimit => "Current limit",
            Self::VoltageLimit => "Voltage limit",
            Self::Unknown(_) => "Unknown flag",
        }
    }
}

impl fmt::Display for PointStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.label(), self.raw())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub requested: u32,
    pub reported_index: u32,
    pub frequency_hz: f32,
    pub magnitude_db: f32,
    pub phase_deg: f32,
    pub status: PointStatus,
}

impl Point {
    pub fn parse(requested: u32, p: &[u8]) -> Option<Self> {
        if p.len() < POINT_REPLY_LENGTH {
            return None;
        }
        Some(Self {
            requested,
            reported_index: u32::from_le_bytes(p[0..4].try_into().unwrap()),
            frequency_hz: f32_at(p, 4),
            magnitude_db: f32_at(p, 8),
            phase_deg: f32_at(p, 12),
            status: PointStatus::from_raw(p[16] as i8),
        })
    }

    pub fn encode(&self) -> [u8; POINT_REPLY_LENGTH] {
        let mut p = [0u8; POINT_REPLY_LENGTH];
        p[0..4].copy_from_slice(&self.reported_index.to_le_bytes());
        p[4..8].copy_from_slice(&self.frequency_hz.to_le_bytes());
        p[8..12].copy_from_slice(&self.magnitude_db.to_le_bytes());
        p[12..16].copy_from_slice(&self.phase_deg.to_le_bytes());
        p[16] = self.status.raw() as u8;
        p
    }
}

/// Completed sweep result.
#[derive(Clone, Debug, PartialEq)]
pub struct Swept {
    pub config: Config,
    pub sweep_period: u32,
    pub points: Vec<Point>,
}

impl Swept {
    pub fn valid_points(&self) -> impl Iterator<Item = &Point> {
        self.points.iter().filter(|p| p.status.is_valid())
    }

    pub fn valid_count(&self) -> usize {
        self.valid_points().count()
    }

    /// First frequency where magnitude drops 3 dB below the first valid point.
    pub fn bandwidth_3db_hz(&self) -> Option<f32> {
        let valid: Vec<&Point> = self.valid_points().collect();
        let threshold = valid.first()?.magnitude_db - 3.;
        for pair in valid.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.magnitude_db >= threshold && b.magnitude_db <= threshold {
                let dm = b.magnitude_db - a.magnitude_db;
                if dm.abs() < f32::EPSILON {
                    return Some(b.frequency_hz);
                }
                let t = (threshold - a.magnitude_db) / dm;
                return Some(a.frequency_hz + t * (b.frequency_hz - a.frequency_hz));
            }
        }
        None
    }

    /// Gain crossover frequency (Hz) and phase margin (deg) at the first 0 dB crossing.
    pub fn phase_margin(&self) -> Option<(f32, f32)> {
        let valid: Vec<&Point> = self.valid_points().collect();
        for pair in valid.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.magnitude_db >= 0. && b.magnitude_db <= 0. {
                let dm = b.magnitude_db - a.magnitude_db;
                let t = if dm.abs() < f32::EPSILON {
                    0.
                } else {
                    -a.magnitude_db / dm
                };
                let freq = a.frequency_hz + t * (b.frequency_hz - a.frequency_hz);
                let phase = a.phase_deg + t * (b.phase_deg - a.phase_deg);
                return Some((freq, 180. + phase));
            }
        }
        None
    }

    /// Phase crossover frequency (Hz) and gain margin (dB) at the first -180 deg crossing.
    pub fn gain_margin(&self) -> Option<(f32, f32)> {
        let valid: Vec<&Point> = self.valid_points().collect();
        for pair in valid.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.phase_deg >= -180. && b.phase_deg <= -180. {
                let dp = b.phase_deg - a.phase_deg;
                let t = if dp.abs() < f32::EPSILON {
                    0.
                } else {
                    (-180. - a.phase_deg) / dp
                };
                let freq = a.frequency_hz + t * (b.frequency_hz - a.frequency_hz);
                let mag = a.magnitude_db + t * (b.magnitude_db - a.magnitude_db);
                return Some((freq, -mag));
            }
        }
        None
    }

    /// Three-column CSV matching DMTool (frequency, magnitude, phase).
    pub fn to_csv(&self) -> String {
        let mut out = String::from("frequency_hz,magnitude_db,phase_deg\n");
        for p in &self.points {
            out.push_str(&format!(
                "{},{},{}\n",
                p.frequency_hz, p.magnitude_db, p.phase_deg
            ));
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Starting,
    Running { since: Instant },
    Collecting { index: u32 },
    Finished,
}

pub struct Sweep {
    config: Config,
    request: StandardId,
    destination: Pair,
    link: V0Link,
    stage: Stage,
    watch: Watch,
    sweep_period: u32,
    points: Vec<Point>,
    outcome: Option<Result<Swept, Failure>>,
}

impl Sweep {
    /// Returns Err if the configuration is invalid, Ok(None) when the motor ID
    /// has no V0 request ID.
    pub fn new(
        esc: StandardId,
        destination: Pair,
        config: Config,
    ) -> Result<Option<Self>, &'static str> {
        config.validate()?;
        let Some(request) = v0::request_id(esc) else {
            return Ok(None);
        };
        Ok(Some(Self {
            config,
            request,
            destination,
            link: V0Link::new(esc),
            stage: Stage::Starting,
            watch: Watch::Awaiting,
            sweep_period: 0,
            points: Vec::with_capacity(config.count as usize),
            outcome: None,
        }))
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn sweep_period(&self) -> u32 {
        self.sweep_period
    }

    pub fn collected(&self) -> (usize, usize) {
        (self.points.len(), self.config.count as usize)
    }

    pub fn outcome(&self) -> Option<&Result<Swept, Failure>> {
        self.outcome.as_ref()
    }

    fn send(&mut self, command: Command, payload: &[u8], wait: Duration) -> Step {
        self.watch = Watch::Awaiting;
        let frames = V0Link::frames(self.request, self.destination, command, payload);
        Step::Send(frames, wait)
    }

    fn query_point(&mut self, index: u32) -> Step {
        self.stage = Stage::Collecting { index };
        self.send(POINT, &index.to_le_bytes(), POINT_WAIT)
    }

    fn finish(&mut self, outcome: Result<Swept, Failure>) -> Step {
        self.stage = Stage::Finished;
        self.outcome = Some(outcome);
        Step::Finished
    }
}

impl Procedure for Sweep {
    fn begin(&mut self, _: Instant) -> Step {
        let payload = self.config.encode();
        self.send(START, &payload, START_WAIT)
    }

    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step> {
        if self.watch != Watch::Awaiting {
            return None;
        }
        let (command, min_len) = match self.stage {
            Stage::Starting => (START, START_REPLY_LENGTH),
            Stage::Running { .. } => (STATE, STATE_REPLY_LENGTH),
            Stage::Collecting { .. } => (POINT, POINT_REPLY_LENGTH),
            Stage::Finished => return None,
        };
        let reply = self
            .link
            .replies(frame, command, now)
            .into_iter()
            .find(|m| m.payload.len() >= min_len)?;
        let p = &reply.payload;
        Some(match self.stage {
            Stage::Starting => {
                let period = u32::from_le_bytes(p[0..4].try_into().unwrap());
                if period == 0 {
                    return Some(self.finish(Err(Failure::Refused {
                        status: Status(1),
                        detail: Some(0),
                    })));
                }
                self.sweep_period = period;
                self.stage = Stage::Running { since: now };
                self.send(STATE, &[], STATE_WAIT)
            }
            Stage::Running { .. } => {
                let status = Status(p[0]);
                if status == Status::RUNNING {
                    self.watch = Watch::Pausing;
                    Step::Wait(POLL)
                } else if status.completed() {
                    self.query_point(0)
                } else {
                    self.finish(Err(Failure::Abnormal {
                        status,
                        detail: detail(p, 1),
                    }))
                }
            }
            Stage::Collecting { index } => {
                let point = Point::parse(index, p).expect("17 bytes checked");
                self.points.push(point);
                let next = index + 1;
                if next >= self.config.count {
                    let result = Swept {
                        config: self.config,
                        sweep_period: self.sweep_period,
                        points: std::mem::take(&mut self.points),
                    };
                    self.finish(Ok(result))
                } else {
                    self.query_point(next)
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
            (Stage::Collecting { .. }, _) => self.finish(Err(Failure::NoReply(POINT))),
            (Stage::Finished, _) => Step::Finished,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{esc, feed, reply, sent};
    use super::*;

    #[test]
    fn config_round_trips_and_validates() {
        let cfg = Config {
            target: Loop::Velocity,
            start_hz: 5.,
            end_hz: 200.,
            count: 20,
            amplitude: 1.5,
            dc_offset: -0.2,
            transient_periods: 3,
            measure_periods: 8,
        };
        assert!(cfg.validate().is_ok());
        let encoded = cfg.encode();
        assert_eq!(encoded.len(), 30);
        assert_eq!(Config::decode(&encoded), Some(cfg));

        let bad = Config {
            start_hz: 0.,
            ..cfg
        };
        assert!(bad.validate().is_err());
        let bad_order = Config {
            start_hz: 50.,
            end_hz: 10.,
            ..cfg
        };
        assert!(bad_order.validate().is_err());
    }

    #[test]
    fn point_status_classifies_all_documented_codes() {
        assert_eq!(PointStatus::from_raw(1), PointStatus::Valid(1));
        assert_eq!(PointStatus::from_raw(127), PointStatus::Valid(127));
        assert_eq!(PointStatus::from_raw(0), PointStatus::SolveFailed);
        assert_eq!(PointStatus::from_raw(-1), PointStatus::PositionLimit);
        assert_eq!(PointStatus::from_raw(-2), PointStatus::VelocityLimit);
        assert_eq!(PointStatus::from_raw(-3), PointStatus::CurrentLimit);
        assert_eq!(PointStatus::from_raw(-4), PointStatus::VoltageLimit);
        assert_eq!(PointStatus::from_raw(-5), PointStatus::Unknown(-5));
        assert_eq!(PointStatus::from_raw(-128), PointStatus::Unknown(-128));
    }

    #[test]
    fn runs_start_poll_and_collects_all_points() {
        let now = Instant::now();
        let cfg = Config {
            count: 3,
            ..Default::default()
        };
        let mut s = Sweep::new(esc(), Pair(1, 0), cfg).unwrap().unwrap();
        let start = sent(&s.begin(now));
        assert_eq!((start.set, start.command, start.payload.len()), (1, 5, 30));

        let poll = sent(&feed(&mut s, reply(START, &1500u32.to_le_bytes(), false), now).unwrap());
        assert_eq!((poll.set, poll.command, poll.payload), (1, 6, vec![]));
        assert_eq!(s.sweep_period(), 1500);

        assert_eq!(
            feed(&mut s, reply(STATE, &[3, 0, 0, 0, 0], false), now),
            Some(Step::Wait(POLL))
        );
        let poll2 = sent(&s.expire(now + POLL));
        assert_eq!(poll2.command, 6);

        let p0_req =
            sent(&feed(&mut s, reply(STATE, &[4, 0, 0, 0, 0], false), now + POLL).unwrap());
        assert_eq!(
            (p0_req.command, p0_req.payload),
            (7, 0u32.to_le_bytes().to_vec())
        );

        let points = [
            Point {
                requested: 0,
                reported_index: 0,
                frequency_hz: 10.,
                magnitude_db: 0.,
                phase_deg: -10.,
                status: PointStatus::Valid(1),
            },
            Point {
                requested: 1,
                reported_index: 1,
                frequency_hz: 100.,
                magnitude_db: -3.,
                phase_deg: -90.,
                status: PointStatus::Valid(1),
            },
            Point {
                requested: 2,
                reported_index: 2,
                frequency_hz: 500.,
                magnitude_db: -20.,
                phase_deg: -190.,
                status: PointStatus::CurrentLimit,
            },
        ];
        let p1_req = sent(&feed(&mut s, reply(POINT, &points[0].encode(), false), now).unwrap());
        assert_eq!(p1_req.payload, 1u32.to_le_bytes());
        let p2_req = sent(&feed(&mut s, reply(POINT, &points[1].encode(), false), now).unwrap());
        assert_eq!(p2_req.payload, 2u32.to_le_bytes());
        assert_eq!(
            feed(&mut s, reply(POINT, &points[2].encode(), false), now),
            Some(Step::Finished)
        );
        let Some(Ok(swept)) = s.outcome() else {
            panic!("{:?}", s.outcome());
        };
        assert_eq!(swept.sweep_period, 1500);
        assert_eq!(swept.points, points);
        assert_eq!(swept.valid_count(), 2);
        assert!((swept.bandwidth_3db_hz().unwrap() - 100.).abs() < 1e-4);
    }

    #[test]
    fn zero_period_refuses_and_abnormal_state_carries_detail() {
        let now = Instant::now();
        let mut s = Sweep::new(esc(), Pair(1, 0), Config::default())
            .unwrap()
            .unwrap();
        s.begin(now);
        feed(&mut s, reply(START, &0u32.to_le_bytes(), false), now);
        assert!(matches!(s.outcome(), Some(Err(Failure::Refused { .. }))));

        let mut s = Sweep::new(esc(), Pair(1, 0), Config::default())
            .unwrap()
            .unwrap();
        s.begin(now);
        feed(&mut s, reply(START, &100u32.to_le_bytes(), false), now);
        let mut abnormal = vec![1];
        abnormal.extend_from_slice(&(-7i32).to_le_bytes());
        feed(&mut s, reply(STATE, &abnormal, false), now);
        assert_eq!(
            s.outcome(),
            Some(&Err(Failure::Abnormal {
                status: Status(1),
                detail: Some(-7)
            }))
        );
    }
}
