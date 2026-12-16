use can::{ExtendedId, Format, Frame, Id, StandardId};
use dm_motor::RegisterRead;

fn read() -> RegisterRead {
    RegisterRead {
        esc: StandardId::new(17).unwrap(),
        master: StandardId::new(2).unwrap(),
        rid: 14,
    }
}

// docs/can-protocol.md, 設定と状態要求. The master ID is a test fixture.
const REPLY: [u8; 8] = [0x11, 0, 0x33, 0x0e, b'6', b'6', b'1', b'6'];

#[test]
fn matches_documented_version_exchange_without_converting_the_value() {
    let read = read();
    let req = read.request();
    assert_eq!(req.id(), Id::Standard(StandardId::MAX));
    assert_eq!(req.format(), Format::Classic);
    assert_eq!(req.data(), [0x11, 0, 0x33, 0x0e, 0, 0, 0, 0]);
    let rx = Frame::classic(read.master, &REPLY).unwrap();
    assert_eq!(read.reply_value(&rx), Some(*b"6616"));
}

#[test]
fn preserves_both_bytes_of_the_esc_id() {
    let mut read = read();
    read.esc = StandardId::new(0x711).unwrap();
    assert_eq!(&read.request().data()[..2], [0x11, 7]);
    let mut data = REPLY;
    data[1] = 7;
    assert_eq!(
        read.reply_value(&Frame::classic(read.master, &data).unwrap()),
        Some(*b"6616")
    );
}

#[test]
fn rejects_unrelated_and_malformed_replies() {
    let read = read();
    for frame in [
        Frame::classic(read.esc, &REPLY).unwrap(),
        Frame::classic(ExtendedId::new(2).unwrap(), &REPLY).unwrap(),
        Frame::fd(read.master, &REPLY, false, false).unwrap(),
        Frame::remote(read.master, 8).unwrap(),
        Frame::classic(read.master, &REPLY[..7]).unwrap(),
    ] {
        assert_eq!(read.reply_value(&frame), None);
    }
    for (index, value) in [(0, 1), (1, 1), (2, 0x55), (3, 13)] {
        let mut data = REPLY;
        data[index] = value;
        assert_eq!(
            read.reply_value(&Frame::classic(read.master, &data).unwrap()),
            None
        );
    }
}
