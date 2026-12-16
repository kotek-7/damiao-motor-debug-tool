use can::{ExtendedId, Format, Frame, Id, StandardId};

#[test]
fn preserves_identifier_format_including_short_extended_ids() {
    assert!(StandardId::new(0x800).is_none());
    assert!(ExtendedId::new(0x2000_0000).is_none());
    for id in [
        Id::Standard(StandardId::ZERO),
        Id::Standard(StandardId::MAX),
        Id::Extended(ExtendedId::new(1).unwrap()),
        Id::Extended(ExtendedId::MAX),
    ] {
        assert_eq!(Frame::classic(id, &[]).unwrap().id(), id);
    }
}

#[test]
fn classic_data_and_remote_request_have_separate_length_semantics() {
    for len in 0..=8 {
        let bytes = vec![0x55; len];
        let data = Frame::classic(StandardId::MAX, &bytes).unwrap();
        let rtr = Frame::remote(StandardId::MAX, len).unwrap();
        assert_eq!(data.dlc(), len as u8);
        assert_eq!(data.data(), bytes);
        assert_eq!(data.format(), Format::Classic);
        assert_eq!(rtr.dlc(), len as u8);
        assert!(rtr.data().is_empty());
        assert_eq!(rtr.format(), Format::Remote);
    }
    assert!(Frame::classic(StandardId::MAX, &[0; 9]).is_err());
    assert!(Frame::remote(StandardId::MAX, usize::MAX).is_err());
}

#[test]
fn fd_accepts_only_encodable_wire_lengths_and_preserves_flags() {
    let allowed = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];
    for len in 0..=65 {
        let data: Vec<u8> = (0..len as u8).collect();
        for brs in [false, true] {
            for esi in [false, true] {
                let frame = Frame::fd(ExtendedId::MAX, &data, brs, esi);
                if let Some(dlc) = allowed.iter().position(|&n| n == len) {
                    let frame = frame.unwrap();
                    assert_eq!(frame.dlc(), dlc as u8);
                    assert_eq!(frame.data(), data);
                    assert_eq!(frame.format(), Format::Fd { brs, esi });
                } else {
                    assert_eq!(frame.unwrap_err().length, len);
                }
            }
        }
    }
}
