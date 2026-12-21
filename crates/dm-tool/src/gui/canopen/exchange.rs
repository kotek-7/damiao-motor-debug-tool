//! CANopen exchanges run by the channel worker, one at a time.
use can::Channel;
use dm_motor::{
    Controller, Traffic,
    canopen::{Dictionary, Node, Pdo, PdoConfig, PdoError, SDO_TIMEOUT, SdoError, Transfer},
};

pub(in crate::gui) enum Request {
    /// Read entries in order. Every entry is attempted.
    Read(Node, Vec<(u16, u8)>),
    /// Write entries in order and stop at the first failure.
    Write(Node, Vec<(u16, u8, Vec<u8>)>),
    /// Upload 0x1021 Store EDS.
    ReadEds(Node),
    #[cfg(target_os = "linux")]
    DisableMotors(Vec<Node>),
    ReadPdo(Node, Pdo),
    ApplyPdo(Node, Pdo, PdoConfig),
}

pub(in crate::gui) type Entry = (u16, u8);

pub(in crate::gui) enum Reply {
    Read(Node, Vec<(Entry, Result<Vec<u8>, SdoError>)>),
    Written {
        node: Node,
        written: Vec<(Entry, Vec<u8>)>,
        failure: Option<(Entry, SdoError)>,
    },
    Eds(Node, Result<Dictionary, String>),
    Pdo(Node, Pdo, Result<(PdoConfig, u32), PdoError>),
    #[cfg(target_os = "linux")]
    Disabled(Vec<Node>),
    Applied {
        node: Node,
        pdo: Pdo,
        sent: PdoConfig,
        result: Result<PdoConfig, PdoError>,
        recovery: Option<Result<(PdoConfig, u32), PdoError>>,
    },
}

impl Request {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Read(..) => "Reading over SDO",
            Self::Write(..) => "Writing over SDO",
            Self::ReadEds(_) => "Reading the EDS from the node",
            #[cfg(target_os = "linux")]
            Self::DisableMotors(_) => "Disabling CANopen motors",
            Self::ReadPdo(..) => "Reading the PDO mapping",
            Self::ApplyPdo(..) => "Applying the PDO mapping",
        }
    }
}

