//! Model-specific calibration and identification on the legacy protocol
//! (docs/protocol/can-protocol.md#校正と補助コマンド, docs/protocol/firmware-and-models.md#dmtool-の機種選択と方式判定).
//!
//! DMTool chooses these paths by the model the operator selects, after the
//! protocol detection found no V0 reply. Only F12 / 6012 calibration reports
//! over CAN; the other requests are sent once and define no reply.
use super::{Procedure, Step};
use can::{Format, Frame, Id, StandardId};
use std::{
    f32::consts::TAU,
    fmt,
    time::{Duration, Instant},
};

/// The models of DMTool's special selection, numbered as there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Model {
    #[default]
    Normal = 0,
    H6215 = 1,
    F12 = 2,
    M6216 = 3,
    M3816 = 4,
}

impl Model {
    pub const ALL: [Self; 5] = [
        Self::Normal,
        Self::H6215,
        Self::F12,
        Self::M6216,
        Self::M3816,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "Standard",
            Self::H6215 => "H6215",
            Self::F12 => "F12 / 6012",
            Self::M6216 => "6216",
            Self::M3816 => "3816",
        }
    }

    /// The CAN request of legacy identification, if the model has one.
    /// The others identify over UART.
    pub fn identification(self) -> Option<Frame> {
        let data = match self {
            Self::F12 => IDENTIFY_6012,
            Self::H6215 => IDENTIFY_H6215,
            _ => return None,
        };
        Some(Frame::classic(StandardId::MAX, &data).expect("eight bytes"))
    }

    /// The CAN calibration of the model on the legacy protocol. Standard,
    /// 6216 and 3816 calibrate over UART.
    pub fn calibration(self) -> Option<LegacyCalibration> {
        match self {
            Self::F12 => Some(LegacyCalibration::Reported),
            Self::H6215 => Some(LegacyCalibration::Request),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyCalibration {
    /// `55 5A` / `55 5C` with progress, angles and table on 0x7FE.
    Reported,
    /// One `66` request without a defined reply.
    Request,
}

/// DMTool sends these with the motor ID fixed to 1.
const IDENTIFY_6012: [u8; 8] = [0x01, 0x00, 0x55, 0x5b, 0x01, 0, 0, 0];
const IDENTIFY_H6215: [u8; 8] = [0x01, 0x00, 0x99, 0, 0, 0, 0, 0];

/// The H6215 calibration request.
pub fn calibration_6215(esc: StandardId) -> Frame {
    let [lo, hi] = esc.as_raw().to_le_bytes();
    Frame::classic(StandardId::MAX, &[lo, hi, 0x66, 0, 0, 0, 0, 0]).expect("eight bytes")
}

/// Sends one frame and finishes; the motor defines no reply to it.
pub struct Request {
    frame: Frame,
    sent: bool,
}

impl Request {
    pub fn new(frame: Frame) -> Self {
        Self { frame, sent: false }
    }

    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    pub fn sent(&self) -> bool {
        self.sent
    }
}

impl Procedure for Request {
    fn begin(&mut self, _: Instant) -> Step {
        Step::Send(vec![self.frame.clone()], Duration::ZERO)
    }

    fn receive(&mut self, _: &Frame, _: Instant) -> Option<Step> {
        None
    }

    fn expire(&mut self, _: Instant) -> Step {
        self.sent = true;
        Step::Finished
    }
}

const REPLY: StandardId = StandardId::new(0x7fe).unwrap();
/// DMTool stops receiving after about this long.
pub const LIMIT: Duration = Duration::from_secs(30);
/// Output-shaft data may end at index 3F without an end mark.
const SETTLE: Duration = Duration::from_millis(200);
const LAST_OUTPUT_INDEX: u8 = 0x3f;
const END: u8 = 0xff;
const ANGLE: f32 = TAU / 65536.;
const KEPT_SAMPLES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// `55 5A`.
    Motor,
    /// `55 5C`.
    Output,
}

impl Axis {
    fn mark(self) -> u8 {
        match self {
            Self::Motor => 0x5a,
            Self::Output => 0x5c,
        }
    }

    /// The motor side reports its last angle and table values signed.
    fn value(self, lo: u8, hi: u8) -> f32 {
        let raw = u16::from_le_bytes([lo, hi]);
        let counts = match self {
            Self::Motor => f32::from(raw as i16),
            Self::Output => f32::from(raw),
        };
        counts * ANGLE
    }
}

/// The 6012 calibration request on 0x7FF.
pub fn calibration_6012(esc: StandardId, axis: Axis) -> Frame {
    let [lo, hi] = esc.as_raw().to_le_bytes();
    Frame::classic(StandardId::MAX, &[lo, hi, 0x55, axis.mark(), 0x01, 0, 0, 0])
        .expect("eight bytes")
}

/// The three angles of a `02` report in radians, in wire order.
pub type Angles = [f32; 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// Values by index; indices never reported stay None.
    pub points: Vec<Option<f32>>,
    /// The last progress value reported.
    pub progress: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Nothing on 0x7FE within the limit.
    NoReply,
    /// Reports arrived, but no end within the limit.
    Unfinished,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoReply => "no report on 0x7FE",
            Self::Unfinished => "no end of the calibration data",
        })
    }
}

