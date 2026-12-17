use super::{
    appearance::{self, icon},
    registers::Panel,
    worker::{Command, Schedule, Transmit},
};
use dm_motor::{Action, Limits, Mode, Motor, RegisterWrite, Setpoint};
use eframe::egui;
use std::time::Duration;

pub(super) fn mode_text(mode: Mode) -> &'static str {
    match mode {
        Mode::Mit => "MIT",
        Mode::PositionVelocity => "Position–velocity",
        Mode::Velocity => "Velocity",
        Mode::Pvt => "PVT",
        Mode::Csp => "CSP",
        Mode::Csv => "CSV",
        Mode::Cst => "CST",
    }
}

/// DMTool sends enable and disable twice.
pub(super) fn action(motor: Motor, mode: Mode, action: Action) -> Option<Transmit> {
    let frame = motor.action(mode, action)?;
    let twice = matches!(action, Action::Enable | Action::Disable);
    Some(Transmit::Once(vec![frame; if twice { 2 } else { 1 }]))
}

const RPM: f64 = 60. / std::f64::consts::TAU;

/// The unit velocities are shown and entered in. Frames always use rad/s.
pub(super) fn velocity_unit(rpm: bool) -> (&'static str, f64) {
    if rpm { ("rpm", RPM) } else { ("rad/s", 1.) }
}

pub(super) struct View<'a> {
    pub panel: Option<&'a Panel>,
    pub rpm: bool,
    /// No exchange is in progress.
    pub idle: bool,
    /// Periodic transmission is active.
    pub active: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Request {
    Setpoint,
    Status,
}

pub(super) enum Output {
    Exchange(Command),
    Transmit(Transmit),
}

pub(super) struct Drive {
    /// Used while the motor's own mode is unknown.
    fallback: Mode,
    request: Request,
    position: f32,
    velocity: f32,
    torque: f32,
    kp: f32,
    kd: f32,
    current: f32,
    interval_ms: u64,
    count: u32,
    sent: Option<Schedule>,
}
impl Default for Drive {
    fn default() -> Self {
        Self {
            fallback: Mode::Mit,
            request: Request::Setpoint,
            position: 0.,
            velocity: 0.,
            torque: 0.,
            kp: 0.,
            kd: 1.,
            current: 0.1,
            interval_ms: 10,
            count: 0,
            sent: None,
        }
    }
}

impl Drive {
    pub fn mode(&self, reported: Option<Mode>) -> Mode {
        reported.unwrap_or(self.fallback)
    }

    fn setpoint(&self, mode: Mode) -> Setpoint {
        let &Self {
            position,
            velocity,
            torque,
            kp,
            kd,
            current,
            ..
        } = self;
        match mode {
            Mode::Mit => Setpoint::Mit {
                position,
                velocity,
                kp,
                kd,
                torque,
            },
            Mode::PositionVelocity => Setpoint::PositionVelocity { position, velocity },
            Mode::Velocity => Setpoint::Velocity { velocity },
            Mode::Pvt => Setpoint::Pvt {
                position,
                velocity,
                current,
            },
            Mode::Csp => Setpoint::Csp { position, velocity },
            Mode::Csv => Setpoint::Csv { velocity },
            Mode::Cst => Setpoint::Cst { torque },
        }
    }

    fn sliders(&mut self, ui: &mut egui::Ui, mode: Mode, limits: Limits, rpm: bool) {
        let (unit, factor) = velocity_unit(rpm);
        let Limits {
            position: p,
            velocity: v,
            torque: t,
            kp,
            kd,
        } = limits;
        let uses_position = matches!(
            mode,
            Mode::Mit | Mode::PositionVelocity | Mode::Pvt | Mode::Csp
        );
        let uses_torque = matches!(mode, Mode::Mit | Mode::Cst);
        let mit = mode == Mode::Mit;
        let velocity_name = format!("Velocity ({unit})");
        egui::Grid::new("setpoint").num_columns(2).show(ui, |ui| {
            for (used, name, value, range, factor) in [
                (
                    uses_position,
                    "Position (rad)",
                    &mut self.position,
                    -p..=p,
                    1.,
                ),
                (
                    mode != Mode::Cst,
                    velocity_name.as_str(),
                    &mut self.velocity,
                    -v..=v,
                    factor,
                ),
                (uses_torque, "Torque (N·m)", &mut self.torque, -t..=t, 1.),
                (mit, "Kp", &mut self.kp, 0.0..=kp, 1.),
                (mit, "Kd", &mut self.kd, 0.0..=kd, 1.),
                (
                    mode == Mode::Pvt,
                    "Current (fraction of maximum)",
                    &mut self.current,
                    0.0..=1.,
                    1.,
                ),
            ] {
                if used {
                    let label = ui.label(name);
                    ui.horizontal(|ui| {
                        let shown = |v: f32| f64::from(v) * factor;
                        // 入力途中の数値を、送信中の指令へ反映しない。
                        ui.add(
                            egui::Slider::from_get_set(
                                shown(*range.start())..=shown(*range.end()),
                                |entered| {
                                    if let Some(v) = entered {
                                        *value = (v / factor) as f32;
                                    }
                                    shown(*value)
                                },
                            )
                            .clamping(egui::SliderClamping::Never)
                            .update_while_editing(false)
                            .max_decimals(3),
                        )
                        .labelled_by(label.id);
                        let reset = format!("Set {name} to 0");
                        if appearance::icon_button(ui, true, "0", &reset).clicked() {
                            *value = 0.;
                        }
                    });
                    ui.end_row();
                }
            }
        });
    }

