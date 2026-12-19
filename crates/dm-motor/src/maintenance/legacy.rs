//! Motor firmware update on the legacy protocol (docs/protocol/can-protocol.md#従来-can-更新).
//!
//! 0x7FF asks the motor to enter its bootloader, which answers `Aupgrade` on
//! 0x7FE. Blocks of up to 8192 B follow on the motor's ID; each is
//! acknowledged with `OK`, the last also with `complete`.
use super::{Procedure, Step};
use crate::Motor;
use can::{Format, Frame, Id, StandardId};
use std::{
    fmt,
    time::{Duration, Instant},
};

const BOOT_REPLY: StandardId = StandardId::new(0x7fe).unwrap();
const ENTER_WAIT: Duration = Duration::from_millis(500);
const BLOCK_WAIT: Duration = Duration::from_secs(2);
const COMPLETE_WAIT: Duration = Duration::from_secs(2);
pub const BLOCK: usize = 8192;
const MARK: u8 = 0x23;
/// How long the restarted motor may take to answer the version registers.
pub const VERIFY_LIMIT: Duration = Duration::from_secs(5);
const VERIFY_WAIT: Duration = Duration::from_millis(500);
/// Application version and bootloader version.
const VERSIONS: [u8; 2] = [14, 37];

/// CRC-8 of block data: initial value 0, reflected polynomial 0x8C.
pub fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |mut crc, b| {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                crc >> 1 ^ 0x8c
            } else {
                crc >> 1
            };
        }
        crc
    })
}

/// The request on 0x7FF that starts the bootloader.
pub fn enter_request(esc: StandardId) -> Frame {
    let [lo, hi] = esc.as_raw().to_le_bytes();
    Frame::classic(
        StandardId::MAX,
        &[0x55, 0x01, 0x02, 0xaa, lo, hi, 0xaa, 0xaa],
    )
    .expect("eight bytes")
}

/// `23 k 23 nL nH data crc` for the block starting at `offset`, where k
/// counts the 8 KiB blocks after this one.
pub fn block(image: &[u8], offset: usize) -> Vec<u8> {
    let remaining = image.len() - offset;
    let n = remaining.min(BLOCK);
    let k = ((remaining - 1) >> 13) as u8;
    let data = &image[offset..offset + n];
    let [lo, hi] = (n as u16).to_le_bytes();
    let mut bytes = vec![MARK, k, MARK, lo, hi];
    bytes.extend_from_slice(data);
    bytes.push(crc8(data));
    bytes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Entering,
    Writing,
    Completing,
    Verifying,
    Finished,
}

