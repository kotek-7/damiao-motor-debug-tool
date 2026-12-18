use super::{Entry, Output, Panel, Request};
use crate::gui::appearance::{self, icon};
use dm_motor::canopen::{Dictionary, Object};
use eframe::egui;

/// The payload of a dictionary entry dragged onto a PDO.
#[derive(Clone, Copy)]
pub(super) struct Dragged(pub Entry);

#[derive(Default)]
pub(super) struct Tree {
    filter: String,
    pub selected: Option<Entry>,
}

fn shown(object: &Object, filter: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    filter.is_empty()
        || format!("{:04x}", object.index).contains(&filter)
        || object.name.to_lowercase().contains(&filter)
        || object
            .entries
            .iter()
            .any(|e| e.name.to_lowercase().contains(&filter))
}

impl Panel {
    pub(super) fn dictionary_view(&mut self, ui: &mut egui::Ui, idle: bool) -> Option<Output> {
        let Some(dictionary) = &self.dictionary else {
            ui.label(format!(
                "{} Load an EDS to browse the object dictionary",
                icon::BOOK_OPEN
            ));
            return None;
        };
        let mut output = None;
        let mut picked = None;
        let node = self.node();
        let draggable = self.view == super::View::Pdo;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} {}", icon::BOOK_OPEN, self.origin));
            let label = ui.label("Filter");
            ui.add(egui::TextEdit::singleline(&mut self.tree.filter).desired_width(140.))
                .labelled_by(label.id);
            let object = self
                .tree
                .selected
                .and_then(|(index, _)| dictionary.object(index));
            let readable: Vec<Entry> = object.map_or_else(Vec::new, |o| {
                let readable = o.entries.iter().filter(|e| e.access.readable());
                readable.map(|e| (e.index, e.sub)).collect()
            });
            let text = "Read object";
            if appearance::button(
                ui,
                idle && !readable.is_empty(),
                icon::ARROWS_CLOCKWISE,
                text,
            )
            .clicked()
            {
                output = Some(Output::Exchange(Request::Read(node, readable)));
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("dictionary")
            .max_height(460.)
            .show(ui, |ui| {
                for object in dictionary
                    .objects
                    .iter()
                    .filter(|o| shown(o, &self.tree.filter))
                {
                    let mut rows = |ui: &mut egui::Ui| {
                        for entry in &object.entries {
                            let key = (entry.index, entry.sub);
                            let value = self.values.get(&(node, key));
                            let value = value.map(|b| entry.data_type.decode(b, self.sdo.order));
                            let name = if object.entries.len() == 1 && entry.sub == 0 {
                                format!("{:04X}  {}", entry.index, entry.name)
                            } else {
                                format!("{:02X}  {}", entry.sub, entry.name)
                            };
                            let detail = format!("{} · {}", entry.data_type, entry.access.label());
                            let text = match &value {
                                Some(v) => format!("{name}  = {v}"),
                                None => name,
                            };
                            let selected = self.tree.selected == Some(key);
                            let row = |ui: &mut egui::Ui| {
                                let response = ui.selectable_label(selected, text);
                                response.on_hover_text(&detail)
                            };
                            let response = if draggable {
                                let id = ui.scope_id().with(("dictionary entry", key));
                                ui.dnd_drag_source(id, Dragged(key), row).inner
                            } else {
                                row(ui)
                            };
                            if response.clicked() {
                                picked = Some(key);
                            }
                        }
                    };
                    if object.entries.len() == 1 && object.entries[0].sub == 0 {
                        rows(ui);
                    } else {
                        let title = format!("{:04X}  {}", object.index, object.name);
                        egui::CollapsingHeader::new(title)
                            .id_salt(object.index)
                            .show(ui, rows);
                    }
                }
            });
        if let Some(entry) = picked {
            self.pick(entry);
        }
        output
    }
}

/// An entry by its address and, if the dictionary has it, its name.
pub(super) fn describe(dictionary: Option<&Dictionary>, entry: Entry) -> String {
    let name = dictionary
        .and_then(|d| d.entry(entry.0, entry.1))
        .map_or("", |e| e.name.as_str());
    format!("{:04X} sub {:02X} {name}", entry.0, entry.1)
}
