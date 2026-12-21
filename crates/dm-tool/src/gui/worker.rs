use super::canopen;
use super::maintenance;
use super::queue::{Action as QueueAction, Playback};
use can::{Channel, Frame, Reception, TransportError};
use dm_motor::maintenance::parameter::{Exchange, Operation, Outcome};
use dm_motor::v0::Pair;
use dm_motor::{
    BatchRow, Candidate, Controller, Detection, Discovery, Motor, RegisterWrite, Traffic,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

/// Exchanges that wait for replies. They run one at a time.
pub(super) enum Command {
    Discover,
    Detect(Motor),
    Read(Motor),
    Write(Motor, Vec<RegisterWrite>),
    Save(Motor),
    /// V0 parameter operations at this destination, in order.
    Parameters(Motor, Pair, Vec<Operation>),
    Canopen(canopen::Request),
    Maintain(Motor, maintenance::Task),
}
/// Frames sent without waiting, also while an exchange is in progress.
pub(super) enum Transmit {
    Once(Vec<Frame>),
    /// Start, update or stop the periodic frame.
    Periodic(Option<Schedule>),
    Queue(QueueAction),
}
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Schedule {
    pub frame: Frame,
    pub interval: Duration,
    /// None repeats until stopped.
    pub count: Option<u32>,
}
pub(super) enum ResultEvent {
    Connected,
    Queue(bool, bool, String),
    Periodic(bool, String),
    Found(Vec<Candidate>),
    Detected(Detection),
    Batch {
        motor: Motor,
        /// The IDs in effect after the batch.
        now: Motor,
        rows: Vec<BatchRow>,
    },
    Saved(Motor),
    Parameters(Motor, Vec<(Operation, Outcome)>),
    Canopen(canopen::Reply),
    Maintenance(Motor, maintenance::Report),
    Failed(String),
    /// A frame sent in the background did not leave the link.
    Unsent(String),
    Closed(String),
}
pub(super) struct Record {
    pub elapsed: Duration,
    pub traffic: Traffic,
}
#[derive(Clone)]
pub(super) enum Link {
    Interface {
        name: String,
        index: Option<u32>,
        #[cfg(target_os = "windows")]
        config: can::gs_usb::OpenConfig,
    },
}
/// Frames counted by the worker since it opened the link.
#[derive(Default)]
pub(super) struct Counters {
    /// Accepted by the link for transmission.
    pub sent: AtomicU64,
    /// Rejected by the link or not sent before the deadline.
    pub failed: AtomicU64,
    /// Received from other nodes. Own echoes are not counted.
    pub received: AtomicU64,
}
impl Counters {
    pub fn snapshot(&self) -> [u64; 3] {
        [&self.sent, &self.failed, &self.received].map(|n| n.load(Ordering::Relaxed))
    }
}
pub(super) struct Worker {
    pub commands: SyncSender<Command>,
    pub transmit: Sender<Transmit>,
    pub results: Receiver<ResultEvent>,
    pub records: Receiver<Record>,
    pub dropped: Arc<AtomicUsize>,
    pub counters: Arc<Counters>,
    closed: Arc<AtomicBool>,
    pub cancel_batch: Arc<AtomicBool>,
    started: Instant,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown();
    }
}
impl Worker {
    pub fn shutdown(&mut self) {
        self.closed.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    /// The clock of every Record.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn open(link: Link) -> Self {
        Self::open_at(link, Instant::now())
    }

