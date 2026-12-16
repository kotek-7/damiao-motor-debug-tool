use super::{
    periodic::{Request, Schedule, unique},
    worker::{Command, Record},
};
use can::Origin;
use dm_motor::{BatchRow, Feedback, Motor, RowResult, Traffic};
use eframe::egui;
use egui_plot::{Legend, Line, LineStyle, Plot};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    time::Duration,
};

#[derive(Clone, Copy)]
struct Sample {
    sequence: usize,
    time: Duration,
    f: Feedback,
    payload: [u8; 8],
    physical: Option<[f64; 3]>,
}
fn physical(f: Feedback, limits: [f64; 3]) -> [f64; 3] {
    let raw = [f.position, f.velocity, f.torque];
    let max = [65535., 4095., 4095.];
    std::array::from_fn(|i| (2. * f64::from(raw[i]) / max[i] - 1.) * limits[i])
}
fn nearest(data: &[Sample], t: f64) -> usize {
    let right = data.partition_point(|s| s.time.as_secs_f64() < t);
    if right == 0 {
        return 0;
    }
    if right == data.len()
        || t - data[right - 1].time.as_secs_f64() <= data[right].time.as_secs_f64() - t
    {
        right - 1
    } else {
        right
    }
}
fn slope(start: Sample, end: Sample, index: usize) -> Option<f64> {
    let dt = end.time.checked_sub(start.time)?.as_secs_f64();
    (dt > 0.).then(|| (f64::from(values(end.f)[index]) - f64::from(values(start.f)[index])) / dt)
}
const SERIES: [&str; 5] = [
    "Position (raw)",
    "Velocity (raw)",
    "Torque (raw)",
    "MOS (°C)",
    "Winding (°C)",
];
pub(super) const VISIBLE_SAMPLES: [usize; 4] = [25, 100, 500, 4096];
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
    limits: HashMap<Motor, [f64; 3]>,
    anchor: Option<Sample>,
    evicted: usize,
    target: Option<Motor>,
    pub(super) visible: usize,
    series: [bool; 5],
    cursor: usize,
    selected_sample: Option<usize>,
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
            limits: HashMap::new(),
            anchor: None,
            evicted: 0,
            target: None,
            visible: 100,
            series: [true, false, false, false, false],
            cursor: 0,
            selected_sample: None,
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
    pub fn register_limits(&mut self, m: Motor, rows: &[BatchRow]) {
        if !rows.iter().any(|row| (21..=23).contains(&row.rid)) {
            return;
        }
        let mut limits = [0.; 3];
        for (i, limit) in limits.iter_mut().enumerate() {
            if let Some(RowResult::Read(bytes)) = rows
                .iter()
                .find(|row| usize::from(row.rid) == 21 + i)
                .map(|r| &r.result)
            {
                *limit = f64::from(f32::from_le_bytes(*bytes));
            }
        }
        if limits.iter().all(|v| v.is_finite() && *v > 0.) {
            self.limits.insert(m, limits);
        } else {
            self.limits.remove(&m);
        }
    }

    pub fn has_target(&self) -> bool {
        self.target.is_some()
    }
    pub fn last_state(&self, m: Motor) -> Option<(Duration, u8)> {
        self.samples
            .iter()
            .rev()
            .find(|s| s.f.motor == m)
            .map(|s| (s.time, s.f.state))
    }
    pub fn observe(&mut self, record: &Record, motors: &[Motor]) {
        let Traffic::Received(rx) = &record.traffic else {
            return;
        };
        if rx.origin == Origin::OwnEcho {
            return;
        }
        if let Ok(f) = Feedback::decode(&rx.frame, motors)
            && let Ok(payload) = rx.frame.data().try_into()
        {
            if self.samples.len() == 4096 {
                self.samples.pop_front();
                self.evicted += 1;
            }
            self.samples.push_back(Sample {
                sequence: self.evicted + self.samples.len(),
                time: record.elapsed,
                physical: self.limits.get(&f.motor).map(|limits| physical(f, *limits)),
                f,
                payload,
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
            self.anchor = None;
            self.follow = true;
            self.export_result.clear();
        }
        let m = self.target?;
        let mut command = None;
        ui.vertical(|ui| {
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
                let request = if self.velocity {
                    self.speed
                        .parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map(Request::Velocity)
                } else {
                    Some(Request::Status)
                };
                ui.horizontal_wrapped(|ui| {
                    for (label, field) in [
                        ("Interval (ms)", &mut self.interval),
                        ("Count (0 = unlimited)", &mut self.count),
                    ] {
                        let label = ui.label(label);
                        ui.add(egui::TextEdit::singleline(field).desired_width(58.))
                            .labelled_by(label.id);
                    }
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
                    let invalid = config.is_none();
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
                    if invalid {
                        ui.label(
                            "Use an interval of 1–60000 ms, a whole count and a finite velocity.",
                        );
                    }
                });
            });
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
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "ESC {:03X} · Master {:03X} · {} samples",
                m.esc.as_raw(),
                m.master.as_raw(),
                data.len()
            ));
            if self.evicted > 0 {
                ui.label(format!("{} oldest samples discarded", self.evicted));
            }
            if !data.is_empty() {
                ui.label("Show latest");
                for n in VISIBLE_SAMPLES {
                    ui.radio_value(&mut self.visible, n, n.to_string());
                }
            }
        });
        if data.is_empty() {
            ui.label("No feedback received");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (i, name) in SERIES.iter().enumerate() {
                ui.checkbox(&mut self.series[i], *name);
            }
        });
        if !self.follow
            && let Some(sequence) = self.selected_sample
        {
            if let Ok(i) = data.binary_search_by_key(&sequence, |s| s.sequence) {
                self.cursor = i;
            } else {
                ui.label("Selected sample no longer retained");
                if ui.button("Follow latest retained sample").clicked() {
                    self.follow = true;
                }
                return;
            }
        }
        let range = &data[data.len().saturating_sub(self.visible)..];
        let plot = Plot::new(("feedback", m.esc.as_raw(), m.master.as_raw(), self.visible))
            .height(180.)
            .allow_drag(false)
            .sense(egui::Sense::click_and_drag())
            .legend(Legend::default())
            .x_axis_label("Elapsed time at reception (s)")
            .show(ui, |plot| {
                if let Some(t) = self.anchor {
                    plot.vline(egui_plot::VLine::new("Range start", t.time.as_secs_f64()));
                }
                if !self.follow
                    && let Some(point) = data.get(self.cursor)
                {
                    plot.vline(
                        egui_plot::VLine::new("Selected sample", point.time.as_secs_f64())
                            .style(LineStyle::dashed_dense()),
                    );
                }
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
        let index =
            |p| data.len() - range.len() + nearest(range, plot.transform.value_from_position(p).x);
        let primary = egui::PointerButton::Primary;
        if plot.response.drag_started_by(primary)
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
        {
            self.anchor = Some(data[index(pos)]);
        }
        if (plot.response.clicked_by(primary)
            || plot.response.dragged_by(primary)
            || plot.response.drag_stopped_by(primary))
            && let Some(p) = plot.response.interact_pointer_pos()
        {
            self.cursor = index(p);
            self.follow = false;
        }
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
        self.selected_sample = Some(s.sequence);
        let interval = self.cursor.checked_sub(1).map_or_else(String::new, |i| {
            let elapsed = s.time - data[i].time;
            format!(" · {:.3} ms after previous", elapsed.as_secs_f64() * 1000.)
        });
        ui.label(format!(
            "Sample {} · {:.6} s{interval} · state {:X}",
            self.cursor + 1,
            s.time.as_secs_f64(),
            s.f.state
        ));
        let readings: Vec<_> = SERIES
            .iter()
            .enumerate()
            .filter(|(i, _)| self.series[*i])
            .map(|(i, name)| format!("{name}: {}", values(s.f)[i]))
            .collect();
        if !readings.is_empty() {
            ui.monospace(readings.join(" · "));
        }
        ui.monospace(format!(
            "Sample RX · ID {:03X} · {}",
            s.f.motor.master.as_raw(),
            hex::encode_upper(s.payload)
        ));
        if let Some([p, v, t]) = s.physical {
            ui.label(format!("{p:.5} rad · {v:.5} rad/s · {t:.5} N·m"));
        }
        if ui.button("Mark range start at this sample").clicked() {
            self.anchor = Some(s);
        }
        if ui
            .add_enabled(self.anchor.is_some(), egui::Button::new("Clear range"))
            .clicked()
        {
            self.anchor = None;
        }
        let subset = match self.anchor {
            Some(t) => {
                let lo = t.sequence.min(s.sequence);
                let hi = t.sequence.max(s.sequence);
                if !data.iter().any(|point| point.sequence == t.sequence) {
                    ui.label("Range start no longer retained");
                    &data[..0]
                } else {
                    let selected = &data[data.partition_point(|v| v.sequence < lo)
                        ..data.partition_point(|v| v.sequence <= hi)];
                    ui.label(format!(
                        "Range {:.6}–{:.6} s · {} samples",
                        selected[0].time.as_secs_f64(),
                        selected[selected.len() - 1].time.as_secs_f64(),
                        selected.len()
                    ));
                    for (i, name) in SERIES.iter().enumerate().filter(|(i, _)| self.series[*i]) {
                        if let Some(rate) = slope(selected[0], selected[selected.len() - 1], i) {
                            ui.label(format!("{name} slope: {rate:.5}/s"));
                        }
                    }
                    selected
                }
            }
            None => data.as_slice(),
        };
        ui.collapsing("Export waveform CSV", |ui| {
            let l = ui.label("CSV path");
            ui.text_edit_singleline(&mut self.path).labelled_by(l.id);
            if ui
                .add_enabled(
                    !self.path.trim().is_empty() && !subset.is_empty(),
                    egui::Button::new("Save captured samples"),
                )
                .clicked()
            {
                self.export_result = match export(Path::new(&self.path), subset) {
                    Ok(()) => format!("Saved {} samples", subset.len()),
                    Err(e) => format!("Export failed: {e}"),
                };
            }
            if !self.export_result.is_empty() {
                ui.label(&self.export_result);
            }
        });
    }
}

