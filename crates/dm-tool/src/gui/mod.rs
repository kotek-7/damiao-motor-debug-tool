mod analyzer;
mod appearance;
mod canopen;
mod channel;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod devices;
mod drive;
mod maintenance;
mod parameters;
mod protocol;
mod queue;
mod rate;
mod reference;
mod registers;
mod sim_process;
mod sweep;
mod waveform;
mod worker;

use appearance::icon;
use channel::{Channel, Polled, Waiting};
use dm_motor::{Action, Mode, Motor};
use eframe::egui::{self, ScrollArea};
use sim_process::SimulatorManager;
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};
use worker::{Command, Link, Transmit};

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
            let mut app = App::new(interface.unwrap_or_default());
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
            app.confirm_maintenance = saved.confirm_maintenance;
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
    confirm_maintenance: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            zoom: 1.,
            visible_samples: 100,
            rpm: false,
            confirm_maintenance: true,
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
            confirm_maintenance: self.confirm_maintenance,
        }
    }
}
/// A change to a connected link, held back until its motors have stopped.
#[cfg(target_os = "linux")]
struct LinkChange {
    action: device_manager::Action,
    channel: u32,
    stopping: Vec<Motor>,
    /// Connection time of the request. Older feedback proves nothing.
    since: Duration,
    deadline: Instant,
}
/// None marks what the operating system does not report.
#[derive(Clone)]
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
    #[cfg(target_os = "linux")]
    attached_slcan: bool,
    /// The USB device that provides the link.
    identity: Option<String>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    timing: Option<can::timing::Reported>,
    #[cfg(target_os = "windows")]
    probe_error: Option<String>,
}
/// The index of the running link with this name, provided by the same
/// USB device when that was known.
fn returned(devices: &[Device], name: &str, identity: Option<&str>) -> Option<u32> {
    devices
        .iter()
        .find(|d| {
            d.name == name && d.up && identity.is_none_or(|i| d.identity.as_deref() == Some(i))
        })
        .map(|d| d.index)
}
struct App {
    zoom: f32,
    confirm_maintenance: bool,
    /// The link chosen to connect.
    source: String,
    /// The preset chosen for each virtual link.
    presets: BTreeMap<String, Profile>,
    simulators: SimulatorManager,
    /// The link chooser is shown again while channels are connected.
    adding: bool,
    page: Page,
    devices: Vec<Device>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    manager: devices::Manager,
    #[cfg(target_os = "linux")]
    link_change: Option<LinkChange>,
    /// Reported together with the result of the link change.
    #[cfg(target_os = "linux")]
    unconfirmed_stop: Option<String>,
    channels: Vec<Channel>,
    /// The channel whose motor and pages are shown.
    focus: Option<u32>,
    next_id: u32,
    /// Results that belong to no open channel.
    status: String,
    /// Shown without a channel. Holds the waveform settings of every channel.
    waveform: waveform::Waveform,
    reference: reference::Reference,
    /// The dictionary of the last closed channel, kept for the next one.
    canopen: Option<canopen::Panel>,
    /// Start of the session. Records of every channel are timed from here.
    epoch: Instant,
    history: analyzer::Analyzer,
    /// Records lost by the channels closed in this session.
    dropped: usize,
    archives: Vec<(String, analyzer::Analyzer, usize)>,
    archive_view: Option<usize>,
    /// When to look for lost links again.
    next_check: Instant,
    /// Frames drawn during the last second, after the first second.
    frames: VecDeque<Instant>,
    launched: Instant,
}

