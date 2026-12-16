use can::{Channel, Frame, Reception, StandardId, TransportError};
use dm_motor::{Controller, FeedbackRequest, Motor, ReadError};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Silent(Vec<(Instant, Frame)>);
impl Channel for &mut Silent {
    fn send(&mut self, frame: &Frame, _: Instant) -> Result<(), TransportError> {
        self.0.push((Instant::now(), frame.clone()));
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(None)
    }
    fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
        Err(TransportError::Timeout)
    }
}
#[test]
fn explicit_disable_after_timeout_submits_pair_without_false_confirmation() {
    let m = Motor {
        esc: StandardId::new(1).unwrap(),
        master: StandardId::new(2).unwrap(),
    };
    let mut channel = Silent::default();
    let mut c = Controller::new(&mut channel);
    let mut request = |r| {
        c.observe_feedback(
            m,
            &[m],
            r,
            Instant::now() + Duration::from_millis(200),
            |_| {},
        )
    };
    assert!(matches!(
        request(FeedbackRequest::Status),
        Err(ReadError::Transport(TransportError::Timeout))
    ));
    assert!(matches!(
        request(FeedbackRequest::VelocityEnable(true)),
        Err(ReadError::UnresolvedFeedback)
    ));
    assert!(matches!(
        request(FeedbackRequest::VelocityEnable(false)),
        Err(ReadError::DisableSentUnconfirmed)
    ));
    assert!(matches!(
        request(FeedbackRequest::Status),
        Err(ReadError::UnresolvedFeedback)
    ));
    assert_eq!(channel.0.len(), 3);
    assert_eq!(channel.0[1].1, m.velocity_enable(false).unwrap());
    assert_eq!(channel.0[2].1, channel.0[1].1);
    assert!(channel.0[2].0 - channel.0[1].0 >= Duration::from_millis(10));
}
