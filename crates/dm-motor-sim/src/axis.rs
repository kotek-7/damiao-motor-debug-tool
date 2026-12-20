use crate::physics::{self, Command, Params, Physics};
use can::{Format, Frame, Id, StandardId};
use dm_motor::maintenance::{
    self, Status, calibration,
    identification::Identified,
    modulation,
    parameter::{self as v0param, Ack, Entry, Field, Value},
    special, sweep,
};
use dm_motor::v0::{self, DeviceInfo, FLAG_BOOT, Message, Pair, Reassembler};
use dm_motor::{Mode, Register};
use std::{
    collections::BTreeMap,
    f32::consts::TAU,
    time::{Duration, Instant},
};

/// The device name the simulated bootloader expects as project name.
const PROJECT: &str = "SIM-MOTOR";
const SILENT: &[u8] = b"SIM-SILENT";
/// How long identification and calibration report that they are running.
const RUNNING: Duration = Duration::from_secs(3);
const IDENTIFIED: Identified = Identified {
    dead_voltage: 0.25,
    resistance: 0.85,
    inductance: 0.000345,
    flux: 0.0045,
    damping: 0.000093,
    inertia: 0.000018,
    pole_pairs: 14.,
    friction_positive: 0.02,
    friction_negative: -0.02,
    electrical_direction: 1,
};

fn calibration_error(angle: f32) -> f32 {
    0.004 * (7. * angle).sin() + 0.001 * angle.cos()
}

/// Second-order frequency response with flagged high-frequency points so both
/// the Bode curve and rejected-point markers can be exercised.
fn simulated_sweep_point(cfg: sweep::Config, index: u32) -> sweep::Point {
    let frac = if cfg.count <= 1 {
        0.
    } else {
        index as f32 / (cfg.count - 1) as f32
    };
    let ratio = (cfg.end_hz / cfg.start_hz).max(1.);
    let freq = cfg.start_hz * ratio.powf(frac);
    let wn = match cfg.target {
        sweep::Loop::Current => 180.,
        sweep::Loop::Velocity => 60.,
        sweep::Loop::Position => 25.,
    };
    let zeta = 0.55f32;
    let r = freq / wn;
    let re = 1. - r * r;
    let im = 2. * zeta * r;
    let mag = 1. / (re * re + im * im).sqrt();
    let magnitude_db = 20. * mag.log10();
    let phase_deg = -im.atan2(re).to_degrees();
    let status = if cfg.count >= 8 && index == cfg.count - 2 {
        sweep::PointStatus::SolveFailed
    } else if cfg.count >= 4 && index == cfg.count - 1 {
        sweep::PointStatus::CurrentLimit
    } else {
        sweep::PointStatus::Valid(1)
    };
    sweep::Point {
        requested: index,
        reported_index: index,
        frequency_hz: freq,
        magnitude_db,
        phase_deg,
        status,
    }
}

/// The rotor turns twice per second while calibrating.
fn calibration_sample(elapsed: f32) -> calibration::Sample {
    let reference = (elapsed * 2. * TAU).rem_euclid(TAU);
    let error = calibration_error(reference);
    calibration::Sample {
        reference,
        feedback: (reference - error).rem_euclid(TAU),
        error,
        flags: 1,
    }
}

/// A V0 parameter. Writes outside `range` or to read-only keys fail with
/// result 1 and a detail naming the reason.
struct Parameter {
    name: &'static str,
    unit: &'static str,
    default: Value,
    value: Value,
    range: Option<(f64, f64)>,
}

const READ_ONLY: i32 = 1;
const OUT_OF_RANGE: i32 = 2;
const WRONG_TYPE: i32 = 3;

fn parameter(
    name: &'static str,
    unit: &'static str,
    default: Value,
    range: Option<(f64, f64)>,
) -> Parameter {
    Parameter {
        name,
        unit,
        default,
        value: default,
        range,
    }
}

/// Keys 0–8 exist; key 9 answers with an unknown type code.
fn v0_parameters() -> BTreeMap<u32, Parameter> {
    BTreeMap::from([
        (
            0,
            parameter("under_voltage", "V", Value::F32(15.), Some((10., 60.))),
        ),
        (
            1,
            parameter("over_voltage", "V", Value::F32(52.), Some((10., 60.))),
        ),
        (2, parameter("ctrl_mode", "", Value::U8(3), Some((1., 7.)))),
        (3, parameter("pole_pairs", "", Value::U8(14), None)),
        (
            4,
            parameter("speed_kp", "", Value::F32(0.01), Some((0., 10.))),
        ),
        (
            5,
            parameter("speed_ki", "", Value::F32(0.002), Some((0., 10.))),
        ),
        (6, parameter("direction", "", Value::I8(1), Some((-1., 1.)))),
        (
            7,
            parameter("timeout", "ms", Value::U32(0), Some((0., 60000.))),
        ),
        (
            8,
            parameter(
                "zero_offset",
                "cnt",
                Value::I32(-1200),
                Some((-32768., 32767.)),
            ),
        ),
    ])
}

fn number(value: Value) -> f64 {
    match value {
        Value::F32(v) => f64::from(v),
        Value::U8(v) => f64::from(v),
        Value::I8(v) => f64::from(v),
        Value::U32(v) => f64::from(v),
        Value::I32(v) => f64::from(v),
    }
}

/// An image received by the simulated V0 bootloader.
struct Upgrade {
    length: usize,
    version: u32,
    silent: bool,
    data: Vec<u8>,
}

/// How a simulated motor answers the protocol detection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaks {
    Legacy,
    /// Legacy commands and V0 at this destination pair.
    V0(Pair),
    /// Only the bootloader answers, on 0x7FD with the boot flag.
    Boot,
}

/// One simulated DAMIAO motor. Registers live only while this instance runs.
/// Unknown RIDs remain unanswered.
pub struct Axis {
    speaks: Speaks,
    /// The V0 pair the application answers at after an update.
    home: Pair,
    application: u32,
    identifying: Option<Instant>,
    calibrating: Option<(calibration::Axis, Instant)>,
    modulating: Option<(calibration::Axis, Instant)>,
    sweeping: Option<(sweep::Config, Instant)>,
    upgrade: Option<Upgrade>,
    /// Block bytes of a legacy update in progress.
    legacy_upgrade: Option<Vec<u8>>,
    parser: Reassembler,
    parameters: BTreeMap<u32, Parameter>,
    registers: BTreeMap<u8, [u8; 4]>,
    answers_status: bool,
    enabled: bool,
    physics: Physics,
    moved: Instant,
}