    /// Open a worker backed by an explicit channel (used by offline tests).
    #[cfg(test)]
    pub fn open_channel<C: Channel + Send + 'static>(
        channel: C,
        local_peers: bool,
        started: Instant,
    ) -> Self {
        Self::spawn(started, move |control, log| {
            run(channel, local_peers, control, log)
        })
    }

    /// Records are timed from `started`, so that workers opened at
    /// different times share one clock.
    pub fn open_at(link: Link, started: Instant) -> Self {
        Self::spawn(started, move |control, log| match link {
            #[cfg(target_os = "linux")]
            Link::Interface { name, index } => {
                let interface = can::interfaces()?
                    .into_iter()
                    .find(|i| i.name == name && index.is_none_or(|n| n == i.index))
                    .ok_or(TransportError::Disconnected)?;
                let bus = can::Connection::open(&interface)?;
                run(bus, interface.virtual_can, control, log)
            }
            #[cfg(target_os = "windows")]
            Link::Interface {
                name,
                index,
                config,
            } => {
                let interface = can::interfaces()?
                    .into_iter()
                    .find(|i| i.name == name && index.is_none_or(|n| n == i.index))
                    .ok_or(TransportError::Disconnected)?;
                let bus = can::Connection::open_with(&interface, &config)?;
                run(bus, false, control, log)
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            Link::Interface { .. } => Err(TransportError::Unsupported(
                "CAN interfaces require Linux or Windows",
            )),
        })
    }

    fn spawn<F>(started: Instant, runner: F) -> Self
    where
        F: FnOnce(Control<'_>, Box<dyn FnMut(Traffic) + '_>) -> Result<(), TransportError>
            + Send
            + 'static,
    {
        let (commands, command_rx) = mpsc::sync_channel(1);
        let (transmit, transmit_rx) = mpsc::channel();
        let (tx, results) = mpsc::channel();
        let (trace, records) = mpsc::sync_channel(4096);
        let dropped = Arc::new(AtomicUsize::new(0));
        let lost = Arc::clone(&dropped);
        let closed = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&closed);
        let cancel_batch = Arc::new(AtomicBool::new(false));
        let cancel = cancel_batch.clone();
        let counters = Arc::new(Counters::default());
        let count = Arc::clone(&counters);
        let thread = thread::spawn(move || {
            let log: Box<dyn FnMut(Traffic) + '_> = Box::new(|traffic| {
                let elapsed = started.elapsed();
                if trace.try_send(Record { elapsed, traffic }).is_err() {
                    lost.fetch_add(1, Ordering::Relaxed);
                }
            });
            let control = Control {
                commands: &command_rx,
                transmit: &transmit_rx,
                results: &tx,
                stop: &stop,
                cancel: &cancel,
                counters: &count,
            };
            if let Err(e) = runner(control, log) {
                let _ = tx.send(ResultEvent::Closed(e.to_string()));
            }
        });
        Self {
            commands,
            transmit,
            results,
            records,
            dropped,
            counters,
            closed,
            cancel_batch,
            started,
            thread: Some(thread),
        }
    }
}

const TICK: Duration = Duration::from_millis(10);
/// DMTool repeats enable and disable after this delay.
const REPEAT: Duration = Duration::from_millis(10);
const SEND: Duration = Duration::from_millis(50);

#[derive(Clone, Copy)]
struct Control<'a> {
    commands: &'a Receiver<Command>,
    transmit: &'a Receiver<Transmit>,
    results: &'a Sender<ResultEvent>,
    stop: &'a AtomicBool,
    cancel: &'a AtomicBool,
    counters: &'a Counters,
}

/// The link stays usable after these errors.
fn recoverable(e: &TransportError) -> bool {
    matches!(
        e,
        TransportError::Timeout | TransportError::Unacknowledged | TransportError::Unsupported(_)
    )
}

fn run<C: Channel, L: FnMut(Traffic)>(
    channel: C,
    local_peers: bool,
    control: Control,
    log: L,
) -> Result<(), TransportError> {
    let session = Session {
        channel,
        control,
        log,
        once: VecDeque::new(),
        periodic: None,
        queue: None,
        lost: None,
    };
    let mut bus = if local_peers {
        Controller::simulated(session)
    } else {
        Controller::new(session)
    };
    let _ = control.results.send(ResultEvent::Connected);
    loop {
        if control.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Some(e) = bus.channel().lost.take() {
            return Err(e);
        }
        match control.commands.try_recv() {
            Ok(command) => {
                let _ = control
                    .results
                    .send(execute(command, &mut bus, local_peers, control));
            }
            Err(TryRecvError::Disconnected) => return Ok(()),
            // Session stores the errors that end the connection.
            Err(TryRecvError::Empty) => drop(bus.channel().receive(Instant::now() + TICK)),
        }
    }
}

