use super::periodic::{self, Periodic, Schedule};
use crate::simulator::Simulator;
use can::{Channel, Frame, Reception, TransportError};
use dm_motor::{Candidate, Controller, CurrentBandwidth, Discovery, Motor, Traffic};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

pub(super) enum Command {
    Discover,
    Queue(super::queue::Action),
    Stream(Schedule),
    StopStream,
    Enable(Motor, bool),
    Read(Motor, u8),
    SetBandwidth(Motor, CurrentBandwidth),
    ReadBatch(Motor),
    WriteBatch(Motor, Vec<dm_motor::GainEdit>),
}
pub(super) enum ResultEvent {
    Connected,
    Queue(bool, bool, String),
    Streaming(bool, String),
    Found(Vec<Candidate>),
    Value(Motor, u8, [u8; 4]),
    Verified(Motor, [u8; 4], CurrentBandwidth),
    Batch(Motor, Vec<dm_motor::BatchRow>),
    Failed(String),
    Closed(String),
}
pub(super) struct Record {
    pub elapsed: Duration,
    pub traffic: Traffic,
}
pub(super) struct Worker {
    pub commands: SyncSender<Command>,
    pub results: Receiver<ResultEvent>,
    pub records: Receiver<Record>,
    pub dropped: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
    pub cancel_batch: Arc<AtomicBool>,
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
}

impl Worker {
    #[cfg(test)]
    pub fn start(vcan: Option<String>) -> Self {
        Self::open(vcan, false, None)
    }
    pub fn open(vcan: Option<String>, distinct: bool, expected_index: Option<u32>) -> Self {
        let (commands, rx) = mpsc::sync_channel(1);
        let (tx, results) = mpsc::channel();
        let (trace, records) = mpsc::sync_channel(512);
        let dropped = Arc::new(AtomicUsize::new(0));
        let lost = Arc::clone(&dropped);
        let closed = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&closed);
        let cancel_batch = Arc::new(AtomicBool::new(false));
        let cancel = cancel_batch.clone();
        let thread = thread::spawn(move || {
            let start = Instant::now();
            let log = |traffic| {
                if trace
                    .try_send(Record {
                        elapsed: start.elapsed(),
                        traffic,
                    })
                    .is_err()
                {
                    lost.fetch_add(1, Ordering::Relaxed);
                }
            };
            let result = match vcan {
                None => run(
                    Simulator::with_distinct_masters(distinct),
                    &rx,
                    &tx,
                    &stop,
                    &cancel,
                    log,
                ),
                #[cfg(target_os = "linux")]
                Some(name) => (|| {
                    let bus = can::Connection::open_virtual(&name)?;
                    if expected_index.is_some_and(|i| i != bus.interface().index) {
                        return Err(TransportError::Disconnected);
                    }
                    run(bus, &rx, &tx, &stop, &cancel, log)
                })(),
                #[cfg(not(target_os = "linux"))]
                Some(_) => Err(TransportError::Unsupported("vcan requires Linux")),
            };
            if let Err(e) = result {
                let _ = tx.send(ResultEvent::Closed(e.to_string()));
            }
        });
        Self {
            commands,
            results,
            records,
            dropped,
            closed,
            cancel_batch,
            thread: Some(thread),
        }
    }
}

const TICK: Duration = Duration::from_millis(10);
fn until(interval: Duration) -> Instant {
    Instant::now() + interval
}

