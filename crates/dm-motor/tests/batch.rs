use can::{Channel, Frame, Origin, Reception, StandardId, TransportError};
use dm_motor::{BULK_RIDS, Controller, GainEdit, Motor, RowResult};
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
    assert_eq!(rows.iter().map(|r| r.rid).collect::<Vec<_>>(), BULK_RIDS);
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
    let edits = [
        GainEdit::new(25, 1.).unwrap(),
        GainEdit::new(26, 2.).unwrap(),
        GainEdit::new(27, 3.).unwrap(),
    ];
    let mut r = Controller::new(Bus {
        bad: Some(26),
        ..Default::default()
    });
    let rows = r.write_batch(motor(), &edits, || false, |_| {}).unwrap();
    assert!(matches!(rows[0].result, RowResult::Verified { .. }));
    assert!(matches!(rows[1].result, RowResult::Failed(_)));
    assert_eq!(rows[2].result, RowResult::Skipped);
    let mut i = 0;
    let rows = r
        .write_batch(
            motor(),
            &edits,
            || {
                i += 1;
                i > 1
            },
            |_| {},
        )
        .unwrap();
    assert!(rows[1..].iter().all(|r| r.result == RowResult::Skipped));
}
#[test]
fn rejects_read_only_invalid_and_duplicate_edits_before_send() {
    for (rid, v) in [(7, 2.), (36, 1.), (25, -1.), (26, f32::NAN), (24, 99.)] {
        assert!(GainEdit::new(rid, v).is_none());
    }
    let e = GainEdit::new(24, 10000.).unwrap();
    assert!(
        Controller::new(Bus::default())
            .write_batch(motor(), &[e, e], || false, |_| panic!("unexpected traffic"))
            .is_err()
    );
}

#[test]
fn firmware_version_keeps_wire_bytes_and_only_decodes_printable_versions() {
    assert_eq!(dm_motor::register_text(14, *b"6616"), "6616 (ASCII)");
    assert_eq!(dm_motor::register_text(14, [0xff, 0, 0, 0]), "255");
}
