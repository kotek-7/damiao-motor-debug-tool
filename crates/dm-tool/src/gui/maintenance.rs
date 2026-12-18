//! Parameter identification, encoder calibration and firmware update of the
//! selected motor. Each runs on the channel worker, one at a time.
use super::appearance::{self, icon};
use super::protocol::legacy_version;
use super::sweep::{SweepForm, show_quality};
use can::Channel;
use dm_motor::maintenance::{
    RunError,
    analysis::{self, Quality},
    calibration::{self, Axis, Calibration, Header, Sample, Table},
    identification::{self, Identification, Identified},
    image::{Image, Magic},
    legacy::{self, LegacyUpdate},
    modulation::{self, Modulated, Modulation},
    special::{self, Calibration6012, Model},
    sweep::{self, Sweep, Swept},
    update::{self, Update},
};
use dm_motor::v0::{Pair, version_text};
use dm_motor::{Controller, Detection, Motor, Protocol, Side, Traffic};
use eframe::egui;
use egui_plot::{Line, Plot, Points};
use std::time::{Duration, Instant};

pub(super) enum Task {
    Identify(Pair),
    IdentifySpecial(Model),
    IdentifyThenCalibrate(Pair),
    Calibrate(Pair, Axis),
    InspectTable(Pair, Axis),
    Modulate(Pair, Axis),
    Sweep(Pair, sweep::Config),
    Calibrate6012(special::Axis),
    CalibrateH6215,
    Update(Side, Image),
    UpdateLegacy(Image),
}

impl Task {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Identify(_) | Self::IdentifySpecial(_) => "Identifying parameters",
            Self::IdentifyThenCalibrate(_) => "Identifying then calibrating motor side",
            Self::Calibrate(..) | Self::Calibrate6012(_) | Self::CalibrateH6215 => {
                "Calibrating the encoder"
            }
            Self::InspectTable(_, Axis::Output) => "Inspecting the output shaft",
            Self::InspectTable(_, Axis::Motor) => "Reading the motor-side calibration table",
            Self::Modulate(..) => "Modulating the encoder",
            Self::Sweep(..) => "Running frequency sweep",
            Self::Update(..) | Self::UpdateLegacy(_) => "Updating the firmware",
        }
    }

    fn kind(&self) -> Kind {
        match self {
            Self::Identify(_) => Kind::Identification,
            Self::IdentifySpecial(model) => Kind::SpecialIdentification(*model),
            Self::IdentifyThenCalibrate(_) => Kind::Sequence,
            Self::Calibrate(_, axis) | Self::InspectTable(_, axis) => Kind::Calibration(*axis),
            Self::Modulate(_, axis) => Kind::Modulation(*axis),
            Self::Sweep(..) => Kind::Sweep,
            Self::Calibrate6012(axis) => Kind::Calibration6012(*axis),
            Self::CalibrateH6215 => Kind::CalibrationH6215,
            Self::Update(..) | Self::UpdateLegacy(_) => Kind::Firmware,
        }
    }

    fn requires_confirmation(&self) -> bool {
        !matches!(
            self,
            Self::InspectTable(..) | Self::Update(..) | Self::UpdateLegacy(_)
        )
    }
}

pub(super) enum Report {
    Progress(Progress),
    Finished(Finished),
}

pub(super) struct Progress {
    phase: String,
    fraction: Option<f32>,
    /// Calibration samples since the previous report.
    samples: Vec<Sample>,
    /// 6012 calibration angle reports since the previous report.
    special_samples: Vec<special::Angles>,
    /// Identification result completed mid-sequence.
    identified: Option<Identified>,
}

pub(super) enum Finished {
    Identified(Result<Identified, String>),
    IdentifiedSpecial(Model, Result<(), String>),
    Sequence {
        identified: Result<Identified, String>,
        calibrated: Option<Result<Table, String>>,
    },
    Calibrated(Axis, Result<Table, String>),
    Modulated(Axis, Result<Modulated, String>),
    Swept(Result<Swept, String>),
    Calibrated6012(special::Axis, Result<special::Table, String>),
    CalibratedH6215(Result<(), String>),
    /// The version read back, or why the update did not complete.
    Firmware(Result<String, String>),
}

/// Reports at most every 100 ms, and on every phase change.
struct Throttle<F> {
    send: F,
    last: Option<Instant>,
    phase: String,
    samples: Vec<Sample>,
    special_samples: Vec<special::Angles>,
    seen: usize,
}

impl<F: FnMut(Progress)> Throttle<F> {
    fn new(send: F) -> Self {
        Self {
            send,
            last: None,
            phase: String::new(),
            samples: vec![],
            special_samples: vec![],
            seen: 0,
        }
    }

    fn offer(&mut self, phase: String, fraction: Option<f32>) {
        let due = self
            .last
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(100));
        if phase == self.phase && !due {
            return;
        }
        self.last = Some(Instant::now());
        self.phase.clone_from(&phase);
        let samples = std::mem::take(&mut self.samples);
        let special_samples = std::mem::take(&mut self.special_samples);
        (self.send)(Progress {
            phase,
            fraction,
            samples,
            special_samples,
            identified: None,
        });
    }

    fn emit_identified(&mut self, identified: Identified) {
        self.last = Some(Instant::now());
        self.phase = "Starting motor-side calibration".into();
        (self.send)(Progress {
            phase: self.phase.clone(),
            fraction: None,
            samples: vec![],
            special_samples: vec![],
            identified: Some(identified),
        });
    }

    fn calibration(&mut self, c: &Calibration) {
        let new = c.received() - self.seen;
        self.seen = c.received();
        let kept = c.samples();
        self.samples
            .extend_from_slice(&kept[kept.len().saturating_sub(new)..]);
        let (phase, fraction) = match c.stage() {
            calibration::Stage::Starting => ("Starting calibration".into(), None),
            calibration::Stage::Running { .. } => ("Calibrating".into(), None),
            calibration::Stage::Collecting { .. } | calibration::Stage::Finished => {
                let (read, total) = c.collected();
                let fraction = (total > 0).then(|| read as f32 / total as f32);
                ("Reading the calibration table".into(), fraction)
            }
        };
        self.offer(phase, fraction);
    }

    fn calibration_6012(&mut self, c: &Calibration6012) {
        let new = c.received() - self.seen;
        self.seen = c.received();
        let kept = c.samples();
        self.special_samples
            .extend_from_slice(&kept[kept.len().saturating_sub(new)..]);
        let phase = if c.collected() > 0 {
            format!("Reading 6012 table · {} points", c.collected())
        } else if let Some(progress) = c.progress() {
            format!("Calibrating 6012 · progress {progress}")
        } else {
            "Waiting for 0x7FE reports".into()
        };
        self.offer(phase, None);
    }
}

const NO_V0_ID: &str = "the motor ID has no V0 request ID";

