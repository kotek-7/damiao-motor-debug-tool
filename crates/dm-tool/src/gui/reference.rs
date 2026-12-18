use super::{
    appearance::{self, icon},
    drive::mode_text,
    registers::Panel,
};
use dm_motor::{
    Action, Encoding, FEEDBACK, Field, Kind, Mode, Motor, REGISTERS, Register, STATES, Scale,
    state_text,
};
use eframe::egui;

/// What the reference describes: the motor and mode being driven, if any.
pub(super) struct Context<'a> {
    pub motor: Option<Motor>,
    pub panel: Option<&'a Panel>,
}

#[derive(Default)]
pub(super) struct Reference {
    /// Chosen on this page. Otherwise the mode being driven is shown.
    chosen: Option<Mode>,
}
impl Reference {
    /// Opening the page shows the mode being driven again.
    pub fn follow_drive(&mut self) {
        self.chosen = None;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, driven: Mode, context: Context) {
        let mode = self.chosen.unwrap_or(driven);
        ui.horizontal_wrapped(|ui| {
            ui.label("Mode");
            for candidate in Mode::ALL {
                if ui
                    .selectable_label(mode == candidate, mode_text(candidate))
                    .clicked()
                {
                    self.chosen = Some(candidate);
                }
            }
        });
        if ui.available_width() >= 1000. {
            ui.columns_const(|[left, right]| {
                frames(left, mode, &context);
                registers(right);
            });
        } else {
            frames(ui, mode, &context);
            registers(ui);
        }
    }
}

/// A grid row's first cell. Focus reads the whole row, so the table can be
/// read with the keyboard alone.
fn row_start(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, row: &str) {
    let response = ui.add(egui::Label::new(text).sense(egui::Sense::focusable_noninteractive()));
    // 画面読み上げはラベルの表示文字を読むため、行全体を名前に持つ項目として公開する。
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::ListItem);
        node.clear_value();
        node.set_label(row);
    });
}

fn table(ui: &mut egui::Ui, id: &str, headings: &[&str], rows: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| {
        egui::Grid::new(id)
            .num_columns(headings.len())
            .striped(true)
            .show(ui, |ui| {
                for heading in headings {
                    ui.strong(*heading);
                }
                ui.end_row();
                rows(ui);
            });
    });
}

fn heading(ui: &mut egui::Ui, icon: &str, text: &str) {
    ui.label(egui::RichText::new(format!("{icon} {text}")).heading());
}

fn hex(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn frames(ui: &mut egui::Ui, mode: Mode, context: &Context) {
    appearance::group(ui, |ui| {
        heading(ui, icon::PAPER_PLANE_TILT, "Command");
        let formula = format!("ESC + {:03X}", mode.id_offset());
        let id = match context.motor.map(|motor| motor.control_id(mode)) {
            Some(Some(id)) => format!("{formula} = {:03X}", id.as_raw()),
            Some(None) => format!("{formula} (outside the standard CAN ID range)"),
            None => formula,
        };
        ui.monospace(format!("CAN ID {id}"));
        table(
            ui,
            "command_fields",
            &["Bytes", "Field", "Unit", "Range", "Encoding"],
            |ui| {
                for field in mode.fields() {
                    field_row(ui, field, context);
                }
            },
        );
        table(ui, "actions", &["Action", "Data"], |ui| {
            for action in Action::ALL {
                let name = action_text(action);
                let mut data = [0xff; 8];
                data[7] = action.code();
                let data = hex(&data);
                row_start(ui, name, &format!("{name}: {data}"));
                ui.monospace(data);
                ui.end_row();
            }
        });
        let status = match context.motor {
            Some(m) => {
                let frame = m.status_request();
                format!("7FF · {}", hex(frame.data()))
            }
            None => "7FF · ESC low, ESC high, CC 00".into(),
        };
        ui.monospace(format!("Status request: {status}"));
    });
    appearance::group(ui, |ui| {
        heading(ui, icon::ARROW_BEND_DOWN_LEFT, "Feedback");
        let id = context.motor.map_or_else(
            || "Master ID".into(),
            |m| format!("Master ID = {:03X}", m.master.as_raw()),
        );
        ui.monospace(format!("CAN ID {id}"));
        table(
            ui,
            "feedback_fields",
            &["Bytes", "Field", "Unit", "Range", "Encoding"],
            |ui| {
                for field in &FEEDBACK {
                    field_row(ui, field, context);
                }
            },
        );
        table(ui, "states", &["State", "Meaning"], |ui| {
            for state in STATES {
                let text = state_text(state);
                let fault = state > 1;
                let code = format!("{state:X}");
                let row = format!("State {code}: {text}");
                if fault {
                    row_start(
                        ui,
                        egui::RichText::new(format!("{} {code}", icon::WARNING))
                            .color(appearance::ERROR),
                        &row,
                    );
                    ui.colored_label(appearance::ERROR, text);
                } else {
                    row_start(ui, code, &row);
                    ui.label(text);
                }
                ui.end_row();
            }
        });
    });
}

fn action_text(action: Action) -> &'static str {
    match action {
        Action::Enable => "Enable",
        Action::Disable => "Disable",
        Action::SaveZero => "Set zero position",
        Action::ClearError => "Clear error",
    }
}

