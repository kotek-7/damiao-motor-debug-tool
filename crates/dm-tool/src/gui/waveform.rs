use super::{
    appearance::{self, icon},
    drive::velocity_unit,
    worker::Record,
};
use can::Origin;
use dm_motor::{Feedback, Limits, Motor, Traffic, state_text};
use eframe::egui;
use egui_plot::{AxisHints, GridInput, Line, LineStyle, Plot, uniform_grid_spacer};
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
    limits: Option<Limits>,
}
/// How the codes of the feedback are shown.
#[derive(Clone, Copy)]
struct Units {
    /// All shown samples came with the full-scale values of their motor.
    scaled: bool,
    rpm: bool,
}
impl Units {
    fn name(self, index: usize) -> &'static str {
        match index {
            3 | 4 => "°C",
            _ if !self.scaled => "raw",
            0 => "rad",
            1 => velocity_unit(self.rpm).0,
            _ => "N·m",
        }
    }
    fn physical(self, f: Feedback, limits: Limits) -> [f64; 3] {
        let [p, v, t] = physical(f, limits);
        [p, v * velocity_unit(self.rpm).1, t]
    }
}
impl Sample {
    fn values(&self, units: Units) -> [f64; 5] {
        let f = self.f;
        let [p, v, t] = self
            .limits
            .filter(|_| units.scaled)
            .map(|limits| units.physical(f, limits))
            .unwrap_or_else(|| [f.position, f.velocity, f.torque].map(f64::from));
        let [mos, winding] = [f.mos_celsius, f.winding_celsius].map(f64::from);
        [p, v, t, mos, winding]
    }
    /// The step between two adjacent codes.
    fn resolution(&self, index: usize, units: Units) -> f64 {
        let next = Feedback {
            position: self.f.position ^ 1,
            velocity: self.f.velocity ^ 1,
            torque: self.f.torque ^ 1,
            ..self.f
        };
        match self.limits.filter(|_| units.scaled && index < 3) {
            Some(limits) => {
                let [a, b] = [next, self.f].map(|f| units.physical(f, limits)[index]);
                (a - b).abs()
            }
            None => 0.2,
        }
    }
}
fn physical(f: Feedback, limits: Limits) -> [f64; 3] {
    let raw = [f.position, f.velocity, f.torque];
    let codes = [65535., 4095., 4095.];
    let limits = [limits.position, limits.velocity, limits.torque].map(f64::from);
    std::array::from_fn(|i| (2. * f64::from(raw[i]) / codes[i] - 1.) * limits[i])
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
fn slope(start: Sample, end: Sample, index: usize, units: Units) -> Option<f64> {
    let dt = end.time.checked_sub(start.time)?.as_secs_f64();
    (dt > 0.).then(|| (end.values(units)[index] - start.values(units)[index]) / dt)
}
const SERIES: [&str; 5] = ["Position", "Velocity", "Torque", "MOS", "Winding"];
/// Grid steps that label three to five values on the vertical axis. The
/// default decimal steps label only 0 on spans such as ±4 or ±8.
fn value_steps(input: GridInput) -> [f64; 3] {
    let (low, high) = input.bounds;
    let rough = (high - low) / 5.;
    if !rough.is_finite() || rough <= 0. {
        let base = input.base_step_size.abs();
        return [base, base * 10., base * 100.];
    }
    let power = 10f64.powf(rough.log10().floor());
    let (mantissa, divisions) = [(1., 5.), (2., 4.), (5., 5.), (10., 5.)]
        .into_iter()
        .find(|(m, _)| m * power >= rough)
        .unwrap_or((10., 5.));
    let step = mantissa * power;
    [step / divisions, step, step * 10.]
}

pub(super) const VISIBLE_SAMPLES: [usize; 4] = [25, 100, 500, 4096];
pub(super) struct Waveform {
    samples: VecDeque<Sample>,
    limits: HashMap<Motor, Limits>,
    anchor: Option<Sample>,
    evicted: usize,
    target: Option<Motor>,
    pub(super) visible: usize,
    pub(super) rpm: bool,
    series: [bool; 5],
    cursor: usize,
    selected_sample: Option<usize>,
    follow: bool,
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
            rpm: false,
            series: [true, true, true, false, false],
            cursor: 0,
            selected_sample: None,
            follow: true,
            path: String::new(),
            export_result: String::new(),
        }
    }
}
impl Waveform {
    /// Applies to the samples received from now on.
    pub fn set_limits(&mut self, m: Motor, limits: Limits) {
        self.limits.insert(m, limits);
    }

