use super::{
    Device,
    appearance::{self, icon},
};
#[cfg(target_os = "linux")]
use crate::device_manager::{self, Action, SLCAN_RATES};
use can::timing::{self, Limits, Timing};
use eframe::egui;
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::sync::mpsc::{self, Receiver, TryRecvError};

const RATES: [u32; 5] = [125_000, 250_000, 500_000, 800_000, 1_000_000];
const DATA_RATES: [u32; 4] = [1_000_000, 2_000_000, 4_000_000, 5_000_000];

#[cfg(target_os = "linux")]
struct Job {
    action: Action,
    result: Receiver<Result<(), String>>,
}

/// Bit rates chosen for one link. None keeps Classic CAN.
struct Rates {
    nominal: u32,
    data: Option<u32>,
    /// Apply the bit timing form instead of the bit rates.
    manual: bool,
    phases: [Phase; 2],
}

/// The bit timing form of one phase. The fields are recalculated from each
/// other when an edit is finished.
#[derive(Default)]
struct Phase {
    bitrate: String,
    sample_point: String,
    /// BRP, propagation segment, phase segment 1, phase segment 2, SJW.
    segments: [String; 5],
    result: Option<Result<Timing, String>>,
}

const SEGMENTS: [&str; 5] = [
    "Prescaler (BRP)",
    "Propagation segment",
    "Phase segment 1",
    "Phase segment 2",
    "SJW",
];

fn rate_value(rate: f64) -> String {
    if rate.fract() == 0. {
        format!("{rate:.0}")
    } else {
        format!("{rate:.1}")
    }
}

fn check_timing(timing: &Timing, limits: &Limits, clock: u32) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        timing.check(limits, clock)
    }
    #[cfg(not(target_os = "linux"))]
    {
        timing.check_hardware(limits, clock)
    }
}

impl Phase {
    fn show_timing(&mut self, timing: Timing, clock: u32) {
        self.bitrate = rate_value(timing.bitrate(clock));
        self.sample_point = format!("{:.1}", f64::from(timing.sample_point()) / 10.);
        self.segments = [
            timing.brp,
            timing.prop_seg,
            timing.phase_seg1,
            timing.phase_seg2,
            timing.sjw,
        ]
        .map(|n| n.to_string());
    }
    /// Start from the current timing, else from a bit rate.
    fn reset(&mut self, current: Option<Timing>, bitrate: u32, clock: u32, limits: &Limits) {
        match current {
            Some(timing) => {
                self.show_timing(timing, clock);
                self.result = Some(check_timing(&timing, limits, clock).map(|()| timing));
            }
            None => {
                self.bitrate = bitrate.to_string();
                let point = timing::default_sample_point(bitrate);
                self.sample_point = format!("{:.1}", f64::from(point) / 10.);
                self.calculate_segments(clock, limits);
            }
        }
    }
    fn calculate_segments(&mut self, clock: u32, limits: &Limits) {
        let bitrate = self.bitrate.trim().parse::<u32>().ok();
        let point = self.sample_point.trim().parse::<f64>().ok();
        let result = match (bitrate, point) {
            (Some(rate), Some(point)) => {
                timing::calculate(clock, rate, (point * 10.).round() as u32, limits)
            }
            _ => Err("enter the bit rate in bit/s and the sample point in %".into()),
        };
        if let Ok(timing) = result {
            let typed = (self.bitrate.clone(), self.sample_point.clone());
            self.show_timing(timing, clock);
            // 計算後も入力した速度とサンプル点を残し、実際の値は下に示す。
            (self.bitrate, self.sample_point) = typed;
        }
        self.result = Some(result);
    }
    fn calculate_bitrate(&mut self, clock: u32, limits: &Limits) {
        let values: Option<Vec<u32>> = self
            .segments
            .iter()
            .map(|v| v.trim().parse().ok())
            .collect();
        let Some(&[brp, prop_seg, phase_seg1, phase_seg2, sjw]) = values.as_deref() else {
            self.result = Some(Err("enter every segment as a whole number".into()));
            return;
        };
        let timing = Timing {
            brp,
            prop_seg,
            phase_seg1,
            phase_seg2,
            sjw,
        };
        let result = check_timing(&timing, limits, clock).map(|()| timing);
        if result.is_ok() {
            self.show_timing(timing, clock);
        }
        self.result = Some(result);
    }
    fn timing(&self) -> Option<Timing> {
        self.result.as_ref()?.as_ref().ok().copied()
    }
}

