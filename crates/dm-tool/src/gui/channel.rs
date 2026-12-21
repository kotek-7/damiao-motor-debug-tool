//! One link with its worker, the motors found on it and their views.
use super::{
    analyzer::Analyzer,
    canopen, drive, maintenance, protocol, queue, rate, registers,
    waveform::Waveform,
    worker::{Command, Link, ResultEvent, Transmit, Worker},
};
use dm_motor::{Action, Candidate, Detection, Motor, state_text};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

pub(super) enum Polled {
    Idle,
    /// A discovery selected a motor.
    Found,
    /// The worker ended for this reason.
    Closed(String),
}

/// A link that ended with an error and is reopened when it returns.
pub(super) struct Waiting {
    /// Whether the link was present and running at the last check.
    pub present: bool,
}

pub(super) struct Channel {
    pub id: u32,
    pub name: String,
    link: Option<Link>,
    /// The USB device behind the link when it was opened.
    pub identity: Option<String>,
    pub worker: Option<Worker>,
    pub status: String,
    pub connected: bool,
    pub busy: bool,
    pub batch_active: bool,
    pub streaming: bool,
    pub queue_active: bool,
    pub queue_paused: bool,
    /// Motors whose last requested state is enabled.
    pub driven: HashSet<Motor>,
    pub candidates: Vec<Candidate>,
    pub selected: Option<Motor>,
    pub panels: HashMap<Motor, registers::Panel>,
    /// Kept for the connection like DMTool's cached detection result.
    pub protocols: HashMap<Motor, Detection>,
    pub drives: HashMap<Motor, drive::Drive>,
    pub maintenance: HashMap<Motor, maintenance::Panel>,
    pub waveform: Waveform,
    pub queue: queue::Editor,
    pub canopen: canopen::Panel,
    pub meter: rate::Meter,
    /// Nominal and data bit rate of the link.
    pub bitrates: (Option<u32>, Option<u32>),
    /// Records lost by earlier workers of this channel.
    dropped_before: usize,
    /// Counts of earlier workers of this channel.
    counted_before: Option<[u64; 3]>,
    /// Counts at the last reset of the statistics.
    baseline: [u64; 3],
    pub waiting: Option<Waiting>,
}

impl Channel {
    fn blank(id: u32, name: String, link: Option<Link>) -> Self {
        Self {
            id,
            name,
            link,
            identity: None,
            worker: None,
            status: String::new(),
            connected: false,
            busy: false,
            batch_active: false,
            streaming: false,
            queue_active: false,
            queue_paused: false,
            driven: HashSet::new(),
            candidates: vec![],
            selected: None,
            panels: HashMap::new(),
            protocols: HashMap::new(),
            drives: HashMap::new(),
            maintenance: HashMap::new(),
            waveform: Default::default(),
            queue: Default::default(),
            canopen: Default::default(),
            meter: Default::default(),
            bitrates: (None, None),
            dropped_before: 0,
            counted_before: None,
            baseline: [0; 3],
            waiting: None,
        }
    }

    pub fn open(id: u32, name: String, link: Link, epoch: Instant) -> Self {
        let mut channel = Self::blank(id, name, Some(link));
        channel.start(epoch);
        channel
    }

