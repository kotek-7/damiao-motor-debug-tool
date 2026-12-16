use crate::{Motor, Traffic};
use can::{Channel, Origin, TransportError};
use can::{Format, Frame, Id, StandardId};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub motor: Motor,
    /// D4 of the RID 35 reply. The bitrate mapping depends on the motor.
    pub rate_code: u8,
    pub conflicting_rate: bool,
}

/// One legacy scan on one channel. Feed only incoming responses from its
/// collection window. Identical devices sharing both IDs cannot be counted.
#[derive(Default)]
pub struct Discovery {
    candidates: Vec<Candidate>,
}

impl Discovery {
    pub fn requests() -> impl Iterator<Item = Frame> {
        (0..=127).map(|esc| {
            Motor {
                esc: StandardId::new(esc).unwrap(),
                master: StandardId::ZERO,
            }
            .read(35)
            .request()
        })
    }

    pub fn observe(&mut self, frame: &Frame) {
        let Id::Standard(master) = frame.id() else {
            return;
        };
        let [esc @ 0..=127, 0, 0x33, 35, rate_code, _, _, _] = *frame.data() else {
            return;
        };
        if frame.format() != Format::Classic {
            return;
        }
        let motor = Motor {
            esc: StandardId::new(u16::from(esc)).unwrap(),
            master,
        };
        if let Some(existing) = self.candidates.iter_mut().find(|c| c.motor == motor) {
            existing.conflicting_rate |= existing.rate_code != rate_code;
        } else {
            self.candidates.push(Candidate {
                motor,
                rate_code,
                conflicting_rate: false,
            });
        }
    }

    /// The write address is the ESC ID alone. Two master IDs for one ESC ID
    /// are two candidates for the same write even if their replies differ.
    pub fn is_unique_target(&self, motor: Motor) -> bool {
        Self::unique_in(&self.candidates, motor)
    }

    pub fn unique_in(candidates: &[Candidate], motor: Motor) -> bool {
        let mut matches = candidates.iter().filter(|c| c.motor.esc == motor.esc);
        matches
            .next()
            .is_some_and(|c| c.motor == motor && !c.conflicting_rate)
            && matches.next().is_none()
    }

    /// DMTool legacy scan: 128 probes paced 2 ms apart, then a 500 ms
    /// collection window. Continue recording unrelated and echoed traffic.
    pub fn scan(
        channel: &mut impl Channel,
        simulated: bool,
        mut log: impl FnMut(Traffic),
    ) -> Result<Self, TransportError> {
        let drain_deadline = Instant::now() + Duration::from_millis(200);
        while let Some(rx) = channel.try_receive()? {
            log(Traffic::Received(rx));
            if Instant::now() >= drain_deadline {
                return Err(TransportError::Timeout);
            }
        }
        let mut scan = Self::default();
        for (esc, req) in Self::requests().enumerate() {
            channel.send(&req, Instant::now() + Duration::from_millis(200))?;
            log(Traffic::Submitted(req));
            scan.collect_until(
                channel,
                simulated,
                esc,
                Instant::now() + Duration::from_millis(2),
                &mut log,
            )?;
        }
        scan.collect_until(
            channel,
            simulated,
            127,
            Instant::now() + Duration::from_millis(500),
            &mut log,
        )?;
        Ok(scan)
    }

    fn collect_until(
        &mut self,
        channel: &mut impl Channel,
        simulated: bool,
        last_probe: usize,
        deadline: Instant,
        log: &mut impl FnMut(Traffic),
    ) -> Result<(), TransportError> {
        while Instant::now() < deadline {
            match channel.receive(deadline) {
                Ok(rx) => {
                    if (rx.origin == Origin::Bus || simulated && rx.origin == Origin::LocalPeer)
                        && rx
                            .frame
                            .data()
                            .first()
                            .is_some_and(|&esc| usize::from(esc) <= last_probe)
                    {
                        self.observe(&rx.frame);
                    }
                    log(Traffic::Received(rx));
                }
                Err(TransportError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }
}
