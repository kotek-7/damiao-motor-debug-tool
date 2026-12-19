//! Encoder calibration over V0 (docs/protocol/v0-fields.md#校正と同定): 01/00 starts
//! it, 01/02 reports progress, then 01/01 (motor side) or 01/08 (output
//! shaft) returns the table in pages of up to 32 points.
use super::{Command, Failure, Procedure, Status, Step, V0Link, Watch, detail, f32_at};
use crate::v0::{self, Pair};
use can::{Frame, StandardId};
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

pub const START: Command = (0x01, 0x00);
pub const PROGRESS: Command = (0x01, 0x02);
pub const MOTOR_TABLE: Command = (0x01, 0x01);
pub const OUTPUT_TABLE: Command = (0x01, 0x08);
const START_WAIT: Duration = Duration::from_millis(3000);
const PROGRESS_WAIT: Duration = Duration::from_millis(20);
const TABLE_WAIT: Duration = Duration::from_millis(5000);
/// DMTool watches calibration for about this long.
pub const LIMIT: Duration = Duration::from_secs(60);
/// Pause between progress queries.
const POLL: Duration = Duration::from_millis(50);
/// DMTool's calibration screen sets b=1, which selects the short progress
/// layout with the flags at P7.
const LAYOUT: u8 = 1;
const PROGRESS_LENGTH: usize = 14;
const MOTOR_PAGE: usize = 142;
const OUTPUT_PAGE: usize = 164;
const PAGE_POINTS: usize = 32;
/// Points are stored up to index 255.
pub const MAX_POINTS: usize = 256;
/// One count of the progress angles in radians.
const ANGLE: f32 = TAU / 65536.;
/// Progress samples kept for display.
const KEPT_SAMPLES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    Motor = 0,
    Output = 1,
}

/// One progress reply. Angles in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub reference: f32,
    pub feedback: f32,
    pub error: f32,
    pub flags: u8,
}

impl Sample {
    fn parse(p: &[u8]) -> Self {
        let u = |i: usize| u16::from_le_bytes([p[i], p[i + 1]]);
        Self {
            reference: f32::from(u(1)) * ANGLE,
            feedback: f32::from(u(3)) * ANGLE,
            error: f32::from(u(5) as i16) * ANGLE,
            flags: p[7],
        }
    }
}

/// Values only the first page carries.
#[derive(Clone, Debug, PartialEq)]
pub enum Header {
    Motor {
        effective_length: u8,
        angle_offset: f32,
        electrical_offset: f32,
    },
    /// The meaning of these output-shaft fields is not documented.
    Output {
        p6: u8,
        p7: bool,
        coefficients: [f32; 7],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub header: Header,
    pub points: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Starting,
    Running {
        since: Instant,
    },
    /// Reading the table from this index.
    Collecting {
        index: usize,
    },
    Finished,
}

pub struct Calibration {
    axis: Axis,
    request: StandardId,
    destination: Pair,
    link: V0Link,
    stage: Stage,
    watch: Watch,
    samples: Vec<Sample>,
    received: usize,
    total: usize,
    header: Option<Header>,
    points: Vec<f32>,
    outcome: Option<Result<Table, Failure>>,
}

impl Calibration {
    /// None when the motor ID has no V0 request ID.
    pub fn new(esc: StandardId, destination: Pair, axis: Axis) -> Option<Self> {
        Some(Self {
            axis,
            request: v0::request_id(esc)?,
            destination,
            link: V0Link::new(esc),
            stage: Stage::Starting,
            watch: Watch::Awaiting,
            samples: vec![],
            received: 0,
            total: 0,
            header: None,
            points: vec![],
            outcome: None,
        })
    }

    /// Reads the stored calibration table (01/01 or 01/08) without starting
    /// a new calibration run. Useful for inspecting the output shaft table.
    pub fn read_table(esc: StandardId, destination: Pair, axis: Axis) -> Option<Self> {
        let mut this = Self::new(esc, destination, axis)?;
        this.stage = Stage::Collecting { index: 0 };
        Some(this)
    }