fn execute<C: Channel, L: FnMut(Traffic)>(
    command: Command,
    bus: &mut Controller<Session<C, L>>,
    local_peers: bool,
    control: Control,
) -> ResultEvent {
    let stop = || control.cancel.load(Ordering::Acquire) || control.stop.load(Ordering::Acquire);
    // Session logs every frame itself.
    let quiet = |_| {};
    match command {
        Command::Discover => match Discovery::scan(bus.channel(), local_peers, quiet) {
            Ok(scan) => ResultEvent::Found(scan.candidates().to_vec()),
            Err(e) => ResultEvent::Failed(e.to_string()),
        },
        Command::Detect(motor) => match bus.detect(motor, quiet) {
            Ok(detection) => ResultEvent::Detected(detection),
            Err(e) => ResultEvent::Failed(format!("protocol detection: {e}")),
        },
        Command::Read(motor) => ResultEvent::Batch {
            motor,
            now: motor,
            rows: bus.read_batch(motor, stop, quiet),
        },
        Command::Write(motor, writes) => {
            let (now, rows) = bus.write_batch(motor, &writes, stop, quiet);
            ResultEvent::Batch { motor, now, rows }
        }
        Command::Save(motor) => match bus.save(motor, quiet) {
            Ok(()) => ResultEvent::Saved(motor),
            Err(e) => ResultEvent::Failed(format!("save unconfirmed: {e}")),
        },
        Command::Parameters(motor, pair, operations) => {
            let Some(mut exchange) = Exchange::new(motor.esc, pair, operations) else {
                return ResultEvent::Failed("the motor ID has no V0 request ID".into());
            };
            // Operations not sent before a cancellation or link error are reported as unsent.
            let _ = bus.run(&mut exchange, stop, |_| {}, quiet);
            ResultEvent::Parameters(motor, exchange.results())
        }
        Command::Canopen(request) => ResultEvent::Canopen(canopen::execute(request, bus, quiet)),
        Command::Maintain(motor, task) => {
            let report = |p| {
                let event = ResultEvent::Maintenance(motor, maintenance::Report::Progress(p));
                let _ = control.results.send(event);
            };
            let finished = maintenance::execute(motor, task, bus, stop, report, quiet);
            ResultEvent::Maintenance(motor, maintenance::Report::Finished(finished))
        }
    }
}

struct Periodic {
    schedule: Schedule,
    next: Instant,
}