    pub fn has_target(&self) -> bool {
        self.target.is_some()
    }
    pub fn last(&self, m: Motor) -> Option<(Duration, Feedback)> {
        self.samples
            .iter()
            .rev()
            .find(|s| s.f.motor == m)
            .map(|s| (s.time, s.f))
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
                limits: self.limits.get(&f.motor).copied(),
                f,
                payload,
            });
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, target: Option<Motor>) {
        if let Some(m) = target
            && self.target != Some(m)
        {
            self.target = Some(m);
            self.anchor = None;
            self.follow = true;
            self.export_result.clear();
        }
        if let Some(m) = self.target {
            self.plot(ui, m);
        }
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
            for rpm in [false, true] {
                ui.selectable_value(&mut self.rpm, rpm, velocity_unit(rpm).0);
            }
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
        let units = Units {
            scaled: data.iter().all(|s| s.limits.is_some()),
            rpm: self.rpm,
        };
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
        let link = egui::Id::unique(("feedback", m, self.visible));
        for (i, name) in SERIES.iter().enumerate() {
            if !self.series[i] {
                continue;
            }
            let points: Vec<[f64; 2]> = range
                .iter()
                .map(|s| [s.time.as_secs_f64(), s.values(units)[i]])
                .collect();
            let (low, high) = points
                .iter()
                .fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
            // 静止中の1コードの揺れを、縦軸いっぱいに拡大しない。
            let margin = 10. * range[0].resolution(i, units);
            let plot = Plot::new((link, i))
                .height(120.)
                .allow_drag(false)
                .sense(egui::Sense::click_and_drag())
                .link_axis(link, egui::Vec2b::new(true, false))
                .custom_y_axes(vec![
                    AxisHints::new_y()
                        .label(format!("{name} ({})", units.name(i)))
                        .label_spacing(12.0..=20.0)
                        .min_thickness(64.),
                ])
                .y_grid_spacer(uniform_grid_spacer(value_steps))
                .include_y(low - margin)
                .include_y(high + margin)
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
                    plot.line(Line::new(*name, points).color(appearance::PLOT));
                });
            let label = format!("{name} plot");
            ui.ctx()
                .accesskit_node_builder(plot.response.id, |node| node.set_label(label));
            let index = |p| {
                data.len() - range.len() + nearest(range, plot.transform.value_from_position(p).x)
            };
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
        }
        ui.label("Elapsed time at reception (s)");
        self.cursor = if self.follow {
            data.len() - 1
        } else {
            self.cursor.min(data.len() - 1)
        };
        ui.horizontal_wrapped(|ui| {
            let (first, last) = (self.cursor == 0, self.cursor + 1 == data.len());
            if appearance::icon_button(ui, !first, icon::CARET_LEFT, "Previous sample").clicked() {
                self.follow = false;
                self.cursor -= 1;
            }
            if appearance::icon_button(ui, !last, icon::CARET_RIGHT, "Next sample").clicked() {
                self.follow = false;
                self.cursor += 1;
            }
            let mark = "Mark range start at this sample";
            if appearance::icon_button(ui, true, icon::FLAG, mark).clicked() {
                self.anchor = Some(data[self.cursor]);
            }
            let marked = self.anchor.is_some();
            if appearance::icon_button(ui, marked, icon::FLAG_BANNER, "Clear range").clicked() {
                self.anchor = None;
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
            "Sample {} · {:.6} s{interval} · {}",
            self.cursor + 1,
            s.time.as_secs_f64(),
            state_text(s.f.state)
        ));
        let readings: Vec<_> = SERIES
            .iter()
            .enumerate()
            .filter(|(i, _)| self.series[*i])
            .map(|(i, name)| {
                let unit = units.name(i);
                let digits = if unit == "raw" || unit == "°C" { 0 } else { 4 };
                format!("{name} {:.digits$} {unit}", s.values(units)[i])
            })
            .collect();
        if !readings.is_empty() {
            ui.monospace(readings.join(" · "));
        }
        ui.monospace(format!(
            "Sample RX · ID {:03X} · {}",
            s.f.motor.master.as_raw(),
            hex::encode_upper(s.payload)
        ));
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
                        if let Some(rate) =
                            slope(selected[0], selected[selected.len() - 1], i, units)
                        {
                            ui.label(format!("{name} slope: {rate:.5} {}/s", units.name(i)));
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
            let ready = !self.path.trim().is_empty() && !subset.is_empty();
            if appearance::button(ui, ready, icon::EXPORT, "Save captured samples").clicked() {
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
            let physical = sample
                .limits
                .map(|limits| physical(f, limits).map(|n| n.to_string()));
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
    fn vertical_axis_labels_a_few_round_values() {
        let steps = |low, high| {
            value_steps(GridInput {
                bounds: (low, high),
                base_step_size: 0.1,
            })[1]
        };
        assert_eq!(steps(-4.5, 4.5), 2.);
        assert_eq!(steps(-8., 8.), 5.);
        assert_eq!(steps(-2.2, 1.7), 1.);
        assert_eq!(steps(-0.3, 0.3), 0.2);
        assert_eq!(steps(30., 33.), 1.);
        assert_eq!(steps(1., 1.), 1.);
    }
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
        w.set_limits(motor, Limits::new(10., 10., 10., 0., 0.));
        let p = physical(f, w.limits[&motor]);
        assert_eq!(p, [-10., 10., -10.]);
        let a = Sample {
            sequence: 0,
            time: Duration::ZERO,
            f,
            payload: [0; 8],
            limits: None,
        };
        let b = Sample {
            sequence: 1,
            time: Duration::from_secs(2),
            f: Feedback { position: 20, ..f },
            payload: [0; 8],
            limits: w.limits.get(&motor).copied(),
        };
        for (t, expected) in [(-1., 0), (0.5, 0), (1., 0), (1.5, 1), (4., 1)] {
            assert_eq!(nearest(&[a, b], t), expected);
        }
        let raw = Units {
            scaled: false,
            rpm: false,
        };
        let rpm = Units {
            scaled: true,
            rpm: true,
        };
        assert!((b.values(rpm)[1] - 95.492_965).abs() < 1e-5);
        assert_eq!(slope(a, a, 0, raw), None);
        assert_eq!(slope(b, a, 0, raw), None);
        assert_eq!(slope(a, b, 0, raw), Some(10.));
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
        assert_eq!(&rows[0][10], "");
        assert_eq!(&rows[1][10], "10");
    }
}
