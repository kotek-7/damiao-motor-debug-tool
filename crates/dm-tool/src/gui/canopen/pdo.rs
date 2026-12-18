use super::{Entry, Request, dictionary};
use crate::gui::appearance::{self, icon};
use dm_motor::canopen::{
    Dictionary, Direction, MAX_BITS, Mapped, Node, Pdo, PdoConfig, PdoError, check_length,
};
use eframe::egui;
use std::collections::HashMap;

/// A mapping being edited, per node and PDO.
#[derive(Clone, Default)]
struct Draft {
    config: PdoConfig,
    /// The COB-ID entry as last read from the node.
    cob_id: Option<u32>,
}

pub(super) struct Editor {
    pdo: Pdo,
    drafts: HashMap<(Node, Pdo), Draft>,
    /// The row to focus after it moved.
    focus: Option<usize>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            pdo: Pdo {
                direction: Direction::Transmit,
                number: 1,
            },
            drafts: HashMap::new(),
            focus: None,
        }
    }
}

/// The width of an entry the EDS marks as mappable, from its data type.
fn mapped(dictionary: Option<&Dictionary>, (index, sub): Entry) -> Result<Mapped, String> {
    let entry = dictionary
        .and_then(|d| d.entry(index, sub))
        .ok_or("Select a dictionary entry to add")?;
    if !entry.pdo_mapping {
        return Err(format!("{} is not PDO-mappable in the EDS", entry.name));
    }
    let size = entry
        .data_type
        .size()
        .ok_or_else(|| format!("{} has no fixed size and cannot be mapped", entry.data_type))?;
    Ok(Mapped {
        index,
        sub,
        bits: (8 * size) as u8,
    })
}

impl Editor {
    pub fn finish_read(
        &mut self,
        node: Node,
        pdo: Pdo,
        result: Result<(PdoConfig, u32), PdoError>,
    ) -> String {
        match result {
            Ok((config, cob_id)) => {
                let summary = summary(&config);
                let draft = Draft {
                    config,
                    cob_id: Some(cob_id),
                };
                self.drafts.insert((node, pdo), draft);
                format!("{pdo} of {node}: {summary}")
            }
            Err(e) => format!("Failed: {pdo} of {node} not read · {e}"),
        }
    }

    pub fn finish_apply(
        &mut self,
        node: Node,
        pdo: Pdo,
        sent: PdoConfig,
        result: Result<PdoConfig, PdoError>,
    ) -> String {
        let read_back = match result {
            Ok(config) => config,
            Err(e) => return format!("Failed: {pdo} of {node} not applied · {e}"),
        };
        let matches = read_back == sent;
        let summary = summary(&read_back);
        self.drafts.entry((node, pdo)).or_default().config = read_back;
        if matches {
            format!("{pdo} of {node} applied and read back: {summary}")
        } else {
            format!("Failed: {pdo} of {node} reads back differently: {summary}")
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        node: Node,
        dictionary: Option<&Dictionary>,
        selected: Option<Entry>,
        idle: bool,
    ) -> Option<Request> {
        let mut request = None;
        self.choose(ui);
        let pdo = self.pdo;
        let draft = self.drafts.entry((node, pdo)).or_default();
        appearance::group(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut draft.config.enabled, "Enabled");
                let cob = draft
                    .cob_id
                    .map_or("not read".into(), |c| format!("{:03X}", c & 0x7ff));
                ui.label(format!("COB-ID {cob}"));
                let read = appearance::button(ui, idle, icon::DOWNLOAD_SIMPLE, "Read from node");
                if read.clicked() {
                    request = Some(Request::ReadPdo(node, pdo));
                }
            });
            let dropped = rows(ui, &mut draft.config.entries, dictionary, &mut self.focus);
            let addition = selected.map_or(Err("Select a dictionary entry to add".into()), |s| {
                mapped(dictionary, s)
            });
            ui.horizontal_wrapped(|ui| {
                let add =
                    appearance::button(ui, addition.is_ok(), icon::PLUS, "Add selected entry");
                if add.clicked()
                    && let Ok(entry) = &addition
                {
                    draft.config.entries.push(*entry);
                }
                if let Err(reason) = &addition {
                    ui.label(reason);
                }
            });
            if let Some(entry) = dropped {
                match mapped(dictionary, entry) {
                    Ok(m) => draft.config.entries.push(m),
                    Err(reason) => drop(ui.colored_label(appearance::ERROR, reason)),
                }
            }
            let length = check_length(&draft.config.entries);
            let bits = length.unwrap_or_else(|e| e.bits);
            ui.add(
                egui::ProgressBar::new((bits as f32 / MAX_BITS as f32).min(1.))
                    .text(format!("{} of 8 bytes", bits.div_ceil(8))),
            );
            if let Err(too_long) = length {
                let reason = format!("{} {too_long}. Remove entries to apply.", icon::WARNING);
                ui.colored_label(appearance::ERROR, reason);
            }
            ui.horizontal(|ui| {
                let ready = idle && length.is_ok();
                if appearance::button(ui, ready, icon::CHECK, "Apply to node").clicked() {
                    request = Some(Request::ApplyPdo(node, pdo, draft.config.clone()));
                }
            });
        });
        request
    }

    fn choose(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (direction, name) in [(Direction::Receive, "RPDO"), (Direction::Transmit, "TPDO")] {
                ui.selectable_value(&mut self.pdo.direction, direction, name);
            }
            ui.separator();
            for number in 1..=4 {
                let pdo = Pdo { number, ..self.pdo };
                let response =
                    ui.selectable_value(&mut self.pdo.number, number, number.to_string());
                appearance::name(&response, &pdo.to_string());
            }
        });
    }
}

