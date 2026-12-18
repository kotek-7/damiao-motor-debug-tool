use super::Node;
use crate::{Controller, ReadError, Traffic};
use can::{Channel, Format, Frame, Id, StandardId, TransportError};
use std::{
    fmt,
    time::{Duration, Instant},
};

/// An abort code of CiA 301 §7.2.4.3.17.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbortCode(pub u32);

pub const TOGGLE_NOT_ALTERNATED: AbortCode = AbortCode(0x0503_0000);
pub const PROTOCOL_TIMED_OUT: AbortCode = AbortCode(0x0504_0000);
pub const UNKNOWN_COMMAND: AbortCode = AbortCode(0x0504_0001);
pub const LENGTH_MISMATCH: AbortCode = AbortCode(0x0607_0010);

impl AbortCode {
    pub fn meaning(self) -> &'static str {
        match self.0 {
            0x0503_0000 => "Toggle bit not alternated",
            0x0504_0000 => "SDO protocol timed out",
            0x0504_0001 => "Command specifier not valid or unknown",
            0x0504_0002 => "Invalid block size",
            0x0504_0003 => "Invalid sequence number",
            0x0504_0004 => "CRC error",
            0x0504_0005 => "Out of memory",
            0x0601_0000 => "Unsupported access to an object",
            0x0601_0001 => "Attempt to read a write-only object",
            0x0601_0002 => "Attempt to write a read-only object",
            0x0602_0000 => "Object does not exist in the object dictionary",
            0x0604_0041 => "Object cannot be mapped to the PDO",
            0x0604_0042 => "Mapped objects would exceed the PDO length",
            0x0604_0043 => "General parameter incompatibility",
            0x0604_0047 => "General internal incompatibility in the device",
            0x0606_0000 => "Access failed due to a hardware error",
            0x0607_0010 => "Data type does not match, length does not match",
            0x0607_0012 => "Data type does not match, length too high",
            0x0607_0013 => "Data type does not match, length too low",
            0x0609_0011 => "Sub-index does not exist",
            0x0609_0030 => "Invalid value for parameter",
            0x0609_0031 => "Value of parameter written too high",
            0x0609_0032 => "Value of parameter written too low",
            0x0609_0036 => "Maximum value is less than minimum value",
            0x060a_0023 => "Resource not available: SDO connection",
            0x0800_0000 => "General error",
            0x0800_0020 => "Data cannot be transferred or stored to the application",
            0x0800_0021 => "Data cannot be transferred or stored because of local control",
            0x0800_0022 => "Data cannot be transferred or stored in the present device state",
            0x0800_0023 => "No object dictionary is present",
            0x0800_0024 => "No data available",
            _ => "Unknown abort code",
        }
    }
}

impl fmt::Display for AbortCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:08X} {}", self.0, self.meaning())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdoError {
    /// The server sent an abort.
    Aborted(AbortCode),
    /// The client aborted an invalid response.
    Rejected(AbortCode),
    /// No response before the timeout. The client sent an abort.
    Timeout,
    Transport(String),
}

impl fmt::Display for SdoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Aborted(code) => write!(f, "Node aborted: {code}"),
            Self::Rejected(code) => write!(f, "Invalid response, aborted: {code}"),
            Self::Timeout => f.write_str("No SDO response before the timeout"),
            Self::Transport(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for SdoError {}

/// The next step of a transfer after one response.
#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    Send(Frame),
    Uploaded(Vec<u8>),
    Downloaded,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Aborted(AbortCode),
    /// The client must send this abort.
    Invalid(AbortCode),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    InitiateUpload,
    UploadSegment,
    InitiateDownload,
    DownloadSegment,
}

/// One expedited or segmented SDO transfer as the client of one node.
#[derive(Debug, Clone)]
pub struct Transfer {
    node: Node,
    pub index: u16,
    pub sub: u8,
    phase: Phase,
    data: Vec<u8>,
    sent: usize,
    toggle: bool,
    size: Option<usize>,
}

impl Transfer {
    pub fn upload(node: Node, index: u16, sub: u8) -> Self {
        Self::new(node, index, sub, Phase::InitiateUpload, vec![])
    }

