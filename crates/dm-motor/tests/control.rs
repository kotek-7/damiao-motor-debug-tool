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

/// Reads a field the way its layout describes it.
fn read(field: &dm_motor::Field, data: &[u8], limits: Limits) -> f64 {
    use dm_motor::Encoding;
    let byte = usize::from(field.start / 8);
    let le = |n: usize| {
        let mut b = [0; 8];
        b[..n].copy_from_slice(&data[byte..byte + n]);
        u64::from_le_bytes(b)
    };
    match field.encoding {
        Encoding::F32 => f64::from(f32::from_bits(le(4) as u32)),
        Encoding::Scaled(factor) => le(2) as f64 / f64::from(factor),
        Encoding::Linear(_) | Encoding::Integer => {
            let mut word = [0; 8];
            word[..data.len()].copy_from_slice(data);
            let code = u64::from_be_bytes(word) << field.start >> (64 - field.bits);
            let Some((low, high)) = field.range(Some(limits)) else {
                unreachable!()
            };
            if field.encoding == Encoding::Integer {
                return code as f64;
            }
            let max = ((1u64 << field.bits) - 1) as f64;
            f64::from(low) + code as f64 / max * f64::from(high - low)
        }
    }
}

#[test]
fn documented_layouts_decode_what_each_mode_sends() {
    let limits = Limits::new(12.5, 200., 10., 50., 5.);
    let (position, velocity, torque) = (1.5, -20., 2.5);
    for mode in Mode::ALL {
        let setpoint = match mode {
            Mode::Mit => Setpoint::Mit {
                position,
                velocity,
                kp: 10.,
                kd: 1.,
                torque,
            },
            Mode::PositionVelocity => Setpoint::PositionVelocity { position, velocity },
            Mode::Velocity => Setpoint::Velocity { velocity },
            Mode::Pvt => Setpoint::Pvt {
                position,
                velocity: 20.,
                current: 0.25,
            },
            Mode::Csp => Setpoint::Csp { position, velocity },
            Mode::Csv => Setpoint::Csv { velocity },
            Mode::Cst => Setpoint::Cst { torque },
        };
        let frame = motor(1).command(setpoint, limits).unwrap();
        assert_eq!(frame.id(), Id::Standard(motor(1).control_id(mode).unwrap()));
        let fields = mode.fields();
        let used: u32 = fields.iter().map(|f| u32::from(f.bits)).sum();
        assert_eq!(used as usize, frame.data().len() * 8, "{mode:?}");
        for field in fields {
            let expected = match field.name {
                "Position" => position,
                "Velocity" => velocity,
                "Torque" => torque,
                "Kp" => 10.,
                "Kd" => 1.,
                "Velocity limit" => 20.,
                "Current limit" => 0.25,
                other => panic!("{other}"),
            };
            let got = read(field, frame.data(), limits);
            // Packed codes truncate to one step of the span.
            let step = field.range(Some(limits)).map_or(0., |(low, high)| {
                f64::from(high - low) / f64::from(1 << field.bits)
            });
            let error = (got - f64::from(expected)).abs();
            assert!(error <= step.max(0.01), "{mode:?} {}", field.name);
        }
    }
}

#[test]
fn feedback_layout_and_payload_match_the_decoder() {
    use dm_motor::{FEEDBACK, Feedback};
    let m = Motor {
        esc: StandardId::new(0x13).unwrap(),
        master: StandardId::new(2).unwrap(),
    };
    let bytes = [0x13, 0x80, 0x00, 0x45, 0x67, 0x89, 42, 53];
    let frame = can::Frame::classic(m.master, &bytes).unwrap();
    let f = Feedback::decode(&frame, &[m]).unwrap();
    assert_eq!(f.payload(), bytes);
    let limits = Limits::new(12.5, 200., 10., 0., 0.);
    let values = FEEDBACK.map(|field| read(&field, &bytes, limits));
    assert_eq!(
        [values[0], values[1], values[5], values[6]],
        [f64::from(f.state), 3., 42., 53.]
    );
    let position = read(&FEEDBACK[2], &bytes, limits);
    assert!((position - (2. * 32768. / 65535. - 1.) * 12.5).abs() < 1e-9);
    assert_eq!(
        FEEDBACK.map(|f| f.bytes()),
        [
            "D0[7:4]",
            "D0[3:0]",
            "D1–D2",
            "D3 D4[7:4]",
            "D4[3:0] D5",
            "D6",
            "D7"
        ]
    );
    assert_eq!(Mode::Pvt.fields()[0].bytes(), "D0–D3");
}

#[test]
fn action_codes_fill_the_last_byte() {
    for action in Action::ALL {
        let frame = motor(1).action(Mode::Velocity, action).unwrap();
        assert_eq!(frame.data()[7], action.code());
        assert_eq!(frame.id(), Id::Standard(StandardId::new(0x201).unwrap()));
    }
}
