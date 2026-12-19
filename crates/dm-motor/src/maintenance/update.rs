//! Motor firmware update over V0 (docs/protocol/can-protocol.md#v0-の更新手順).
//!
//! The application is moved to its bootloader with 00/02 → 00/07 → 00/01.
//! In the bootloader 00/02 → 00/03 → 00/04 … → 00/05 → 00/06 write the image,
//! and 00/01 reads the application version back.
use super::Command;
use super::image::{Image, ImageError};
use super::{Procedure, Step, V0Link};
use crate::Side;
use crate::v0::{self, DeviceInfo, Pair};
use can::{Frame, StandardId};
use std::{
    fmt,
    time::{Duration, Instant},
};

pub const INFO: Command = v0::DEVICE_INFO;
pub const REQUEST: Command = (0x00, 0x02);
pub const BEGIN: Command = (0x00, 0x03);
pub const DATA: Command = (0x00, 0x04);
pub const FINISH: Command = (0x00, 0x05);
pub const EXECUTE: Command = (0x00, 0x06);
pub const REBOOT: Command = (0x00, 0x07);
/// The fixed payload DMTool sends with 00/07.
const REBOOT_PAYLOAD: [u8; 2] = [0x01, 0x00];
const WAIT: Duration = Duration::from_millis(1000);
pub const CHUNK: usize = 256;
/// Flow attempts including the first.
const ATTEMPTS: u8 = 3;
/// Error codes that restart the flow: 1, 2, 3, 4, 5, 9 and 12.
const RETRY_MASK: u32 = 0x123e;
/// Rounds of 00/01 on the normal and the boot ID after 00/07.
const BOOT_ROUNDS: u8 = 3;
/// How long the restarted application may take to report its version.
pub const VERIFY_LIMIT: Duration = Duration::from_secs(10);
const VERIFY_GAP: Duration = Duration::from_millis(300);

/// DMTool's names for the error codes of update replies.
pub fn error_name(code: u8) -> &'static str {
    match code {
        0 => "NONE",
        1 => "NOT_READY",
        2 => "PROTO",
        3 => "PROTO_HASH",
        4 => "PROJ_STR",
        5 => "FW_SIZE",
        6 => "IMG_MAGIC",
        7 => "IMG_HEADER_VER",
        8 => "IMG_PUBKEY_FP",
        9 => "IMG_HASH",
        10 => "IMG_SIG",
        11 => "FLASH_ACCESS",
        12 => "PROJ_NAME",
        255 => "OTHER",
        _ => "UNKNOWN",
    }
}

pub fn retryable(code: u8) -> bool {
    code < 32 && RETRY_MASK >> code & 1 == 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// 00/01 on the normal ID, then the boot ID.
    Locating,
    /// 00/02 to the running application.
    Announcing,
    Rebooting,
    /// Waiting for the bootloader to answer 00/01.
    Booting,
    Requesting,
    Beginning,
    Transferring,
    Concluding,
    Executing,
    /// Reading the application version after the update.
    Verifying,
    Finished,
}

impl Stage {
    pub fn text(self) -> &'static str {
        match self {
            Self::Locating => "Checking the device state",
            Self::Announcing => "Requesting the update",
            Self::Rebooting => "Restarting into the bootloader",
            Self::Booting => "Waiting for the bootloader",
            Self::Requesting => "Sending the image header",
            Self::Beginning => "Starting the update",
            Self::Transferring => "Writing",
            Self::Concluding => "Sending the SHA-256",
            Self::Executing => "Applying the image",
            Self::Verifying => "Reading the new version",
            Self::Finished => "Finished",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Updated {
    /// Application version read after the update.
    pub application: u32,
    /// Version field of the written image; it need not equal the application.
    pub image_version: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The device answered with an update error code.
    Rejected {
        command: Command,
        code: u8,
    },
    NoReply(Command),
    /// No bootloader answered 00/01 after 00/07.
    NoBootloader,
    /// The update ran, but no application version came back in time.
    Unverified,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected {
                command: (s, n),
                code,
            } => write!(f, "{s:02X}/{n:02X} returned {} ({code})", error_name(*code)),
            Self::NoReply((s, n)) => write!(f, "no reply to {s:02X}/{n:02X}"),
            Self::NoBootloader => f.write_str("the bootloader did not answer"),
            Self::Unverified => f.write_str("no application version after the update"),
        }
    }
}

pub struct Update {
    image: Image,
    destination: Pair,
    /// Normal request ID, then the bootloader ID.
    targets: [StandardId; 2],
    queried: usize,
    /// The ID that confirmed the bootloader carries the update.
    target: StandardId,
    link: V0Link,
    stage: Stage,
    awaiting: bool,
    round: u8,
    attempt: u8,
    written: usize,
    verifying_since: Option<Instant>,
    outcome: Option<Result<Updated, Failure>>,
}

