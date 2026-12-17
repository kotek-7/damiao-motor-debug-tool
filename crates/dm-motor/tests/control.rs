use can::{Id, StandardId};
use dm_motor::{Action, Limits, Mode, Motor, Setpoint};

fn motor(esc: u16) -> Motor {
    Motor {
        esc: StandardId::new(esc).unwrap(),
        master: StandardId::ZERO,
    }
}
fn limits() -> Limits {
    Limits::new(12.5, 200., 10., 0., f32::NAN)
}
fn sent(esc: u16, setpoint: Setpoint) -> (u16, Vec<u8>) {
    let frame = motor(esc).command(setpoint, limits()).unwrap();
    let Id::Standard(id) = frame.id() else {
        panic!("control frames use standard IDs")
    };
    (id.as_raw(), frame.data().to_vec())
}

#[test]
fn mit_packs_big_endian_fields_and_clamps_to_full_scale() {
    let mit = |position, velocity, kp, kd, torque| Setpoint::Mit {
        position,
        velocity,
        kp,
        kd,
        torque,
    };
    let bytes = [0x7f, 0xff, 0x81, 0x30, 0x00, 0x33, 0x37, 0xff];
    assert_eq!(sent(1, mit(0., 2., 0., 1., 0.)), (1, bytes.to_vec()));
    let high = sent(1, mit(99., 999., 999., 99., 99.)).1;
    assert_eq!(high, [0xff; 8]);
    assert_eq!(sent(1, mit(-99., -999., 0., 0., -99.)).1, [0; 8]);
}

#[test]
fn each_mode_has_its_own_identifier_and_layout() {
    let (position, velocity, torque) = (1., -2., 0.5);
    let pair = [0, 0, 0x80, 0x3f, 0, 0, 0, 0xc0].to_vec();
    let single = pair[4..].to_vec();
    for (setpoint, id, data) in [
        (
            Setpoint::PositionVelocity { position, velocity },
            0x101,
            pair.clone(),
        ),
        (Setpoint::Velocity { velocity }, 0x201, single.clone()),
        (
            Setpoint::Pvt {
                position,
                velocity: 2.5,
                current: 0.1,
            },
            0x301,
            [0, 0, 0x80, 0x3f, 250, 0, 0xe8, 3].to_vec(),
        ),
        (Setpoint::Csp { position, velocity }, 0x401, pair),
        (Setpoint::Csv { velocity }, 0x501, single),
        (Setpoint::Cst { torque }, 0x601, [0, 0, 0, 0x3f].to_vec()),
    ] {
        assert_eq!(sent(1, setpoint), (id, data), "{setpoint:?}");
    }
    let torque = Setpoint::Cst { torque };
    assert!(motor(0x200).command(torque, limits()).is_none());
}

#[test]
fn actions_use_the_identifier_of_the_mode() {
    for (action, last) in [
        (Action::Enable, 0xfc),
        (Action::Disable, 0xfd),
        (Action::SaveZero, 0xfe),
        (Action::ClearError, 0xfb),
    ] {
        let frame = motor(1).action(Mode::Velocity, action).unwrap();
        assert_eq!(frame.id(), Id::Standard(StandardId::new(0x201).unwrap()));
        assert_eq!(frame.data()[..7], [0xff; 7]);
        assert_eq!(frame.data()[7], last);
    }
    assert_eq!(motor(0x123).status_request().data(), [0x23, 1, 0xcc, 0]);
}
