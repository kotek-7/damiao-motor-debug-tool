use can::{Channel, TransportError};
use dm_motor::{Controller, Feedback, FeedbackRequest, Motor, ReadError, Traffic};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Request {
    Status,
    Velocity(f32),
}
#[derive(Debug, Clone, Copy)]
pub(super) struct Schedule {
    pub motor: Motor,
    pub request: Request,
    pub interval: Duration,
    /// None repeats until explicitly stopped.
    pub count: Option<u32>,
}
pub(super) struct Periodic {
    pub settings: Schedule,
    pub next: Instant,
}
fn deadline() -> Instant {
    Instant::now() + Duration::from_millis(200)
}
fn reject(reason: &'static str) -> ReadError {
    TransportError::Unsupported(reason).into()
}
pub fn unique(m: Motor, motors: &[Motor]) -> bool {
    motors.contains(&m)
        && !motors.iter().any(|n| {
            *n != m
                && (n.esc == m.esc
                    || n.master == m.master && n.esc.as_raw() & 15 == m.esc.as_raw() & 15)
        })
}
fn mode<C: Channel>(
    bus: &mut Controller<C>,
    m: Motor,
    log: &mut impl FnMut(Traffic),
) -> Result<(), ReadError> {
    if u32::from_le_bytes(bus.read(m.read(10), deadline(), log)?) != 3 {
        return Err(reject("velocity mode not confirmed by RID 0A"));
    }
    Ok(())
}
pub fn enable<C: Channel>(
    bus: &mut Controller<C>,
    m: Motor,
    motors: &[Motor],
    enabled: bool,
    log: &mut impl FnMut(Traffic),
) -> Result<(), ReadError> {
    if !unique(m, motors) {
        return Err(reject("ambiguous feedback target"));
    }
    mode(bus, m, log)?;
    let value = bus.observe_feedback(
        m,
        motors,
        FeedbackRequest::VelocityEnable(enabled),
        deadline(),
        log,
    )?;
    if value.state != u8::from(enabled) {
        return Err(reject("requested motor state was not observed"));
    }
    Ok(())
}
impl Periodic {
    pub fn new(settings: Schedule, motors: &[Motor]) -> Result<Self, &'static str> {
        if !unique(settings.motor, motors) {
            return Err("feedback target is absent or ambiguous");
        }
        if settings.interval < Duration::from_millis(1)
            || settings.interval > Duration::from_secs(60)
            || settings.count == Some(0)
        {
            return Err("interval must be 1–60000 ms and finite count must be positive");
        }
        if matches!(settings.request,Request::Velocity(v) if !v.is_finite()) {
            return Err("velocity must be finite");
        }
        Ok(Self {
            settings,
            next: Instant::now(),
        })
    }
    /// At most one send per tick. Never catch up missed deadlines in a burst.
    pub fn tick<C: Channel>(
        &mut self,
        bus: &mut Controller<C>,
        motors: &[Motor],
        log: &mut impl FnMut(Traffic),
    ) -> Result<(Feedback, bool), ReadError> {
        let m = self.settings.motor;
        let frame = match self.settings.request {
            Request::Status => FeedbackRequest::Status,
            Request::Velocity(speed) => {
                mode(bus, m, log)?;
                let max = f32::from_le_bytes(bus.read(m.read(22), deadline(), &mut *log)?);
                m.velocity_command(speed, max)
                    .ok_or(reject("velocity exceeds VMAX or CAN ID is invalid"))?;
                let state = bus.observe_feedback(
                    m,
                    motors,
                    FeedbackRequest::Status,
                    deadline(),
                    &mut *log,
                )?;
                if state.state != 1 {
                    return Err(reject("motor is not enabled"));
                }
                FeedbackRequest::Velocity {
                    rad_per_sec: speed,
                    max,
                }
            }
        };
        let feedback = bus.observe_feedback(m, motors, frame, deadline(), log)?;
        if matches!(self.settings.request, Request::Velocity(_)) && feedback.state != 1 {
            return Err(reject("enabled feedback was lost"));
        }
        if feedback.state > 1 {
            return Err(reject("fault state observed; periodic requests stopped"));
        }
        self.next = next_slot(self.next, Instant::now(), self.settings.interval);
        if let Some(remaining) = &mut self.settings.count {
            *remaining -= 1;
            return Ok((feedback, *remaining == 0));
        }
        Ok((feedback, false))
    }
}