/// F12 / 6012 encoder calibration: one request, then reports on 0x7FE
/// until index FF (or, on the output shaft, a pause after index 3F).
pub struct Calibration6012 {
    esc: StandardId,
    axis: Axis,
    started: Option<Instant>,
    heard: bool,
    progress: Option<u16>,
    samples: Vec<Angles>,
    received: usize,
    points: Vec<Option<f32>>,
    settling: bool,
    outcome: Option<Result<Table, Failure>>,
}

impl Calibration6012 {
    pub fn new(esc: StandardId, axis: Axis) -> Self {
        Self {
            esc,
            axis,
            started: None,
            heard: false,
            progress: None,
            samples: vec![],
            received: 0,
            points: vec![],
            settling: false,
            outcome: None,
        }
    }

    pub fn axis(&self) -> Axis {
        self.axis
    }

    pub fn progress(&self) -> Option<u16> {
        self.progress
    }

    /// The most recent angle reports.
    pub fn samples(&self) -> &[Angles] {
        &self.samples
    }

    /// Angle reports since the start, including those no longer kept.
    pub fn received(&self) -> usize {
        self.received
    }

    /// Table points received so far.
    pub fn collected(&self) -> usize {
        self.points.iter().flatten().count()
    }

    pub fn outcome(&self) -> Option<&Result<Table, Failure>> {
        self.outcome.as_ref()
    }

    fn remaining(&self, now: Instant) -> Duration {
        let started = self.started.unwrap_or(now);
        LIMIT.saturating_sub(now - started)
    }

    fn finish(&mut self, outcome: Result<Table, Failure>) -> Step {
        self.outcome = Some(outcome);
        Step::Finished
    }

    fn table(&mut self) -> Table {
        Table {
            points: std::mem::take(&mut self.points),
            progress: self.progress,
        }
    }

    fn report(&mut self, d: &[u8], now: Instant) -> Option<Step> {
        self.heard = true;
        self.settling = false;
        match d[1] {
            0x01 => {
                self.progress = Some(match self.axis {
                    Axis::Motor => u16::from_le_bytes([d[2], d[3]]),
                    Axis::Output => u16::from(d[2]),
                });
            }
            0x02 => {
                let unsigned = |i: usize| f32::from(u16::from_le_bytes([d[i], d[i + 1]])) * ANGLE;
                if self.samples.len() == KEPT_SAMPLES {
                    self.samples.remove(0);
                }
                self.samples
                    .push([unsigned(2), unsigned(4), self.axis.value(d[6], d[7])]);
                self.received += 1;
            }
            0x03 if d[2] == END => {
                let table = self.table();
                return Some(self.finish(Ok(table)));
            }
            0x03 => {
                let index = usize::from(d[2]);
                if self.points.len() <= index {
                    self.points.resize(index + 1, None);
                }
                self.points[index] = Some(self.axis.value(d[3], d[4]));
                if self.axis == Axis::Output && d[2] == LAST_OUTPUT_INDEX {
                    self.settling = true;
                    return Some(Step::Wait(SETTLE));
                }
            }
            _ => return None,
        }
        Some(Step::Wait(self.remaining(now)))
    }
}

impl Procedure for Calibration6012 {
    fn begin(&mut self, now: Instant) -> Step {
        self.started = Some(now);
        Step::Send(vec![calibration_6012(self.esc, self.axis)], LIMIT)
    }

    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step> {
        if self.outcome.is_some()
            || frame.id() != Id::Standard(REPLY)
            || frame.format() != Format::Classic
        {
            return None;
        }
        let d = frame.data();
        if d.len() < 8 || d[0] != self.axis.mark() {
            return None;
        }
        self.report(d, now)
    }

    fn expire(&mut self, now: Instant) -> Step {
        if self.settling {
            let table = self.table();
            return self.finish(Ok(table));
        }
        if self.remaining(now) > Duration::ZERO {
            return Step::Wait(self.remaining(now));
        }
        let failure = if self.heard {
            Failure::Unfinished
        } else {
            Failure::NoReply
        };
        self.finish(Err(failure))
    }
}

/// A report frame as the motor sends it on 0x7FE.
pub fn report_frame(axis: Axis, kind: u8, bytes: [u8; 6]) -> Frame {
    let mut data = vec![axis.mark(), kind];
    data.extend_from_slice(&bytes);
    Frame::classic(REPLY, &data).expect("eight bytes")
}

