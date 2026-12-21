//! Bit timing of one CAN phase, checked against the limits a driver or adapter reports.
use std::{fmt, ops::RangeInclusive, str::FromStr};

/// The ranges a driver or controller accepts (IFLA_CAN_BITTIMING_CONST / GS_USB_BREQ_BT_CONST).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Propagation segment plus phase segment 1.
    pub tseg1: RangeInclusive<u32>,
    pub tseg2: RangeInclusive<u32>,
    pub sjw_max: u32,
    pub brp: RangeInclusive<u32>,
    pub brp_inc: u32,
}

impl fmt::Display for Limits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let range = |r: &RangeInclusive<u32>| format!("{}–{}", r.start(), r.end());
        write!(
            f,
            "TSEG1 {} · TSEG2 {} · SJW ≤ {} · BRP {}",
            range(&self.tseg1),
            range(&self.tseg2),
            self.sjw_max,
            range(&self.brp)
        )?;
        if self.brp_inc > 1 {
            write!(f, " in steps of {}", self.brp_inc)?;
        }
        Ok(())
    }
}

/// The bit timing parameters reported by a driver or USB-CAN adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reported {
    pub clock: Option<u32>,
    pub limits: Option<Limits>,
    pub data_limits: Option<Limits>,
    pub current: Option<Timing>,
    pub data_current: Option<Timing>,
}

/// Segments in time quanta. The synchronization segment is one quantum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub brp: u32,
    pub prop_seg: u32,
    pub phase_seg1: u32,
    pub phase_seg2: u32,
    pub sjw: u32,
}

const NANOS: u64 = 1_000_000_000;
/// The kernel rejects a calculated bit rate off by more than 0.5 %.
const MAX_ERROR: u64 = 50;

impl Timing {
    fn quanta(&self) -> u32 {
        1 + self.prop_seg + self.phase_seg1 + self.phase_seg2
    }

    /// Bit/s for this clock in Hz.
    pub fn bitrate(&self, clock: u32) -> f64 {
        f64::from(clock) / (f64::from(self.brp) * f64::from(self.quanta()))
    }

    /// Per mille of the bit.
    pub fn sample_point(&self) -> u32 {
        (1 + self.prop_seg + self.phase_seg1) * 1000 / self.quanta()
    }

    /// The time quantum in ns, which netlink carries instead of the
    /// prescaler. Truncated like the kernel's own value.
    pub fn quantum(&self, clock: u32) -> u32 {
        (u64::from(self.brp) * NANOS / u64::from(clock).max(1)) as u32
    }

    /// Validate segments and prescaler against hardware limits directly (for transports
    /// such as `gs_usb` that carry `brp` rather than a nanosecond time quantum).
    pub fn check_hardware(&self, limits: &Limits, clock: u32) -> Result<(), String> {
        let tseg1 = self.prop_seg + self.phase_seg1;
        let outside = |name: &str, value: u32, range: &RangeInclusive<u32>| {
            (!range.contains(&value)).then(|| {
                format!(
                    "{name} {value} is outside {}–{}",
                    range.start(),
                    range.end()
                )
            })
        };
        let problems = [
            outside("BRP", self.brp, &limits.brp),
            (limits.brp_inc > 1 && !self.brp.is_multiple_of(limits.brp_inc))
                .then(|| format!("BRP must be a multiple of {}", limits.brp_inc)),
            outside("Propagation plus phase segment 1", tseg1, &limits.tseg1),
            outside("Phase segment 2", self.phase_seg2, &limits.tseg2),
            outside("SJW", self.sjw, &(1..=limits.sjw_max)),
            (self.sjw > self.phase_seg1).then(|| "SJW exceeds phase segment 1".to_owned()),
            (self.sjw > self.phase_seg2).then(|| "SJW exceeds phase segment 2".to_owned()),
            (clock == 0).then(|| "the clock is unknown".to_owned()),
        ];
        if let Some(problem) = problems.into_iter().flatten().next() {
            return Err(problem);
        }
        Ok(())
    }

    /// The reasons the Linux netlink driver would refuse these values.
    pub fn check(&self, limits: &Limits, clock: u32) -> Result<(), String> {
        self.check_hardware(limits, clock)?;
        if prescaler(self.quantum(clock), clock, limits.brp_inc) != self.brp {
            return Err(format!(
                "BRP {} cannot be expressed in whole nanoseconds",
                self.brp
            ));
        }
        Ok(())
    }
}