impl Update {
    /// The image must hold the header DMTool parses. None when the motor ID
    /// has no V0 request ID.
    pub fn new(esc: StandardId, side: Side, image: Image) -> Result<Option<Self>, ImageError> {
        image.check_header()?;
        let Some(normal) = v0::request_id(esc) else {
            return Ok(None);
        };
        let destination = match side {
            Side::Normal(pair) => pair,
            Side::Boot => v0::DESTINATIONS[0],
        };
        Ok(Some(Self {
            image,
            destination,
            targets: [normal, v0::BOOT_ID],
            queried: 0,
            target: normal,
            link: V0Link::new(esc),
            stage: Stage::Locating,
            awaiting: true,
            round: 0,
            attempt: 0,
            written: 0,
            verifying_since: None,
            outcome: None,
        }))
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// Bytes acknowledged and the file length.
    pub fn progress(&self) -> (usize, usize) {
        (self.written, self.image.len())
    }

    /// Flow attempt, from 1.
    pub fn attempt(&self) -> u8 {
        self.attempt + 1
    }

    pub fn outcome(&self) -> Option<&Result<Updated, Failure>> {
        self.outcome.as_ref()
    }

    fn send(&mut self, stage: Stage, to: StandardId, command: Command, payload: &[u8]) -> Step {
        self.stage = stage;
        self.awaiting = true;
        Step::Send(V0Link::frames(to, self.destination, command, payload), WAIT)
    }

    fn query(&mut self, stage: Stage, queried: usize) -> Step {
        self.queried = queried;
        self.send(stage, self.targets[queried], INFO, &[])
    }

    fn finish(&mut self, outcome: Result<Updated, Failure>) -> Step {
        self.stage = Stage::Finished;
        self.outcome = Some(outcome);
        Step::Finished
    }

    /// Restart the whole flow for the codes DMTool retries.
    fn rejected(&mut self, command: Command, code: u8) -> Step {
        if retryable(code) && self.attempt + 1 < ATTEMPTS {
            self.attempt += 1;
            self.written = 0;
            return self.query(Stage::Locating, 0);
        }
        self.finish(Err(Failure::Rejected { command, code }))
    }

    /// Boot state is an application version of FF FF FF FF.
    fn located(&mut self, info: &DeviceInfo) -> Option<Step> {
        match self.stage {
            Stage::Locating | Stage::Booting if info.without_application() => {
                self.target = self.targets[self.queried];
                Some(self.request())
            }
            Stage::Locating => {
                let request = self.image.update_request();
                Some(self.send(Stage::Announcing, self.targets[0], REQUEST, &request))
            }
            // The application has not restarted yet.
            _ => None,
        }
    }

    fn request(&mut self) -> Step {
        let request = self.image.update_request();
        self.send(Stage::Requesting, self.target, REQUEST, &request)
    }

    fn next_chunk(&mut self) -> Step {
        if self.written >= self.image.len() {
            let digest = self.image.digest();
            return self.send(Stage::Concluding, self.target, FINISH, &digest);
        }
        let end = (self.written + CHUNK).min(self.image.len());
        let data = &self.image.bytes()[self.written..end];
        let seq = (self.written / CHUNK) as u32;
        let mut payload = Vec::with_capacity(6 + data.len());
        payload.extend_from_slice(&seq.to_le_bytes());
        payload.extend_from_slice(&(data.len() as u16).to_le_bytes());
        payload.extend_from_slice(data);
        self.send(Stage::Transferring, self.target, DATA, &payload)
    }

    fn advanced(&mut self, code: u8, now: Instant) -> Step {
        let command = self.command();
        if code != 0 {
            return self.rejected(command, code);
        }
        match self.stage {
            Stage::Announcing => {
                self.send(Stage::Rebooting, self.targets[0], REBOOT, &REBOOT_PAYLOAD)
            }
            Stage::Requesting => self.send(Stage::Beginning, self.target, BEGIN, &[]),
            Stage::Beginning => self.next_chunk(),
            Stage::Transferring => {
                self.written = (self.written + CHUNK).min(self.image.len());
                self.next_chunk()
            }
            Stage::Concluding => self.send(Stage::Executing, self.target, EXECUTE, &[]),
            Stage::Executing => {
                self.verifying_since = Some(now);
                self.query(Stage::Verifying, 0)
            }
            _ => unreachable!("only acknowledged stages advance"),
        }
    }

    /// The command awaited in the current stage.
    fn command(&self) -> Command {
        match self.stage {
            Stage::Locating | Stage::Booting | Stage::Verifying | Stage::Finished => INFO,
            Stage::Announcing | Stage::Requesting => REQUEST,
            Stage::Rebooting => REBOOT,
            Stage::Beginning => BEGIN,
            Stage::Transferring => DATA,
            Stage::Concluding => FINISH,
            Stage::Executing => EXECUTE,
        }
    }

    fn verified(&mut self, info: &DeviceInfo) -> Step {
        if info.without_application() {
            self.awaiting = false;
            return Step::Wait(VERIFY_GAP);
        }
        self.finish(Ok(Updated {
            application: info.application,
            image_version: self.image.version(),
        }))
    }
}

impl Procedure for Update {
    fn begin(&mut self, _: Instant) -> Step {
        self.query(Stage::Locating, 0)
    }

    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step> {
        if !self.awaiting || self.stage == Stage::Finished {
            return None;
        }
        let command = self.command();
        // DMTool accepts bootloader replies only with the boot flag.
        let boot_only = matches!(
            self.stage,
            Stage::Requesting
                | Stage::Beginning
                | Stage::Transferring
                | Stage::Concluding
                | Stage::Executing
        );
        let length = match command {
            INFO => DeviceInfo::LENGTH,
            DATA => 5,
            _ => 1,
        };
        let reply = self
            .link
            .replies(frame, command, now)
            .into_iter()
            .find(|m| m.payload.len() >= length && (!boot_only || m.from_boot()))?;
        match self.stage {
            Stage::Locating | Stage::Booting => {
                let info = DeviceInfo::parse(&reply.payload)?;
                self.located(&info)
            }
            Stage::Verifying => {
                let info = DeviceInfo::parse(&reply.payload)?;
                Some(self.verified(&info))
            }
            Stage::Rebooting => Some(self.query(Stage::Booting, 0)),
            _ => Some(self.advanced(reply.payload[0], now)),
        }
    }