pub(super) fn execute<C: Channel>(
    motor: Motor,
    task: Task,
    bus: &mut Controller<C>,
    cancelled: impl Fn() -> bool,
    report: impl FnMut(Progress),
    mut trace: impl FnMut(Traffic),
) -> Finished {
    let mut throttle = Throttle::new(report);
    match task {
        Task::Identify(pair) => {
            let Some(mut p) = Identification::new(motor.esc, pair) else {
                return Finished::Identified(Err(NO_V0_ID.into()));
            };
            let run = bus.run(
                &mut p,
                cancelled,
                |p| {
                    let phase = match p.stage() {
                        identification::Stage::Starting => "Starting identification",
                        _ => "Identifying",
                    };
                    throttle.offer(phase.into(), None);
                },
                trace,
            );
            Finished::Identified(conclude(run, p.outcome().cloned(), procedure_stopped))
        }
        Task::IdentifySpecial(model) => {
            let Some(frame) = model.identification() else {
                return Finished::IdentifiedSpecial(
                    model,
                    Err("this model has no legacy CAN identification request".into()),
                );
            };
            let mut p = special::Request::new(frame);
            let run = bus.run(
                &mut p,
                cancelled,
                |_| throttle.offer("Sending request".into(), None),
                trace,
            );
            let result = match run {
                Ok(()) if p.sent() => Ok(()),
                Ok(()) => Err("request was not sent".into()),
                Err(e) => Err(e.to_string()),
            };
            Finished::IdentifiedSpecial(model, result)
        }
        Task::IdentifyThenCalibrate(pair) => {
            let Some(mut id) = Identification::new(motor.esc, pair) else {
                return Finished::Sequence {
                    identified: Err(NO_V0_ID.into()),
                    calibrated: None,
                };
            };
            let run = bus.run(
                &mut id,
                &cancelled,
                |p| {
                    let phase = match p.stage() {
                        identification::Stage::Starting => "1/2 · Starting identification",
                        _ => "1/2 · Identifying",
                    };
                    throttle.offer(phase.into(), None);
                },
                &mut trace,
            );
            let identified = conclude(run, id.outcome().cloned(), procedure_stopped);
            let Ok(values) = identified else {
                return Finished::Sequence {
                    identified,
                    calibrated: None,
                };
            };
            throttle.emit_identified(values.clone());
            let Some(mut cal) = Calibration::new(motor.esc, pair, Axis::Motor) else {
                return Finished::Sequence {
                    identified: Ok(values),
                    calibrated: Some(Err(NO_V0_ID.into())),
                };
            };
            throttle.seen = 0;
            let run = bus.run(
                &mut cal,
                &cancelled,
                |p| throttle.calibration(p),
                &mut trace,
            );
            throttle.offer(String::new(), None);
            let calibrated = conclude(run, cal.outcome().cloned(), procedure_stopped);
            Finished::Sequence {
                identified: Ok(values),
                calibrated: Some(calibrated),
            }
        }
        Task::Calibrate(pair, axis) => {
            let Some(mut p) = Calibration::new(motor.esc, pair, axis) else {
                return Finished::Calibrated(axis, Err(NO_V0_ID.into()));
            };
            let run = bus.run(&mut p, cancelled, |p| throttle.calibration(p), trace);
            throttle.offer(String::new(), None);
            Finished::Calibrated(axis, conclude(run, p.outcome().cloned(), procedure_stopped))
        }
        Task::InspectTable(pair, axis) => {
            let Some(mut p) = Calibration::read_table(motor.esc, pair, axis) else {
                return Finished::Calibrated(axis, Err(NO_V0_ID.into()));
            };
            let run = bus.run(&mut p, cancelled, |p| throttle.calibration(p), trace);
            throttle.offer(String::new(), None);
            Finished::Calibrated(axis, conclude(run, p.outcome().cloned(), |e| e.to_string()))
        }
        Task::Modulate(pair, axis) => {
            let Some(mut p) = Modulation::new(motor.esc, pair, axis) else {
                return Finished::Modulated(axis, Err(NO_V0_ID.into()));
            };
            let run = bus.run(
                &mut p,
                cancelled,
                |p| {
                    let phase = match p.stage() {
                        modulation::Stage::Starting => "Starting encoder modulation",
                        _ => "Modulating encoder",
                    };
                    throttle.offer(phase.into(), None);
                },
                trace,
            );
            Finished::Modulated(axis, conclude(run, p.outcome().cloned(), procedure_stopped))
        }
        Task::Sweep(pair, config) => {
            let mut p = match Sweep::new(motor.esc, pair, config) {
                Ok(Some(p)) => p,
                Ok(None) => return Finished::Swept(Err(NO_V0_ID.into())),
                Err(e) => return Finished::Swept(Err(e.into())),
            };
            let run = bus.run(
                &mut p,
                cancelled,
                |p| {
                    let (phase, fraction) = match p.stage() {
                        sweep::Stage::Starting => ("Starting frequency sweep".into(), None),
                        sweep::Stage::Running { .. } => ("Sweeping".into(), None),
                        sweep::Stage::Collecting { .. } | sweep::Stage::Finished => {
                            let (read, total) = p.collected();
                            let frac = (total > 0).then(|| read as f32 / total as f32);
                            (format!("Reading sweep points ({read}/{total})"), frac)
                        }
                    };
                    throttle.offer(phase, fraction);
                },
                trace,
            );
            Finished::Swept(conclude(run, p.outcome().cloned(), procedure_stopped))
        }
        Task::Calibrate6012(axis) => {
            let mut p = Calibration6012::new(motor.esc, axis);
            let run = bus.run(&mut p, cancelled, |p| throttle.calibration_6012(p), trace);
            throttle.offer(String::new(), None);
            Finished::Calibrated6012(axis, conclude(run, p.outcome().cloned(), procedure_stopped))
        }
        Task::CalibrateH6215 => {
            let mut p = special::Request::new(special::calibration_6215(motor.esc));
            let run = bus.run(
                &mut p,
                cancelled,
                |_| throttle.offer("Sending H6215 calibration request".into(), None),
                trace,
            );
            let result = match run {
                Ok(()) if p.sent() => Ok(()),
                Ok(()) => Err("request was not sent".into()),
                Err(e) => Err(e.to_string()),
            };
            Finished::CalibratedH6215(result)
        }
        Task::Update(side, image) => {
            let mut p = match Update::new(motor.esc, side, image) {
                Ok(Some(p)) => p,
                Ok(None) => return Finished::Firmware(Err(NO_V0_ID.into())),
                Err(e) => return Finished::Firmware(Err(e.to_string())),
            };
            let run = bus.run(
                &mut p,
                cancelled,
                |p| {
                    let (written, total) = p.progress();
                    let mut phase = p.stage().text().to_owned();
                    if p.attempt() > 1 {
                        phase.push_str(&format!(" · attempt {} of 3", p.attempt()));
                    }
                    throttle.offer(phase, Some(written as f32 / total as f32));
                },
                trace,
            );
            let stopped = |e| update_stopped(e, p.stage().text(), p.progress());
            let outcome = p
                .outcome()
                .cloned()
                .map(|r| r.map(|u| v0_updated(&u)).map_err(|e| e.to_string()));
            Finished::Firmware(conclude(run, outcome, stopped))
        }
        Task::UpdateLegacy(image) => {
            let Some(mut p) = LegacyUpdate::new(motor, image.bytes().to_vec()) else {
                return Finished::Firmware(Err("the file is empty".into()));
            };
            let run = bus.run(
                &mut p,
                cancelled,
                |p| {
                    let (written, total) = p.progress();
                    let fraction = written as f32 / total as f32;
                    throttle.offer(p.stage().text().into(), Some(fraction));
                },
                trace,
            );
            let stopped = |e| update_stopped(e, p.stage().text(), p.progress());
            let outcome = p
                .outcome()
                .cloned()
                .map(|r| r.map(|u| legacy_updated(&u)).map_err(|e| e.to_string()));
            Finished::Firmware(conclude(run, outcome, stopped))
        }
    }
}

