//! V0 parameters by key: read, write with read-back, save and reset.
use super::appearance::{self, icon};
use dm_motor::maintenance::parameter::{
    Entry, Local, Operation, Outcome, Reply, Value, parse_keys,
};
use eframe::egui;
use std::collections::{BTreeMap, HashMap};

/// The commands this panel sends, shown so that the path is visible.
pub(super) const PATH: &str = "V0 · 01/09 read · 01/0A write · 01/0B save · 01/0E reset";

#[derive(Default)]
struct Row {
    entry: Option<Entry>,
    edit: String,
    /// The last write and read-back of this key, or why it failed.
    result: Option<Result<String, String>>,
}

pub(super) struct Panel {
    keys: String,
    rows: BTreeMap<u32, Row>,
    /// Values written by the exchange in progress, checked on read-back.
    written: HashMap<u32, Value>,
    summary: Option<Result<String, String>>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            keys: "0-15".into(),
            rows: BTreeMap::new(),
            written: HashMap::new(),
            summary: None,
        }
    }
}

fn local(e: Local) -> String {
    format!("{e} ({})", e as i32)
}

fn failure(outcome: &Outcome) -> Option<String> {
    match outcome {
        Err(e) => Some(local(*e)),
        Ok(reply) => reply.ack().failure(),
    }
}

impl Panel {
    /// Returns the status line.
    pub fn finish(&mut self, results: Vec<(Operation, Outcome)>) -> String {
        let written = std::mem::take(&mut self.written);
        let (mut complete, mut failed) = (0, 0);
        for (op, outcome) in results {
            let problem = failure(&outcome);
            if problem.is_some() {
                failed += 1;
            } else {
                complete += 1;
            }
            match op {
                Operation::Read(key) => self.read(key, outcome, problem, written.get(&key)),
                Operation::Write(key, _) => {
                    if let Some(p) = problem {
                        self.rows.entry(key).or_default().result = Some(Err(p));
                    }
                }
                Operation::Save | Operation::Reset => {
                    let (done, name) = if op == Operation::Save {
                        ("Saved", "Save")
                    } else {
                        ("Reset to defaults", "Reset")
                    };
                    self.summary = Some(match problem {
                        None => Ok(done.into()),
                        Some(p) => Err(format!("{name}: {p}")),
                    });
                }
            }
        }
        format!("V0 parameters: {complete} complete, {failed} failed")
    }

    fn read(
        &mut self,
        key: u32,
        outcome: Outcome,
        problem: Option<String>,
        written: Option<&Value>,
    ) {
        let row = self.rows.entry(key).or_default();
        if let Some(p) = problem {
            // A write that already failed keeps its own reason.
            if !matches!(row.result, Some(Err(_))) || written.is_none() {
                row.result = Some(Err(p));
            }
            return;
        }
        let Ok(Reply::Entry(entry)) = outcome else {
            return;
        };
        if let Some(value) = written
            && !matches!(row.result, Some(Err(_)))
        {
            row.result = Some(if entry.current.holds(*value) {
                row.edit.clear();
                Ok(format!("written and read back {value}"))
            } else {
                Err(format!("motor holds {}, not {value}", entry.current))
            });
        } else if written.is_none() {
            row.result = None;
        }
        row.entry = Some(entry);
    }