    pub fn download(node: Node, index: u16, sub: u8, data: Vec<u8>) -> Self {
        Self::new(node, index, sub, Phase::InitiateDownload, data)
    }

    fn new(node: Node, index: u16, sub: u8, phase: Phase, data: Vec<u8>) -> Self {
        Self {
            node,
            index,
            sub,
            phase,
            data,
            sent: 0,
            toggle: false,
            size: None,
        }
    }

    pub fn request_id(&self) -> StandardId {
        self.node.cob(0x600)
    }

    pub fn response_id(&self) -> StandardId {
        self.node.cob(0x580)
    }

    /// The initiating request. Up to four bytes are expedited.
    pub fn request(&self) -> Frame {
        match self.phase {
            Phase::InitiateUpload => self.initiate(0x40, [0; 4]),
            _ if self.data.len() <= 4 && !self.data.is_empty() => {
                let mut value = [0; 4];
                value[..self.data.len()].copy_from_slice(&self.data);
                let unused = (4 - self.data.len()) as u8;
                self.initiate(0x23 | unused << 2, value)
            }
            _ => self.initiate(0x21, (self.data.len() as u32).to_le_bytes()),
        }
    }

    pub fn abort(&self, code: AbortCode) -> Frame {
        self.initiate(0x80, code.0.to_le_bytes())
    }

    fn initiate(&self, command: u8, value: [u8; 4]) -> Frame {
        let [lo, hi] = self.index.to_le_bytes();
        let [a, b, c, d] = value;
        self.frame([command, lo, hi, self.sub, a, b, c, d])
    }

    fn frame(&self, data: [u8; 8]) -> Frame {
        Frame::classic(self.request_id(), &data).expect("eight-byte SDO frame")
    }

    fn matches(&self, data: &[u8; 8]) -> bool {
        u16::from_le_bytes([data[1], data[2]]) == self.index && data[3] == self.sub
    }

    /// Feed one response of this node. None ignores a response to another
    /// object, such as a late reply to an earlier request.
    pub fn accept(&mut self, data: &[u8; 8]) -> Option<Result<Progress, Failure>> {
        let command = data[0];
        if command == 0x80 {
            let code = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
            let initiating = matches!(self.phase, Phase::InitiateUpload | Phase::InitiateDownload);
            if initiating && !self.matches(data) {
                return None;
            }
            return Some(Err(Failure::Aborted(AbortCode(code))));
        }
        match self.phase {
            Phase::InitiateUpload | Phase::InitiateDownload if !self.matches(data) => None,
            Phase::InitiateUpload => Some(self.initiated_upload(data)),
            Phase::UploadSegment => Some(self.uploaded_segment(data)),
            Phase::InitiateDownload => Some(self.initiated_download(command)),
            Phase::DownloadSegment => Some(self.downloaded_segment(command)),
        }
    }

    fn initiated_upload(&mut self, data: &[u8; 8]) -> Result<Progress, Failure> {
        let command = data[0];
        if command & 0xe0 != 0x40 {
            return Err(Failure::Invalid(UNKNOWN_COMMAND));
        }
        let expedited = command & 0x02 != 0;
        let indicated = command & 0x01 != 0;
        if expedited {
            let length = if indicated {
                4 - usize::from(command >> 2 & 3)
            } else {
                4
            };
            return Ok(Progress::Uploaded(data[4..4 + length].to_vec()));
        }
        if indicated {
            self.size = Some(u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize);
        }
        self.phase = Phase::UploadSegment;
        Ok(Progress::Send(self.segment_request()))
    }

    fn segment_request(&self) -> Frame {
        self.frame([0x60 | u8::from(self.toggle) << 4, 0, 0, 0, 0, 0, 0, 0])
    }