impl Axis {
    pub fn new(esc: u32, master: u32, mode: Mode) -> Self {
        let mut registers: BTreeMap<u8, [u8; 4]> = (0..=37).map(|rid| (rid, [0; 4])).collect();
        for (rid, v) in [
            (4, physics::DEFAULT_ACC),
            (5, physics::DEFAULT_DEC),
            (6, physics::DEFAULT_MAX_SPD),
            (11, physics::DEFAULT_DAMP),
            (12, physics::DEFAULT_INERTIA),
            (20, physics::DEFAULT_GEAR),
            (21, physics::DEFAULT_PMAX),
            (22, physics::DEFAULT_VMAX),
            (23, physics::DEFAULT_TMAX),
            (24, 1000.),
            (25, physics::DEFAULT_KP_ASR),
            (26, physics::DEFAULT_KI_ASR),
            (27, physics::DEFAULT_KP_APR),
            (28, physics::DEFAULT_KI_APR),
        ] {
            registers.insert(rid, v.to_le_bytes());
        }
        for (rid, v) in [(7, master), (8, esc), (10, mode as u32), (35, 4)] {
            registers.insert(rid, v.to_le_bytes());
        }
        Self {
            speaks: Speaks::Legacy,
            home: Pair(1, 0),
            application: 0x0302_0005,
            identifying: None,
            calibrating: None,
            modulating: None,
            sweeping: None,
            upgrade: None,
            legacy_upgrade: None,
            parser: Reassembler::default(),
            parameters: v0_parameters(),
            registers,
            answers_status: true,
            enabled: false,
            physics: Physics::default(),
            moved: Instant::now(),
        }
    }

    pub fn set_register(&mut self, rid: u8, raw: [u8; 4]) -> &mut Self {
        self.registers.insert(rid, raw);
        self
    }

    pub fn with_register(mut self, rid: u8, raw: [u8; 4]) -> Self {
        self.set_register(rid, raw);
        self
    }

    pub fn set_answers_status(&mut self, answers: bool) -> &mut Self {
        self.answers_status = answers;
        self
    }

    pub fn with_answers_status(mut self, answers: bool) -> Self {
        self.set_answers_status(answers);
        self
    }

    pub fn set_speaks(&mut self, speaks: Speaks) -> &mut Self {
        self.speaks = speaks;
        self
    }

    pub fn with_speaks(mut self, speaks: Speaks) -> Self {
        self.set_speaks(speaks);
        self
    }

    /// Process one received CAN frame and return all reply frames produced by
    /// this motor.
    pub fn receive_frame(&mut self, frame: &Frame) -> Vec<Frame> {
        let Id::Standard(id) = frame.id() else {
            return vec![];
        };
        if frame.format() != Format::Classic {
            return vec![];
        }
        if let Some(frames) = self.receive_legacy_update(id.as_raw(), frame.data()) {
            return frames;
        }
        if let Some(frames) = self.receive_legacy_special(id.as_raw(), frame.data()) {
            return frames;
        }
        let mut replies = vec![];
        if let Some((master, data)) = self.receive_legacy(id.as_raw(), frame.data()) {
            replies.push(Frame::classic(master, &data).unwrap());
        }
        replies.extend(self.receive_v0(id.as_raw(), frame.data()));
        replies
    }

    /// Advance mechanical and thermal dynamics up to `now` even when no frames arrive.
    pub fn tick(&mut self, now: Instant) {
        self.advance_to(now);
    }

