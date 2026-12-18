use super::{
    appearance::{self, icon},
    worker::Record,
};
use can::{Format, Frame, Id, Origin};
use dm_motor::Traffic;
use eframe::egui;
use std::{
    collections::{BTreeSet, VecDeque},
    io,
    path::Path,
    rc::Rc,
};

const LIMIT: usize = 100_000;
const COLUMNS: [&str; 11] = [
    "worker_elapsed_ns",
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
];
/// A record and the channel it passed.
struct Row {
    channel: Rc<str>,
    record: Record,
}
fn cells(row: &Row) -> [String; 11] {
    let r = &row.record;
    let (dir, f) = parts(r);
    let (ext, id) = identifier(f.id());
    let (brs, esi) = match f.format() {
        Format::Fd { brs, esi } => (brs, esi),
        _ => (false, false),
    };
    [
        r.elapsed.as_nanos().to_string(),
        row.channel.to_string(),
        dir.into(),
        format!("{id:X}"),
        if ext {
            "extended".into()
        } else {
            "standard".into()
        },
        format(f).into(),
        f.dlc().to_string(),
        f.data().len().to_string(),
        brs.to_string(),
        esi.to_string(),
        super::super::hex(f.data()),
    ]
}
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
/// One line for the clipboard.
fn row_text(row: &Row) -> String {
    let (dir, frame) = parts(&row.record);
    let (extended, id) = identifier(frame.id());
    let id = if extended {
        format!("{id:08X}")
    } else {
        format!("{id:03X}")
    };
    format!(
        "{:>7} ms  {}  {dir:<10} {id}  {:?} DLC {}  {}",
        row.record.elapsed.as_millis(),
        row.channel,
        frame.format(),
        frame.dlc(),
        super::super::hex(frame.data())
    )
}
#[derive(Default, PartialEq, Clone)]
struct Filter {
    channel: String,
    direction: String,
    kind: String,
    id: String,
    length: String,
    extended: String,
    flag: String,
}
impl Filter {
    fn matches(&self, row: &Row) -> bool {
        let (dir, f) = parts(&row.record);
        let (ext, n) = identifier(f.id());
        (self.channel.is_empty() || *self.channel == *row.channel)
            && (self.direction.is_empty() || self.direction == dir)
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
    records: VecDeque<Row>,
    channels: BTreeSet<Rc<str>>,
    visible: VecDeque<u64>,
    selected: BTreeSet<u64>,
    first: u64,
    filter: Filter,
    path: String,
    status: String,
    omitted: [bool; 11],
}
impl Analyzer {
    #[cfg(test)]
    pub fn latest_received(&self) -> Option<&Record> {
        self.records
            .iter()
            .rev()
            .map(|r| &r.record)
            .find(|r| matches!(&r.traffic, Traffic::Received(rx) if rx.origin != Origin::OwnEcho))
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.records.len()
    }
    /// The names of the channels in the history.
    pub fn channels(&self) -> impl Iterator<Item = &str> {
        self.channels.iter().map(|c| &**c)
    }
    pub fn push(&mut self, channel: &str, record: Record) {
        let channel = match self.channels.get(channel) {
            Some(name) => Rc::clone(name),
            None => {
                let name: Rc<str> = channel.into();
                self.channels.insert(Rc::clone(&name));
                name
            }
        };
        let r = Row { channel, record };
        if self.records.len() == LIMIT {
            self.records.pop_front();
            if self.visible.front() == Some(&self.first) {
                self.visible.pop_front();
            }
            self.selected.remove(&self.first);
            self.first += 1;
        }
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
    fn record(&self, seq: u64) -> &Row {
        &self.records[(seq - self.first) as usize]
    }
    fn write_csv(&self, out: impl io::Write) -> io::Result<()> {
        let mut w = csv::Writer::from_writer(out);
        w.write_record(
            COLUMNS
                .iter()
                .enumerate()
                .filter(|(i, _)| !self.omitted[*i])
                .map(|(_, v)| v),
        )?;
        for &n in &self.visible {
            w.write_record(
                cells(self.record(n))
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| !self.omitted[*i])
                    .map(|(_, v)| v),
            )?;
        }
        w.flush()
    }
    pub(super) fn export(&self, path: &Path) -> io::Result<()> {
        if self.omitted.iter().all(|v| *v) {
            return Err(io::Error::other("choose at least one column"));
        }
        super::save_new(path, |out| {
            if path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("xlsx"))
            {
                let mut book = rust_xlsxwriter::Workbook::new();
                let sheet = book
                    .add_worksheet_with_constant_memory()
                    .map_err(io::Error::other)?;
                let columns: Vec<_> = (0..COLUMNS.len()).filter(|i| !self.omitted[*i]).collect();
                for (col, &index) in columns.iter().enumerate() {
                    sheet
                        .write_string(0, col as u16, COLUMNS[index])
                        .map_err(io::Error::other)?;
                }
                for (row, &seq) in self.visible.iter().enumerate() {
                    let fields = cells(self.record(seq));
                    for (col, &index) in columns.iter().enumerate() {
                        // Keep exact timestamps, leading zeros and identifiers as text.
                        sheet
                            .write_string(row as u32 + 1, col as u16, &fields[index])
                            .map_err(io::Error::other)?;
                    }
                }
                book.save_to_writer(out).map_err(io::Error::other)
            } else if path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("csv"))
            {
                self.write_csv(out)
            } else {
                Err(io::Error::other("choose .csv or .xlsx"))
            }
        })
    }
    pub fn show(&mut self, ui: &mut egui::Ui, dropped: usize) {
        ui.label(format!(
            "{} of {} records · {} dropped · {} evicted",
            self.visible.len(),
            self.records.len(),
            dropped,
            self.first
        ));
        if self.filter != Filter::default() {
            ui.horizontal_wrapped(|ui| {
                for (label, value) in [
                    ("Channel", &self.filter.channel),
                    ("Direction", &self.filter.direction),
                    ("Frame", &self.filter.kind),
                    ("ID (hex)", &self.filter.id),
                    ("Payload bytes", &self.filter.length),
                    ("Identifier", &self.filter.extended),
                    ("Flag", &self.filter.flag),
                ] {
                    if !value.is_empty() {
                        ui.strong(format!("{label}: {value}"));
                    }
                }
                if appearance::button(ui, true, icon::X, "Clear filters").clicked() {
                    self.filter = Filter::default();
                    self.refilter();
                }
            });
        }
        ui.collapsing("Filters and export", |ui| {
            let old = self.filter.clone();
            // 狭い画面や拡大表示でも、項目名と入力欄の対応を崩さない。
            let pairs = if ui.available_width() >= 520. { 2 } else { 1 };
            let channels: Vec<String> = self.channels().map(str::to_owned).collect();
            let channels: Vec<&str> = channels.iter().map(String::as_str).collect();
            egui::Grid::new("traffic_filters").show(ui, |ui| {
                let selections = [
                    ("Channel", &mut self.filter.channel, &channels[..]),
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
                ];
                for (i, (name, value, options)) in selections.into_iter().enumerate() {
                    let label = ui.label(name);
                    egui::ComboBox::from_id_salt(name)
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
                        })
                        .response
                        .labelled_by(label.id);
                    if (i + 1) % pairs == 0 {
                        ui.end_row();
                    }
                }
                let inputs = [
                    ("CAN ID (hex)", &mut self.filter.id),
                    ("Payload length (bytes)", &mut self.filter.length),
                ];
                for (i, (name, input)) in inputs.into_iter().enumerate() {
                    let label = ui.label(name);
                    ui.add(egui::TextEdit::singleline(input).desired_width(92.))
                        .labelled_by(label.id);
                    if (i + 1) % pairs == 0 {
                        ui.end_row();
                    }
                }
            });
            if old != self.filter {
                self.refilter();
            }
            let chosen = !self.selected.is_empty();
            if appearance::button(ui, chosen, icon::COPY, "Copy selected rows").clicked() {
                ui.ctx().copy_text(
                    self.selected
                        .iter()
                        .map(|n| row_text(self.record(*n)))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            ui.collapsing("Export columns", |ui| {
                for (name, omit) in COLUMNS.iter().zip(&mut self.omitted) {
                    let mut included = !*omit;
                    ui.checkbox(&mut included, *name);
                    *omit = !included;
                }
            });
            let l = ui.label("Traffic CSV or XLSX path");
            ui.text_edit_singleline(&mut self.path).labelled_by(l.id);
            let ready = !self.path.is_empty() && self.omitted.iter().any(|v| !*v);
            if appearance::button(ui, ready, icon::EXPORT, "Export filtered traffic").clicked() {
                self.status = match self.export(Path::new(&self.path)) {
                    Ok(()) => format!("Exported {} records", self.visible.len()),
                    Err(e) => format!("Export failed: {e}"),
                };
            }
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
        });
        let width = self
            .channels()
            .map(|c| c.chars().count())
            .max()
            .unwrap_or(0);
        let width = width.max("Channel".len());
        egui::ScrollArea::horizontal()
            .id_salt("traffic_columns")
            .show(ui, |ui| {
                ui.monospace(format!(
                    "{:>9}  {:<width$}  {:<10} {:<8} {:<10} {:>3}  {}",
                    "Time (ms)", "Channel", "Direction", "ID (hex)", "Frame", "DLC", "Data (hex)"
                ));
                ui.spacing_mut().item_spacing.y = 0.;
                let row = ui.spacing().interact_size.y;
                let left = ui.ctx().content_rect().bottom() - ui.cursor().top() - 24.;
                egui::ScrollArea::vertical()
                    .id_salt("traffic")
                    .max_height(left.max(280.))
                    .show_rows(ui, row, self.visible.len(), |ui, range| {
                        for i in range {
                            let seq = self.visible[i];
                            let row = self.record(seq);
                            let record = &row.record;
                            let (direction, frame) = parts(record);
                            let (extended, id) = identifier(frame.id());
                            let id = if extended {
                                format!("{id:08X}")
                            } else {
                                format!("{id:03X}")
                            };
                            let mut kind = format(frame).to_owned();
                            if let Format::Fd { brs, esi } = frame.format() {
                                if brs {
                                    kind.push_str("+BRS");
                                }
                                if esi {
                                    kind.push_str("+ESI");
                                }
                            }
                            let text = format!(
                                "{:>9}  {:<width$}  {direction:<10} {id:<8} {kind:<10} {:>3}  {}",
                                record.elapsed.as_millis(),
                                row.channel,
                                frame.dlc(),
                                super::super::hex(frame.data())
                            );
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
    fn rows_keep_their_channel_and_filter_by_it() {
        let mut a = Analyzer::default();
        let frame = || Frame::classic(StandardId::ZERO, &[]).unwrap();
        a.push("can0", record(frame()));
        a.push("can1", record(frame()));
        a.push("can0", record(frame()));
        assert_eq!(a.channels().collect::<Vec<_>>(), ["can0", "can1"]);
        a.filter.channel = "can1".into();
        a.refilter();
        assert_eq!(a.visible.len(), 1);
        let mut data = vec![];
        a.write_csv(&mut data).unwrap();
        let text = String::from_utf8(data).unwrap();
        assert!(text.lines().nth(1).unwrap().starts_with("1000000,can1,"));
    }
    #[test]
    fn spreadsheet_selected_columns_round_trip_without_formula_conversion() {
        use calamine::{Reader, open_workbook_auto};
        let mut a = Analyzer::default();
        a.push(
            "=1+2",
            record(Frame::classic(StandardId::MAX, &[0, 1]).unwrap()),
        );
        a.push("=1+2", record(Frame::remote(StandardId::MAX, 8).unwrap()));
        a.omitted.fill(true);
        for i in [1, 5, 10] {
            a.omitted[i] = false;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("traffic.xlsx");
        a.export(&path).unwrap();
        assert!(a.export(&path).is_err());
        let mut book = open_workbook_auto(path).unwrap();
        let values = book.worksheet_range_at(0).unwrap().unwrap();
        let rows: Vec<Vec<_>> = values
            .rows()
            .map(|r| r.iter().map(ToString::to_string).collect())
            .collect();
        assert_eq!(
            rows,
            [
                ["channel", "format", "data_hex"],
                ["=1+2", "Classic", "0001"],
                ["=1+2", "RTR", ""]
            ]
        );
        let sheet = book.sheet_names()[0].clone();
        assert!(book.worksheet_formula(&sheet).unwrap().is_empty());
        a.omitted.fill(true);
        assert!(a.export(&dir.path().join("empty.csv")).is_err());
    }
    #[test]
    fn filter_export_and_eviction_keep_order_and_rtr_semantics() {
        let mut a = Analyzer::default();
        let id = StandardId::new(1).unwrap();
        for _ in 0..LIMIT {
            a.push("test,channel", record(Frame::classic(id, &[]).unwrap()));
        }
        a.selected.insert(0);
        a.push("test,channel", record(Frame::remote(id, 8).unwrap()));
        a.push(
            "test,channel",
            record(Frame::fd(ExtendedId::new(1).unwrap(), &[1; 12], true, false).unwrap()),
        );
        assert_eq!(a.first, 2);
        assert!(a.selected.is_empty());
        assert_eq!(a.records.len(), LIMIT);
        a.filter.kind = "RTR".into();
        a.filter.id = "1".into();
        a.filter.length = "0".into();
        a.refilter();
        assert_eq!(a.visible.len(), 1);
        let mut data = vec![];
        a.write_csv(&mut data).unwrap();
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
