use super::{
    appearance::{self, icon},
    parameters, save_new,
    worker::Command,
};
use dm_motor::v0::Pair;
use dm_motor::{BatchRow, Limits, Mode, Motor, REGISTERS, Register, RegisterWrite, RowResult};
use eframe::egui;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

const PARAM_VERSION: &str = "ParamVer";
/// The version DMTool writes for the legacy protocol.
const LEGACY_VERSION: &str = "37";
/// The commands the register table sends, shown so that the path is visible.
const LEGACY_PATH: &str = "0x7FF · 33 read · 55 write · AA save";
/// MST_ID, ESC_ID and can_br.
const IDENTITY: [u8; 3] = [7, 8, 35];

/// DMTool names some registers differently in its preset files.
fn preset_name(register: &Register) -> &'static str {
    match register.rid {
        10 => "cmode",
        16 => "POLE",
        33 => "IQ_cl",
        34 => "VL_cl",
        _ => register.name,
    }
}

/// The registers of one motor as last reported by itself.
#[derive(Default)]
pub(super) struct Panel {
    values: HashMap<u8, [u8; 4]>,
    failures: BTreeMap<u8, String>,
    edits: HashMap<u8, String>,
    refused_modes: Vec<Mode>,
    jump_requested: bool,
    include_identity: bool,
    path: String,
    preset_result: String,
    /// Parameters by key of a motor that answers V0.
    pub v0: parameters::Panel,
}

fn failure(register: &Register, reason: &str) -> String {
    format!("RID 0x{:02X} {} · {reason}", register.rid, register.name)
}

impl Panel {
    /// Returns a summary. Values already known survive a failed exchange.
    pub fn finish(&mut self, motor: Motor, rows: Vec<BatchRow>) -> String {
        let (mut complete, mut failed, mut skipped) = (0, 0, 0);
        for BatchRow { rid, result } in rows {
            let register = Register::find(rid).expect("rows come from the register table");
            let reason = match result {
                RowResult::Read(raw) => {
                    self.values.insert(rid, raw);
                    None
                }
                RowResult::Verified(raw) | RowResult::Acknowledged(raw) => {
                    self.values.insert(rid, raw);
                    self.edits.remove(&rid);
                    None
                }
                RowResult::InvalidFloat(raw) => {
                    Some(format!("Not a number · {}", hex::encode_upper(raw)))
                }
                RowResult::Refused {
                    requested,
                    answered,
                } => {
                    if rid == 10
                        && let Some(mode) = Mode::from_register(u32::from_le_bytes(requested))
                        && !self.refuses(mode)
                    {
                        self.refused_modes.push(mode);
                    }
                    Some(format!(
                        "Failed: motor answered {}, not {}",
                        register.text(answered),
                        register.text(requested)
                    ))
                }
                RowResult::Failed(reason) => Some(format!("Failed: {reason}")),
                RowResult::Skipped => {
                    skipped += 1;
                    continue;
                }
            };
            if let Some(reason) = reason {
                failed += 1;
                self.failures.insert(rid, reason);
            } else {
                complete += 1;
                self.failures.remove(&rid);
            }
        }
        format!(
            "ESC {:03X} batch: {complete} complete, {failed} failed, {skipped} skipped",
            motor.esc.as_raw()
        )
    }
    pub fn has_failures(&self) -> bool {
        !self.failures.is_empty()
    }
    pub fn inspect_failures(&mut self) {
        self.jump_requested = true;
    }
    fn float(&self, rid: u8) -> Option<f32> {
        self.values.get(&rid).map(|raw| f32::from_le_bytes(*raw))
    }
    pub fn mode(&self) -> Option<Mode> {
        Mode::from_register(u32::from_le_bytes(*self.values.get(&10)?))
    }
    /// The motor kept another mode when this one was requested.
    pub fn refuses(&self, mode: Mode) -> bool {
        self.refused_modes.contains(&mode)
    }
    /// A full-scale value the motor reported. Firmware without the
    /// register reads it as zero or NaN.
    pub fn full_scale(&self, rid: u8) -> Option<f32> {
        self.float(rid).filter(|v| v.is_finite() && *v > 0.)
    }
    pub fn limits(&self) -> Option<Limits> {
        Some(Limits::new(
            self.full_scale(21)?,
            self.full_scale(22)?,
            self.full_scale(23)?,
            self.float(39).unwrap_or(0.),
            self.float(40).unwrap_or(0.),
        ))
    }