/// The prescaler the kernel derives from a time quantum.
fn prescaler(quantum: u32, clock: u32, increment: u32) -> u32 {
    let increment = u64::from(increment.max(1));
    let product = u64::from(clock) * u64::from(quantum) / increment;
    ((product + NANOS / 2 - 1) / NANOS * increment) as u32
}

/// The sample point recommended by CiA for a bit rate, in per mille.
pub fn default_sample_point(bitrate: u32) -> u32 {
    match bitrate {
        800_001.. => 750,
        500_001.. => 800,
        _ => 875,
    }
}

/// Split the quanta after the synchronization segment into the two
/// segments, at or before the requested sample point. Returns both and
/// the sample point error.
fn split(limits: &Limits, sample_point: u32, tseg: u32) -> Option<(u32, u32, u32)> {
    let all = tseg + 1;
    let mut best: Option<(u32, u32, u32)> = None;
    for i in 0..=1 {
        let tseg2 = (all - sample_point * all / 1000)
            .saturating_sub(i)
            .clamp(*limits.tseg2.start(), *limits.tseg2.end());
        let mut tseg1 = tseg.saturating_sub(tseg2);
        let mut tseg2 = tseg2;
        if tseg1 > *limits.tseg1.end() {
            tseg1 = *limits.tseg1.end();
            tseg2 = tseg - tseg1;
        }
        let actual = 1000 * (all - tseg2) / all;
        let error = sample_point.abs_diff(actual);
        if actual <= sample_point && best.is_none_or(|b| error < b.2) {
            best = Some((tseg1, tseg2, error));
        }
    }
    best
}

/// The timing closest to a bit rate and a sample point in per mille, chosen
/// the way the Linux kernel calculates it.
pub fn calculate(
    clock: u32,
    bitrate: u32,
    sample_point: u32,
    limits: &Limits,
) -> Result<Timing, String> {
    if clock == 0 || bitrate == 0 || !(1..1000).contains(&sample_point) {
        return Err("enter a bit rate and a sample point below 100 %".into());
    }
    let (clock64, rate64) = (u64::from(clock), u64::from(bitrate));
    let mut best = None;
    let mut best_rate_error = u64::MAX;
    let mut best_point_error = u32::MAX;
    let top = (limits.tseg1.end() + limits.tseg2.end()) * 2 + 1;
    let bottom = (limits.tseg1.start() + limits.tseg2.start()) * 2;
    // An even tseg rounds the prescaler down, an odd one up.
    for tseg in (bottom..=top).rev() {
        let all = u64::from(1 + tseg / 2);
        let brp = (clock64 / (all * rate64)) as u32 + tseg % 2;
        let brp = brp / limits.brp_inc.max(1) * limits.brp_inc.max(1);
        if !limits.brp.contains(&brp) {
            continue;
        }
        let rate_error = (clock64 / (u64::from(brp) * all)).abs_diff(rate64);
        if rate_error > best_rate_error {
            continue;
        }
        if rate_error < best_rate_error {
            best_point_error = u32::MAX;
        }
        let Some((_, _, point_error)) = split(limits, sample_point, tseg / 2) else {
            continue;
        };
        if point_error >= best_point_error {
            continue;
        }
        best_point_error = point_error;
        best_rate_error = rate_error;
        best = Some((tseg / 2, brp));
        if rate_error == 0 && point_error == 0 {
            break;
        }
    }
    let (tseg, brp) = best.ok_or("no prescaler within the driver limits reaches this bit rate")?;
    let error = best_rate_error * 10_000 / rate64;
    if error > MAX_ERROR {
        return Err(format!(
            "the nearest bit rate is {:.2} % off",
            error as f64 / 100.
        ));
    }
    let (tseg1, tseg2, _) = split(limits, sample_point, tseg).expect("checked in the search");
    let prop_seg = tseg1 / 2;
    let phase_seg1 = tseg1 - prop_seg;
    Ok(Timing {
        brp,
        prop_seg,
        phase_seg1,
        phase_seg2: tseg2,
        sjw: phase_seg1.min(tseg2 / 2).max(1).min(limits.sjw_max),
    })
}