/// Sends the scheduled frames whenever the owner waits for a reception.
struct Session<'a, C, L> {
    channel: C,
    control: Control<'a>,
    log: L,
    once: VecDeque<(Instant, Frame)>,
    periodic: Option<Periodic>,
    queue: Option<Playback>,
    lost: Option<TransportError>,
}
impl<C: Channel, L: FnMut(Traffic)> Session<'_, C, L> {
    fn check(&self) -> Result<(), TransportError> {
        if self.lost.is_some() || self.control.stop.load(Ordering::Acquire) {
            Err(TransportError::Disconnected)
        } else {
            Ok(())
        }
    }
    /// Keep an error that ends the connection for the worker loop.
    fn keep<T>(&mut self, result: Result<T, TransportError>) -> Result<T, TransportError> {
        result.map_err(|e| {
            if recoverable(&e) {
                return e;
            }
            self.lost = Some(e);
            TransportError::Disconnected
        })
    }
    fn report(&self, event: ResultEvent) {
        let _ = self.control.results.send(event);
    }
    fn accept(&mut self, request: Transmit) {
        match request {
            Transmit::Once(frames) => {
                let now = Instant::now();
                let due = |i: usize| now + REPEAT * i as u32;
                self.once
                    .extend(frames.into_iter().enumerate().map(|(i, f)| (due(i), f)));
            }
            Transmit::Periodic(None) => {
                self.periodic = None;
                self.report(ResultEvent::Periodic(
                    false,
                    "Periodic transmission stopped".into(),
                ));
            }
            Transmit::Periodic(Some(schedule)) => {
                let next = self.periodic.as_ref().map_or_else(Instant::now, |p| {
                    p.next.min(Instant::now() + schedule.interval)
                });
                self.periodic = Some(Periodic { schedule, next });
                self.report(ResultEvent::Periodic(
                    true,
                    "Periodic transmission active".into(),
                ));
            }
            Transmit::Queue(action) => self.control_queue(action),
        }
    }
    fn control_queue(&mut self, action: QueueAction) {
        let event = match action {
            QueueAction::Start(plan) => match Playback::start(&self.channel, plan) {
                Ok(q) => {
                    self.queue = Some(q);
                    ResultEvent::Queue(true, false, "Queue active".into())
                }
                Err(e) => ResultEvent::Queue(false, false, format!("Failed: {e}")),
            },
            QueueAction::Pause | QueueAction::Resume => {
                let paused = matches!(action, QueueAction::Pause);
                let Some(queue) = &mut self.queue else {
                    return;
                };
                queue.pause(paused);
                let text = if paused {
                    "Queue paused"
                } else {
                    "Queue active"
                };
                ResultEvent::Queue(true, paused, text.into())
            }
            QueueAction::Stop => {
                self.queue = None;
                ResultEvent::Queue(false, false, "Queue stopped".into())
            }
        };
        self.report(event);
    }
    fn background(&mut self, frame: &Frame) -> Result<(), TransportError> {
        match self.send(frame, Instant::now() + SEND) {
            Err(e) if recoverable(&e) => {
                self.report(ResultEvent::Unsent(e.to_string()));
                Ok(())
            }
            result => result,
        }
    }
    fn pump(&mut self) -> Result<(), TransportError> {
        while let Ok(request) = self.control.transmit.try_recv() {
            self.accept(request);
        }
        while self
            .once
            .front()
            .is_some_and(|(due, _)| *due <= Instant::now())
        {
            let (_, frame) = self.once.pop_front().unwrap();
            self.background(&frame)?;
        }
        if let Some(mut p) = self.periodic.take() {
            if p.next > Instant::now() {
                self.periodic = Some(p);
            } else {
                self.background(&p.schedule.frame)?;
                p.next = next_slot(p.next, Instant::now(), p.schedule.interval);
                if let Some(n) = &mut p.schedule.count {
                    *n -= 1;
                }
                if p.schedule.count == Some(0) {
                    self.report(ResultEvent::Periodic(
                        false,
                        "Periodic count completed".into(),
                    ));
                } else {
                    self.periodic = Some(p);
                }
            }
        }
        if let Some(frame) = self.queue.as_mut().and_then(Playback::take) {
            self.background(&frame)?;
            if self.queue.as_ref().is_some_and(Playback::finished) {
                self.queue = None;
                self.report(ResultEvent::Queue(false, false, "Queue completed".into()));
            }
        }
        Ok(())
    }
    fn next_due(&self) -> Option<Instant> {
        let once = self.once.front().map(|(due, _)| *due);
        let periodic = self.periodic.as_ref().map(|p| p.next);
        let queue = self.queue.as_ref().and_then(Playback::due);
        [once, periodic, queue].into_iter().flatten().min()
    }
}
impl<C: Channel, L: FnMut(Traffic)> Session<'_, C, L> {
    fn received(&mut self, rx: &Reception) {
        if rx.origin != can::Origin::OwnEcho {
            self.control
                .counters
                .received
                .fetch_add(1, Ordering::Relaxed);
        }
        (self.log)(Traffic::Received(rx.clone()));
    }
}
impl<C: Channel, L: FnMut(Traffic)> Channel for Session<'_, C, L> {
    fn validate_transmit(&self, f: &Frame) -> Result<(), TransportError> {
        self.channel.validate_transmit(f)
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        self.check()?;
        let result = self.channel.try_receive();
        let rx = self.keep(result)?;
        if let Some(rx) = &rx {
            self.received(rx);
        }
        Ok(rx)
    }
    fn send(&mut self, f: &Frame, deadline: Instant) -> Result<(), TransportError> {
        self.check()?;
        let result = self.channel.send(f, deadline);
        let counter = match result {
            Ok(()) => &self.control.counters.sent,
            Err(_) => &self.control.counters.failed,
        };
        counter.fetch_add(1, Ordering::Relaxed);
        self.keep(result)?;
        (self.log)(Traffic::Submitted(f.clone()));
        Ok(())
    }
    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        loop {
            self.check()?;
            self.pump()?;
            let now = Instant::now();
            if now >= deadline {
                return Err(TransportError::Timeout);
            }
            let wait = deadline
                .min(now + TICK)
                .min(self.next_due().unwrap_or(deadline));
            match self.channel.receive(wait) {
                Err(TransportError::Timeout) => {}
                result => {
                    let rx = self.keep(result)?;
                    self.received(&rx);
                    return Ok(rx);
                }
            }
        }
    }
}

