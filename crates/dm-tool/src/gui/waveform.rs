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
    io,
    path::Path,
    time::Duration,
};

#[derive(Clone, Copy)]
struct Sample {
    sequence: usize,
    time: Duration,
    f: Feedback,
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
fn in_window(range: &[Sample], sample: Sample) -> bool {
    let (Some(first), Some(last)) = (range.first(), range.last()) else {
        return false;
    };
    (first.time..=last.time).contains(&sample.time)
}

/// The change from one sample to another, in the units shown.
struct Difference {
    /// Negative when the second sample is the earlier one.
    seconds: f64,
    values: [f64; 5],
}
impl Difference {
    fn between(a: Sample, b: Sample, units: Units) -> Self {
        let (va, vb) = (a.values(units), b.values(units));
        Self {
            seconds: b.time.as_secs_f64() - a.time.as_secs_f64(),
            values: std::array::from_fn(|i| vb[i] - va[i]),
        }
    }
    /// None for two samples received at the same time.
    fn slope(&self, index: usize) -> Option<f64> {
        (self.seconds != 0.).then(|| self.values[index] / self.seconds)
    }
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
/// Samples read back from a saved waveform.
struct File {
    name: String,
    samples: Vec<Sample>,
}
pub(super) struct Waveform {
    samples: VecDeque<Sample>,
    limits: HashMap<Motor, Limits>,
    anchor: Option<Sample>,
    evicted: usize,
    target: Option<Motor>,
    file: Option<File>,
    pub(super) visible: usize,
    pub(super) rpm: bool,
    series: [bool; 5],
    cursor: usize,
    selected_sample: Option<usize>,
    follow: bool,
    reset_bounds: bool,
    path: String,
    file_result: String,
}
impl Default for Waveform {
    fn default() -> Self {
        Self {
            samples: VecDeque::new(),
            limits: HashMap::new(),
            anchor: None,
            evicted: 0,
            target: None,
            file: None,
            visible: 100,
            rpm: false,
            series: [true, true, true, false, false],
            cursor: 0,
            selected_sample: None,
            follow: true,
            reset_bounds: false,
            path: String::new(),
            file_result: String::new(),
        }
    }
}
impl Waveform {
    /// Applies to the samples received from now on.
    pub fn set_limits(&mut self, m: Motor, limits: Limits) {
        self.limits.insert(m, limits);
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
        if let Ok(f) = Feedback::decode(&rx.frame, motors) {
            if self.samples.len() == 4096 {
                self.samples.pop_front();
                self.evicted += 1;
            }
            self.samples.push_back(Sample {
                sequence: self.evicted + self.samples.len(),
                time: record.elapsed,
                limits: self.limits.get(&f.motor).copied(),
                f,
            });
        }
    }
    /// Selections refer to the samples of one source.
    fn restart(&mut self) {
        self.anchor = None;
        self.follow = self.file.is_none();
        self.reset_bounds = true;
        self.selected_sample = None;
        // A file opens at its last sample, like the live view.
        self.cursor = usize::MAX;
    }
    pub fn show(&mut self, ui: &mut egui::Ui, target: Option<Motor>) {
        if let Some(m) = target
            && self.target != Some(m)
        {
            self.target = Some(m);
            if self.file.is_none() {
                self.restart();
            }
            self.file_result.clear();
        }
        let subset = if let Some(file) = &self.file {
            let (name, data) = (file.name.clone(), file.samples.clone());
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(icon::FILE_CSV).color(appearance::LOADED));
                ui.strong(name);
                ui.label(source_text(&data));
                if appearance::icon_button(ui, true, icon::X, "Close waveform file").clicked() {
                    self.file = None;
                    self.restart();
                }
            });
            if self.file.is_some() {
                self.plot(ui, &data, appearance::LOADED)
            } else {
                vec![]
            }
        } else if let Some(m) = self.target {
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
            });
            self.plot(ui, &data, appearance::PLOT)
        } else {
            vec![]
        };
        self.file_controls(ui, &subset);
    }
    fn file_controls(&mut self, ui: &mut egui::Ui, subset: &[Sample]) {
        ui.collapsing("Waveform file", |ui| {
            let l = ui.label("CSV path");
            ui.text_edit_singleline(&mut self.path).labelled_by(l.id);
            let named = !self.path.trim().is_empty();
            let path = Path::new(self.path.trim()).to_owned();
            ui.horizontal_wrapped(|ui| {
                let ready = named && !subset.is_empty();
                if appearance::button(ui, ready, icon::EXPORT, "Save samples").clicked() {
                    self.file_result = match export(&path, subset) {
                        Ok(()) => format!("Saved {} samples", subset.len()),
                        Err(e) => format!("Save failed: {e}"),
                    };
                }
                if appearance::button(ui, named, icon::FOLDER_OPEN, "Open waveform file").clicked()
                {
                    self.file_result = match import(&path) {
                        Ok(samples) => {
                            let name = path.file_name().unwrap_or(path.as_os_str());
                            self.file = Some(File {
                                name: name.to_string_lossy().into_owned(),
                                samples,
                            });
                            self.restart();
                            String::new()
                        }
                        Err(e) => format!("Open failed: {e}"),
                    };
                }
            });
            if !self.file_result.is_empty() {
                ui.label(&self.file_result);
            }
        });
    }
    /// Returns the samples of the selected range, or all when none is.
    fn plot(&mut self, ui: &mut egui::Ui, data: &[Sample], color: egui::Color32) -> Vec<Sample> {
        let live = self.file.is_none();
        ui.horizontal_wrapped(|ui| {
            for rpm in [false, true] {
                ui.selectable_value(&mut self.rpm, rpm, velocity_unit(rpm).0);
            }
            if !data.is_empty() {
                ui.label(if live { "Show latest" } else { "Show last" });
                for n in VISIBLE_SAMPLES {
                    ui.radio_value(&mut self.visible, n, n.to_string());
                }
            }
        });
        if data.is_empty() {
            ui.label("No feedback received");
            return vec![];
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
                    self.reset_bounds = true;
                }
                return vec![];
            }
        }
        let range = &data[data.len().saturating_sub(self.visible)..];
        let reset_bounds = std::mem::take(&mut self.reset_bounds);
        let link = egui::Id::unique(("feedback", live, data[0].f.motor, self.visible));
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
                .id(link.with(i))
                .height(120.)
                .allow_drag(false)
                // 外側の ScrollArea と衝突し、ホイールで自動追従が外れるのを防ぐ。
                .allow_scroll(false)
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
                    if reset_bounds {
                        plot.set_auto_bounds(true);
                    }
                    // 表示ウィンドウ外の VLine は X 軸の自動範囲を古い時刻へ引き伸ばすため描かない。
                    if let Some(t) = self.anchor
                        && in_window(range, t)
                    {
                        plot.vline(egui_plot::VLine::new("Point A", t.time.as_secs_f64()));
                    }
                    if !self.follow
                        && let Some(point) = data.get(self.cursor)
                        && in_window(range, *point)
                    {
                        plot.vline(
                            egui_plot::VLine::new("Point B", point.time.as_secs_f64())
                                .style(LineStyle::dashed_dense()),
                        );
                    }
                    plot.line(Line::new(*name, points).color(color));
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
        ui.label(if live {
            "Elapsed time at reception (s)"
        } else {
            "Elapsed time at reception, as saved (s)"
        });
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
            let mark = "Mark this sample as point A";
            if appearance::icon_button(ui, true, icon::FLAG, mark).clicked() {
                self.anchor = Some(data[self.cursor]);
            }
            let marked = self.anchor.is_some();
            if appearance::icon_button(ui, marked, icon::FLAG_BANNER, "Clear point A").clicked() {
                self.anchor = None;
            }
            if live {
                let was_following = self.follow;
                ui.checkbox(&mut self.follow, "Follow latest");
                if !was_following && self.follow {
                    self.reset_bounds = true;
                }
            }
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
                format!("{name} {:.*} {unit}", digits(unit), s.values(units)[i])
            })
            .collect();
        if !readings.is_empty() {
            ui.monospace(readings.join(" · "));
        }
        ui.monospace(format!(
            "Sample RX · ID {:03X} · {}",
            s.f.motor.master.as_raw(),
            hex::encode_upper(s.f.payload())
        ));
        let Some(a) = self.anchor else {
            return data.to_vec();
        };
        let Ok(start) = data.binary_search_by_key(&a.sequence, |s| s.sequence) else {
            ui.label("Point A no longer retained");
            return vec![];
        };
        let (lo, hi) = (start.min(self.cursor), start.max(self.cursor));
        let selected = &data[lo..=hi];
        self.difference(ui, a, s, selected.len(), units);
        selected.to_vec()
    }
    fn difference(&self, ui: &mut egui::Ui, a: Sample, b: Sample, count: usize, units: Units) {
        let d = Difference::between(a, b, units);
        ui.label(format!(
            "A {:.6} s · B {:.6} s · Δt {:+.6} s · {count} samples",
            a.time.as_secs_f64(),
            b.time.as_secs_f64(),
            d.seconds
        ));
        egui::Grid::new("difference")
            .num_columns(3)
            .striped(true)
            .show(ui, |ui| {
                for heading in ["", "Δ (B − A)", "Slope"] {
                    ui.strong(heading);
                }
                ui.end_row();
                for (i, name) in SERIES.iter().enumerate().filter(|(i, _)| self.series[*i]) {
                    let unit = units.name(i);
                    ui.label(*name);
                    // 負のゼロを「-0.0000」と表示しない。
                    let change = d.values[i] + 0.;
                    ui.monospace(format!("{change:+.*} {unit}", digits(unit)));
                    ui.monospace(match d.slope(i) {
                        Some(rate) => format!("{:+.5} {}", rate + 0., per_second(unit)),
                        None => "– (Δt = 0)".into(),
                    });
                    ui.end_row();
                }
            });
    }
}
fn source_text(data: &[Sample]) -> String {
    let motor = data
        .first()
        .map(|s| {
            let m = s.f.motor;
            format!(
                "ESC {:03X} · Master {:03X} · ",
                m.esc.as_raw(),
                m.master.as_raw()
            )
        })
        .unwrap_or_default();
    format!("{motor}{} samples", data.len())
}
fn per_second(unit: &str) -> String {
    match unit.strip_suffix("/s") {
        Some(base) => format!("{base}/s²"),
        None => format!("{unit}/s"),
    }
}
fn digits(unit: &str) -> usize {
    if unit == "raw" || unit == "°C" { 0 } else { 4 }
}

