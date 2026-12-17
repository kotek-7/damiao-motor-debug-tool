use super::{appearance, save_new, worker::Command};
use dm_motor::{BatchRow, Limits, Mode, Motor, REGISTERS, Register, RegisterWrite, RowResult};
use eframe::egui;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

/// The registers of one motor as last reported by itself.
#[derive(Default)]
pub(super) struct Panel {
    values: HashMap<u8, [u8; 4]>,
    failures: BTreeMap<u8, String>,
    edits: HashMap<u8, String>,
    jump_requested: bool,
    path: String,
    preset_result: String,
}

fn failure(register: &Register, reason: &str) -> String {
    format!("RID 0x{:02X} {} · {reason}", register.rid, register.name)
}

impl Panel {
    /// Returns a summary. Values already known survive a failed exchange.
    pub fn finish(&mut self, motor: Motor, rows: Vec<BatchRow>) -> String {
        let (mut complete, mut failed, mut skipped) = (0, 0, 0);
        for BatchRow { rid, result } in rows {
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
    pub fn limits(&self) -> Option<Limits> {
        let full_scale = |rid| self.float(rid).filter(|v| v.is_finite() && *v > 0.);
        Some(Limits::new(
            full_scale(21)?,
            full_scale(22)?,
            full_scale(23)?,
            self.float(39).unwrap_or(0.),
            self.float(40).unwrap_or(0.),
        ))
    }

    pub fn show(&mut self, ui: &mut egui::Ui, motor: Motor, enabled: bool) -> Option<Command> {
        let mut command = None;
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
            if ui
                .add_enabled(enabled, egui::Button::new("Read 39 registers"))
                .clicked()
            {
                command = Some(Command::Read(motor));
            }
            let changes = format!("Write and verify {} changes", writes.len());
            if ui
                .add_enabled(
                    enabled && !writes.is_empty() && !invalid,
                    egui::Button::new(changes),
                )
                .clicked()
            {
                command = Some(Command::Write(motor, writes));
            }
            if ui
                .add_enabled(enabled, egui::Button::new("Save to motor"))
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
        egui::Grid::new("registers")
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                for heading in ["RID", "Register", "Current", "New value"] {
                    ui.strong(heading);
                }
                ui.end_row();
                for register in &REGISTERS {
                    ui.monospace(format!("{:02X}", register.rid));
                    ui.label(register.name);
                    let current = self.values.get(&register.rid);
                    ui.label(current.map_or_else(|| "–".into(), |raw| register.text(*raw)));
                    if register.writable {
                        let text = self.edits.entry(register.rid).or_default();
                        ui.horizontal(|ui| {
                            let edit = ui.add_enabled(
                                enabled,
                                egui::TextEdit::singleline(text).desired_width(96.),
                            );
                            ui.ctx().accesskit_node_builder(edit.id, |node| {
                                node.set_label(format!("New {}", register.name));
                            });
                            if !text.trim().is_empty()
                                && let Err(e) = RegisterWrite::parse(register.rid, text)
                            {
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
                if ui
                    .add_enabled(
                        named && !self.values.is_empty(),
                        egui::Button::new("Save preset"),
                    )
                    .clicked()
                {
                    self.preset_result = match self.export(Path::new(self.path.trim())) {
                        Ok(n) => format!("Saved {n} registers"),
                        Err(e) => format!("Save failed: {e}"),
                    };
                }
                if ui
                    .add_enabled(named, egui::Button::new("Load preset into new values"))
                    .clicked()
                {
                    self.preset_result = match self.import(Path::new(&self.path.trim().to_owned()))
                    {
                        Ok(n) => format!("Loaded {n} values. Write them to apply."),
                        Err(e) => format!("Load failed: {e}"),
                    };
                }
            });
            if !self.preset_result.is_empty() {
                ui.label(&self.preset_result);
            }
        });
    }

    /// IDs and the bit rate belong to one motor on one bus, not to a preset.
    fn export(&self, path: &Path) -> std::io::Result<usize> {
        let rows: Vec<_> = REGISTERS
            .iter()
            .filter(|r| r.writable && !matches!(r.rid, 7 | 8 | 35))
            .filter_map(|r| Some((r, self.values.get(&r.rid)?)))
            .collect();
        save_new(path, |out| {
            let mut file = csv::Writer::from_writer(out);
            file.write_record(["rid", "name", "value"])?;
            for (register, raw) in &rows {
                file.serialize((register.rid, register.name, register.text(**raw)))?;
            }
            file.flush()
        })?;
        Ok(rows.len())
    }

    /// All rows must be valid before any of them replaces an edit.
    fn import(&mut self, path: &Path) -> Result<usize, String> {
        let mut file = csv::Reader::from_path(path).map_err(|e| e.to_string())?;
        let mut loaded = vec![];
        for row in file.deserialize::<(u8, String, String)>() {
            let (rid, name, value) = row.map_err(|e| e.to_string())?;
            if value.trim().is_empty() {
                continue;
            }
            RegisterWrite::parse(rid, &value).map_err(|e| format!("{name}: {e}"))?;
            loaded.push((rid, value));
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
    fn preset_round_trip_excludes_bus_identity_and_rejects_bad_files_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preset.csv");
        let mut p = Panel::default();
        p.finish(
            motor(),
            vec![
                read(8, 1u32.to_le_bytes()),
                read(20, 19.2f32.to_le_bytes()),
                read(24, 1000f32.to_le_bytes()),
                read(5, (-2f32).to_le_bytes()),
            ],
        );
        assert_eq!(p.export(&path).unwrap(), 2);
        assert!(p.export(&path).is_err(), "an existing file was replaced");
        let mut other = Panel::default();
        assert_eq!(other.import(&path), Ok(2));
        assert_eq!(other.edits[&5], "-2");
        assert_eq!(other.edits[&24], "1000");
        std::fs::write(&path, "rid,name,value\n25,KP_ASR,2\n24,I_BW,1\n").unwrap();
        let mut bad = Panel::default();
        assert!(bad.import(&path).is_err());
        assert!(bad.edits.is_empty());
    }
}