impl Stage {
    pub fn text(self) -> &'static str {
        match self {
            Self::Entering => "Starting the bootloader",
            Self::Writing => "Writing",
            Self::Completing => "Waiting for completion",
            Self::Verifying => "Reading the new version",
            Self::Finished => "Finished",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Updated {
    /// RID 14 and RID 37 as read after the update.
    pub application: [u8; 4],
    pub bootloader: Option<[u8; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No `Aupgrade` on 0x7FE.
    NoBootloader,
    /// No `OK` for the block at this offset.
    NoAcknowledgement(usize),
    /// The last block was acknowledged without `complete`.
    Incomplete,
    /// Written, but RID 14 did not answer afterwards.
    Unverified,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBootloader => f.write_str("no Aupgrade reply from the bootloader"),
            Self::NoAcknowledgement(offset) => write!(f, "no OK for the block at byte {offset}"),
            Self::Incomplete => f.write_str("no complete reply after the last block"),
            Self::Unverified => f.write_str("no firmware version after the update"),
        }
    }
}

pub struct LegacyUpdate {
    motor: Motor,
    image: Vec<u8>,
    stage: Stage,
    offset: usize,
    sent: usize,
    complete: bool,
    awaiting: bool,
    versions: [Option<[u8; 4]>; 2],
    verifying_since: Option<Instant>,
    outcome: Option<Result<Updated, Failure>>,
}

impl LegacyUpdate {
    /// The image must not be empty.
    pub fn new(motor: Motor, image: Vec<u8>) -> Option<Self> {
        (!image.is_empty()).then_some(Self {
            motor,
            image,
            stage: Stage::Entering,
            offset: 0,
            sent: 0,
            complete: false,
            awaiting: true,
            versions: [None; 2],
            verifying_since: None,
            outcome: None,
        })
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// Bytes acknowledged and the file length.
    pub fn progress(&self) -> (usize, usize) {
        (self.offset, self.image.len())
    }

    pub fn outcome(&self) -> Option<&Result<Updated, Failure>> {
        self.outcome.as_ref()
    }

    fn finish(&mut self, outcome: Result<Updated, Failure>) -> Step {
        self.stage = Stage::Finished;
        self.outcome = Some(outcome);
        Step::Finished
    }

    fn write_block(&mut self) -> Step {
        self.stage = Stage::Writing;
        self.awaiting = true;
        let bytes = block(&self.image, self.offset);
        self.sent = bytes.len() - 6;
        let frames = bytes
            .chunks(8)
            .map(|c| Frame::classic(self.motor.esc, c).expect("chunk of at most 8 bytes"))
            .collect();
        Step::Send(frames, BLOCK_WAIT)
    }

    fn query_versions(&mut self) -> Step {
        self.stage = Stage::Verifying;
        self.awaiting = true;
        let frames = VERSIONS.map(|rid| self.motor.read(rid).request()).to_vec();
        Step::Send(frames, VERIFY_WAIT)
    }

    fn acknowledged(&mut self, now: Instant) -> Step {
        self.offset += self.sent;
        if self.offset < self.image.len() {
            return self.write_block();
        }
        if self.complete {
            return self.restarted(now);
        }
        self.stage = Stage::Completing;
        Step::Wait(COMPLETE_WAIT)
    }

    fn restarted(&mut self, now: Instant) -> Step {
        self.verifying_since = Some(now);
        self.query_versions()
    }

    fn version_reply(&mut self, frame: &Frame) -> Option<Step> {
        for (slot, rid) in self.versions.iter_mut().zip(VERSIONS) {
            *slot = slot.or_else(|| self.motor.read(rid).reply_value(frame));
        }
        match self.versions {
            [Some(application), Some(bootloader)] => Some(self.finish(Ok(Updated {
                application,
                bootloader: Some(bootloader),
            }))),
            _ => None,
        }
    }
}

fn text(frame: &Frame, from: Option<StandardId>, prefix: &[u8]) -> bool {
    frame.format() == Format::Classic
        && from.is_none_or(|id| frame.id() == Id::Standard(id))
        && frame.data().starts_with(prefix)
}

impl Procedure for LegacyUpdate {
    fn begin(&mut self, _: Instant) -> Step {
        Step::Send(vec![enter_request(self.motor.esc)], ENTER_WAIT)
    }

    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step> {
        // DMTool looks for `complete` without restricting the ID.
        if self.stage != Stage::Entering && text(frame, None, b"complete") {
            self.complete = true;
            if self.stage == Stage::Completing {
                return Some(self.restarted(now));
            }
        }
        match self.stage {
            Stage::Entering if text(frame, Some(BOOT_REPLY), b"Aupgrade") => {
                Some(self.write_block())
            }
            Stage::Writing if self.awaiting && text(frame, Some(BOOT_REPLY), b"OK") => {
                Some(self.acknowledged(now))
            }
            Stage::Verifying => self.version_reply(frame),
            _ => None,
        }
    }