fn conclude<T, E: ToString>(
    run: Result<(), RunError>,
    outcome: Option<Result<T, E>>,
    stopped: impl FnOnce(RunError) -> String,
) -> Result<T, String> {
    match (run, outcome) {
        (Ok(()), Some(outcome)) => outcome.map_err(|e| e.to_string()),
        (Ok(()), None) => Err("ended without a result".into()),
        (Err(e), _) => Err(stopped(e)),
    }
}

/// V0 has no command that stops a running identification or calibration.
fn procedure_stopped(e: RunError) -> String {
    match e {
        RunError::Cancelled => "Stopped watching; the motor may still be running it".into(),
        RunError::Transport(e) => format!("{e}; the motor may still be running it"),
    }
}

fn update_stopped(e: RunError, stage: &str, (written, total): (usize, usize)) -> String {
    let reason = match e {
        RunError::Cancelled => "cancelled".to_owned(),
        RunError::Transport(e) => e.to_string(),
    };
    format!("{reason} at “{stage}” after {written} of {total} B; the firmware state is unknown")
}

fn v0_updated(u: &update::Updated) -> String {
    let matches = match u.image_version {
        Some(v) if v == u.application => " · matches the image",
        Some(_) => " · differs from the image version",
        None => "",
    };
    format!("application {}{matches}", version_text(u.application))
}

fn legacy_updated(u: &legacy::Updated) -> String {
    let boot = u.bootloader.map_or(String::new(), |b| {
        format!(" · bootloader {}", legacy_version(&b))
    });
    format!("firmware {}{boot}", legacy_version(&u.application))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Identification,
    SpecialIdentification(Model),
    Sequence,
    Calibration(Axis),
    Modulation(Axis),
    Sweep,
    Calibration6012(special::Axis),
    CalibrationH6215,
    Firmware,
}

/// Four-digit confirmation code that gates motor-moving procedures.
struct Confirmation {
    code: String,
    input: String,
    state: u64,
}

impl Default for Confirmation {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x5eed_cafe, |d| d.subsec_nanos() as u64 ^ d.as_secs());
        let mut this = Self {
            code: String::new(),
            input: String::new(),
            state: seed | 1,
        };
        this.rotate();
        this
    }
}

impl Confirmation {
    fn rotate(&mut self) {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let digits = 1000 + ((self.state >> 32) % 9000);
        self.code = format!("{digits:04}");
        self.input.clear();
    }

    fn matches(&self) -> bool {
        self.input.trim() == self.code
    }

    fn show(&mut self, ui: &mut egui::Ui, enabled: bool) {
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} Confirmation code", icon::WARNING));
                ui.monospace(&self.code);
                let label = ui.label("Enter code");
                ui.add_enabled(
                    enabled,
                    egui::TextEdit::singleline(&mut self.input)
                        .desired_width(80.)
                        .char_limit(8),
                )
                .labelled_by(label.id);
                if self.matches() {
                    ui.label(format!("{} Confirmed", icon::CHECK_CIRCLE));
                } else {
                    ui.label("Required before starting motor-moving procedures");
                }
            });
        });
    }
}

struct Running {
    kind: Kind,
    phase: String,
    fraction: Option<f32>,
    since: Instant,
}

pub(super) enum Output {
    Start(Task),
    Cancel,
}

/// What the detected protocol allows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Offer {
    /// Identification, calibration and the V0 update.
    V0(Pair),
    /// Only the update; the device answers from its bootloader.
    V0Boot,
    Legacy,
    None,
}

fn offer(detection: Option<&Detection>) -> Offer {
    match detection.map(|d| &d.protocol) {
        Some(Protocol::V0 {
            side: Side::Normal(pair),
            ..
        }) => Offer::V0(*pair),
        Some(Protocol::V0 {
            side: Side::Boot, ..
        }) => Offer::V0Boot,
        Some(Protocol::Legacy { .. }) => Offer::Legacy,
        _ => Offer::None,
    }
}

#[derive(Default)]
pub(super) struct Panel {
    path: String,
    image: Option<Result<Image, String>>,
    model: Model,
    confirmation: Confirmation,
    running: Option<Running>,
    samples: Vec<Sample>,
    special_samples: Vec<special::Angles>,
    identified: Option<Result<Identified, String>>,
    special_identified: Option<(Model, Result<(), String>)>,
    calibrated: Option<(Axis, Result<Table, String>)>,
    calibrated_quality: Option<Quality>,
    modulated: Option<(Axis, Result<Modulated, String>)>,
    sweep_form: SweepForm,
    swept: Option<Result<Swept, String>>,
    special_calibrated: Option<(special::Axis, Result<special::Table, String>)>,
    special_quality: Option<Quality>,
    special_h6215: Option<Result<(), String>>,
    firmware: Option<Result<String, String>>,
}

impl Panel {
    pub fn started(&mut self, task_kind: &Task) {
        if task_kind.requires_confirmation() {
            self.confirmation.rotate();
        }
        let kind = task_kind.kind();
        match kind {
            Kind::Identification => self.identified = None,
            Kind::SpecialIdentification(_) => self.special_identified = None,
            Kind::Sequence => {
                self.identified = None;
                self.calibrated = None;
                self.calibrated_quality = None;
                self.samples.clear();
            }
            Kind::Calibration(_) => {
                self.calibrated = None;
                self.calibrated_quality = None;
                self.samples.clear();
            }
            Kind::Modulation(_) => self.modulated = None,
            Kind::Sweep => self.swept = None,
            Kind::Calibration6012(_) => {
                self.special_calibrated = None;
                self.special_quality = None;
                self.special_samples.clear();
            }
            Kind::CalibrationH6215 => self.special_h6215 = None,
            Kind::Firmware => self.firmware = None,
        }
        self.running = Some(Running {
            kind,
            phase: "Starting".into(),
            fraction: None,
            since: Instant::now(),
        });
    }