    /// `v0` is the destination of a motor that answers V0 commands.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        motor: Motor,
        v0: Option<Pair>,
        enabled: bool,
    ) -> Option<Command> {
        let mut command = None;
        if let Some(pair) = v0 {
            appearance::group(ui, |ui| {
                if let Some(ops) = self.v0.show(ui, enabled) {
                    command = Some(Command::Parameters(motor, pair, ops));
                }
            });
            ui.add_space(8.);
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} Legacy registers", icon::LIST_BULLETS));
            ui.monospace(LEGACY_PATH);
        });
        let mut writes = vec![];
        let mut invalid = false;
        for register in REGISTERS.iter().filter(|r| r.writable) {
            let current = self.values.get(&register.rid);
            if let Some(text) = self.edits.get(&register.rid)
                && !text.trim().is_empty()
            {
                match RegisterWrite::parse(register.rid, text) {
                    Ok(w) if Some(&w.raw()) != current => writes.push(w),
                    Ok(_) => {}
                    Err(_) => invalid = true,
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            let read = "Read 39 registers";
            if appearance::button(ui, enabled, icon::DOWNLOAD_SIMPLE, read).clicked() {
                command = Some(Command::Read(motor));
            }
            let changes = format!("Write and verify {} changes", writes.len());
            let ready = enabled && !writes.is_empty() && !invalid;
            if appearance::button(ui, ready, icon::UPLOAD_SIMPLE, &changes).clicked() {
                command = Some(Command::Write(motor, writes));
            }
            if appearance::button(ui, enabled, icon::FLOPPY_DISK, "Save to motor")
                .on_hover_text("Keep all parameters after a power cycle. Disable the motor first.")
                .clicked()
            {
                command = Some(Command::Save(motor));
            }
        });
        for (rid, reason) in &self.failures {
            let register = Register::find(*rid).expect("rows come from the register table");
            let text = egui::RichText::new(failure(register, reason)).color(appearance::ERROR);
            let response =
                ui.add(egui::Label::new(text).sense(egui::Sense::focusable_noninteractive()));
            if std::mem::take(&mut self.jump_requested) {
                response.request_focus();
                response.scroll_to_me(Some(egui::Align::Center));
            }
        }
        self.presets(ui);
        if !self.values.is_empty() {
            self.table(ui, enabled);
        }
        command
    }

    fn table(&mut self, ui: &mut egui::Ui, enabled: bool) {
        let columns = ((ui.available_width() / 360.) as usize).clamp(1, 3);
        let rows = REGISTERS.len().div_ceil(columns);
        ui.columns(columns, |columns| {
            for (ui, registers) in columns.iter_mut().zip(REGISTERS.chunks(rows)) {
                self.rows(ui, registers, enabled);
            }
        });
    }

    fn rows(&mut self, ui: &mut egui::Ui, registers: &[Register], enabled: bool) {
        egui::Grid::new(("registers", registers[0].rid))
            .num_columns(4)
            .striped(true)
            .min_row_height(26.)
            .show(ui, |ui| {
                for heading in ["RID", "Register", "Current", "New value"] {
                    ui.strong(heading);
                }
                ui.end_row();
                for register in registers {
                    ui.monospace(format!("{:02X}", register.rid));
                    ui.label(register.name);
                    let current = self.values.get(&register.rid);
                    ui.label(current.map_or_else(|| "–".into(), |raw| register.text(*raw)));
                    if register.writable {
                        let text = self.edits.entry(register.rid).or_default();
                        let error = (!text.trim().is_empty())
                            .then(|| RegisterWrite::parse(register.rid, text).err())
                            .flatten();
                        ui.vertical(|ui| {
                            let mut edit = egui::TextEdit::singleline(text).desired_width(80.);
                            if error.is_some() {
                                edit = edit.text_color(appearance::ERROR);
                            }
                            let edit = ui.add_enabled(enabled, edit);
                            appearance::name(&edit, &format!("New {}", register.name));
                            if let Some(e) = error {
                                ui.colored_label(appearance::ERROR, e.to_string());
                            }
                        });
                    }
                    ui.end_row();
                }
            });
    }

    fn presets(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Preset file", |ui| {
            let label = ui.label("Preset path");
            ui.text_edit_singleline(&mut self.path)
                .labelled_by(label.id);
            ui.horizontal_wrapped(|ui| {
                let named = !self.path.trim().is_empty();
                let known = named && !self.values.is_empty();
                if appearance::button(ui, known, icon::EXPORT, "Save preset").clicked() {
                    self.preset_result = match self.export(Path::new(self.path.trim())) {
                        Ok(n) => format!("Saved {n} registers"),
                        Err(e) => format!("Save failed: {e}"),
                    };
                }
                let load = "Load preset into new values";
                if appearance::button(ui, named, icon::FOLDER_OPEN, load).clicked() {
                    self.preset_result = match self.import(Path::new(&self.path.trim().to_owned()))
                    {
                        Ok(n) => format!("Loaded {n} values. Write them to apply."),
                        Err(e) => format!("Load failed: {e}"),
                    };
                }
                ui.checkbox(&mut self.include_identity, "Load CAN IDs and bit rate");
            });
            if !self.preset_result.is_empty() {
                ui.label(&self.preset_result);
            }
        });
    }

    fn export(&self, path: &Path) -> std::io::Result<usize> {
        use std::io::Write;
        let rows: Vec<_> = REGISTERS
            .iter()
            .filter_map(|r| Some((r, self.values.get(&r.rid)?)))
            .collect();
        save_new(path, |out| {
            writeln!(out, "{PARAM_VERSION}: {LEGACY_VERSION}")?;
            for (register, raw) in &rows {
                writeln!(out, "{}: {}", preset_name(register), register.number(**raw))?;
            }
            Ok(())
        })?;
        Ok(rows.len())
    }

    /// Values out of range are loaded too and marked in the table.
    fn import(&mut self, path: &Path) -> Result<usize, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut loaded = vec![];
        for (name, value) in text.lines().filter_map(|line| line.split_once(':')) {
            let (name, value) = (name.trim(), value.trim());
            if name == PARAM_VERSION && value != LEGACY_VERSION {
                return Err(format!("parameter version {value} is not supported"));
            }
            let register = REGISTERS.iter().find(|r| preset_name(r) == name);
            if let Some(register) = register.filter(|r| r.writable && !value.is_empty())
                && (self.include_identity || !IDENTITY.contains(&register.rid))
            {
                loaded.push((register.rid, value.to_owned()));
            }
        }
        if loaded.is_empty() {
            return Err("no parameters in this file".into());
        }
        let n = loaded.len();
        self.edits.extend(loaded);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(rid: u8, raw: [u8; 4]) -> BatchRow {
        BatchRow {
            rid,
            result: RowResult::Read(raw),
        }
    }
    fn motor() -> Motor {
        Motor {
            esc: can::StandardId::new(17).unwrap(),
            master: can::StandardId::new(3).unwrap(),
        }
    }
    #[test]
    fn a_failed_exchange_keeps_known_values_and_recovers() {
        let mut p = Panel::default();
        p.finish(motor(), vec![read(24, 1000f32.to_le_bytes())]);
        let failed = BatchRow {
            rid: 24,
            result: RowResult::Failed("CAN I/O deadline expired".into()),
        };
        assert_eq!(
            p.finish(motor(), vec![failed]),
            "ESC 011 batch: 0 complete, 1 failed, 0 skipped"
        );
        assert!(p.has_failures());
        assert_eq!(p.float(24), Some(1000.));
        p.finish(motor(), vec![read(24, 1500f32.to_le_bytes())]);
        assert!(!p.has_failures());
        assert_eq!(p.float(24), Some(1500.));
    }
    #[test]
    fn mode_and_scaling_come_from_the_motor() {
        let mut p = Panel::default();
        assert!(p.mode().is_none() && p.limits().is_none());
        let rows = vec![
            read(10, 1u32.to_le_bytes()),
            read(21, 12.5f32.to_le_bytes()),
            read(22, 200f32.to_le_bytes()),
            read(23, 10f32.to_le_bytes()),
            read(39, [0; 4]),
        ];
        p.finish(motor(), rows);
        assert_eq!(p.mode(), Some(Mode::Mit));
        assert_eq!(p.limits(), Some(Limits::new(12.5, 200., 10., 500., 5.)));
    }
    #[test]
    fn presets_use_the_text_format_of_dmtool() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preset.txt");
        let mut p = Panel::default();
        p.finish(
            motor(),
            vec![
                read(5, (-2f32).to_le_bytes()),
                read(8, 1u32.to_le_bytes()),
                read(10, 1u32.to_le_bytes()),
                read(14, *b"6620"),
                read(16, 14u32.to_le_bytes()),
                read(33, 2500f32.to_le_bytes()),
            ],
        );
        assert_eq!(p.export(&path).unwrap(), 6);
        assert!(p.export(&path).is_err(), "an existing file was replaced");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "ParamVer: 37\nDEC: -2\nESC_ID: 1\ncmode: 1\nsw_ver: 808597046\nPOLE: 14\nIQ_cl: 2500\n"
        );
        let mut other = Panel::default();
        assert_eq!(other.import(&path), Ok(3));
        assert_eq!(other.edits[&33], "2500");
        assert!(!other.edits.contains_key(&8));
        other.include_identity = true;
        assert_eq!(other.import(&path), Ok(4));
        assert_eq!(other.edits[&8], "1");
    }
    #[test]
    fn presets_without_a_version_load_and_other_versions_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preset.txt");
        std::fs::write(&path, "UV_Value: 15\r\nKT_Value:\r\nOC_Value: 0.8\r\n").unwrap();
        let mut p = Panel::default();
        assert_eq!(p.import(&path), Ok(2));
        assert_eq!((&*p.edits[&0], &*p.edits[&3]), ("15", "0.8"));
        std::fs::write(&path, "ParamVer: 48\nUV_Value: 20\n").unwrap();
        assert!(p.import(&path).is_err());
        assert_eq!(p.edits[&0], "15");
    }
    #[test]
    fn a_refused_mode_is_remembered() {
        let mut p = Panel::default();
        let refused = BatchRow {
            rid: 10,
            result: RowResult::Refused {
                requested: 5u32.to_le_bytes(),
                answered: 4u32.to_le_bytes(),
            },
        };
        p.finish(motor(), vec![refused]);
        assert!(p.refuses(Mode::Csp) && !p.refuses(Mode::Pvt));
        assert_eq!(p.failures[&10], "Failed: motor answered 4, not 5");
    }
}