fn next_slot(previous: Instant, now: Instant, interval: Duration) -> Instant {
    let remainder = (now - previous).as_nanos() % interval.as_nanos();
    now + interval - Duration::from_nanos(remainder as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulator::Simulator;
    use can::{Frame, Origin, Reception, StandardId};
    #[test]
    fn delayed_reply_skips_expired_slots_without_drifting() {
        let start = Instant::now();
        let interval = Duration::from_millis(10);
        for (delay, next) in [(0, 10), (4, 10), (10, 20), (23, 30)] {
            assert_eq!(
                next_slot(start, start + Duration::from_millis(delay), interval),
                start + Duration::from_millis(next)
            );
        }
    }
    fn motor(esc: u16, master: u16) -> Motor {
        Motor {
            esc: StandardId::new(esc).unwrap(),
            master: StandardId::new(master).unwrap(),
        }
    }
    fn setup(m: Motor, request: Request, count: Option<u32>) -> Schedule {
        Schedule {
            motor: m,
            request,
            interval: Duration::from_millis(1),
            count,
        }
    }
    #[test]
    fn count_interval_ambiguity_and_identifiers_are_checked() {
        let a = motor(1, 2);
        let b = motor(17, 2);
        for s in [
            setup(a, Request::Velocity(f32::NAN), Some(1)),
            setup(a, Request::Status, Some(0)),
            Schedule {
                interval: Duration::ZERO,
                ..setup(a, Request::Status, None)
            },
        ] {
            assert!(Periodic::new(s, &[a]).is_err());
        }
        assert!(Periodic::new(setup(a, Request::Status, None), &[a, b]).is_err());
        assert_eq!(a.status_request().data(), [1, 0, 0xcc, 0]);
        assert_eq!(
            a.velocity_command(-2.5, 30.).unwrap().data(),
            (-2.5f32).to_le_bytes()
        );
        assert!(motor(0x600, 2).velocity_command(0., 30.).is_none());
    }
    #[test]
    fn speed_checks_enabled_state_and_vmax_then_observes_disable() {
        let m = motor(17, 3);
        let mut bus = Controller::simulated(Simulator::with_distinct_masters(true));
        let mut p = Periodic::new(setup(m, Request::Velocity(-2.5), Some(2)), &[m]).unwrap();
        let mut writes = vec![];
        let mut log = |t| {
            if let Traffic::Submitted(f) = t {
                writes.push(f)
            }
        };
        assert!(p.tick(&mut bus, &[m], &mut log).is_err());
        assert!(
            !writes
                .iter()
                .any(|f| f.id() == StandardId::new(0x211).unwrap().into())
        );
        enable(&mut bus, m, &[m], true, &mut |_| {}).unwrap();
        let (f, done) = p.tick(&mut bus, &[m], &mut |_| {}).unwrap();
        assert_eq!(f.state, 1);
        assert!(!done);
        assert!(p.tick(&mut bus, &[m], &mut |_| {}).unwrap().1);
        p.settings.request = Request::Velocity(31.);
        assert!(p.tick(&mut bus, &[m], &mut |_| {}).is_err());
        enable(&mut bus, m, &[m], false, &mut |_| {}).unwrap();
        let f = bus
            .observe_feedback(m, &[m], FeedbackRequest::Status, deadline(), |_| {})
            .unwrap();
        assert_eq!(f.state, 0);
    }
    struct WrongMode;
    impl Channel for WrongMode {
        fn send(&mut self, f: &Frame, _: Instant) -> Result<(), TransportError> {
            assert_eq!(f.data(), [1, 0, 0x33, 10, 0, 0, 0, 0]);
            Ok(())
        }
        fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
            Ok(None)
        }
        fn receive(&mut self, _: Instant) -> Result<Reception, TransportError> {
            Ok(Reception {
                origin: Origin::Bus,
                frame: Frame::classic(StandardId::new(2).unwrap(), &[1, 0, 0x33, 10, 1, 0, 0, 0])
                    .unwrap(),
            })
        }
    }
    #[test]
    fn mode_mismatch_never_submits_velocity() {
        let m = motor(1, 2);
        let mut bus = Controller::new(WrongMode);
        assert!(enable(&mut bus, m, &[m], true, &mut |_| {}).is_err());
        assert!(
            Periodic::new(setup(m, Request::Velocity(1.), None), &[m])
                .unwrap()
                .tick(&mut bus, &[m], &mut |_| {})
                .is_err()
        );
    }
}
