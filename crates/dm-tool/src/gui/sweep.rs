//! Frequency sweep UI (Bode plots, per-point flags, CSV export) and
//! encoder quality / harmonic spectrum presentation.
use super::appearance::{self, icon};
use dm_motor::maintenance::{
    analysis::Quality,
    sweep::{Config, Loop, PointStatus, Swept},
};
use eframe::egui::{self, Color32};
use egui_plot::{Bar, BarChart, Legend, Line, MarkerShape, Plot, Points};

/// Editable frequency sweep inputs kept per motor panel.
pub(super) struct SweepForm {
    pub target: Loop,
    pub start_hz: String,
    pub end_hz: String,
    pub count: String,
    pub amplitude: String,
    pub dc_offset: String,
    pub transient_periods: String,
    pub measure_periods: String,
    pub log_freq: bool,
    pub csv_path: String,
    pub csv_status: Option<Result<String, String>>,
}

impl Default for SweepForm {
    fn default() -> Self {
        let d = Config::default();
        Self {
            target: d.target,
            start_hz: d.start_hz.to_string(),
            end_hz: d.end_hz.to_string(),
            count: d.count.to_string(),
            amplitude: d.amplitude.to_string(),
            dc_offset: d.dc_offset.to_string(),
            transient_periods: d.transient_periods.to_string(),
            measure_periods: d.measure_periods.to_string(),
            log_freq: true,
            csv_path: "frequency_sweep.csv".into(),
            csv_status: None,
        }
    }
}

impl SweepForm {
    pub fn parse(&self) -> Result<Config, String> {
        let f = |s: &str, name: &str| {
            s.trim()
                .parse::<f32>()
                .map_err(|_| format!("{name} must be a number"))
        };
        let u = |s: &str, name: &str| {
            s.trim()
                .parse::<u32>()
                .map_err(|_| format!("{name} must be an integer"))
        };
        let config = Config {
            target: self.target,
            start_hz: f(&self.start_hz, "Start frequency")?,
            end_hz: f(&self.end_hz, "End frequency")?,
            count: u(&self.count, "Point count")?,
            amplitude: f(&self.amplitude, "Injection amplitude")?,
            dc_offset: f(&self.dc_offset, "DC offset")?,
            transient_periods: u(&self.transient_periods, "Transient periods")?,
            measure_periods: u(&self.measure_periods, "Measurement periods")?,
        };
        config.validate().map_err(str::to_owned)?;
        Ok(config)
    }

