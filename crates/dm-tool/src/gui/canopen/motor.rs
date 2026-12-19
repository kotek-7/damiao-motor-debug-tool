//! DAMIAO motor commands over SDO as DMTool sends them (docs/protocol/can-protocol.md,
//! CANopen): a command code to 0x2002 sub 1, and a mode with five values to
//! sub 2–7.
use super::Request;
use crate::gui::{
    appearance::{self, icon},
    drive::mode_text,
};
use dm_motor::{
    Mode,
    canopen::{DataType, Dictionary, Node},
};
use eframe::egui;

const COMMAND: u16 = 0x2002;

/// The types DMTool writes. Without an EDS that declares them, the object
/// may mean something else on the node.
const LAYOUT: [(u8, DataType); 7] = [
    (1, DataType::Unsigned32),
    (2, DataType::Unsigned16),
    (3, DataType::Real32),
    (4, DataType::Real32),
    (5, DataType::Real32),
    (6, DataType::Real32),
    (7, DataType::Real32),
];

pub(super) fn supported(dictionary: Option<&Dictionary>) -> bool {
    dictionary.is_some_and(|d| {
        LAYOUT.iter().all(|(sub, data_type)| {
            d.entry(COMMAND, *sub)
                .is_some_and(|e| e.data_type == *data_type && e.access.writable())
        })
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Kp,
    Kd,
    Position,
    Velocity,
    /// Torque, or the current of PVT, in sub 7.
    Last,
}

/// Which of sub 3–7 a mode uses. The others are sent as zero.
fn fields(mode: Mode) -> &'static [Field] {
    use Field::*;
    match mode {
        Mode::Mit => &[Kp, Kd, Position, Velocity, Last],
        Mode::PositionVelocity | Mode::Csp => &[Position, Velocity],
        Mode::Velocity | Mode::Csv => &[Velocity],
        Mode::Pvt => &[Position, Velocity, Last],
        Mode::Cst => &[Last],
    }
}

fn field_name(field: Field, mode: Mode) -> &'static str {
    match field {
        Field::Kp => "Kp",
        Field::Kd => "Kd",
        Field::Position => "Position (rad)",
        Field::Velocity => "Velocity (rad/s)",
        Field::Last if mode == Mode::Pvt => "Current (A)",
        Field::Last => "Torque (N·m)",
    }
}

const ALL: [Field; 5] = [
    Field::Kp,
    Field::Kd,
    Field::Position,
    Field::Velocity,
    Field::Last,
];

pub(super) struct Form {
    mode: Mode,
    values: [f32; 5],
}

impl Default for Form {
    fn default() -> Self {
        Self {
            mode: Mode::Velocity,
            values: [0.; 5],
        }
    }
}

fn write(sub: u8, bytes: Vec<u8>) -> (u16, u8, Vec<u8>) {
    (COMMAND, sub, bytes)
}

impl Form {
    fn setpoint(&self) -> Vec<(u16, u8, Vec<u8>)> {
        let used = fields(self.mode);
        let mut writes = vec![write(2, (self.mode as u16).to_le_bytes().to_vec())];
        for (sub, (field, value)) in (3..).zip(ALL.iter().zip(self.values)) {
            let value = if used.contains(field) { value } else { 0. };
            writes.push(write(sub, value.to_le_bytes().to_vec()));
        }
        writes
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        node: Node,
        dictionary: Option<&Dictionary>,
        idle: bool,
    ) -> Option<Request> {
        if !supported(dictionary) {
            ui.label(format!(
                "{} Needs an EDS whose 0x2002 sub 1–7 are writable: UNSIGNED32, UNSIGNED16, then five REAL32",
                icon::INFO
            ));
            return None;
        }
        let mut request = None;
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (code, symbol, name) in [
                    (1u32, icon::POWER, "Enable"),
                    (2, icon::HAND_PALM, "Disable"),
                    (3, icon::CROSSHAIR, "Save zero position"),
                    (4, icon::BROOM, "Clear error"),
                ] {
                    if appearance::button(ui, idle, symbol, name).clicked() {
                        let bytes = code.to_le_bytes().to_vec();
                        request = Some(Request::Write(node, vec![write(1, bytes)]));
                    }
                }
            });
        });
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for mode in Mode::ALL {
                    ui.selectable_value(&mut self.mode, mode, mode_text(mode));
                }
            });
            egui::Grid::new("canopen setpoint")
                .num_columns(2)
                .show(ui, |ui| {
                    for (field, value) in ALL.iter().zip(&mut self.values) {
                        if !fields(self.mode).contains(field) {
                            continue;
                        }
                        let label = ui.label(field_name(*field, self.mode));
                        ui.add(egui::DragValue::new(value).speed(0.1))
                            .labelled_by(label.id);
                        ui.end_row();
                    }
                });
            ui.horizontal(|ui| {
                if appearance::button(ui, idle, icon::PAPER_PLANE_TILT, "Send setpoint").clicked() {
                    request = Some(Request::Write(node, self.setpoint()));
                }
            });
        });
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setpoint_writes_the_mode_and_zeroes_unused_values() {
        let form = Form {
            mode: Mode::Velocity,
            values: [1., 2., 3., 4., 5.],
        };
        let writes = form.setpoint();
        assert_eq!(writes[0], (0x2002, 2, vec![3, 0]));
        let floats: Vec<f32> = writes[1..]
            .iter()
            .map(|(_, _, b)| f32::from_le_bytes(b[..].try_into().unwrap()))
            .collect();
        assert_eq!(floats, [0., 0., 0., 4., 0.]);
        let subs: Vec<u8> = writes.iter().map(|w| w.1).collect();
        assert_eq!(subs, [2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn commands_need_a_dictionary_that_declares_them() {
        let bundled = Dictionary::parse(crate::canopen_node::EDS).unwrap();
        assert!(supported(Some(&bundled)));
        assert!(!supported(None));
        let read_only = crate::canopen_node::EDS.replace(
            "[2002sub1]\nParameterName=Command\nObjectType=0x7\nDataType=0x0007\nAccessType=rw",
            "[2002sub1]\nParameterName=Command\nObjectType=0x7\nDataType=0x0007\nAccessType=ro",
        );
        assert!(!supported(Some(&Dictionary::parse(&read_only).unwrap())));
    }
}