fn timing_text(timing: Timing, clock: u32) -> String {
    format!(
        "{} bit/s · {:.1} % · BRP {} · {}+{}+{} quanta · SJW {}",
        rate_value(timing.bitrate(clock)),
        f64::from(timing.sample_point()) / 10.,
        timing.brp,
        timing.prop_seg,
        timing.phase_seg1,
        timing.phase_seg2,
        timing.sjw
    )
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq)]
enum Driver {
    GsUsb,
    Slcan,
    Vcan,
}

#[cfg(target_os = "linux")]
pub(super) struct Manager {
    driver: Driver,
    job: Option<Job>,
    rates: HashMap<String, Rates>,
    vcan: String,
    port: String,
    slcan: String,
    slcan_rate: u32,
}
#[cfg(target_os = "linux")]
impl Default for Manager {
    fn default() -> Self {
        Self {
            driver: Driver::GsUsb,
            job: None,
            rates: HashMap::new(),
            vcan: "vcan0".into(),
            port: String::new(),
            slcan: "slcan0".into(),
            slcan_rate: 1_000_000,
        }
    }
}

fn rate_text(rate: u32) -> String {
    format!("{} kbps", rate / 1000)
}

fn rate_box(ui: &mut egui::Ui, label: &str, id: &str, value: &mut u32, rates: &[u32]) {
    let response = egui::ComboBox::from_id_salt(id)
        .selected_text(rate_text(*value))
        .show_ui(ui, |ui| {
            for rate in rates {
                ui.selectable_value(value, *rate, rate_text(*rate));
            }
        })
        .response
        .on_hover_text(label);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(format!("{label} {}", rate_text(*value)));
    });
}

#[cfg(target_os = "linux")]
fn name_edit(ui: &mut egui::Ui, label: &str, value: &mut String) {
    let label = ui.label(label);
    ui.add(egui::TextEdit::singleline(value).desired_width(120.))
        .labelled_by(label.id);
}

#[cfg(target_os = "linux")]
impl Manager {
    pub fn start(&mut self, action: Action, context: egui::Context) {
        let (tx, result) = mpsc::channel();
        let request = action.clone();
        std::thread::spawn(move || {
            let _ = tx.send(device_manager::request(&request));
            context.request_repaint();
        });
        self.job = Some(Job { action, result });
    }