impl App {
    fn new(source: String) -> Self {
        Self {
            zoom: 1.,
            confirm_maintenance: true,
            source,
            presets: BTreeMap::new(),
            simulators: SimulatorManager::new(),
            adding: false,
            page: Page::Registers,
            devices: vec![],
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            manager: Default::default(),
            #[cfg(target_os = "linux")]
            link_change: None,
            #[cfg(target_os = "linux")]
            unconfirmed_stop: None,
            channels: vec![],
            focus: None,
            next_id: 0,
            status: "Disconnected".into(),
            waveform: Default::default(),
            reference: Default::default(),
            canopen: None,
            epoch: Instant::now(),
            history: Default::default(),
            dropped: 0,
            archives: Vec::new(),
            archive_view: None,
            next_check: Instant::now(),
            frames: VecDeque::new(),
            launched: Instant::now(),
        }
    }
    fn focused(&self) -> Option<&Channel> {
        let id = self.focus?;
        self.channels.iter().find(|c| c.id == id)
    }
    fn focused_mut(&mut self) -> Option<&mut Channel> {
        let id = self.focus?;
        self.channels.iter_mut().find(|c| c.id == id)
    }
    fn connected(&self) -> bool {
        self.focused().is_some_and(|c| c.connected)
    }
    /// The selected motor of the focused channel.
    fn target(&self) -> Option<Motor> {
        self.focused().filter(|c| c.connected)?.selected
    }
    fn source_index(&self) -> Option<u32> {
        let device = self.devices.iter().find(|d| d.name == self.source)?;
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
                            identity: device_manager::usb_identity(&i.name),
                            timing: device_manager::reported_timing(&i.name),
                            name: i.name,
                            index: i.index,
                            up: i.up,
                            label,
                        }
                    })
                    .collect();
                if !self.devices.iter().any(|d| {
                    d.name == self.source && d.up && selected_index.is_none_or(|old| old == d.index)
                }) {
                    self.source.clear();
                }
            }
            Err(e) => {
                self.status = format!("Device listing failed: {e}");
                self.devices.clear();
                self.source.clear();
            }
        }
        #[cfg(target_os = "windows")]
        match can::interfaces() {
            Ok(links) => {
                let selected_index = self.source_index();
                self.devices = links
                    .into_iter()
                    .map(|i| {
                        let label = if !i.up {
                            format!("{} (unavailable)", i.name)
                        } else if i.fd {
                            format!("{} · FD", i.name)
                        } else {
                            i.name.clone()
                        };
                        let rate = |v: Option<u64>| v.and_then(|v| u32::try_from(v).ok());
                        Device {
                            virtual_can: false,
                            driver: i.driver,
                            bitrate: rate(i.bitrate),
                            data_bitrate: rate(i.data_bitrate),
                            fd_supported: Some(i.fd),
                            identity: i.identity,
                            timing: i.timing,
                            probe_error: i.probe_error,
                            name: i.name,
                            index: i.index,
                            up: i.up,
                            label,
                        }
                    })
                    .collect();
                if !self.devices.iter().any(|d| {
                    d.name == self.source && d.up && selected_index.is_none_or(|old| old == d.index)
                }) {
                    self.source.clear();
                }
            }
            Err(e) => {
                self.status = format!("Device listing failed: {e}");
                self.devices.clear();
                self.source.clear();
            }
        }
    }
    fn can_connect(&mut self) -> bool {
        let named =
            !self.source.trim().is_empty() && !self.channels.iter().any(|c| c.name == self.source);
        #[cfg(target_os = "windows")]
        {
            if !named {
                return false;
            }
            let Some(device) = self.devices.iter().find(|d| d.name == self.source).cloned() else {
                return false;
            };
            device.up && self.manager.open_config(&device).is_some()
        }
        #[cfg(not(target_os = "windows"))]
        named
    }
    /// A connected channel on a running virtual link, where virtual motors
    /// can be started like powering a motor on a real bus.
    fn virtual_link(&self, c: &Channel) -> bool {
        c.connected
            && self
                .devices
                .iter()
                .any(|d| d.name == c.name && d.virtual_can && d.up)
    }
    /// Start the chosen preset on the link of a channel, replacing the
    /// preset this GUI started there before. The channel stays connected.
    fn start_motors(&mut self, id: u32) {
        let Some(c) = self.channels.iter_mut().find(|c| c.id == id) else {
            return;
        };
        let profile = *self
            .presets
            .entry(c.name.clone())
            .or_insert(Profile::Dm3520);
        c.status = match self.simulators.ensure(&c.name, profile) {
            Ok(()) => format!("Virtual motors running: {}", profile.label()),
            Err(err) => format!("Failed to start virtual motors on {}: {err}", c.name),
        };
    }
    /// Stop the virtual motors this GUI started on the link of a channel.
    fn stop_motors(&mut self, id: u32) {
        let Some(c) = self.channels.iter_mut().find(|c| c.id == id) else {
            return;
        };
        self.simulators.stop_link(&c.name);
        c.status = "Virtual motors stopped".into();
    }
    fn open_channel(&mut self, mut channel: Channel) {
        if let Some(panel) = self.canopen.take() {
            channel.canopen = panel.reconnected();
        }
        if channel.is_interface()
            && let Some(device) = self.devices.iter().find(|d| d.name == channel.name)
        {
            channel.bitrates = (device.bitrate, device.data_bitrate);
            channel.identity = device.identity.clone();
        }
        let id = channel.id;
        self.channels.push(channel);
        self.focus = Some(id);
        self.adding = false;
        self.status.clear();
    }
    fn connect(&mut self) {
        if !self.can_connect() {
            return;
        }
        let name = self.source.clone();
        #[cfg(target_os = "windows")]
        let (link, selected_bitrates) = {
            let Some(device) = self.devices.iter().find(|d| d.name == name).cloned() else {
                return;
            };
            let Some(config) = self.manager.open_config(&device) else {
                return;
            };
            let rates = self.manager.effective_bitrates(&device);
            (
                Link::Interface {
                    name: name.clone(),
                    index: Some(device.index),
                    config,
                },
                rates,
            )
        };
        #[cfg(not(target_os = "windows"))]
        let link = Link::Interface {
            name: name.clone(),
            index: self.source_index(),
        };
        if self.channels.is_empty() {
            self.start_session();
        }
        let id = self.next_id;
        self.next_id += 1;
        let channel = Channel::open(id, name, link, self.epoch);
        self.open_channel(channel);
        #[cfg(target_os = "windows")]
        if let Some(c) = self.channels.iter_mut().find(|c| c.id == id) {
            c.bitrates = selected_bitrates;
        }
    }
    /// Keep the traffic of the previous session apart from the new one.
    fn start_session(&mut self) {
        let names: Vec<_> = self.history.channels().map(str::to_owned).collect();
        if !names.is_empty() {
            let history = std::mem::take(&mut self.history);
            self.archives
                .push((names.join(", "), history, std::mem::take(&mut self.dropped)));
        }
        self.dropped = 0;
        self.epoch = Instant::now();
    }
    /// End a connection. A removed channel is forgotten; one that is kept
    /// shows why it ended.
    fn close(&mut self, id: u32, message: &str, remove: bool) {
        let Some(i) = self.channels.iter().position(|c| c.id == id) else {
            return;
        };
        let status = self.channels[i].close(message, &mut self.history);
        if self.focus == Some(id) {
            self.page = Page::Traffic;
        }
        if !remove {
            return;
        }
        let channel = self.channels.remove(i);
        self.dropped += channel.dropped();
        let (visible, rpm) = (self.waveform.visible, self.waveform.rpm);
        self.waveform = channel.waveform;
        (self.waveform.visible, self.waveform.rpm) = (visible, rpm);
        self.canopen = Some(channel.canopen);
        self.status = if self.channels.is_empty() {
            status
        } else {
            format!("{}: {status}", channel.name)
        };
        if self.focus == Some(id) {
            self.focus = self.channels.first().map(|c| c.id);
        }
    }
    /// The link of a channel ended with an error. Interfaces are reopened
    /// when they return.
    fn lost(&mut self, id: u32, reason: &str) {
        let was_connected = self.channels.iter().any(|c| c.id == id && c.connected);
        self.close(id, &format!("Disconnected: {reason}"), false);
        if let Some(c) = self.channels.iter_mut().find(|c| c.id == id)
            && c.is_interface()
        {
            // 開けなかったリンクは、一度消えるか止まってから戻るのを待つ。
            c.waiting = Some(Waiting {
                present: !was_connected,
            });
            self.next_check = Instant::now();
        }
    }
    /// Reopen the channels whose links have returned.
    fn watch_links(&mut self) {
        let now = Instant::now();
        if now < self.next_check || self.channels.iter().all(|c| c.waiting.is_none()) {
            return;
        }
        self.next_check = now + Duration::from_secs(1);
        self.refresh_devices();
        let epoch = self.epoch;
        for c in &mut self.channels {
            let Some(waiting) = &mut c.waiting else {
                continue;
            };
            let found = returned(&self.devices, &c.name, c.identity.as_deref());
            let was_present = std::mem::replace(&mut waiting.present, found.is_some());
            if let Some(index) = found.filter(|_| !was_present) {
                #[cfg(target_os = "linux")]
                if let Some(device) = self.devices.iter().find(|d| d.index == index) {
                    c.bitrates = (device.bitrate, device.data_bitrate);
                }
                c.reopen(index, epoch);
            }
        }
    }
    fn poll(&mut self) {
        self.simulators.reap_exited();
        let mut ended = vec![];
        for c in &mut self.channels {
            match c.poll(&mut self.history) {
                Polled::Closed(reason) => ended.push((c.id, reason)),
                Polled::Found if self.focus == Some(c.id) && self.page != Page::Drive => {
                    self.page = Page::Registers;
                }
                Polled::Found | Polled::Idle => {}
            }
        }
        for (id, reason) in ended {
            self.lost(id, &reason);
        }
    }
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

/// What the operator asked of one channel row.
enum RowAction {
    Focus,
    Disconnect,
    InspectFailures,
    StartMotors,
    StopMotors,
}

/// The accessible name of a control, with the channel when several are open.
fn on_channel(response: &egui::Response, text: &str, channel: &str, many: bool) {
    if many {
        appearance::name(response, &format!("{text} {channel}"));
    }
}