    fn number(&self, rid: u8) -> u32 {
        self.registers
            .get(&rid)
            .copied()
            .map_or(0, u32::from_le_bytes)
    }
    fn float_register(&self, rid: u8) -> f32 {
        self.registers
            .get(&rid)
            .copied()
            .map_or(0.0, f32::from_le_bytes)
    }
    fn params(&self) -> Params {
        Params {
            pmax: self.float_register(21),
            vmax: self.float_register(22),
            tmax: self.float_register(23),
            kp_max: self.float_register(39),
            kd_max: self.float_register(40),
            damp: self.float_register(11),
            inertia: self.float_register(12),
            acc: self.float_register(4),
            dec_mag: 0.0,
            max_spd: self.float_register(6),
            kp_asr: self.float_register(25),
            ki_asr: self.float_register(26),
            kp_apr: self.float_register(27),
            ki_apr: self.float_register(28),
            gear: self.float_register(20),
        }
        .sanitized(self.float_register(5))
    }
    fn advance_to(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.moved).as_secs_f32();
        if now > self.moved {
            self.moved = now;
        }
        let params = self.params();
        self.physics.step(dt, self.enabled, &params);
    }
    fn apply(&mut self, mode: Mode, data: &[u8]) {
        let float = |i: usize| {
            data.get(i..i + 4)
                .map_or(0., |b| f32::from_le_bytes(b.try_into().unwrap()))
        };
        let u16_at = |i: usize| {
            data.get(i..i + 2)
                .map_or(0u16, |b| u16::from_le_bytes(b.try_into().unwrap()))
        };
        let params = self.params();
        match mode {
            Mode::Mit if data.len() == 8 => {
                let word = u64::from_be_bytes(data.try_into().unwrap());
                let signed = |shift: u32, bits: u32, limit: f32| {
                    let max = (1u64 << bits) - 1;
                    (2. * ((word >> shift) & max) as f32 / max as f32 - 1.) * limit
                };
                let unsigned = |shift: u32, bits: u32, limit: f32| {
                    let max = (1u64 << bits) - 1;
                    (((word >> shift) & max) as f32 / max as f32) * limit
                };
                self.physics.set_command(Command::Mit {
                    position: signed(48, 16, params.pmax),
                    velocity: signed(36, 12, params.vmax),
                    kp: unsigned(24, 12, params.kp_max),
                    kd: unsigned(12, 12, params.kd_max),
                    torque: signed(0, 12, params.tmax),
                });
            }
            Mode::PositionVelocity | Mode::Csp => {
                self.physics.set_command(Command::PositionVelocity {
                    position: float(0),
                    max_speed: float(4),
                });
            }
            Mode::Pvt => {
                self.physics.set_command(Command::Pvt {
                    position: float(0),
                    max_speed: f32::from(u16_at(4)) / 100.0,
                    torque_fraction: f32::from(u16_at(6)) / 10000.0,
                });
            }
            Mode::Velocity | Mode::Csv => {
                self.physics
                    .set_command(Command::Velocity { velocity: float(0) });
            }
            Mode::Cst => {
                self.physics
                    .set_command(Command::Torque { torque: float(0) });
            }
            Mode::Mit => {}
        }
    }
    fn feedback(&self) -> [u8; 8] {
        let params = self.params();
        let code = |v: f32, limit: f32, max: f32| {
            ((v.clamp(-limit, limit) / limit + 1.) / 2. * max).round() as u16
        };
        let pos = physics::wrap_position(self.physics.position(), params.pmax);
        let p = code(pos, params.pmax, 65535.);
        // Real motors continue reporting actual shaft velocity while coasting after disable.
        let v = code(self.physics.velocity(), params.vmax, 4095.);
        let torque = if self.enabled {
            self.physics.torque()
        } else {
            0.0
        };
        let t = code(torque, params.tmax, 4095.);
        let [hi, lo] = p.to_be_bytes();
        [
            u8::from(self.enabled) << 4 | (self.number(8) & 15) as u8,
            hi,
            lo,
            (v >> 4) as u8,
            ((v & 15) as u8) << 4 | (t >> 8) as u8,
            t as u8,
            self.physics.mos_celsius(),
            self.physics.winding_celsius(),
        ]
    }
    fn configure(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        match *data {
            [_, _, 0xcc, 0, ..] if self.answers_status => Some(self.feedback().to_vec()),
            [lo, hi, 0x33, rid, 0, 0, 0, 0] => {
                Some([&[lo, hi, 0x33, rid], &self.registers.get(&rid)?[..]].concat())
            }
            [_, _, 0x55, rid, a, b, c, d] => {
                Register::find(rid).filter(|r| r.writable)?;
                *self.registers.get_mut(&rid)? = [a, b, c, d];
                if rid == 10 {
                    // V13+: switching control mode clears any held drive setpoint.
                    self.physics.clear_command();
                }
                Some(data.to_vec())
            }
            [lo, hi, 0xaa, ..] => Some(vec![lo, hi, 0xaa, 1, 0, 0, 0, 0]),
            _ => None,
        }
    }
    fn device_info(&self) -> DeviceInfo {
        DeviceInfo {
            hardware: 0x0100_0000,
            bootloader: 0x0102_0000,
            application: if self.speaks == Speaks::Boot {
                u32::MAX
            } else {
                self.application
            },
            hardware_info: "SIM-HW".into(),
            device_info: PROJECT.into(),
        }
    }
    /// Frames answering a V0 request. Replies go to the requesting pair.
    fn receive_v0(&mut self, id: u16, data: &[u8]) -> Vec<Frame> {
        let esc = StandardId::new(self.number(8) as u16).unwrap_or(StandardId::ZERO);
        let (reply_id, flags, owned) = match self.speaks {
            Speaks::V0(pair) if Some(id) == v0::request_id(esc).map(|i| i.as_raw()) => {
                (0x7b0 + (esc.as_raw() & 0xff), 0, Some(pair))
            }
            Speaks::Boot if id == v0::BOOT_ID.as_raw() => (0x7fd, FLAG_BOOT, None),
            _ => return vec![],
        };
        let Some(reply_id) = StandardId::new(reply_id) else {
            return vec![];
        };
        let mut frames = vec![];
        for request in self.parser.feed(data, Instant::now()) {
            if owned.is_some_and(|p| p != request.destination) {
                continue;
            }
            let command = (request.set, request.command);
            let payload = if owned.is_some() {
                self.application_reply(command, &request.payload)
            } else {
                self.bootloader_reply(command, &request.payload)
            };
            let Some(payload) = payload else {
                continue;
            };
            let reply = Message {
                flags,
                source: owned.unwrap_or(request.destination),
                destination: request.source,
                set: request.set,
                command: request.command,
                payload,
            };
            frames.extend(reply.frames(reply_id).into_iter().flatten());
        }
        frames
    }
    /// Identification finishes and motor-side calibration succeeds after a
    /// few seconds. Output-shaft calibration ends abnormally to show a failure.
    fn application_reply(&mut self, command: (u8, u8), p: &[u8]) -> Option<Vec<u8>> {
        use maintenance::{calibration as cal, identification as id, update};
        let now = Instant::now();
        match command {
            v0::DEVICE_INFO => Some(self.device_info().encode()),
            update::REQUEST => Some(vec![0]),
            update::REBOOT => {
                self.speaks = Speaks::Boot;
                Some(vec![0])
            }
            id::START => {
                self.identifying = Some(now);
                Some(vec![0])
            }
            id::STATE => {
                let Some(since) = self.identifying else {
                    return Some(IDENTIFIED.encode(Status(5)));
                };
                let status = if now - since < RUNNING {
                    Status::RUNNING
                } else {
                    Status(0)
                };
                Some(IDENTIFIED.encode(status))
            }
            cal::START => {
                let axis = match p.first() {
                    Some(0) => cal::Axis::Motor,
                    _ => cal::Axis::Output,
                };
                self.calibrating = Some((axis, now));
                Some(vec![0])
            }
            cal::PROGRESS => {
                let Some((axis, since)) = self.calibrating else {
                    return Some(vec![5; 14]);
                };
                let elapsed = (now - since).as_secs_f32();
                if axis == cal::Axis::Output && elapsed > 1.5 {
                    let mut abnormal = vec![1; 14];
                    abnormal.extend_from_slice(&(-2i32).to_le_bytes());
                    return Some(abnormal);
                }
                if now - since >= RUNNING {
                    return Some(cal::progress_payload(Status(4), calibration_sample(0.)));
                }
                Some(cal::progress_payload(
                    Status::RUNNING,
                    calibration_sample(elapsed),
                ))
            }
            v0param::READ => {
                Some(self.read_parameter(u32::from_le_bytes(p.get(..4)?.try_into().ok()?)))
            }
            v0param::WRITE => {
                let key = u32::from_le_bytes(p.get(..4)?.try_into().ok()?);
                let code = u32::from_le_bytes(p.get(4..8)?.try_into().ok()?);
                let raw: [u8; 4] = p.get(8..12)?.try_into().ok()?;
                let (status, detail) = self.write_parameter(key, Field { code, raw });
                let mut reply = vec![status];
                reply.extend_from_slice(&detail.to_le_bytes());
                reply.resize(13, 0);
                Some(reply)
            }
            v0param::SAVE => Some(vec![0; 5]),
            v0param::RESET => {
                for parameter in self.parameters.values_mut() {
                    parameter.value = parameter.default;
                }
                Some(vec![0; 5])
            }
            cal::MOTOR_TABLE => {
                let index = usize::from(u16::from_le_bytes([*p.first()?, *p.get(1)?]));
                let points: Vec<f32> = (0..64)
                    .map(|i| calibration_error(i as f32 / 64. * TAU))
                    .collect();
                let header = cal::Header::Motor {
                    effective_length: 64,
                    angle_offset: 0.42,
                    electrical_offset: 1.57,
                };
                Some(cal::page_payload(cal::Axis::Motor, &header, &points, index))
            }
            cal::OUTPUT_TABLE => {
                let index = usize::from(u16::from_le_bytes([*p.first()?, *p.get(1)?]));
                let points: Vec<f32> = (0..64)
                    .map(|i| {
                        let a = i as f32 / 64. * TAU;
                        0.0025 * (2. * a).sin() + 0.0008 * (5. * a).cos()
                    })
                    .collect();
                let header = cal::Header::Output {
                    p6: 1,
                    p7: true,
                    coefficients: [0.001, -0.0005, 0.0025, 0., 0.0008, 0., 0.],
                };
                Some(cal::page_payload(
                    cal::Axis::Output,
                    &header,
                    &points,
                    index,
                ))
            }
            modulation::START => {
                if p.len() < 5 {
                    return None;
                }
                let output = u32::from_le_bytes(p[1..5].try_into().ok()?) != 0;
                let axis = if output {
                    cal::Axis::Output
                } else {
                    cal::Axis::Motor
                };
                self.modulating = Some((axis, now));
                Some(modulation::reply_payload(Status(0), 0).to_vec())
            }
            modulation::STATE => {
                let Some((axis, since)) = self.modulating else {
                    return Some(modulation::reply_payload(Status(5), 0).to_vec());
                };
                let status = if now - since < Duration::from_millis(600) {
                    Status::RUNNING
                } else {
                    Status(4)
                };
                let detail = i32::from(axis == cal::Axis::Output);
                Some(modulation::reply_payload(status, detail).to_vec())
            }
            sweep::START => {
                let Some(cfg) = sweep::Config::decode(p) else {
                    return Some(0u32.to_le_bytes().to_vec());
                };
                if cfg.validate().is_err() {
                    return Some(0u32.to_le_bytes().to_vec());
                }
                self.sweeping = Some((cfg, now));
                let period = (cfg.count * (cfg.transient_periods + cfg.measure_periods)).max(1);
                Some(period.to_le_bytes().to_vec())
            }
            sweep::STATE => {
                let Some((_, since)) = self.sweeping else {
                    return Some([5, 0, 0, 0, 0].to_vec());
                };
                let status = if now - since < Duration::from_millis(500) {
                    Status::RUNNING
                } else {
                    Status(4)
                };
                Some([status.0, 0, 0, 0, 0].to_vec())
            }
            sweep::POINT => {
                let (cfg, _) = self.sweeping?;
                let index = u32::from_le_bytes(p.get(..4)?.try_into().ok()?);
                if index >= cfg.count {
                    return None;
                }
                Some(simulated_sweep_point(cfg, index).encode().to_vec())
            }
            _ => None,
        }
    }
    fn read_parameter(&self, key: u32) -> Vec<u8> {
        let field = |v: Value| Field {
            code: v.kind() as u32,
            raw: v.bytes(),
        };
        let ack = |status| Ack {
            status: Status(status),
            detail: 0,
        };
        let entry = match self.parameters.get(&key) {
            Some(p) => Entry {
                key,
                ack: ack(0),
                current: field(p.value),
                default: field(p.default),
                name: p.name.into(),
                unit: p.unit.into(),
            },
            None if key == 9 => Entry {
                key,
                ack: ack(0),
                current: Field {
                    code: 7,
                    raw: [1, 2, 3, 4],
                },
                default: Field {
                    code: 7,
                    raw: [0; 4],
                },
                name: "vendor_blob".into(),
                unit: String::new(),
            },
            None => Entry {
                key,
                ack: ack(5),
                current: Field {
                    code: 0,
                    raw: [0; 4],
                },
                default: Field {
                    code: 0,
                    raw: [0; 4],
                },
                name: String::new(),
                unit: String::new(),
            },
        };
        entry.encode()
    }
    fn write_parameter(&mut self, key: u32, field: Field) -> (u8, i32) {
        let Some(parameter) = self.parameters.get_mut(&key) else {
            return (5, 0);
        };
        let Some(value) = field.value().filter(|v| v.kind() == parameter.value.kind()) else {
            return (1, WRONG_TYPE);
        };
        let Some((low, high)) = parameter.range else {
            return (1, READ_ONLY);
        };
        if !(low..=high).contains(&number(value)) {
            return (1, OUT_OF_RANGE);
        }
        parameter.value = value;
        (0, 0)
    }
    /// The bootloader takes images named after this device. `SIM-SILENT`
    /// stops answering during the transfer.
    fn bootloader_reply(&mut self, command: (u8, u8), p: &[u8]) -> Option<Vec<u8>> {
        use maintenance::update;
        match command {
            v0::DEVICE_INFO => Some(self.device_info().encode()),
            update::REQUEST => {
                let request: [u8; 24] = p.get(..24)?.try_into().ok()?;
                let name: Vec<u8> = request[8..]
                    .iter()
                    .copied()
                    .take_while(|b| *b != 0)
                    .collect();
                if name != PROJECT.as_bytes() && name != SILENT {
                    return Some(vec![12]);
                }
                self.upgrade = Some(Upgrade {
                    length: u32::from_le_bytes(request[..4].try_into().unwrap()) as usize,
                    version: u32::from_le_bytes(request[4..8].try_into().unwrap()),
                    silent: name == SILENT,
                    data: vec![],
                });
                Some(vec![0])
            }
            update::BEGIN => Some(vec![u8::from(self.upgrade.is_none())]),
            update::DATA => {
                let upgrade = self.upgrade.as_mut()?;
                let seq = p.get(..4)?;
                let n = usize::from(u16::from_le_bytes([*p.get(4)?, *p.get(5)?]));
                if upgrade.silent && upgrade.data.len() >= 2 * update::CHUNK {
                    return None;
                }
                upgrade.data.extend_from_slice(p.get(6..6 + n)?);
                Some([&[0], seq].concat())
            }
            update::FINISH => {
                let upgrade = self.upgrade.as_ref()?;
                let digest = maintenance::image::Image::new(upgrade.data.clone())
                    .map(|i| i.digest().to_vec())
                    .unwrap_or_default();
                let intact = upgrade.data.len() == upgrade.length && p.get(..32) == Some(&digest);
                Some(vec![if intact { 0 } else { 9 }])
            }
            update::EXECUTE => {
                let upgrade = self.upgrade.take()?;
                self.speaks = Speaks::V0(self.home);
                self.application = upgrade.version;
                Some(vec![0])
            }
            _ => None,
        }
    }
    /// The legacy CAN update: `Aupgrade`, then `OK` per block and `complete`
    /// after the last. None leaves the frame to the normal handling.
    fn receive_legacy_update(&mut self, id: u16, data: &[u8]) -> Option<Vec<Frame>> {
        use maintenance::legacy;
        let esc = self.number(8) as u16;
        let boot = StandardId::new(0x7fe).unwrap();
        let text = |t: &[u8]| Frame::classic(boot, t).unwrap();
        if id == 0x7ff && *data == legacy::enter_request(StandardId::new(esc)?).data()[..] {
            self.legacy_upgrade = Some(vec![]);
            return Some(vec![text(b"Aupgrade")]);
        }
        let buffer = self.legacy_upgrade.as_mut().filter(|_| id == esc)?;
        buffer.extend_from_slice(data);
        let [0x23, k, 0x23, lo, hi, ..] = buffer[..] else {
            return Some(vec![]);
        };
        let n = usize::from(u16::from_le_bytes([lo, hi]));
        if buffer.len() < n + 6 {
            return Some(vec![]);
        }
        let block: Vec<u8> = buffer.drain(..n + 6).collect();
        if legacy::crc8(&block[5..5 + n]) != block[5 + n] {
            return Some(vec![]);
        }
        if k != 0 {
            return Some(vec![text(b"OK")]);
        }
        self.legacy_upgrade = None;
        Some(vec![text(b"OK"), text(b"complete")])
    }
    /// F12 / 6012 legacy calibration over 0x7FF/0x7FE.
    fn receive_legacy_special(&mut self, id: u16, data: &[u8]) -> Option<Vec<Frame>> {
        if self.speaks == Speaks::Boot || id != 0x7ff {
            return None;
        }
        let esc = StandardId::new(self.number(8) as u16)?;
        let axis = [special::Axis::Motor, special::Axis::Output]
            .into_iter()
            .find(|&a| data == special::calibration_6012(esc, a).data())?;
        let mut frames = Vec::with_capacity(80);
        // Progress reports.
        match axis {
            special::Axis::Motor => {
                frames.push(special::report_frame(axis, 0x01, [50, 0, 0, 0, 0, 0]));
                frames.push(special::report_frame(axis, 0x01, [100, 0, 0, 0, 0, 0]));
            }
            special::Axis::Output => {
                frames.push(special::report_frame(axis, 0x01, [50, 0, 0, 0, 0, 0]));
                frames.push(special::report_frame(axis, 0x01, [100, 0, 0, 0, 0, 0]));
            }
        }
        // Angle samples during calibration.
        for step in 0..8u32 {
            let reference = step as f32 / 8. * TAU;
            let err = calibration_error(reference);
            let feedback = (reference - err).rem_euclid(TAU);
            let [r0, r1] = special::counts(special::Axis::Output, reference);
            let [f0, f1] = special::counts(special::Axis::Output, feedback);
            let [v0, v1] = match axis {
                special::Axis::Motor => special::counts(axis, err),
                special::Axis::Output => special::counts(axis, (reference + err).rem_euclid(TAU)),
            };
            frames.push(special::report_frame(axis, 0x02, [r0, r1, f0, f1, v0, v1]));
        }
        // Table points: 64 entries. Motor ends with FF; output ends after 3F.
        for i in 0..64u8 {
            let angle = f32::from(i) / 64. * TAU;
            let value = match axis {
                special::Axis::Motor => calibration_error(angle),
                special::Axis::Output => (0.01 + calibration_error(angle)).max(0.),
            };
            let [lo, hi] = special::counts(axis, value);
            frames.push(special::report_frame(axis, 0x03, [i, lo, hi, 0, 0, 0]));
        }
        if axis == special::Axis::Motor {
            frames.push(special::report_frame(axis, 0x03, [0xff, 0, 0, 0, 0, 0]));
        }
        Some(frames)
    }
    /// The reply and the response ID in effect when the request arrived.
    fn receive_legacy(&mut self, id: u16, data: &[u8]) -> Option<(StandardId, Vec<u8>)> {
        if self.speaks == Speaks::Boot {
            return None;
        }
        self.advance_to(Instant::now());
        let esc = self.number(8);
        let master = StandardId::new(self.number(7) as u16)?;
        if id == 0x7ff {
            let [lo, hi, ..] = *data else { return None };
            return (u32::from(u16::from_le_bytes([lo, hi])) == esc)
                .then(|| self.configure(data))?
                .map(|reply| (master, reply));
        }
        let mode = Mode::from_register(self.number(10))?;
        if u32::from(id) != esc + 0x100 * (mode as u32 - 1) {
            return None;
        }
        match *data {
            [255, 255, 255, 255, 255, 255, 255, op @ 0xfb..=0xfe] => match op {
                0xfc => {
                    if !self.enabled {
                        self.enabled = true;
                        self.physics.reset_controllers();
                    }
                }
                0xfd => {
                    self.enabled = false;
                    self.physics.clear_command();
                }
                0xfe => self.physics.set_zero_position(),
                _ => {}
            },
            _ if self.enabled => self.apply(mode, data),
            _ => {}
        }
        Some((master, self.feedback().to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bus, Loopback};
    use dm_motor::{Controller, Motor, Protocol, Side};

    fn single_motor(axis: Axis) -> Controller<Loopback> {
        let mut bus = Bus::new();
        bus.add_motor(axis);
        Controller::simulated(Loopback::new(bus))
    }

    fn dm3520_axis() -> Axis {
        Axis::new(1, 0, Mode::Mit)
            .with_answers_status(false)
            .with_register(14, *b"6620")
            .with_register(36, [b'2', 0, 0, 0])
            .with_register(39, [0; 4])
            .with_register(40, [0; 4])
            .with_register(20, 19.2032f32.to_le_bytes())
            .with_register(22, 200f32.to_le_bytes())
    }

    fn detect(speaks: Speaks) -> Protocol {
        let axis = dm3520_axis().with_speaks(speaks);
        let motor = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::ZERO,
        };
        let detection = single_motor(axis).detect(motor, |_| {});
        detection.unwrap().protocol
    }

    #[test]
    fn answers_the_detection_as_configured() {
        assert_eq!(
            detect(Speaks::Legacy),
            Protocol::Legacy {
                application: *b"6620",
                bootloader: [0; 4]
            }
        );
        for pair in v0::DESTINATIONS {
            let Protocol::V0 { side, info } = detect(Speaks::V0(pair)) else {
                panic!("{pair}");
            };
            assert_eq!(side, Side::Normal(pair));
            assert_eq!(v0::version_text(info.application), "3.2.0.5");
        }
        let Protocol::V0 { side, info } = detect(Speaks::Boot) else {
            panic!("boot");
        };
        assert_eq!(side, Side::Boot);
        assert!(info.without_application());
    }

    fn v0_motor() -> (Controller<Loopback>, Motor) {
        let axis = Axis::new(1, 0, Mode::Velocity)
            .with_speaks(Speaks::V0(Pair(1, 0)))
            .with_register(14, *b"sim0")
            .with_register(39, 100f32.to_le_bytes())
            .with_register(40, 100f32.to_le_bytes());
        let motor = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::ZERO,
        };
        (single_motor(axis), motor)
    }

    fn run(bus: &mut Controller<Loopback>, procedure: &mut impl maintenance::Procedure) {
        bus.run(procedure, || false, |_| {}, |_| {}).unwrap();
    }

    #[test]
    fn identifies_and_calibrates_the_motor_side_and_fails_the_output_shaft() {
        use maintenance::identification::Identification;
        let (mut bus, motor) = v0_motor();
        let mut id = Identification::new(motor.esc, Pair(1, 0)).unwrap();
        run(&mut bus, &mut id);
        assert_eq!(id.outcome(), Some(&Ok(IDENTIFIED)));

        let mut cal =
            calibration::Calibration::new(motor.esc, Pair(1, 0), calibration::Axis::Motor).unwrap();
        run(&mut bus, &mut cal);
        let Some(Ok(table)) = cal.outcome() else {
            panic!("{:?}", cal.outcome())
        };
        assert_eq!(table.points.len(), 64);
        assert!(cal.received() > 10);

        let mut cal =
            calibration::Calibration::new(motor.esc, Pair(1, 0), calibration::Axis::Output)
                .unwrap();
        run(&mut bus, &mut cal);
        assert_eq!(
            cal.outcome(),
            Some(&Err(maintenance::Failure::Abnormal {
                status: Status(1),
                detail: Some(-2)
            }))
        );
    }

    #[test]
    fn reads_writes_and_resets_v0_parameters() {
        use v0param::{Exchange, Local, Operation, Reply};
        let (mut bus, motor) = v0_motor();
        let writes = [
            (4, Value::F32(0.5)),
            (0, Value::F32(99.)),
            (3, Value::U8(7)),
            (6, Value::U8(1)),
            (11, Value::U32(1)),
        ];
        let mut x = Exchange::write_and_verify(motor.esc, Pair(1, 0), &writes).unwrap();
        run(&mut bus, &mut x);
        let acks: Vec<_> = x.results()[..5]
            .iter()
            .map(|(_, o)| o.as_ref().unwrap().ack())
            .map(|a| (a.status.0, a.detail))
            .collect();
        assert_eq!(
            acks,
            [
                (0, 0),
                (1, OUT_OF_RANGE),
                (1, READ_ONLY),
                (1, WRONG_TYPE),
                (5, 0)
            ]
        );
        let Ok(Reply::Entry(kp)) = &x.results()[5].1 else {
            panic!()
        };
        assert!(kp.current.holds(Value::F32(0.5)) && kp.default.holds(Value::F32(0.01)));
        assert_eq!(kp.name, "speed_kp");
        let Ok(Reply::Entry(unknown)) = &x.results()[9].1 else {
            panic!()
        };
        assert_eq!(
            unknown.ack.failure().as_deref(),
            Some("not supported by the device")
        );

        let ops = vec![
            Operation::Save,
            Operation::Reset,
            Operation::Read(4),
            Operation::Read(9),
        ];
        let mut x = Exchange::new(motor.esc, Pair(1, 0), ops).unwrap();
        run(&mut bus, &mut x);
        let results = x.results();
        assert!(
            results[..2]
                .iter()
                .all(|(_, o)| o.as_ref().unwrap().ack().succeeded())
        );
        let Ok(Reply::Entry(kp)) = &results[2].1 else {
            panic!()
        };
        assert!(
            kp.current.holds(Value::F32(0.01)),
            "reset restores the default"
        );
        let Ok(Reply::Entry(blob)) = &results[3].1 else {
            panic!()
        };
        assert_eq!(
            (blob.current.kind(), blob.current.to_string().as_str()),
            (None, "type 7 · 01 02 03 04")
        );

        // A legacy-only motor does not answer at all.
        let mut bus = single_motor(dm3520_axis());
        let mut x = Exchange::new(motor.esc, Pair(1, 0), vec![Operation::Read(0)]).unwrap();
        run(&mut bus, &mut x);
        assert_eq!(x.results()[0].1, Err(Local::NoReply));
    }

    fn image(project: &[u8], version: u32) -> maintenance::image::Image {
        let mut bytes: Vec<u8> = (0..3000).map(|i| (i * 7) as u8).collect();
        bytes[8..12].copy_from_slice(&version.to_le_bytes());
        bytes[60..76].fill(0);
        bytes[60..60 + project.len()].copy_from_slice(project);
        maintenance::image::Image::new(bytes).unwrap()
    }

    #[test]
    fn updates_v0_firmware_through_the_bootloader() {
        use maintenance::update::{Failure, Update, Updated};
        let (mut bus, motor) = v0_motor();
        let side = Side::Normal(Pair(1, 0));
        let mut update = Update::new(motor.esc, side, image(b"OTHER", 1))
            .unwrap()
            .unwrap();
        run(&mut bus, &mut update);
        let rejected = Failure::Rejected {
            command: maintenance::update::REQUEST,
            code: 12,
        };
        assert_eq!(update.outcome(), Some(&Err(rejected)));
        assert_eq!(update.attempt(), 3);
        // The device stays in its bootloader and is written from there.
        let mut update = Update::new(
            motor.esc,
            Side::Boot,
            image(PROJECT.as_bytes(), 0x0302_0006),
        )
        .unwrap()
        .unwrap();
        run(&mut bus, &mut update);
        let updated = Updated {
            application: 0x0302_0006,
            image_version: Some(0x0302_0006),
        };
        assert_eq!(update.outcome(), Some(&Ok(updated)));
        let detection = bus.detect(motor, |_| {}).unwrap();
        assert_eq!(detection.v0().unwrap().1.application, 0x0302_0006);
    }

    #[test]
    fn a_silent_bootloader_and_a_cancelled_update_are_not_successes() {
        use maintenance::update::{DATA, Failure, Update};
        let (mut bus, motor) = v0_motor();
        let side = Side::Normal(Pair(1, 0));
        let mut update = Update::new(motor.esc, side, image(SILENT, 1))
            .unwrap()
            .unwrap();
        run(&mut bus, &mut update);
        assert_eq!(update.outcome(), Some(&Err(Failure::NoReply(DATA))));
        let image = image(PROJECT.as_bytes(), 2);
        let mut update = Update::new(motor.esc, Side::Boot, image).unwrap().unwrap();
        let cancelled = bus.run(&mut update, || true, |_| {}, |_| {});
        assert!(matches!(cancelled, Err(maintenance::RunError::Cancelled)));
        assert_eq!(update.outcome(), None);
    }

    #[test]
    fn updates_legacy_firmware_in_blocks() {
        use maintenance::legacy::{BLOCK, LegacyUpdate};
        let mut bus = single_motor(dm3520_axis());
        let motor = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::ZERO,
        };
        let mut update = LegacyUpdate::new(motor, vec![0x5a; BLOCK * 2 + 100]).unwrap();
        run(&mut bus, &mut update);
        let updated = update.outcome().unwrap().as_ref().unwrap();
        assert_eq!(updated.application, *b"6620");
        assert_eq!(update.progress(), (BLOCK * 2 + 100, BLOCK * 2 + 100));
    }

    #[test]
    fn calibrates_6012_motor_side_and_output_shaft_over_legacy_can() {
        let mut bus = single_motor(dm3520_axis());
        let esc = StandardId::new(1).unwrap();
        for axis in [special::Axis::Motor, special::Axis::Output] {
            let mut cal = special::Calibration6012::new(esc, axis);
            run(&mut bus, &mut cal);
            let Some(Ok(table)) = cal.outcome() else {
                panic!("{axis:?}: {:?}", cal.outcome());
            };
            assert_eq!(table.points.len(), 64);
            assert!(table.points.iter().all(Option::is_some));
            assert_eq!(table.progress, Some(100));
            assert_eq!(cal.received(), 8);
        }
        let mut req = special::Request::new(special::Model::F12.identification().unwrap());
        run(&mut bus, &mut req);
        assert!(req.sent());
    }

    #[test]
    fn modulates_encoder_and_inspects_output_shaft_table() {
        let (mut bus, motor) = v0_motor();
        let mut inspect =
            calibration::Calibration::read_table(motor.esc, Pair(1, 0), calibration::Axis::Output)
                .unwrap();
        run(&mut bus, &mut inspect);
        let Some(Ok(table)) = inspect.outcome() else {
            panic!("{:?}", inspect.outcome());
        };
        assert_eq!(table.points.len(), 64);
        assert!(matches!(
            table.header,
            calibration::Header::Output { p7: true, .. }
        ));

        for axis in [calibration::Axis::Motor, calibration::Axis::Output] {
            let mut m = modulation::Modulation::new(motor.esc, Pair(1, 0), axis).unwrap();
            run(&mut bus, &mut m);
            assert_eq!(
                m.outcome(),
                Some(&Ok(modulation::Modulated {
                    axis,
                    detail: i32::from(axis == calibration::Axis::Output),
                }))
            );
        }
    }

    #[test]
    fn runs_frequency_sweep_and_returns_valid_and_flagged_points() {
        let (mut bus, motor) = v0_motor();
        let cfg = sweep::Config {
            target: sweep::Loop::Current,
            start_hz: 10.,
            end_hz: 600.,
            count: 10,
            ..Default::default()
        };
        let mut s = sweep::Sweep::new(motor.esc, Pair(1, 0), cfg)
            .unwrap()
            .unwrap();
        run(&mut bus, &mut s);
        let Some(Ok(swept)) = s.outcome() else {
            panic!("{:?}", s.outcome());
        };
        assert_eq!(swept.points.len(), 10);
        assert_eq!(swept.valid_count(), 8);
        assert_eq!(swept.points[8].status, sweep::PointStatus::SolveFailed);
        assert_eq!(swept.points[9].status, sweep::PointStatus::CurrentLimit);
        assert!(swept.bandwidth_3db_hz().is_some());
    }

    #[test]
    fn can_feedback_wraps_position_coasts_on_disable_and_clears_on_mode_switch() {
        use dm_motor::{Action, Feedback, Limits, Setpoint};
        let mut axis = Axis::new(1, 2, Mode::Velocity);
        let motor = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::new(2).unwrap(),
        };
        let limits = Limits::new(
            physics::DEFAULT_PMAX,
            physics::DEFAULT_VMAX,
            physics::DEFAULT_TMAX,
            physics::DEFAULT_KP_MAX,
            physics::DEFAULT_KD_MAX,
        );
        let decode_pos_vel_torque = |frame: &Frame| {
            let fb = Feedback::decode(frame, &[motor]).unwrap();
            let pos = (2.0 * f32::from(fb.position) / 65535.0 - 1.0) * limits.position;
            let vel = (2.0 * f32::from(fb.velocity) / 4095.0 - 1.0) * limits.velocity;
            let trq = (2.0 * f32::from(fb.torque) / 4095.0 - 1.0) * limits.torque;
            (fb.state, pos, vel, trq, fb.mos_celsius, fb.winding_celsius)
        };

        let enable = motor.action(Mode::Velocity, Action::Enable).unwrap();
        let reply = axis.receive_frame(&enable);
        assert_eq!(decode_pos_vel_torque(&reply[0]).0, 1);

        // Drive at -20 rad/s and advance via tick() so it wraps past -12.5 rad.
        let drive = motor
            .command(Setpoint::Velocity { velocity: -20.0 }, limits)
            .unwrap();
        let _ = axis.receive_frame(&drive);
        let mut t = Instant::now();
        for _ in 0..150 {
            t += Duration::from_millis(10);
            axis.tick(t);
        }
        let fb1 = axis.receive_frame(&motor.status_request());
        let (state1, pos1, vel1, _trq1, mos1, wnd1) = decode_pos_vel_torque(&fb1[0]);
        assert_eq!(state1, 1);
        assert!(vel1 < -15.0, "vel1={vel1}");
        assert!(
            pos1 > -12.3 && pos1 < 12.5,
            "wrapped position must not stick at -12.5, got {pos1}"
        );
        assert!(mos1 >= 25 && wnd1 >= 25);

        // Measure dp/dt matches feedback velocity (away from wrap boundary).
        let t_next = t + Duration::from_millis(10);
        axis.tick(t_next);
        let fb2 = axis.receive_frame(&motor.status_request());
        let (_, pos2, vel2, _, _, _) = decode_pos_vel_torque(&fb2[0]);
        let mut dp = pos2 - pos1;
        if dp > limits.position {
            dp -= 2.0 * limits.position;
        } else if dp < -limits.position {
            dp += 2.0 * limits.position;
        }
        let measured_vel = dp / 0.01;
        assert!(
            (measured_vel - vel2).abs() < 1.0,
            "dp/dt={measured_vel} fb_vel={vel2}"
        );

        // Disable: torque drops to 0 immediately, while real coasting velocity stays non-zero.
        let disable = motor.action(Mode::Velocity, Action::Disable).unwrap();
        let dis_reply = axis.receive_frame(&disable);
        let (state_d, _, vel_d, trq_d, _, _) = decode_pos_vel_torque(&dis_reply[0]);
        assert_eq!(state_d, 0);
        assert!(trq_d.abs() < 0.05, "trq_d={trq_d}");
        assert!(vel_d < -10.0, "coasting velocity must be reported: {vel_d}");

        // Set zero position resets output position to 0.
        let save_zero = motor.action(Mode::Velocity, Action::SaveZero).unwrap();
        let zero_reply = axis.receive_frame(&save_zero);
        let (_, pos_z, _, _, _, _) = decode_pos_vel_torque(&zero_reply[0]);
        assert!(pos_z.abs() < 0.05, "pos_z={pos_z}");

        // Switching CTRL_MODE clears held command.
        let _ = axis.receive_frame(&enable);
        let _ = axis.receive_frame(&drive);
        let switch = Frame::classic(StandardId::MAX, &[1, 0, 0x55, 10, 1, 0, 0, 0]).unwrap();
        let _ = axis.receive_frame(&switch);
        let t_after = t_next + Duration::from_millis(20);
        axis.tick(t_after);
        let fb_after = axis.receive_frame(&motor.status_request());
        let (_, _, _, trq_after, _, _) = decode_pos_vel_torque(&fb_after[0]);
        assert!(
            trq_after.abs() < 0.05,
            "mode switch must clear drive: {trq_after}"
        );
    }

    #[test]
    fn geared_feedback_reports_motor_side_position_and_takes_motor_side_targets() {
        use dm_motor::{Action, Feedback, Limits, Setpoint};
        const GEAR: f32 = 19.2032;
        let motor = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::ZERO,
        };
        let limits = Limits::new(12.5, 200.0, physics::DEFAULT_TMAX, 500.0, 5.0);
        let decode = |frame: &Frame| {
            let fb = Feedback::decode(frame, &[motor]).unwrap();
            let pos = (2.0 * f32::from(fb.position) / 65535.0 - 1.0) * limits.position;
            let vel = (2.0 * f32::from(fb.velocity) / 4095.0 - 1.0) * limits.velocity;
            (pos, vel)
        };
        let status = |axis: &mut Axis, mode: Mode| {
            // DM3520 は状態要求に応答しないため、有効化フレームでフィードバックを得る。
            let enable = motor.action(mode, Action::Enable).unwrap();
            decode(&axis.receive_frame(&enable)[0])
        };

        // Velocity mode: the position advances Gr times the reported output velocity.
        let mut axis = Axis::new(1, 0, Mode::Velocity)
            .with_register(20, GEAR.to_le_bytes())
            .with_register(22, 200f32.to_le_bytes());
        let _ = status(&mut axis, Mode::Velocity);
        let drive = motor
            .command(Setpoint::Velocity { velocity: 2.0 }, limits)
            .unwrap();
        let _ = axis.receive_frame(&drive);
        let mut t = Instant::now();
        for _ in 0..30 {
            t += Duration::from_millis(10);
            axis.tick(t);
        }
        let (p1, _) = status(&mut axis, Mode::Velocity);
        t += Duration::from_millis(20);
        axis.tick(t);
        let (p2, v2) = status(&mut axis, Mode::Velocity);
        let mut dp = p2 - p1;
        if dp < -limits.position {
            dp += 2.0 * limits.position;
        }
        let rate = dp / 0.02;
        assert!((v2 - 2.0).abs() < 0.3, "v={v2}");
        assert!((rate - GEAR * v2).abs() < 3.0, "dp/dt={rate} v={v2}");

        // MIT: the target position is a motor-side angle and the feedback converges on it.
        let mut axis = dm3520_axis();
        let _ = status(&mut axis, Mode::Mit);
        let target = Setpoint::Mit {
            position: 2.0,
            velocity: 0.0,
            kp: 10.0,
            kd: 0.4,
            torque: 0.0,
        };
        let _ = axis.receive_frame(&motor.command(target, limits).unwrap());
        let mut t = Instant::now();
        for _ in 0..100 {
            t += Duration::from_millis(10);
            axis.tick(t);
        }
        let (pos, vel) = status(&mut axis, Mode::Mit);
        assert!((pos - 2.0).abs() < 0.05, "pos={pos}");
        assert!(vel.abs() < 0.2, "vel={vel}");

        // Set zero position resets the motor-side position.
        let zero = motor.action(Mode::Mit, Action::SaveZero).unwrap();
        let (pos_z, _) = decode(&axis.receive_frame(&zero)[0]);
        assert!(pos_z.abs() < 0.01, "pos_z={pos_z}");
    }
}
