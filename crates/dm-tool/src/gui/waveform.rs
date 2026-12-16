use super::{
    periodic::{Request, Schedule, unique},
    worker::{Command, Record},
};
use can::Origin;
use dm_motor::{Feedback, Motor, Traffic};
use eframe::egui;
use egui_plot::{Legend, Line, LineStyle, Plot};
use std::{collections::VecDeque, path::Path, time::Duration};

#[derive(Clone, Copy)]
struct Sample {
    time: Duration,
    f: Feedback,
}
const SERIES: [&str; 5] = [
    "Position (raw)",
    "Velocity (raw)",
    "Torque (raw)",
    "MOS (°C)",
    "Winding (°C)",
];
fn values(f: Feedback) -> [u16; 5] {
    [
        f.position,
        f.velocity,
        f.torque,
        u16::from(f.mos_celsius),
        u16::from(f.winding_celsius),
    ]
}
pub(super) struct Waveform {
    samples: VecDeque<Sample>,
    evicted: usize,
    target: Option<Motor>,
    visible: usize,
    series: [bool; 5],
    cursor: usize,
    follow: bool,
    interval: String,
    count: String,
    speed: String,
    velocity: bool,
    path: String,
    export_result: String,
}
impl Default for Waveform {
    fn default() -> Self {
        Self {
            samples: VecDeque::new(),
            evicted: 0,
            target: None,
            visible: 100,
            series: [true, false, false, false, false],
            cursor: 0,
            follow: true,
            interval: "100".into(),
            count: "10".into(),
            speed: "0".into(),
            velocity: false,
            path: String::new(),
            export_result: String::new(),
        }
    }
}
impl Waveform {
    pub fn observe(&mut self, record: &Record, motors: &[Motor]) {
        let Traffic::Received(rx) = &record.traffic else {
            return;
        };
        if rx.origin == Origin::OwnEcho {
            return;
        }
        if let Ok(f) = Feedback::decode(&rx.frame, motors) {
            if self.samples.len() == 4096 {
                self.samples.pop_front();
                self.evicted += 1;
            }
            self.samples.push_back(Sample {
                time: record.elapsed,
                f,
            });
        }
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        target: Option<Motor>,
        motors: &[Motor],
        ready: bool,
        active: bool,
    ) -> Option<Command> {
        if let Some(m) = target
            && self.target != Some(m)
        {
            self.target = Some(m);
            self.follow = true;
            self.export_result.clear();
        }
        let m = self.target?;
        let mut command = None;
        ui.collapsing("Periodic transmission and waveforms", |ui| {
            let identifiable = unique(m, motors);
            if ready && !identifiable {
                ui.label("Feedback is ambiguous for this master ID and ESC ID nibble.");
            }
            ui.add_enabled_ui(ready && identifiable, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut self.velocity, false, "Request status");
                    ui.radio_value(&mut self.velocity, true, "Velocity command");
                });
                if self.velocity {
                    let l = ui.label("Velocity (rad/s)");
                    ui.text_edit_singleline(&mut self.speed).labelled_by(l.id);
                    ui.add_enabled_ui(!active, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Enable velocity mode motor").clicked() {
                                command = Some(Command::Enable(m, true));
                            }
                            if ui.button("Disable motor").clicked() {
                                command = Some(Command::Enable(m, false));
                            }
                        });
                    });
                }
                let l = ui.label("Interval (1–60000 ms)");
                ui.text_edit_singleline(&mut self.interval)
                    .labelled_by(l.id);
                let l = ui.label("Count (0 repeats until stopped)");
                ui.text_edit_singleline(&mut self.count).labelled_by(l.id);
                let request = if self.velocity {
                    self.speed
                        .parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map(Request::Velocity)
                } else {
                    Some(Request::Status)
                };
                let config = self
                    .interval
                    .parse::<u64>()
                    .ok()
                    .filter(|v| (1..=60000).contains(v))
                    .zip(self.count.parse::<u32>().ok())
                    .zip(request)
                    .map(|((ms, n), request)| Schedule {
                        motor: m,
                        request,
                        interval: Duration::from_millis(ms),
                        count: (n != 0).then_some(n),
                    });
                if config.is_none() {
                    ui.label("Invalid interval, count or velocity.");
                }
                if ui
                    .add_enabled(
                        config.is_some(),
                        egui::Button::new(if active {
                            "Update periodic transmission"
                        } else {
                            "Start periodic transmission"
                        }),
                    )
                    .clicked()
                    && let Some(c) = config
                {
                    command = Some(Command::Stream(c));
                }
            });
            if ui
                .add_enabled(active, egui::Button::new("Stop periodic transmission"))
                .clicked()
            {
                command = Some(Command::StopStream);
            }
            self.plot(ui, m);
        });
        command
    }
    fn plot(&mut self, ui: &mut egui::Ui, m: Motor) {
        let data: Vec<_> = self
            .samples
            .iter()
            .filter(|s| s.f.motor == m)
            .copied()
            .collect();
        ui.label(format!(
            "ESC {:03X} · Master {:03X} · {} samples · {} evicted",
            m.esc.as_raw(),
            m.master.as_raw(),
            data.len(),
            self.evicted
        ));
        if data.is_empty() {
            ui.label("No feedback received");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (i, name) in SERIES.iter().enumerate() {
                ui.checkbox(&mut self.series[i], *name);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Visible samples");
            for n in [25, 100, 500, 4096] {
                ui.radio_value(&mut self.visible, n, n.to_string());
            }
        });
        let range = &data[data.len().saturating_sub(self.visible)..];
        Plot::new(("feedback", m.esc.as_raw(), m.master.as_raw(), self.visible))
            .height(180.)
            .legend(Legend::default())
            .x_axis_label("Time (s)")
            .show(ui, |plot| {
                for (i, name) in SERIES.iter().enumerate().filter(|(i, _)| self.series[*i]) {
                    let points: Vec<[f64; 2]> = range
                        .iter()
                        .map(|s| [s.time.as_secs_f64(), f64::from(values(s.f)[i])])
                        .collect();
                    let style = match i {
                        0 => LineStyle::Solid,
                        1 => LineStyle::dashed_dense(),
                        2 => LineStyle::dotted_dense(),
                        3 => LineStyle::dashed_loose(),
                        _ => LineStyle::dotted_loose(),
                    };
                    plot.line(Line::new(*name, points).style(style));
                }
            });
        self.cursor = if self.follow {
            data.len() - 1
        } else {
            self.cursor.min(data.len() - 1)
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.cursor > 0, egui::Button::new("Previous sample"))
                .clicked()
            {
                self.follow = false;
                self.cursor -= 1;
            }
            if ui
                .add_enabled(
                    self.cursor + 1 < data.len(),
                    egui::Button::new("Next sample"),
                )
                .clicked()
            {
                self.follow = false;
                self.cursor += 1;
            }
            ui.checkbox(&mut self.follow, "Follow latest");
        });
        let s = data[self.cursor];
        ui.label(format!(
            "Sample {} · {:.6} s · state {:X}",
            self.cursor + 1,
            s.time.as_secs_f64(),
            s.f.state
        ));
        for (i, name) in SERIES.iter().enumerate().filter(|(i, _)| self.series[*i]) {
            ui.monospace(format!("{name}: {}", values(s.f)[i]));
        }
        let l = ui.label("CSV path");
        ui.text_edit_singleline(&mut self.path).labelled_by(l.id);
        if ui
            .add_enabled(
                !self.path.trim().is_empty(),
                egui::Button::new("Save captured samples"),
            )
            .clicked()
        {
            self.export_result = match export(Path::new(&self.path), &data) {
                Ok(()) => format!("Saved {} samples", data.len()),
                Err(e) => format!("Export failed: {e}"),
            };
        }
        if !self.export_result.is_empty() {
            ui.label(&self.export_result);
        }
    }
}

fn export(path: &Path, data: &[Sample]) -> std::io::Result<()> {
    use std::io::{BufWriter, Write};
    super::save_new(path, |out| {
        let mut file = BufWriter::new(out);
        writeln!(
            file,
            "time_ns,esc_id,master_id,state,position_raw,velocity_raw,torque_raw,mos_c,winding_c"
        )?;
        for s in data {
            let f = s.f;
            writeln!(
                file,
                "{},{},{},{},{},{},{},{},{}",
                s.time.as_nanos(),
                f.motor.esc.as_raw(),
                f.motor.master.as_raw(),
                f.state,
                f.position,
                f.velocity,
                f.torque,
                f.mos_celsius,
                f.winding_celsius
            )?;
        }
        file.flush()
    })
}
