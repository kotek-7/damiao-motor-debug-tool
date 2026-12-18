//! The CANopen page: dictionary, SDO, network management, PDO mapping and
//! motor commands for the nodes on the connected channel.
mod dictionary;
mod exchange;
mod motor;
mod network;
mod pdo;

pub(super) use exchange::{Reply, Request, execute};

use super::{
    appearance::{self, icon},
    worker::Record,
};
use can::{Frame, Origin};
use dm_motor::{
    Traffic,
    canopen::{ByteOrder, DataType, Dictionary, Node, SdoError, heartbeat},
};
use eframe::egui;
use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    time::Duration,
};

pub(super) enum Output {
    Exchange(Request),
    Transmit(Vec<Frame>),
    Status(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Sdo,
    Network,
    Pdo,
    Motor,
}

type Entry = (u16, u8);
/// Bytes read, nothing for a write, or why the transfer failed.
type Outcome = Result<Option<Vec<u8>>, SdoError>;

pub(super) struct Panel {
    node: u8,
    /// Until the operator picks a node, the first one heard is used.
    node_chosen: bool,
    pub(super) driven: BTreeSet<Node>,
    path: String,
    dictionary: Option<Dictionary>,
    /// Where the dictionary came from.
    origin: String,
    tree: dictionary::Tree,
    /// Raw values as last read from each node.
    values: HashMap<(Node, Entry), Vec<u8>>,
    view: View,
    sdo: Sdo,
    network: network::Network,
    pdo: pdo::Editor,
    motor: motor::Form,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            node: 1,
            node_chosen: false,
            driven: Default::default(),
            path: String::new(),
            dictionary: None,
            origin: String::new(),
            tree: Default::default(),
            values: HashMap::new(),
            view: View::Sdo,
            sdo: Default::default(),
            network: Default::default(),
            pdo: Default::default(),
            motor: Default::default(),
        }
    }
}

/// The transfer typed in by the operator or picked from the dictionary.
struct Sdo {
    index: String,
    sub: String,
    data_type: DataType,
    order: ByteOrder,
    value: String,
    /// The last result of this form, decoded with the current type.
    last: Option<(Node, Entry, Outcome)>,
}

impl Default for Sdo {
    fn default() -> Self {
        Self {
            index: "1000".into(),
            sub: "00".into(),
            data_type: DataType::Unsigned32,
            order: ByteOrder::Little,
            value: String::new(),
            last: None,
        }
    }
}

impl Sdo {
    fn entry(&self) -> Option<Entry> {
        let index = crate::hex_number(self.index.trim())?;
        let sub = u8::try_from(crate::hex_number(self.sub.trim())?).ok()?;
        Some((index, sub))
    }
}

impl Panel {
    /// A new connection keeps the dictionary and forgets the network.
    pub fn reconnected(self) -> Self {
        Self {
            network: Default::default(),
            driven: Default::default(),
            node_chosen: false,
            pdo: Default::default(),
            values: HashMap::new(),
            sdo: Sdo {
                last: None,
                ..self.sdo
            },
            ..self
        }
    }

    pub fn observe(&mut self, record: &Record) {
        let Traffic::Received(rx) = &record.traffic else {
            return;
        };
        if rx.origin == Origin::OwnEcho {
            return;
        }
        if let Some((node, state)) = heartbeat(&rx.frame) {
            self.network.observe(node, state, record.elapsed);
            if !std::mem::replace(&mut self.node_chosen, true) {
                self.node = node.id();
            }
        }
    }

    pub fn enabling(&self, request: &Request) -> Option<Node> {
        let Request::Write(node, writes) = request else {
            return None;
        };
        (motor::supported(self.dictionary.as_ref())
            && writes.iter().any(|(index, sub, value)| {
                (*index, *sub) == (0x2002, 1) && *value == 1u32.to_le_bytes()
            }))
        .then_some(*node)
    }

    fn node(&self) -> Node {
        Node::new(self.node).expect("node ID kept in 1–127")
    }

    fn load(&mut self, dictionary: Dictionary, origin: String) -> String {
        let count = dictionary.objects.len();
        self.dictionary = Some(dictionary);
        self.tree = Default::default();
        self.origin = origin;
        format!("Loaded {count} objects from {}", self.origin)
    }