    /// The action that has just ended. Its result says nothing about the
    /// link itself; list the links again.
    pub fn finished(&mut self) -> Option<(Action, Result<(), String>)> {
        let result = match self.job.as_ref()?.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("device manager stopped".into()),
        };
        self.job.take().map(|job| (job.action, result))
    }

    pub fn show(&mut self, ui: &mut egui::Ui, devices: &[Device]) -> Option<Action> {
        let mut action = None;
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Waiting for authorization and the operating system");
            });
        }
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            ui.label("Links are shared with every program on this computer.");
            if devices.is_empty() {
                ui.label("No CAN links");
            }
            for device in devices {
                ui.push_id(&device.name, |ui| {
                    appearance::group(ui, |ui| self.link(ui, device, &mut action));
                });
            }
            ui.separator();
            ui.heading("Drivers");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.driver, Driver::GsUsb, "gs_usb");
                ui.selectable_value(&mut self.driver, Driver::Slcan, "SLCAN");
                ui.selectable_value(&mut self.driver, Driver::Vcan, "vcan");
            });
            appearance::group(ui, |ui| match self.driver {
                Driver::GsUsb => {
                    let mut links = devices
                        .iter()
                        .filter(|d| d.driver.as_deref() == Some("gs_usb"))
                        .peekable();
                    if links.peek().is_none() {
                        ui.label(
                            "No gs_usb links found. Connect the adapter and refresh CAN links.",
                        );
                    } else {
                        for link in links {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(&link.name);
                                if let Some(identity) = &link.identity {
                                    ui.label(identity);
                                }
                            });
                        }
                    }
                    ui.label(
                        "Linux creates the link automatically. Set its bit rate in CAN links.",
                    );
                }
                Driver::Slcan => self.slcan_setup(ui, &mut action),
                Driver::Vcan => {
                    ui.horizontal_wrapped(|ui| {
                        name_edit(ui, "Virtual link name", &mut self.vcan);
                        let name = self.vcan.trim();
                        let free = !name.is_empty() && devices.iter().all(|d| d.name != name);
                        if appearance::button(ui, free, icon::PLUS, "Create").clicked() {
                            action = Some(Action::AddVcan { name: name.into() });
                        }
                    });
                }
            });
        });
        action
    }

    fn slcan_setup(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        let ports = device_manager::serial_ports();
        if ports.is_empty() {
            ui.label("No USB serial ports found. Connect an SLCAN adapter.");
        } else {
            if !ports.contains(&self.port) {
                self.port = ports[0].clone();
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Serial port");
                for port in &ports {
                    ui.radio_value(&mut self.port, port.clone(), port);
                }
            });
            ui.horizontal_wrapped(|ui| {
                name_edit(ui, "SLCAN link name", &mut self.slcan);
                rate_box(ui, "Bit rate", "slcan", &mut self.slcan_rate, &SLCAN_RATES);
                let named = !self.slcan.trim().is_empty();
                if appearance::button(ui, named, icon::PLUGS_CONNECTED, "Attach").clicked() {
                    *action = Some(Action::AttachSlcan {
                        port: self.port.clone(),
                        name: self.slcan.trim().into(),
                        bitrate: self.slcan_rate,
                    });
                }
            });
        }
    }

    fn link(&mut self, ui: &mut egui::Ui, device: &Device, action: &mut Option<Action>) {
        let name = || device.name.clone();
        ui.horizontal_wrapped(|ui| {
            ui.strong(&device.name);
            let (icon, state) = if device.up {
                (icon::CHECK_CIRCLE, "Running")
            } else {
                (icon::CIRCLE_DASHED, "Stopped")
            };
            ui.label(format!("{icon} {state}"));
            if device.virtual_can {
                ui.label("vcan");
            } else {
                ui.label(if device.attached_slcan {
                    "SLCAN"
                } else {
                    device.driver.as_deref().unwrap_or("unknown driver")
                });
                let rate = |rate: Option<u32>| rate.map_or("unknown bit rate".into(), rate_text);
                ui.label(rate(device.bitrate));
                if device.data_bitrate.is_some() {
                    ui.label(format!("FD data {}", rate(device.data_bitrate)));
                }
            }
        });
        let real = !device.virtual_can && !device.attached_slcan;
        ui.horizontal_wrapped(|ui| {
            let mut button =
                |ui: &mut egui::Ui, icon: &str, text: &str, request: Option<Action>| {
                    let button = appearance::button(ui, request.is_some(), icon, text)
                        .on_disabled_hover_text("Complete the bit timing below");
                    appearance::name(&button, &format!("{text} {}", device.name));
                    if button.clicked() {
                        *action = request;
                    }
                };
            if device.up {
                button(ui, icon::STOP, "Stop", Some(Action::Down { name: name() }));
            }
            if device.attached_slcan {
                let detach = Action::DetachSlcan { name: name() };
                button(ui, icon::PLUG, "Detach", Some(detach));
            } else if device.virtual_can {
                if !device.up {
                    let start = Action::Up {
                        name: name(),
                        bitrate: None,
                        data_bitrate: None,
                        timing: None,
                        data_timing: None,
                    };
                    button(ui, icon::PLAY, "Start", Some(start));
                }
                let delete = Action::DeleteVcan { name: name() };
                button(ui, icon::TRASH, "Delete", Some(delete));
            } else {
                let rates = self.rates.entry(name()).or_insert_with(|| Rates {
                    nominal: device.bitrate.unwrap_or(1_000_000),
                    data: device.data_bitrate,
                    manual: false,
                    phases: Default::default(),
                });
                let text = match (device.up, rates.manual) {
                    (true, false) => "Restart at",
                    (false, false) => "Start at",
                    (true, true) => "Restart with this timing",
                    (false, true) => "Start with this timing",
                };
                let icon = if device.up {
                    icon::ARROWS_CLOCKWISE
                } else {
                    icon::PLAY
                };
                button(ui, icon, text, rates.request(name()));
                if !rates.manual {
                    rate_box(ui, "Bit rate", "nominal", &mut rates.nominal, &RATES);
                }
                if device.fd_supported != Some(false) {
                    let mut fd = rates.data.is_some();
                    if ui.checkbox(&mut fd, "CAN FD data").changed() {
                        rates.data = fd.then_some(5_000_000);
                        rates.phases[1] = Phase::default();
                    }
                    if !rates.manual
                        && let Some(data) = &mut rates.data
                    {
                        rate_box(ui, "Data bit rate", "data", data, &DATA_RATES);
                    }
                }
            }
        });
        if real && let Some(rates) = self.rates.get_mut(&device.name) {
            timing_form(ui, device, rates);
        }
    }
}