    fn expire(&mut self, now: Instant) -> Step {
        match self.stage {
            Stage::Entering => self.finish(Err(Failure::NoBootloader)),
            Stage::Writing => self.finish(Err(Failure::NoAcknowledgement(self.offset))),
            Stage::Completing => self.finish(Err(Failure::Incomplete)),
            Stage::Verifying => {
                let since = self.verifying_since.unwrap_or(now);
                if now - since < VERIFY_LIMIT {
                    return self.query_versions();
                }
                match self.versions[0] {
                    Some(application) => self.finish(Ok(Updated {
                        application,
                        bootloader: self.versions[1],
                    })),
                    None => self.finish(Err(Failure::Unverified)),
                }
            }
            Stage::Finished => Step::Finished,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motor() -> Motor {
        Motor {
            esc: StandardId::new(0x11).unwrap(),
            master: StandardId::ZERO,
        }
    }

    fn boot(text: &[u8]) -> Frame {
        Frame::classic(BOOT_REPLY, text).unwrap()
    }

    #[test]
    fn frames_the_request_and_the_blocks_as_documented() {
        assert_eq!(
            enter_request(motor().esc).data(),
            [0x55, 0x01, 0x02, 0xaa, 0x11, 0x00, 0xaa, 0xaa]
        );
        let image: Vec<u8> = (0..BLOCK + 3).map(|i| i as u8).collect();
        let first = block(&image, 0);
        assert_eq!(first[..5], [0x23, 1, 0x23, 0x00, 0x20]);
        assert_eq!(first.len(), BLOCK + 6);
        assert_eq!(*first.last().unwrap(), crc8(&image[..BLOCK]));
        assert_eq!(
            block(&image, BLOCK),
            [0x23, 0, 0x23, 3, 0, 0, 1, 2, crc8(&[0, 1, 2])]
        );
        // Exactly two blocks: k is 1 for the first, 0 for the last.
        assert_eq!(block(&vec![0; 2 * BLOCK], 0)[1], 1);
        assert_eq!(crc8(b"123456789"), 0xa1, "CRC-8/MAXIM-DOW check value");
    }

    #[test]
    fn writes_every_block_and_reads_the_version_back() {
        let now = Instant::now();
        let image = vec![7; BLOCK + 10];
        let mut u = LegacyUpdate::new(motor(), image).unwrap();
        u.begin(now);
        let Some(Step::Send(frames, _)) = u.receive(&boot(b"Aupgrade"), now) else {
            panic!()
        };
        assert_eq!(frames.len(), (BLOCK + 6).div_ceil(8));
        assert!(frames.iter().all(|f| f.id() == Id::Standard(motor().esc)));
        assert_eq!(
            u.receive(&boot(b"OK"), now)
                .map(|s| matches!(s, Step::Send(..))),
            Some(true)
        );
        assert_eq!(u.progress(), (BLOCK, BLOCK + 10));
        assert_eq!(
            u.receive(&boot(b"OK"), now),
            Some(Step::Wait(COMPLETE_WAIT))
        );
        let anywhere = Frame::classic(StandardId::new(0x123).unwrap(), b"complete").unwrap();
        let Some(Step::Send(reads, _)) = u.receive(&anywhere, now) else {
            panic!()
        };
        assert_eq!(reads.len(), 2);
        let reply = |rid, v: [u8; 4]| {
            Frame::classic(
                StandardId::ZERO,
                &[0x11, 0, 0x33, rid, v[0], v[1], v[2], v[3]],
            )
            .unwrap()
        };
        assert_eq!(u.receive(&reply(14, *b"6621"), now), None);
        assert_eq!(
            u.receive(&reply(37, [1, 0, 0, 0]), now),
            Some(Step::Finished)
        );
        assert_eq!(
            u.outcome(),
            Some(&Ok(Updated {
                application: *b"6621",
                bootloader: Some([1, 0, 0, 0])
            }))
        );
    }

    #[test]
    fn silence_at_any_stage_is_a_failure() {
        let now = Instant::now();
        let mut u = LegacyUpdate::new(motor(), vec![1; 10]).unwrap();
        u.begin(now);
        assert_eq!(u.receive(&boot(b"OK"), now), None, "OK before Aupgrade");
        u.expire(now);
        assert_eq!(u.outcome(), Some(&Err(Failure::NoBootloader)));

        let mut u = LegacyUpdate::new(motor(), vec![1; 10]).unwrap();
        u.begin(now);
        u.receive(&boot(b"Aupgrade"), now);
        u.expire(now);
        assert_eq!(u.outcome(), Some(&Err(Failure::NoAcknowledgement(0))));

        let mut u = LegacyUpdate::new(motor(), vec![1; 10]).unwrap();
        u.begin(now);
        u.receive(&boot(b"Aupgrade"), now);
        u.receive(&boot(b"OK"), now);
        u.expire(now);
        assert_eq!(u.outcome(), Some(&Err(Failure::Incomplete)));

        let mut u = LegacyUpdate::new(motor(), vec![1; 10]).unwrap();
        u.begin(now);
        u.receive(&boot(b"Aupgrade"), now);
        u.receive(&boot(b"complete"), now);
        u.receive(&boot(b"OK"), now);
        assert_eq!(u.stage(), Stage::Verifying);
        u.expire(now + VERIFY_LIMIT);
        assert_eq!(u.outcome(), Some(&Err(Failure::Unverified)));
        assert!(LegacyUpdate::new(motor(), vec![]).is_none());
    }
}
