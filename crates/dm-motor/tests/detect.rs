use can::{Channel, Frame, Id, Origin, Reception, StandardId, TransportError};
use dm_motor::v0::{DeviceInfo, FLAG_BOOT, Message, Pair};
use dm_motor::{Controller, Motor, Protocol, Side};
use std::{collections::VecDeque, time::Instant};

fn id(raw: u16) -> StandardId {
    StandardId::new(raw).unwrap()
}
const MOTOR: Motor = Motor {
    esc: StandardId::new(1).unwrap(),
    master: StandardId::ZERO,
};

/// Answers each request at once; an empty queue times out without waiting.
struct Bus<F> {
    respond: F,
    queue: VecDeque<Reception>,
    sent: Vec<Frame>,
}
impl<F: FnMut(&Frame) -> Vec<Frame>> Channel for Bus<F> {
    fn send(&mut self, frame: &Frame, _: Instant) -> Result<(), TransportError> {
        self.sent.push(frame.clone());
        let replies = (self.respond)(frame);
        self.queue
            .extend(replies.into_iter().map(|frame| Reception {
                origin: Origin::Bus,
                frame,
                timestamp: None,
            }));
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(None)
    }
    fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
        self.queue.pop_front().ok_or(TransportError::Timeout)
    }
}

fn detect(respond: impl FnMut(&Frame) -> Vec<Frame>) -> (Protocol, Vec<Frame>) {
    let mut bus = Controller::new(Bus {
        respond,
        queue: VecDeque::new(),
        sent: vec![],
    });
    let detection = bus.detect(MOTOR, |_| {}).unwrap();
    assert_eq!(detection.motor, MOTOR);
    (detection.protocol, bus.channel().sent.clone())
}

fn info(application: u32) -> DeviceInfo {
    DeviceInfo {
        hardware: 0x0100_0000,
        bootloader: 0x0201_0000,
        application,
        hardware_info: "HW".into(),
        device_info: "DEV".into(),
    }
}
fn reply_bytes(source: Pair, flags: u16, application: u32) -> Vec<u8> {
    Message {
        flags,
        source,
        destination: Pair(3, 1),
        set: 0,
        command: 1,
        payload: info(application).encode(),
    }
    .encode()
    .unwrap()
}
fn frames(raw: u16, bytes: &[u8]) -> Vec<Frame> {
    bytes
        .chunks(8)
        .map(|c| Frame::classic(id(raw), c).unwrap())
        .collect()
}
fn hex(frame: &Frame) -> String {
    let Id::Standard(id) = frame.id() else {
        unreachable!()
    };
    let data: Vec<_> = frame.data().iter().map(|b| format!("{b:02X}")).collect();
    format!("{:03X} {}", id.as_raw(), data.join(" "))
}
fn destination(frame: &Frame) -> Option<Pair> {
    let data = frame.data();
    (frame.id() != Id::Standard(id(0x7ff)) && data.len() == 8)
        .then(|| Pair(data[4] >> 4, data[4] & 15))
}
/// The legacy motor of this test answers its version registers on `master`.
fn legacy(rids: &'static [u8], master: u16) -> impl Fn(&Frame) -> Vec<Frame> {
    move |f| match *f.data() {
        [1, 0, 0x33, rid, ..] if f.id() == Id::Standard(id(0x7ff)) && rids.contains(&rid) => {
            vec![Frame::classic(id(master), &[1, 0, 0x33, rid, b'6', b'6', b'2', b'0']).unwrap()]
        }
        _ => vec![],
    }
}

#[test]
fn a_legacy_motor_is_probed_in_dmtool_order_and_confirmed_by_both_versions() {
    let (protocol, sent) = detect(legacy(&[14, 37], 0));
    assert_eq!(
        protocol,
        Protocol::Legacy {
            application: *b"6620",
            bootloader: *b"6620"
        }
    );
    let sent: Vec<_> = sent.iter().map(hex).collect();
    assert_eq!(
        sent,
        [
            "771 5A 20 10 31 10 00 01 CF",
            "771 5A 20 10 31 20 00 01 11",
            "771 5A 20 10 31 21 00 01 BA",
            "7FE 5A 20 10 31 10 00 01 CF",
            "7FF 01 00 33 0E 00 00 00 00",
            "7FF 01 00 33 25 00 00 00 00",
        ]
    );
}

#[test]
fn one_legacy_version_alone_leaves_the_protocol_undetermined() {
    let (only_14, _) = detect(legacy(&[14], 0));
    assert_eq!(
        only_14,
        Protocol::Undetermined {
            application: Some(*b"6620"),
            bootloader: None
        }
    );
    let (only_37, _) = detect(legacy(&[37], 0));
    assert_eq!(
        only_37,
        Protocol::Undetermined {
            application: None,
            bootloader: Some(*b"6620")
        }
    );
    let (silent, _) = detect(|_| vec![]);
    assert_eq!(
        silent,
        Protocol::Undetermined {
            application: None,
            bootloader: None
        }
    );
}