    pub fn progress(&mut self, p: Progress) {
        self.samples.extend(p.samples);
        self.special_samples.extend(p.special_samples);
        if let Some(identified) = p.identified {
            self.identified = Some(Ok(identified));
        }
        if let Some(r) = &mut self.running
            && !p.phase.is_empty()
        {
            r.phase = p.phase;
            r.fraction = p.fraction;
        }
    }

    /// The status line for the finished task.
    pub fn finish(&mut self, finished: Finished) -> String {
        self.running = None;
        let (name, failure) = match &finished {
            Finished::Identified(r) => ("Identification", r.as_ref().err()),
            Finished::IdentifiedSpecial(_, r) => {
                ("Legacy identification request", r.as_ref().err())
            }
            Finished::Sequence {
                identified: Err(e), ..
            } => ("Identification", Some(e)),
            Finished::Sequence {
                calibrated: Some(Err(e)),
                ..
            } => ("Calibration", Some(e)),
            Finished::Sequence { .. } => ("Identification and calibration", None),
            Finished::Calibrated(_, r) => ("Calibration", r.as_ref().err()),
            Finished::Modulated(_, r) => ("Encoder modulation", r.as_ref().err()),
            Finished::Swept(r) => ("Frequency sweep", r.as_ref().err()),
            Finished::Calibrated6012(_, r) => ("6012 calibration", r.as_ref().err()),
            Finished::CalibratedH6215(r) => ("H6215 calibration request", r.as_ref().err()),
            Finished::Firmware(r) => ("Firmware update", r.as_ref().err()),
        };
        let status = match failure {
            Some(e) => format!("Failed: {name}: {e}"),
            None => format!("{name} finished"),
        };
        match finished {
            Finished::Identified(r) => self.identified = Some(r),
            Finished::IdentifiedSpecial(model, r) => self.special_identified = Some((model, r)),
            Finished::Sequence {
                identified,
                calibrated,
            } => {
                self.identified = Some(identified);
                if let Some(cal) = calibrated {
                    self.calibrated_quality = cal
                        .as_ref()
                        .ok()
                        .and_then(|t| analysis::analyze_slice(&t.points));
                    self.calibrated = Some((Axis::Motor, cal));
                }
            }
            Finished::Calibrated(axis, r) => {
                self.calibrated_quality = r
                    .as_ref()
                    .ok()
                    .and_then(|t| analysis::analyze_slice(&t.points));
                self.calibrated = Some((axis, r));
            }
            Finished::Modulated(axis, r) => self.modulated = Some((axis, r)),
            Finished::Swept(r) => self.swept = Some(r),
            Finished::Calibrated6012(axis, r) => {
                self.special_quality = r
                    .as_ref()
                    .ok()
                    .and_then(|t| analysis::analyze_sparse(&t.points));
                self.special_calibrated = Some((axis, r));
            }
            Finished::CalibratedH6215(r) => self.special_h6215 = Some(r),
            Finished::Firmware(r) => self.firmware = Some(r),
        }
        status
    }