#[cfg(target_os = "linux")]
impl Rates {
    fn request(&self, name: String) -> Option<Action> {
        if !self.manual {
            return Some(Action::Up {
                name,
                bitrate: Some(self.nominal),
                data_bitrate: self.data,
                timing: None,
                data_timing: None,
            });
        }
        let data_timing = match self.data {
            Some(_) => Some(self.phases[1].timing()?),
            None => None,
        };
        Some(Action::Up {
            name,
            bitrate: None,
            data_bitrate: None,
            timing: Some(self.phases[0].timing()?),
            data_timing,
        })
    }
}

#[cfg(target_os = "windows")]
impl Rates {
    fn open_config(&self) -> Option<can::gs_usb::OpenConfig> {
        if !self.manual {
            return Some(can::gs_usb::OpenConfig {
                bitrate: self.nominal,
                data_bitrate: self.data,
                timing: None,
                data_timing: None,
            });
        }
        let nominal = self.phases[0].timing()?;
        let data_timing = match self.data {
            Some(_) => Some(self.phases[1].timing()?),
            None => None,
        };
        Some(can::gs_usb::OpenConfig {
            bitrate: self.nominal,
            data_bitrate: None,
            timing: Some(nominal),
            data_timing,
        })
    }

    fn effective_bitrates(&self, clock: Option<u32>) -> (Option<u32>, Option<u32>) {
        if !self.manual {
            return (Some(self.nominal), self.data);
        }
        let rate = |t: Option<Timing>| clock.and_then(|c| t.map(|t| t.bitrate(c).round() as u32));
        (
            rate(self.phases[0].timing()).or(Some(self.nominal)),
            self.data.and_then(|_| rate(self.phases[1].timing())),
        )
    }
}

#[cfg(target_os = "windows")]
#[derive(Default)]
pub(super) struct Manager {
    rates: HashMap<String, Rates>,
}

#[cfg(target_os = "windows")]
impl Manager {
    fn rates_for(&mut self, device: &Device) -> &mut Rates {
        self.rates
            .entry(device.name.clone())
            .or_insert_with(|| Rates {
                nominal: device.bitrate.unwrap_or(1_000_000),
                data: device.data_bitrate,
                manual: false,
                phases: Default::default(),
            })
    }

    pub fn open_config(&mut self, device: &Device) -> Option<can::gs_usb::OpenConfig> {
        self.rates_for(device).open_config()
    }

    pub fn effective_bitrates(&mut self, device: &Device) -> (Option<u32>, Option<u32>) {
        let clock = device.timing.as_ref().and_then(|t| t.clock);
        self.rates_for(device).effective_bitrates(clock)
    }

    /// Bitrate, optional CAN FD data rate, and manual bit timing shown in the
    /// connection bar before opening a Windows `gs_usb` channel.
    pub fn show_connection_settings(&mut self, ui: &mut egui::Ui, device: &Device) {
        let rates = self.rates_for(device);
        ui.push_id(("win_open", &device.name), |ui| {
            ui.horizontal_wrapped(|ui| {
                if !rates.manual {
                    rate_box(ui, "Bit rate", "win_nominal", &mut rates.nominal, &RATES);
                }
                if device.fd_supported == Some(true) {
                    let mut fd = rates.data.is_some();
                    if ui.checkbox(&mut fd, "CAN FD data").changed() {
                        rates.data = fd.then_some(5_000_000);
                        rates.phases[1] = Phase::default();
                    }
                    if !rates.manual
                        && let Some(data) = &mut rates.data
                    {
                        rate_box(ui, "Data bit rate", "win_data", data, &DATA_RATES);
                    }
                } else {
                    rates.data = None;
                }
            });
            timing_form(ui, device, rates);
        });
    }

