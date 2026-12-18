//! Parameter identification, encoder calibration and firmware update of the
//! selected motor. Each runs on the channel worker, one at a time.
use super::appearance::{self, icon};
use super::protocol::legacy_version;
use can::Channel;
use dm_motor::maintenance::{
    RunError,
    calibration::{self, Axis, Calibration, Header, Sample, Table},
    identification::{self, Identification, Identified},
    image::{Image, Magic},
    legacy::{self, LegacyUpdate},
    update::{self, Update},
};
use dm_motor::v0::{Pair, version_text};
use dm_motor::{Controller, Detection, Motor, Protocol, Side, Traffic};
use eframe::egui;
use egui_plot::{Line, Plot, Points};
use std::time::{Duration, Instant};

pub(super) enum Task {
    Identify(Pair),
    Calibrate(Pair, Axis),
    Update(Side, Image),
    UpdateLegacy(Image),
}

impl Task {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Identify(_) => "Identifying parameters",
            Self::Calibrate(..) => "Calibrating the encoder",
            Self::Update(..) | Self::UpdateLegacy(_) => "Updating the firmware",
        }
    }

    fn kind(&self) -> Kind {
        match self {
            Self::Identify(_) => Kind::Identification,
            Self::Calibrate(_, axis) => Kind::Calibration(*axis),
            Self::Update(..) | Self::UpdateLegacy(_) => Kind::Firmware,
        }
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
}

pub(super) enum Finished {
    Identified(Result<Identified, String>),
    Calibrated(Axis, Result<Table, String>),
    /// The version read back, or why the update did not complete.
    Firmware(Result<String, String>),
}

/// Reports at most every 100 ms, and on every phase change.
struct Throttle<F> {
    send: F,
    last: Option<Instant>,
    phase: String,
    samples: Vec<Sample>,
    seen: usize,
}

impl<F: FnMut(Progress)> Throttle<F> {
    fn new(send: F) -> Self {
        Self {
            send,
            last: None,
            phase: String::new(),
            samples: vec![],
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
        (self.send)(Progress {
            phase,
            fraction,
            samples,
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
}

const NO_V0_ID: &str = "the motor ID has no V0 request ID";

pub(super) fn execute<C: Channel>(
    motor: Motor,
    task: Task,
    bus: &mut Controller<C>,
    cancelled: impl Fn() -> bool,
    report: impl FnMut(Progress),
    trace: impl FnMut(Traffic),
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
        Task::Calibrate(pair, axis) => {
            let Some(mut p) = Calibration::new(motor.esc, pair, axis) else {
                return Finished::Calibrated(axis, Err(NO_V0_ID.into()));
            };
            let run = bus.run(&mut p, cancelled, |p| throttle.calibration(p), trace);
            throttle.offer(String::new(), None);
            Finished::Calibrated(axis, conclude(run, p.outcome().cloned(), procedure_stopped))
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
    Calibration(Axis),
    Firmware,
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
    running: Option<Running>,
    samples: Vec<Sample>,
    identified: Option<Result<Identified, String>>,
    calibrated: Option<(Axis, Result<Table, String>)>,
    firmware: Option<Result<String, String>>,
}

impl Panel {
    pub fn started(&mut self, task_kind: &Task) {
        let kind = task_kind.kind();
        match kind {
            Kind::Identification => self.identified = None,
            Kind::Calibration(_) => {
                self.calibrated = None;
                self.samples.clear();
            }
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
            Finished::Calibrated(_, r) => ("Calibration", r.as_ref().err()),
            Finished::Firmware(r) => ("Firmware update", r.as_ref().err()),
        };
        let status = match failure {
            Some(e) => format!("Failed: {name}: {e}"),
            None => format!("{name} finished"),
        };
        match finished {
            Finished::Identified(r) => self.identified = Some(r),
            Finished::Calibrated(axis, r) => self.calibrated = Some((axis, r)),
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
            Kind::Calibration(axis) => self.calibrated = Some((axis, Err(text))),
            Kind::Firmware => self.firmware = Some(Err(text)),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        detection: Option<&Detection>,
        idle: bool,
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
        let idle = idle && self.running.is_none();
        if ui.available_width() < 900. {
            let output = self.procedures(ui, offer, idle);
            ui.add_space(8.);
            return self.firmware(ui, offer, idle).or(output);
        }
        let mut output = None;
        ui.columns_const(|[left, right]| {
            output = self.procedures(left, offer, idle);
            output = self.firmware(right, offer, idle).or(output.take());
        });
        output
    }

    fn procedures(&self, ui: &mut egui::Ui, offer: Offer, idle: bool) -> Option<Output> {
        let Offer::V0(pair) = offer else {
            ui.label(match offer {
                Offer::Legacy => {
                    "Identification and calibration use V0 commands; this motor answers the legacy protocol."
                }
                _ => "Identification and calibration need the application; this motor answers only from its bootloader.",
            });
            return None;
        };
        let output = self.identification(ui, pair, idle);
        ui.add_space(8.);
        self.calibration(ui, pair, idle).or(output)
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

    fn calibration(&self, ui: &mut egui::Ui, pair: Pair, idle: bool) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} Encoder calibration", icon::COMPASS));
                for (axis, label) in [
                    (Axis::Motor, "Calibrate motor side"),
                    (Axis::Output, "Calibrate output shaft"),
                ] {
                    if appearance::button(ui, idle, icon::PLAY, label).clicked() {
                        output = Some(Output::Start(Task::Calibrate(pair, axis)));
                    }
                }
                ui.label(format!("{} Motor turns · no load", icon::WARNING));
            });
            if let Some(r) = self.running(|k| matches!(k, Kind::Calibration(_))) {
                output = Self::activity(ui, r).or(output.take());
            }
            if let Some((axis, result)) = &self.calibrated {
                match result {
                    Ok(table) => table_summary(ui, *axis, table),
                    Err(e) => appearance::status(ui, &format!("Failed: {e}")),
                }
            }
            self.calibration_plot(ui);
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
}
