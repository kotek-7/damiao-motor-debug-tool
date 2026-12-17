use super::appearance::{self, icon};
use can::{Channel, ExtendedId, Frame, Id, StandardId};
use eframe::egui;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

/// Changes applied to every row on each pass after the first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Increment {
    /// Step and last ID. A row returns to its own ID after the last one.
    id: Option<(u32, u32)>,
    /// Leading data bytes that carry the pass number, low byte first.
    counter_bytes: usize,
}
impl Increment {
    /// None if the last ID is out of range or below the ID of the row.
    fn apply(self, frame: &Frame, pass: u64) -> Option<Frame> {
        let mut frame = frame.clone();
        if let Some((step, last)) = self.id {
            let first = match frame.id() {
                Id::Standard(id) => u32::from(id.as_raw()),
                Id::Extended(id) => id.as_raw(),
            };
            let steps = u64::from(last.checked_sub(first)? / step.max(1)) + 1;
            let id = first + (pass % steps) as u32 * step;
            let make = |raw: u32| match frame.id() {
                Id::Standard(_) => StandardId::new(u16::try_from(raw).ok()?).map(Id::from),
                Id::Extended(_) => ExtendedId::new(raw).map(Id::from),
            };
            make(last)?;
            let id = make(id)?;
            frame = frame.with_id(id);
        }
        let counter = pass.to_le_bytes();
        Some(frame.with_prefix(&counter[..self.counter_bytes.min(counter.len())]))
    }
}

pub(super) struct Plan {
    pub frames: Vec<Frame>,
    /// None repeats until stopped.
    pub passes: Option<u32>,
    pub interval: Duration,
    pub increment: Increment,
    pub last_row: Arc<AtomicUsize>,
}

pub(super) enum Action {
    Start(Plan),
    Pause,
    Resume,
    Stop,
}
pub(super) struct Playback {
    plan: Plan,
    index: usize,
    pass: u64,
    due: Instant,
    paused: bool,
}
impl Playback {
    pub fn start<C: Channel>(bus: &C, plan: Plan) -> Result<Self, String> {
        if plan.frames.is_empty()
            || plan.passes == Some(0)
            || !(Duration::from_millis(1)..=Duration::from_secs(60)).contains(&plan.interval)
        {
            return Err("empty queue or invalid count/interval".into());
        }
        for (i, f) in plan.frames.iter().enumerate() {
            let row = i + 1;
            plan.increment
                .apply(f, 0)
                .ok_or_else(|| format!("row {row}: last ID is below the row's ID or too long"))?;
            bus.validate_transmit(f)
                .map_err(|e| format!("row {row}: {e}"))?;
        }
        plan.last_row.store(0, Ordering::Relaxed);
        Ok(Self {
            plan,
            index: 0,
            pass: 0,
            due: Instant::now(),
            paused: false,
        })
    }
    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
        self.due = Instant::now();
    }
    pub fn due(&self) -> Option<Instant> {
        (!self.paused).then_some(self.due)
    }
    /// The next frame if it is due. Its row counts as submitted.
    pub fn take(&mut self) -> Option<Frame> {
        if self.paused || Instant::now() < self.due {
            return None;
        }
        let row = &self.plan.frames[self.index];
        let frame = self.plan.increment.apply(row, self.pass);
        self.index += 1;
        self.plan.last_row.store(self.index, Ordering::Relaxed);
        if self.index == self.plan.frames.len() {
            self.index = 0;
            self.pass += 1;
        }
        self.due = Instant::now() + self.plan.interval;
        frame
    }
    pub fn finished(&self) -> bool {
        self.plan.passes.is_some_and(|n| self.pass >= u64::from(n))
    }
}
pub(super) struct Editor {
    rows: Vec<String>,
    last_row: Arc<AtomicUsize>,
    selected: Option<usize>,
    edit: String,
    count: u32,
    interval_ms: u64,
    step_id: bool,
    id_step: u32,
    last_id: String,
    count_data: bool,
    counter_bytes: usize,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            rows: vec![],
            last_row: Default::default(),
            selected: None,
            edit: "std 42 classic 1 00".into(),
            count: 1,
            interval_ms: 100,
            step_id: false,
            id_step: 1,
            last_id: "7FF".into(),
            count_data: false,
            counter_bytes: 1,
        }
    }
}
impl Editor {
    pub fn show(&mut self, ui: &mut egui::Ui, running: bool, paused: bool) -> Option<Action> {
        let mut action = None;
        ui.vertical(|ui| {
            ui.add_enabled_ui(!running, |ui| {
                let label = ui.label("Row: std/ext ID classic/rtr/fd/brs length [hex bytes]");
                ui.text_edit_singleline(&mut self.edit)
                    .labelled_by(label.id);
                let valid = match crate::raw::queue(&self.edit) {
                    Ok(v) if v.len() == 1 => true,
                    Err(e) => {
                        ui.label(e);
                        false
                    }
                    _ => false,
                };
                ui.horizontal_wrapped(|ui| {
                    if appearance::button(ui, valid, icon::PLUS, "Append row").clicked() {
                        self.rows.push(self.edit.clone());
                        self.selected = Some(self.rows.len() - 1);
                    }
                    if let Some(i) = self.selected {
                        let last = i + 1 == self.rows.len();
                        if appearance::icon_button(ui, valid, icon::ROWS_PLUS_TOP, "Insert before")
                            .clicked()
                        {
                            self.rows.insert(i, self.edit.clone());
                        }
                        if appearance::icon_button(ui, valid, icon::PENCIL_SIMPLE, "Replace row")
                            .clicked()
                        {
                            self.rows[i] = self.edit.clone();
                        }
                        if appearance::icon_button(ui, i > 0, icon::ARROW_UP, "Move up").clicked() {
                            self.rows.swap(i, i - 1);
                            self.selected = Some(i - 1);
                        }
                        if appearance::icon_button(ui, !last, icon::ARROW_DOWN, "Move down")
                            .clicked()
                        {
                            self.rows.swap(i, i + 1);
                            self.selected = Some(i + 1);
                        }
                        if appearance::icon_button(ui, true, icon::TRASH, "Delete row").clicked() {
                            self.rows.remove(i);
                            self.selected = None;
                        }
                    }
                    let filled = !self.rows.is_empty();
                    if appearance::icon_button(ui, filled, icon::BROOM, "Clear rows").clicked() {
                        self.rows.clear();
                        self.selected = None;
                    }
                });
                for (i, row) in self.rows.iter().enumerate() {
                    if ui
                        .selectable_label(self.selected == Some(i), format!("{} · {row}", i + 1))
                        .clicked()
                    {
                        self.selected = Some(i);
                        self.edit = row.clone();
                    }
                }
                let increment = self.increment(ui);
                ui.horizontal_wrapped(|ui| {
                    let label = ui.label("Interval (ms)");
                    ui.add(egui::DragValue::new(&mut self.interval_ms).range(1..=60000))
                        .labelled_by(label.id);
                    let label = ui.label("Passes (0 = unlimited)");
                    ui.add(egui::DragValue::new(&mut self.count))
                        .labelled_by(label.id);
                });
                let ready = !self.rows.is_empty() && increment.is_some();
                if appearance::button(ui, ready, icon::PAPER_PLANE_TILT, "Send queue").clicked()
                    && let Ok(frames) = crate::raw::queue(&self.rows.join("\n"))
                    && let Some(increment) = increment
                {
                    action = Some(Action::Start(Plan {
                        frames,
                        passes: (self.count != 0).then_some(self.count),
                        interval: Duration::from_millis(self.interval_ms),
                        increment,
                        last_row: self.last_row.clone(),
                    }));
                }
            });
            let last = self.last_row.load(Ordering::Relaxed);
            if last > 0 {
                ui.label(format!("Last submitted row: {last}"));
            }
            if running {
                let (icon, label) = if paused {
                    (icon::PLAY, "Resume queue")
                } else {
                    (icon::PAUSE, "Pause queue")
                };
                if appearance::button(ui, true, icon, label).clicked() {
                    action = Some(if paused {
                        Action::Resume
                    } else {
                        Action::Pause
                    });
                }
                if appearance::button(ui, true, icon::STOP, "Stop queue").clicked() {
                    action = Some(Action::Stop);
                }
            }
        });
        action
    }

