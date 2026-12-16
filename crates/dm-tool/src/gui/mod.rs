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
use std::{collections::HashMap, sync::atomic::Ordering, time::Duration};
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
            let mut app = App::new(Source::from_arg(vcan));
            app.refresh_devices();
            if let Some(path) = preference_path()
                && let Ok(saved) = std::fs::read_to_string(path)
            {
                let mut lines = saved.lines();
                app.zoom = valid_zoom(lines.next());
                app.waveform.visible = visible_samples(lines.next());
                cc.egui_ctx.set_zoom_factor(app.zoom);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}

fn preference_path() -> Option<std::path::PathBuf> {
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(root.join("damiao-motor-debug-tool/display"))
}
fn save_display(path: &std::path::Path, zoom: f32, visible: usize) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("invalid settings path"))?;
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    writeln!(file, "{zoom}\n{visible}")?;
    file.flush()?;
    file.persist(path)?;
    Ok(())
}
fn valid_zoom(saved: Option<&str>) -> f32 {
    saved
        .and_then(|s| s.parse().ok())
        .filter(|v| (0.75..=3.).contains(v))
        .unwrap_or(1.)
}
fn visible_samples(saved: Option<&str>) -> usize {
    saved
        .and_then(|s| s.parse().ok())
        .filter(|v| matches!(v, 25 | 100 | 500 | 4096))
        .unwrap_or(100)
}
#[derive(Clone, PartialEq)]
enum Source {
    Interface(String),
    Simulation,
}
impl Source {
    fn from_arg(arg: Option<String>) -> Self {
        Self::Interface(arg.unwrap_or_default())
    }
    fn ready(&self) -> bool {
        match self {
            Self::Interface(name) => !name.trim().is_empty(),
            Self::Simulation => true,
        }
    }
    fn channel(&self) -> &str {
        match self {
            Self::Interface(name) => name,
            Self::Simulation => "simulator",
        }
    }
}
struct App {
    zoom: f32,
    source: Source,
    page: Page,
    captured_channel: String,
    devices: Vec<(String, u32, bool, String)>,
    worker: Option<Worker>,
    status: String,
    connected: bool,
    busy: bool,
    batches: HashMap<Motor, batch::BatchPanel>,
    waveform: waveform::Waveform,
    streaming: bool,
    distinct: bool,
    queue: queue::Editor,
    queue_active: bool,
    queue_paused: bool,
    raw_session: bool,
    batch_active: bool,
    scan_on_connect: bool,
    scanned: bool,
    candidates: Vec<Candidate>,
    selected: Option<Motor>,
    rid: u8,
    edit: String,
    value: Option<(Motor, u8, [u8; 4])>,
    archives: Vec<(String, analyzer::Analyzer, usize)>,
    archive_view: Option<usize>,
    history: analyzer::Analyzer,
    dropped: usize,
}