    /// Windows Device manager page: lists detected `gs_usb` channels, reported
    /// clocks and bit timing limits, and WinUSB driver guidance.
    pub fn show(&mut self, ui: &mut egui::Ui, devices: &[Device]) {
        ui.label(
            "Windows connects directly to gs_usb adapters (CANable / candleLight) via WinUSB. \
             Select the bit rate in the connection bar before pressing Connect.",
        );
        if devices.is_empty() {
            ui.label("No gs_usb adapters found. Connect an adapter and refresh.");
        }
        for device in devices {
            ui.push_id(&device.name, |ui| {
                appearance::group(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&device.name);
                        let (badge, state) = if device.up {
                            (icon::CHECK_CIRCLE, "Ready")
                        } else {
                            (icon::CIRCLE_DASHED, "Unavailable")
                        };
                        ui.label(format!("{badge} {state}"));
                        ui.label(device.driver.as_deref().unwrap_or("unknown driver"));
                        if device.fd_supported == Some(true) {
                            ui.label("CAN FD");
                        } else if device.up {
                            ui.label("Classic CAN");
                        }
                    });
                    if let Some(identity) = &device.identity {
                        ui.label(format!("USB: {identity}"));
                    }
                    if let Some(reported) = &device.timing {
                        if let Some(clock) = reported.clock {
                            ui.label(format!("Clock: {} MHz", f64::from(clock) / 1e6));
                        }
                        if let Some(limits) = &reported.limits {
                            ui.label(format!("Arbitration limits: {limits}"));
                        }
                        if let Some(limits) = &reported.data_limits {
                            ui.label(format!("Data limits: {limits}"));
                        }
                    }
                    if let Some(err) = &device.probe_error {
                        ui.colored_label(appearance::ERROR, err);
                    }
                });
            });
        }
        ui.separator();
        ui.label(
            "If an adapter appears as Unavailable, assign the WinUSB driver with Zadig \
             and close other tools using the adapter.",
        );
    }
}

