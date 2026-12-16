use can::{Channel, Frame, Origin, Reception, StandardId, TransportError};
use dm_motor::{Controller, CurrentBandwidth, Motor, VerificationError};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const BEFORE: [u8; 4] = 1000f32.to_le_bytes();
const AFTER: [u8; 4] = 2000f32.to_le_bytes();
struct Script {
    replies: VecDeque<Option<[u8; 4]>>,
    rx: Option<Reception>,
}
impl Channel for Script {
    fn send(&mut self, frame: &Frame, _: Instant) -> Result<(), TransportError> {
        let mut data = frame.data().to_vec();
        if let Some(reply) = self.replies.pop_front().unwrap() {
            data[4..].copy_from_slice(&reply);
            self.rx = Some(Reception {
                origin: Origin::Bus,
                frame: Frame::classic(StandardId::new(2).unwrap(), &data).unwrap(),
            });
        }
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(self.rx.take())
    }
    fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
        self.rx.take().ok_or(TransportError::Timeout)
    }
}
fn run(replies: &[Option<[u8; 4]>]) -> (Result<[u8; 4], VerificationError>, Vec<Vec<u8>>) {
    let script = Script {
        replies: replies.iter().copied().collect(),
        rx: None,
    };
    let mut controller = Controller::new(script);
    let mut log = vec![];
    let result = controller.set_current_bandwidth(
        Motor {
            esc: StandardId::new(17).unwrap(),
            master: StandardId::new(2).unwrap(),
        },
        CurrentBandwidth::new(2000.).unwrap(),
        Instant::now() + Duration::from_secs(1),
        |t| {
            if let dm_motor::Traffic::Submitted(f) = t {
                log.push(f.data().to_vec());
            }
        },
    );
    (result, log)
}
#[test]
fn validates_dm3520_i_bw_limits_and_nonfinite_values() {
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 99.99, 10000.01] {
        assert!(CurrentBandwidth::new(value).is_none());
    }
    for value in [100., 1000.5, 10000.] {
        assert_eq!(CurrentBandwidth::new(value).unwrap().value(), value);
    }
}
#[test]
fn exact_read_write_read_sequence_only_completes_on_matching_readback() {
    let (result, log) = run(&[Some(BEFORE), Some(AFTER), Some(AFTER)]);
    assert_eq!(result.unwrap(), BEFORE);
    assert_eq!(
        log,
        [
            vec![17, 0, 0x33, 24, 0, 0, 0, 0],
            vec![17, 0, 0x55, 24, 0, 0, 0xfa, 0x44],
            vec![17, 0, 0x33, 24, 0, 0, 0, 0]
        ]
    );
}
#[test]
fn separates_missing_invalid_and_mismatched_replies_by_stage() {
    assert!(matches!(
        run(&[None]).0,
        Err(VerificationError::BeforeWrite(_))
    ));
    let (invalid, log) = run(&[Some(f32::NAN.to_le_bytes())]);
    assert!(matches!(invalid, Err(VerificationError::InvalidCurrent(_))));
    assert_eq!(log.len(), 1);
    assert!(matches!(
        run(&[Some(BEFORE), None]).0,
        Err(VerificationError::Write(_))
    ));
    assert!(matches!(
        run(&[Some(BEFORE), Some(BEFORE)]).0,
        Err(VerificationError::EchoMismatch(BEFORE))
    ));
    assert!(matches!(
        run(&[Some(BEFORE), Some(AFTER), None]).0,
        Err(VerificationError::Readback(_))
    ));
    assert!(matches!(
        run(&[Some(BEFORE), Some(AFTER), Some(BEFORE)]).0,
        Err(VerificationError::ReadbackMismatch(BEFORE))
    ));
}