    /// None while the last ID is not a number.
    fn increment(&mut self, ui: &mut egui::Ui) -> Option<Increment> {
        let mut last = Some(0);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.step_id, "Increase ID each pass");
            if self.step_id {
                let label = ui.label("by");
                ui.add(egui::DragValue::new(&mut self.id_step).range(1..=0x1fff_ffff))
                    .labelled_by(label.id);
                let label = ui.label("up to (hex)");
                ui.add(egui::TextEdit::singleline(&mut self.last_id).desired_width(92.))
                    .labelled_by(label.id);
                last = u32::from_str_radix(crate::digits(self.last_id.trim()), 16).ok();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.count_data, "Write pass number into data")
                .on_hover_text("Starts at 0, low byte first.");
            if self.count_data {
                let label = ui.label("First bytes");
                ui.add(egui::DragValue::new(&mut self.counter_bytes).range(1..=8))
                    .labelled_by(label.id);
            }
        });
        let last = last?;
        Some(Increment {
            id: self.step_id.then_some((self.id_step, last)),
            counter_bytes: if self.count_data {
                self.counter_bytes
            } else {
                0
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_and_data_count_up_per_pass() {
        let frame = &crate::raw::queue("std 10 classic 3 AABBCC").unwrap()[0];
        let increment = Increment {
            id: Some((2, 0x15)),
            counter_bytes: 2,
        };
        let sent: Vec<_> = [0, 1, 2, 3, 0x102]
            .map(|pass| increment.apply(frame, pass).unwrap())
            .iter()
            .map(|f| match f.id() {
                Id::Standard(id) => (id.as_raw(), f.data().to_vec()),
                Id::Extended(_) => panic!("identifier format changed"),
            })
            .collect();
        let expected = [
            (0x10, [0, 0, 0xcc]),
            (0x12, [1, 0, 0xcc]),
            (0x14, [2, 0, 0xcc]),
            (0x10, [3, 0, 0xcc]),
            (0x10, [2, 1, 0xcc]),
        ];
        assert_eq!(sent, expected.map(|(id, data)| (id, data.to_vec())));
        assert_eq!(Increment::default().apply(frame, 9).as_ref(), Some(frame));
        for last in [0xf, 0x800] {
            let id = Some((1, last));
            let increment = Increment { id, ..increment };
            assert!(increment.apply(frame, 0).is_none());
        }
    }
}
