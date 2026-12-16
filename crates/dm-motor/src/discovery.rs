use crate::Motor;
use can::{Format, Frame, Id, StandardId};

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

    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }
}