    /// The connection ended while a task ran; its result is unknown.
    pub fn interrupt(&mut self, reason: &str) {
        let Some(running) = self.running.take() else {
            return;
        };
        let text = format!("{reason} during “{}”; the result is unknown", running.phase);
        match running.kind {
            Kind::Identification => self.identified = Some(Err(text)),
            Kind::SpecialIdentification(model) => {
                self.special_identified = Some((model, Err(text)))
            }
            Kind::Sequence => {
                if self.identified.is_none() {
                    self.identified = Some(Err(text));
                } else {
                    self.calibrated = Some((Axis::Motor, Err(text)));
                }
            }
            Kind::Calibration(axis) => self.calibrated = Some((axis, Err(text))),
            Kind::Modulation(axis) => self.modulated = Some((axis, Err(text))),
            Kind::Sweep => self.swept = Some(Err(text)),
            Kind::Calibration6012(axis) => self.special_calibrated = Some((axis, Err(text))),
            Kind::CalibrationH6215 => self.special_h6215 = Some(Err(text)),
            Kind::Firmware => self.firmware = Some(Err(text)),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        detection: Option<&Detection>,
        idle: bool,
        streaming: bool,
        require_confirmation: bool,
    ) -> Option<Output> {
        let offer = offer(detection);
        if offer == Offer::None && self.running.is_none() {
            let reason = if detection.is_some() {
                "Maintenance needs a determined protocol. This motor's protocol is undetermined."
            } else {
                "Detecting the protocol"
            };
            ui.label(reason);
            return None;
        }
        if streaming {
            ui.colored_label(
                appearance::WARNING,
                format!(
                    "{} Periodic transmission is active; stop it before running maintenance.",
                    icon::WARNING
                ),
            );
            ui.add_space(4.);
        }
        let idle = idle && !streaming && self.running.is_none();
        let confirmed = !require_confirmation || self.confirmation.matches();
        if ui.available_width() < 900. {
            let mut output = self.procedures(ui, offer, idle, require_confirmation);
            if let Offer::V0(pair) = offer {
                ui.add_space(8.);
                output = self.frequency_sweep(ui, pair, idle && confirmed).or(output);
            }
            ui.add_space(8.);
            return self.firmware(ui, offer, idle).or(output);
        }
        let mut output = None;
        ui.columns_const(|[left, right]| {
            output = self.procedures(left, offer, idle, require_confirmation);
            if let Offer::V0(pair) = offer {
                output = self
                    .frequency_sweep(right, pair, idle && confirmed)
                    .or(output.take());
                right.add_space(8.);
            }
            output = self.firmware(right, offer, idle).or(output.take());
        });
        output
    }

    fn procedures(
        &mut self,
        ui: &mut egui::Ui,
        offer: Offer,
        idle: bool,
        require_confirmation: bool,
    ) -> Option<Output> {
        let confirmed = !require_confirmation || self.confirmation.matches();
        match offer {
            Offer::V0(pair) => {
                if require_confirmation {
                    self.confirmation.show(ui, idle);
                    ui.add_space(8.);
                }
                let ready = idle && confirmed;
                let mut output = self.identification(ui, pair, ready);
                ui.add_space(8.);
                output = self.calibration(ui, pair, idle, ready).or(output);
                ui.add_space(8.);
                self.modulation(ui, pair, ready).or(output)
            }
            Offer::Legacy => {
                if require_confirmation
                    && (self.model.identification().is_some() || self.model.calibration().is_some())
                {
                    self.confirmation.show(ui, idle);
                    ui.add_space(8.);
                }
                self.legacy_procedures(ui, idle, idle && confirmed)
            }
            _ => {
                ui.label("Identification and calibration need the application; this motor answers only from its bootloader.");
                None
            }
        }
    }

    fn legacy_procedures(
        &mut self,
        ui: &mut egui::Ui,
        select_idle: bool,
        action_idle: bool,
    ) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Legacy motor model");
                for model in Model::ALL {
                    if ui
                        .add_enabled(
                            select_idle,
                            egui::Button::selectable(self.model == model, model.name()),
                        )
                        .clicked()
                    {
                        self.model = model;
                    }
                }
            });
            if self.model.identification().is_none() && self.model.calibration().is_none() {
                ui.label(format!(
                    "{} legacy identification and calibration use UART; no CAN path is defined.",
                    self.model.name()
                ));
            }
        });
        if self.model.identification().is_some() {
            ui.add_space(8.);
            output = self.legacy_identification(ui, action_idle).or(output);
        }
        if let Some(kind) = self.model.calibration() {
            ui.add_space(8.);
            output = self.legacy_calibration(ui, kind, action_idle).or(output);
        }
        output
    }

    fn legacy_identification(&self, ui: &mut egui::Ui, idle: bool) -> Option<Output> {
        let mut output = None;
        let model = self.model;
        appearance::group(ui, |ui| {
            let note = match model {
                Model::F12 => "0x7FF · 01 00 55 5B 01 (motor ID 1) · no CAN reply defined",
                Model::H6215 => "0x7FF · 01 00 99 (motor ID 1) · no CAN reply defined",
                _ => "",
            };
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} Parameter identification", icon::RULER));
                let label = format!("Identify ({})", model.name());
                if appearance::button(ui, idle, icon::PLAY, &label).clicked() {
                    output = Some(Output::Start(Task::IdentifySpecial(model)));
                }
                ui.label(format!("{} Motor turns · no load", icon::WARNING));
            });
            ui.label(note);
            if let Some(r) = self.running(|k| matches!(k, Kind::SpecialIdentification(_))) {
                output = Self::activity(ui, r).or(output.take());
            }
            if let Some((sent_model, result)) = &self.special_identified {
                match result {
                    Ok(()) => appearance::status(
                        ui,
                        &format!(
                            "{} {} identification request sent · motor sends no CAN completion reply",
                            icon::CHECK_CIRCLE,
                            sent_model.name()
                        ),
                    ),
                    Err(e) => appearance::status(ui, &format!("Failed: {e}")),
                }
            }
        });
        output
    }

    fn legacy_calibration(
        &self,
        ui: &mut egui::Ui,
        kind: special::LegacyCalibration,
        idle: bool,
    ) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| match kind {
            special::LegacyCalibration::Reported => {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{} F12 / 6012 encoder calibration", icon::COMPASS));
                    for (axis, label) in [
                        (special::Axis::Motor, "Calibrate motor side (55 5A)"),
                        (special::Axis::Output, "Calibrate output shaft (55 5C)"),
                    ] {
                        if appearance::button(ui, idle, icon::PLAY, label).clicked() {
                            output = Some(Output::Start(Task::Calibrate6012(axis)));
                        }
                    }
                    ui.label(format!("{} Motor turns · no load", icon::WARNING));
                });
                if let Some(r) = self.running(|k| matches!(k, Kind::Calibration6012(_))) {
                    output = Self::activity(ui, r).or(output.take());
                }
                if let Some((axis, result)) = &self.special_calibrated {
                    match result {
                        Ok(table) => special_table_summary(ui, *axis, table),
                        Err(e) => appearance::status(ui, &format!("Failed: {e}")),
                    }
                }
                self.special_calibration_plot(ui);
                if let Some(quality) = &self.special_quality {
                    ui.add_space(6.);
                    show_quality(ui, "6012", "rad", quality);
                }
            }
            special::LegacyCalibration::Request => {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{} H6215 encoder calibration", icon::COMPASS));
                    if appearance::button(ui, idle, icon::PLAY, "Calibrate H6215 (66)").clicked() {
                        output = Some(Output::Start(Task::CalibrateH6215));
                    }
                    ui.label(format!("{} Motor turns · no load", icon::WARNING));
                });
                ui.label("0x7FF · eL eH 66 · no CAN reply defined");
                if let Some(r) = self.running(|k| k == Kind::CalibrationH6215) {
                    output = Self::activity(ui, r).or(output.take());
                }
                match &self.special_h6215 {
                    Some(Ok(())) => appearance::status(
                        ui,
                        &format!(
                            "{} H6215 calibration request sent · motor sends no CAN completion reply",
                            icon::CHECK_CIRCLE
                        ),
                    ),
                    Some(Err(e)) => appearance::status(ui, &format!("Failed: {e}")),
                    None => {}
                }
            }
        });
        output
    }

    fn special_calibration_plot(&self, ui: &mut egui::Ui) {
        let table = match &self.special_calibrated {
            Some((axis, Ok(table))) => Some((*axis, table)),
            _ => None,
        };
        if table.is_none() && self.special_samples.is_empty() {
            return;
        }
        let (title, x_name, y_name) = match table {
            Some(_) => ("6012 calibration table", "Point", "Value (rad)"),
            None => (
                "6012 angle report during calibration",
                "Angle 1 (rad)",
                "Angle 3 (rad)",
            ),
        };
        let plot = Plot::new("calibration-6012")
            .height(160.)
            .x_axis_label(x_name)
            .y_axis_label(y_name)
            .show(ui, |plot| match table {
                Some((_, t)) => {
                    let points: Vec<[f64; 2]> = t
                        .points
                        .iter()
                        .enumerate()
                        .filter_map(|(i, v)| v.map(|y| [i as f64, f64::from(y)]))
                        .collect();
                    plot.line(Line::new(title, points).color(appearance::PLOT));
                }
                None => {
                    let points: Vec<[f64; 2]> = self
                        .special_samples
                        .iter()
                        .map(|s| [f64::from(s[0]), f64::from(s[2])])
                        .collect();
                    plot.points(
                        Points::new(title, points)
                            .color(appearance::PLOT)
                            .radius(1.5),
                    );
                }
            });
        appearance::name(&plot.response, title);
    }

    fn running(&self, kind: impl Fn(Kind) -> bool) -> Option<&Running> {
        self.running.as_ref().filter(|r| kind(r.kind))
    }

    fn activity(ui: &mut egui::Ui, running: &Running) -> Option<Output> {
        let mut output = None;
        ui.horizontal(|ui| {
            if let Some(fraction) = running.fraction {
                let bar = egui::ProgressBar::new(fraction)
                    .desired_width(220.)
                    .show_percentage();
                let response = ui.add(bar);
                appearance::name(
                    &response,
                    &format!("{} {:.0} percent", running.phase, fraction * 100.),
                );
            } else {
                ui.spinner();
            }
            let elapsed = running.since.elapsed().as_secs();
            ui.label(format!("{} · {elapsed} s", running.phase));
            if appearance::button(ui, true, icon::X, "Cancel").clicked() {
                output = Some(Output::Cancel);
            }
        });
        output
    }

    fn identification(&self, ui: &mut egui::Ui, pair: Pair, idle: bool) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} Parameter identification", icon::RULER));
                if appearance::button(ui, idle, icon::PLAY, "Identify").clicked() {
                    output = Some(Output::Start(Task::Identify(pair)));
                }
                ui.label(format!("{} Motor turns · no load", icon::WARNING));
            });
            if let Some(r) = self.running(|k| k == Kind::Identification) {
                output = Self::activity(ui, r).or(output.take());
            }
            match &self.identified {
                Some(Ok(values)) => {
                    egui::Grid::new("identified")
                        .num_columns(4)
                        .spacing([16., 6.])
                        .show(ui, |ui| {
                            for pair in values.rows().chunks(2) {
                                for (name, value) in pair {
                                    ui.label(*name);
                                    ui.monospace(value);
                                }
                                ui.end_row();
                            }
                        });
                }
                Some(Err(e)) => appearance::status(ui, &format!("Failed: {e}")),
                None => {}
            }
        });
        output
    }

    fn calibration(
        &self,
        ui: &mut egui::Ui,
        pair: Pair,
        inspect_idle: bool,
        ready: bool,
    ) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{} Encoder calibration & inspection",
                    icon::COMPASS
                ));
                if appearance::button(ui, ready, icon::PLAY, "Identify then calibrate motor side")
                    .clicked()
                {
                    output = Some(Output::Start(Task::IdentifyThenCalibrate(pair)));
                }
                for (axis, label) in [
                    (Axis::Motor, "Calibrate motor side"),
                    (Axis::Output, "Calibrate output shaft"),
                ] {
                    if appearance::button(ui, ready, icon::PLAY, label).clicked() {
                        output = Some(Output::Start(Task::Calibrate(pair, axis)));
                    }
                }
                ui.label(format!("{} Motor turns · no load", icon::WARNING));
            });
            ui.horizontal_wrapped(|ui| {
                if appearance::button(
                    ui,
                    inspect_idle,
                    icon::MAGNIFYING_GLASS,
                    "Inspect output shaft table (01/08)",
                )
                .clicked()
                {
                    output = Some(Output::Start(Task::InspectTable(pair, Axis::Output)));
                }
                if appearance::button(
                    ui,
                    inspect_idle,
                    icon::MAGNIFYING_GLASS,
                    "Read motor table (01/01)",
                )
                .clicked()
                {
                    output = Some(Output::Start(Task::InspectTable(pair, Axis::Motor)));
                }
            });
            if let Some(r) = self.running(|k| matches!(k, Kind::Calibration(_) | Kind::Sequence)) {
                output = Self::activity(ui, r).or(output.take());
            }
            if let Some((axis, result)) = &self.calibrated {
                match result {
                    Ok(table) => table_summary(ui, *axis, table),
                    Err(e) => appearance::status(ui, &format!("Failed: {e}")),
                }
            }
            self.calibration_plot(ui);
            if let Some(quality) = &self.calibrated_quality {
                ui.add_space(6.);
                show_quality(ui, "v0", "", quality);
            }
        });
        output
    }

    fn frequency_sweep(&mut self, ui: &mut egui::Ui, pair: Pair, ready: bool) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| {
            ui.strong(format!(
                "{} Frequency sweep (01/05 · 01/06 · 01/07)",
                icon::CHART_LINE
            ));
            if let Some(config) = self.sweep_form.show_controls(ui, ready) {
                output = Some(Output::Start(Task::Sweep(pair, config)));
            }
            if let Some(r) = self.running(|k| k == Kind::Sweep) {
                output = Self::activity(ui, r).or(output.take());
            }
            match &self.swept {
                Some(Ok(swept)) => self.sweep_form.show_result(ui, swept),
                Some(Err(e)) => appearance::status(ui, &format!("Failed: {e}")),
                None => {}
            }
        });
        output
    }

    fn modulation(&self, ui: &mut egui::Ui, pair: Pair, ready: bool) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{} Encoder modulation (01/0C · 01/0D)",
                    icon::WAVE_SINE
                ));
                for (axis, label) in [
                    (Axis::Motor, "Modulate motor side"),
                    (Axis::Output, "Modulate output shaft"),
                ] {
                    if appearance::button(ui, ready, icon::PLAY, label).clicked() {
                        output = Some(Output::Start(Task::Modulate(pair, axis)));
                    }
                }
                ui.label(format!("{} Motor turns · no load", icon::WARNING));
            });
            if let Some(r) = self.running(|k| matches!(k, Kind::Modulation(_))) {
                output = Self::activity(ui, r).or(output.take());
            }
            if let Some((axis, result)) = &self.modulated {
                let side = match axis {
                    Axis::Motor => "Motor side",
                    Axis::Output => "Output shaft",
                };
                match result {
                    Ok(m) => appearance::status(
                        ui,
                        &format!(
                            "{} {side} modulated · detail {}",
                            icon::CHECK_CIRCLE,
                            m.detail
                        ),
                    ),
                    Err(e) => appearance::status(ui, &format!("Failed: {e}")),
                }
            }
        });
        output
    }

    /// Progress samples as error over the reference angle; after a
    /// successful run, the table over its index.
    fn calibration_plot(&self, ui: &mut egui::Ui) {
        let table = match &self.calibrated {
            Some((_, Ok(table))) => Some(table),
            _ => None,
        };
        if table.is_none() && self.samples.is_empty() {
            return;
        }
        // The table values have no documented unit; progress angles do.
        let (title, x_name, y_name) = match table {
            Some(_) => ("Calibration table", "Point", "Value"),
            None => (
                "Angle error during calibration",
                "Reference angle (rad)",
                "Error (rad)",
            ),
        };
        let plot = Plot::new("calibration")
            .height(160.)
            .x_axis_label(x_name)
            .y_axis_label(y_name)
            .show(ui, |plot| match table {
                Some(t) => {
                    let points: Vec<[f64; 2]> = t
                        .points
                        .iter()
                        .enumerate()
                        .map(|(i, v)| [i as f64, f64::from(*v)])
                        .collect();
                    plot.line(Line::new(title, points).color(appearance::PLOT));
                }
                None => {
                    let points: Vec<[f64; 2]> = self
                        .samples
                        .iter()
                        .map(|s| [f64::from(s.reference), f64::from(s.error)])
                        .collect();
                    plot.points(
                        Points::new(title, points)
                            .color(appearance::PLOT)
                            .radius(1.5),
                    );
                }
            });
        appearance::name(&plot.response, title);
    }

    fn firmware(&mut self, ui: &mut egui::Ui, offer: Offer, idle: bool) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| {
            let route = match offer {
                Offer::Legacy => "legacy CAN bootloader",
                _ => "V0 bootloader",
            };
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} Motor firmware", icon::CPU));
                ui.label(route);
            });
            ui.horizontal_wrapped(|ui| {
                let label = ui.label("Firmware file");
                let field = ui
                    .add(egui::TextEdit::singleline(&mut self.path).desired_width(300.))
                    .labelled_by(label.id);
                if field.changed() {
                    self.image = None;
                }
                let named = !self.path.trim().is_empty();
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if appearance::button(ui, named, icon::FOLDER_OPEN, "Open").clicked()
                    || (named && entered)
                {
                    self.image = Some(load(self.path.trim()));
                }
            });
            let v0 = offer != Offer::Legacy;
            let writable = match &self.image {
                Some(Ok(image)) => {
                    image_facts(ui, image, v0);
                    !v0 || image.check_header().is_ok()
                }
                Some(Err(e)) => {
                    appearance::status(ui, &format!("Failed: {e}"));
                    false
                }
                None => false,
            };
            ui.horizontal(|ui| {
                let write =
                    appearance::button(ui, idle && writable, icon::UPLOAD_SIMPLE, "Write firmware");
                if write.clicked()
                    && let Some(Ok(image)) = &self.image
                {
                    let task = match offer {
                        Offer::Legacy => Task::UpdateLegacy(image.clone()),
                        Offer::V0(pair) => Task::Update(Side::Normal(pair), image.clone()),
                        _ => Task::Update(Side::Boot, image.clone()),
                    };
                    output = Some(Output::Start(task));
                }
            });
            if let Some(r) = self.running(|k| k == Kind::Firmware) {
                output = Self::activity(ui, r).or(output.take());
            }
            match &self.firmware {
                Some(Ok(version)) => {
                    appearance::status(ui, &format!("{} Written · {version}", icon::CHECK_CIRCLE))
                }
                Some(Err(e)) => appearance::status(ui, &format!("Failed: {e}")),
                None => {}
            }
        });
        output
    }
}

