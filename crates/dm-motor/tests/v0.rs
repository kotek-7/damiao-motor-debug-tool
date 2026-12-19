use can::StandardId;
use dm_motor::v0::{
    self, DecodeError, DeviceInfo, FLAG_BOOT, Message, Pair, Reassembler, crc8, version_text,
};
use std::time::{Duration, Instant};

fn hex(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

/// Encoder outputs of DMTool's bundled library (docs/protocol/can-protocol.md#単体照合用ベクトル).
#[test]
fn requests_match_the_reference_vectors() {
    let cases = [
        (Pair(1, 0), 0x00, 0x01, vec![], "5A 20 10 31 10 00 01 CF"),
        (Pair(2, 0), 0x00, 0x01, vec![], "5A 20 10 31 20 00 01 11"),
        (Pair(2, 1), 0x00, 0x01, vec![], "5A 20 10 31 21 00 01 BA"),
        (Pair(1, 0), 0x00, 0x08, vec![], "5A 20 10 31 10 00 08 53"),
        (
            Pair(1, 0),
            0x01,
            0x09,
            [vec![0x0e], vec![0; 11]].concat(),
            "5A 50 10 31 10 01 09 0E 00 00 00 00 00 00 00 00 00 00 00 CF",
        ),
        (Pair(1, 0), 0x01, 0x0b, vec![], "5A 20 10 31 10 01 0B 75"),
        (Pair(1, 0), 0x01, 0x0e, vec![], "5A 20 10 31 10 01 0E 4A"),
    ];
    for (to, set, command, payload, expected) in cases {
        let message = Message::request(to, set, command, &payload);
        let bytes = message.encode().unwrap();
        assert_eq!(bytes, hex(expected));
        assert_eq!(Message::decode(&bytes), Ok(message));
    }
}

#[test]
fn a_twenty_byte_message_splits_at_eight_byte_boundaries() {
    let message = Message::request(
        Pair(1, 0),
        0x01,
        0x09,
        &[0x0e, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let frames = message.frames(StandardId::new(0x781).unwrap()).unwrap();
    let data: Vec<_> = frames.iter().map(|f| f.data().to_vec()).collect();
    assert_eq!(
        data,
        [
            hex("5A 50 10 31 10 01 09 0E"),
            hex("00 00 00 00 00 00 00 00"),
            hex("00 00 00 CF"),
        ]
    );
    assert!(
        frames
            .iter()
            .all(|f| f.id() == StandardId::new(0x781).unwrap().into())
    );
}

#[test]
fn crc_uses_initial_value_26_and_reflected_polynomial_8c() {
    assert_eq!(crc8(&[]), 0x26);
    assert_eq!(crc8(&hex("5A 20 10 31 10 00 01")), 0xcf);
}

#[test]
fn payload_lengths_round_trip_up_to_the_ten_bit_length_field() {
    for n in [0, 1, 7, 8, 44, 262, 1015] {
        let payload: Vec<u8> = (0..n).map(|i| i as u8).collect();
        let message = Message::request(Pair(1, 0), 1, 9, &payload);
        let bytes = message.encode().unwrap();
        assert_eq!(bytes.len(), n + 8);
        assert_eq!(Message::decode(&bytes).unwrap().payload, payload);
    }
    assert_eq!(
        Message::request(Pair(1, 0), 1, 9, &[0; 1016]).encode(),
        None
    );
}

#[test]
fn decode_rejects_start_length_and_crc_errors() {
    let good = hex("5A 20 10 31 10 00 01 CF");
    let mut crc = good.clone();
    crc[7] ^= 1;
    assert_eq!(Message::decode(&crc), Err(DecodeError::Crc));
    let mut start = good.clone();
    start[0] = 0x5b;
    assert_eq!(Message::decode(&start), Err(DecodeError::Start));
    assert_eq!(Message::decode(&good[..7]), Err(DecodeError::Length));
    let mut short = hex("5A 1C 10 31 10 00 01");
    short.push(crc8(&short));
    assert_eq!(Message::decode(&short), Err(DecodeError::Length));
}

/// Bits 0–1 and 12–15 survive decoding; bit 13 marks a bootloader reply.
#[test]
fn flags_outside_the_length_field_are_kept() {
    let mut message = Message::request(Pair(3, 1), 0, 1, &[]);
    message.flags = FLAG_BOOT | 0xc003;
    let bytes = message.encode().unwrap();
    assert_eq!(&bytes[1..3], &[0x23, 0xe0]);
    let decoded = Message::decode(&bytes).unwrap();
    assert!(decoded.from_boot());
    assert_eq!(decoded.flags, 0xe003);
}

#[test]
fn ids_follow_the_low_byte_of_the_motor_id() {
    let id = |raw| StandardId::new(raw).unwrap();
    assert_eq!(v0::request_id(id(0x11)), Some(id(0x781)));
    assert_eq!(v0::request_id(id(0x101)), Some(id(0x771)));
    assert_eq!(v0::request_id(id(0x90)), None);
    assert_eq!(v0::reply_ids(id(1)), [id(0x7b1), id(0x7fd), id(0x7fe)]);
    assert_eq!(v0::reply_ids(id(0x50)), [id(0x7fd), id(0x7fe)]);
}

fn info() -> DeviceInfo {
    DeviceInfo {
        hardware: 0x0100_0000,
        bootloader: 0x0102_0003,
        application: 0x0302_0005,
        hardware_info: "HW-A".into(),
        device_info: "DM3520".into(),
    }
}

#[test]
fn device_info_reads_versions_and_latin1_fields() {
    let mut payload = info().encode();
    assert_eq!(&payload[8..12], &[0x05, 0x00, 0x02, 0x03]);
    payload[28 + 6] = 0xe9;
    payload.extend_from_slice(&[0xaa; 4]);
    let parsed = DeviceInfo::parse(&payload).unwrap();
    assert_eq!(version_text(parsed.application), "3.2.0.5");
    assert_eq!(parsed.hardware_info, "HW-A");
    assert_eq!(parsed.device_info, "DM3520é");
    assert!(!parsed.without_application());
    assert_eq!(DeviceInfo::parse(&payload[..43]), None);
    let full = [b'X'; 16];
    payload[12..28].copy_from_slice(&full);
    assert_eq!(
        DeviceInfo::parse(&payload).unwrap().hardware_info,
        "X".repeat(16)
    );
}

fn reply_bytes() -> Vec<u8> {
    let mut reply = Message::request(Pair(3, 1), 0, 1, &info().encode());
    reply.source = Pair(1, 0);
    reply.flags = 0;
    reply.encode().unwrap()
}

fn feed_chunks(parser: &mut Reassembler, bytes: &[u8], at: Instant) -> Vec<Message> {
    bytes.chunks(8).flat_map(|c| parser.feed(c, at)).collect()
}

#[test]
fn reassembly_joins_seven_frames_into_one_reply() {
    let bytes = reply_bytes();
    assert_eq!(bytes.len(), 52);
    let mut parser = Reassembler::default();
    let now = Instant::now();
    let chunks: Vec<_> = bytes.chunks(8).collect();
    for chunk in &chunks[..6] {
        assert!(parser.feed(chunk, now).is_empty());
    }
    let messages = parser.feed(chunks[6], now);
    assert_eq!(messages.len(), 1);
    assert_eq!(DeviceInfo::parse(&messages[0].payload), Some(info()));
}

#[test]
fn two_consecutive_messages_in_shared_frames_both_decode() {
    let bytes = [reply_bytes(), hex("5A 20 10 31 10 00 01 CF")].concat();
    let mut parser = Reassembler::default();
    let messages = feed_chunks(&mut parser, &bytes, Instant::now());
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].destination, Pair(1, 0));
}

#[test]
fn a_crc_mismatch_is_dropped_and_the_next_message_still_decodes() {
    let mut bad = reply_bytes();
    bad[20] ^= 0x40;
    let bytes = [bad, reply_bytes()].concat();
    let messages = feed_chunks(&mut Reassembler::default(), &bytes, Instant::now());
    assert_eq!(messages.len(), 1);
    assert_eq!(DeviceInfo::parse(&messages[0].payload), Some(info()));
}

/// The parser keys on the route, not on the frame: a lost or repeated
/// segment shifts the following bytes and fails the CRC.
#[test]
fn a_missing_or_repeated_segment_yields_no_message() {
    let bytes = reply_bytes();
    let chunks: Vec<_> = bytes.chunks(8).collect();
    let now = Instant::now();
    let mut missing = Reassembler::default();
    for (i, chunk) in chunks.iter().enumerate() {
        if i != 3 {
            assert!(missing.feed(chunk, now).is_empty());
        }
    }
    let mut repeated = Reassembler::default();
    for (i, chunk) in chunks.iter().enumerate() {
        assert!(repeated.feed(chunk, now).is_empty());
        if i == 2 {
            assert!(repeated.feed(chunk, now).is_empty());
        }
    }
}

#[test]
fn a_stale_fragment_is_discarded_after_100_ms() {
    let bytes = reply_bytes();
    let mut parser = Reassembler::default();
    let start = Instant::now();
    parser.feed(&bytes[..8], start);
    let later = start + Duration::from_millis(100);
    assert_eq!(feed_chunks(&mut parser, &bytes, later).len(), 1);
    let mut kept = Reassembler::default();
    kept.feed(&bytes[..8], start);
    let soon = start + Duration::from_millis(99);
    assert!(feed_chunks(&mut kept, &bytes[8..], soon).len() == 1);
}