const COLUMNS: [&str; 16] = [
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
    "pmax_rad",
    "vmax_rad_s",
    "tmax_nm",
];
fn export(path: &Path, data: &[Sample]) -> io::Result<()> {
    super::save_new(path, |out| {
        let mut file = csv::Writer::from_writer(out);
        file.write_record(COLUMNS)?;
        for (i, sample) in data.iter().enumerate() {
            let f = sample.f;
            let physical = sample
                .limits
                .map(|limits| physical(f, limits).map(|n| n.to_string()));
            let [position, velocity, torque] = physical.unwrap_or_default();
            let full_scale = sample
                .limits
                .map(|l| [l.position, l.velocity, l.torque].map(|n| n.to_string()));
            let [pmax, vmax, tmax] = full_scale.unwrap_or_default();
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
                pmax,
                vmax,
                tmax,
            ))?;
        }
        file.flush()
    })
}
/// Reads a file saved by `export`. Physical values follow from the raw
/// codes and the full-scale columns, which may be empty.
fn import(path: &Path) -> io::Result<Vec<Sample>> {
    let mut file = csv::Reader::from_path(path)?;
    let headers = file.headers()?.clone();
    let column = |name: &str| {
        headers
            .iter()
            .position(|h| h == name)
            .ok_or_else(|| io::Error::other(format!("no {name} column")))
    };
    let [
        time,
        esc,
        master,
        state,
        position,
        velocity,
        torque,
        mos,
        winding,
    ] = [
        "worker_elapsed_ns",
        "esc_id",
        "master_id",
        "state",
        "position_raw",
        "velocity_raw",
        "torque_raw",
        "mos_c",
        "winding_c",
    ]
    .map(column);
    let [
        time,
        esc,
        master,
        state,
        position,
        velocity,
        torque,
        mos,
        winding,
    ] = [
        time?, esc?, master?, state?, position?, velocity?, torque?, mos?, winding?,
    ];
    let full_scale = ["pmax_rad", "vmax_rad_s", "tmax_nm"].map(|n| column(n).ok());
    let mut samples: Vec<Sample> = vec![];
    for (row, record) in file.records().enumerate() {
        let record = record?;
        let line = row + 2;
        let invalid = |name: &str| io::Error::other(format!("line {line}: invalid {name}"));
        let cell = |i: usize| record.get(i).unwrap_or("").trim();
        fn number<T: std::str::FromStr>(text: &str) -> Option<T> {
            text.parse().ok()
        }
        let id = |i, name: &str| {
            number(cell(i))
                .and_then(can::StandardId::new)
                .ok_or_else(|| invalid(name))
        };
        let motor = Motor {
            esc: id(esc, "esc_id")?,
            master: id(master, "master_id")?,
        };
        let code = |i, name: &str, max: u16| {
            number::<u16>(cell(i))
                .filter(|v| *v <= max)
                .ok_or_else(|| invalid(name))
        };
        let byte = |i, name: &str| number::<u8>(cell(i)).ok_or_else(|| invalid(name));
        let f = Feedback {
            motor,
            state: code(state, "state", 15)? as u8,
            position: code(position, "position_raw", u16::MAX)?,
            velocity: code(velocity, "velocity_raw", 4095)?,
            torque: code(torque, "torque_raw", 4095)?,
            mos_celsius: byte(mos, "mos_c")?,
            winding_celsius: byte(winding, "winding_c")?,
        };
        let scale = full_scale.map(|i| i.map(cell).filter(|t| !t.is_empty()));
        let limits = match scale {
            [Some(p), Some(v), Some(t)] => {
                let [p, v, t] = [p, v, t].map(|n| number::<f32>(n).filter(|n| *n > 0.));
                let (Some(p), Some(v), Some(t)) = (p, v, t) else {
                    return Err(invalid("full-scale value"));
                };
                Some(Limits::new(p, v, t, 0., 0.))
            }
            _ => None,
        };
        let nanos: u64 = number(cell(time)).ok_or_else(|| invalid("worker_elapsed_ns"))?;
        let time = Duration::from_nanos(nanos);
        if samples.last().is_some_and(|s| s.time > time) {
            return Err(io::Error::other(format!(
                "line {line}: earlier than the row before"
            )));
        }
        samples.push(Sample {
            sequence: samples.len(),
            time,
            f,
            limits,
        });
    }
    if samples.is_empty() {
        return Err(io::Error::other("no samples"));
    }
    if samples.iter().any(|s| s.f.motor != samples[0].f.motor) {
        return Err(io::Error::other("samples of more than one motor"));
    }
    Ok(samples)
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
            limits: None,
        };
        let b = Sample {
            sequence: 1,
            time: Duration::from_secs(2),
            f: Feedback { position: 20, ..f },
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
        assert_eq!(Difference::between(a, a, raw).slope(0), None);
        assert_eq!(Difference::between(b, a, raw).slope(0), Some(10.));
        assert_eq!(Difference::between(a, b, raw).slope(0), Some(10.));
        let packet = Record {
            elapsed: Duration::ZERO,
            traffic: Traffic::Received(can::Reception {
                origin: Origin::Bus,
                frame: can::Frame::classic(id, &[1, 0, 0, 0, 0, 0, 30, 31]).unwrap(),
                timestamp: None,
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
    fn line(limits: Option<Limits>) -> Vec<Sample> {
        let id = |n| can::StandardId::new(n).unwrap();
        let motor = Motor {
            esc: id(0x11),
            master: id(2),
        };
        // 位置は10 msごとに100コード増え、速度とトルクは一定。
        (0..50)
            .map(|i| Sample {
                sequence: i,
                time: Duration::from_millis(10 * i as u64 + 3),
                f: Feedback {
                    motor,
                    state: 1,
                    position: 30000 + 100 * i as u16,
                    velocity: 2048,
                    torque: 2047,
                    mos_celsius: 30,
                    winding_celsius: 31 + (i / 25) as u8,
                },
                limits,
            })
            .collect()
    }
    #[test]
    fn a_saved_straight_line_reads_back_with_the_same_slope() {
        let limits = Some(Limits::new(12.5, 30., 10., 0., 0.));
        let dir = tempfile::tempdir().unwrap();
        for (name, limits) in [("scaled.csv", limits), ("raw.csv", None)] {
            let saved = line(limits);
            let path = dir.path().join(name);
            export(&path, &saved).unwrap();
            let read = import(&path).unwrap();
            assert_eq!(read.len(), saved.len());
            for (r, s) in read.iter().zip(&saved) {
                assert_eq!((r.sequence, r.time, r.f), (s.sequence, s.time, s.f));
                assert_eq!(r.limits.map(|l| l.position), s.limits.map(|l| l.position));
            }
            let units = Units {
                scaled: limits.is_some(),
                rpm: false,
            };
            let d = Difference::between(read[10], read[30], units);
            assert!((d.seconds - 0.2).abs() < 1e-12);
            let step = if limits.is_some() {
                2. * 100. / 65535. * 12.5
            } else {
                100.
            };
            let slope = d.slope(0).unwrap();
            assert!((slope - step / 0.01).abs() < 1e-6, "{name}: {slope}");
            assert_eq!(units.name(0), if limits.is_some() { "rad" } else { "raw" });
            assert_eq!(d.slope(1), Some(0.));
            assert_eq!(d.values[4], 1.);
        }
        let header = std::fs::read_to_string(dir.path().join("scaled.csv")).unwrap();
        assert!(header.starts_with("worker_elapsed_ns,esc_id,master_id,state,"));
        assert!(
            header
                .lines()
                .next()
                .unwrap()
                .ends_with(",pmax_rad,vmax_rad_s,tmax_nm")
        );
    }
    #[test]
    fn opening_rejects_files_it_cannot_show_faithfully() {
        let dir = tempfile::tempdir().unwrap();
        let open = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            import(&path).map(|s| s.len()).map_err(|e| e.to_string())
        };
        let header = COLUMNS.join(",");
        let row = |t: u32, esc: u16| format!("{t},{esc},2,1,0,0,0,30,31,,,,,,,");
        assert_eq!(
            open(
                "ok.csv",
                &format!("{header}\n{}\n{}\n", row(1, 1), row(1, 1))
            ),
            Ok(2)
        );
        assert_eq!(open("empty.csv", &header), Err("no samples".into()));
        let earlier = format!("{header}\n{}\n{}\n", row(2, 1), row(1, 1));
        assert_eq!(
            open("order.csv", &earlier),
            Err("line 3: earlier than the row before".into())
        );
        let mixed = format!("{header}\n{}\n{}\n", row(1, 1), row(2, 3));
        assert_eq!(
            open("mixed.csv", &mixed),
            Err("samples of more than one motor".into())
        );
        let wide = format!("{header}\n1,1,2,1,0,4096,0,30,31,,,,,,,\n");
        assert_eq!(
            open("wide.csv", &wide),
            Err("line 2: invalid velocity_raw".into())
        );
        assert_eq!(
            open("traffic.csv", "worker_elapsed_ns,channel\n1,can0\n"),
            Err("no esc_id column".into())
        );
        // ゼロ時間差の2点は、傾きを出さずに差だけを示す。
        let path = dir.path().join("ok.csv");
        let same = import(&path).unwrap();
        let units = Units {
            scaled: false,
            rpm: false,
        };
        let d = Difference::between(same[0], same[1], units);
        assert_eq!((d.seconds, d.slope(0)), (0., None));
    }

    #[test]
    fn markers_outside_visible_window_do_not_stretch_plot_x_bounds() {
        let samples = line(None);
        let motor = samples[0].f.motor;
        let window = &samples[25..];
        assert!(!in_window(&[], samples[0]));
        assert!(!in_window(window, samples[0]));
        assert!(!in_window(window, samples[24]));
        assert!(in_window(window, samples[25]));
        assert!(in_window(window, samples[49]));

        let mut w = Waveform {
            samples: samples.iter().copied().collect(),
            target: Some(motor),
            visible: 25,
            anchor: Some(samples[0]),
            cursor: 2,
            selected_sample: Some(samples[2].sequence),
            follow: false,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let link = egui::Id::unique(("feedback", true, motor, w.visible));
        let plot_id = link.with(0usize);
        let render = |w: &mut Waveform| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| w.show(ui, Some(motor)));
            });
            out.textures_delta.clear();
        };
        render(&mut w);
        render(&mut w);
        let first_t = window[0].time.as_secs_f64();
        let last_t = window[window.len() - 1].time.as_secs_f64();
        let mem = egui_plot::PlotMemory::load(&ctx, plot_id).expect("plot memory");
        let bounds = mem.bounds();
        assert!(
            bounds.min()[0] >= first_t - 0.05 && bounds.max()[0] <= last_t + 0.05,
            "plot X bounds [{}, {}] stretched outside [{first_t}, {last_t}]",
            bounds.min()[0],
            bounds.max()[0]
        );

        // 手動ズーム等で auto_bounds が外れた後、Follow latest 復帰（reset_bounds）で最新ウィンドウへ戻る。
        let mut locked = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                Plot::new("linked-x-lock")
                    .link_axis(link, egui::Vec2b::new(true, false))
                    .show(ui, |plot| plot.set_plot_bounds_x(0.0..=0.05));
            });
        });
        locked.textures_delta.clear();
        render(&mut w);
        let locked_mem = egui_plot::PlotMemory::load(&ctx, plot_id).expect("locked memory");
        assert!(
            !locked_mem.auto_bounds.x && locked_mem.bounds().max()[0] < 0.1,
            "expected locked bounds, got auto={} [{}, {}]",
            locked_mem.auto_bounds.x,
            locked_mem.bounds().min()[0],
            locked_mem.bounds().max()[0]
        );

        w.follow = true;
        w.reset_bounds = true;
        render(&mut w);
        render(&mut w);
        let restored = egui_plot::PlotMemory::load(&ctx, plot_id).expect("restored memory");
        assert!(
            restored.auto_bounds.x
                && restored.bounds().min()[0] >= first_t - 0.05
                && restored.bounds().max()[0] <= last_t + 0.05,
            "bounds did not reset to [{first_t}, {last_t}], got auto={} [{}, {}]",
            restored.auto_bounds.x,
            restored.bounds().min()[0],
            restored.bounds().max()[0]
        );
    }
}