fn load(path: &str) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    Image::new(bytes).map_err(|e| e.to_string())
}

fn image_facts(ui: &mut egui::Ui, image: &Image, v0: bool) {
    let mut facts = vec![format!("{} B", image.len())];
    if v0 {
        if let Err(e) = image.check_header() {
            appearance::status(ui, &format!("Failed: {e}"));
            return;
        }
        if let Some(v) = image.version() {
            facts.push(format!("image version {}", version_text(v)));
        }
        if let Some(name) = image.project_text() {
            facts.push(format!("project “{name}”"));
        }
    }
    ui.label(facts.join(" · "));
    if v0 && image.magic() == Magic::Other {
        ui.colored_label(
            appearance::WARNING,
            format!(
                "{} No DMKJ/JKMD identifier · the bootloader decides",
                icon::WARNING
            ),
        );
    }
}

fn table_summary(ui: &mut egui::Ui, axis: Axis, table: &Table) {
    let side = match axis {
        Axis::Motor => "Motor side",
        Axis::Output => "Output shaft",
    };
    let peak = table.points.iter().fold(0f32, |m, v| m.max(v.abs()));
    let mut facts = vec![
        format!("{side} calibrated"),
        format!("{} points", table.points.len()),
        format!("peak |value| {peak:.5}"),
    ];
    match &table.header {
        Header::Motor {
            effective_length,
            angle_offset,
            electrical_offset,
        } => facts.extend([
            format!("effective length {effective_length}"),
            format!("angle offset {angle_offset}"),
            format!("electrical offset {electrical_offset}"),
        ]),
        Header::Output { coefficients, .. } => {
            let list: Vec<_> = coefficients.iter().map(f32::to_string).collect();
            facts.push(format!("coefficients {}", list.join(", ")));
        }
    }
    appearance::status(ui, &format!("{} {}", icon::CHECK_CIRCLE, facts.join(" · ")));
}