fn run<C: Channel>(
    channel: C,
    commands: &Receiver<Command>,
    results: &mpsc::Sender<ResultEvent>,
    stop: &AtomicBool,
    cancel: &AtomicBool,
    mut log: impl FnMut(Traffic),
) -> Result<(), TransportError> {
    let _ = results.send(ResultEvent::Connected);
    let mut channel = WhileConnected { channel, stop };
    let mut raw_session = false;
    let mut queue: Option<super::queue::Playback> = None;
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        match commands.try_recv() {
            Ok(Command::Discover) if !raw_session => break,
            Ok(Command::Queue(action)) => {
                use super::queue::{Action, Playback};
                let event = match action {
                    Action::Start(frames, n, interval, last_row) if queue.is_none() => {
                        match Playback::start(&channel, frames, n, interval, last_row) {
                            Ok(q) => {
                                raw_session = true;
                                queue = Some(q);
                                ResultEvent::Queue(true, false, "Queue active".into())
                            }
                            Err(e) => ResultEvent::Queue(false, false, format!("Failed: {e}")),
                        }
                    }
                    Action::Pause | Action::Resume if queue.is_some() => {
                        let paused = matches!(action, Action::Pause);
                        queue.as_mut().unwrap().pause(paused);
                        ResultEvent::Queue(
                            true,
                            paused,
                            if paused {
                                "Queue paused"
                            } else {
                                "Queue active"
                            }
                            .into(),
                        )
                    }
                    Action::Stop => {
                        queue = None;
                        ResultEvent::Queue(false, false, "Queue stopped".into())
                    }
                    _ => ResultEvent::Failed("queue action unavailable".into()),
                };
                let _ = results.send(event);
            }
            Ok(_) => {
                let msg = if raw_session {
                    "reconnect to discover motors after raw transmission"
                } else {
                    "discover motors first"
                };
                let _ = results.send(ResultEvent::Failed(msg.into()));
            }
            Err(TryRecvError::Disconnected) => return Ok(()),
            Err(TryRecvError::Empty) => {}
        }
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Some(q) = &mut queue
            && q.tick(&mut channel, &mut log)?
        {
            queue = None;
            let _ = results.send(ResultEvent::Queue(false, false, "Queue completed".into()));
        }
        match channel.receive(
            queue
                .as_ref()
                .map_or(until(TICK), |q| q.deadline(until(TICK))),
        ) {
            Ok(frame) => log(Traffic::Received(frame)),
            Err(TransportError::Timeout) => {}
            Err(e) => return Err(e),
        }
    }
    let scan = Discovery::scan(&mut channel, true, &mut log)?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let _ = results.send(ResultEvent::Found(scan.candidates().to_vec()));
    let mut reader = Controller::simulated(channel);
    let motors: Vec<_> = scan.candidates().iter().map(|c| c.motor).collect();
    let mut stream: Option<Periodic> = None;
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        match commands.try_recv() {
            Ok(Command::StopStream) => {
                stream = None;
                let _ = results.send(ResultEvent::Streaming(
                    false,
                    "Periodic transmission stopped".into(),
                ));
            }
            Ok(Command::Stream(settings)) => {
                let previous = stream.take();
                let event = if !scan.is_unique_target(settings.motor)
                    || previous
                        .as_ref()
                        .is_some_and(|p| p.settings.motor != settings.motor)
                {
                    ResultEvent::Streaming(false, "Stopped: target changed or ambiguous".into())
                } else {
                    match Periodic::new(settings, &motors) {
                        Ok(p) => {
                            stream = Some(p);
                            ResultEvent::Streaming(true, "Periodic transmission active".into())
                        }
                        Err(e) => ResultEvent::Streaming(false, format!("Stopped: {e}")),
                    }
                };
                let _ = results.send(event);
            }
            Ok(_) if stream.is_some() => {
                let _ = results.send(ResultEvent::Failed(
                    "stop periodic transmission before changing settings".into(),
                ));
            }
            Ok(Command::Enable(m, enabled)) => {
                let event = if !scan.is_unique_target(m) {
                    ResultEvent::Failed("ambiguous target".into())
                } else {
                    match periodic::enable(&mut reader, m, &motors, enabled, &mut log) {
                        Ok(()) => ResultEvent::Streaming(
                            false,
                            format!(
                                "ESC {:03X} {} feedback observed",
                                m.esc.as_raw(),
                                if enabled { "enabled" } else { "disabled" }
                            ),
                        ),
                        Err(e) => ResultEvent::Failed(e.to_string()),
                    }
                };
                let _ = results.send(event);
            }
            Ok(Command::Read(motor, rid)) => {
                if !matches!(rid, 14 | 24 | 36)
                    || !scan
                        .candidates()
                        .iter()
                        .any(|c| c.motor == motor && !c.conflicting_rate)
                {
                    let _ =
                        results.send(ResultEvent::Failed("unavailable target or register".into()));
                    continue;
                }
                let event =
                    match reader.read(motor.read(rid), until(Duration::from_millis(200)), &mut log)
                    {
                        Ok(value) => ResultEvent::Value(motor, rid, value),
                        Err(dm_motor::ReadError::Transport(TransportError::Disconnected)) => {
                            return Err(TransportError::Disconnected);
                        }
                        Err(e) => ResultEvent::Failed(e.to_string()),
                    };
                let _ = results.send(event);
            }
            Ok(Command::ReadBatch(m)) if scan.is_unique_target(m) => {
                let rows = reader.read_batch(
                    m,
                    || cancel.load(Ordering::Acquire) || stop.load(Ordering::Acquire),
                    &mut log,
                );
                let _ = results.send(ResultEvent::Batch(m, rows));
            }
            Ok(Command::WriteBatch(m, edits)) if scan.is_unique_target(m) => {
                let event = match reader.write_batch(
                    m,
                    &edits,
                    || cancel.load(Ordering::Acquire) || stop.load(Ordering::Acquire),
                    &mut log,
                ) {
                    Ok(rows) => ResultEvent::Batch(m, rows),
                    Err(e) => ResultEvent::Failed(e.to_string()),
                };
                let _ = results.send(event);
            }
            Ok(Command::ReadBatch(_) | Command::WriteBatch(_, _)) => {
                let _ = results.send(ResultEvent::Failed("ambiguous register target".into()));
            }
            Ok(Command::SetBandwidth(motor, value)) => {
                let event = if !scan.is_unique_target(motor) {
                    ResultEvent::Failed("conflicting scan results for the write address".into())
                } else {
                    match reader.set_current_bandwidth(
                        motor,
                        value,
                        until(Duration::from_millis(600)),
                        &mut log,
                    ) {
                        Ok(previous) => ResultEvent::Verified(motor, previous, value),
                        Err(e) => ResultEvent::Failed(e.to_string()),
                    }
                };
                let _ = results.send(event);
            }
            Ok(Command::Queue(_)) => {
                let _ = results.send(ResultEvent::Failed("reconnect to use the raw queue".into()));
            }
            Ok(Command::Discover) => {
                let _ = results.send(ResultEvent::Failed("reconnect to start a new scan".into()));
            }
            Err(TryRecvError::Disconnected) => return Ok(()),
            Err(TryRecvError::Empty)
                if stream.as_ref().is_some_and(|s| Instant::now() >= s.next) =>
            {
                let s = stream.as_mut().unwrap();
                let message = match s.tick(&mut reader, &motors, &mut log) {
                    Ok((_, false)) => continue,
                    Ok((_, true)) => "Periodic count completed".into(),
                    Err(dm_motor::ReadError::Transport(TransportError::Disconnected)) => {
                        return Err(TransportError::Disconnected);
                    }
                    Err(e) => format!("Periodic transmission stopped: {e}"),
                };
                stream = None;
                let _ = results.send(ResultEvent::Streaming(false, message));
            }
            Err(TryRecvError::Empty) => match reader.receive(
                stream
                    .as_ref()
                    .map_or(until(TICK), |s| s.next.min(until(TICK))),
            ) {
                Ok(frame) => log(Traffic::Received(frame)),
                Err(TransportError::Timeout) => {}
                Err(e) => return Err(e),
            },
        }
    }
}