/// The wire counts of an angle in radians.
pub fn counts(axis: Axis, radians: f32) -> [u8; 2] {
    let n = (radians / ANGLE).round();
    match axis {
        Axis::Motor => (n as i16).to_le_bytes(),
        Axis::Output => (n as u16).to_le_bytes(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn esc() -> StandardId {
        StandardId::new(0x11).unwrap()
    }

    #[test]
    fn requests_match_the_documented_bytes() {
        assert_eq!(
            calibration_6012(esc(), Axis::Motor).data(),
            [0x11, 0, 0x55, 0x5a, 1, 0, 0, 0]
        );
        assert_eq!(
            calibration_6012(esc(), Axis::Output).data(),
            [0x11, 0, 0x55, 0x5c, 1, 0, 0, 0]
        );
        assert_eq!(
            calibration_6215(esc()).data(),
            [0x11, 0, 0x66, 0, 0, 0, 0, 0]
        );
        let id = Model::F12.identification().unwrap();
        assert_eq!(id.id(), Id::Standard(StandardId::MAX));
        assert_eq!(id.data(), [1, 0, 0x55, 0x5b, 1, 0, 0, 0]);
        assert_eq!(
            Model::H6215.identification().unwrap().data(),
            [1, 0, 0x99, 0, 0, 0, 0, 0]
        );
        for model in [Model::Normal, Model::M6216, Model::M3816] {
            assert!(model.identification().is_none() && model.calibration().is_none());
        }
    }

    #[test]
    fn motor_side_reports_progress_signed_angles_and_a_table() {
        let now = Instant::now();
        let mut c = Calibration6012::new(esc(), Axis::Motor);
        let Step::Send(frames, LIMIT) = c.begin(now) else {
            panic!()
        };
        assert_eq!(frames.len(), 1);
        let report = |kind, b| report_frame(Axis::Motor, kind, b);
        // Another mark or ID is not this calibration.
        assert_eq!(c.receive(&report_frame(Axis::Output, 1, [9; 6]), now), None);
        c.receive(&report(1, [0x2c, 0x01, 0, 0, 0, 0]), now);
        assert_eq!(c.progress(), Some(300));
        c.receive(&report(2, [0, 0x40, 0, 0x80, 0xff, 0xff]), now);
        let [a, b, e] = c.samples()[0];
        assert!((a - TAU / 4.).abs() < 1e-6 && (b - TAU / 2.).abs() < 1e-6);
        assert!((e + ANGLE).abs() < 1e-9, "the third angle is signed");
        let [lo, hi] = counts(Axis::Motor, -0.01);
        c.receive(&report(3, [0, lo, hi, 0, 0, 0]), now);
        c.receive(&report(3, [2, 0x10, 0, 0, 0, 0]), now);
        assert_eq!(c.collected(), 2);
        assert_eq!(
            c.receive(&report(3, [END, 0, 0, 0, 0, 0]), now),
            Some(Step::Finished)
        );
        let Some(Ok(table)) = c.outcome() else {
            panic!()
        };
        assert_eq!(table.points.len(), 3);
        assert!((table.points[0].unwrap() + 0.01).abs() < ANGLE);
        assert_eq!(table.points[1], None);
        assert_eq!(table.progress, Some(300));
    }

    #[test]
    fn output_shaft_is_unsigned_and_ends_after_index_3f() {
        let now = Instant::now();
        let mut c = Calibration6012::new(esc(), Axis::Output);
        c.begin(now);
        let report = |kind, b| report_frame(Axis::Output, kind, b);
        c.receive(&report(1, [55, 0x77, 0, 0, 0, 0]), now);
        assert_eq!(c.progress(), Some(55), "one progress byte");
        c.receive(&report(2, [0, 0, 0, 0, 0xff, 0xff]), now);
        assert!(
            c.samples()[0][2] > TAU - 0.01,
            "the third angle is unsigned"
        );
        assert_eq!(
            c.receive(&report(3, [0x3f, 1, 0, 0, 0, 0]), now),
            Some(Step::Wait(SETTLE))
        );
        assert_eq!(c.expire(now), Step::Finished);
        let Some(Ok(table)) = c.outcome() else {
            panic!()
        };
        assert_eq!(table.points.len(), 64);
    }

    #[test]
    fn silence_and_unfinished_data_are_failures() {
        let now = Instant::now();
        let mut c = Calibration6012::new(esc(), Axis::Motor);
        c.begin(now);
        assert!(matches!(
            c.expire(now + Duration::from_secs(1)),
            Step::Wait(_)
        ));
        assert_eq!(c.expire(now + LIMIT), Step::Finished);
        assert_eq!(c.outcome(), Some(&Err(Failure::NoReply)));

        let mut c = Calibration6012::new(esc(), Axis::Motor);
        c.begin(now);
        c.receive(&report_frame(Axis::Motor, 1, [1, 0, 0, 0, 0, 0]), now);
        c.expire(now + LIMIT);
        assert_eq!(c.outcome(), Some(&Err(Failure::Unfinished)));
    }

    #[test]
    fn a_request_is_sent_once() {
        let now = Instant::now();
        let mut r = Request::new(calibration_6215(esc()));
        assert_eq!(
            r.begin(now),
            Step::Send(vec![calibration_6215(esc())], Duration::ZERO)
        );
        assert!(!r.sent());
        assert_eq!(r.expire(now), Step::Finished);
        assert!(r.sent());
    }
}