fn special_table_summary(ui: &mut egui::Ui, axis: special::Axis, table: &special::Table) {
    let side = match axis {
        special::Axis::Motor => "Motor side",
        special::Axis::Output => "Output shaft",
    };
    let present = table.points.iter().flatten().count();
    let missing = table.points.len().saturating_sub(present);
    let peak = table
        .points
        .iter()
        .flatten()
        .fold(0f32, |m, v| m.max(v.abs()));
    let mut facts = vec![
        format!("6012 {side} calibrated"),
        format!("{present} points"),
        format!("peak |value| {peak:.5} rad"),
    ];
    if missing > 0 {
        facts.push(format!("{missing} missing"));
    }
    if let Some(progress) = table.progress {
        facts.push(format!("progress {progress}"));
    }
    appearance::status(ui, &format!("{} {}", icon::CHECK_CIRCLE, facts.join(" · ")));
}

#[cfg(test)]
mod tests {
    use super::super::{App, Command, Page, Source, wait};
    use super::*;
    use crate::simulator::Profile;

    fn connect(profile: Profile) -> (App, Motor) {
        let mut app = App::new(Source::Simulation);
        app.profile = profile;
        app.connect();
        wait(&mut app, |app| app.connected());
        app.only_mut().submit(Command::Discover);
        wait(&mut app, |app| app.target().is_some());
        let motor = app.target().unwrap();
        wait(&mut app, |app| {
            let c = app.only();
            !c.busy && c.protocols.contains_key(&motor) && c.panels.contains_key(&motor)
        });
        app.page = Page::Maintenance;
        (app, motor)
    }

    #[test]
    fn the_detected_protocol_decides_what_is_offered() {
        let protocol = |protocol| Detection {
            motor: Motor {
                esc: can::StandardId::new(1).unwrap(),
                master: can::StandardId::ZERO,
            },
            protocol,
        };
        assert_eq!(offer(None), Offer::None);
        let undetermined = protocol(Protocol::Undetermined {
            application: Some(*b"6620"),
            bootloader: None,
        });
        assert_eq!(offer(Some(&undetermined)), Offer::None);
        let legacy = protocol(Protocol::Legacy {
            application: *b"6620",
            bootloader: [0; 4],
        });
        assert_eq!(offer(Some(&legacy)), Offer::Legacy);
    }

    #[test]
    fn identification_runs_on_the_worker_and_shows_its_values() {
        let (mut app, motor) = connect(Profile::V0);
        app.only_mut()
            .start_maintenance(motor, Task::Identify(Pair(1, 0)));
        assert!(app.only().busy);
        wait(&mut app, |app| !app.only().busy);
        let panel = &app.only().maintenance[&motor];
        assert!(
            matches!(panel.identified, Some(Ok(_))),
            "{}",
            app.only().status
        );
    }

