use super::worker::Record;
use can::{Format, Frame, Id, Origin};
use dm_motor::Traffic;
use eframe::egui;
use std::{
    collections::{BTreeSet, VecDeque},
    io,
    path::Path,
};

const LIMIT: usize = 100_000;
fn parts(record: &Record) -> (&'static str, &Frame) {
    match &record.traffic {
        Traffic::Submitted(f) => ("TX request", f),
        Traffic::Received(rx) => (
            match rx.origin {
                Origin::Bus => "RX bus",
                Origin::OwnEcho => "TX echo",
                Origin::LocalPeer => "RX local",
            },
            &rx.frame,
        ),
    }
}
fn identifier(id: Id) -> (bool, u32) {
    match id {
        Id::Standard(n) => (false, u32::from(n.as_raw())),
        Id::Extended(n) => (true, n.as_raw()),
    }
}
fn format(f: &Frame) -> &'static str {
    match f.format() {
        Format::Classic => "Classic",
        Format::Remote => "RTR",
        Format::Fd { .. } => "FD",
    }
}
#[derive(Default, PartialEq, Clone)]
struct Filter {
    direction: String,
    kind: String,
    id: String,
    length: String,
    extended: String,
    flag: String,
}
impl Filter {
    fn matches(&self, r: &Record) -> bool {
        let (dir, f) = parts(r);
        let (ext, n) = identifier(f.id());
        (self.direction.is_empty() || self.direction == dir)
            && (self.kind.is_empty() || self.kind == format(f))
            && (self.id.is_empty()
                || u32::from_str_radix(super::super::digits(&self.id), 16) == Ok(n))
            && (self.length.is_empty() || self.length.parse() == Ok(f.data().len()))
            && (self.extended.is_empty() || (self.extended == "Extended") == ext)
            && (self.flag.is_empty()
                || match self.flag.as_str() {
                    "BRS" => matches!(f.format(), Format::Fd { brs: true, .. }),
                    "ESI" => matches!(f.format(), Format::Fd { esi: true, .. }),
                    _ => false,
                })
    }
}
#[derive(Default)]
pub(super) struct Analyzer {
    records: VecDeque<Record>,
    visible: VecDeque<u64>,
    selected: BTreeSet<u64>,
    first: u64,
    filter: Filter,
    path: String,
    status: String,
    counts: [u64; 4],
    baseline: [u64; 4],
}
impl Analyzer {
    pub fn push(&mut self, r: Record) {
        if self.records.len() == LIMIT {
            self.records.pop_front();
            if self.visible.front() == Some(&self.first) {
                self.visible.pop_front();
            }
            self.selected.remove(&self.first);
            self.first += 1;
        }
        let slot = match &r.traffic {
            Traffic::Submitted(_) => 0,
            Traffic::Received(rx) => match rx.origin {
                Origin::OwnEcho => 1,
                Origin::LocalPeer => 2,
                Origin::Bus => 3,
            },
        };
        self.counts[slot] += 1;
        if self.filter.matches(&r) {
            self.visible
                .push_back(self.first + self.records.len() as u64);
        }
        self.records.push_back(r);
    }
    fn refilter(&mut self) {
        self.visible = self
            .records
            .iter()
            .enumerate()
            .filter(|(_, r)| self.filter.matches(r))
            .map(|(i, _)| self.first + i as u64)
            .collect();
        self.selected
            .retain(|s| self.visible.binary_search(s).is_ok());
    }
    fn record(&self, seq: u64) -> &Record {
        &self.records[(seq - self.first) as usize]
    }
    fn write_csv(&self, out: impl io::Write, channel: &str) -> io::Result<()> {
        let mut w = csv::Writer::from_writer(out);
        w.write_record([
            "time_ns",
            "channel",
            "direction",
            "id_hex",
            "id_format",
            "format",
            "dlc",
            "data_length",
            "brs",
            "esi",
            "data_hex",
        ])?;
        for &n in &self.visible {
            let r = self.record(n);
            let (dir, f) = parts(r);
            let (ext, id) = identifier(f.id());
            let (brs, esi) = match f.format() {
                Format::Fd { brs, esi } => (brs, esi),
                _ => (false, false),
            };
            w.serialize((
                r.elapsed.as_nanos().to_string(),
                channel,
                dir,
                format!("{id:X}"),
                if ext { "extended" } else { "standard" },
                format(f),
                f.dlc(),
                f.data().len(),
                brs,
                esi,
                super::super::hex(f.data()),
            ))?;
        }
        w.flush()
    }
    pub fn show(&mut self, ui: &mut egui::Ui, channel: &str, dropped: usize) {
        ui.heading("CAN traffic");
        ui.label(format!(
            "{} of {} records · {} dropped · {} evicted",
            self.visible.len(),
            self.records.len(),
            dropped,
            self.first
        ));
        ui.collapsing("Filters and export", |ui| {
            let old = self.filter.clone();
            ui.horizontal_wrapped(|ui| {
                for (name, value, options) in [
                    (
                        "Direction",
                        &mut self.filter.direction,
                        &["TX request", "TX echo", "RX local", "RX bus"][..],
                    ),
                    (
                        "Frame",
                        &mut self.filter.kind,
                        &["Classic", "RTR", "FD"][..],
                    ),
                    (
                        "Identifier",
                        &mut self.filter.extended,
                        &["Standard", "Extended"][..],
                    ),
                    ("Flag", &mut self.filter.flag, &["BRS", "ESI"][..]),
                ] {
                    egui::ComboBox::from_label(name)
                        .selected_text(if value.is_empty() {
                            "All"
                        } else {
                            value.as_str()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(value, String::new(), "All");
                            for &option in options {
                                ui.selectable_value(value, option.into(), option);
                            }
                        });
                }
            });
            for (label, input) in [
                ("CAN ID (hex)", &mut self.filter.id),
                ("Payload length (bytes)", &mut self.filter.length),
            ] {
                let l = ui.label(label);
                ui.text_edit_singleline(input).labelled_by(l.id);
            }
            if old != self.filter {
                self.refilter();
            }
            if ui
                .add_enabled(
                    !self.selected.is_empty(),
                    egui::Button::new("Copy selected rows"),
                )
                .clicked()
            {
                ui.ctx().copy_text(
                    self.selected
                        .iter()
                        .map(|n| super::record_text(self.record(*n)))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            let l = ui.label("Traffic CSV path");
            ui.text_edit_singleline(&mut self.path).labelled_by(l.id);
            if ui
                .add_enabled(
                    !self.path.is_empty(),
                    egui::Button::new("Export filtered traffic"),
                )
                .clicked()
            {
                self.status =
                    match super::save_new(Path::new(&self.path), |w| self.write_csv(w, channel)) {
                        Ok(()) => format!("Exported {} records", self.visible.len()),
                        Err(e) => format!("Export failed: {e}"),
                    };
            }
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            let [sent, echo, local, bus] =
                std::array::from_fn(|i| self.counts[i] - self.baseline[i]);
            ui.label(format!(
                "Captured TX {sent} · echo {echo} · local RX {local} · bus RX {bus}"
            ));
            if ui.button("Reset traffic statistics").clicked() {
                self.baseline = self.counts;
            }
        });
        egui::ScrollArea::both()
            .id_salt("traffic")
            .max_height(280.)
            .show_rows(ui, 20., self.visible.len(), |ui, range| {
                for i in range {
                    let seq = self.visible[i];
                    let text = super::record_text(self.record(seq));
                    let selected = self.selected.contains(&seq);
                    if ui
                        .selectable_label(selected, egui::RichText::new(text).monospace())
                        .clicked()
                    {
                        if selected {
                            self.selected.remove(&seq);
                        } else {
                            self.selected.insert(seq);
                        }
                    }
                }
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use can::{ExtendedId, StandardId};
    use std::time::Duration;
    fn record(frame: Frame) -> Record {
        Record {
            elapsed: Duration::from_millis(1),
            traffic: Traffic::Submitted(frame),
        }
    }
    #[test]
    fn filter_export_and_eviction_keep_order_and_rtr_semantics() {
        let mut a = Analyzer::default();
        let id = StandardId::new(1).unwrap();
        for _ in 0..LIMIT {
            a.push(record(Frame::classic(id, &[]).unwrap()));
        }
        a.selected.insert(0);
        a.push(record(Frame::remote(id, 8).unwrap()));
        a.push(record(
            Frame::fd(ExtendedId::new(1).unwrap(), &[1; 12], true, false).unwrap(),
        ));
        assert_eq!(a.first, 2);
        assert!(a.selected.is_empty());
        assert_eq!(a.records.len(), LIMIT);
        a.filter.kind = "RTR".into();
        a.filter.id = "1".into();
        a.filter.length = "0".into();
        a.refilter();
        assert_eq!(a.visible.len(), 1);
        let mut data = vec![];
        a.write_csv(&mut data, "test,channel").unwrap();
        let row = csv::Reader::from_reader(&data[..])
            .records()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(
            (&row[1], &row[5], &row[6], &row[7]),
            ("test,channel", "RTR", "8", "0")
        );
        a.filter.kind = "FD".into();
        a.filter.length = "12".into();
        a.filter.extended = "Extended".into();
        a.filter.flag = "BRS".into();
        a.refilter();
        assert_eq!(a.visible.len(), 1);
        a.filter.flag = "ESI".into();
        a.refilter();
        assert!(a.visible.is_empty());
    }
}
