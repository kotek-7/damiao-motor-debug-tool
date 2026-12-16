use super::worker::Command;
use dm_motor::{BatchRow, GainEdit, Motor, RowResult, register_name, register_text};
use eframe::egui;
#[derive(Default)]
pub(super) struct BatchPanel {
    rows: Vec<BatchRow>,
    failures_only: bool,
    jump_requested: bool,
    edits: [String; 5],
    baseline: [Option<[u8; 4]>; 5],
}
impl BatchPanel {
    pub fn finish(&mut self, m: Motor, rows: Vec<BatchRow>) -> String {
        let mut ok = 0;
        let mut failed = 0;
        for row in &rows {
            let raw = match &row.result {
                RowResult::Read(v) | RowResult::Verified { value: v, .. } => {
                    ok += 1;
                    Some(*v)
                }
                RowResult::Failed(_) | RowResult::InvalidFloat(_) => {
                    failed += 1;
                    None
                }
                RowResult::Skipped => None,
            };
            if (24..=28).contains(&row.rid) {
                let i = usize::from(row.rid - 24);
                self.baseline[i] = raw;
                self.edits[i] = raw
                    .map(|v| f32::from_le_bytes(v).to_string())
                    .unwrap_or_default();
            }
        }
        let skipped = rows.len() - ok - failed;
        self.failures_only = failed > 0;
        self.rows = rows;
        format!(
            "ESC {:03X} batch: {ok} complete, {failed} failed, {skipped} skipped",
            m.esc.as_raw()
        )
    }

    pub fn has_failures(&self) -> bool {
        self.rows
            .iter()
            .any(|r| matches!(r.result, RowResult::Failed(_) | RowResult::InvalidFloat(_)))
    }

    pub fn inspect_failures(&mut self) {
        self.failures_only = true;
        self.jump_requested = true;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, m: Motor, enabled: bool) -> Option<Command> {
        let mut command = None;
        egui::CollapsingHeader::new("Batch registers")
            .open(self.jump_requested.then_some(true))
            .show(ui, |ui| {
                if self.has_failures() {
                    ui.checkbox(&mut self.failures_only, "Show failed registers only");
                }
                if self.failures_only {
                    for row in &self.rows {
                        let detail = match &row.result {
                            RowResult::Failed(reason) => reason.clone(),
                            RowResult::InvalidFloat(raw) => {
                                format!("Non-finite: {}", super::super::hex(raw))
                            }
                            _ => continue,
                        };
                        let text = format!(
                            "RID 0x{:02X} {} · {detail}",
                            row.rid,
                            register_name(row.rid).unwrap()
                        );
                        let response = ui.add(
                            egui::Label::new(text).sense(egui::Sense::focusable_noninteractive()),
                        );
                        if std::mem::take(&mut self.jump_requested) {
                            response.request_focus();
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                    }
                }
                ui.add_enabled_ui(enabled, |ui| {
                    if ui.button("Read 39 registers").clicked() {
                        command = Some(Command::ReadBatch(m));
                    }
                    let mut changes = vec![];
                    let mut valid = true;
                    for (i, original) in self.baseline.iter().enumerate() {
                        let rid = 24 + i as u8;
                        if let Some(raw) = original
                            && GainEdit::new(rid, f32::from_le_bytes(*raw)).is_some()
                        {
                            let label = ui.label(format!(
                                "{} · current {}",
                                register_name(rid).unwrap(),
                                f32::from_le_bytes(*raw)
                            ));
                            ui.text_edit_singleline(&mut self.edits[i])
                                .labelled_by(label.id);
                            match self.edits[i]
                                .parse::<f32>()
                                .ok()
                                .and_then(|v| GainEdit::new(rid, v))
                            {
                                Some(v) if v.value().to_le_bytes() != *raw => changes.push(v),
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
                if self.failures_only {
                    return;
                }
                for row in &self.rows {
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
                    ui.label(format!(
                        "RID 0x{:02X} {}  {value}",
                        row.rid,
                        register_name(row.rid).unwrap()
                    ));
                }
            });
        command
    }
}
