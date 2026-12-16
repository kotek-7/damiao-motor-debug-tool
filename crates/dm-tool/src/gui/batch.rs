use super::worker::Command;
use dm_motor::{BatchRow, GainEdit, Motor, RowResult, register_name, register_text};
use eframe::egui;
#[derive(Default)]
pub(super) struct BatchPanel {
    rows: Vec<BatchRow>,
    latest_failed: bool,
    jump_requested: bool,
    edits: [String; 5],
    baseline: [Option<[u8; 4]>; 5],
}

fn failed(row: &BatchRow) -> bool {
    matches!(
        row.result,
        RowResult::Failed(_) | RowResult::InvalidFloat(_)
    )
}

fn row_text(row: &BatchRow) -> String {
    let value = match &row.result {
        RowResult::Read(raw) => format!(
            "{} [{}]",
            register_text(row.rid, *raw),
            super::super::hex(raw)
        ),
        RowResult::Verified { previous, value } => format!(
            "{} → {} verified",
            register_text(row.rid, *previous),
            register_text(row.rid, *value)
        ),
        RowResult::InvalidFloat(raw) => {
            format!("Non-finite value [{}]", super::super::hex(raw))
        }
        RowResult::Failed(reason) => format!("Failed: {reason}"),
        RowResult::Skipped => "Skipped".into(),
    };
    format!(
        "RID 0x{:02X} {}  {value}",
        row.rid,
        register_name(row.rid).unwrap()
    )
}

impl BatchPanel {
    /// 書込結果は一部の項目だけを含むため、読出済みの一覧に重ねる。
    pub fn finish(&mut self, m: Motor, rows: Vec<BatchRow>) -> String {
        let failures = rows.iter().filter(|row| failed(row)).count();
        let skipped = rows
            .iter()
            .filter(|row| row.result == RowResult::Skipped)
            .count();
        let complete = rows.len() - failures - skipped;
        self.latest_failed = failures > 0;
        for row in rows {
            self.replace(row);
        }
        format!(
            "ESC {:03X} batch: {complete} complete, {failures} failed, {skipped} skipped",
            m.esc.as_raw()
        )
    }

    /// 一括読出の後に単独で読み書きした値を一覧に反映する。
    pub fn update(&mut self, rid: u8, raw: [u8; 4]) {
        if self.rows.iter().any(|row| row.rid == rid) {
            self.replace(BatchRow {
                rid,
                result: RowResult::Read(raw),
            });
        }
    }

    fn replace(&mut self, row: BatchRow) {
        if (24..=28).contains(&row.rid) {
            let i = usize::from(row.rid - 24);
            self.baseline[i] = match &row.result {
                RowResult::Read(v) | RowResult::Verified { value: v, .. } => Some(*v),
                _ => None,
            };
            self.edits[i] = self.baseline[i]
                .map(|v| f32::from_le_bytes(v).to_string())
                .unwrap_or_default();
        }
        match self.rows.binary_search_by_key(&row.rid, |r| r.rid) {
            Ok(i) => self.rows[i] = row,
            Err(i) => self.rows.insert(i, row),
        }
    }

    pub fn latest_failed(&self) -> bool {
        self.latest_failed
    }

