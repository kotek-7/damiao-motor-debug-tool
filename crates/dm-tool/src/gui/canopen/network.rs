use super::Output;
use crate::gui::appearance::{self, icon};
use can::{Frame, StandardId};
use dm_motor::canopen::{NmtCommand, NmtState, Node};
use eframe::egui;
use std::{collections::BTreeMap, time::Duration};

/// NMT states from heartbeats and boot-up messages, and the frames the
/// operator sends to the network.
pub(super) struct Network {
    nodes: BTreeMap<Node, (NmtState, Duration)>,
    all: bool,
    cob_id: String,
    dlc: u8,
    data: String,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            nodes: BTreeMap::new(),
            all: false,
            cob_id: String::new(),
            dlc: 8,
            data: String::new(),
        }
    }
}

fn command_icon(command: NmtCommand) -> &'static str {
    match command {
        NmtCommand::Start => icon::PLAY,
        NmtCommand::Stop => icon::STOP,
        NmtCommand::PreOperational => icon::PAUSE,
        NmtCommand::ResetNode => icon::POWER,
        NmtCommand::ResetCommunication => icon::ARROWS_CLOCKWISE,
    }
}

impl Network {
    pub fn observe(&mut self, node: Node, state: NmtState, at: Duration) {
        self.nodes.insert(node, (state, at));
    }

    /// The frame to send, or why it cannot be sent.
    fn frame(&self) -> Result<Frame, String> {
        let id = crate::hex_number(self.cob_id.trim())
            .and_then(StandardId::new)
            .ok_or("COB-ID is a hex number up to 7FF")?;
        let digits: String = self.data.split_whitespace().collect();
        let mut bytes = hex::decode(&digits).map_err(|_| "Data are hex bytes")?;
        let dlc = usize::from(self.dlc);
        if bytes.len() > dlc {
            return Err(format!("{} data bytes exceed DLC {dlc}", bytes.len()));
        }
        bytes.resize(dlc, 0);
        Frame::classic(id, &bytes).map_err(|e| e.to_string())
    }

    pub fn show(&mut self, ui: &mut egui::Ui, node: &mut u8, now: Duration) -> Option<Output> {
        let mut output = None;
        appearance::group(ui, |ui| {
            ui.strong("NMT states");
            if self.nodes.is_empty() {
                ui.label("No heartbeat or boot-up message yet");
            }
            egui::Grid::new("nmt states")
                .num_columns(3)
                .striped(true)
                .show(ui, |ui| {
                    for heading in ["Node", "State", "Last message"] {
                        ui.strong(heading);
                    }
                    ui.end_row();
                    for (id, (state, at)) in &self.nodes {
                        let selected = *node == id.id();
                        if ui.selectable_label(selected, id.id().to_string()).clicked() {
                            *node = id.id();
                        }
                        ui.label(state.to_string());
                        let age = now.saturating_sub(*at).as_secs_f32();
                        ui.label(format!("{age:.1} s ago"));
                        ui.end_row();
                    }
                });
            if let Some((_, (lowest, _))) = self.nodes.iter().min_by_key(|(_, (s, _))| *s) {
                ui.label(format!("Lowest state on the network: {lowest}"));
            }
        });
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("NMT command to");
                ui.selectable_value(&mut self.all, false, format!("Node {node}"));
                ui.selectable_value(&mut self.all, true, "All nodes");
            });
            ui.horizontal_wrapped(|ui| {
                for command in NmtCommand::ALL {
                    let symbol = command_icon(command);
                    if appearance::button(ui, true, symbol, command.name()).clicked() {
                        let target = if self.all { None } else { Node::new(*node) };
                        output = Some(Output::Transmit(vec![command.frame(target)]));
                    }
                }
            });
        });
        appearance::group(ui, |ui| {
            ui.strong("Frame");
            ui.horizontal_wrapped(|ui| {
                let label = ui.label("COB-ID");
                ui.add(egui::TextEdit::singleline(&mut self.cob_id).desired_width(60.))
                    .labelled_by(label.id);
                let label = ui.label("DLC");
                ui.add(egui::DragValue::new(&mut self.dlc).range(0..=8))
                    .labelled_by(label.id);
                let label = ui.label("Data");
                ui.add(egui::TextEdit::singleline(&mut self.data).desired_width(200.))
                    .labelled_by(label.id);
            });
            let frame = self.frame();
            if let Err(reason) = &frame
                && !self.cob_id.trim().is_empty()
            {
                ui.colored_label(appearance::ERROR, reason);
            }
            ui.horizontal(|ui| {
                let ready = frame.is_ok();
                if appearance::button(ui, ready, icon::PAPER_PLANE_TILT, "Send frame").clicked()
                    && let Ok(frame) = frame
                {
                    output = Some(Output::Transmit(vec![frame]));
                }
            });
        });
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_padded_to_its_dlc_and_longer_data_is_refused() {
        let mut network = Network {
            cob_id: "0x605".into(),
            dlc: 8,
            data: "40 00 10".into(),
            ..Default::default()
        };
        let frame = network.frame().unwrap();
        assert_eq!(frame.data(), [0x40, 0, 0x10, 0, 0, 0, 0, 0]);
        network.dlc = 2;
        assert_eq!(network.frame().unwrap_err(), "3 data bytes exceed DLC 2");
        network.cob_id = "800".into();
        assert!(network.frame().is_err());
    }
}