fn encoding_text(field: &Field) -> String {
    match field.encoding {
        Encoding::Linear(_) => format!("u{} BE, linear", field.bits),
        Encoding::F32 => "f32 LE".into(),
        Encoding::Scaled(factor) => format!("u16 LE, value × {factor}"),
        Encoding::Integer => format!("u{}", field.bits),
    }
}

fn number(v: f32) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.replace('-', "−")
}

/// The range in numbers when the motor reported its full-scale values, and
/// always by the registers that set it.
fn range_text(field: &Field, context: &Context) -> String {
    let limits = context.panel.and_then(Panel::limits);
    let Encoding::Linear(scale) = field.encoding else {
        return match field.range(limits) {
            Some((low, high)) => format!("{} … {}", number(low), number(high)),
            None => "–".into(),
        };
    };
    let register = Register::find(scale.register()).expect("full scales are registers");
    let symbol = match scale {
        Scale::Kp | Scale::Kd => format!("0 … {}", register.name),
        _ => format!("±{}", register.name),
    };
    let Some((low, high)) = field.range(limits) else {
        return symbol;
    };
    let missing = register.optional()
        && context
            .panel
            .is_some_and(|p| p.full_scale(register.rid).is_none());
    let source = if missing {
        format!("default without {}", register.name)
    } else {
        symbol
    };
    format!("{} … {} ({source})", number(low), number(high))
}

fn field_row(ui: &mut egui::Ui, field: &Field, context: &Context) {
    let bytes = field.bytes();
    let range = range_text(field, context);
    let encoding = encoding_text(field);
    let unit = field.unit;
    let row = format!("{}: {bytes}, {range} {unit}, {encoding}", field.name);
    row_start(ui, egui::RichText::new(bytes).monospace(), &row);
    ui.label(field.name);
    ui.label(unit);
    ui.label(range);
    ui.label(encoding);
    ui.end_row();
}

fn registers(ui: &mut egui::Ui) {
    appearance::group(ui, |ui| {
        heading(ui, icon::LIST_BULLETS, "Registers");
        ui.label("Ranges of the DM3520 manual");
        table(
            ui,
            "register_reference",
            &["RID", "Register", "Type", "Access", "Range"],
            |ui| {
                for register in &REGISTERS {
                    register_row(ui, register);
                }
            },
        );
    });
}

fn register_row(ui: &mut egui::Ui, register: &Register) {
    let kind = match register.kind {
        Kind::U32 => "u32",
        Kind::F32 => "f32",
    };
    let access = if register.writable { "RW" } else { "RO" };
    let range = register
        .range()
        .map_or_else(|| "–".into(), |r| r.to_string());
    let optional = register.optional().then_some("not on every firmware");
    let mut row = format!(
        "RID {:02X} {}: {kind}, {access}, {range}",
        register.rid, register.name
    );
    if let Some(note) = optional {
        row = format!("{row}, {note}");
    }
    row_start(
        ui,
        egui::RichText::new(format!("{:02X}", register.rid)).monospace(),
        &row,
    );
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(register.name).extend());
        if let Some(note) = optional {
            ui.small(note);
        }
    });
    ui.monospace(kind);
    if register.writable {
        ui.label(access);
    } else {
        ui.label(format!("{} {access}", icon::LOCK_SIMPLE));
    }
    ui.monospace(range);
    ui.end_row();
}