    pub fn inspect_failures(&mut self) {
        self.jump_requested = true;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, m: Motor, enabled: bool) -> Option<Command> {
        let mut command = None;
        egui::CollapsingHeader::new("Batch registers")
            .open(self.jump_requested.then_some(true))
            .show(ui, |ui| {
                if ui
                    .add_enabled(enabled, egui::Button::new("Read 39 registers"))
                    .clicked()
                {
                    command = Some(Command::ReadBatch(m));
                }
                for row in self.rows.iter().filter(|row| failed(row)) {
                    let text = egui::RichText::new(row_text(row)).color(super::appearance::ERROR);
                    let response = ui
                        .add(egui::Label::new(text).sense(egui::Sense::focusable_noninteractive()));
                    if std::mem::take(&mut self.jump_requested) {
                        response.request_focus();
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                }
                if self.baseline.iter().any(Option::is_some) {
                    ui.collapsing("Edit gains", |ui| {
                        ui.add_enabled_ui(enabled, |ui| {
                            let wide = ui.available_width() >= 430.;
                            if wide {
                                ui.horizontal(|ui| {
                                    for (heading, width) in
                                        [("Register", 100.), ("Current", 85.), ("New value", 100.)]
                                    {
                                        ui.add_sized([width, 24.], egui::Label::new(heading));
                                    }
                                });
                            }
                            let mut changes = vec![];
                            let mut valid = true;
                            for (i, original) in self.baseline.iter().enumerate() {
                                let rid = 24 + i as u8;
                                if let Some(raw) = original
                                    && GainEdit::new(rid, f32::from_le_bytes(*raw)).is_some()
                                {
                                    let name = register_name(rid).unwrap();
                                    let current = f32::from_le_bytes(*raw);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_sized([100., 24.], egui::Label::new(name));
                                        let value = if wide {
                                            current.to_string()
                                        } else {
                                            format!("Current {current}")
                                        };
                                        ui.add_sized([85., 24.], egui::Label::new(value));
                                        let edit = ui.add(
                                            egui::TextEdit::singleline(&mut self.edits[i])
                                                .desired_width(96.),
                                        );
                                        ui.ctx().accesskit_node_builder(edit.id, |node| {
                                            node.set_label(format!("New {name}"))
                                        });
                                    });
                                    match self.edits[i]
                                        .parse::<f32>()
                                        .ok()
                                        .and_then(|v| GainEdit::new(rid, v))
                                    {
                                        Some(v) if v.value().to_le_bytes() != *raw => {
                                            changes.push(v)
                                        }
                                        None => {
                                            valid = false;
                                            ui.label("Out of range or invalid number");
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            if ui
                                .add_enabled(
                                    valid && !changes.is_empty(),
                                    egui::Button::new(format!(
                                        "Write and verify {} changes",
                                        changes.len()
                                    )),
                                )
                                .clicked()
                            {
                                command = Some(Command::WriteBatch(m, changes));
                            }
                        });
                    });
                }
                for row in self.rows.iter().filter(|row| !failed(row)) {
                    ui.label(row_text(row));
                }
            });
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_results_keep_the_values_already_read() {
        let id = can::StandardId::new(1).unwrap();
        let motor = Motor {
            esc: id,
            master: id,
        };
        let value = |v: f32| v.to_le_bytes();
        let read = |rid, v| BatchRow {
            rid,
            result: RowResult::Read(value(v)),
        };
        let mut panel = BatchPanel::default();
        let status = panel.finish(
            motor,
            vec![
                read(21, 12.5),
                read(24, 1200.),
                read(25, 1.),
                BatchRow {
                    rid: 39,
                    result: RowResult::Failed("CAN I/O deadline expired".into()),
                },
            ],
        );
        assert_eq!(status, "ESC 001 batch: 3 complete, 1 failed, 0 skipped");
        assert!(panel.latest_failed());
        assert_eq!(panel.edits[0], "1200");

        panel.finish(
            motor,
            vec![BatchRow {
                rid: 25,
                result: RowResult::Verified {
                    previous: value(1.),
                    value: value(4.),
                },
            }],
        );
        assert!(!panel.latest_failed());
        assert_eq!(panel.rows.len(), 4);
        assert_eq!(panel.rows[0], read(21, 12.5));
        assert!(failed(&panel.rows[3]));
        assert_eq!(panel.baseline[1], Some(value(4.)));

        panel.update(24, value(1500.));
        panel.update(14, *b"test");
        assert_eq!(panel.rows[1], read(24, 1500.));
        assert_eq!(panel.edits[0], "1500");
        assert_eq!(panel.rows.len(), 4);
    }
}
