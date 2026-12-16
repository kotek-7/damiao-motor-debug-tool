mod analyzer;
mod appearance;
mod batch;
mod periodic;
mod queue;
mod waveform;
mod worker;

use can::{Id, Origin};
use dm_motor::{Candidate, CurrentBandwidth, Motor, Traffic};
use eframe::egui::{self, ScrollArea};
use std::{sync::atomic::Ordering, time::Duration};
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
            cc.egui_ctx.global_style_mut(appearance::configure);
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
    batch: batch::BatchPanel,
    waveform: waveform::Waveform,
    streaming: bool,
    distinct: bool,
    queue: queue::Editor,
    queue_active: bool,
    queue_paused: bool,
    raw_session: bool,
    batch_active: bool,
    scanned: bool,
    candidates: Vec<Candidate>,
    selected: Option<Motor>,
    rid: u8,
    edit: String,
    value: Option<(Motor, u8, [u8; 4])>,
    history: analyzer::Analyzer,
    dropped: usize,
}

impl App {
    fn new(vcan: Option<String>) -> Self {
        Self {
            vcan,
            worker: None,
            status: "Disconnected".into(),
            connected: false,
            busy: false,
            batch: Default::default(),
            waveform: Default::default(),
            streaming: false,
            distinct: false,
            queue: Default::default(),
            queue_active: false,
            queue_paused: false,
            raw_session: false,
            batch_active: false,
            scanned: false,
            candidates: vec![],
            selected: None,
            rid: 14,
            edit: String::new(),
            value: None,
            history: Default::default(),
            dropped: 0,
        }
    }
    fn connect(&mut self) {
        let distinct = self.distinct;
        *self = Self::new(self.vcan.clone());
        self.distinct = distinct;
        self.worker = Some(Worker::open(self.vcan.clone(), self.distinct));
        self.status = "Connecting".into();
    }
    fn close(&mut self, message: String) {
        if let Some(mut worker) = self.worker.take() {
            worker.shutdown();
            let motors: Vec<_> = self.candidates.iter().map(|c| c.motor).collect();
            for record in worker.records.try_iter() {
                self.waveform.observe(&record, &motors);
                self.history.push(record);
            }
            self.dropped = worker.dropped.load(Ordering::Relaxed);
        }
        self.connected = false;
        self.queue_active = false;
        self.queue_paused = false;
        self.busy = false;
        self.status = message;
        self.value = None;
        self.batch_active = false;
        self.streaming = false;
        self.candidates.clear();
        self.selected = None;
    }
    fn poll(&mut self) {
        let Some(worker) = &self.worker else {
            return;
        };
        self.dropped = worker.dropped.load(Ordering::Relaxed);
        let motors: Vec<_> = self.candidates.iter().map(|c| c.motor).collect();
        for record in worker.records.try_iter().take(512) {
            self.waveform.observe(&record, &motors);
            self.history.push(record);
        }
        let mut closed = None;
        while let Ok(result) = worker.results.try_recv() {
            self.busy = false;
            match result {
                ResultEvent::Streaming(active, status) => {
                    self.streaming = active;
                    self.status = status;
                }
                ResultEvent::Queue(active, paused, status) => {
                    self.queue_active = active;
                    self.raw_session |= active;
                    self.queue_paused = paused;
                    self.status = status;
                }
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
                ResultEvent::Batch(m, rows) => {
                    self.batch_active = false;
                    self.waveform.register_limits(m, &rows);
                    self.status = self.batch.finish(m, rows);
                }
                ResultEvent::Failed(message) => {
                    self.batch_active = false;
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
                if self.vcan.is_none() && self.worker.is_none() {
                    ui.checkbox(&mut self.distinct, "Separate simulated master IDs");
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.worker.is_none(), egui::Button::new("Connect"))
                        .clicked()
                    {
                        self.connect();
                    }
                    if ui
                        .add_enabled(
                            self.connected && !self.scanned && !self.busy && !self.raw_session,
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
                appearance::status(ui, &self.status);
                ScrollArea::vertical().id_salt("content").show(ui, |ui| {
                    if self.connected && !self.scanned && !self.busy {
                        if self.raw_session {
                            ui.label("Reconnect before discovering motors after raw transmission.");
                        } else {
                            ui.label("Discover motors to select a target.");
                        }
                        if let Some(action) =
                            self.queue.show(ui, self.queue_active, self.queue_paused)
                        {
                            self.submit(Command::Queue(action), "Updating queue");
                        }
                    }
                    if self.scanned && self.connected {
                        ui.separator();
                        ui.heading("Registers");
                        let previous = (self.selected, self.rid);
                        ui.add_enabled_ui(!self.busy && !self.streaming, |ui| {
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
                        if previous.0 != self.selected {
                            self.batch = Default::default();
                        }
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
                    if self.connected
                        && self.scanned
                        && let Some(m) = self.selected
                    {
                        let unique = self
                            .candidates
                            .iter()
                            .filter(|c| c.motor.esc == m.esc)
                            .count()
                            == 1;
                        if let Some(cmd) =
                            self.batch
                                .show(ui, m, unique && !self.busy && !self.streaming)
                        {
                            if let Some(w) = &self.worker {
                                w.cancel_batch.store(false, Ordering::Release);
                            }
                            self.batch_active = true;
                            self.submit(cmd, "Processing register batch");
                        }
                        if self.batch_active
                            && ui.button("Cancel after current register").clicked()
                            && let Some(w) = &self.worker
                        {
                            w.cancel_batch.store(true, Ordering::Release);
                            self.status = "Cancelling after current register".into();
                        }
                    }
                    let motors: Vec<_> = self.candidates.iter().map(|c| c.motor).collect();
                    if let Some(command) = self.waveform.show(
                        ui,
                        self.selected,
                        &motors,
                        self.connected && self.scanned && !self.busy,
                        self.streaming,
                    ) {
                        self.submit(command, "Updating transmission");
                    }
                    self.history.show(
                        ui,
                        self.vcan.as_deref().unwrap_or("simulator"),
                        self.dropped,
                    );
                });
            });
    }
}

fn save_new(
    path: &std::path::Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::Write;
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(directory)?;
    write(tmp.as_file_mut())?;
    tmp.flush()?;
    tmp.persist_noclobber(path)?;
    Ok(())
}