fn channel_row(ui: &mut egui::Ui, c: &mut Channel, focused: bool, many: bool) -> Option<RowAction> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        let rate = c.bitrates.0.map(|r| format!(" · {} kbps", r / 1000));
        let label = format!("{}{}", c.name, rate.unwrap_or_default());
        let icon = if c.worker.is_some() {
            icon::PLUGS_CONNECTED
        } else {
            icon::PLUGS
        };
        if many {
            if appearance::choice(ui, focused, icon, &label).clicked() {
                action = Some(RowAction::Focus);
            }
        } else {
            ui.strong(format!("{icon} {label}"));
        }
        if c.connected {
            let discover = appearance::button(ui, !c.busy, icon::MAGNIFYING_GLASS, "Discover");
            on_channel(&discover, "Discover", &c.name, many);
            if discover.clicked() {
                c.submit(Command::Discover);
            }
        }
        let disconnect = appearance::button(ui, true, icon::PLUG, "Disconnect");
        on_channel(&disconnect, "Disconnect", &c.name, many);
        if disconnect.clicked() {
            action = Some(RowAction::Disconnect);
        }
    });
    ui.horizontal_wrapped(|ui| {
        if c.waiting.is_some() {
            ui.label(format!(
                "{} Reconnects when {} returns",
                icon::HOURGLASS,
                c.name
            ));
        }
        if !c.status.is_empty() {
            appearance::status(ui, &c.status);
        }
        if c.batch_active
            && appearance::button(ui, true, icon::X, "Cancel after current register").clicked()
        {
            c.cancel("Cancelling after current register");
        }
        if c.connected
            && c.status.contains(" batch:")
            && let Some(panel) = c.selected.and_then(|m| c.panels.get_mut(&m))
            && panel.has_failures()
            && ui.button("Inspect failed registers").clicked()
        {
            panel.inspect_failures();
            action = Some(RowAction::InspectFailures);
        }
    });
    action
}

/// Preset and power of the virtual motors on a connected virtual link.
fn virtual_motor_row(
    ui: &mut egui::Ui,
    link: &str,
    chosen: &mut Profile,
    running: Option<Profile>,
    many: bool,
) -> Option<RowAction> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        ui.label("Virtual motors:");
        for (profile, label) in Profile::ALL {
            ui.radio_value(chosen, profile, label);
        }
    });
    ui.horizontal_wrapped(|ui| {
        let start = appearance::button(
            ui,
            running != Some(*chosen),
            icon::POWER,
            "Start virtual motors",
        );
        on_channel(&start, "Start virtual motors", link, many);
        if start.clicked() {
            action = Some(RowAction::StartMotors);
        }
        let stop = appearance::button(ui, running.is_some(), icon::PROHIBIT, "Stop virtual motors");
        on_channel(&stop, "Stop virtual motors", link, many);
        if stop.clicked() {
            action = Some(RowAction::StopMotors);
        }
    });
    action
}