/// The first slot after now. Missed slots are skipped, not sent in a burst.
fn next_slot(previous: Instant, now: Instant, interval: Duration) -> Instant {
    let remainder = (now - previous).as_nanos() % interval.as_nanos();
    now + interval - Duration::from_nanos(remainder as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_motor::{Action, Feedback, Limits, Mode, Protocol, RowResult, Setpoint};

    fn wait<T>(worker: &Worker, mut pick: impl FnMut(ResultEvent) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match worker.results.recv_timeout(left).expect("no result") {
                ResultEvent::Closed(e) | ResultEvent::Failed(e) | ResultEvent::Unsent(e) => {
                    panic!("{e}")
                }
                event => {
                    if let Some(value) = pick(event) {
                        return value;
                    }
                }
            }
        }
    }
    fn read(worker: &Worker, motor: Motor) -> Vec<BatchRow> {
        worker.commands.send(Command::Read(motor)).unwrap();
        wait(worker, |e| match e {
            ResultEvent::Batch { rows, .. } => Some(rows),
            _ => None,
        })
    }
    fn states(worker: &Worker, motors: &[Motor]) -> Vec<Feedback> {
        let received = |r: Record| match r.traffic {
            Traffic::Received(rx) => Feedback::decode(&rx.frame, motors).ok(),
            Traffic::Submitted(_) => None,
        };
        worker.records.try_iter().filter_map(received).collect()
    }

    /// Discover, then drive one motor while its registers are read.
    fn session(worker: &Worker, expected: usize) {
        wait(worker, |e| {
            matches!(e, ResultEvent::Connected).then_some(())
        });
        worker.commands.send(Command::Discover).unwrap();
        let found = wait(worker, |e| match e {
            ResultEvent::Found(found) => Some(found),
            _ => None,
        });
        assert_eq!(found.len(), expected);
        let motors: Vec<_> = found.iter().map(|c| c.motor).collect();
        let motor = motors[0];
        worker.commands.send(Command::Detect(motor)).unwrap();
        let detected = wait(worker, |e| match e {
            ResultEvent::Detected(d) => Some(d),
            _ => None,
        });
        assert_eq!(detected.motor, motor);
        assert!(!matches!(detected.protocol, Protocol::Undetermined { .. }));
        let rows = read(worker, motor);
        let raw = |rid| match rows.iter().find(|r| r.rid == rid).unwrap().result {
            RowResult::Read(raw) => raw,
            ref other => panic!("RID {rid}: {other:?}"),
        };
        let mode = Mode::from_register(u32::from_le_bytes(raw(10))).unwrap();
        let full_scale = |rid| f32::from_le_bytes(raw(rid));
        let limits = Limits::new(full_scale(21), full_scale(22), full_scale(23), 0., 0.);
        let send = |request| worker.transmit.send(request).unwrap();

        let enable = motor.action(mode, Action::Enable).unwrap();
        send(Transmit::Once(vec![enable.clone(), enable]));
        let velocity = 2.;
        let setpoint = match mode {
            Mode::Mit => Setpoint::Mit {
                position: 0.,
                velocity,
                kp: 0.,
                kd: 1.,
                torque: 0.,
            },
            _ => Setpoint::Velocity { velocity },
        };
        send(Transmit::Periodic(Some(Schedule {
            frame: motor.command(setpoint, limits).unwrap(),
            interval: Duration::from_millis(2),
            count: None,
        })));
        states(worker, &motors);
        read(worker, motor);
        thread::sleep(Duration::from_millis(100));
        send(Transmit::Periodic(None));
        wait(worker, |e| {
            matches!(e, ResultEvent::Periodic(false, _)).then_some(())
        });
        let disable = motor.action(mode, Action::Disable).unwrap();
        send(Transmit::Once(vec![disable.clone(), disable]));
        read(worker, motor);

        let samples: Vec<_> = states(worker, &motors)
            .into_iter()
            .filter(|f| f.motor == motor)
            .collect();
        let enabled: Vec<_> = samples.iter().filter(|f| f.state == 1).collect();
        assert!(enabled.len() >= 40, "{} enabled samples", enabled.len());
        assert!(enabled.last().unwrap().position > enabled[0].position);
        assert_eq!(samples.last().unwrap().state, 0);
        assert_eq!(worker.dropped.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn drives_while_reading_registers() {
        use crate::simulator::Profile;
        use dm_motor_sim::Loopback;
        for (profile, motors) in [
            (Profile::Dm3520, 1),
            (Profile::Distinct, 2),
            (Profile::V0, 1),
        ] {
            let worker =
                Worker::open_channel(Loopback::new(profile.build_bus()), true, Instant::now());
            session(&worker, motors);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a simulated peer on an UP vcan link"]
    fn vcan_drives_while_reading_registers() {
        let name = std::env::var("DM_VCAN_A").unwrap();
        session(&Worker::open(Link::Interface { name, index: None }), 2);
    }

    #[test]
    fn counters_follow_the_outcome_of_each_frame() {
        struct Refusing;
        impl Channel for Refusing {
            fn send(&mut self, _: &Frame, _: Instant) -> Result<(), TransportError> {
                Err(TransportError::Unsupported("refused"))
            }
            fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
                let frame = Frame::classic(can::StandardId::ZERO, &[]).unwrap();
                Ok(Some(Reception {
                    origin: can::Origin::Bus,
                    frame,
                    timestamp: None,
                }))
            }
            fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
                Err(TransportError::Timeout)
            }
        }
        let (_commands, command_rx) = mpsc::sync_channel(1);
        let (_transmit, transmit_rx) = mpsc::channel();
        let (results, _results_rx) = mpsc::channel();
        let (stop, cancel) = (AtomicBool::new(false), AtomicBool::new(false));
        let counters = Counters::default();
        let control = Control {
            commands: &command_rx,
            transmit: &transmit_rx,
            results: &results,
            stop: &stop,
            cancel: &cancel,
            counters: &counters,
        };
        let mut session = Session {
            channel: Refusing,
            control,
            log: |_| {},
            once: VecDeque::new(),
            periodic: None,
            queue: None,
            lost: None,
        };
        let frame = Frame::classic(can::StandardId::ZERO, &[]).unwrap();
        assert!(session.send(&frame, Instant::now()).is_err());
        session.try_receive().unwrap();
        assert_eq!(counters.snapshot(), [0, 1, 1]);
    }

    #[test]
    fn missed_slots_are_skipped() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(next_slot(start, start, ms(10)), start + ms(10));
        assert_eq!(next_slot(start, start + ms(35), ms(10)), start + ms(40));
    }
}