    /// Shows the configuration fields and returns Some(config) when the operator
    /// clicks Start.
    pub fn show_controls(&mut self, ui: &mut egui::Ui, ready: bool) -> Option<Config> {
        let mut start = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Loop");
            for target in Loop::ALL {
                if ui
                    .selectable_label(self.target == target, target.name())
                    .clicked()
                {
                    self.target = target;
                }
            }
        });
        egui::Grid::new("sweep-config")
            .num_columns(4)
            .spacing([10., 4.])
            .show(ui, |ui| {
                let amp_label = format!("Amplitude ({})", self.target.unit());
                let dc_label = format!("DC offset ({})", self.target.unit());
                field(ui, "Start (Hz)", &mut self.start_hz);
                field(ui, "End (Hz)", &mut self.end_hz);
                ui.end_row();
                field(ui, "Points", &mut self.count);
                field(ui, &amp_label, &mut self.amplitude);
                ui.end_row();
                field(ui, &dc_label, &mut self.dc_offset);
                field(ui, "Transient cycles", &mut self.transient_periods);
                ui.end_row();
                field(ui, "Measure cycles", &mut self.measure_periods);
                ui.end_row();
            });
        let parsed = self.parse();
        ui.horizontal_wrapped(|ui| {
            let valid = parsed.is_ok();
            if appearance::button(ui, ready && valid, icon::PLAY, "Run frequency sweep").clicked()
                && let Ok(cfg) = parsed.clone()
            {
                start = Some(cfg);
            }
            ui.checkbox(&mut self.log_freq, "Log frequency axis");
            ui.label(format!("{} Motor turns · no load", icon::WARNING));
        });
        if let Err(reason) = parsed {
            ui.colored_label(appearance::WARNING, reason);
        }
        start
    }

    pub fn show_result(&mut self, ui: &mut egui::Ui, swept: &Swept) {
        let valid = swept.valid_count();
        let total = swept.points.len();
        let mut facts = vec![
            format!(
                "{} · {valid}/{total} valid points",
                swept.config.target.name()
            ),
            format!("sweep period {}", swept.sweep_period),
        ];
        if let Some(bw) = swept.bandwidth_3db_hz() {
            facts.push(format!("-3 dB {bw:.1} Hz"));
        }
        if let Some((f, pm)) = swept.phase_margin() {
            facts.push(format!("PM {pm:.1}° @ {f:.1} Hz"));
        }
        if let Some((f, gm)) = swept.gain_margin() {
            facts.push(format!("GM {gm:.1} dB @ {f:.1} Hz"));
        }
        appearance::status(ui, &format!("{} {}", icon::CHECK_CIRCLE, facts.join(" · ")));

        let x = |hz: f32| {
            if self.log_freq {
                f64::from(hz.max(1e-6).log10())
            } else {
                f64::from(hz)
            }
        };
        let x_label = if self.log_freq {
            "log10(Frequency / Hz)"
        } else {
            "Frequency (Hz)"
        };

        show_bode_panel(
            ui,
            "sweep-magnitude",
            "Magnitude (dB)",
            x_label,
            swept,
            x,
            |p| f64::from(p.magnitude_db),
        );
        show_bode_panel(ui, "sweep-phase", "Phase (deg)", x_label, swept, x, |p| {
            f64::from(p.phase_deg)
        });

        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Sweep CSV");
            ui.add(egui::TextEdit::singleline(&mut self.csv_path).desired_width(220.))
                .labelled_by(label.id);
            let named = !self.csv_path.trim().is_empty();
            if appearance::button(ui, named, icon::FLOPPY_DISK, "Save CSV").clicked() {
                let path = self.csv_path.trim();
                self.csv_status = Some(
                    std::fs::write(path, swept.to_csv())
                        .map(|()| format!("Saved {total} points to {path}"))
                        .map_err(|e| format!("{path}: {e}")),
                );
            }
        });
        if let Some(status) = &self.csv_status {
            match status {
                Ok(msg) => appearance::status(ui, &format!("{} {msg}", icon::CHECK_CIRCLE)),
                Err(e) => appearance::status(ui, &format!("Failed: {e}")),
            }
        }

        ui.collapsing("Sweep points and flags", |ui| {
            egui::Grid::new("sweep-points")
                .num_columns(5)
                .striped(true)
                .spacing([12., 4.])
                .show(ui, |ui| {
                    for head in ["#", "Freq (Hz)", "Gain (dB)", "Phase (deg)", "Status"] {
                        ui.strong(head);
                    }
                    ui.end_row();
                    for p in &swept.points {
                        ui.monospace(p.requested.to_string());
                        ui.monospace(format!("{:.2}", p.frequency_hz));
                        ui.monospace(format!("{:.2}", p.magnitude_db));
                        ui.monospace(format!("{:.2}", p.phase_deg));
                        ui.label(p.status.to_string());
                        ui.end_row();
                    }
                });
        });
    }
}

fn field(ui: &mut egui::Ui, name: &str, value: &mut String) {
    let label = ui.label(name);
    ui.add(egui::TextEdit::singleline(value).desired_width(88.))
        .labelled_by(label.id);
}