fn export(path: &Path, data: &[Sample]) -> std::io::Result<()> {
    super::save_new(path, |out| {
        let mut file = csv::Writer::from_writer(out);
        file.write_record([
            "worker_elapsed_ns",
            "esc_id",
            "master_id",
            "state",
            "position_raw",
            "velocity_raw",
            "torque_raw",
            "mos_c",
            "winding_c",
            "position_rad",
            "velocity_rad_s",
            "torque_nm",
            "observation_interval_ns",
        ])?;
        for (i, sample) in data.iter().enumerate() {
            let f = sample.f;
            let physical = sample.physical.map(|values| values.map(|n| n.to_string()));
            let [position, velocity, torque] = physical.unwrap_or_default();
            let interval = i
                .checked_sub(1)
                .map(|prev| (sample.time - data[prev].time).as_nanos().to_string());
            file.serialize((
                sample.time.as_nanos().to_string(),
                f.motor.esc.as_raw(),
                f.motor.master.as_raw(),
                f.state,
                f.position,
                f.velocity,
                f.torque,
                f.mos_celsius,
                f.winding_celsius,
                position,
                velocity,
                torque,
                interval,
            ))?;
        }
        file.flush()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measured_limits_slope_and_non_overwriting_csv() {
        let id = can::StandardId::new(1).unwrap();
        let motor = Motor {
            esc: id,
            master: id,
        };
        let f = Feedback {
            motor,
            state: 1,
            position: 0,
            velocity: 4095,
            torque: 0,
            mos_celsius: 3,
            winding_celsius: 4,
        };
        let mut w = Waveform::default();
        let mut rows = [21, 22, 23].map(|rid| BatchRow {
            rid,
            result: RowResult::Read(10f32.to_le_bytes()),
        });
        w.register_limits(motor, &rows);
        let p = physical(f, w.limits[&motor]);
        assert_eq!(p, [-10., 10., -10.]);
        rows[1].result = RowResult::Read(f32::NAN.to_le_bytes());
        w.register_limits(motor, &rows);
        assert!(w.limits.is_empty());
        let a = Sample {
            sequence: 0,
            time: Duration::ZERO,
            f,
            payload: [0; 8],
            physical: None,
        };
        let b = Sample {
            sequence: 1,
            time: Duration::from_secs(2),
            f: Feedback { position: 20, ..f },
            payload: [0; 8],
            physical: Some(p),
        };
        for (t, expected) in [(-1., 0), (0.5, 0), (1., 0), (1.5, 1), (4., 1)] {
            assert_eq!(nearest(&[a, b], t), expected);
        }
        assert_eq!(slope(a, a, 0), None);
        assert_eq!(slope(b, a, 0), None);
        assert_eq!(slope(a, b, 0), Some(10.));
        let packet = Record {
            elapsed: Duration::ZERO,
            traffic: Traffic::Received(can::Reception {
                origin: Origin::Bus,
                frame: can::Frame::classic(id, &[1, 0, 0, 0, 0, 0, 30, 31]).unwrap(),
            }),
        };
        for _ in 0..4097 {
            w.observe(&packet, &[motor]);
        }
        assert_eq!(w.samples.len(), 4096);
        let retained = w.samples.make_contiguous();
        assert_eq!(retained.binary_search_by_key(&42, |s| s.sequence), Ok(41));
        assert!(retained.binary_search_by_key(&0, |s| s.sequence).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wave.csv");
        export(&path, &[a, b]).unwrap();
        assert!(export(&path, &[]).is_err());
        let rows = csv::Reader::from_path(path)
            .unwrap()
            .records()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(&rows[0][9], "");
        assert_eq!(&rows[1][9], "-10");
    }
}
