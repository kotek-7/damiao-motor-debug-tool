mod analyzer;
mod appearance;
mod canopen;
#[cfg(target_os = "linux")]
mod devices;
mod drive;
mod maintenance;
mod protocol;
mod queue;
mod rate;
mod reference;
mod registers;
mod waveform;
mod worker;

use appearance::icon;
use can::{Id, Origin};
use dm_motor::{Action, Candidate, Detection, Mode, Motor, Traffic, state_text};
use eframe::egui::{self, ScrollArea};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use worker::{Command, Link, Record, ResultEvent, Transmit, Worker};

#[cfg(target_os = "linux")]
use crate::device_manager;
use crate::simulator::Profile;

pub(super) fn launch(interface: Option<String>) -> Result<(), String> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png"))
        .map_err(|e| e.to_string())?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("damiao-motor-debug-tool")
            .with_icon(icon)
            .with_inner_size([1160.0, 800.0]),
        // 窓の寸法は倍率の復元前に適用され、拡大時は起動のたびに縮む。
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "DAMIAO Motor Debug Tool",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            appearance::add_icons(&cc.egui_ctx);
            cc.egui_ctx.global_style_mut(appearance::configure);
            let mut app = App::new(Source::from_arg(interface));
            app.refresh_devices();
            if app.devices.iter().all(|d| !d.up) {
                app.page = Page::Devices;
            }
            let saved = cc
                .storage
                .and_then(|storage| eframe::get_value::<Preferences>(storage, eframe::APP_KEY))
                .unwrap_or_default()
                .validated();
            app.zoom = saved.zoom;
            app.waveform.visible = saved.visible_samples;
            app.waveform.rpm = saved.rpm;
            cc.egui_ctx.set_zoom_factor(app.zoom);
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Preferences {
    zoom: f32,
    visible_samples: usize,
    rpm: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            zoom: 1.,
            visible_samples: 100,
            rpm: false,
        }
    }
}
impl Preferences {
    fn validated(self) -> Self {
        let default = Self::default();
        Self {
            zoom: if (0.75..=3.).contains(&self.zoom) {
                self.zoom
            } else {
                default.zoom
            },
            visible_samples: if waveform::VISIBLE_SAMPLES.contains(&self.visible_samples) {
                self.visible_samples
            } else {
                default.visible_samples
            },
            rpm: self.rpm,
        }
    }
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
/// A change to the connected link, held back until its motors have stopped.
#[cfg(target_os = "linux")]
struct LinkChange {
    action: device_manager::Action,
    stopping: Vec<Motor>,
    /// Connection time of the request. Older feedback proves nothing.
    since: Duration,
    deadline: Instant,
}
/// None marks what the operating system does not report.
struct Device {
    name: String,
    index: u32,
    up: bool,
    label: String,
    virtual_can: bool,
    driver: Option<String>,
    bitrate: Option<u32>,
    data_bitrate: Option<u32>,
    fd_supported: Option<bool>,
    attached_slcan: bool,
}
struct App {
    zoom: f32,
    source: Source,
    page: Page,
    captured_channel: String,
    devices: Vec<Device>,
    #[cfg(target_os = "linux")]
    manager: devices::Manager,
    #[cfg(target_os = "linux")]
    link_change: Option<LinkChange>,
    /// Reported together with the result of the link change.
    unconfirmed_stop: Option<String>,
    /// Motors whose last requested state is enabled.
    driven: HashSet<Motor>,
    worker: Option<Worker>,
    status: String,
    connected: bool,
    busy: bool,
    panels: HashMap<Motor, registers::Panel>,
    /// Kept for the connection like DMTool's cached detection result.
    protocols: HashMap<Motor, Detection>,
    drives: HashMap<Motor, drive::Drive>,
    maintenance: HashMap<Motor, maintenance::Panel>,
    waveform: waveform::Waveform,
    reference: reference::Reference,
    streaming: bool,
    profile: Profile,
    queue: queue::Editor,
    canopen: canopen::Panel,
    queue_active: bool,
    queue_paused: bool,
    batch_active: bool,
    candidates: Vec<Candidate>,
    selected: Option<Motor>,
    archives: Vec<(String, analyzer::Analyzer, usize)>,
    archive_view: Option<usize>,
    history: analyzer::Analyzer,
    dropped: usize,
    meter: rate::Meter,
    /// Nominal and data bit rate of the connected link.
    bitrates: (Option<u32>, Option<u32>),
}

impl App {
    fn new(source: Source) -> Self {
        Self {
            zoom: 1.,
            source,
            page: Page::Registers,
            captured_channel: String::new(),
            devices: vec![],
            #[cfg(target_os = "linux")]
            manager: Default::default(),
            #[cfg(target_os = "linux")]
            link_change: None,
            unconfirmed_stop: None,
            driven: HashSet::new(),
            worker: None,
            status: "Disconnected".into(),
            connected: false,
            busy: false,
            panels: HashMap::new(),
            protocols: HashMap::new(),
            drives: HashMap::new(),
            maintenance: HashMap::new(),
            waveform: Default::default(),
            reference: Default::default(),
            streaming: false,
            profile: Profile::Dm3520,
            queue: Default::default(),
            canopen: Default::default(),
            queue_active: false,
            queue_paused: false,
            batch_active: false,
            candidates: vec![],
            selected: None,
            archives: Vec::new(),
            archive_view: None,
            history: Default::default(),
            dropped: 0,
            meter: Default::default(),
            bitrates: (None, None),
        }
    }
    fn source_index(&self) -> Option<u32> {
        let name = self.source.channel();
        let device = self.devices.iter().find(|d| d.name == name)?;
        Some(device.index)
    }
    fn refresh_devices(&mut self) {
        #[cfg(target_os = "linux")]
        match can::interfaces() {
            Ok(links) => {
                let selected_index = self.source_index();
                self.devices = links
                    .into_iter()
                    .map(|i| {
                        let label = match i.bitrate {
                            _ if !i.up => format!("{} (down)", i.name),
                            Some(rate) => format!("{} · {} kbps", i.name, rate / 1000),
                            None => i.name.clone(),
                        };
                        let rate = |v: Option<u64>| v.and_then(|v| u32::try_from(v).ok());
                        Device {
                            virtual_can: i.virtual_can,
                            driver: device_manager::driver(&i.name),
                            bitrate: rate(i.bitrate),
                            data_bitrate: rate(i.data_bitrate),
                            fd_supported: device_manager::fd_supported(&i.name),
                            attached_slcan: device_manager::attached_slcan(&i.name),
                            name: i.name,
                            index: i.index,
                            up: i.up,
                            label,
                        }
                    })
                    .collect();
                if let Source::Interface(n) = &self.source
                    && !self.devices.iter().any(|d| {
                        d.name == *n && d.up && selected_index.is_none_or(|old| old == d.index)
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
        let display = (self.zoom, self.waveform.visible, self.waveform.rpm);
        let profile = self.profile;
        let canopen = std::mem::take(&mut self.canopen).reconnected();
        let devices = std::mem::take(&mut self.devices);
        #[cfg(target_os = "linux")]
        let manager = std::mem::take(&mut self.manager);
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
        #[cfg(target_os = "linux")]
        {
            self.manager = manager;
        }
        (self.zoom, self.waveform.visible, self.waveform.rpm) = display;
        self.profile = profile;
        self.canopen = canopen;
        self.captured_channel = self.source.channel().to_owned();
        let link = match &self.source {
            Source::Interface(name) => Link::Interface {
                name: name.clone(),
                index: self.source_index(),
            },
            Source::Simulation => Link::Simulator(self.profile),
        };
        let device = self
            .devices
            .iter()
            .find(|d| d.name == self.source.channel());
        self.bitrates = device.map_or((None, None), |d| (d.bitrate, d.data_bitrate));
        self.worker = Some(Worker::open(link));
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
        for panel in self.maintenance.values_mut() {
            panel.interrupt(&message);
        }
        self.connected = false;
        self.queue_active = false;
        self.queue_paused = false;
        self.busy = false;
        self.page = Page::Traffic;
        self.status = format!("{message} · current motor state unknown");
        if let Some(motor) = self.selected
            && let Some((time, feedback)) = self.waveform.last(motor)
        {
            self.status.push_str(&format!(
                " · last observed ESC {:03X} {} at {:.3} s",
                motor.esc.as_raw(),
                state_text(feedback.state),
                time.as_secs_f64()
            ));
        }
        self.batch_active = false;
        self.streaming = false;
        self.candidates.clear();
        self.driven.clear();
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
            self.meter.observe(&record);
            self.canopen.observe(&record);
            self.history.push(record);
        }
        let mut closed = None;
        let mut renamed = None;
        let mut selected = false;
        let mut detected = None;
        let mut redetect = None;
        while let Ok(result) = worker.results.try_recv() {
            match result {
                ResultEvent::Periodic(active, status) => {
                    self.streaming = active;
                    self.status = status;
                }
                ResultEvent::Queue(active, paused, status) => {
                    self.queue_active = active;
                    self.queue_paused = paused;
                    self.status = status;
                }
                ResultEvent::Connected => {
                    self.connected = true;
                    self.status = "Connected".into();
                }
                ResultEvent::Found(c) => {
                    self.busy = false;
                    self.status = if c.is_empty() {
                        "No replies. Check motor power, wiring and bit rate, then discover again."
                            .into()
                    } else {
                        format!("Discovery complete: {} candidates", c.len())
                    };
                    let usable = || c.iter().filter(|c| !c.conflicting_rate).map(|c| c.motor);
                    self.selected = usable()
                        .find(|m| Some(*m) == self.selected)
                        .or_else(|| usable().next());
                    self.candidates = c;
                    selected = self.selected.is_some();
                    if selected && self.page != Page::Drive {
                        self.page = Page::Registers;
                    }
                }
                ResultEvent::Detected(detection) => {
                    self.busy = false;
                    self.status = format!(
                        "ESC {:03X}: {}",
                        detection.motor.esc.as_raw(),
                        protocol::describe(&detection).0
                    );
                    detected = Some(detection.motor);
                    self.protocols.insert(detection.motor, detection);
                }
                ResultEvent::Batch { motor, now, rows } => {
                    self.busy = false;
                    self.batch_active = false;
                    let panel = self.panels.entry(motor).or_default();
                    self.status = panel.finish(now, rows);
                    if let Some(limits) = panel.limits() {
                        self.waveform.set_limits(now, limits);
                    }
                    if now != motor {
                        renamed = Some((motor, now));
                    }
                }
                ResultEvent::Saved(motor) => {
                    self.busy = false;
                    self.status = format!("ESC {:03X} parameters saved", motor.esc.as_raw());
                }
                ResultEvent::Canopen(reply) => {
                    self.busy = false;
                    self.status = self.canopen.finish(reply);
                }
                ResultEvent::Maintenance(motor, maintenance::Report::Progress(p)) => {
                    self.maintenance.entry(motor).or_default().progress(p);
                }
                ResultEvent::Maintenance(motor, maintenance::Report::Finished(f)) => {
                    self.busy = false;
                    // The firmware may have changed or been left in the bootloader.
                    if matches!(f, maintenance::Finished::Firmware(_)) {
                        self.protocols.remove(&motor);
                        redetect = Some(motor);
                    }
                    self.status = self.maintenance.entry(motor).or_default().finish(f);
                }
                ResultEvent::Failed(message) => {
                    self.busy = false;
                    self.batch_active = false;
                    self.status = format!("Failed: {message}");
                }
                ResultEvent::Unsent(message) => self.status = format!("Failed: {message}"),
                ResultEvent::Closed(message) => closed = Some(message),
            }
        }
        if let Some((from, to)) = renamed {
            self.rename(from, to);
        }
        if let Some(reason) = closed {
            self.close(format!("Disconnected: {reason}"));
        } else if let Some(motor) = redetect.filter(|m| Some(*m) == self.selected) {
            self.submit(Command::Detect(motor));
        } else if let Some(motor) = detected.filter(|m| Some(*m) == self.selected) {
            // 検出中に描画された空の表があっても読み出す。
            self.submit(Command::Read(motor));
        } else if selected {
            self.read_unknown_target();
        }
    }
    /// Follow a motor whose ESC_ID or MST_ID was rewritten.
    fn rename(&mut self, from: Motor, to: Motor) {
        for c in self.candidates.iter_mut().filter(|c| c.motor == from) {
            c.motor = to;
        }
        if self.selected == Some(from) {
            self.selected = Some(to);
        }
        if self.driven.remove(&from) {
            self.driven.insert(to);
        }
        if let Some(mut detection) = self.protocols.remove(&from) {
            detection.motor = to;
            self.protocols.insert(to, detection);
        }
        if let Some(panel) = self.panels.remove(&from) {
            self.panels.insert(to, panel);
        }
        if let Some(drive) = self.drives.remove(&from) {
            self.drives.insert(to, drive);
        }
        if let Some(panel) = self.maintenance.remove(&from) {
            self.maintenance.insert(to, panel);
        }
        if self.streaming {
            self.transmit(Transmit::Periodic(None));
        }
    }
    /// Detect the protocol, then read the registers, of a new target.
    fn read_unknown_target(&mut self) {
        let Some(motor) = self.selected.filter(|_| !self.busy) else {
            return;
        };
        if !self.protocols.contains_key(&motor) {
            self.submit(Command::Detect(motor));
        } else if !self.panels.contains_key(&motor) {
            self.submit(Command::Read(motor));
        }
    }
    fn transmit(&self, request: Transmit) {
        if let Some(worker) = &self.worker {
            // The worker reports its own end as Closed.
            let _ = worker.transmit.send(request);
        }
    }
    fn submit(&mut self, command: Command) {
        let status = match command {
            Command::Discover => "Scanning IDs 00–7F",
            Command::Detect(_) => "Detecting protocol",
            Command::Read(_) => "Reading registers",
            Command::Write(..) => "Writing registers",
            Command::Save(_) => "Saving parameters",
            Command::Canopen(ref request) => request.status(),
            Command::Maintain(_, ref task) => task.status(),
        };
        let enabling = match &command {
            Command::Canopen(request) => self.canopen.enabling(request),
            _ => None,
        };
        let batch = matches!(command, Command::Read(_) | Command::Write(..));
        if let Some(worker) = &self.worker {
            worker.cancel_batch.store(false, Ordering::Release);
            if worker.commands.try_send(command).is_ok() {
                self.canopen.driven.extend(enabling);
                self.busy = true;
                self.batch_active = batch;
                self.status = status.into();
            }
        }
    }
}

impl App {
    fn start_maintenance(&mut self, motor: Motor, task: maintenance::Task) {
        let panel = self.maintenance.entry(motor).or_default();
        panel.started(&task);
        self.submit(Command::Maintain(motor, task));
        if !self.busy {
            self.maintenance
                .entry(motor)
                .or_default()
                .interrupt("Not started");
        }
    }
    fn cancel_maintenance(&mut self) {
        if let Some(w) = &self.worker {
            w.cancel_batch.store(true, Ordering::Release);
            self.status = "Cancelling".into();
        }
    }
    fn maintenance_page(&mut self, ui: &mut egui::Ui, motor: Motor) {
        let detection = self.protocols.get(&motor);
        let panel = self.maintenance.entry(motor).or_default();
        match panel.show(ui, detection, !self.busy) {
            Some(maintenance::Output::Start(task)) => self.start_maintenance(motor, task),
            Some(maintenance::Output::Cancel) => self.cancel_maintenance(),
            None => {}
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
    Drive,
    Traffic,
    Queue,
    Canopen,
    Maintenance,
    Devices,
    Reference,
    Display,
}

impl App {
    fn connection_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.worker.is_none() {
                self.choose_source(ui);
            } else {
                let rate = self.bitrates.0.map(|r| format!(" · {} kbps", r / 1000));
                let channel = self.source.channel();
                ui.strong(format!(
                    "{} {channel}{}",
                    icon::PLUGS_CONNECTED,
                    rate.unwrap_or_default()
                ));
                if self.connected
                    && appearance::button(ui, !self.busy, icon::MAGNIFYING_GLASS, "Discover")
                        .clicked()
                {
                    self.submit(Command::Discover);
                }
                if appearance::button(ui, true, icon::PLUG, "Disconnect").clicked() {
                    self.close("Disconnected by operator".into());
                }
                self.link_rates(ui);
            }
        });
        if self.worker.is_none() && self.source == Source::Simulation {
            ui.horizontal_wrapped(|ui| {
                for (profile, label) in [
                    (Profile::Dm3520, "One DM3520"),
                    (Profile::Shared, "Two motors, one master ID"),
                    (Profile::Distinct, "Two motors, separate master IDs"),
                    (Profile::V0, "One V0 motor"),
                    (Profile::Canopen, "Two CANopen nodes and a motor"),
                ] {
                    ui.radio_value(&mut self.profile, profile, label);
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if !self.status.is_empty() {
                appearance::status(ui, &self.status);
            }
            if self.batch_active
                && appearance::button(ui, true, icon::X, "Cancel after current register").clicked()
                && let Some(w) = &self.worker
            {
                w.cancel_batch.store(true, Ordering::Release);
                self.status = "Cancelling after current register".into();
            }
            if self.connected
                && self.status.contains(" batch:")
                && let Some(panel) = self.selected.and_then(|m| self.panels.get_mut(&m))
                && panel.has_failures()
                && ui.button("Inspect failed registers").clicked()
            {
                self.page = Page::Registers;
                panel.inspect_failures();
            }
        });
    }
    fn choose_source(&mut self, ui: &mut egui::Ui) {
        for d in &self.devices {
            ui.add_enabled_ui(d.up, |ui| {
                let source = Source::Interface(d.name.clone());
                let selected = self.source == source;
                if appearance::choice(ui, selected, icon::USB, &d.label).clicked() {
                    self.source = source;
                }
            });
        }
        let simulation = self.source == Source::Simulation;
        if appearance::choice(ui, simulation, icon::MONITOR, "Simulator").clicked() {
            self.source = Source::Simulation;
        }
        if appearance::icon_button(ui, true, icon::ARROWS_CLOCKWISE, "Refresh devices").clicked() {
            self.refresh_devices();
        }
        let ready = self.source.ready();
        if appearance::button(ui, ready, icon::PLUGS_CONNECTED, "Connect").clicked() {
            self.connect();
        }
    }
    fn link_rates(&mut self, ui: &mut egui::Ui) {
        let Some(worker) = &self.worker else {
            return;
        };
        let rates = self.meter.rates(worker.elapsed(), self.bitrates);
        let mut text = format!(
            "{} {}/s  {} {}/s",
            icon::ARROW_UP,
            rates.sent,
            icon::ARROW_DOWN,
            rates.received
        );
        if let Some(load) = rates.load {
            text.push_str(&format!("  {} {:.1} %", icon::GAUGE, load * 100.));
        }
        let response = ui
            .label(text)
            .on_hover_text("Frames sent and received per second, and bus load without stuff bits");
        let load = rates.load.map_or(String::new(), |load| {
            format!(", bus load {:.1} percent", load * 100.)
        });
        let spoken = format!(
            "{} frames sent and {} received per second{load}",
            rates.sent, rates.received
        );
        appearance::name(&response, &spoken);
    }
    fn select_target(&mut self, ui: &mut egui::Ui) {
        let previous = self.selected;
        ui.horizontal_wrapped(|ui| {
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
                    } else if appearance::choice(ui, self.selected == Some(m), icon::ENGINE, &label)
                        .clicked()
                    {
                        self.selected = Some(m);
                    }
                }
            });
            if let Some(motor) = self.selected {
                self.motor_state(ui, motor);
            }
        });
        if previous != self.selected {
            self.status.clear();
            self.read_unknown_target();
        }
        if let Some(detection) = self.selected.and_then(|m| self.protocols.get(&m)) {
            protocol::show(ui, detection);
        }
    }
    fn motor_state(&mut self, ui: &mut egui::Ui, motor: Motor) {
        for (icon, label, action) in [
            (icon::POWER, "Enable", Action::Enable),
            (icon::PROHIBIT, "Disable", Action::Disable),
        ] {
            if appearance::button(ui, true, icon, label).clicked() {
                self.act(motor, action);
            }
        }
        if let Some((_, f)) = self.waveform.last(motor) {
            appearance::motor_state(ui, f.state);
            ui.label(format!(
                "{} MOS {} °C · winding {} °C",
                icon::THERMOMETER_SIMPLE,
                f.mos_celsius,
                f.winding_celsius
            ));
        }
        let low = |m: Motor| (m.master, m.esc.as_raw() & 15);
        if self
            .candidates
            .iter()
            .any(|c| c.motor != motor && low(c.motor) == low(motor))
        {
            ui.label("State hidden: another motor answers with the same IDs. Change MST_ID.");
        }
    }
    fn act(&mut self, motor: Motor, action: Action) {
        let reported = self.panels.get(&motor).and_then(registers::Panel::mode);
        let mode = self.drives.entry(motor).or_default().mode(reported);
        if let Some(request) = drive::action(motor, mode, action) {
            self.transmit(request);
            match action {
                Action::Enable => drop(self.driven.insert(motor)),
                Action::Disable => drop(self.driven.remove(&motor)),
                Action::SaveZero | Action::ClearError => {}
            }
        }
    }
    fn registers(&mut self, ui: &mut egui::Ui, motor: Motor) {
        let panel = self.panels.entry(motor).or_default();
        if let Some(command) = panel.show(ui, motor, !self.busy) {
            self.submit(command);
        }
    }
    fn drive(&mut self, ui: &mut egui::Ui) {
        let Some(motor) = self.selected.filter(|_| self.connected) else {
            self.waveform.show(ui, None);
            return;
        };
        let mut outputs = vec![];
        let panel = self.panels.get(&motor);
        let view = drive::View {
            panel,
            rpm: self.waveform.rpm,
            idle: !self.busy,
            active: self.streaming,
        };
        let drive = self.drives.entry(motor).or_default();
        let controls = |ui: &mut egui::Ui| outputs = drive.show(ui, motor, view);
        if ui.available_width() >= 900. {
            ui.columns_const(|[left, right]| {
                controls(left);
                self.waveform.show(right, Some(motor));
            });
        } else {
            controls(ui);
            ui.separator();
            self.waveform.show(ui, Some(motor));
        }
        for output in outputs {
            match output {
                drive::Output::Exchange(command) => self.submit(command),
                drive::Output::Transmit(request) => self.transmit(request),
            }
        }
    }
    fn reference_page(&mut self, ui: &mut egui::Ui) {
        let motor = self.selected.filter(|_| self.connected);
        let panel = motor.and_then(|m| self.panels.get(&m));
        let reported = panel.and_then(registers::Panel::mode);
        let driven = match motor.and_then(|m| self.drives.get(&m)) {
            Some(drive) => drive.mode(reported),
            None => reported.unwrap_or(Mode::Mit),
        };
        let context = reference::Context { motor, panel };
        self.reference.show(ui, driven, context);
    }
    #[cfg(target_os = "linux")]
    fn poll_manager(&mut self, context: &egui::Context) {
        if let Some(action) = self.release_link() {
            self.manager.start(action, context.clone());
        }
        if let Some((action, result)) = self.manager.finished() {
            self.refresh_devices();
            let name = action.link();
            let device = self.devices.iter().find(|d| d.name == name);
            let state = device.map_or("not present", |d| if d.up { "running" } else { "stopped" });
            self.status = match result {
                Ok(()) => format!("{name} is {state}"),
                Err(e) => format!("Failed: {e} · {name} is {state}"),
            };
            if let Some(motors) = self.unconfirmed_stop.take() {
                self.status = format!("Failed: {motors} · {}", self.status);
            }
            if self.worker.is_none() && state == "running" {
                self.source = Source::Interface(name.to_owned());
            }
        }
    }
    /// Stop what this connection transmits and the motors it drives.
    #[cfg(target_os = "linux")]
    fn stop_for(&mut self, action: device_manager::Action) {
        self.transmit(Transmit::Periodic(None));
        self.transmit(Transmit::Queue(queue::Action::Stop));
        if !self.canopen.driven.is_empty() {
            let nodes = self.canopen.driven.iter().copied().collect();
            self.submit(Command::Canopen(canopen::Request::DisableMotors(nodes)));
        }
        let stopping: Vec<_> = self
            .candidates
            .iter()
            .map(|c| c.motor)
            .filter(|m| self.driven.contains(m) || self.enabled_since(*m, Duration::ZERO))
            .collect();
        for motor in &stopping {
            self.act(*motor, Action::Disable);
        }
        self.link_change = Some(LinkChange {
            action,
            stopping,
            since: self.worker.as_ref().map_or(Duration::ZERO, Worker::elapsed),
            deadline: Instant::now() + Duration::from_millis(500),
        });
    }
    #[cfg(target_os = "linux")]
    fn enabled_since(&self, motor: Motor, since: Duration) -> bool {
        self.waveform
            .last(motor)
            .is_some_and(|(time, f)| time >= since && f.state == 1)
    }
    /// Disconnect and hand over the pending change once the motors stopped
    /// or failed to answer in time.
    #[cfg(target_os = "linux")]
    fn release_link(&mut self) -> Option<device_manager::Action> {
        let change = self.link_change.as_ref()?;
        let running: Vec<_> = change
            .stopping
            .iter()
            .filter(|m| {
                let answered = self.waveform.last(**m).is_some_and(|l| l.0 >= change.since);
                !answered || self.enabled_since(**m, change.since)
            })
            .map(|m| format!("ESC {:03X}", m.esc.as_raw()))
            .chain(
                self.canopen
                    .driven
                    .iter()
                    .map(|node| format!("CANopen {node}")),
            )
            .collect();
        if !running.is_empty() && self.worker.is_some() && Instant::now() < change.deadline {
            return None;
        }
        let change = self.link_change.take()?;
        self.unconfirmed_stop = (!running.is_empty())
            .then(|| format!("{} did not confirm the stop", running.join(", ")));
        if self.worker.is_some() {
            self.close("Closed to change the link".into());
            self.page = Page::Devices;
        }
        Some(change.action)
    }
    #[cfg(target_os = "linux")]
    fn manage_devices(&mut self, ui: &mut egui::Ui) {
        let idle = self.link_change.is_none();
        let requested = ui
            .add_enabled_ui(idle, |ui| self.manager.show(ui, &self.devices))
            .inner;
        if let Some(action) = requested {
            if self.worker.is_some() && action.link() == self.source.channel() {
                self.stop_for(action);
            } else {
                self.manager.start(action, ui.ctx().clone());
            }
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
        ui.collapsing("About and licenses", |ui| {
            ui.label(format!(
                "DAMIAO Motor Debug Tool {} · MIT",
                env!("CARGO_PKG_VERSION")
            ));
            let executable = std::env::current_exe().ok();
            let repository = "https://github.com/kotek-7/damiao-motor-debug-tool";
            let version = env!("CARGO_PKG_VERSION");
            for (label, file, installed, published) in [
                (
                    "User manual",
                    "README.md",
                    "/usr/share/dm-tool/README.md",
                    format!("{repository}/blob/v{version}/README.md"),
                ),
                (
                    "MIT license",
                    "LICENSE",
                    "/usr/share/licenses/dm-tool/LICENSE",
                    format!("{repository}/blob/v{version}/LICENSE"),
                ),
                (
                    "Third-party notices",
                    "THIRD-PARTY.txt",
                    "/usr/share/licenses/dm-tool/THIRD-PARTY.txt",
                    format!(
                        "{repository}/releases/download/v{version}/dm-tool-{version}-third-party.txt"
                    ),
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
                    let destination = local.unwrap_or_else(|| published.into());
                    if let Err(error) = open::that_detached(destination) {
                        self.status = format!("Could not open {label}: {error}");
                    }
                }
            }
        });
    }
    fn canopen_page(&mut self, ui: &mut egui::Ui) {
        let now = self.worker.as_ref().map_or_default(Worker::elapsed);
        match self.canopen.show(ui, !self.busy, now) {
            Some(canopen::Output::Exchange(request)) => self.submit(Command::Canopen(request)),
            Some(canopen::Output::Transmit(frames)) => self.transmit(Transmit::Once(frames)),
            Some(canopen::Output::Status(status)) => self.status = status,
            None => {}
        }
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
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let preferences = Preferences {
            zoom: self.zoom,
            visible_samples: self.waveform.visible,
            rpm: self.waveform.rpm,
        };
        eframe::set_value(storage, eframe::APP_KEY, &preferences);
    }
    // 折りたたみや絞り込みの状態は、次の診断に持ち越さない。
    fn persist_egui_memory(&self) -> bool {
        false
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        #[cfg(target_os = "linux")]
        self.poll_manager(ui.ctx());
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
                    if self.connected && !self.candidates.is_empty() {
                        self.select_target(ui);
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        for (page, icon, label, available) in [
                            (
                                Page::Registers,
                                icon::LIST_BULLETS,
                                "Registers",
                                self.connected && self.selected.is_some(),
                            ),
                            (Page::Drive, icon::WAVE_SINE, "Drive and waveforms", true),
                            (
                                Page::Traffic,
                                icon::ARROWS_DOWN_UP,
                                "CAN traffic",
                                !self.captured_channel.is_empty(),
                            ),
                            (Page::Queue, icon::QUEUE, "Raw CAN queue", self.connected),
                            (
                                Page::Maintenance,
                                icon::WRENCH,
                                "Maintenance",
                                self.connected && self.selected.is_some(),
                            ),
                            (
                                Page::Canopen,
                                icon::TREE_STRUCTURE,
                                "CANopen",
                                self.connected,
                            ),
                            (
                                Page::Devices,
                                icon::USB,
                                "Device manager",
                                cfg!(target_os = "linux"),
                            ),
                            (Page::Reference, icon::BOOK_OPEN_TEXT, "Reference", true),
                            (Page::Display, icon::TEXT_AA, "Display", true),
                        ] {
                            if available
                                && appearance::choice(ui, self.page == page, icon, label).clicked()
                            {
                                self.page = page;
                                match page {
                                    Page::Devices => self.refresh_devices(),
                                    Page::Reference => self.reference.follow_drive(),
                                    _ => {}
                                }
                            }
                        }
                    });
                    ui.separator();
                    match self.page {
                        Page::Registers if self.connected => {
                            if let Some(motor) = self.selected {
                                self.registers(ui, motor);
                            }
                        }
                        Page::Drive => self.drive(ui),
                        Page::Traffic => self.traffic(ui),
                        #[cfg(target_os = "linux")]
                        Page::Devices => self.manage_devices(ui),
                        Page::Reference => self.reference_page(ui),
                        Page::Display => self.display_options(ui),
                        Page::Canopen if self.connected => self.canopen_page(ui),
                        Page::Maintenance if self.connected => {
                            if let Some(motor) = self.selected {
                                self.maintenance_page(ui, motor);
                            }
                        }
                        Page::Queue if self.connected => {
                            if let Some(action) =
                                self.queue.show(ui, self.queue_active, self.queue_paused)
                            {
                                self.transmit(Transmit::Queue(action));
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
fn invalid_preferences_fall_back_to_display_defaults() {
    for zoom in [f32::NAN, f32::INFINITY, 0., -1., 10.] {
        let saved = Preferences {
            zoom,
            visible_samples: 7,
            rpm: false,
        };
        assert_eq!(saved.validated(), Preferences::default());
    }
    let chosen = Preferences {
        zoom: 2.,
        visible_samples: 4096,
        rpm: true,
    };
    assert_eq!(chosen.validated(), chosen);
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
fn wait(app: &mut App, done: impl Fn(&App) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done(app) {
        assert!(Instant::now() < end, "{}", app.status);
        app.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[cfg(test)]
fn discover(app: &mut App) {
    app.connect();
    wait(app, |app| app.connected);
    app.submit(Command::Discover);
    wait(app, |app| !app.busy);
}

#[cfg(test)]
#[test]
fn reconnect_keeps_received_frames_and_never_restores_transmission() {
    let mut app = App::new(Source::Simulation);
    app.profile = Profile::Shared;
    discover(&mut app);
    assert_eq!(app.candidates.len(), 2);
    app.close("Disconnected by operator".into());
    assert!(app.status.contains("motor state unknown"));
    assert!(app.history.latest_received().is_some());
    app.connect();
    assert!(!app.streaming && !app.queue_active);
    assert_eq!(app.archives.len(), 1);
    let (channel, archive, _) = &app.archives[0];
    assert!(archive.latest_received().is_some());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("previous.csv");
    archive.export(&file, channel).unwrap();
    let csv = std::fs::read_to_string(file).unwrap();
    assert!(csv.contains("worker_elapsed_ns") && csv.contains("simulator,RX local"));
    assert!(app.history.latest_received().is_none());
}

#[cfg(test)]
#[test]
fn discovery_reads_the_target_and_an_id_change_keeps_it_selected() {
    let mut app = App::new(Source::Simulation);
    discover(&mut app);
    let before = app.selected.unwrap();
    assert!(app.panels[&before].limits().is_some());
    let write = dm_motor::RegisterWrite::parse(8, "5").unwrap();
    app.submit(Command::Write(before, vec![write]));
    wait(&mut app, |app| !app.busy);
    let after = app.selected.unwrap();
    assert_eq!(after.esc.as_raw(), 5, "{}", app.status);
    assert!(app.panels.contains_key(&after) && !app.panels.contains_key(&before));
    assert_eq!(app.candidates[0].motor, after);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn a_link_change_stops_the_motor_before_disconnecting() {
    let mut app = App::new(Source::Simulation);
    discover(&mut app);
    let motor = app.selected.unwrap();
    app.act(motor, Action::Enable);
    wait(&mut app, |app| app.enabled_since(motor, Duration::ZERO));
    let action = device_manager::Action::Down {
        name: "simulator".into(),
    };
    app.stop_for(action.clone());
    assert!(app.worker.is_some());
    let end = Instant::now() + Duration::from_secs(5);
    let released = loop {
        app.poll();
        if let Some(action) = app.release_link() {
            break action;
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(released, action);
    assert!(app.worker.is_none());
    assert_eq!(app.unconfirmed_stop, None);
    assert_eq!(app.waveform.last(motor).unwrap().1.state, 0);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn a_motor_that_stays_silent_is_reported_after_the_deadline() {
    let mut app = App::new(Source::Simulation);
    discover(&mut app);
    let silent = Motor {
        esc: can::StandardId::new(0x55).unwrap(),
        ..app.selected.unwrap()
    };
    app.candidates[0].motor = silent;
    app.act(silent, Action::Enable);
    app.stop_for(device_manager::Action::Down {
        name: "simulator".into(),
    });
    assert!(app.release_link().is_none());
    app.link_change.as_mut().unwrap().deadline = Instant::now();
    assert!(app.release_link().is_some());
    assert!(app.unconfirmed_stop.unwrap().contains("ESC 055"));
}

#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "requires a dedicated empty vcan and dm-tool on PATH in the guest"]
fn empty_vcan_recovers_with_a_new_peer() {
    use std::process::{Command as Process, Stdio};
    let name = std::env::var("DM_VCAN_B").unwrap();
    let mut app = App::new(Source::Interface(name.clone()));
    discover(&mut app);
    assert!(app.candidates.is_empty());
    assert!(app.status.contains("No replies"));
    app.close("Reconnecting".into());
    let mut peer = Process::new("dm-tool")
        .args(["simulate", &name, "distinct"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(peer.stdout.take().unwrap()),
        &mut ready,
    )
    .unwrap();
    discover(&mut app);
    let found = app.candidates.len();
    peer.kill().unwrap();
    peer.wait().unwrap();
    assert_eq!(found, 2);
    assert_eq!(app.archives.len(), 1);
}
