use can::{Frame, StandardId};
use dm_motor::{Feedback, FeedbackError, Motor};

fn motor(esc: u16, master: u16) -> Motor {
    Motor {
        esc: StandardId::new(esc).unwrap(),
        master: StandardId::new(master).unwrap(),
    }
}
#[test]
fn unpacks_dm3520_fields_including_shared_nibbles_and_both_temperatures() {
    let m = motor(17, 2);
    for (bytes, state, p, v, t) in [
        (
            [0x11, 1, 0x23, 0x45, 0x67, 0x89, 42, 53],
            1,
            0x123,
            0x456,
            0x789,
        ),
        ([1, 0, 0, 0, 0, 0, 42, 53], 0, 0, 0, 0),
        (
            [0xe1, 255, 255, 255, 255, 255, 42, 53],
            14,
            65535,
            4095,
            4095,
        ),
    ] {
        let f = Feedback::decode(
            &Frame::classic(m.master, &bytes).unwrap(),
            &[m, motor(1, 3)],
        )
        .unwrap();
        assert_eq!(
            (
                f.motor,
                f.state,
                f.position,
                f.velocity,
                f.torque,
                f.mos_celsius,
                f.winding_celsius
            ),
            (m, state, p, v, t, 42, 53)
        );
    }
}
#[test]
fn rejects_ambiguous_motors_truncated_frames_and_overlapping_register_replies() {
    let m = motor(17, 2);
    let rx = Frame::classic(m.master, &[17, 0, 0x33, 14, 0, 0, 0, 0]).unwrap();
    assert_eq!(
        Feedback::decode(&rx, &[m]),
        Err(FeedbackError::PossibleRegisterReply)
    );
    assert_eq!(
        Feedback::decode(&rx, &[m, motor(1, 2)]),
        Err(FeedbackError::AmbiguousTarget)
    );
    assert_eq!(
        Feedback::decode(&rx, &[motor(17, 3)]),
        Err(FeedbackError::UnknownTarget)
    );
    for frame in [
        Frame::classic(m.master, &rx.data()[..6]).unwrap(),
        Frame::fd(m.master, rx.data(), false, false).unwrap(),
    ] {
        assert_eq!(
            Feedback::decode(&frame, &[m]),
            Err(FeedbackError::UnsupportedFrame)
        );
    }
}