fn summary(config: &PdoConfig) -> String {
    let state = if config.enabled {
        "enabled"
    } else {
        "disabled"
    };
    let bits: u32 = config.entries.iter().map(|e| u32::from(e.bits)).sum();
    format!("{state}, {} entries, {bits} bits", config.entries.len())
}

/// The mapped entries in order, as a drop target for dictionary entries.
fn rows(
    ui: &mut egui::Ui,
    entries: &mut Vec<Mapped>,
    dictionary: Option<&Dictionary>,
    focus: &mut Option<usize>,
) -> Option<Entry> {
    let frame = egui::Frame::new().inner_margin(8).corner_radius(4);
    let (_, dropped) = ui.dnd_drop_zone::<dictionary::Dragged, _>(frame, |ui| {
        ui.set_min_width(ui.available_width());
        if entries.is_empty() {
            ui.label(format!(
                "{} Drop dictionary entries here, or select one and add it",
                icon::HAND_GRABBING
            ));
        }
        let mut change = None;
        let last = entries.len().saturating_sub(1);
        for (i, entry) in entries.iter().enumerate() {
            ui.horizontal(|ui| {
                let name = dictionary::describe(dictionary, (entry.index, entry.sub));
                let row = format!("{}. {name} · {} bit", i + 1, entry.bits);
                let up = appearance::icon_button(
                    ui,
                    i > 0,
                    icon::ARROW_UP,
                    &format!("Move {} up", i + 1),
                );
                if focus.take_if(|f| *f == i).is_some() {
                    up.request_focus();
                }
                if up.clicked() {
                    change = Some((i, Some(i - 1)));
                }
                let down = format!("Move {} down", i + 1);
                if appearance::icon_button(ui, i < last, icon::ARROW_DOWN, &down).clicked() {
                    change = Some((i, Some(i + 1)));
                }
                let remove = format!("Remove {}", i + 1);
                if appearance::icon_button(ui, true, icon::TRASH, &remove).clicked() {
                    change = Some((i, None));
                }
                ui.label(row);
            });
        }
        match change {
            Some((i, Some(j))) => {
                entries.swap(i, j);
                *focus = Some(j);
            }
            Some((i, None)) => drop(entries.remove(i)),
            None => {}
        }
    });
    dropped.map(|d| d.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictionary() -> Dictionary {
        Dictionary::parse(crate::canopen_node::EDS).unwrap()
    }

    #[test]
    fn entries_take_their_width_from_the_dictionary() {
        let d = dictionary();
        let m = mapped(Some(&d), (0x607a, 0)).unwrap();
        assert_eq!(m.bits, 32);
        assert!(
            mapped(Some(&d), (0x1008, 0))
                .unwrap_err()
                .contains("not PDO-mappable")
        );
        assert!(mapped(None, (0x607a, 0)).is_err());
    }

    #[test]
    fn a_read_back_that_differs_is_reported_as_a_failure() {
        let mut editor = Editor::default();
        let node = Node::new(2).unwrap();
        let pdo = editor.pdo;
        let sent = PdoConfig {
            enabled: true,
            entries: vec![Mapped {
                index: 0x6041,
                sub: 0,
                bits: 16,
            }],
        };
        let same = editor.finish_apply(node, pdo, sent.clone(), Ok(sent.clone()));
        assert_eq!(
            same,
            "TPDO1 of node 2 applied and read back: enabled, 1 entries, 16 bits"
        );
        let other = PdoConfig {
            enabled: false,
            ..sent.clone()
        };
        assert!(
            editor
                .finish_apply(node, pdo, sent, Ok(other))
                .starts_with("Failed:")
        );
    }
}
