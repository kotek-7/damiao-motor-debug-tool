use super::{
    Device,
    appearance::{self, icon},
};
use crate::device_manager::{self, Action, SLCAN_RATES};
use eframe::egui;
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, TryRecvError},
};

const RATES: [u32; 5] = [125_000, 250_000, 500_000, 800_000, 1_000_000];
const DATA_RATES: [u32; 4] = [1_000_000, 2_000_000, 4_000_000, 5_000_000];

struct Job {
    action: Action,
    result: Receiver<Result<(), String>>,
}

/// Bit rates chosen for one link. None keeps Classic CAN.
#[derive(Clone, Copy)]
struct Rates {
    nominal: u32,
    data: Option<u32>,
}

pub(super) struct Manager {
    job: Option<Job>,
    rates: HashMap<String, Rates>,
    vcan: String,
    port: String,
    slcan: String,
    slcan_rate: u32,
}
impl Default for Manager {
    fn default() -> Self {
        Self {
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

fn name_edit(ui: &mut egui::Ui, label: &str, value: &mut String) {
    let label = ui.label(label);
    ui.add(egui::TextEdit::singleline(value).desired_width(120.))
        .labelled_by(label.id);
}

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
            ui.heading("CAN links");
            ui.label("Links are shared with every program on this computer.");
            for device in devices {
                ui.push_id(&device.name, |ui| {
                    appearance::group(ui, |ui| self.link(ui, device, &mut action));
                });
            }
            ui.separator();
            ui.heading("Attach SLCAN adapter");
            let ports = device_manager::serial_ports();
            if ports.is_empty() {
                ui.label("No USB serial port");
            } else {
                if !ports.contains(&self.port) {
                    self.port = ports[0].clone();
                }
                ui.horizontal_wrapped(|ui| {
                    for port in &ports {
                        ui.radio_value(&mut self.port, port.clone(), port);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    name_edit(ui, "SLCAN link name", &mut self.slcan);
                    rate_box(ui, "Bit rate", "slcan", &mut self.slcan_rate, &SLCAN_RATES);
                    let named = !self.slcan.trim().is_empty();
                    if appearance::button(ui, named, icon::PLUGS_CONNECTED, "Attach").clicked() {
                        action = Some(Action::AttachSlcan {
                            port: self.port.clone(),
                            name: self.slcan.trim().into(),
                            bitrate: self.slcan_rate,
                        });
                    }
                });
            }
            ui.separator();
            ui.heading("Create virtual link");
            ui.horizontal_wrapped(|ui| {
                name_edit(ui, "Virtual link name", &mut self.vcan);
                let name = self.vcan.trim();
                let free = !name.is_empty() && devices.iter().all(|d| d.name != name);
                if appearance::button(ui, free, icon::PLUS, "Create").clicked() {
                    action = Some(Action::AddVcan { name: name.into() });
                }
            });
        });
        action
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
                ui.label("virtual");
            } else {
                ui.label(device.driver.as_deref().unwrap_or("unknown driver"));
                let rate = |rate: Option<u32>| rate.map_or("unknown bit rate".into(), rate_text);
                ui.label(rate(device.bitrate));
                if device.data_bitrate.is_some() {
                    ui.label(format!("FD data {}", rate(device.data_bitrate)));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut button = |ui: &mut egui::Ui, icon: &str, text: &str, request: Action| {
                let button = appearance::button(ui, true, icon, text);
                appearance::name(&button, &format!("{text} {}", device.name));
                if button.clicked() {
                    *action = Some(request);
                }
            };
            if device.up {
                button(ui, icon::STOP, "Stop", Action::Down { name: name() });
            }
            if device.attached_slcan {
                button(
                    ui,
                    icon::PLUG,
                    "Detach",
                    Action::DetachSlcan { name: name() },
                );
            } else if device.virtual_can {
                if !device.up {
                    let (bitrate, data_bitrate) = (None, None);
                    button(
                        ui,
                        icon::PLAY,
                        "Start",
                        Action::Up {
                            name: name(),
                            bitrate,
                            data_bitrate,
                        },
                    );
                }
                button(
                    ui,
                    icon::TRASH,
                    "Delete",
                    Action::DeleteVcan { name: name() },
                );
            } else {
                let rates = self.rates.entry(name()).or_insert(Rates {
                    nominal: device.bitrate.unwrap_or(1_000_000),
                    data: device.data_bitrate,
                });
                let text = if device.up { "Restart at" } else { "Start at" };
                button(
                    ui,
                    if device.up {
                        icon::ARROWS_CLOCKWISE
                    } else {
                        icon::PLAY
                    },
                    text,
                    Action::Up {
                        name: name(),
                        bitrate: Some(rates.nominal),
                        data_bitrate: rates.data,
                    },
                );
                rate_box(ui, "Bit rate", "nominal", &mut rates.nominal, &RATES);
                if device.fd_supported != Some(false) {
                    let mut fd = rates.data.is_some();
                    if ui.checkbox(&mut fd, "CAN FD data").changed() {
                        rates.data = fd.then_some(5_000_000);
                    }
                    if let Some(data) = &mut rates.data {
                        rate_box(ui, "Data bit rate", "data", data, &DATA_RATES);
                    }
                }
            }
        });
    }
}
