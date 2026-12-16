mod worker;

use can::{Id, Origin};
use dm_motor::{Candidate, CurrentBandwidth, Motor, Traffic};
use eframe::egui::{self, FontId, ScrollArea, TextStyle};
use std::{collections::VecDeque, sync::atomic::Ordering, time::Duration};
use worker::{Command, Record, ResultEvent, Worker};

pub(super) fn launch(vcan: Option<String>) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([720.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "DAMIAO Motor Debug Tool",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            cc.egui_ctx.global_style_mut(|style| {
                let visual = &mut style.visuals;
                visual.panel_fill = egui::Color32::from_rgb(24, 31, 39);
                visual.override_text_color = Some(egui::Color32::from_rgb(236, 241, 245));
                let border = egui::Stroke::new(1., egui::Color32::from_rgb(142, 160, 174));
                visual.widgets.inactive.bg_stroke = border;
                visual.widgets.hovered.bg_stroke = border;
                visual.widgets.active.bg_stroke = egui::Stroke::new(2., egui::Color32::WHITE);
                style.spacing.button_padding = egui::vec2(8., 4.);
                style.spacing.item_spacing = egui::vec2(8.0, 8.0);
                for (role, size) in [
                    (TextStyle::Body, 16.),
                    (TextStyle::Button, 16.),
                    (TextStyle::Heading, 20.),
                    (TextStyle::Small, 14.),
                ] {
                    style.text_styles.insert(role, FontId::proportional(size));
                }
            });
            Ok(Box::new(App::new(vcan)))
        }),
    )
    .map_err(|e| e.to_string())
}

struct App {
    vcan: Option<String>,
    worker: Option<Worker>,
    status: String,
    connected: bool,
    busy: bool,
    scanned: bool,
    candidates: Vec<Candidate>,
    selected: Option<Motor>,
    rid: u8,
    edit: String,
    value: Option<(Motor, u8, [u8; 4])>,
    history: VecDeque<Record>,
    dropped: usize,
    evicted: usize,
}

impl App {
    fn new(vcan: Option<String>) -> Self {
        Self {
            vcan,
            worker: None,
            status: "Disconnected".into(),
            connected: false,
            busy: false,
            scanned: false,
            candidates: vec![],
            selected: None,
            rid: 14,
            edit: String::new(),
            value: None,
            history: VecDeque::new(),
            dropped: 0,
            evicted: 0,
        }
    }
    fn connect(&mut self) {
        *self = Self::new(self.vcan.clone());
        self.worker = Some(Worker::start(self.vcan.clone()));
        self.status = "Connecting".into();
    }
    fn close(&mut self, message: String) {
        self.worker.take();
        self.connected = false;
        self.busy = false;
        self.status = message;
        self.value = None;
        self.candidates.clear();
        self.selected = None;
    }
    fn poll(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        self.dropped = worker.dropped.load(Ordering::Relaxed);
        for record in worker.records.try_iter().take(512) {
            if self.history.len() == 512 {
                self.history.pop_front();
                self.evicted += 1;
            }
            self.history.push_back(record);
        }
        let mut closed = None;
        while let Ok(result) = worker.results.try_recv() {
            self.busy = false;
            match result {
                ResultEvent::Connected => {
                    self.connected = true;
                    self.status = "Connected".into();
                }
                ResultEvent::Found(c) => {
                    self.status = format!("Discovery complete: {} candidates", c.len());
                    self.selected = c.iter().find(|c| !c.conflicting_rate).map(|c| c.motor);
                    self.candidates = c;
                    self.scanned = true;
                }
                ResultEvent::Value(m, r, v) => {
                    self.value = Some((m, r, v));
                    if r == CurrentBandwidth::RID {
                        self.edit = f32::from_le_bytes(v).to_string();
                    }
                    self.status = "Read complete".into();
                }
                ResultEvent::Verified(m, previous, bandwidth) => {
                    self.value = Some((m, CurrentBandwidth::RID, bandwidth.value().to_le_bytes()));
                    self.status = format!(
                        "I_BW {} → {} · readback verified",
                        f32::from_le_bytes(previous),
                        bandwidth.value()
                    );
                }
                ResultEvent::Failed(message) => {
                    self.status = format!("Failed: {message}");
                }
                ResultEvent::Closed(message) => closed = Some(message),
            }
        }
        if let Some(reason) = closed {
            self.close(format!("Disconnected: {reason}"));
        }
    }
    fn submit(&mut self, command: Command, status: &str) {
        if let Some(worker) = &self.worker
            && worker.commands.try_send(command).is_ok()
        {
            self.busy = true;
            self.status = status.into();
            self.value = None;
        }
    }
}