fn show_bode_panel(
    ui: &mut egui::Ui,
    id: &str,
    y_label: &str,
    x_label: &str,
    swept: &Swept,
    x: impl Fn(f32) -> f64,
    y: impl Fn(&dm_motor::maintenance::sweep::Point) -> f64,
) {
    let plot = Plot::new(id)
        .height(140.)
        .x_axis_label(x_label)
        .y_axis_label(y_label)
        .legend(Legend::default())
        .show(ui, |plot| {
            let valid: Vec<[f64; 2]> = swept
                .valid_points()
                .map(|p| [x(p.frequency_hz), y(p)])
                .collect();
            if !valid.is_empty() {
                plot.line(Line::new("Valid", valid).color(appearance::PLOT));
            }
            for (kind, name, shape, color) in [
                (
                    PointStatus::SolveFailed,
                    "Solve failed (×)",
                    MarkerShape::Cross,
                    appearance::ERROR,
                ),
                (
                    PointStatus::PositionLimit,
                    "Position limit (□)",
                    MarkerShape::Square,
                    appearance::WARNING,
                ),
                (
                    PointStatus::VelocityLimit,
                    "Velocity limit (△)",
                    MarkerShape::Up,
                    appearance::LOADED,
                ),
                (
                    PointStatus::CurrentLimit,
                    "Current limit (○)",
                    MarkerShape::Circle,
                    Color32::from_rgb(0xe0, 0x7c, 0xc0),
                ),
                (
                    PointStatus::VoltageLimit,
                    "Voltage limit (◇)",
                    MarkerShape::Diamond,
                    Color32::from_rgb(0x88, 0xd4, 0x98),
                ),
            ] {
                let flagged: Vec<[f64; 2]> = swept
                    .points
                    .iter()
                    .filter(|p| p.status == kind)
                    .map(|p| [x(p.frequency_hz), y(p)])
                    .collect();
                if !flagged.is_empty() {
                    plot.points(
                        Points::new(name, flagged)
                            .shape(shape)
                            .radius(4.5)
                            .color(color),
                    );
                }
            }
            let unknown: Vec<[f64; 2]> = swept
                .points
                .iter()
                .filter(|p| matches!(p.status, PointStatus::Unknown(_)))
                .map(|p| [x(p.frequency_hz), y(p)])
                .collect();
            if !unknown.is_empty() {
                plot.points(
                    Points::new("Unknown (＋)", unknown)
                        .shape(MarkerShape::Plus)
                        .radius(4.5)
                        .color(Color32::LIGHT_GRAY),
                );
            }
        });
    appearance::name(&plot.response, y_label);
}

/// Renders quality metrics, a harmonic spectrum bar chart and an expandable
/// harmonic table for a calibration or output-shaft table.
pub(super) fn show_quality(ui: &mut egui::Ui, id: &str, unit: &str, quality: &Quality) {
    let suffix = if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    };
    let mut facts = vec![
        format!("RMS {:.5}{suffix}", quality.rms),
        format!("AC RMS {:.5}{suffix}", quality.ac_rms),
        format!("P-P {:.5}{suffix}", quality.peak_to_peak),
        format!("mean {:.5}{suffix}", quality.mean),
    ];
    if let Some(thd) = quality.thd_percent {
        facts.push(format!("THD {thd:.1}%"));
    }
    if let Some(dom) = quality.dominant {
        facts.push(format!(
            "dominant H{} ({:.5}{suffix}, {:.1}%)",
            dom.order, dom.amplitude, dom.energy_percent
        ));
    }
    if quality.missing > 0 {
        facts.push(format!("{} missing of {}", quality.missing, quality.total));
    }
    ui.label(format!("Quality · {}", facts.join(" · ")));

    if quality.harmonics.is_empty() {
        return;
    }
    let bars: Vec<Bar> = quality
        .harmonics
        .iter()
        .take(16)
        .map(|h| Bar::new(h.order as f64, f64::from(h.amplitude)).width(0.6))
        .collect();
    let y_label = if unit.is_empty() {
        "Amplitude"
    } else {
        "Amplitude (rad)"
    };
    let plot = Plot::new(format!("{id}-harmonics"))
        .height(120.)
        .x_axis_label("Harmonic order")
        .y_axis_label(y_label)
        .show(ui, |plot| {
            plot.bar_chart(BarChart::new("Harmonics", bars).color(appearance::PLOT));
        });
    appearance::name(&plot.response, "Harmonic spectrum");

    ui.collapsing("Harmonic table", |ui| {
        egui::Grid::new(format!("{id}-harmonic-table"))
            .num_columns(4)
            .striped(true)
            .spacing([12., 4.])
            .show(ui, |ui| {
                for head in ["Order", "Amplitude", "Phase (deg)", "Energy (%)"] {
                    ui.strong(head);
                }
                ui.end_row();
                for h in quality.harmonics.iter().take(16) {
                    ui.monospace(format!("H{}", h.order));
                    ui.monospace(format!("{:.6}{suffix}", h.amplitude));
                    ui.monospace(format!("{:.1}", h.phase_deg));
                    ui.monospace(format!("{:.1}", h.energy_percent));
                    ui.end_row();
                }
            });
    });
}