    fn load_file(&mut self) -> String {
        let path = Path::new(self.path.trim()).to_owned();
        let parsed = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                Dictionary::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| e.to_string())
            });
        match parsed {
            Ok(d) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                self.load(d, name.to_string_lossy().into_owned())
            }
            Err(e) => format!("Failed: EDS not loaded · {e}"),
        }
    }

    /// The status line for a finished exchange.
    pub fn finish(&mut self, reply: Reply) -> String {
        match reply {
            Reply::Read(node, rows) => self.finish_read(node, rows),
            Reply::Written {
                node,
                written,
                failure,
            } => {
                let single = written.len() == 1 && failure.is_none();
                for (entry, bytes) in &written {
                    if *entry == (0x2002, 1) && *bytes == 2u32.to_le_bytes() {
                        self.driven.remove(&node);
                    }
                    self.values.insert((node, *entry), bytes.clone());
                    if single {
                        self.remember(node, *entry, Ok(None));
                    }
                }
                if let Some((entry, error)) = failure {
                    let status = format!(
                        "Failed: {} · {error} · {} written before",
                        entry_text(entry),
                        written.len()
                    );
                    self.remember(node, entry, Err(error));
                    return status;
                }
                format!("{node}: {} written", written.len())
            }
            Reply::Eds(node, result) => match result {
                Ok(d) => self.load(d, format!("{node} (0x1021)")),
                Err(e) => format!("Failed: EDS not read from {node} · {e}"),
            },
            Reply::Pdo(node, pdo, result) => self.pdo.finish_read(node, pdo, result),
            Reply::Disabled(acknowledged) => {
                for node in acknowledged {
                    self.driven.remove(&node);
                }
                "CANopen disable requests finished".into()
            }
            Reply::Applied {
                node,
                pdo,
                sent,
                result,
                recovery,
            } => {
                let status = self.pdo.finish_apply(node, pdo, sent, result);
                match recovery {
                    Some(read) => format!("{status} · {}", self.pdo.finish_read(node, pdo, read)),
                    None => status,
                }
            }
        }
    }

    fn finish_read(&mut self, node: Node, rows: Vec<(Entry, Result<Vec<u8>, SdoError>)>) -> String {
        let total = rows.len();
        let mut failures = vec![];
        for (entry, result) in rows {
            match &result {
                Ok(bytes) => {
                    self.values.insert((node, entry), bytes.clone());
                }
                Err(e) => failures.push(format!("{} · {e}", entry_text(entry))),
            }
            if total == 1 {
                self.remember(node, entry, result.map(Some));
            }
        }
        match failures.first() {
            None => format!("{node}: {total} read"),
            Some(first) if total == 1 => format!("Failed: {first}"),
            Some(first) => format!(
                "Failed: {} of {total} not read from {node} · {first}",
                failures.len()
            ),
        }
    }

    fn remember(&mut self, node: Node, entry: Entry, result: Outcome) {
        self.sdo.last = Some((node, entry, result));
    }

    /// Point the SDO form and the selection at a dictionary entry.
    fn pick(&mut self, entry: Entry) {
        self.tree.selected = Some(entry);
        self.sdo.index = format!("{:04X}", entry.0);
        self.sdo.sub = format!("{:02X}", entry.1);
        let known = self
            .dictionary
            .as_ref()
            .and_then(|d| d.entry(entry.0, entry.1));
        if let Some(e) = known {
            self.sdo.data_type = e.data_type;
        }
        if let Some(bytes) = self.values.get(&(self.node(), entry)) {
            self.sdo.value = self.sdo.data_type.decode(bytes, self.sdo.order);
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, idle: bool, now: Duration) -> Option<Output> {
        let header = self.header(ui, idle);
        ui.horizontal_wrapped(|ui| {
            for (view, symbol, label) in [
                (View::Sdo, icon::ARROWS_LEFT_RIGHT, "SDO"),
                (View::Network, icon::GRAPH, "Network"),
                (View::Pdo, icon::LIST_NUMBERS, "PDO mapping"),
                (View::Motor, icon::ENGINE, "Motor"),
            ] {
                if appearance::choice(ui, self.view == view, symbol, label).clicked() {
                    self.view = view;
                }
            }
        });
        let (tree, body) = if ui.available_width() >= 900. {
            ui.columns_const(|[left, right]| {
                (
                    self.dictionary_view(left, idle),
                    self.body(right, idle, now),
                )
            })
        } else {
            let body = self.body(ui, idle, now);
            ui.separator();
            (self.dictionary_view(ui, idle), body)
        };
        header.or(tree).or(body)
    }

    fn body(&mut self, ui: &mut egui::Ui, idle: bool, now: Duration) -> Option<Output> {
        let node = self.node();
        let dictionary = self.dictionary.as_ref();
        match self.view {
            View::Sdo => self.sdo_view(ui, idle),
            View::Network => {
                let previous = self.node;
                let output = self.network.show(ui, &mut self.node, now);
                self.node_chosen |= previous != self.node;
                output
            }
            View::Pdo => self
                .pdo
                .show(ui, node, dictionary, self.tree.selected, idle)
                .map(Output::Exchange),
            View::Motor => self
                .motor
                .show(ui, node, dictionary, idle)
                .map(Output::Exchange),
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, idle: bool) -> Option<Output> {
        let mut output = None;
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Node ID");
            let changed = ui
                .add(egui::DragValue::new(&mut self.node).range(1..=127))
                .labelled_by(label.id)
                .changed();
            if changed {
                self.node_chosen = true;
                self.sdo.last = None;
            }
            ui.separator();
            let label = ui.label("EDS path");
            ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(260.))
                .labelled_by(label.id);
            let named = !self.path.trim().is_empty();
            if appearance::button(ui, named, icon::FOLDER_OPEN, "Load EDS").clicked() {
                output = Some(Output::Status(self.load_file()));
            }
            let read = appearance::button(ui, idle, icon::DOWNLOAD_SIMPLE, "Read EDS from node")
                .on_hover_text("Object 0x1021 Store EDS");
            if read.clicked() {
                output = Some(Output::Exchange(Request::ReadEds(self.node())));
            }
        });
        output
    }
}