impl fmt::Display for Timing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "brp={},prop-seg={},phase-seg1={},phase-seg2={},sjw={}",
            self.brp, self.prop_seg, self.phase_seg1, self.phase_seg2, self.sjw
        )
    }
}

impl FromStr for Timing {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        let mut values = [None; 5];
        const NAMES: [&str; 5] = ["brp", "prop-seg", "phase-seg1", "phase-seg2", "sjw"];
        for pair in text.split(',') {
            let (name, value) = pair.split_once('=').ok_or("expected NAME=VALUE")?;
            let slot = NAMES
                .iter()
                .position(|n| *n == name.trim())
                .ok_or_else(|| format!("unknown field {name}; expected {}", NAMES.join(", ")))?;
            let value = value
                .trim()
                .parse()
                .map_err(|_| format!("{name}: not a number"))?;
            values[slot] = Some(value);
        }
        let get = |i: usize| values[i].ok_or_else(|| format!("{} is missing", NAMES[i]));
        Ok(Self {
            brp: get(0)?,
            prop_seg: get(1)?,
            phase_seg1: get(2)?,
            phase_seg2: get(3)?,
            sjw: get(4)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The limits of the gs_usb candleLight firmware (STM32F072, 48 MHz).
    fn gs_usb() -> Limits {
        Limits {
            tseg1: 1..=16,
            tseg2: 1..=8,
            sjw_max: 4,
            brp: 1..=1024,
            brp_inc: 1,
        }
    }

    #[test]
    fn calculation_matches_the_kernel_for_common_rates() {
        // Values that `ip -d link show` reports for gs_usb at 48 MHz.
        let one_mega = calculate(48_000_000, 1_000_000, 875, &gs_usb()).unwrap();
        assert_eq!(
            one_mega,
            Timing {
                brp: 3,
                prop_seg: 6,
                phase_seg1: 7,
                phase_seg2: 2,
                sjw: 1
            }
        );
        assert_eq!(one_mega.bitrate(48_000_000), 1_000_000.);
        assert_eq!(one_mega.sample_point(), 875);
        assert_eq!(one_mega.quantum(48_000_000), 62);
        assert_eq!(one_mega.check(&gs_usb(), 48_000_000), Ok(()));
        assert_eq!(one_mega.check_hardware(&gs_usb(), 48_000_000), Ok(()));
        let half = calculate(48_000_000, 500_000, 875, &gs_usb()).unwrap();
        assert_eq!((half.brp, half.sample_point()), (6, 875));
        assert_eq!(half.bitrate(48_000_000), 500_000.);
    }

    #[test]
    fn segments_give_back_bitrate_and_sample_point() {
        let timing = Timing {
            brp: 2,
            prop_seg: 14,
            phase_seg1: 15,
            phase_seg2: 10,
            sjw: 5,
        };
        assert_eq!(timing.bitrate(80_000_000), 1_000_000.);
        assert_eq!(timing.sample_point(), 750);
    }

    #[test]
    fn values_outside_the_limits_are_named() {
        let mut timing = calculate(48_000_000, 1_000_000, 875, &gs_usb()).unwrap();
        timing.phase_seg2 = 9;
        assert!(
            timing
                .check(&gs_usb(), 48_000_000)
                .unwrap_err()
                .contains("Phase segment 2")
        );
        timing.phase_seg2 = 2;
        timing.sjw = 3;
        assert_eq!(
            timing.check(&gs_usb(), 48_000_000),
            Err("SJW exceeds phase segment 2".into())
        );
        let stepped = Limits {
            brp_inc: 2,
            ..gs_usb()
        };
        timing.sjw = 1;
        assert!(
            timing
                .check(&stepped, 48_000_000)
                .unwrap_err()
                .contains("multiple of 2")
        );
        assert!(calculate(48_000_000, 1_000_000, 1000, &gs_usb()).is_err());
        assert!(calculate(48_000_000, 7_000_000, 875, &gs_usb()).is_err());
    }

    #[test]
    fn the_command_line_form_round_trips() {
        let timing = calculate(48_000_000, 1_000_000, 875, &gs_usb()).unwrap();
        assert_eq!(timing.to_string().parse::<Timing>(), Ok(timing));
        assert!("brp=1,sjw=1".parse::<Timing>().is_err());
        assert!("brp=x".parse::<Timing>().is_err());
    }
}
