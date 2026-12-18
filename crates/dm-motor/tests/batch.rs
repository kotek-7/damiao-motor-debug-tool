use can::{Channel, Frame, Origin, Reception, StandardId, TransportError};
use dm_motor::{Controller, InvalidValue, Motor, REGISTERS, RegisterWrite, RowResult};
use std::time::Instant;
fn motor() -> Motor {
    Motor {
        esc: StandardId::new(1).unwrap(),
        master: StandardId::new(2).unwrap(),
    }
}
#[derive(Default)]
struct Bus {
    rx: Option<Reception>,
    values: [f32; 5],
    bad: Option<u8>,
    disconnect: Option<u8>,
}
impl Channel for Bus {
    fn send(&mut self, f: &Frame, _: Instant) -> Result<(), TransportError> {
        let mut d = f.data().to_vec();
        let rid = d[3];
        if self.disconnect == Some(rid) {
            return Err(TransportError::Disconnected);
        }
        if self.bad == Some(rid) || rid == 39 {
            return Ok(());
        }
        if (24..=28).contains(&rid) {
            let slot = &mut self.values[usize::from(rid - 24)];
            if d[2] == 0x55 {
                *slot = f32::from_le_bytes(d[4..].try_into().unwrap());
            }
            d[4..].copy_from_slice(&slot.to_le_bytes());
        }
        self.rx = Some(Reception {
            origin: Origin::Bus,
            frame: Frame::classic(motor().master, &d).unwrap(),
            timestamp: None,
        });
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(self.rx.take())
    }
    fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
        self.rx.take().ok_or(TransportError::Timeout)
    }
}
#[test]
fn reads_every_documented_rid_and_keeps_missing_rows() {
    let mut r = Controller::new(Bus::default());
    let rows = r.read_batch(motor(), || false, |_| {});
    assert_eq!(
        rows.iter().map(|r| r.rid).collect::<Vec<_>>(),
        REGISTERS.map(|r| r.rid)
    );
    assert!(matches!(rows[37].result, RowResult::Failed(_)));
    assert!(matches!(rows[38].result, RowResult::Read(_)));
}
#[test]
fn invalid_float_keeps_wire_bytes_and_does_not_abort_other_reads() {
    let bits = f32::from_bits(0x7fc00024);
    let mut reader = Controller::new(Bus {
        values: [bits, 1., 1., 1., 1.],
        ..Default::default()
    });
    let rows = reader.read_batch(motor(), || false, |_| {});
    assert_eq!(rows[24].result, RowResult::InvalidFloat(bits.to_le_bytes()));
    assert_eq!(rows[25].result, RowResult::Read(1f32.to_le_bytes()));
}
#[test]
fn disconnected_and_cancelled_rows_remain_unattempted() {
    let mut r = Controller::new(Bus {
        disconnect: Some(1),
        ..Default::default()
    });
    let rows = r.read_batch(motor(), || false, |_| {});
    assert!(matches!(rows[1].result, RowResult::Failed(_)));
    assert!(rows[2..].iter().all(|r| r.result == RowResult::Skipped));
}
#[test]
fn a_failed_write_does_not_stop_the_others() {
    let writes =
        [(25, "1"), (26, "2"), (27, "3")].map(|(r, v)| RegisterWrite::parse(r, v).unwrap());
    let mut r = Controller::new(Bus {
        bad: Some(26),
        ..Default::default()
    });
    let (m, rows) = r.write_batch(motor(), &writes, || false, |_| {});
    assert_eq!(m, motor());
    assert_eq!(rows[0].result, RowResult::Verified(1f32.to_le_bytes()));
    assert!(matches!(rows[1].result, RowResult::Failed(_)));
    assert_eq!(rows[2].result, RowResult::Verified(3f32.to_le_bytes()));
    let mut i = 0;
    let stop = || {
        i += 1;
        i > 1
    };
    let (_, rows) = r.write_batch(motor(), &writes, stop, |_| {});
    assert!(rows[1..].iter().all(|r| r.result == RowResult::Skipped));
}

/// Applies an ID change before answering, so the reply carries the new IDs.
struct Renaming {
    motor: Motor,
    rx: Option<Reception>,
}
impl Channel for Renaming {
    fn send(&mut self, f: &Frame, _: Instant) -> Result<(), TransportError> {
        let mut d = f.data().to_vec();
        let id = |d: &[u8]| StandardId::new(u16::from_le_bytes([d[0], d[1]])).unwrap();
        if id(&d) != self.motor.esc {
            return Ok(());
        }
        match (d[2], d[3]) {
            (0x55, 7) => self.motor.master = id(&d[4..]),
            (0x55, 8) => self.motor.esc = id(&d[4..]),
            (_, 7) => d[4..6].copy_from_slice(&self.motor.master.as_raw().to_le_bytes()),
            (_, 8) => d[4..6].copy_from_slice(&self.motor.esc.as_raw().to_le_bytes()),
            _ => {}
        }
        d[..2].copy_from_slice(&self.motor.esc.as_raw().to_le_bytes());
        self.rx = Some(Reception {
            origin: Origin::Bus,
            frame: Frame::classic(self.motor.master, &d).unwrap(),
            timestamp: None,
        });
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(self.rx.take())
    }
    fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
        self.rx.take().ok_or(TransportError::Timeout)
    }
}
#[test]
fn id_changes_are_followed_within_one_batch() {
    let mut r = Controller::new(Renaming {
        motor: motor(),
        rx: None,
    });
    let writes = [(8, "5"), (7, "21"), (35, "4")].map(|(r, v)| RegisterWrite::parse(r, v).unwrap());
    let (m, rows) = r.write_batch(motor(), &writes, || false, |_| {});
    assert_eq!((m.esc.as_raw(), m.master.as_raw()), (5, 21));
    assert_eq!(rows[0].result, RowResult::Verified([5, 0, 0, 0]));
    assert_eq!(rows[1].result, RowResult::Verified([21, 0, 0, 0]));
    assert_eq!(rows[2].result, RowResult::Acknowledged([4, 0, 0, 0]));
}

#[test]
fn values_are_checked_against_the_register_table() {
    for (rid, text, expected) in [
        (36, "1", InvalidValue::ReadOnly),
        (200, "1", InvalidValue::ReadOnly),
        (10, "1.5", InvalidValue::NotANumber),
        (24, "", InvalidValue::NotANumber),
        (26, "NaN", InvalidValue::OutOfRange),
        (25, "-1", InvalidValue::OutOfRange),
        (24, "99", InvalidValue::OutOfRange),
        (10, "8", InvalidValue::OutOfRange),
        (8, "2048", InvalidValue::OutOfRange),
    ] {
        assert_eq!(
            RegisterWrite::parse(rid, text),
            Err(expected),
            "{rid} {text}"
        );
    }
    let write = RegisterWrite::parse(5, " -2 ").unwrap();
    assert_eq!((write.rid(), write.raw()), (5, (-2f32).to_le_bytes()));
}

#[test]
fn text_keeps_versions_readable() {
    let text = |rid, raw| dm_motor::Register::find(rid).unwrap().text(raw);
    assert_eq!(text(14, *b"6620"), "6620");
    assert_eq!(text(36, [b'2', 0, 0, 0]), "2");
    assert_eq!(text(14, [0xff, 0, 0, 0]), "255");
    assert_eq!(text(20, 19.5f32.to_le_bytes()), "19.5");
}
