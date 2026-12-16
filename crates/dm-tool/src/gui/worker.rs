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
    Read(Motor, u8),
    SetBandwidth(Motor, CurrentBandwidth),
}
pub(super) enum ResultEvent {
    Connected,
    Found(Vec<Candidate>),
    Value(Motor, u8, [u8; 4]),
    Verified(Motor, [u8; 4], CurrentBandwidth),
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
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Worker {
    pub fn start(vcan: Option<String>) -> Self {
        let (commands, rx) = mpsc::sync_channel(1);
        let (tx, results) = mpsc::channel();
        let (trace, records) = mpsc::sync_channel(512);
        let dropped = Arc::new(AtomicUsize::new(0));
        let lost = Arc::clone(&dropped);
        let closed = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&closed);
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
                None => run(Simulator::default(), &rx, &tx, &stop, log),
                #[cfg(target_os = "linux")]
                Some(name) => {
                    (|| run(can::Connection::open_virtual(&name)?, &rx, &tx, &stop, log))()
                }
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
            thread: Some(thread),
        }
    }
}

const TICK: Duration = Duration::from_millis(10);
fn until(interval: Duration) -> Instant {
    Instant::now() + interval
}

fn run<C: Channel>(
    mut channel: C,
    commands: &Receiver<Command>,
    results: &mpsc::Sender<ResultEvent>,
    stop: &AtomicBool,
    mut log: impl FnMut(Traffic),
) -> Result<(), TransportError> {
    let _ = results.send(ResultEvent::Connected);
    // The first operation on a fresh simulated channel is discovery. No old
    // command or result queue survives disconnect/reconnect.
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        match commands.try_recv() {
            Ok(Command::Discover) => break,
            Ok(Command::Read(..) | Command::SetBandwidth(..)) => {
                let _ = results.send(ResultEvent::Failed("discover motors first".into()));
            }
            Err(TryRecvError::Disconnected) => return Ok(()),
            Err(TryRecvError::Empty) => {}
        }
        match channel.receive(until(TICK)) {
            Ok(frame) => log(Traffic::Received(frame)),
            Err(TransportError::Timeout) => {}
            Err(e) => return Err(e),
        }
    }
    let mut channel = WhileConnected { channel, stop };
    let scan = Discovery::scan(&mut channel, true, &mut log)?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let _ = results.send(ResultEvent::Found(scan.candidates().to_vec()));
    let mut reader = Controller::simulated(channel);
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        match commands.try_recv() {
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
            Ok(Command::Discover) => {
                let _ = results.send(ResultEvent::Failed("reconnect to start a new scan".into()));
            }
            Err(TryRecvError::Disconnected) => return Ok(()),
            Err(TryRecvError::Empty) => match reader.receive(until(TICK)) {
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