impl Panel {
    fn sdo_view(&mut self, ui: &mut egui::Ui, idle: bool) -> Option<Output> {
        let mut output = None;
        let node = self.node();
        let form = &mut self.sdo;
        appearance::group(ui, |ui| {
            egui::Grid::new("sdo form").num_columns(2).show(ui, |ui| {
                for (name, text) in [("Index", &mut form.index), ("Sub-index", &mut form.sub)] {
                    let label = ui.label(name);
                    ui.add(egui::TextEdit::singleline(text).desired_width(80.))
                        .labelled_by(label.id);
                    ui.end_row();
                }
                ui.label("Data type");
                type_box(ui, &mut form.data_type);
                ui.end_row();
                ui.label("Byte order");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut form.order, ByteOrder::Little, "Little-endian");
                    ui.selectable_value(&mut form.order, ByteOrder::Big, "Big-endian");
                });
                ui.end_row();
                let label = ui.label("Value");
                ui.add(egui::TextEdit::singleline(&mut form.value).desired_width(200.))
                    .labelled_by(label.id);
                ui.end_row();
            });
            let entry = form.entry();
            let encoded = form.data_type.encode(&form.value, form.order);
            if entry.is_none() {
                ui.colored_label(appearance::ERROR, "Index and sub-index are hex numbers");
            } else if let Err(e) = &encoded
                && !form.value.trim().is_empty()
            {
                ui.colored_label(appearance::ERROR, e);
            }
            ui.horizontal_wrapped(|ui| {
                let ready = idle && entry.is_some();
                if appearance::button(ui, ready, icon::DOWNLOAD_SIMPLE, "Read").clicked()
                    && let Some(e) = entry
                {
                    output = Some(Output::Exchange(Request::Read(node, vec![e])));
                }
                let writable = ready && encoded.is_ok() && !form.value.trim().is_empty();
                if appearance::button(ui, writable, icon::UPLOAD_SIMPLE, "Write").clicked()
                    && let (Some((index, sub)), Ok(bytes)) = (entry, encoded)
                {
                    let request = Request::Write(node, vec![(index, sub, bytes)]);
                    output = Some(Output::Exchange(request));
                }
            });
            if let Some((node, entry, result)) = &form.last {
                let at = format!("{node} · {}", entry_text(*entry));
                match result {
                    Ok(Some(bytes)) => {
                        let value = form.data_type.decode(bytes, form.order);
                        let raw = spaced(bytes);
                        ui.label(format!("{at} = {value} · raw {raw}"));
                    }
                    Ok(None) => drop(ui.label(format!("{at} written"))),
                    Err(e) => drop(ui.colored_label(appearance::ERROR, format!("{at} · {e}"))),
                }
            }
        });
        output
    }
}

/// The types offered, and the dictionary's type if it is another.
fn type_box(ui: &mut egui::Ui, value: &mut DataType) {
    let response = egui::ComboBox::from_id_salt("sdo data type")
        .selected_text(value.to_string())
        .show_ui(ui, |ui| {
            let mut choices = DataType::CHOICES.to_vec();
            if !choices.contains(value) {
                choices.push(*value);
            }
            for choice in choices {
                ui.selectable_value(value, choice, choice.to_string());
            }
        })
        .response;
    appearance::name(&response, &format!("Data type {value}"));
}

fn spaced(bytes: &[u8]) -> String {
    let pairs: Vec<_> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    pairs.join(" ")
}

fn entry_text((index, sub): Entry) -> String {
    format!("{index:04X} sub {sub:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invalid_eds_keeps_the_loaded_dictionary() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("node.eds");
        std::fs::write(&good, crate::canopen_node::EDS).unwrap();
        let bad = dir.path().join("broken.eds");
        std::fs::write(&bad, "[1000]\nParameterName=Device type\nAccessType=ro\n").unwrap();
        let mut panel = Panel {
            path: good.display().to_string(),
            ..Default::default()
        };
        assert!(
            panel
                .load_file()
                .starts_with("Loaded 33 objects from node.eds")
        );
        panel.path = bad.display().to_string();
        assert_eq!(
            panel.load_file(),
            "Failed: EDS not loaded · [1000] DataType is missing"
        );
        assert_eq!(panel.origin, "node.eds");
        panel.path = dir.path().join("missing.eds").display().to_string();
        assert!(panel.load_file().starts_with("Failed: EDS not loaded"));
    }

    #[test]
    fn picking_an_entry_fills_the_sdo_form() {
        let mut panel = Panel::default();
        panel.load(
            Dictionary::parse(crate::canopen_node::EDS).unwrap(),
            "x".into(),
        );
        panel.pick((0x6077, 0));
        assert_eq!(
            (panel.sdo.index.as_str(), panel.sdo.sub.as_str()),
            ("6077", "00")
        );
        assert_eq!(panel.sdo.data_type, DataType::Integer16);
        assert_eq!(panel.sdo.entry(), Some((0x6077, 0)));
    }
}