struct WhileConnected<'a, C> {
    channel: C,
    stop: &'a AtomicBool,
}
impl<C: Channel> WhileConnected<'_, C> {
    fn check(&self) -> Result<(), TransportError> {
        if self.stop.load(Ordering::Acquire) {
            Err(TransportError::Disconnected)
        } else {
            Ok(())
        }
    }
}
impl<C: Channel> Channel for WhileConnected<'_, C> {
    fn validate_transmit(&self, f: &Frame) -> Result<(), TransportError> {
        self.check()?;
        self.channel.validate_transmit(f)
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        self.check()?;
        self.channel.try_receive()
    }
    fn send(&mut self, f: &Frame, deadline: Instant) -> Result<(), TransportError> {
        self.check()?;
        self.channel.send(f, deadline)
    }
    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        loop {
            self.check()?;
            match self.channel.receive(deadline.min(until(TICK))) {
                Err(TransportError::Timeout) if Instant::now() < deadline => continue,
                result => return result,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discover_read_cancel_and_reconnect_use_separate_sessions() {
        let w = Worker::start(None);
        let result = || w.results.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(matches!(result(), ResultEvent::Connected));
        w.commands.send(Command::Discover).unwrap();
        let ResultEvent::Found(targets) = result() else {
            panic!("discovery")
        };
        assert_eq!(targets.len(), 2);
        for target in targets {
            w.commands.send(Command::Read(target.motor, 14)).unwrap();
            let ResultEvent::Value(m, 14, value) = result() else {
                panic!("read")
            };
            assert_eq!(m, target.motor);
            assert_eq!(
                value,
                if m.esc.as_raw() == 1 {
                    *b"demo"
                } else {
                    *b"test"
                }
            );
        }
        assert!(
            w.records
                .try_iter()
                .any(|r| matches!(r.traffic, Traffic::Submitted(_)))
        );
        drop(w);
        let w = Worker::start(None);
        assert!(matches!(
            w.results.recv_timeout(Duration::from_secs(2)),
            Ok(ResultEvent::Connected)
        ));
        assert!(w.records.try_recv().is_err());
        w.commands.send(Command::Discover).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        drop(w);
    }
}

#[cfg(test)]
mod load_tests {
    use super::*;
    #[test]
    fn full_trace_queue_never_blocks_matching_or_disconnect() {
        let w = Worker::start(None);
        let result = || w.results.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(matches!(result(), ResultEvent::Connected));
        w.commands.send(Command::Discover).unwrap();
        let ResultEvent::Found(targets) = result() else {
            panic!("discovery failed")
        };
        for _ in 0..100 {
            w.commands
                .send(Command::Read(targets[0].motor, 14))
                .unwrap();
            assert!(matches!(result(), ResultEvent::Value(_, 14, _)));
        }
        assert_eq!(w.records.try_iter().count(), 512);
        assert!(w.dropped.load(Ordering::Relaxed) > 0);
        drop(w);
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "requires DM_VCAN_A with a separate dm-tool simulate-vcan peer"]
fn vcan_gui_worker_discovers_and_reads_both_motors() {
    let name = std::env::var("DM_VCAN_A").unwrap();
    let stale = Worker::open(Some(name.clone()), false, Some(0));
    assert!(matches!(
        stale.results.recv_timeout(Duration::from_secs(1)).unwrap(),
        ResultEvent::Closed(_)
    ));
    assert!(stale.records.try_recv().is_err());
    let worker = Worker::start(Some(name));
    let next = || worker.results.recv_timeout(Duration::from_secs(4)).unwrap();
    assert!(matches!(next(), ResultEvent::Connected));
    worker.commands.send(Command::Discover).unwrap();
    let ResultEvent::Found(c) = next() else {
        panic!("no scan result")
    };
    assert_eq!(c.len(), 2);
    for target in c {
        worker
            .commands
            .send(Command::Read(target.motor, 36))
            .unwrap();
        let ResultEvent::Value(m, 36, v) = next() else {
            panic!("no register reply")
        };
        assert_eq!(m, target.motor);
        assert_eq!(v, [m.esc.as_raw() as u8, 0, 0, 0]);
    }
}

#[cfg(test)]
mod integration_tests {
    use super::periodic::Request;
    use super::*;
    #[test]
    fn scheduler_updates_stops_and_reconnects_without_replaying() {
        let w = Worker::open(None, true, None);
        let next = || w.results.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(matches!(next(), ResultEvent::Connected));
        w.commands.send(Command::Discover).unwrap();
        let ResultEvent::Found(found) = next() else {
            panic!()
        };
        let motor = found[0].motor;
        let mut schedule = Schedule {
            motor,
            request: Request::Status,
            interval: Duration::from_millis(5),
            count: None,
        };
        w.commands.send(Command::Stream(schedule)).unwrap();
        assert!(matches!(next(), ResultEvent::Streaming(true, _)));
        std::thread::sleep(Duration::from_millis(30));
        schedule.count = Some(2);
        w.commands.send(Command::Stream(schedule)).unwrap();
        assert!(matches!(next(), ResultEvent::Streaming(true, _)));
        assert!(matches!(next(),ResultEvent::Streaming(false,msg) if msg.contains("completed")));
        w.commands
            .send(Command::Stream(Schedule {
                count: None,
                ..schedule
            }))
            .unwrap();
        assert!(matches!(next(), ResultEvent::Streaming(true, _)));
        w.commands.send(Command::StopStream).unwrap();
        assert!(matches!(next(), ResultEvent::Streaming(false, _)));
        let records: Vec<_> = w.records.try_iter().collect();
        assert!(
            records
                .iter()
                .any(|r| matches!(&r.traffic,Traffic::Submitted(f) if *f==motor.status_request()))
        );
        std::thread::sleep(Duration::from_millis(30));
        assert!(
            !w.records
                .try_iter()
                .any(|r| matches!(r.traffic, Traffic::Submitted(_)))
        );
        drop(w);
        let w = Worker::open(None, true, None);
        assert!(matches!(
            w.results.recv_timeout(Duration::from_secs(1)),
            Ok(ResultEvent::Connected)
        ));
        assert!(w.records.try_recv().is_err());
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "requires DM_VCAN_A with simulate-vcan --distinct-masters running in a separate process"]
fn vcan_batch_and_periodic_velocity() {
    use dm_motor::{GainEdit, RowResult};
    let worker = Worker::open(Some(std::env::var("DM_VCAN_A").unwrap()), false, None);
    let next = || worker.results.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(next(), ResultEvent::Connected));
    worker.commands.send(Command::Discover).unwrap();
    let ResultEvent::Found(found) = next() else {
        panic!()
    };
    let motor = found
        .into_iter()
        .find(|c| c.motor.esc.as_raw() == 17)
        .unwrap()
        .motor;
    worker.commands.send(Command::ReadBatch(motor)).unwrap();
    let ResultEvent::Batch(_, rows) = next() else {
        panic!()
    };
    assert_eq!(rows.len(), 39);
    assert_eq!(
        rows.iter()
            .filter(|r| matches!(r.result, RowResult::Read(_)))
            .count(),
        37
    );
    worker
        .commands
        .send(Command::WriteBatch(
            motor,
            vec![
                GainEdit::new(24, 2000.).unwrap(),
                GainEdit::new(25, 5.).unwrap(),
            ],
        ))
        .unwrap();
    let ResultEvent::Batch(_, rows) = next() else {
        panic!()
    };
    assert!(
        rows.iter()
            .all(|r| matches!(r.result, RowResult::Verified { .. }))
    );
    worker.commands.send(Command::Enable(motor, true)).unwrap();
    assert!(matches!(next(),ResultEvent::Streaming(false,s) if s.contains("enabled feedback")));
    let schedule = Schedule {
        motor,
        request: periodic::Request::Velocity(-2.),
        interval: Duration::from_millis(10),
        count: Some(3),
    };
    worker.commands.send(Command::Stream(schedule)).unwrap();
    assert!(matches!(next(), ResultEvent::Streaming(true, _)));
    assert!(matches!(next(),ResultEvent::Streaming(false,s) if s.contains("completed")));
    let speed = motor.velocity_command(-2., 30.).unwrap();
    assert_eq!(
        worker
            .records
            .try_iter()
            .filter(|r| matches!(&r.traffic,Traffic::Submitted(f) if f==&speed))
            .count(),
        3
    );
    worker.commands.send(Command::Enable(motor, false)).unwrap();
    assert!(matches!(next(),ResultEvent::Streaming(false,s) if s.contains("disabled feedback")));
}

#[cfg(test)]
#[test]
fn raw_queue_pause_resume_stop_and_reconnect() {
    use super::queue::Action;
    let w = Worker::start(None);
    let next = || w.results.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(next(), ResultEvent::Connected));
    let frames = crate::raw::queue("std 42 classic 1 11\nstd 42 classic 1 22").unwrap();
    let last = Arc::new(AtomicUsize::new(0));
    w.commands
        .send(Command::Queue(Action::Start(
            frames,
            2,
            Duration::from_millis(200),
            last.clone(),
        )))
        .unwrap();
    assert!(matches!(next(), ResultEvent::Queue(true, false, _)));
    let first = w.records.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(matches!(first.traffic, Traffic::Submitted(f) if f.data()==[17]));
    w.commands.send(Command::Queue(Action::Pause)).unwrap();
    assert!(matches!(next(), ResultEvent::Queue(true, true, _)));
    std::thread::sleep(Duration::from_millis(220));
    assert_eq!(last.load(Ordering::Relaxed), 1);
    assert!(
        !w.records
            .try_iter()
            .any(|r| matches!(r.traffic, Traffic::Submitted(_)))
    );
    w.commands.send(Command::Queue(Action::Resume)).unwrap();
    assert!(matches!(next(), ResultEvent::Queue(true, false, _)));
    assert!(
        matches!(w.records.recv_timeout(Duration::from_secs(1)).unwrap().traffic, Traffic::Submitted(f) if f.data()==[34])
    );
    w.commands.send(Command::Queue(Action::Stop)).unwrap();
    assert!(matches!(next(), ResultEvent::Queue(false, false, _)));
    w.commands.send(Command::Discover).unwrap();
    assert!(matches!(next(), ResultEvent::Failed(_)));
    drop(w);
    let w = Worker::start(None);
    assert!(matches!(
        w.results.recv_timeout(Duration::from_secs(1)).unwrap(),
        ResultEvent::Connected
    ));
    assert!(w.records.recv_timeout(Duration::from_millis(230)).is_err());
}