impl App {
    fn new(source: Source) -> Self {
        Self {
            zoom: 1.,
            source,
            page: Page::Registers,
            captured_channel: String::new(),
            devices: vec![],
            worker: None,
            status: "Disconnected".into(),
            connected: false,
            busy: false,
            batches: HashMap::new(),
            waveform: Default::default(),
            streaming: false,
            distinct: false,
            queue: Default::default(),
            queue_active: false,
            queue_paused: false,
            raw_session: false,
            batch_active: false,
            scan_on_connect: false,
            scanned: false,
            candidates: vec![],
            selected: None,
            rid: 14,
            edit: String::new(),
            value: None,
            archives: Vec::new(),
            archive_view: None,
            history: Default::default(),
            dropped: 0,
        }
    }
    fn refresh_devices(&mut self) {
        #[cfg(target_os = "linux")]
        match can::interfaces() {
            Ok(links) => {
                let selected_index = self
                    .devices
                    .iter()
                    .find(|(name, _, _, _)| name == self.source.channel())
                    .map(|(_, index, _, _)| *index);
                self.devices = links
                    .into_iter()
                    .map(|i| {
                        let label = if !i.up {
                            format!("{} (down)", i.name)
                        } else if !i.virtual_can {
                            format!("{} (physical CAN, listing only)", i.name)
                        } else {
                            i.name.clone()
                        };
                        (i.name, i.index, i.virtual_can && i.up, label)
                    })
                    .collect();
                if let Source::Interface(n) = &self.source
                    && !self.devices.iter().any(|(name, index, enabled, _)| {
                        name == n && *enabled && selected_index.is_none_or(|old| old == *index)
                    })
                {
                    self.source = Source::Interface(String::new());
                }
            }
            Err(e) => {
                self.status = format!("Device listing failed: {e}");
                self.devices.clear();
                if matches!(self.source, Source::Interface(_)) {
                    self.source = Source::Interface(String::new());
                }
            }
        }
    }
    fn connect(&mut self) {
        if !self.source.ready() {
            return;
        }
        let display = (self.zoom, self.waveform.visible);
        let distinct = self.distinct;
        let devices = std::mem::take(&mut self.devices);
        let mut archives = std::mem::take(&mut self.archives);
        if !self.captured_channel.is_empty() {
            archives.push((
                std::mem::take(&mut self.captured_channel),
                std::mem::take(&mut self.history),
                self.dropped,
            ));
        }
        *self = Self::new(self.source.clone());
        self.archives = archives;
        self.devices = devices;
        (self.zoom, self.waveform.visible) = display;
        self.distinct = distinct;
        self.captured_channel = self.source.channel().to_owned();
        let link = match &self.source {
            Source::Interface(name) => Some(name.clone()),
            Source::Simulation => None,
        };
        let index = self
            .devices
            .iter()
            .find(|(n, _, _, _)| Some(n) == link.as_ref())
            .map(|(_, index, _, _)| *index);
        self.worker = Some(Worker::open(link, self.distinct, index));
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
        self.page = Page::Traffic;
        self.status = format!("{message} · current motor state unknown");
        if let Some(motor) = self.selected
            && let Some((time, state)) = self.waveform.last_state(motor)
        {
            self.status.push_str(&format!(
                " · last observed ESC {:03X} state {state:X} at {:.3} s",
                motor.esc.as_raw(),
                time.as_secs_f64()
            ));
        }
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
        let mut scan = false;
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
                    scan = std::mem::take(&mut self.scan_on_connect);
                }
                ResultEvent::Found(c) => {
                    self.page = Page::Registers;
                    self.status = if c.is_empty() {
                        "No replies. Check the peer on this vcan interface, then rescan.".into()
                    } else {
                        format!("Discovery complete: {} candidates", c.len())
                    };
                    self.selected = c.iter().find(|c| !c.conflicting_rate).map(|c| c.motor);
                    self.candidates = c;
                    self.scanned = true;
                }
                ResultEvent::Value(m, r, v) => {
                    self.value = Some((m, r, v));
                    if r == CurrentBandwidth::RID {
                        self.edit = f32::from_le_bytes(v).to_string();
                    if let Some(batch) = self.batches.get_mut(&m) {
                        batch.update(r, v);
                    }
                    }
                    self.status = "Read complete".into();
                }
                ResultEvent::Verified(m, previous, bandwidth) => {
                    let raw = bandwidth.value().to_le_bytes();
                    self.value = Some((m, CurrentBandwidth::RID, raw));
                    if let Some(batch) = self.batches.get_mut(&m) {
                        batch.update(CurrentBandwidth::RID, raw);
                    }
                    self.status = format!(
                        "I_BW {} → {} · readback verified",
                        f32::from_le_bytes(previous),
                        bandwidth.value()
                    );
                }
                ResultEvent::Batch(m, rows) => {
                    self.batch_active = false;
                    self.waveform.register_limits(m, &rows);
                    self.status = self.batches.entry(m).or_default().finish(m, rows);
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
        } else if scan {
            self.submit(Command::Discover, "Rescanning IDs 00–7F");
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Registers,
    Waveforms,
    Traffic,
    Queue,
    Display,
}

impl App {
    fn connection_controls(&mut self, ui: &mut egui::Ui) {
        if self.worker.is_none() {
            ui.heading("CAN devices");
            if self.devices.iter().all(|(_, _, available, _)| !available) {
                ui.label("No active vcan interface");
            }
            for (name, _, enabled, label) in &self.devices {
                ui.add_enabled_ui(*enabled, |ui| {
                    ui.radio_value(&mut self.source, Source::Interface(name.clone()), label);
                });
            }
            ui.radio_value(&mut self.source, Source::Simulation, "Simulator");
            if ui.button("Refresh devices").clicked() {
                self.refresh_devices();
            }
            if self.source == Source::Simulation {
                ui.checkbox(&mut self.distinct, "Separate simulated master IDs");
            }
        } else {
            ui.strong(format!("Channel · {}", self.source.channel()));
        }
        ui.horizontal_wrapped(|ui| {
            if self.worker.is_none()
                && ui
                    .add_enabled(self.source.ready(), egui::Button::new("Connect"))
                    .clicked()
            {
                self.connect();
            }
            if self.connected
                && !self.scanned
                && !self.raw_session
                && ui
                    .add_enabled(!self.busy, egui::Button::new("Discover"))
                    .clicked()
            {
                self.submit(Command::Discover, "Scanning IDs 00–7F");
            }
            if self.connected
                && (self.scanned || self.raw_session)
                && ui
                    .add_enabled(
                        !self.busy && !self.streaming && !self.queue_active,
                        egui::Button::new("Reconnect and rescan"),
                    )
                    .clicked()
            {
                self.close("Closing session".into());
                self.connect();
                self.scan_on_connect = true;
            }
            if self.worker.is_some() && ui.button("Disconnect channel").clicked() {
                self.close("Disconnected by operator".into());
            }
        });

        if self.streaming && ui.button("Stop periodic transmission").clicked() {
            self.submit(Command::StopStream, "Stopping periodic transmission");
        }
        if self.batch_active
            && ui.button("Cancel after current register").clicked()
            && let Some(w) = &self.worker
        {
            w.cancel_batch.store(true, Ordering::Release);
            self.status = "Cancelling after current register".into();
        }
        if !self.status.is_empty() {
            appearance::status(ui, &self.status);
        }
        if self.connected
            && self.status.contains(" batch:")
            && let Some(batch) = self.selected.and_then(|m| self.batches.get_mut(&m))
            && batch.latest_failed()
            && ui.button("Inspect failed registers").clicked()
        {
            self.page = Page::Registers;
            batch.inspect_failures();
        }
    }
    fn select_target(&mut self, ui: &mut egui::Ui) {
        let previous = self.selected;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.busy && !self.streaming, |ui| {
                ui.horizontal_wrapped(|ui| {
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
                });
            });
        });
        if previous != self.selected {
            self.value = None;
            self.status.clear();
        }
    }
    fn registers(&mut self, ui: &mut egui::Ui) {
        let previous = self.rid;
        ui.add_enabled_ui(!self.busy && !self.streaming, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.rid, 14, "Firmware · RID 0x0E");
                ui.radio_value(&mut self.rid, 36, "Subversion · RID 0x24");
                ui.radio_value(&mut self.rid, CurrentBandwidth::RID, "I_BW · RID 0x18");
            });
            if ui
                .add_enabled(self.selected.is_some(), egui::Button::new("Read register"))
                .clicked()
                && let Some(m) = self.selected
            {
                self.submit(Command::Read(m, self.rid), "Waiting for register reply");
            }
        });
        if previous != self.rid {
            self.value = None;
            self.status = "Ready to read".into();
        }
        if let Some((m, r, v)) = self.value
            && Some(m) == self.selected
            && r == self.rid
        {
            ui.monospace(format!(
                "{} · wire bytes {}",
                dm_motor::register_text(r, v),
                super::hex(&v)
            ));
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
                let unique = dm_motor::Discovery::unique_in(&self.candidates, m);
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
        if self.connected
            && self.scanned
            && let Some(m) = self.selected
        {
            let unique = dm_motor::Discovery::unique_in(&self.candidates, m);
            if let Some(cmd) = self.batches.entry(m).or_default().show(
                ui,
                m,
                unique && !self.busy && !self.streaming,
            ) {
                if let Some(w) = &self.worker {
                    w.cancel_batch.store(false, Ordering::Release);
                }
                self.batch_active = true;
                self.submit(cmd, "Processing register batch");
            }
        }
    }
    fn waveforms(&mut self, ui: &mut egui::Ui) {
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
    }
    fn display_options(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Display zoom");
            for (name, factor) in [("100%", 1.), ("150%", 1.5), ("200%", 2.)] {
                if ui.selectable_label(self.zoom == factor, name).clicked() {
                    self.zoom = factor;
                    ui.ctx().set_zoom_factor(factor);
                }
            }
        });
        if ui.button("Save display preferences").clicked() {
            self.status = match preference_path()
                .ok_or_else(|| std::io::Error::other("settings directory unavailable"))
                .and_then(|p| save_display(&p, self.zoom, self.waveform.visible))
            {
                Ok(()) => "Display preferences saved".into(),
                Err(e) => format!("Failed: {e}"),
            };
        }
        ui.collapsing("About and licenses", |ui| {
            ui.label(format!(
                "DAMIAO Motor Debug Tool {} · MIT",
                env!("CARGO_PKG_VERSION")
            ));
            let executable = std::env::current_exe().ok();
            let tag = concat!(
                "https://github.com/kotek-7/damiao-motor-debug-tool/",
                "blob/v",
                env!("CARGO_PKG_VERSION"),
                "/"
            );
            for (label, file, installed, source) in [
                (
                    "User manual",
                    "README.md",
                    "/usr/share/dm-tool/README.md",
                    "README.md",
                ),
                (
                    "MIT license",
                    "LICENSE",
                    "/usr/share/licenses/dm-tool/LICENSE",
                    "LICENSE",
                ),
                (
                    "Third-party notices",
                    "THIRD-PARTY.txt",
                    "/usr/share/licenses/dm-tool/THIRD-PARTY.txt",
                    "packaging/licenses",
                ),
            ] {
                let local = executable
                    .as_deref()
                    .and_then(std::path::Path::parent)
                    .and_then(|dir| {
                        let path = if dir == std::path::Path::new("/usr/bin") {
                            installed.into()
                        } else {
                            dir.join(file)
                        };
                        path.is_file().then_some(path)
                    });
                if ui.link(label).clicked() {
                    let destination = local.unwrap_or_else(|| format!("{tag}{source}").into());
                    if let Err(error) = open::that_detached(destination) {
                        self.status = format!("Could not open {label}: {error}");
                    }
                }
            }
        });
    }
    fn traffic(&mut self, ui: &mut egui::Ui) {
        if !self.archives.is_empty() {
            egui::ComboBox::from_label("Traffic session")
                .selected_text(self.archive_view.map_or_else(
                    || "Current session".to_owned(),
                    |i| format!("Session {}", i + 1),
                ))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.archive_view, None, "Current session");
                    for (i, (name, _, _)) in self.archives.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.archive_view,
                            Some(i),
                            format!("Session {} · {name}", i + 1),
                        );
                    }
                });
        }
        if let Some(i) = self.archive_view {
            let (name, records, dropped) = &mut self.archives[i];
            records.show(ui, name, *dropped);
        } else {
            self.history.show(ui, &self.captured_channel, self.dropped);
        }
    }
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        self.zoom = ui.ctx().zoom_factor();
        if self.worker.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        }
        egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ScrollArea::vertical().id_salt("workspace").show(ui, |ui| {
                    self.connection_controls(ui);
                    if self.scanned && self.connected {
                        self.select_target(ui);
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        for (page, label, available) in [
                            (
                                Page::Registers,
                                "Registers",
                                self.connected && self.selected.is_some(),
                            ),
                            (
                                Page::Waveforms,
                                "Waveforms",
                                self.waveform.has_target() || self.selected.is_some(),
                            ),
                            (
                                Page::Traffic,
                                "CAN traffic",
                                !self.captured_channel.is_empty(),
                            ),
                            (
                                Page::Queue,
                                "Raw CAN queue",
                                self.connected && !self.scanned,
                            ),
                            (Page::Display, "Display", true),
                        ] {
                            if available && ui.selectable_label(self.page == page, label).clicked()
                            {
                                self.page = page;
                            }
                        }
                    });
                    ui.separator();
                    match self.page {
                        Page::Registers if self.connected && self.selected.is_some() => {
                            self.registers(ui)
                        }
                        Page::Waveforms => self.waveforms(ui),
                        Page::Traffic => self.traffic(ui),
                        Page::Display => self.display_options(ui),
                        Page::Queue if self.connected && !self.scanned => {
                            if let Some(action) =
                                self.queue.show(ui, self.queue_active, self.queue_paused)
                            {
                                self.submit(Command::Queue(action), "Updating queue");
                            }
                        }
                        _ => {}
                    }
                    if let Some(focus) = ui.memory(|memory| memory.focused())
                        && let Some(response) = ui.ctx().read_response(focus)
                        && response.gained_focus()
                        && !ui.clip_rect().contains_rect(response.rect)
                    {
                        response.scroll_to_me(None);
                    }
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

#[cfg(test)]
#[test]
fn damaged_preferences_fall_back_to_display_defaults() {
    for input in [None, Some("NaN"), Some("inf"), Some("0"), Some("invalid")] {
        assert_eq!(valid_zoom(input), 1.);
        assert_eq!(visible_samples(input), 100);
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("display");
    save_display(&file, 2., 500).unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), "2\n500\n");
    assert_eq!(valid_zoom(Some("2")), 2.);
    assert_eq!(visible_samples(Some("4096")), 4096);
    let mut app = App::new(Source::Simulation);
    app.zoom = 2.;
    app.waveform.visible = 500;
    app.connect();
    assert_eq!((app.zoom, app.waveform.visible), (2., 500));
    assert!(!app.streaming && !app.queue_active && app.selected.is_none());
}