    pub fn show(&mut self, ui: &mut egui::Ui, motor: Motor, view: View) -> Vec<Output> {
        let View {
            panel,
            rpm,
            idle,
            active,
        } = view;
        let mut out = vec![];
        let reported = panel.and_then(Panel::mode);
        let limits = panel.and_then(Panel::limits);
        let mode = self.mode(reported);
        ui.horizontal_wrapped(|ui| {
            ui.label("Mode");
            for candidate in Mode::ALL {
                let button = egui::Button::selectable(mode == candidate, mode_text(candidate));
                let refused = panel.is_some_and(|p| p.refuses(candidate));
                let mut response = ui.add_enabled(idle && !refused, button);
                if refused {
                    response = response.on_disabled_hover_text("This motor refused the mode.");
                }
                if response.clicked() && candidate != mode {
                    self.fallback = candidate;
                    // 前のモードの指令IDでは、切替後のモーターに届かない。
                    if active {
                        out.push(Output::Transmit(Transmit::Periodic(None)));
                    }
                    let value = (candidate as u32).to_string();
                    let write = RegisterWrite::parse(10, &value).expect("modes are in range");
                    out.push(Output::Exchange(Command::Write(motor, vec![write])));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (icon, label, kind) in [
                (icon::TARGET, "Set zero position", Action::SaveZero),
                (icon::BROOM, "Clear error", Action::ClearError),
            ] {
                if appearance::button(ui, true, icon, label).clicked() {
                    out.extend(action(motor, mode, kind).map(Output::Transmit));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Send");
            ui.radio_value(&mut self.request, Request::Setpoint, "Setpoint");
            ui.radio_value(&mut self.request, Request::Status, "Status request")
                .on_hover_text("Some firmware versions, such as 6620, do not answer it.");
        });
        let frame = match (self.request, limits) {
            (Request::Status, _) => Some(motor.status_request()),
            (Request::Setpoint, Some(limits)) => {
                self.sliders(ui, mode, limits, rpm);
                let frame = motor.command(self.setpoint(mode), limits);
                if frame.is_none() {
                    ui.label("This ESC ID leaves no CAN ID for the selected mode.");
                }
                frame
            }
            (Request::Setpoint, None) => {
                ui.label("Read PMAX, VMAX and TMAX on the Registers page to scale setpoints.");
                None
            }
        };
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Interval (ms)");
            ui.add(egui::DragValue::new(&mut self.interval_ms).range(1..=60000))
                .labelled_by(label.id);
            let label = ui.label("Count (0 = unlimited)");
            ui.add(egui::DragValue::new(&mut self.count))
                .labelled_by(label.id);
        });
        let schedule = frame.map(|frame| Schedule {
            frame,
            interval: Duration::from_millis(self.interval_ms),
            count: (self.count != 0).then_some(self.count),
        });
        ui.horizontal_wrapped(|ui| {
            let ready = schedule.is_some();
            if appearance::button(ui, ready, icon::PAPER_PLANE_TILT, "Send once").clicked() {
                let frame = schedule.as_ref().unwrap().frame.clone();
                out.push(Output::Transmit(Transmit::Once(vec![frame])));
            }
            if !active
                && appearance::button(ui, ready, icon::REPEAT, "Start periodic transmission")
                    .clicked()
            {
                self.sent = schedule.clone();
                out.push(Output::Transmit(Transmit::Periodic(schedule.clone())));
            }
            if active
                && appearance::button(ui, true, icon::STOP, "Stop periodic transmission").clicked()
            {
                out.push(Output::Transmit(Transmit::Periodic(None)));
            }
        });
        if active && out.is_empty() && schedule.is_some() && schedule != self.sent {
            self.sent = schedule.clone();
            out.push(Output::Transmit(Transmit::Periodic(schedule)));
        }
        out
    }
}