/// Manual bit timing of both phases, checked against the driver's limits.
fn timing_form(ui: &mut egui::Ui, device: &Device, rates: &mut Rates) {
    egui::CollapsingHeader::new("Bit timing")
        .id_salt("timing")
        .show(ui, |ui| {
            let reported = device.timing.clone().unwrap_or_default();
            let (Some(clock), Some(limits)) = (reported.clock, reported.limits.clone()) else {
                ui.label(
                    "Not supported by the driver: it reports no clock or timing limits. \
                     Choose a bit rate above.",
                );
                rates.manual = false;
                return;
            };
            ui.label(format!(
                "Clock {} MHz, as reported by the driver",
                f64::from(clock) / 1e6
            ));
            ui.checkbox(
                &mut rates.manual,
                "Start with this timing instead of the bit rate",
            );
            let fd = rates.data.is_some();
            let phases: Vec<(&str, Limits, Option<Timing>, u32)> = [
                Some(("Arbitration", Some(limits), reported.current, rates.nominal)),
                fd.then(|| {
                    let rate = rates.data.unwrap_or(5_000_000);
                    (
                        "Data",
                        reported.data_limits.clone(),
                        reported.data_current,
                        rate,
                    )
                }),
            ]
            .into_iter()
            .flatten()
            .filter_map(|(name, limits, current, rate)| Some((name, limits?, current, rate)))
            .collect();
            if fd && phases.len() < 2 {
                ui.colored_label(
                    appearance::ERROR,
                    "Not supported by the driver: it reports no data phase timing limits",
                );
            }
            for (i, (_, limits, current, rate)) in phases.iter().enumerate() {
                if rates.phases[i].result.is_none() {
                    rates.phases[i].reset(*current, *rate, clock, limits);
                }
            }
            egui::Grid::new("timing_grid").show(ui, |ui| {
                ui.label("");
                for (name, ..) in &phases {
                    ui.strong(*name);
                }
                ui.end_row();
                let rows = ["Bit rate (bit/s)", "Sample point (%)"]
                    .into_iter()
                    .chain(SEGMENTS);
                for (row, label) in rows.enumerate() {
                    ui.label(label);
                    for (i, (name, limits, ..)) in phases.iter().enumerate() {
                        let phase = &mut rates.phases[i];
                        let field = match row {
                            0 => &mut phase.bitrate,
                            1 => &mut phase.sample_point,
                            n => &mut phase.segments[n - 2],
                        };
                        let response = ui.add(egui::TextEdit::singleline(field).desired_width(96.));
                        appearance::name(&response, &format!("{name} {label}"));
                        // Enter も確定してフォーカスを外すため、両方をここで拾う。
                        if response.lost_focus() {
                            if row < 2 {
                                phase.calculate_segments(clock, limits);
                            } else {
                                phase.calculate_bitrate(clock, limits);
                            }
                        }
                    }
                    ui.end_row();
                }
            });
            for (i, (name, limits, current, _)) in phases.iter().enumerate() {
                match &rates.phases[i].result {
                    Some(Ok(timing)) => {
                        ui.label(format!("{name}: {}", timing_text(*timing, clock)));
                    }
                    Some(Err(e)) => {
                        ui.colored_label(appearance::ERROR, format!("{name}: {e}"));
                    }
                    None => {}
                }
                ui.label(format!("{name} limits: {limits}"));
                let now = current.map_or("not reported".into(), |t| timing_text(t, clock));
                ui.label(format!("{name} now: {now}"));
            }
            if appearance::button(
                ui,
                true,
                icon::ARROW_COUNTER_CLOCKWISE,
                "Use current values",
            )
            .clicked()
            {
                for (i, (_, limits, current, rate)) in phases.iter().enumerate() {
                    rates.phases[i].reset(*current, *rate, clock, limits);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_recalculates_segments_and_bit_rate_from_each_other() {
        let limits = Limits {
            tseg1: 1..=16,
            tseg2: 1..=8,
            sjw_max: 4,
            brp: 1..=1024,
            brp_inc: 1,
        };
        let clock = 48_000_000;
        let mut phase = Phase::default();
        phase.reset(None, 1_000_000, clock, &limits);
        assert_eq!(phase.sample_point, "75.0");
        assert_eq!(phase.timing().unwrap().sample_point(), 750);
        phase.segments = ["6", "6", "7", "2", "1"].map(String::from);
        phase.calculate_bitrate(clock, &limits);
        assert_eq!(
            (phase.bitrate.as_str(), phase.sample_point.as_str()),
            ("500000", "87.5")
        );
        phase.segments[3] = "9".into();
        phase.calculate_bitrate(clock, &limits);
        assert!(phase.timing().is_none());
        assert_eq!(phase.bitrate, "500000");
        phase.bitrate = "250000".into();
        phase.calculate_segments(clock, &limits);
        assert_eq!(phase.timing().unwrap().brp, 12);
        #[cfg(target_os = "linux")]
        {
            let mut rates = Rates {
                nominal: 1_000_000,
                data: Some(5_000_000),
                manual: true,
                phases: [phase, Phase::default()],
            };
            assert_eq!(
                rates.request("can0".into()),
                None,
                "the data phase is missing"
            );
            rates.data = None;
            let Some(Action::Up {
                timing,
                data_timing,
                bitrate,
                ..
            }) = rates.request("can0".into())
            else {
                panic!()
            };
            assert_eq!(
                (timing.unwrap().brp, data_timing, bitrate),
                (12, None, None)
            );
        }
        #[cfg(target_os = "windows")]
        {
            let mut rates = Rates {
                nominal: 1_000_000,
                data: Some(5_000_000),
                manual: true,
                phases: [phase, Phase::default()],
            };
            assert_eq!(rates.open_config(), None, "the data phase is missing");
            rates.data = None;
            let cfg = rates.open_config().unwrap();
            assert_eq!(cfg.timing.unwrap().brp, 12);
            assert!(cfg.data_timing.is_none());
        }
    }
}
