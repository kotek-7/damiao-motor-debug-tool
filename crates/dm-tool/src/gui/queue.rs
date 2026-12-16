use can::{Channel, Frame, TransportError};
use dm_motor::Traffic;
use eframe::egui;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

pub(super) enum Action {
    Start(Vec<Frame>, u32, Duration, Arc<AtomicUsize>),
    Pause,
    Resume,
    Stop,
}
pub(super) struct Playback {
    frames: Vec<Frame>,
    index: usize,
    remaining: u32,
    interval: Duration,
    due: Instant,
    paused: bool,
    last_row: Arc<AtomicUsize>,
}
impl Playback {
    pub fn start<C: Channel>(
        bus: &C,
        frames: Vec<Frame>,
        count: u32,
        interval: Duration,
        last_row: Arc<AtomicUsize>,
    ) -> Result<Self, String> {
        if frames.is_empty()
            || count == 0
            || !(Duration::from_millis(1)..=Duration::from_secs(60)).contains(&interval)
        {
            return Err("empty queue or invalid count/interval".into());
        }
        for (i, f) in frames.iter().enumerate() {
            bus.validate_transmit(f)
                .map_err(|e| format!("row {}: {e}", i + 1))?;
        }
        last_row.store(0, Ordering::Relaxed);
        Ok(Self {
            frames,
            index: 0,
            remaining: count,
            interval,
            due: Instant::now(),
            paused: false,
            last_row,
        })
    }
    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
        self.due = Instant::now();
    }
    pub fn deadline(&self, limit: Instant) -> Instant {
        if self.paused {
            limit
        } else {
            limit.min(self.due)
        }
    }
    pub fn tick<C: Channel>(
        &mut self,
        bus: &mut C,
        log: &mut impl FnMut(Traffic),
    ) -> Result<bool, TransportError> {
        if self.paused || Instant::now() < self.due {
            return Ok(false);
        }
        let frame = &self.frames[self.index];
        bus.send(frame, Instant::now() + Duration::from_millis(200))?;
        log(Traffic::Submitted(frame.clone()));
        self.index += 1;
        self.last_row.store(self.index, Ordering::Relaxed);
        if self.index == self.frames.len() {
            self.index = 0;
            self.remaining -= 1;
        }
        self.due = Instant::now() + self.interval;
        Ok(self.remaining == 0)
    }
}
pub(super) struct Editor {
    rows: Vec<String>,
    last_row: Arc<AtomicUsize>,
    selected: Option<usize>,
    edit: String,
    count: String,
    interval: String,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            rows: vec![],
            last_row: Default::default(),
            selected: None,
            edit: "std 42 classic 1 00".into(),
            count: "1".into(),
            interval: "100".into(),
        }
    }
}
impl Editor {
    pub fn show(&mut self, ui: &mut egui::Ui, running: bool, paused: bool) -> Option<Action> {
        let mut action = None;
        ui.collapsing("Raw CAN queue", |ui| {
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
                    if ui
                        .add_enabled(valid, egui::Button::new("Append row"))
                        .clicked()
                    {
                        self.rows.push(self.edit.clone());
                        self.selected = Some(self.rows.len() - 1);
                    }
                    if let Some(i) = self.selected {
                        if ui
                            .add_enabled(valid, egui::Button::new("Insert before"))
                            .clicked()
                        {
                            self.rows.insert(i, self.edit.clone());
                        }
                        if ui
                            .add_enabled(valid, egui::Button::new("Replace row"))
                            .clicked()
                        {
                            self.rows[i] = self.edit.clone();
                        }
                        if ui
                            .add_enabled(i > 0, egui::Button::new("Move up"))
                            .clicked()
                        {
                            self.rows.swap(i, i - 1);
                            self.selected = Some(i - 1);
                        }
                        if ui
                            .add_enabled(i + 1 < self.rows.len(), egui::Button::new("Move down"))
                            .clicked()
                        {
                            self.rows.swap(i, i + 1);
                            self.selected = Some(i + 1);
                        }
                        if ui.button("Delete row").clicked() {
                            self.rows.remove(i);
                            self.selected = None;
                        }
                    }
                    if ui
                        .add_enabled(!self.rows.is_empty(), egui::Button::new("Clear rows"))
                        .clicked()
                    {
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
                for (label, field) in [
                    ("Queue repeat count", &mut self.count),
                    ("Queue interval (ms)", &mut self.interval),
                ] {
                    let l = ui.label(label);
                    ui.text_edit_singleline(field).labelled_by(l.id);
                }
                let count = self.count.parse::<u32>().ok().filter(|n| *n > 0);
                let interval = self
                    .interval
                    .parse::<u64>()
                    .ok()
                    .filter(|n| (1..=60000).contains(n));
                if ui
                    .add_enabled(
                        !self.rows.is_empty() && count.is_some() && interval.is_some(),
                        egui::Button::new("Send queue"),
                    )
                    .clicked()
                    && let (Ok(frames), Some(n), Some(ms)) =
                        (crate::raw::queue(&self.rows.join("\n")), count, interval)
                {
                    action = Some(Action::Start(
                        frames,
                        n,
                        Duration::from_millis(ms),
                        self.last_row.clone(),
                    ));
                }
            });
            let last = self.last_row.load(Ordering::Relaxed);
            if last > 0 {
                ui.label(format!("Last submitted row: {last}"));
            }
            if running {
                if ui
                    .button(if paused {
                        "Resume queue"
                    } else {
                        "Pause queue"
                    })
                    .clicked()
                {
                    action = Some(if paused {
                        Action::Resume
                    } else {
                        Action::Pause
                    });
                }
                if ui.button("Stop queue").clicked() {
                    action = Some(Action::Stop);
                }
            }
        });
        action
    }
}