    #[cfg(test)]
    pub fn open_channel<C: can::Channel + Send + 'static>(
        id: u32,
        name: String,
        transport: C,
        local_peers: bool,
        epoch: Instant,
    ) -> Self {
        let mut channel = Self::blank(id, name, None);
        channel.worker = Some(Worker::open_channel(transport, local_peers, epoch));
        channel.status = "Connecting".into();
        channel
    }

    fn start(&mut self, epoch: Instant) {
        if let Some(link) = self.link.clone() {
            self.worker = Some(Worker::open_at(link, epoch));
            self.status = "Connecting".into();
        }
    }

    /// Open the returned link again. Nothing sent before is resumed.
    pub fn reopen(&mut self, index: u32, epoch: Instant) {
        if let Some(Link::Interface { index: old, .. }) = &mut self.link {
            *old = Some(index);
        }
        self.waiting = None;
        self.canopen = std::mem::take(&mut self.canopen).reconnected();
        self.start(epoch);
        self.status = "Reconnecting".into();
    }

    pub fn is_interface(&self) -> bool {
        self.link.is_some()
    }

    pub fn dropped(&self) -> usize {
        let live = self
            .worker
            .as_ref()
            .map_or(0, |w| w.dropped.load(Ordering::Relaxed));
        self.dropped_before + live
    }

    /// Frames sent, failed to send and received since the last reset.
    /// None until a worker has opened the link.
    pub fn counts(&self) -> Option<[u64; 3]> {
        let live = self.worker.as_ref().filter(|_| self.connected);
        let live = live.map(|w| w.counters.snapshot());
        let total = match (self.counted_before, live) {
            (None, None) => return None,
            (before, live) => {
                let (a, b) = (before.unwrap_or_default(), live.unwrap_or_default());
                std::array::from_fn::<u64, 3, _>(|i| a[i] + b[i])
            }
        };
        Some(std::array::from_fn(|i| total[i] - self.baseline[i]))
    }

    pub fn reset_counts(&mut self) {
        if let Some(counts) = self.counts() {
            for (base, n) in self.baseline.iter_mut().zip(counts) {
                *base += n;
            }
        }
    }

    pub fn elapsed(&self) -> Option<Duration> {
        self.worker.as_ref().map(Worker::elapsed)
    }

    /// End the connection. Returns the status that tells what is known of
    /// the motors.
    pub fn close(&mut self, message: &str, history: &mut Analyzer) -> String {
        if let Some(mut worker) = self.worker.take() {
            worker.shutdown();
            let motors: Vec<_> = self.candidates.iter().map(|c| c.motor).collect();
            for record in worker.records.try_iter() {
                self.waveform.observe(&record, &motors);
                history.push(&self.name, record);
            }
            self.dropped_before += worker.dropped.load(Ordering::Relaxed);
            if self.connected {
                let counts = worker.counters.snapshot();
                let before = self.counted_before.unwrap_or_default();
                self.counted_before = Some(std::array::from_fn(|i| before[i] + counts[i]));
            }
        }
        for panel in self.maintenance.values_mut() {
            panel.interrupt(message);
        }
        let mut status = format!("{message} · current motor state unknown");
        if let Some(motor) = self.selected
            && let Some((time, feedback)) = self.waveform.last(motor)
        {
            status.push_str(&format!(
                " · last observed ESC {:03X} {} at {:.3} s",
                motor.esc.as_raw(),
                state_text(feedback.state),
                time.as_secs_f64()
            ));
        }
        self.connected = false;
        self.queue_active = false;
        self.queue_paused = false;
        self.busy = false;
        self.batch_active = false;
        self.streaming = false;
        self.candidates.clear();
        self.driven.clear();
        self.selected = None;
        self.status = status.clone();
        status
    }

    /// Take what the worker reported.
    pub fn poll(&mut self, history: &mut Analyzer) -> Polled {
        let Some(worker) = &self.worker else {
            return Polled::Idle;
        };
        let motors: Vec<_> = self.candidates.iter().map(|c| c.motor).collect();
        for record in worker.records.try_iter().take(512) {
            self.waveform.observe(&record, &motors);
            self.meter.observe(&record);
            self.canopen.observe(&record);
            history.push(&self.name, record);
        }
        let Some(worker) = &self.worker else {
            return Polled::Idle;
        };
        let mut closed = None;
        let mut renamed = None;
        let mut selected = false;
        let mut detected = None;
        let mut redetect = None;
        while let Ok(result) = worker.results.try_recv() {
            match result {
                ResultEvent::Periodic(active, status) => {
                    self.streaming = active;
                    self.status = status;
                }
                ResultEvent::Queue(active, paused, status) => {
                    self.queue_active = active;
                    self.queue_paused = paused;
                    self.status = status;
                }
                ResultEvent::Connected => {
                    self.connected = true;
                    self.status = "Connected".into();
                }
                ResultEvent::Found(c) => {
                    self.busy = false;
                    self.status = if c.is_empty() {
                        "No replies. Check motor power, wiring and bit rate, then discover again."
                            .into()
                    } else {
                        format!("Discovery complete: {} candidates", c.len())
                    };
                    let usable = || c.iter().filter(|c| !c.conflicting_rate).map(|c| c.motor);
                    self.selected = usable()
                        .find(|m| Some(*m) == self.selected)
                        .or_else(|| usable().next());
                    self.candidates = c;
                    selected = self.selected.is_some();
                }
                ResultEvent::Detected(detection) => {
                    self.busy = false;
                    self.status = format!(
                        "ESC {:03X}: {}",
                        detection.motor.esc.as_raw(),
                        protocol::describe(&detection).0
                    );
                    detected = Some(detection.motor);
                    self.protocols.insert(detection.motor, detection);
                }
                ResultEvent::Batch { motor, now, rows } => {
                    self.busy = false;
                    self.batch_active = false;
                    let panel = self.panels.entry(motor).or_default();
                    self.status = panel.finish(now, rows);
                    if let Some(limits) = panel.limits() {
                        self.waveform.set_limits(now, limits);
                    }
                    if now != motor {
                        renamed = Some((motor, now));
                    }
                }
                ResultEvent::Saved(motor) => {
                    self.busy = false;
                    self.status = format!("ESC {:03X} parameters saved", motor.esc.as_raw());
                }
                ResultEvent::Parameters(motor, results) => {
                    self.busy = false;
                    self.status = self.panels.entry(motor).or_default().v0.finish(results);
                }
                ResultEvent::Canopen(reply) => {
                    self.busy = false;
                    self.status = self.canopen.finish(reply);
                }
                ResultEvent::Maintenance(motor, maintenance::Report::Progress(p)) => {
                    self.maintenance.entry(motor).or_default().progress(p);
                }
                ResultEvent::Maintenance(motor, maintenance::Report::Finished(f)) => {
                    self.busy = false;
                    // The firmware may have changed or been left in the bootloader.
                    if matches!(f, maintenance::Finished::Firmware(_)) {
                        self.protocols.remove(&motor);
                        redetect = Some(motor);
                    }
                    self.status = self.maintenance.entry(motor).or_default().finish(f);
                }
                ResultEvent::Failed(message) => {
                    self.busy = false;
                    self.batch_active = false;
                    self.status = format!("Failed: {message}");
                }
                ResultEvent::Unsent(message) => self.status = format!("Failed: {message}"),
                ResultEvent::Closed(message) => closed = Some(message),
            }
        }
        if let Some((from, to)) = renamed {
            self.rename(from, to);
        }
        if let Some(reason) = closed {
            return Polled::Closed(reason);
        }
        if let Some(motor) = redetect.filter(|m| Some(*m) == self.selected) {
            self.submit(Command::Detect(motor));
        } else if let Some(motor) = detected.filter(|m| Some(*m) == self.selected) {
            // 検出中に描画された空の表があっても読み出す。
            self.submit(Command::Read(motor));
        } else if selected {
            self.read_unknown_target();
            return Polled::Found;
        }
        Polled::Idle
    }

    /// Follow a motor whose ESC_ID or MST_ID was rewritten.
    fn rename(&mut self, from: Motor, to: Motor) {
        for c in self.candidates.iter_mut().filter(|c| c.motor == from) {
            c.motor = to;
        }
        if self.selected == Some(from) {
            self.selected = Some(to);
        }
        if self.driven.remove(&from) {
            self.driven.insert(to);
        }
        if let Some(mut detection) = self.protocols.remove(&from) {
            detection.motor = to;
            self.protocols.insert(to, detection);
        }
        if let Some(panel) = self.panels.remove(&from) {
            self.panels.insert(to, panel);
        }
        if let Some(drive) = self.drives.remove(&from) {
            self.drives.insert(to, drive);
        }
        if let Some(panel) = self.maintenance.remove(&from) {
            self.maintenance.insert(to, panel);
        }
        if self.streaming {
            self.transmit(Transmit::Periodic(None));
        }
    }

    /// Detect the protocol, then read the registers, of a new target.
    pub fn read_unknown_target(&mut self) {
        let Some(motor) = self.selected.filter(|_| !self.busy) else {
            return;
        };
        if !self.protocols.contains_key(&motor) {
            self.submit(Command::Detect(motor));
        } else if !self.panels.contains_key(&motor) {
            self.submit(Command::Read(motor));
        }
    }

    pub fn transmit(&self, request: Transmit) {
        if let Some(worker) = &self.worker {
            // The worker reports its own end as Closed.
            let _ = worker.transmit.send(request);
        }
    }

    pub fn submit(&mut self, command: Command) {
        let status = match command {
            Command::Discover => "Scanning IDs 00–7F",
            Command::Detect(_) => "Detecting protocol",
            Command::Read(_) => "Reading registers",
            Command::Write(..) => "Writing registers",
            Command::Save(_) => "Saving parameters",
            Command::Parameters(..) => "Exchanging V0 parameters",
            Command::Canopen(ref request) => request.status(),
            Command::Maintain(_, ref task) => task.status(),
        };
        let enabling = match &command {
            Command::Canopen(request) => self.canopen.enabling(request),
            _ => None,
        };
        let batch = matches!(command, Command::Read(_) | Command::Write(..));
        if let Some(worker) = &self.worker {
            worker.cancel_batch.store(false, Ordering::Release);
            if worker.commands.try_send(command).is_ok() {
                self.canopen.driven.extend(enabling);
                self.busy = true;
                self.batch_active = batch;
                self.status = status.into();
            }
        }
    }

    pub fn cancel(&mut self, status: &str) {
        if let Some(w) = &self.worker {
            w.cancel_batch.store(true, Ordering::Release);
            self.status = status.into();
        }
    }

    pub fn start_maintenance(&mut self, motor: Motor, task: maintenance::Task) {
        let panel = self.maintenance.entry(motor).or_default();
        panel.started(&task);
        self.submit(Command::Maintain(motor, task));
        if !self.busy {
            self.maintenance
                .entry(motor)
                .or_default()
                .interrupt("Not started");
        }
    }

    pub fn act(&mut self, motor: Motor, action: Action) {
        let reported = self.panels.get(&motor).and_then(registers::Panel::mode);
        let mode = self.drives.entry(motor).or_default().mode(reported);
        if let Some(request) = drive::action(motor, mode, action) {
            self.transmit(request);
            match action {
                Action::Enable => drop(self.driven.insert(motor)),
                Action::Disable => drop(self.driven.remove(&motor)),
                Action::SaveZero | Action::ClearError => {}
            }
        }
    }

    #[cfg(any(target_os = "linux", test))]
    pub fn enabled_since(&self, motor: Motor, since: Duration) -> bool {
        self.waveform
            .last(motor)
            .is_some_and(|(time, f)| time >= since && f.state == 1)
    }

    /// Stop what this channel transmits and the motors it drives. Returns
    /// the motors asked to stop.
    #[cfg(target_os = "linux")]
    pub fn stop_all(&mut self) -> Vec<Motor> {
        self.transmit(Transmit::Periodic(None));
        self.transmit(Transmit::Queue(queue::Action::Stop));
        if !self.canopen.driven.is_empty() {
            let nodes = self.canopen.driven.iter().copied().collect();
            self.submit(Command::Canopen(canopen::Request::DisableMotors(nodes)));
        }
        let stopping: Vec<_> = self
            .candidates
            .iter()
            .map(|c| c.motor)
            .filter(|m| self.driven.contains(m) || self.enabled_since(*m, Duration::ZERO))
            .collect();
        for motor in &stopping {
            self.act(*motor, Action::Disable);
        }
        stopping
    }
}
