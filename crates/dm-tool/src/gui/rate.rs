use super::worker::Record;
use can::Origin;
use dm_motor::Traffic;
use std::{collections::VecDeque, time::Duration};

const WINDOW: Duration = Duration::from_secs(1);

struct Passed {
    at: Duration,
    sent: bool,
    bits: (u32, u32),
}

/// Frames seen on the link during the last second.
#[derive(Default)]
pub(super) struct Meter {
    frames: VecDeque<Passed>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Rates {
    pub sent: usize,
    pub received: usize,
    /// Fraction of the time the bus was busy. None without a bit rate.
    pub load: Option<f64>,
}

impl Meter {
    /// Own frames count when the link echoes them, not when requested.
    pub fn observe(&mut self, record: &Record) {
        if let Traffic::Received(rx) = &record.traffic {
            self.frames.push_back(Passed {
                at: record.elapsed,
                sent: rx.origin == Origin::OwnEcho,
                bits: rx.frame.bits(),
            });
        }
    }

    pub fn rates(&mut self, now: Duration, bitrates: (Option<u32>, Option<u32>)) -> Rates {
        while self.frames.front().is_some_and(|f| f.at + WINDOW < now) {
            self.frames.pop_front();
        }
        let sent = self.frames.iter().filter(|f| f.sent).count();
        let (nominal, data) = self.frames.iter().fold((0., 0.), |(n, d), f| {
            (n + f64::from(f.bits.0), d + f64::from(f.bits.1))
        });
        let (rate, data_rate) = bitrates;
        let load = rate.map(|rate| {
            let data_rate = data_rate.unwrap_or(rate);
            (nominal / f64::from(rate) + data / f64::from(data_rate)) / WINDOW.as_secs_f64()
        });
        Rates {
            sent,
            received: self.frames.len() - sent,
            load,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use can::{Frame, Reception, StandardId};

    #[test]
    fn the_last_second_determines_rates_and_load() {
        let mut meter = Meter::default();
        let frame = Frame::classic(StandardId::ZERO, &[0; 8]).unwrap();
        let mut pass = |ms, traffic| {
            meter.observe(&Record {
                elapsed: Duration::from_millis(ms),
                traffic,
            })
        };
        for ms in (0..2000).step_by(10) {
            pass(ms, Traffic::Submitted(frame.clone()));
            for origin in [Origin::OwnEcho, Origin::Bus] {
                let frame = frame.clone();
                pass(
                    ms,
                    Traffic::Received(Reception {
                        origin,
                        frame,
                        timestamp: None,
                    }),
                );
            }
        }
        let now = Duration::from_millis(1999);
        let rates = meter.rates(now, (Some(1_000_000), None));
        assert_eq!((rates.sent, rates.received), (100, 100));
        assert!((rates.load.unwrap() - 0.0222).abs() < 1e-9);
        assert_eq!(meter.rates(now, (None, None)).load, None);
        let idle = meter.rates(Duration::from_secs(9), (Some(500_000), None));
        assert_eq!((idle.sent, idle.received, idle.load), (0, 0, Some(0.)));
    }
}