    fn expire(&mut self, now: Instant) -> Step {
        match self.stage {
            Stage::Locating if self.queried == 0 => self.query(Stage::Locating, 1),
            Stage::Locating => self.finish(Err(Failure::NoReply(INFO))),
            // DMTool checks for a reply to 00/07 but continues without one.
            Stage::Rebooting => self.query(Stage::Booting, 0),
            Stage::Booting if self.queried == 0 => self.query(Stage::Booting, 1),
            Stage::Booting if self.round + 1 < BOOT_ROUNDS => {
                self.round += 1;
                self.query(Stage::Booting, 0)
            }
            Stage::Booting => self.finish(Err(Failure::NoBootloader)),
            Stage::Verifying => {
                let since = self.verifying_since.unwrap_or(now);
                if now - since >= VERIFY_LIMIT {
                    return self.finish(Err(Failure::Unverified));
                }
                // An unanswered query moves to the other ID.
                let next = if self.awaiting {
                    1 - self.queried
                } else {
                    self.queried
                };
                self.query(Stage::Verifying, next)
            }
            Stage::Finished => Step::Finished,
            _ => {
                let command = self.command();
                self.finish(Err(Failure::NoReply(command)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{esc, feed, reply, sent};
    use super::*;

    fn image(len: usize) -> Image {
        let mut bytes: Vec<u8> = (0..len).map(|i| i as u8).collect();
        bytes[8..12].copy_from_slice(&0x0302_0006u32.to_le_bytes());
        bytes[60..69].copy_from_slice(b"SIM-MOTOR");
        Image::new(bytes).unwrap()
    }

    fn info(application: u32) -> Vec<u8> {
        DeviceInfo {
            hardware: 1,
            bootloader: 2,
            application,
            hardware_info: String::new(),
            device_info: String::new(),
        }
        .encode()
    }

    fn target(step: &Step) -> u16 {
        let Step::Send(frames, _) = step else {
            panic!("{step:?}")
        };
        let can::Id::Standard(id) = frames[0].id() else {
            panic!()
        };
        id.as_raw()
    }

    fn update(len: usize) -> Update {
        Update::new(esc(), Side::Normal(Pair(1, 0)), image(len))
            .unwrap()
            .unwrap()
    }

    /// Walk the boot phase from 00/02 to 00/06 with successful replies.
    fn write(u: &mut Update, now: Instant) -> Step {
        let mut step = feed(u, reply(REQUEST, &[0], true), now).unwrap();
        assert_eq!(sent(&step).command, 3);
        step = feed(u, reply(BEGIN, &[0], true), now).unwrap();
        let mut seq = 0u32;
        while sent(&step).command == 4 {
            let m = sent(&step);
            assert_eq!(m.payload[..4], seq.to_le_bytes());
            let n = usize::from(u16::from_le_bytes([m.payload[4], m.payload[5]]));
            assert_eq!(m.payload.len(), 6 + n);
            let mut ack = vec![0];
            ack.extend_from_slice(&seq.to_le_bytes());
            step = feed(u, reply(DATA, &ack, true), now).unwrap();
            seq += 1;
        }
        assert_eq!(seq as usize, u.image.len().div_ceil(CHUNK));
        assert_eq!(sent(&step).command, 5);
        assert_eq!(sent(&step).payload, u.image.digest());
        step = feed(u, reply(FINISH, &[0], true), now).unwrap();
        assert_eq!(sent(&step).command, 6);
        feed(u, reply(EXECUTE, &[0], true), now).unwrap()
    }

    #[test]
    fn moves_the_application_to_its_bootloader_and_writes_the_image() {
        let now = Instant::now();
        let mut u = update(1100);
        let probe = u.begin(now);
        assert_eq!(target(&probe), 0x771);
        let announce = feed(&mut u, reply(INFO, &info(0x0302_0005), false), now).unwrap();
        let m = sent(&announce);
        assert_eq!((m.command, m.payload.len()), (2, 24));
        assert_eq!(m.payload[..4], 1100u32.to_le_bytes());
        let reboot = sent(&feed(&mut u, reply(REQUEST, &[0], false), now).unwrap());
        assert_eq!((reboot.command, reboot.payload), (7, vec![1, 0]));
        // No reply to 00/07: query the normal ID, then the boot ID.
        assert_eq!(target(&u.expire(now)), 0x771);
        assert_eq!(target(&u.expire(now)), 0x7fe);
        let request = feed(&mut u, reply(INFO, &info(u32::MAX), true), now).unwrap();
        assert_eq!(target(&request), 0x7fe);
        let verify = write(&mut u, now);
        assert_eq!((target(&verify), u.stage()), (0x771, Stage::Verifying));
        assert_eq!(
            feed(&mut u, reply(INFO, &info(u32::MAX), true), now),
            Some(Step::Wait(VERIFY_GAP))
        );
        assert_eq!(target(&u.expire(now)), 0x771);
        feed(&mut u, reply(INFO, &info(0x0302_0006), false), now);
        assert_eq!(
            u.outcome(),
            Some(&Ok(Updated {
                application: 0x0302_0006,
                image_version: Some(0x0302_0006)
            }))
        );
    }

    #[test]
    fn a_device_in_its_bootloader_is_written_directly() {
        let now = Instant::now();
        let mut u = update(1024 * 4 + 10);
        u.begin(now);
        let request = feed(&mut u, reply(INFO, &info(u32::MAX), false), now).unwrap();
        assert_eq!((target(&request), sent(&request).command), (0x771, 2));
        write(&mut u, now);
    }

    #[test]
    fn boot_replies_without_the_boot_flag_are_ignored() {
        let now = Instant::now();
        let mut u = update(1024);
        u.begin(now);
        feed(&mut u, reply(INFO, &info(u32::MAX), true), now);
        assert_eq!(feed(&mut u, reply(REQUEST, &[0], false), now), None);
    }

    #[test]
    fn retryable_codes_restart_the_flow_three_times_at_most() {
        let now = Instant::now();
        let mut u = update(1024);
        u.begin(now);
        for attempt in 1..=3 {
            assert_eq!(u.attempt(), attempt);
            feed(&mut u, reply(INFO, &info(u32::MAX), true), now);
            feed(&mut u, reply(REQUEST, &[12], true), now);
        }
        assert_eq!(
            u.outcome(),
            Some(&Err(Failure::Rejected {
                command: REQUEST,
                code: 12
            }))
        );
        assert_eq!(error_name(12), "PROJ_NAME");

        let mut u = update(1024);
        u.begin(now);
        feed(&mut u, reply(INFO, &info(u32::MAX), true), now);
        feed(&mut u, reply(REQUEST, &[6], true), now);
        assert_eq!(u.attempt(), 1, "IMG_MAGIC is not retried");
        assert!(u.outcome().is_some());
    }

    #[test]
    fn silence_and_a_missing_version_are_failures() {
        let now = Instant::now();
        let mut u = update(1024);
        u.begin(now);
        feed(&mut u, reply(INFO, &info(u32::MAX), true), now);
        feed(&mut u, reply(REQUEST, &[0], true), now);
        feed(&mut u, reply(BEGIN, &[0], true), now);
        u.expire(now);
        assert_eq!(u.outcome(), Some(&Err(Failure::NoReply(DATA))));

        let mut u = update(1024);
        u.begin(now);
        feed(&mut u, reply(INFO, &info(u32::MAX), true), now);
        write(&mut u, now);
        u.expire(now + VERIFY_LIMIT);
        assert_eq!(u.outcome(), Some(&Err(Failure::Unverified)));
    }

    #[test]
    fn short_images_are_refused_before_any_frame() {
        let short = Image::new(vec![0; 100]).unwrap();
        assert!(matches!(
            Update::new(esc(), Side::Boot, short),
            Err(ImageError::NoHeader(100))
        ));
    }
}