    /// The writes the table holds, or None if one is invalid.
    fn writes(&self) -> Option<Vec<(u32, Value)>> {
        let mut writes = vec![];
        for (key, row) in &self.rows {
            if row.edit.trim().is_empty() {
                continue;
            }
            let kind = row.entry.as_ref()?.current.kind()?;
            writes.push((*key, Value::parse(kind, &row.edit).ok()?));
        }
        Some(writes)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, enabled: bool) -> Option<Vec<Operation>> {
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} V0 parameters", icon::KEY));
            ui.monospace(PATH);
        });
        let parsed = parse_keys(&self.keys);
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Keys");
            let field = ui
                .add(egui::TextEdit::singleline(&mut self.keys).desired_width(160.))
                .labelled_by(label.id);
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let read = appearance::button(
                ui,
                enabled && parsed.is_ok(),
                icon::DOWNLOAD_SIMPLE,
                "Read keys",
            );
            if let Ok(keys) = &parsed
                && (read.clicked() || (enabled && entered))
            {
                request = Some(keys.iter().map(|k| Operation::Read(*k)).collect());
            }
            if let Err(e) = &parsed {
                ui.colored_label(appearance::ERROR, format!("{} {e}", icon::WARNING));
            }
        });
        let writes = self.writes();
        ui.horizontal_wrapped(|ui| {
            let count = writes.as_ref().map_or(0, Vec::len);
            let ready = enabled && count > 0 && writes.is_some();
            let label = format!("Write and verify {count} changes");
            if appearance::button(ui, ready, icon::UPLOAD_SIMPLE, &label).clicked()
                && let Some(writes) = &writes
            {
                self.written = writes.iter().copied().collect();
                for (key, _) in writes {
                    self.rows.entry(*key).or_default().result = None;
                }
                let ops = writes.iter().map(|(k, v)| Operation::Write(*k, *v));
                let back = writes.iter().map(|(k, _)| Operation::Read(*k));
                request = Some(ops.chain(back).collect());
            }
            if appearance::button(ui, enabled, icon::FLOPPY_DISK, "Save V0 parameters").clicked() {
                request = Some(vec![Operation::Save]);
            }
            let reset = appearance::button(
                ui,
                enabled,
                icon::ARROW_COUNTER_CLOCKWISE,
                "Reset to defaults",
            );
            if reset.clicked() {
                // Read the shown keys again to show what the reset left.
                let again = self.rows.keys().map(|k| Operation::Read(*k));
                request = Some(std::iter::once(Operation::Reset).chain(again).collect());
            }
        });
        match &self.summary {
            Some(Ok(text)) => appearance::status(ui, &format!("{} {text}", icon::CHECK_CIRCLE)),
            Some(Err(text)) => appearance::status(ui, &format!("Failed: {text}")),
            None => {}
        }
        if !self.rows.is_empty() {
            self.table(ui, enabled);
        }
        request
    }

    fn table(&mut self, ui: &mut egui::Ui, enabled: bool) {
        egui::ScrollArea::horizontal()
            .id_salt("v0 parameters")
            .show(ui, |ui| {
                egui::Grid::new("v0 parameter rows")
                    .num_columns(7)
                    .striped(true)
                    .min_row_height(26.)
                    .show(ui, |ui| {
                        for heading in [
                            "Key",
                            "Name",
                            "Type",
                            "Current",
                            "Default",
                            "New value",
                            "Result",
                        ] {
                            ui.strong(heading);
                        }
                        ui.end_row();
                        for (key, row) in &mut self.rows {
                            Self::row(ui, *key, row, enabled);
                            ui.end_row();
                        }
                    });
            });
    }

    fn row(ui: &mut egui::Ui, key: u32, row: &mut Row, enabled: bool) {
        ui.monospace(format!("0x{key:X}"));
        let Some(entry) = &row.entry else {
            ui.label("–");
            ui.label("–");
            ui.label("–");
            ui.label("–");
            ui.label("");
            result_label(ui, &row.result);
            return;
        };
        ui.label(if entry.name.is_empty() {
            "–"
        } else {
            &entry.name
        });
        let kind = entry.current.kind();
        ui.monospace(kind.map_or_else(
            || format!("code {}", entry.current.code),
            |k| k.name().into(),
        ));
        let with_unit = |field: String| {
            if entry.unit.trim().is_empty() {
                field
            } else {
                format!("{field} {}", entry.unit.trim())
            }
        };
        ui.label(with_unit(entry.current.to_string()));
        ui.label(with_unit(entry.default.to_string()));
        match kind {
            Some(kind) => {
                let error = (!row.edit.trim().is_empty())
                    .then(|| Value::parse(kind, &row.edit).err())
                    .flatten();
                ui.vertical(|ui| {
                    let mut edit = egui::TextEdit::singleline(&mut row.edit)
                        .desired_width(90.)
                        .hint_text(kind.name());
                    if error.is_some() {
                        edit = edit.text_color(appearance::ERROR);
                    }
                    let edit = ui.add_enabled(enabled, edit);
                    let name = if entry.name.is_empty() {
                        format!("New value of key 0x{key:X}")
                    } else {
                        format!("New {}", entry.name)
                    };
                    appearance::name(&edit, &name);
                    if let Some(e) = error {
                        ui.colored_label(appearance::ERROR, format!("{e} · {}", kind.range()));
                    }
                });
            }
            None => {
                ui.label("–");
            }
        }
        if row.result.is_none() && !entry.ack.succeeded() {
            appearance::status(
                ui,
                &format!("Failed: {}", entry.ack.failure().unwrap_or_default()),
            );
        } else {
            result_label(ui, &row.result);
        }
    }
}