#[test]
fn legacy_replies_on_another_master_id_are_not_accepted() {
    let (protocol, _) = detect(legacy(&[14, 37], 2));
    assert!(matches!(
        protocol,
        Protocol::Undetermined {
            application: None,
            bootloader: None
        }
    ));
}

/// The motor answers only the destination pair it owns.
fn v0_at(owned: Pair) -> impl Fn(&Frame) -> Vec<Frame> {
    move |f| {
        if f.id() == Id::Standard(id(0x771)) && destination(f) == Some(owned) {
            frames(0x7b1, &reply_bytes(owned, 0, 0x0302_0005))
        } else {
            vec![]
        }
    }
}

#[test]
fn v0_answers_at_each_normal_destination() {
    for (attempts, owned) in [Pair(1, 0), Pair(2, 0), Pair(2, 1)].into_iter().enumerate() {
        let (protocol, sent) = detect(v0_at(owned));
        assert_eq!(
            protocol,
            Protocol::V0 {
                side: Side::Normal(owned),
                info: info(0x0302_0005)
            }
        );
        assert_eq!(sent.len(), attempts + 1);
    }
}

#[test]
fn a_reply_must_come_from_the_queried_pair() {
    let respond = |f: &Frame| {
        if f.id() == Id::Standard(id(0x771)) {
            frames(0x7b1, &reply_bytes(Pair(2, 1), 0, 1))
        } else {
            vec![]
        }
    };
    let (protocol, sent) = detect(respond);
    assert!(matches!(
        protocol,
        Protocol::V0 {
            side: Side::Normal(Pair(2, 1)),
            ..
        }
    ));
    assert_eq!(sent.len(), 3);
}

#[test]
fn a_bootloader_answers_only_with_the_boot_flag() {
    let boot = |flags| {
        move |f: &Frame| {
            if f.id() == Id::Standard(id(0x7fe)) {
                frames(0x7fd, &reply_bytes(Pair(0, 0), flags, u32::MAX))
            } else {
                legacy(&[14, 37], 0)(f)
            }
        }
    };
    let (protocol, sent) = detect(boot(FLAG_BOOT));
    let Protocol::V0 {
        side: Side::Boot,
        info,
    } = protocol
    else {
        panic!("{protocol:?}")
    };
    assert!(info.without_application());
    assert_eq!(sent.len(), 4);
    let (protocol, _) = detect(boot(0));
    assert!(matches!(protocol, Protocol::Legacy { .. }));
}

/// A V0 motor whose replies are distorted on the way; it also answers the
/// legacy version registers.
fn distorted(edit: impl Fn(Vec<u8>) -> Vec<Frame>) -> Protocol {
    detect(move |f| {
        if f.id() == Id::Standard(id(0x771)) && destination(f) == Some(Pair(1, 0)) {
            edit(reply_bytes(Pair(1, 0), 0, 7))
        } else {
            legacy(&[14, 37], 0)(f)
        }
    })
    .0
}

#[test]
fn damaged_v0_replies_are_rejected() {
    let crc = distorted(|mut b| {
        b[30] ^= 1;
        frames(0x7b1, &b)
    });
    assert!(matches!(crc, Protocol::Legacy { .. }), "{crc:?}");
    let missing = distorted(|b| {
        let mut f = frames(0x7b1, &b);
        f.remove(3);
        f
    });
    assert!(matches!(missing, Protocol::Legacy { .. }), "{missing:?}");
    let repeated = distorted(|b| {
        let mut f = frames(0x7b1, &b);
        f.insert(2, f[2].clone());
        f
    });
    assert!(matches!(repeated, Protocol::Legacy { .. }), "{repeated:?}");
    let other_motor = distorted(|b| frames(0x7b2, &b));
    assert!(
        matches!(other_motor, Protocol::Legacy { .. }),
        "{other_motor:?}"
    );
}

#[test]
fn a_reply_following_another_message_or_repeated_whole_is_accepted() {
    let unrelated = Message::request(Pair(1, 0), 0, 8, &[]).encode().unwrap();
    let after = distorted(|b| frames(0x7b1, &[unrelated.clone(), b].concat()));
    assert!(matches!(after, Protocol::V0 { .. }), "{after:?}");
    let twice = distorted(|b| frames(0x7b1, &[b.clone(), b].concat()));
    assert!(matches!(twice, Protocol::V0 { .. }), "{twice:?}");
    let shared_ids = distorted(|b| {
        let mut f = frames(0x7b1, &b);
        f[1] = Frame::classic(id(0x7fe), f[1].data()).unwrap();
        f
    });
    assert!(matches!(shared_ids, Protocol::V0 { .. }), "{shared_ids:?}");
}

#[test]
fn a_short_device_info_is_not_v0() {
    let short = distorted(|_| {
        let reply = Message {
            flags: 0,
            source: Pair(1, 0),
            destination: Pair(3, 1),
            set: 0,
            command: 1,
            payload: vec![0; 43],
        };
        frames(0x7b1, &reply.encode().unwrap())
    });
    assert!(matches!(short, Protocol::Legacy { .. }), "{short:?}");
}