#[cfg(test)]
#[test]
fn normal_launch_waits_for_an_interface_and_simulation_is_opt_in() {
    let mut app = App::new(Source::from_arg(None));
    app.connect();
    assert!(app.worker.is_none());
    assert!(matches!(Source::from_arg(Some("vcanA".into())),Source::Interface(n) if n=="vcanA"));
}

#[cfg(test)]
#[test]
fn reconnect_keeps_received_frames_and_never_restores_transmission() {
    let mut app = App::new(Source::Simulation);
    app.connect();
    app.scan_on_connect = true;
    let wait_scan = |app: &mut App| {
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while !app.scanned && std::time::Instant::now() < end {
            app.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.candidates.len(), 2);
    };
    wait_scan(&mut app);
    app.close("Disconnected by operator".into());
    assert!(app.status.contains("motor state unknown"));
    assert!(app.history.latest_received().is_some());
    app.connect();
    assert!(!app.streaming && !app.raw_session && !app.queue_active);
    assert_eq!(app.archives.len(), 1);
    let (channel, archive, _) = &app.archives[0];
    assert!(archive.latest_received().is_some());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("previous.csv");
    archive.export(&file, channel).unwrap();
    let csv = std::fs::read_to_string(file).unwrap();
    assert!(csv.contains("worker_elapsed_ns") && csv.contains("simulator,RX local"));
    assert!(app.history.latest_received().is_none());
    app.scan_on_connect = true;
    wait_scan(&mut app);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "requires a dedicated empty vcan and dm-tool on PATH in the guest"]
fn empty_vcan_recovers_with_a_new_peer() {
    use std::process::{Command as Process, Stdio};
    let name = std::env::var("DM_VCAN_B").unwrap();
    let mut app = App::new(Source::Interface(name.clone()));
    let scan = |app: &mut App| {
        app.connect();
        app.scan_on_connect = true;
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while !app.scanned && std::time::Instant::now() < end {
            app.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.scanned);
    };
    scan(&mut app);
    assert!(app.candidates.is_empty());
    assert!(app.status.contains("No replies"));
    app.close("Reconnecting".into());
    let mut peer = Process::new("dm-tool")
        .args(["simulate-vcan", &name, "--distinct-masters"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(peer.stdout.take().unwrap()),
        &mut ready,
    )
    .unwrap();
    scan(&mut app);
    let found = app.candidates.len();
    peer.kill().unwrap();
    peer.wait().unwrap();
    assert_eq!(found, 2);
    assert_eq!(app.archives.len(), 1);
}
