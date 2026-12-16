use can::{Channel, Frame, Origin, Reception, StandardId, TransportError};
use dm_motor::{Controller, Discovery, Motor, ReadError};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

fn motor(esc: u16, master: u16) -> Motor {
    Motor {
        esc: StandardId::new(esc).unwrap(),
        master: StandardId::new(master).unwrap(),
    }
}
fn reply(m: Motor, rid: u8, value: u8, origin: Origin) -> Reception {
    let mut bytes = m.read(rid).request().data().to_vec();
    bytes[4] = value;
    Reception {
        frame: Frame::classic(m.master, &bytes).unwrap(),
        origin,
    }
}
#[derive(Default)]
struct Script {
    frames: VecDeque<Result<Reception, TransportError>>,
}
impl Channel for Script {
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(None)
    }
    fn send(&mut self, _: &Frame, _: Instant) -> Result<(), TransportError> {
        Ok(())
    }
    fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
        self.frames
            .pop_front()
            .unwrap_or(Err(TransportError::Timeout))
    }
}
fn limit() -> Instant {
    Instant::now() + Duration::from_secs(1)
}

#[test]
fn controller_records_echo_other_target_and_wrong_rid_but_only_accepts_the_bus_reply() {
    let m = motor(17, 2);
    let frames = [
        reply(m, 14, 9, Origin::OwnEcho),
        reply(m, 14, 8, Origin::LocalPeer),
        reply(motor(1, 2), 14, 7, Origin::Bus),
        reply(m, 13, 6, Origin::Bus),
        reply(m, 14, 5, Origin::Bus),
    ];
    let mut controller = Controller::new(Script {
        frames: frames.map(Ok).into(),
    });
    let mut log = vec![];
    assert_eq!(
        controller
            .read(m.read(14), limit(), |t| log.push(t))
            .unwrap(),
        [5, 0, 0, 0]
    );
    assert_eq!(log.len(), 6);
}
#[test]
fn timeout_quarantines_only_the_unresolved_key_and_logs_late_data() {
    let m = motor(1, 2);
    let mut controller = Controller::simulated(Script {
        frames: [
            Err(TransportError::Timeout),
            Ok(reply(m, 14, 9, Origin::LocalPeer)),
            Ok(reply(m, 13, 4, Origin::LocalPeer)),
        ]
        .into(),
    });
    assert!(matches!(
        controller.read(m.read(14), limit(), |_| {}),
        Err(ReadError::Transport(TransportError::Timeout))
    ));
    assert!(matches!(
        controller.read(m.read(14), limit(), |_| panic!("retried an unresolved key")),
        Err(ReadError::UnresolvedPreviousRead)
    ));
    let mut count = 0;
    assert_eq!(
        controller
            .read(m.read(13), limit(), |_| count += 1)
            .unwrap(),
        [4, 0, 0, 0]
    );
    assert_eq!(count, 3);
}
#[test]
fn disconnect_invalidates_session_and_expired_request_emits_nothing() {
    let m = motor(0, 0);
    let mut controller = Controller::new(Script {
        frames: [Err(TransportError::Disconnected)].into(),
    });
    assert!(matches!(
        controller.read(m.read(14), Instant::now(), |_| panic!()),
        Err(ReadError::Transport(TransportError::Timeout))
    ));
    assert!(matches!(
        controller.read(m.read(14), limit(), |_| {}),
        Err(ReadError::Transport(TransportError::Disconnected))
    ));
    assert!(matches!(
        controller.read(m.read(13), limit(), |_| panic!()),
        Err(ReadError::Transport(TransportError::Disconnected))
    ));
}
#[test]
fn scan_bounds_duplicates_collisions_and_conflicting_rate() {
    let probes: Vec<_> = Discovery::requests().collect();
    assert_eq!(probes.len(), 128);
    assert_eq!(probes[0].data(), [0, 0, 0x33, 35, 0, 0, 0, 0]);
    assert_eq!(probes[127].data(), [127, 0, 0x33, 35, 0, 0, 0, 0]);
    let mut scan = Discovery::default();
    assert!(scan.candidates().is_empty());
    for (esc, master, rid, rate) in [
        (128, 0, 35, 0),
        (1, 0, 14, 0),
        (17, 2, 35, 1),
        (17, 2, 35, 1),
        (17, 2, 35, 2),
        (17, 3, 35, 1),
    ] {
        scan.observe(&reply(motor(esc, master), rid, rate, Origin::Bus).frame);
    }
    assert_eq!(scan.candidates().len(), 2);
    assert!(!scan.is_unique_target(motor(17, 2)));
    assert!(!scan.is_unique_target(motor(17, 3)));
    let mut clean = Discovery::default();
    clean.observe(&reply(motor(17, 2), 35, 1, Origin::Bus).frame);
    assert!(clean.is_unique_target(motor(17, 2)));
    assert!(!clean.is_unique_target(motor(17, 3)));
    assert!(scan.candidates()[0].conflicting_rate);
    assert_eq!(scan.candidates()[1].motor, motor(17, 3));
}

#[test]
fn queued_duplicate_cannot_complete_the_next_read() {
    struct MotorBus(VecDeque<Reception>, u8);
    impl Channel for MotorBus {
        fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
            Ok(self.0.pop_front())
        }
        fn send(&mut self, _: &Frame, _: Instant) -> Result<(), TransportError> {
            self.1 += 1;
            let r = reply(motor(1, 2), 14, self.1, Origin::Bus);
            self.0.extend([r.clone(), r]);
            Ok(())
        }
        fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
            self.0.pop_front().ok_or(TransportError::Timeout)
        }
    }
    let mut c = Controller::new(MotorBus(VecDeque::new(), 0));
    let r = motor(1, 2).read(14);
    assert_eq!(c.read(r, limit(), |_| {}).unwrap()[0], 1);
    assert_eq!(c.read(r, limit(), |_| {}).unwrap()[0], 2);
}