    pub fn axis(&self) -> Axis {
        self.axis
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// The most recent progress samples.
    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// Progress replies since the start, including those no longer kept.
    pub fn received(&self) -> usize {
        self.received
    }

    /// Points read so far and the total the motor announced, 0 if none.
    pub fn collected(&self) -> (usize, usize) {
        (self.points.len(), self.total)
    }

    pub fn outcome(&self) -> Option<&Result<Table, Failure>> {
        self.outcome.as_ref()
    }

    fn table_command(&self) -> Command {
        match self.axis {
            Axis::Motor => MOTOR_TABLE,
            Axis::Output => OUTPUT_TABLE,
        }
    }

    fn send(&mut self, command: Command, payload: &[u8], wait: Duration) -> Step {
        self.watch = Watch::Awaiting;
        let frames = V0Link::frames(self.request, self.destination, command, payload);
        Step::Send(frames, wait)
    }

    fn query_progress(&mut self) -> Step {
        self.send(PROGRESS, &[self.axis as u8, LAYOUT], PROGRESS_WAIT)
    }

    fn query_page(&mut self, index: usize) -> Step {
        self.stage = Stage::Collecting { index };
        let [lo, hi] = (index as u16).to_le_bytes();
        let payload = match self.axis {
            Axis::Motor => vec![lo, hi, 0, 0],
            Axis::Output => vec![lo, hi, 0, self.axis as u8, LAYOUT],
        };
        self.send(self.table_command(), &payload, TABLE_WAIT)
    }

    fn finish(&mut self, outcome: Result<Table, Failure>) -> Step {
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
        self.query_progress()
    }

    fn progressed(&mut self, p: &[u8]) -> Step {
        let status = Status(p[0]);
        if status == Status::RUNNING {
            if self.samples.len() == KEPT_SAMPLES {
                self.samples.remove(0);
            }
            self.samples.push(Sample::parse(p));
            self.received += 1;
            self.watch = Watch::Pausing;
            return Step::Wait(POLL);
        }
        if status.completed() {
            return self.query_page(0);
        }
        // A detail needs 18 bytes; shorter abnormal replies lack it.
        let detail = detail(p, 14);
        self.finish(Err(Failure::Abnormal { status, detail }))
    }

    fn paged(&mut self, p: &[u8], index: usize) -> Step {
        if self.axis == Axis::Output
            && let Some(code) = detail(p, OUTPUT_PAGE).filter(|c| *c != 0)
        {
            let status = Status(1);
            return self.finish(Err(Failure::Abnormal {
                status,
                detail: Some(code),
            }));
        }
        let total = usize::from(u16::from_le_bytes([p[2], p[3]]));
        if total != 0 {
            self.total = total;
        }
        let count = usize::from(p[4]).min(PAGE_POINTS);
        if count == 0 {
            return self.finish(Err(Failure::Invalid("calibration page without points")));
        }
        let first = match self.axis {
            Axis::Motor => 5,
            Axis::Output => 36,
        };
        if index == 0 {
            self.header = Some(self.parse_header(p));
        }
        let room = MAX_POINTS.saturating_sub(index).min(count);
        self.points
            .extend((0..room).map(|i| f32_at(p, first + 4 * i)));
        let next = index + count;
        if (self.total != 0 && next >= self.total) || next >= MAX_POINTS {
            let table = Table {
                header: self.header.take().expect("first page read"),
                points: std::mem::take(&mut self.points),
            };
            return self.finish(Ok(table));
        }
        self.query_page(next)
    }

    fn parse_header(&self, p: &[u8]) -> Header {
        match self.axis {
            Axis::Motor => Header::Motor {
                effective_length: p[133],
                angle_offset: f32_at(p, 134),
                electrical_offset: f32_at(p, 138),
            },
            Axis::Output => Header::Output {
                p6: p[6],
                p7: p[7] != 0,
                coefficients: std::array::from_fn(|i| f32_at(p, 8 + 4 * i)),
            },
        }
    }
}

impl Procedure for Calibration {
    fn begin(&mut self, _: Instant) -> Step {
        match self.stage {
            Stage::Collecting { index } => self.query_page(index),
            _ => self.send(START, &[self.axis as u8, LAYOUT], START_WAIT),
        }
    }

    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step> {
        if self.watch != Watch::Awaiting {
            return None;
        }
        let (command, length) = match self.stage {
            Stage::Starting => (START, 1),
            Stage::Running { .. } => (PROGRESS, PROGRESS_LENGTH),
            Stage::Collecting { .. } => match self.axis {
                Axis::Motor => (MOTOR_TABLE, MOTOR_PAGE),
                Axis::Output => (OUTPUT_TABLE, OUTPUT_PAGE),
            },
            Stage::Finished => return None,
        };
        let reply = self
            .link
            .replies(frame, command, now)
            .into_iter()
            .find(|m| m.payload.len() >= length)?;
        let p = &reply.payload;
        Some(match self.stage {
            Stage::Starting => self.started(p, now),
            Stage::Running { .. } => self.progressed(p),
            Stage::Collecting { index } => self.paged(p, index),
            Stage::Finished => Step::Finished,
        })
    }