fn link_rates(ui: &mut egui::Ui, c: &mut Channel) {
    let Some(now) = c.elapsed() else {
        return;
    };
    let rates = c.meter.rates(now, c.bitrates);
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

/// Rates and counts of one channel. What is not known yet is left out.
fn channel_statistics(ui: &mut egui::Ui, c: &mut Channel) {
    ui.strong(&c.name);
    link_rates(ui, c);
    let Some([sent, failed, received]) = c.counts() else {
        ui.label("No counts yet")
            .on_hover_text("Counting starts when the link opens");
        return;
    };
    let text = format!("TX {sent} · failed {failed} · RX {received}");
    let response = ui
        .label(text)
        .on_hover_text("Frames sent, not sent and received since the last reset");
    let spoken = format!("{sent} frames sent, {failed} failed and {received} received");
    appearance::name(&response, &spoken);
}

impl App {
    /// Frames drawn per second. None during the first second.
    fn frame_rate(&mut self) -> Option<usize> {
        let now = Instant::now();
        self.frames.push_back(now);
        while self
            .frames
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1))
        {
            self.frames.pop_front();
        }
        (now.duration_since(self.launched) >= Duration::from_secs(1)).then_some(self.frames.len())
    }
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let fps = self.frame_rate();
        ui.horizontal_wrapped(|ui| {
            for c in &mut self.channels {
                ui.push_id(c.id, |ui| channel_statistics(ui, c));
                ui.separator();
            }
            if let Some(fps) = fps {
                let response = ui
                    .label(format!("{fps} FPS"))
                    .on_hover_text("Screen updates during the last second");
                appearance::name(&response, &format!("{fps} screen updates per second"));
            }
            let counted = self.channels.iter().any(|c| c.counts().is_some());
            let reset = appearance::icon_button(
                ui,
                counted,
                icon::ARROW_COUNTER_CLOCKWISE,
                "Reset frame counts",
            );
            if reset.clicked() {
                self.channels.iter_mut().for_each(Channel::reset_counts);
            }
        });
    }
    fn connection_controls(&mut self, ui: &mut egui::Ui) {
        let many = self.channels.len() > 1;
        let mut actions = vec![];
        let virtual_links: Vec<_> = self.channels.iter().map(|c| self.virtual_link(c)).collect();
        for (c, virtual_link) in self.channels.iter_mut().zip(virtual_links) {
            let focused = self.focus == Some(c.id);
            ui.push_id(c.id, |ui| {
                if let Some(action) = channel_row(ui, c, focused, many) {
                    actions.push((c.id, action));
                }
                if !virtual_link {
                    return;
                }
                let running = self.simulators.running_profile(&c.name);
                let chosen = self
                    .presets
                    .entry(c.name.clone())
                    .or_insert(running.unwrap_or(Profile::Dm3520));
                if let Some(action) = virtual_motor_row(ui, &c.name, chosen, running, many) {
                    actions.push((c.id, action));
                }
            });
        }
        for (id, action) in actions {
            match action {
                RowAction::Focus => self.focus = Some(id),
                RowAction::Disconnect => self.close(id, "Disconnected by operator", true),
                RowAction::InspectFailures => {
                    self.focus = Some(id);
                    self.page = Page::Registers;
                }
                RowAction::StartMotors => self.start_motors(id),
                RowAction::StopMotors => self.stop_motors(id),
            }
        }
        if self.channels.is_empty() || self.adding {
            ui.horizontal_wrapped(|ui| self.choose_source(ui));
            #[cfg(target_os = "windows")]
            if let Some(device) = self
                .devices
                .iter()
                .find(|d| d.name == self.source && d.up)
                .cloned()
            {
                self.manager.show_connection_settings(ui, &device);
            }
        }
        ui.horizontal_wrapped(|ui| {
            if !self.channels.is_empty()
                && !self.adding
                && appearance::icon_button(ui, true, icon::PLUS, "Add channel").clicked()
            {
                self.adding = true;
                self.refresh_devices();
            }
            if !self.status.is_empty() {
                appearance::status(ui, &self.status);
            }
        });
    }
    fn choose_source(&mut self, ui: &mut egui::Ui) {
        for d in &self.devices {
            let open = self.channels.iter().any(|c| c.name == d.name);
            ui.add_enabled_ui(d.up && !open, |ui| {
                let selected = self.source == d.name;
                let mut response = appearance::choice(ui, selected, icon::USB, &d.label);
                if let Some(identity) = &d.identity {
                    response = response.on_hover_text(identity);
                }
                #[cfg(target_os = "windows")]
                if let Some(err) = &d.probe_error {
                    response = response.on_disabled_hover_text(err);
                }
                if response.clicked() {
                    self.source = d.name.clone();
                }
            });
        }
        if appearance::icon_button(ui, true, icon::ARROWS_CLOCKWISE, "Refresh devices").clicked() {
            self.refresh_devices();
        }
        let ready = self.can_connect();
        let connect = appearance::button(ui, ready, icon::PLUGS_CONNECTED, "Connect");
        #[cfg(target_os = "windows")]
        let connect = connect
            .on_disabled_hover_text("Select an available gs_usb adapter and valid bit timing");
        if connect.clicked() {
            self.connect();
        }
        if self.adding && appearance::icon_button(ui, true, icon::X, "Close link chooser").clicked()
        {
            self.adding = false;
        }
    }
    fn select_target(&mut self, ui: &mut egui::Ui) {
        let many = self.channels.len() > 1;
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for c in self.channels.iter().filter(|c| c.connected) {
                let idle = !c.busy && !c.streaming;
                for candidate in &c.candidates {
                    let m = candidate.motor;
                    let mut label = format!(
                        "ESC {:03X} · Master {:03X}",
                        m.esc.as_raw(),
                        m.master.as_raw()
                    );
                    if many {
                        label = format!("{} · {label}", c.name);
                    }
                    let current = c.selected == Some(m);
                    if candidate.conflicting_rate {
                        ui.label(format!("{label} · conflicting replies"));
                        continue;
                    }
                    let shown = current && self.focus == Some(c.id);
                    let response = ui
                        .add_enabled_ui(idle || current, |ui| {
                            appearance::choice(ui, shown, icon::ENGINE, &label)
                        })
                        .inner;
                    if response.clicked() {
                        pick = Some((c.id, m));
                    }
                }
            }
            if let Some(motor) = self.target() {
                self.motor_state(ui, motor);
            }
        });
        if let Some((id, motor)) = pick {
            self.focus = Some(id);
            if let Some(c) = self.focused_mut()
                && c.selected != Some(motor)
            {
                c.selected = Some(motor);
                c.status.clear();
                c.read_unknown_target();
            }
        }
        if let Some(c) = self.focused()
            && let Some(detection) = c.selected.and_then(|m| c.protocols.get(&m))
        {
            protocol::show(ui, detection);
        }
    }
    fn motor_state(&mut self, ui: &mut egui::Ui, motor: Motor) {
        let Some(c) = self.focused_mut() else {
            return;
        };
        for (icon, label, action) in [
            (icon::POWER, "Enable", Action::Enable),
            (icon::PROHIBIT, "Disable", Action::Disable),
        ] {
            if appearance::button(ui, true, icon, label).clicked() {
                c.act(motor, action);
            }
        }
        if let Some((_, f)) = c.waveform.last(motor) {
            appearance::motor_state(ui, f.state);
            ui.label(format!(
                "{} MOS {} °C · winding {} °C",
                icon::THERMOMETER_SIMPLE,
                f.mos_celsius,
                f.winding_celsius
            ));
        }
        let low = |m: Motor| (m.master, m.esc.as_raw() & 15);
        if c.candidates
            .iter()
            .any(|other| other.motor != motor && low(other.motor) == low(motor))
        {
            ui.label("State hidden: another motor answers with the same IDs. Change MST_ID.");
        }
    }
    fn registers(&mut self, ui: &mut egui::Ui, motor: Motor) {
        let Some(c) = self.focused_mut() else {
            return;
        };
        let v0 = c.protocols.get(&motor).and_then(|d| match d.v0() {
            Some((dm_motor::Side::Normal(pair), _)) => Some(pair),
            _ => None,
        });
        let panel = c.panels.entry(motor).or_default();
        if let Some(command) = panel.show(ui, motor, v0, !c.busy) {
            c.submit(command);
        }
    }
    fn drive(&mut self, ui: &mut egui::Ui) {
        let target = self.target();
        let settings = (self.waveform.visible, self.waveform.rpm);
        let focus = self.focus;
        let channel = self.channels.iter_mut().find(|c| Some(c.id) == focus);
        let (Some(motor), Some(c)) = (target, channel) else {
            self.waveform.show(ui, None);
            return;
        };
        (c.waveform.visible, c.waveform.rpm) = settings;
        let mut outputs = vec![];
        let view = drive::View {
            panel: c.panels.get(&motor),
            rpm: c.waveform.rpm,
            idle: !c.busy,
            active: c.streaming,
        };
        let drive = c.drives.entry(motor).or_default();
        let controls = |ui: &mut egui::Ui| outputs = drive.show(ui, motor, view);
        if ui.available_width() >= 900. {
            ui.columns_const(|[left, right]| {
                controls(left);
                c.waveform.show(right, Some(motor));
            });
        } else {
            controls(ui);
            ui.separator();
            c.waveform.show(ui, Some(motor));
        }
        (self.waveform.visible, self.waveform.rpm) = (c.waveform.visible, c.waveform.rpm);
        for output in outputs {
            match output {
                drive::Output::Exchange(command) => c.submit(command),
                drive::Output::Transmit(request) => c.transmit(request),
            }
        }
    }
    fn reference_page(&mut self, ui: &mut egui::Ui) {
        let motor = self.target();
        let focus = self.focus;
        let channel = self.channels.iter().find(|c| Some(c.id) == focus);
        let panel = motor.and_then(|m| channel?.panels.get(&m));
        let reported = panel.and_then(registers::Panel::mode);
        let driven = match motor.and_then(|m| channel?.drives.get(&m)) {
            Some(drive) => drive.mode(reported),
            None => reported.unwrap_or(Mode::Mit),
        };
        let context = reference::Context { motor, panel };
        self.reference.show(ui, driven, context);
    }
    fn maintenance_page(&mut self, ui: &mut egui::Ui, motor: Motor) {
        let confirm = self.confirm_maintenance;
        let Some(c) = self.focused_mut() else {
            return;
        };
        let detection = c.protocols.get(&motor);
        let streaming = c.streaming;
        let busy = c.busy;
        let panel = c.maintenance.entry(motor).or_default();
        match panel.show(ui, detection, !busy, streaming, confirm) {
            Some(maintenance::Output::Start(task)) => c.start_maintenance(motor, task),
            Some(maintenance::Output::Cancel) => c.cancel("Cancelling"),
            None => {}
        }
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
            if state == "running" && self.channels.iter().all(|c| c.name != name) {
                self.source = name.to_owned();
                self.adding = !self.channels.is_empty();
            }
        }
    }
    /// Stop what the channel on this link transmits and the motors it
    /// drives.
    #[cfg(target_os = "linux")]
    fn stop_for(&mut self, action: device_manager::Action) {
        let Some(c) = self
            .channels
            .iter_mut()
            .find(|c| c.name == action.link() && c.worker.is_some())
        else {
            return;
        };
        let stopping = c.stop_all();
        self.link_change = Some(LinkChange {
            action,
            channel: c.id,
            stopping,
            since: c.elapsed().unwrap_or_default(),
            deadline: Instant::now() + Duration::from_millis(500),
        });
    }
    /// Disconnect and hand over the pending change once the motors stopped
    /// or failed to answer in time.
    #[cfg(target_os = "linux")]
    fn release_link(&mut self) -> Option<device_manager::Action> {
        let change = self.link_change.as_ref()?;
        let channel = self.channels.iter().find(|c| c.id == change.channel);
        let running: Vec<_> = channel.map_or_else(Vec::new, |c| {
            change
                .stopping
                .iter()
                .filter(|m| {
                    let answered = c.waveform.last(**m).is_some_and(|l| l.0 >= change.since);
                    !answered || c.enabled_since(**m, change.since)
                })
                .map(|m| format!("ESC {:03X}", m.esc.as_raw()))
                .chain(
                    c.canopen
                        .driven
                        .iter()
                        .map(|node| format!("CANopen {node}")),
                )
                .collect()
        });
        let open = channel.is_some_and(|c| c.worker.is_some());
        if !running.is_empty() && open && Instant::now() < change.deadline {
            return None;
        }
        let change = self.link_change.take()?;
        self.unconfirmed_stop = (!running.is_empty())
            .then(|| format!("{} did not confirm the stop", running.join(", ")));
        if channel.is_some() {
            self.close(change.channel, "Closed to change the link", true);
            self.page = Page::Devices;
        }
        Some(change.action)
    }
    #[cfg(target_os = "linux")]
    fn manage_devices(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("CAN links");
            if appearance::icon_button(ui, true, icon::ARROWS_CLOCKWISE, "Refresh CAN links")
                .clicked()
            {
                self.refresh_devices();
            }
        });
        let idle = self.link_change.is_none();
        let requested = ui
            .add_enabled_ui(idle, |ui| self.manager.show(ui, &self.devices))
            .inner;
        let Some(action) = requested else {
            return;
        };
        let channel = self.channels.iter().find(|c| c.name == action.link());
        match channel.map(|c| (c.id, c.worker.is_some())) {
            Some((_, true)) => self.stop_for(action),
            Some((id, false)) => {
                // 管理画面で変えたリンクには自動で再接続しない。
                self.close(id, "Closed to change the link", true);
                self.page = Page::Devices;
                self.manager.start(action, ui.ctx().clone());
            }
            None => self.manager.start(action, ui.ctx().clone()),
        }
    }
    #[cfg(target_os = "windows")]
    fn manage_devices(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("gs_usb adapters");
            if appearance::icon_button(ui, true, icon::ARROWS_CLOCKWISE, "Refresh gs_usb adapters")
                .clicked()
            {
                self.refresh_devices();
            }
        });
        self.manager.show(ui, &self.devices);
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
        ui.checkbox(
            &mut self.confirm_maintenance,
            "Require confirmation code before motor-moving maintenance",
        );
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
        let Some(c) = self.focused_mut() else {
            return;
        };
        let now = c.elapsed().unwrap_or_default();
        match c.canopen.show(ui, !c.busy, now) {
            Some(canopen::Output::Exchange(request)) => c.submit(Command::Canopen(request)),
            Some(canopen::Output::Transmit(frames)) => c.transmit(Transmit::Once(frames)),
            Some(canopen::Output::Status(status)) => c.status = status,
            None => {}
        }
    }
    fn queue_page(&mut self, ui: &mut egui::Ui) {
        let Some(c) = self.focused_mut() else {
            return;
        };
        if let Some(action) = c.queue.show(ui, c.queue_active, c.queue_paused) {
            c.transmit(Transmit::Queue(action));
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
            let (_, records, dropped) = &mut self.archives[i];
            records.show(ui, *dropped);
        } else {
            let dropped = self.dropped + self.channels.iter().map(Channel::dropped).sum::<usize>();
            self.history.show(ui, dropped);
        }
    }
}
impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.simulators.stop_all();
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let preferences = Preferences {
            zoom: self.zoom,
            visible_samples: self.waveform.visible,
            rpm: self.waveform.rpm,
            confirm_maintenance: self.confirm_maintenance,
        };
        eframe::set_value(storage, eframe::APP_KEY, &preferences);
    }
    // 折りたたみや絞り込みの状態は、次の診断に持ち越さない。
    fn persist_egui_memory(&self) -> bool {
        false
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        self.watch_links();
        #[cfg(target_os = "linux")]
        self.poll_manager(ui.ctx());
        self.zoom = ui.ctx().zoom_factor();
        if self.channels.iter().any(|c| c.worker.is_some()) {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        } else if self.channels.iter().any(|c| c.waiting.is_some()) {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let connected = self.connected();
        let targeted = self.target().is_some();
        let captured = !self.channels.is_empty() || self.history.channels().next().is_some();
        egui::Panel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ui, |ui| self.status_bar(ui));
        egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ScrollArea::vertical().id_salt("workspace").show(ui, |ui| {
                    self.connection_controls(ui);
                    if self
                        .channels
                        .iter()
                        .any(|c| c.connected && !c.candidates.is_empty())
                    {
                        self.select_target(ui);
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        for (page, icon, label, available) in [
                            (Page::Registers, icon::LIST_BULLETS, "Registers", targeted),
                            (Page::Drive, icon::WAVE_SINE, "Drive and waveforms", true),
                            (Page::Traffic, icon::ARROWS_DOWN_UP, "CAN traffic", captured),
                            (Page::Queue, icon::QUEUE, "Raw CAN queue", connected),
                            (Page::Maintenance, icon::WRENCH, "Maintenance", targeted),
                            (Page::Canopen, icon::TREE_STRUCTURE, "CANopen", connected),
                            (
                                Page::Devices,
                                icon::USB,
                                "Device manager",
                                cfg!(any(target_os = "linux", target_os = "windows")),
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
                    let target = self.target();
                    match self.page {
                        Page::Registers => {
                            if let Some(motor) = target {
                                self.registers(ui, motor);
                            }
                        }
                        Page::Drive => self.drive(ui),
                        Page::Traffic => self.traffic(ui),
                        #[cfg(any(target_os = "linux", target_os = "windows"))]
                        Page::Devices => self.manage_devices(ui),
                        Page::Reference => self.reference_page(ui),
                        Page::Display => self.display_options(ui),
                        Page::Canopen if self.connected() => self.canopen_page(ui),
                        Page::Maintenance => {
                            if let Some(motor) = target {
                                self.maintenance_page(ui, motor);
                            }
                        }
                        Page::Queue if self.connected() => self.queue_page(ui),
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
impl App {
    fn test_channel_name(&self) -> String {
        let taken = |name: &str| self.channels.iter().any(|c| c.name == name);
        (1..)
            .map(|n| match n {
                1 => "simulator".to_owned(),
                n => format!("simulator {n}"),
            })
            .find(|name| !taken(name))
            .unwrap()
    }
    /// Open an offline test channel backed by an in-memory `dm_motor_sim::Loopback`.
    fn connect_test(&mut self, profile: Profile) {
        if self.channels.is_empty() {
            self.start_session();
        }
        let id = self.next_id;
        self.next_id += 1;
        let name = self.test_channel_name();
        let channel = Channel::open_channel(
            id,
            name,
            dm_motor_sim::Loopback::new(profile.build_bus()),
            true,
            self.epoch,
        );
        self.open_channel(channel);
    }
    /// The channel of a test that opens one.
    fn only(&self) -> &Channel {
        &self.channels[0]
    }
    fn only_mut(&mut self) -> &mut Channel {
        &mut self.channels[0]
    }
    fn close_only(&mut self, message: &str) {
        self.close(self.channels[0].id, message, true);
    }
}

#[cfg(test)]
#[test]
fn invalid_preferences_fall_back_to_display_defaults() {
    for zoom in [f32::NAN, f32::INFINITY, 0., -1., 10.] {
        let saved = Preferences {
            zoom,
            visible_samples: 7,
            rpm: false,
            confirm_maintenance: true,
        };
        assert_eq!(saved.validated(), Preferences::default());
    }
    let chosen = Preferences {
        zoom: 2.,
        visible_samples: 4096,
        rpm: true,
        confirm_maintenance: false,
    };
    assert_eq!(chosen.validated(), chosen);
    let mut app = App::new(String::new());
    app.zoom = 2.;
    app.waveform.visible = 500;
    app.connect_test(Profile::Dm3520);
    assert_eq!((app.zoom, app.waveform.visible), (2., 500));
    let c = app.only();
    assert!(!c.streaming && !c.queue_active && c.selected.is_none());
}

#[cfg(test)]
#[test]
fn normal_launch_waits_for_an_interface() {
    let mut app = App::new(String::new());
    app.connect();
    assert!(app.channels.is_empty());
}

#[cfg(all(test, target_os = "linux"))]
fn test_device(name: &str, index: u32, virtual_can: bool, up: bool) -> Device {
    Device {
        name: name.into(),
        index,
        up,
        label: name.into(),
        virtual_can,
        driver: None,
        bitrate: None,
        data_bitrate: None,
        fd_supported: None,
        attached_slcan: false,
        identity: None,
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        timing: None,
        #[cfg(target_os = "windows")]
        probe_error: None,
    }
}

#[cfg(all(test, target_os = "linux"))]
fn ready_script(vcan: &str, _: Profile) -> std::io::Result<std::process::Child> {
    use std::process::{Command as Process, Stdio};
    Process::new("sh")
        .args(["-c", &format!("echo 'Ready on {vcan}'; exec sleep 30")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// Virtual motors are offered only on a connected virtual link, and
/// starting, switching, failing and stopping them keep the channel open.
#[cfg(all(test, target_os = "linux"))]
#[test]
fn virtual_motors_start_and_stop_on_a_connected_vcan_without_disconnecting() {
    let profiles: Vec<_> = Profile::ALL.iter().map(|(p, _)| *p).collect();
    assert_eq!(
        profiles,
        [
            Profile::Dm3520,
            Profile::Shared,
            Profile::Distinct,
            Profile::V0,
            Profile::Canopen,
        ]
    );

    let mut app = App::new(String::new());
    app.devices = vec![
        test_device("simulator", 1, false, true),
        test_device("vcan0", 2, true, true),
    ];
    app.connect_test(Profile::Dm3520);
    wait(&mut app, |app| app.only().connected);
    assert!(
        !app.virtual_link(app.only()),
        "a physical link has no virtual motors"
    );

    let mut app = App::new(String::new());
    app.devices = vec![test_device("simulator", 2, true, true)];
    app.connect_test(Profile::Dm3520);
    assert!(!app.virtual_link(app.only()), "not connected yet");
    wait(&mut app, |app| app.only().connected);
    assert!(app.virtual_link(app.only()));
    let id = app.only().id;

    app.simulators = SimulatorManager::with_spawner(Duration::from_secs(1), |_, _| {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing binary",
        ))
    });
    app.start_motors(id);
    let status = &app.only().status;
    assert!(
        status.starts_with("Failed to start virtual motors on simulator")
            && status.contains("missing binary"),
        "{status}"
    );
    assert!(app.only().connected && app.simulators.running_profile("simulator").is_none());

    app.simulators = SimulatorManager::with_spawner(Duration::from_secs(2), ready_script);
    app.presets.insert("simulator".into(), Profile::Distinct);
    app.start_motors(id);
    assert_eq!(
        app.simulators.running_profile("simulator"),
        Some(Profile::Distinct)
    );
    assert_eq!(
        app.only().status,
        "Virtual motors running: Two motors, separate master IDs"
    );
    let first = app.simulators.pid("simulator").unwrap();
    app.start_motors(id);
    assert_eq!(
        app.simulators.pid("simulator"),
        Some(first),
        "same preset reused"
    );

    app.presets.insert("simulator".into(), Profile::Dm3520);
    app.start_motors(id);
    assert_ne!(app.simulators.pid("simulator"), Some(first));
    assert_eq!(
        app.simulators.running_profile("simulator"),
        Some(Profile::Dm3520)
    );
    assert!(app.only().connected && app.only().id == id);

    app.stop_motors(id);
    assert!(app.simulators.running_profile("simulator").is_none());
    assert_eq!(app.only().status, "Virtual motors stopped");
    assert!(app.only().connected && app.channels.len() == 1);
}

#[cfg(test)]
fn wait(app: &mut App, done: impl Fn(&App) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done(app) {
        let status = app
            .channels
            .iter()
            .map(|c| c.status.as_str())
            .collect::<Vec<_>>();
        assert!(Instant::now() < end, "{} {status:?}", app.status);
        app.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// Connect the chosen source and discover on the new channel.
#[cfg(all(test, target_os = "linux"))]
fn discover(app: &mut App) -> u32 {
    app.connect();
    discover_focused(app)
}
#[cfg(test)]
fn discover_test(app: &mut App, profile: Profile) -> u32 {
    app.connect_test(profile);
    discover_focused(app)
}
#[cfg(test)]
fn discover_focused(app: &mut App) -> u32 {
    let id = app.focus.unwrap();
    let channel = |app: &App| app.channels.iter().position(|c| c.id == id).unwrap();
    wait(app, |app| app.channels[channel(app)].connected);
    let i = channel(app);
    app.channels[i].submit(Command::Discover);
    wait(app, |app| !app.channels[channel(app)].busy);
    id
}

#[cfg(test)]
#[test]
fn reconnect_keeps_received_frames_and_never_restores_transmission() {
    let mut app = App::new(String::new());
    discover_test(&mut app, Profile::Shared);
    assert_eq!(app.only().candidates.len(), 2);
    app.close_only("Disconnected by operator");
    assert!(app.status.contains("motor state unknown"));
    assert!(app.history.latest_received().is_some());
    app.connect_test(Profile::Shared);
    assert!(!app.only().streaming && !app.only().queue_active);
    assert_eq!(app.archives.len(), 1);
    let (channel, archive, _) = &app.archives[0];
    assert_eq!(channel, "simulator");
    assert!(archive.latest_received().is_some());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("previous.csv");
    archive.export(&file).unwrap();
    let csv = std::fs::read_to_string(file).unwrap();
    assert!(csv.contains("worker_elapsed_ns") && csv.contains("simulator,RX local"));
    assert!(app.history.latest_received().is_none());
}

#[cfg(test)]
#[test]
fn discovery_reads_the_target_and_an_id_change_keeps_it_selected() {
    let mut app = App::new(String::new());
    discover_test(&mut app, Profile::Dm3520);
    let before = app.target().unwrap();
    assert!(app.only().panels[&before].limits().is_some());
    let write = dm_motor::RegisterWrite::parse(8, "5").unwrap();
    app.only_mut().submit(Command::Write(before, vec![write]));
    wait(&mut app, |app| !app.only().busy);
    let after = app.target().unwrap();
    assert_eq!(after.esc.as_raw(), 5, "{}", app.only().status);
    let c = app.only();
    assert!(c.panels.contains_key(&after) && !c.panels.contains_key(&before));
    assert_eq!(c.candidates[0].motor, after);
}

/// Two simulated links with the same motor IDs: each channel keeps its own
/// motors, and the end of one leaves the schedule of the other running.
#[cfg(test)]
#[test]
fn channels_keep_their_motors_and_survive_the_loss_of_another() {
    let mut app = App::new(String::new());
    let a = discover_test(&mut app, Profile::Dm3520);
    let b = discover_test(&mut app, Profile::Dm3520);
    assert_eq!(app.channels.len(), 2);
    let names: Vec<_> = app.channels.iter().map(|c| c.name.clone()).collect();
    assert_eq!(names, ["simulator", "simulator 2"]);
    let index = |app: &App, id| app.channels.iter().position(|c| c.id == id).unwrap();
    let motor = app.channels[0].selected.unwrap();
    assert_eq!(app.channels[1].selected, Some(motor));
    assert_eq!(app.focus, Some(b));

    let c = &mut app.channels[1];
    let limits = c.panels[&motor].limits().unwrap();
    let setpoint = match c.panels[&motor].mode() {
        Some(Mode::Mit) => dm_motor::Setpoint::Mit {
            position: 0.,
            velocity: 1.,
            kp: 0.,
            kd: 1.,
            torque: 0.,
        },
        _ => dm_motor::Setpoint::Velocity { velocity: 1. },
    };
    c.act(motor, Action::Enable);
    c.transmit(Transmit::Periodic(Some(worker::Schedule {
        frame: motor.command(setpoint, limits).unwrap(),
        interval: Duration::from_millis(5),
        count: None,
    })));
    wait(&mut app, |app| app.channels[index(app, b)].streaming);
    wait(&mut app, |app| {
        app.channels[index(app, b)].enabled_since(motor, Duration::ZERO)
    });
    assert!(!app.channels[index(&app, a)].enabled_since(motor, Duration::ZERO));

    let i = index(&app, a);
    app.channels[i].worker.as_mut().unwrap().shutdown();
    app.lost(a, "CAN interface disconnected or down");
    let c = &app.channels[index(&app, a)];
    assert!(c.worker.is_none() && c.candidates.is_empty());
    assert!(c.status.starts_with("Disconnected: CAN interface"));
    assert!(c.waiting.is_none(), "a simulator does not return");

    let i = index(&app, b);
    let since = app.channels[i].elapsed().unwrap();
    wait(&mut app, |app| {
        app.channels[i]
            .waveform
            .last(motor)
            .is_some_and(|(t, _)| t > since)
    });
    let c = &app.channels[i];
    assert!(c.streaming && c.connected);
    let mut channels: Vec<_> = app.history.channels().collect();
    channels.sort();
    assert_eq!(channels, ["simulator", "simulator 2"]);
}

#[cfg(test)]
#[test]
fn counts_are_unknown_until_the_link_opens_and_a_reset_keeps_the_history() {
    let mut app = App::new(String::new());
    app.connect_test(Profile::Dm3520);
    assert_eq!(app.only().counts(), None);
    wait(&mut app, |app| app.only().connected);
    assert_eq!(app.only().counts(), Some([0; 3]));
    let frame = can::Frame::classic(can::StandardId::new(0x7ff).unwrap(), &[1]).unwrap();
    app.only().transmit(Transmit::Once(vec![frame; 3]));
    wait(&mut app, |app| app.only().counts() == Some([3, 0, 0]));
    let records = app.history.len();
    app.only_mut().reset_counts();
    assert_eq!(app.only().counts(), Some([0; 3]));
    assert_eq!(app.history.len(), records);
    app.close_only("Disconnected by operator");
    app.connect_test(Profile::Dm3520);
    assert_eq!(app.only().counts(), None);
}

#[cfg(test)]
#[test]
fn a_lost_link_is_reopened_only_when_it_returns() {
    let device = |up, identity: Option<&str>| Device {
        name: "can0".into(),
        index: 7,
        up,
        label: String::new(),
        virtual_can: false,
        driver: None,
        bitrate: None,
        data_bitrate: None,
        fd_supported: None,
        #[cfg(target_os = "linux")]
        attached_slcan: false,
        identity: identity.map(str::to_owned),
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        timing: None,
        #[cfg(target_os = "windows")]
        probe_error: None,
    };
    let usb = Some("1d50:606f serial A");
    assert_eq!(returned(&[device(true, usb)], "can0", usb), Some(7));
    assert_eq!(returned(&[device(false, usb)], "can0", usb), None);
    assert_eq!(
        returned(&[device(true, Some("1d50:606f serial B"))], "can0", usb),
        None
    );
    assert_eq!(returned(&[device(true, None)], "can0", None), Some(7));
    assert_eq!(returned(&[device(true, usb)], "can1", usb), None);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn a_link_change_stops_the_motor_before_disconnecting() {
    let mut app = App::new(String::new());
    discover_test(&mut app, Profile::Dm3520);
    let motor = app.target().unwrap();
    app.only_mut().act(motor, Action::Enable);
    wait(&mut app, |app| {
        app.only().enabled_since(motor, Duration::ZERO)
    });
    let action = device_manager::Action::Down {
        name: "simulator".into(),
    };
    app.stop_for(action.clone());
    assert!(app.only().worker.is_some());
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
    assert!(app.channels.is_empty());
    assert_eq!(app.unconfirmed_stop, None);
    assert_eq!(app.waveform.last(motor).unwrap().1.state, 0);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn a_motor_that_stays_silent_is_reported_after_the_deadline() {
    let mut app = App::new(String::new());
    discover_test(&mut app, Profile::Dm3520);
    let silent = Motor {
        esc: can::StandardId::new(0x55).unwrap(),
        ..app.target().unwrap()
    };
    app.only_mut().candidates[0].motor = silent;
    app.only_mut().act(silent, Action::Enable);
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
    let mut app = App::new(name.clone());
    app.refresh_devices();
    discover(&mut app);
    assert!(app.only().candidates.is_empty());
    assert!(app.only().status.contains("No replies"));
    app.close_only("Reconnecting");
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
    let found = app.only().candidates.len();
    peer.kill().unwrap();
    peer.wait().unwrap();
    assert_eq!(found, 2);
    assert_eq!(app.archives.len(), 1);
}

/// The link goes down and up again: the channel is reopened, and nothing
/// that was sent before returns.
#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "requires root and a dedicated UP vcan link in the guest"]
fn a_vcan_that_returns_is_reopened_without_transmission() {
    use std::process::Command as Process;
    let name = std::env::var("DM_VCAN_B").unwrap();
    let ip = |state: &str| {
        let status = Process::new("ip")
            .args(["link", "set", &name, state])
            .status();
        assert!(status.unwrap().success());
    };
    let mut app = App::new(name.clone());
    app.refresh_devices();
    app.connect();
    wait(&mut app, |app| app.only().connected);
    let frame = can::Frame::classic(can::StandardId::new(0x42).unwrap(), &[1]).unwrap();
    app.only()
        .transmit(Transmit::Periodic(Some(worker::Schedule {
            frame,
            interval: Duration::from_millis(10),
            count: None,
        })));
    wait(&mut app, |app| app.only().streaming);
    ip("down");
    wait(&mut app, |app| app.only().waiting.is_some());
    assert!(!app.only().streaming);
    ip("up");
    let end = Instant::now() + Duration::from_secs(10);
    while !app.only().connected {
        assert!(Instant::now() < end, "{}", app.only().status);
        app.watch_links();
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let c = app.only();
    assert!(!c.streaming && !c.queue_active && c.candidates.is_empty());
    std::thread::sleep(Duration::from_millis(100));
    app.poll();
    let sent = app.only().worker.as_ref().unwrap().counters.snapshot()[0];
    assert_eq!(sent, 0, "the new connection sent frames on its own");
}

/// Virtual motors started on a connected vcan are found by Discover, keep
/// their state across Disconnect/Reconnect, switch presets and stop while the
/// channel stays connected, and on exit the GUI stops only its own child
/// while an external peer keeps answering.
#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "requires two dedicated UP vcan links and dm-tool on PATH"]
fn gui_virtual_motors_over_vcan_persist_switch_and_keep_external_peer() {
    use std::process::{Command as Process, Stdio};
    let vcan_a = std::env::var("DM_VCAN_A").unwrap();
    let vcan_b = std::env::var("DM_VCAN_B").unwrap();

    // Start an external simulator on vcan_b before GUI touches anything.
    let mut external = Process::new("dm-tool")
        .args(["simulate", &vcan_b, "shared"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(external.stdout.take().unwrap()),
        &mut ready,
    )
    .unwrap();
    assert_eq!(ready.trim(), format!("Ready on {vcan_b}"));

    let dm_tool_bin = std::path::PathBuf::from("dm-tool");
    {
        let mut app = App::new(vcan_a.clone());
        app.simulators = SimulatorManager::with_binary(dm_tool_bin);
        app.refresh_devices();

        // Connect first, then power the virtual motors on and discover them.
        app.connect();
        wait(&mut app, |app| app.only().connected);
        let id = app.only().id;
        assert!(app.virtual_link(app.only()));
        app.presets.insert(vcan_a.clone(), Profile::Distinct);
        app.start_motors(id);
        let pid_distinct = app.simulators.pid(&vcan_a).unwrap();
        app.only_mut().submit(Command::Discover);
        wait(&mut app, |app| !app.only().busy);
        assert_eq!(app.only().candidates.len(), 2);
        let motor = app.target().unwrap();
        wait(&mut app, |app| {
            !app.only().busy && app.only().panels.contains_key(&motor)
        });

        // Write a register value and drive briefly, then Disconnect.
        let write = dm_motor::RegisterWrite::parse(24, "2000").unwrap();
        app.only_mut().submit(Command::Write(motor, vec![write]));
        wait(&mut app, |app| !app.only().busy);
        app.only_mut().act(motor, Action::Enable);
        wait(&mut app, |app| {
            app.only().enabled_since(motor, Duration::ZERO)
        });
        app.only_mut().act(motor, Action::Disable);
        app.close_only("Disconnected by operator");

        // Reconnect: the motors kept running and the written value persists.
        discover(&mut app);
        assert_eq!(app.simulators.pid(&vcan_a), Some(pid_distinct));
        let motor = app.target().unwrap();
        wait(&mut app, |app| {
            !app.only().busy && app.only().panels.contains_key(&motor)
        });
        let read_ibw = Process::new("dm-tool")
            .args(["read", &vcan_a, "01", "02", "18"])
            .output()
            .unwrap();
        assert!(read_ibw.status.success());
        assert_eq!(read_ibw.stdout, b"I_BW 2000 (0000FA44)\n");

        // Switch preset while connected: the old child stops, the channel stays.
        let id = app.only().id;
        app.presets.insert(vcan_a.clone(), Profile::Dm3520);
        app.start_motors(id);
        let pid_dm3520 = app.simulators.pid(&vcan_a).unwrap();
        assert_ne!(pid_dm3520, pid_distinct);
        assert!(app.only().connected && app.only().id == id);
        app.only_mut().submit(Command::Discover);
        wait(&mut app, |app| !app.only().busy);
        assert_eq!(app.only().candidates.len(), 1);

        // Stop while connected: the motors stop answering, the channel stays.
        app.stop_motors(id);
        assert!(app.simulators.pid(&vcan_a).is_none());
        assert!(app.only().connected && app.only().id == id);
        let stopped = Process::new("dm-tool")
            .args(["read", &vcan_a, "01", "00", "0E"])
            .output()
            .unwrap();
        assert!(!stopped.status.success());
        app.start_motors(id);
        assert!(app.simulators.pid(&vcan_a).is_some());

        // Connect to the externally launched peer on vcan_b and discover without starting motors.
        app.source = vcan_b.clone();
        let b_id = discover(&mut app);
        let b_channel = app.channels.iter().find(|c| c.id == b_id).unwrap();
        assert_eq!(b_channel.candidates.len(), 2);
        assert!(app.simulators.pid(&vcan_b).is_none());
    }

    // After GUI exits (Drop), its vcan_a child is gone, while external vcan_b still answers.
    let dead_a = Process::new("dm-tool")
        .args(["read", &vcan_a, "01", "00", "0E"])
        .output()
        .unwrap();
    assert!(!dead_a.status.success());

    let alive_b = Process::new("dm-tool")
        .args(["read", &vcan_b, "01", "02", "0E"])
        .output()
        .unwrap();
    assert!(alive_b.status.success(), "{:?}", alive_b.stderr);
    assert_eq!(alive_b.stdout, b"sw_ver demo (64656D6F)\n");

    let _ = external.kill();
    let _ = external.wait();
}