pub(in crate::gui) fn execute<C: Channel>(
    request: Request,
    bus: &mut Controller<C>,
    trace: impl FnMut(Traffic) + Copy,
) -> Reply {
    match request {
        Request::Read(node, entries) => {
            let rows = entries
                .into_iter()
                .map(|(index, sub)| {
                    let transfer = Transfer::upload(node, index, sub);
                    ((index, sub), bus.sdo(transfer, SDO_TIMEOUT, trace))
                })
                .collect();
            Reply::Read(node, rows)
        }
        Request::Write(node, writes) => {
            let mut written = vec![];
            let mut failure = None;
            for (index, sub, data) in writes {
                let transfer = Transfer::download(node, index, sub, data.clone());
                match bus.sdo(transfer, SDO_TIMEOUT, trace) {
                    Ok(_) => written.push(((index, sub), data)),
                    Err(e) => {
                        failure = Some(((index, sub), e));
                        break;
                    }
                }
            }
            Reply::Written {
                node,
                written,
                failure,
            }
        }
        Request::ReadEds(node) => {
            let transfer = Transfer::upload(node, 0x1021, 0);
            let result = bus
                .sdo(transfer, SDO_TIMEOUT, trace)
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    let text = String::from_utf8_lossy(&bytes);
                    Dictionary::parse(&text).map_err(|e| e.to_string())
                });
            Reply::Eds(node, result)
        }
        #[cfg(target_os = "linux")]
        Request::DisableMotors(nodes) => {
            let timeout = std::time::Duration::from_millis(450) / nodes.len().max(1) as u32;
            let acknowledged = nodes
                .into_iter()
                .filter(|node| {
                    let disable = Transfer::download(*node, 0x2002, 1, 2u32.to_le_bytes().to_vec());
                    bus.sdo(disable, timeout, trace).is_ok()
                })
                .collect();
            Reply::Disabled(acknowledged)
        }
        Request::ReadPdo(node, pdo) => {
            Reply::Pdo(node, pdo, bus.read_pdo(node, pdo, SDO_TIMEOUT, trace))
        }
        Request::ApplyPdo(node, pdo, sent) => {
            let result = bus.apply_pdo(node, pdo, &sent, SDO_TIMEOUT, trace);
            let recovery = match &result {
                Err(PdoError::Step { .. } | PdoError::Length { .. }) => {
                    Some(bus.read_pdo(node, pdo, SDO_TIMEOUT, trace))
                }
                _ => None,
            };
            Reply::Applied {
                recovery,
                node,
                pdo,
                sent,
                result,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::worker::{Command, ResultEvent, Schedule, Transmit, Worker},
        simulator::Profile,
    };
    use can::Origin;
    use dm_motor::{
        Feedback, Setpoint,
        canopen::{AbortCode, Direction, Mapped, NmtCommand, NmtState, heartbeat},
    };
    use dm_motor_sim::Loopback;
    use std::time::{Duration, Instant};

    fn node(id: u8) -> Node {
        Node::new(id).unwrap()
    }
    fn open() -> Worker {
        let worker = Worker::open_channel(
            Loopback::new(Profile::Canopen.build_bus()),
            true,
            Instant::now(),
        );
        wait(&worker, |e| {
            matches!(e, ResultEvent::Connected).then_some(())
        });
        worker
    }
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
    fn exchange(worker: &Worker, request: Request) -> Reply {
        worker.commands.send(Command::Canopen(request)).unwrap();
        wait(worker, |e| match e {
            ResultEvent::Canopen(reply) => Some(reply),
            _ => None,
        })
    }
    fn read(worker: &Worker, n: u8, index: u16, sub: u8) -> Result<Vec<u8>, SdoError> {
        match exchange(worker, Request::Read(node(n), vec![(index, sub)])) {
            Reply::Read(_, mut rows) => rows.remove(0).1,
            _ => unreachable!(),
        }
    }
    fn write(worker: &Worker, n: u8, index: u16, sub: u8, data: &[u8]) -> Result<(), SdoError> {
        let request = Request::Write(node(n), vec![(index, sub, data.to_vec())]);
        match exchange(worker, request) {
            Reply::Written { failure: None, .. } => Ok(()),
            Reply::Written {
                failure: Some((_, e)),
                ..
            } => Err(e),
            _ => unreachable!(),
        }
    }
    fn aborted(code: u32) -> Result<(), SdoError> {
        Err(SdoError::Aborted(AbortCode(code)))
    }

    #[test]
    fn one_two_four_byte_and_segmented_values_round_trip() {
        let worker = open();
        for (index, value) in [
            (0x6060, vec![0xfd]),
            (0x6040, vec![0x34, 0x12]),
            (0x607a, (-100_000i32).to_le_bytes().to_vec()),
            (0x2001, b"a label longer than seven bytes".to_vec()),
        ] {
            write(&worker, 2, index, 0, &value).unwrap();
            assert_eq!(read(&worker, 2, index, 0).unwrap(), value, "{index:04X}");
        }
        assert_eq!(read(&worker, 3, 0x2001, 0).unwrap(), b"simulated motor");
        match exchange(&worker, Request::ReadEds(node(3))) {
            Reply::Eds(_, Ok(d)) => assert!(d.entry(0x2002, 7).is_some()),
            _ => panic!("EDS not read"),
        }
    }

    #[test]
    fn aborts_and_timeouts_are_reported() {
        let worker = open();
        assert_eq!(
            read(&worker, 2, 0x3000, 0).unwrap_err(),
            SdoError::Aborted(AbortCode(0x0602_0000))
        );
        assert_eq!(write(&worker, 2, 0x1000, 0, &[0; 4]), aborted(0x0601_0002));
        assert_eq!(write(&worker, 2, 0x6040, 0, &[0; 4]), aborted(0x0607_0012));
        assert_eq!(read(&worker, 9, 0x1000, 0).unwrap_err(), SdoError::Timeout);
        assert_eq!(
            read(&worker, 2, 0x1000, 0).unwrap(),
            0x0002_0192u32.to_le_bytes()
        );
    }

    /// The states the heartbeats report after `since`.
    fn states(worker: &Worker, since: Duration) -> Vec<(Node, NmtState)> {
        let mut seen: Vec<(Node, NmtState)> = vec![];
        let end = Instant::now() + Duration::from_millis(300);
        while Instant::now() < end {
            for record in worker.records.try_iter() {
                let Traffic::Received(rx) = record.traffic else {
                    continue;
                };
                if record.elapsed < since || rx.origin == Origin::OwnEcho {
                    continue;
                }
                if let Some((n, state)) = heartbeat(&rx.frame) {
                    seen.retain(|(m, _)| *m != n);
                    seen.push((n, state));
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        seen.sort();
        seen
    }

    #[test]
    fn nmt_reaches_one_node_or_every_node() {
        let worker = open();
        for n in [2, 3] {
            write(&worker, n, 0x1017, 0, &50u16.to_le_bytes()).unwrap();
        }
        let send = |command: NmtCommand, target: Option<Node>| {
            let since = worker.elapsed();
            worker
                .transmit
                .send(Transmit::Once(vec![command.frame(target)]))
                .unwrap();
            since
        };
        let since = send(NmtCommand::Stop, Some(node(2)));
        assert_eq!(
            states(&worker, since),
            [
                (node(2), NmtState::Stopped),
                (node(3), NmtState::PreOperational)
            ]
        );
        assert_eq!(read(&worker, 2, 0x1000, 0).unwrap_err(), SdoError::Timeout);
        let since = send(NmtCommand::Start, None);
        assert_eq!(
            states(&worker, since),
            [
                (node(2), NmtState::Operational),
                (node(3), NmtState::Operational)
            ]
        );
        let since = send(NmtCommand::ResetCommunication, Some(node(3)));
        assert_eq!(
            states(&worker, since),
            [
                (node(2), NmtState::Operational),
                (node(3), NmtState::BootUp)
            ],
            "node 3 restarts with its heartbeat time reset to 1 s"
        );
    }

    #[test]
    fn sdo_replies_and_motor_feedback_stay_apart() {
        let worker = open();
        worker.commands.send(Command::Discover).unwrap();
        let found = wait(&worker, |e| match e {
            ResultEvent::Found(found) => Some(found),
            _ => None,
        });
        assert_eq!(found.len(), 1, "CANopen nodes are not motors");
        let motor = found[0].motor;
        let enable = motor
            .action(dm_motor::Mode::Velocity, dm_motor::Action::Enable)
            .unwrap();
        let limits = dm_motor::Limits::new(12.5, 30., 10., 0., 0.);
        let setpoint = motor
            .command(Setpoint::Velocity { velocity: 1. }, limits)
            .unwrap();
        worker.transmit.send(Transmit::Once(vec![enable])).unwrap();
        let schedule = Schedule {
            frame: setpoint,
            interval: Duration::from_millis(1),
            count: None,
        };
        worker
            .transmit
            .send(Transmit::Periodic(Some(schedule)))
            .unwrap();
        let end = Instant::now() + Duration::from_millis(200);
        while Instant::now() < end {
            assert_eq!(
                read(&worker, 2, 0x1018, 2).unwrap(),
                0x3520u32.to_le_bytes()
            );
        }
        worker.transmit.send(Transmit::Periodic(None)).unwrap();
        let feedback = worker.records.try_iter().filter(|r| match &r.traffic {
            Traffic::Received(rx) => Feedback::decode(&rx.frame, &[motor]).is_ok(),
            Traffic::Submitted(_) => false,
        });
        assert!(feedback.count() > 20);
    }

    fn pdo() -> Pdo {
        Pdo {
            direction: Direction::Transmit,
            number: 2,
        }
    }
    fn mapping(entries: &[(u16, u8)]) -> PdoConfig {
        PdoConfig {
            enabled: true,
            entries: entries
                .iter()
                .map(|&(index, bits)| Mapped {
                    index,
                    sub: 0,
                    bits,
                })
                .collect(),
        }
    }

    #[test]
    fn eight_bytes_apply_and_read_back_in_order() {
        let worker = open();
        let config = mapping(&[(0x606c, 32), (0x6041, 16), (0x6077, 16)]);
        let reply = exchange(&worker, Request::ApplyPdo(node(2), pdo(), config.clone()));
        let Reply::Applied { result, .. } = reply else {
            unreachable!()
        };
        assert_eq!(result.unwrap(), config);
        match exchange(&worker, Request::ReadPdo(node(2), pdo())) {
            Reply::Pdo(_, _, Ok((read, cob_id))) => {
                assert_eq!(read, config);
                assert_eq!(cob_id, 0x282);
            }
            _ => panic!("PDO not read"),
        }
        let untouched = exchange(&worker, Request::ReadPdo(node(3), pdo()));
        assert!(
            matches!(untouched, Reply::Pdo(_, _, Ok((c, _))) if !c.enabled && c.entries.is_empty())
        );
    }

    #[test]
    fn more_than_eight_bytes_are_refused_before_sending() {
        let worker = open();
        let config = mapping(&[(0x606c, 32), (0x6064, 32), (0x6041, 16)]);
        let before = worker.records.try_iter().count();
        let reply = exchange(&worker, Request::ApplyPdo(node(2), pdo(), config));
        let Reply::Applied { result, .. } = reply else {
            unreachable!()
        };
        assert!(matches!(result, Err(PdoError::TooLong(t)) if t.bits == 80));
        let sent = worker.records.try_iter().filter(|r| {
            matches!(&r.traffic, Traffic::Submitted(f) if f.id() == can::Id::Standard(node(2).cob(0x600)))
        });
        assert_eq!(sent.count(), 0, "{before} records before");
    }
}