    fn uploaded_segment(&mut self, data: &[u8; 8]) -> Result<Progress, Failure> {
        let command = data[0];
        if command & 0xe0 != 0 {
            return Err(Failure::Invalid(UNKNOWN_COMMAND));
        }
        if (command & 0x10 != 0) != self.toggle {
            return Err(Failure::Invalid(TOGGLE_NOT_ALTERNATED));
        }
        let length = 7 - usize::from(command >> 1 & 7);
        self.data.extend_from_slice(&data[1..1 + length]);
        if command & 0x01 == 0 {
            self.toggle = !self.toggle;
            return Ok(Progress::Send(self.segment_request()));
        }
        if self.size.is_some_and(|n| n != self.data.len()) {
            return Err(Failure::Invalid(LENGTH_MISMATCH));
        }
        Ok(Progress::Uploaded(std::mem::take(&mut self.data)))
    }

    fn initiated_download(&mut self, command: u8) -> Result<Progress, Failure> {
        if command != 0x60 {
            return Err(Failure::Invalid(UNKNOWN_COMMAND));
        }
        if self.data.len() <= 4 && !self.data.is_empty() {
            return Ok(Progress::Downloaded);
        }
        self.phase = Phase::DownloadSegment;
        Ok(Progress::Send(self.next_segment()))
    }

    fn next_segment(&mut self) -> Frame {
        let rest = &self.data[self.sent..];
        let length = rest.len().min(7);
        let last = length == rest.len();
        let mut data = [0; 8];
        data[0] = u8::from(self.toggle) << 4 | ((7 - length) as u8) << 1 | u8::from(last);
        data[1..1 + length].copy_from_slice(&rest[..length]);
        self.sent += length;
        self.frame(data)
    }

    fn downloaded_segment(&mut self, command: u8) -> Result<Progress, Failure> {
        if command & 0xe0 != 0x20 {
            return Err(Failure::Invalid(UNKNOWN_COMMAND));
        }
        if (command & 0x10 != 0) != self.toggle {
            return Err(Failure::Invalid(TOGGLE_NOT_ALTERNATED));
        }
        if self.sent == self.data.len() {
            return Ok(Progress::Downloaded);
        }
        self.toggle = !self.toggle;
        Ok(Progress::Send(self.next_segment()))
    }
}

/// The response time of one SDO step.
pub const SDO_TIMEOUT: Duration = Duration::from_secs(1);

impl<C: Channel> Controller<C> {
    /// Run a transfer to completion. Uploaded bytes are returned; a download
    /// returns no bytes. Other frames on the channel are traced and skipped.
    pub fn sdo(
        &mut self,
        mut transfer: Transfer,
        timeout: Duration,
        mut trace: impl FnMut(Traffic),
    ) -> Result<Vec<u8>, SdoError> {
        let mut request = transfer.request();
        let id = Id::Standard(transfer.response_id());
        loop {
            let deadline = Instant::now() + timeout;
            let step = self.transaction(request, deadline, &mut trace, |f| {
                if f.id() != id || f.format() != Format::Classic {
                    return None;
                }
                transfer.accept(f.data().try_into().ok()?)
            });
            let progress = match step {
                Ok(Ok(progress)) => progress,
                Ok(Err(Failure::Aborted(code))) => return Err(SdoError::Aborted(code)),
                Ok(Err(Failure::Invalid(code))) => {
                    self.send_abort(&transfer, code, &mut trace);
                    return Err(SdoError::Rejected(code));
                }
                Err(ReadError(TransportError::Timeout)) => {
                    self.send_abort(&transfer, PROTOCOL_TIMED_OUT, &mut trace);
                    return Err(SdoError::Timeout);
                }
                Err(ReadError(e)) => return Err(SdoError::Transport(e.to_string())),
            };
            match progress {
                Progress::Send(next) => request = next,
                Progress::Uploaded(data) => return Ok(data),
                Progress::Downloaded => return Ok(vec![]),
            }
        }
    }

    fn send_abort(
        &mut self,
        transfer: &Transfer,
        code: AbortCode,
        trace: &mut impl FnMut(Traffic),
    ) {
        let frame = transfer.abort(code);
        let deadline = Instant::now() + Duration::from_millis(50);
        if self.channel().send(&frame, deadline).is_ok() {
            trace(Traffic::Submitted(frame));
        }
    }
}