fn result_label(ui: &mut egui::Ui, result: &Option<Result<String, String>>) {
    match result {
        Some(Ok(text)) => {
            ui.label(format!("{} {text}", icon::CHECK_CIRCLE));
        }
        Some(Err(text)) => appearance::status(ui, &format!("Failed: {text}")),
        None => {
            ui.label("");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_motor::maintenance::{
        Status,
        parameter::{Ack, Field},
    };

    fn entry(key: u32, value: Value) -> Entry {
        let field = Field {
            code: value.kind() as u32,
            raw: value.bytes(),
        };
        Entry {
            key,
            ack: Ack {
                status: Status(0),
                detail: 0,
            },
            current: field,
            default: field,
            name: "kp".into(),
            unit: "".into(),
        }
    }

    #[test]
    fn read_back_confirms_or_contradicts_each_write() {
        let mut p = Panel::default();
        p.finish(vec![
            (
                Operation::Read(1),
                Ok(Reply::Entry(entry(1, Value::F32(1.)))),
            ),
            (Operation::Read(2), Ok(Reply::Entry(entry(2, Value::U8(3))))),
        ]);
        p.rows.get_mut(&1).unwrap().edit = "2.5".into();
        p.rows.get_mut(&2).unwrap().edit = "300".into();
        assert!(p.writes().is_none(), "an out-of-range value blocks writing");
        p.rows.get_mut(&2).unwrap().edit = "4".into();
        let writes = p.writes().unwrap();
        assert_eq!(writes, [(1, Value::F32(2.5)), (2, Value::U8(4))]);
        p.written = writes.into_iter().collect();
        let ok = Ok(Reply::Ack(Ack {
            status: Status(0),
            detail: 0,
        }));
        let status = p.finish(vec![
            (Operation::Write(1, Value::F32(2.5)), ok.clone()),
            (Operation::Write(2, Value::U8(4)), ok),
            (
                Operation::Read(1),
                Ok(Reply::Entry(entry(1, Value::F32(2.5)))),
            ),
            (Operation::Read(2), Ok(Reply::Entry(entry(2, Value::U8(3))))),
        ]);
        assert_eq!(status, "V0 parameters: 4 complete, 0 failed");
        assert!(matches!(&p.rows[&1].result, Some(Ok(_))));
        assert!(p.rows[&1].edit.is_empty());
        assert_eq!(p.rows[&2].result, Some(Err("motor holds 3, not 4".into())));
        assert_eq!(
            p.rows[&2].edit, "4",
            "a contradicted value stays for another try"
        );
    }

    #[test]
    fn the_worker_reads_keys_of_a_v0_motor() {
        use super::super::{App, Command, Source, wait};
        use crate::simulator::Profile;
        let mut app = App::new(Source::Simulation);
        app.profile = Profile::V0;
        app.connect();
        wait(&mut app, |app| app.connected());
        app.only_mut().submit(Command::Discover);
        wait(&mut app, |app| app.target().is_some());
        let motor = app.target().unwrap();
        wait(&mut app, |app| {
            let c = app.only();
            !c.busy && c.panels.contains_key(&motor)
        });
        let pair = dm_motor::v0::Pair(1, 0);
        let ops = (0..=10).map(Operation::Read).collect();
        app.only_mut().submit(Command::Parameters(motor, pair, ops));
        wait(&mut app, |app| !app.only().busy);
        let panel = &app.only().panels[&motor].v0;
        assert_eq!(panel.rows.len(), 11, "{}", app.only().status);
        assert_eq!(panel.rows[&3].entry.as_ref().unwrap().name, "pole_pairs");
        assert_eq!(
            panel.rows[&10].result,
            Some(Err("not supported by the device".into()))
        );
    }

    #[test]
    fn local_outcomes_carry_dmtool_numbers() {
        let mut p = Panel::default();
        p.finish(vec![(Operation::Read(5), Err(Local::NoReply))]);
        assert_eq!(p.rows[&5].result, Some(Err("no reply (-2)".into())));
        p.finish(vec![(Operation::Save, Err(Local::Short))]);
        assert_eq!(p.summary, Some(Err("Save: reply too short (-3)".into())));
    }
}