fn record_text(record: &Record) -> String {
    let (dir, frame) = match &record.traffic {
        Traffic::Submitted(f) => ("TX request", f),
        Traffic::Received(rx) => (
            match rx.origin {
                Origin::Bus => "RX bus",
                Origin::OwnEcho => "TX echo",
                Origin::LocalPeer => "RX local",
            },
            &rx.frame,
        ),
    };
    let id = match frame.id() {
        Id::Standard(id) => format!("{:03X}", id.as_raw()),
        Id::Extended(id) => format!("{:08X}", id.as_raw()),
    };
    format!(
        "{:>7} ms  {dir:<10} {id}  {:?} DLC {}  {}",
        record.elapsed.as_millis(),
        frame.format(),
        frame.dlc(),
        super::hex(frame.data())
    )
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        if self.worker.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        }
        egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.heading(self.vcan.as_ref().map_or_else(
                    || "Simulated motors".into(),
                    |s| format!("Virtual CAN · {s}"),
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.worker.is_none(), egui::Button::new("Connect"))
                        .clicked()
                    {
                        self.connect();
                    }
                    if ui
                        .add_enabled(
                            self.connected && !self.scanned && !self.busy,
                            egui::Button::new("Discover"),
                        )
                        .clicked()
                    {
                        self.submit(Command::Discover, "Scanning IDs 00–7F");
                    }
                    if ui
                        .add_enabled(
                            self.worker.is_some(),
                            egui::Button::new("Stop and disconnect"),
                        )
                        .clicked()
                    {
                        self.close("Disconnected by operator".into());
                    }
                });
                ui.label(&self.status);
                ScrollArea::vertical().id_salt("content").show(ui, |ui| {
                    if self.connected && !self.scanned && !self.busy {
                        ui.label("Discover motors to select a target.");
                    }
                    if self.scanned && self.connected {
                        ui.separator();
                        ui.heading("Registers");
                        let previous = (self.selected, self.rid);
                        ui.add_enabled_ui(!self.busy, |ui| {
                            for c in &self.candidates {
                                let m = c.motor;
                                let label = format!(
                                    "ESC {:03X} · Master {:03X}",
                                    m.esc.as_raw(),
                                    m.master.as_raw()
                                );
                                if c.conflicting_rate {
                                    ui.label(format!("{label} · conflicting replies"));
                                } else {
                                    ui.radio_value(&mut self.selected, Some(m), label);
                                }
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.radio_value(&mut self.rid, 14, "Firmware · RID 0E");
                                ui.radio_value(&mut self.rid, 36, "Subversion · RID 24");
                                ui.radio_value(
                                    &mut self.rid,
                                    CurrentBandwidth::RID,
                                    "I_BW · RID 18",
                                );
                            });
                            if ui
                                .add_enabled(
                                    self.selected.is_some(),
                                    egui::Button::new("Read register"),
                                )
                                .clicked()
                                && let Some(m) = self.selected
                            {
                                self.submit(
                                    Command::Read(m, self.rid),
                                    "Waiting for register reply",
                                );
                            }
                        });
                        if previous != (self.selected, self.rid) {
                            self.value = None;
                            self.status = "Ready to read".into();
                        }
                        if let Some((m, r, v)) = self.value
                            && Some(m) == self.selected
                            && r == self.rid
                        {
                            ui.monospace(format!("Value (wire order)  {}", super::hex(&v)));
                            if r == CurrentBandwidth::RID {
                                let current = f32::from_le_bytes(v);
                                ui.label(format!("Current I_BW  {current}"));
                                let label = ui.label("New I_BW (100–10000)");
                                ui.text_edit_singleline(&mut self.edit)
                                    .labelled_by(label.id);
                                let edited = self
                                    .edit
                                    .parse::<f32>()
                                    .ok()
                                    .and_then(CurrentBandwidth::new);
                                let unique = self
                                    .candidates
                                    .iter()
                                    .filter(|c| c.motor.esc == m.esc)
                                    .count()
                                    == 1;
                                if !unique {
                                    ui.label("Conflicting replies for this ESC ID.");
                                }
                                if edited.is_none() {
                                    ui.label("Enter a finite number from 100 to 10000.");
                                }
                                if ui
                                    .add_enabled(
                                        unique
                                            && CurrentBandwidth::new(current).is_some()
                                            && edited.is_some_and(|v| v.value() != current),
                                        egui::Button::new("Write and verify"),
                                    )
                                    .clicked()
                                    && let Some(value) = edited
                                {
                                    self.submit(
                                        Command::SetBandwidth(m, value),
                                        "Checking write echo and readback",
                                    );
                                }
                            }
                        }
                    }
                    ui.separator();
                    ui.heading("CAN traffic");
                    ui.label(format!(
                        "{} records · {} dropped · {} evicted",
                        self.history.len(),
                        self.dropped,
                        self.evicted
                    ));
                    // Virtualized rows bound painting even when the bus remains busy.
                    ScrollArea::both()
                        .id_salt("traffic")
                        .max_height(280.)
                        .show_rows(ui, 20., self.history.len(), |ui, range| {
                            for index in range {
                                ui.monospace(record_text(&self.history[index]));
                            }
                        });
                });
            });
    }
}