    #[test]
    fn a_cancelled_update_is_reported_as_a_failure_and_redetected() {
        let (mut app, motor) = connect(Profile::V0);
        let mut bytes = vec![0; 200_000];
        bytes[60..69].copy_from_slice(b"SIM-MOTOR");
        let image = Image::new(bytes).unwrap();
        app.only_mut()
            .start_maintenance(motor, Task::Update(Side::Normal(Pair(1, 0)), image));
        wait(&mut app, |app| {
            app.only().maintenance[&motor]
                .running
                .as_ref()
                .is_some_and(|r| r.phase == "Writing")
        });
        app.only_mut().cancel("Cancelling");
        wait(&mut app, |app| {
            !app.only().busy && app.only().protocols.contains_key(&motor)
        });
        let Some(Err(e)) = &app.only().maintenance[&motor].firmware else {
            panic!("{}", app.only().status)
        };
        assert!(e.starts_with("cancelled at “Writing”"), "{e}");
        // Left in the bootloader, the motor now offers only the update.
        assert_eq!(offer(app.only().protocols.get(&motor)), Offer::V0Boot);
    }

    #[test]
    fn a_disconnect_during_an_update_is_never_a_success() {
        let (mut app, motor) = connect(Profile::Dm3520);
        let image = Image::new(vec![1; 300_000]).unwrap();
        app.only_mut()
            .start_maintenance(motor, Task::UpdateLegacy(image));
        wait(&mut app, |app| {
            app.only().maintenance[&motor]
                .running
                .as_ref()
                .is_some_and(|r| r.phase == "Writing")
        });
        let c = app.only_mut();
        c.close("Disconnected by operator", &mut Default::default());
        let Some(Err(e)) = &c.maintenance[&motor].firmware else {
            panic!()
        };
        assert!(e.contains("result is unknown"), "{e}");
    }

    #[test]
    fn legacy_6012_calibration_and_special_requests_run_on_the_worker() {
        let (mut app, motor) = connect(Profile::Dm3520);
        for axis in [special::Axis::Motor, special::Axis::Output] {
            app.only_mut()
                .start_maintenance(motor, Task::Calibrate6012(axis));
            wait(&mut app, |app| !app.only().busy);
            let panel = &app.only().maintenance[&motor];
            let Some((got_axis, Ok(table))) = &panel.special_calibrated else {
                panic!("{}", app.only().status);
            };
            assert_eq!(*got_axis, axis);
            assert_eq!(table.points.len(), 64);
        }
        app.only_mut()
            .start_maintenance(motor, Task::IdentifySpecial(Model::F12));
        wait(&mut app, |app| !app.only().busy);
        assert!(matches!(
            app.only().maintenance[&motor].special_identified,
            Some((Model::F12, Ok(())))
        ));
        app.only_mut()
            .start_maintenance(motor, Task::CalibrateH6215);
        wait(&mut app, |app| !app.only().busy);
        assert!(matches!(
            app.only().maintenance[&motor].special_h6215,
            Some(Ok(()))
        ));
    }

    #[test]
    fn confirmation_code_requires_exact_match_and_rotates_after_start() {
        let mut panel = Panel::default();
        let first = panel.confirmation.code.clone();
        assert_eq!(first.len(), 4);
        assert!(first.chars().all(|c| c.is_ascii_digit()));
        assert!(!panel.confirmation.matches());
        panel.confirmation.input = format!(" {first} ");
        assert!(panel.confirmation.matches());
        panel.started(&Task::Identify(Pair(1, 0)));
        assert!(panel.confirmation.input.is_empty());
        assert!(!panel.confirmation.matches());
        // Starting firmware update does not consume the motor-motion code.
        let second = panel.confirmation.code.clone();
        panel.confirmation.input = second.clone();
        panel.started(&Task::UpdateLegacy(Image::new(vec![1; 16]).unwrap()));
        assert_eq!(panel.confirmation.code, second);
        assert!(panel.confirmation.matches());
    }

    #[test]
    fn identify_then_calibrate_runs_both_steps_in_sequence() {
        let (mut app, motor) = connect(Profile::V0);
        app.only_mut()
            .start_maintenance(motor, Task::IdentifyThenCalibrate(Pair(1, 0)));
        wait(&mut app, |app| !app.only().busy);
        let panel = &app.only().maintenance[&motor];
        assert!(
            matches!(panel.identified, Some(Ok(_))),
            "{}",
            app.only().status
        );
        assert!(
            matches!(panel.calibrated, Some((Axis::Motor, Ok(_)))),
            "{}",
            app.only().status
        );
    }

    #[test]
    fn identify_then_calibrate_stops_when_identification_fails() {
        let (mut app, motor) = connect(Profile::Dm3520);
        // Legacy motor will not answer V0 identification; calibration must not run.
        app.only_mut()
            .start_maintenance(motor, Task::IdentifyThenCalibrate(Pair(1, 0)));
        wait(&mut app, |app| !app.only().busy);
        let panel = &app.only().maintenance[&motor];
        assert!(matches!(panel.identified, Some(Err(_))));
        assert!(panel.calibrated.is_none());
    }

    #[test]
    fn output_shaft_inspection_and_modulation_run_on_the_worker() {
        let (mut app, motor) = connect(Profile::V0);
        app.only_mut()
            .start_maintenance(motor, Task::InspectTable(Pair(1, 0), Axis::Output));
        wait(&mut app, |app| !app.only().busy);
        let Some((Axis::Output, Ok(table))) = &app.only().maintenance[&motor].calibrated else {
            panic!("{}", app.only().status);
        };
        assert_eq!(table.points.len(), 64);

        app.only_mut()
            .start_maintenance(motor, Task::Modulate(Pair(1, 0), Axis::Output));
        wait(&mut app, |app| !app.only().busy);
        let Some((Axis::Output, Ok(m))) = &app.only().maintenance[&motor].modulated else {
            panic!("{}", app.only().status);
        };
        assert_eq!(m.detail, 1);
    }

    #[test]
    fn frequency_sweep_and_quality_analysis_run_on_the_worker() {
        let (mut app, motor) = connect(Profile::V0);
        // Inspecting the output shaft table computes quality and harmonic analysis.
        app.only_mut()
            .start_maintenance(motor, Task::InspectTable(Pair(1, 0), Axis::Output));
        wait(&mut app, |app| !app.only().busy);
        let quality = app.only().maintenance[&motor]
            .calibrated_quality
            .as_ref()
            .expect("quality analysis populated");
        assert_eq!(quality.dominant.unwrap().order, 2);

        let cfg = sweep::Config {
            target: sweep::Loop::Current,
            start_hz: 10.,
            end_hz: 600.,
            count: 10,
            ..Default::default()
        };
        app.only_mut()
            .start_maintenance(motor, Task::Sweep(Pair(1, 0), cfg));
        wait(&mut app, |app| !app.only().busy);
        let Some(Ok(swept)) = &app.only().maintenance[&motor].swept else {
            panic!("{}", app.only().status);
        };
        assert_eq!(swept.points.len(), 10);
        assert_eq!(swept.valid_count(), 8);
    }
}