    fn expire(&mut self, now: Instant) -> Step {
        match (self.stage, self.watch) {
            (Stage::Starting, _) => self.finish(Err(Failure::NoReply(START))),
            (Stage::Running { since }, _) if now - since >= LIMIT => {
                self.finish(Err(Failure::Overran(LIMIT)))
            }
            // A progress reply may miss its short wait; ask again.
            (Stage::Running { .. }, _) => self.query_progress(),
            (Stage::Collecting { .. }, _) => {
                let command = self.table_command();
                self.finish(Err(Failure::NoReply(command)))
            }
            (Stage::Finished, _) => Step::Finished,
        }
    }
}

/// A progress payload in the b=1 layout.
pub fn progress_payload(status: Status, sample: Sample) -> Vec<u8> {
    let count = |rad: f32| (rad / ANGLE).round() as i32;
    let mut p = vec![status.0];
    p.extend_from_slice(&(count(sample.reference) as u16).to_le_bytes());
    p.extend_from_slice(&(count(sample.feedback) as u16).to_le_bytes());
    p.extend_from_slice(&(count(sample.error) as i16).to_le_bytes());
    p.push(sample.flags);
    p.resize(PROGRESS_LENGTH, 0);
    p
}

/// One table page as the motor sends it. `index` selects the points.
pub fn page_payload(axis: Axis, header: &Header, points: &[f32], index: usize) -> Vec<u8> {
    let page: Vec<f32> = points
        .iter()
        .skip(index)
        .take(PAGE_POINTS)
        .copied()
        .collect();
    let mut p = vec![
        0;
        if axis == Axis::Motor {
            MOTOR_PAGE
        } else {
            OUTPUT_PAGE
        }
    ];
    p[..2].copy_from_slice(&(index as u16).to_le_bytes());
    p[2..4].copy_from_slice(&(points.len() as u16).to_le_bytes());
    p[4] = page.len() as u8;
    let first = if axis == Axis::Motor { 5 } else { 36 };
    for (i, v) in page.iter().enumerate() {
        p[first + 4 * i..first + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    match header {
        Header::Motor {
            effective_length,
            angle_offset,
            electrical_offset,
        } => {
            p[133] = *effective_length;
            p[134..138].copy_from_slice(&angle_offset.to_le_bytes());
            p[138..142].copy_from_slice(&electrical_offset.to_le_bytes());
        }
        Header::Output {
            p6,
            p7,
            coefficients,
        } => {
            p[6] = *p6;
            p[7] = u8::from(*p7);
            for (i, c) in coefficients.iter().enumerate() {
                p[8 + 4 * i..12 + 4 * i].copy_from_slice(&c.to_le_bytes());
            }
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::super::testing::{esc, feed, reply, sent};
    use super::*;

    fn motor_header() -> Header {
        Header::Motor {
            effective_length: 40,
            angle_offset: 0.5,
            electrical_offset: -1.25,
        }
    }

    #[test]
    fn start_and_progress_requests_carry_axis_and_layout() {
        let now = Instant::now();
        let mut c = Calibration::new(esc(), Pair(1, 0), Axis::Output).unwrap();
        let start = sent(&c.begin(now));
        assert_eq!(
            (start.set, start.command, start.payload),
            (1, 0, vec![1, 1])
        );
        let poll = sent(&feed(&mut c, reply(START, &[4], false), now).unwrap());
        assert_eq!((poll.command, poll.payload), (2, vec![1, 1]));
    }

    #[test]
    fn collects_motor_pages_until_the_total() {
        let now = Instant::now();
        let mut c = Calibration::new(esc(), Pair(1, 0), Axis::Motor).unwrap();
        c.begin(now);
        feed(&mut c, reply(START, &[0], false), now);
        let sample = Sample {
            reference: 1000. * ANGLE,
            feedback: 990. * ANGLE,
            error: -10. * ANGLE,
            flags: 0x5,
        };
        let p = progress_payload(Status::RUNNING, sample);
        assert_eq!(
            p,
            [3, 0xe8, 0x03, 0xde, 0x03, 0xf6, 0xff, 5, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            feed(&mut c, reply(PROGRESS, &p, false), now),
            Some(Step::Wait(POLL))
        );
        assert_eq!(c.samples(), [sample]);
        // A missed progress reply is asked again.
        assert_eq!(sent(&c.expire(now)).command, 2);
        let page = sent(&feed(&mut c, reply(PROGRESS, &[0; 14], false), now).unwrap());
        assert_eq!((page.command, page.payload), (1, vec![0, 0, 0, 0]));
        let points: Vec<f32> = (0..40).map(|i| i as f32 / 100.).collect();
        let first = page_payload(Axis::Motor, &motor_header(), &points, 0);
        let next = sent(&feed(&mut c, reply(MOTOR_TABLE, &first, false), now).unwrap());
        assert_eq!(next.payload, [32, 0, 0, 0]);
        assert_eq!(c.collected(), (32, 40));
        let second = page_payload(Axis::Motor, &motor_header(), &points, 32);
        assert_eq!(
            feed(&mut c, reply(MOTOR_TABLE, &second, false), now),
            Some(Step::Finished)
        );
        let Some(Ok(table)) = c.outcome() else {
            panic!("{:?}", c.outcome())
        };
        assert_eq!(table.points, points);
        assert_eq!(table.header, motor_header());
    }

    #[test]
    fn output_pages_name_the_axis_and_check_the_trailing_error() {
        let now = Instant::now();
        let mut c = Calibration::new(esc(), Pair(1, 0), Axis::Output).unwrap();
        c.begin(now);
        feed(&mut c, reply(START, &[0], false), now);
        let page = sent(&feed(&mut c, reply(PROGRESS, &[4; 14], false), now).unwrap());
        assert_eq!((page.command, page.payload), (8, vec![0, 0, 0, 1, 1]));
        let header = Header::Output {
            p6: 2,
            p7: true,
            coefficients: [1., 2., 3., 4., 5., 6., 7.],
        };
        let mut p = page_payload(Axis::Output, &header, &[0.5; 10], 0);
        p.extend_from_slice(&9i32.to_le_bytes());
        feed(&mut c, reply(OUTPUT_TABLE, &p, false), now);
        assert_eq!(
            c.outcome(),
            Some(&Err(Failure::Abnormal {
                status: Status(1),
                detail: Some(9)
            }))
        );

        let mut c = Calibration::new(esc(), Pair(1, 0), Axis::Output).unwrap();
        c.begin(now);
        feed(&mut c, reply(START, &[0], false), now);
        feed(&mut c, reply(PROGRESS, &[0; 14], false), now);
        let p = page_payload(Axis::Output, &header, &[0.5; 10], 0);
        feed(&mut c, reply(OUTPUT_TABLE, &p, false), now);
        let Some(Ok(table)) = c.outcome() else {
            panic!()
        };
        assert_eq!((table.points.len(), &table.header), (10, &header));
    }

    #[test]
    fn abnormal_progress_keeps_a_missing_detail_missing() {
        let now = Instant::now();
        for (length, detail) in [(14, None), (17, None), (18, Some(-3))] {
            let mut c = Calibration::new(esc(), Pair(1, 0), Axis::Motor).unwrap();
            c.begin(now);
            feed(&mut c, reply(START, &[0], false), now);
            let mut p = vec![1; length];
            if length >= 18 {
                p[14..18].copy_from_slice(&(-3i32).to_le_bytes());
            }
            feed(&mut c, reply(PROGRESS, &p, false), now);
            assert_eq!(
                c.outcome(),
                Some(&Err(Failure::Abnormal {
                    status: Status(1),
                    detail
                }))
            );
        }
    }

    #[test]
    fn an_empty_page_fails() {
        let now = Instant::now();
        let mut c = Calibration::new(esc(), Pair(1, 0), Axis::Motor).unwrap();
        c.begin(now);
        feed(&mut c, reply(START, &[0], false), now);
        feed(&mut c, reply(PROGRESS, &[0; 14], false), now);
        let p = page_payload(Axis::Motor, &motor_header(), &[], 0);
        feed(&mut c, reply(MOTOR_TABLE, &p, false), now);
        assert!(matches!(c.outcome(), Some(Err(Failure::Invalid(_)))));
    }

    #[test]
    fn read_table_inspects_output_shaft_without_starting_calibration() {
        let now = Instant::now();
        let mut c = Calibration::read_table(esc(), Pair(1, 0), Axis::Output).unwrap();
        let first = sent(&c.begin(now));
        assert_eq!(
            (first.set, first.command, first.payload),
            (1, 8, vec![0, 0, 0, 1, 1])
        );
        let header = Header::Output {
            p6: 3,
            p7: true,
            coefficients: [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7],
        };
        let points: Vec<f32> = (0..40).map(|i| i as f32 * 0.001).collect();
        let next = sent(
            &feed(
                &mut c,
                reply(
                    OUTPUT_TABLE,
                    &page_payload(Axis::Output, &header, &points, 0),
                    false,
                ),
                now,
            )
            .unwrap(),
        );
        assert_eq!((next.command, next.payload), (8, vec![32, 0, 0, 1, 1]));
        assert_eq!(
            feed(
                &mut c,
                reply(
                    OUTPUT_TABLE,
                    &page_payload(Axis::Output, &header, &points, 32),
                    false
                ),
                now,
            ),
            Some(Step::Finished)
        );
        let Some(Ok(table)) = c.outcome() else {
            panic!()
        };
        assert_eq!(table.header, header);
        assert_eq!(table.points, points);
    }
}
