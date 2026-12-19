//! Messages of the V0 protocol (docs/protocol/can-protocol.md#新方式-v0). One logical
//! message carries one header and one CRC and is split into 8-byte frames.
use can::{Frame, StandardId};
use std::{
    fmt,
    time::{Duration, Instant},
};

const START: u8 = 0x5a;
const HEADER: usize = 7;
/// Header and CRC around the payload.
const OVERHEAD: usize = HEADER + 1;
/// Bits 2–11 of the control word hold the total length.
const LENGTH_BITS: u16 = 0x0ffc;
/// The total length field has 10 bits.
pub const MAX_PAYLOAD: usize = 0x3ff - OVERHEAD;
/// DMTool sets this bit in every request it encodes.
pub const FLAG_REQUEST: u16 = 1 << 12;
/// DMTool accepts a bootloader reply only with this bit.
pub const FLAG_BOOT: u16 = 1 << 13;
/// The sender nibbles of DMTool on CAN: upper 3, host type 0 and the CAN route.
pub const HOST: Pair = Pair(3, 1);
/// Destinations DMTool tries in order for the device information.
pub const DESTINATIONS: [Pair; 3] = [Pair(1, 0), Pair(2, 0), Pair(2, 1)];
/// A bootloader listens here regardless of the motor ID.
pub const BOOT_ID: StandardId = StandardId::new(0x7fe).unwrap();
const RESERVED_ID: StandardId = StandardId::new(0x7fd).unwrap();
/// Incomplete messages are discarded after this pause.
pub const ASSEMBLY_TIMEOUT: Duration = Duration::from_millis(100);

/// Upper and lower nibble of a source or destination byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pair(pub u8, pub u8);
impl Pair {
    fn byte(self) -> u8 {
        (self.0 & 15) << 4 | (self.1 & 15)
    }
    fn from_byte(b: u8) -> Self {
        Self(b >> 4, b & 15)
    }
}
impl fmt::Display for Pair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({},{})", self.0, self.1)
    }
}

/// CRC-8 with initial value 0x26 and the reflected polynomial 0x8C.
pub fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0x26, |mut crc, b| {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Start,
    /// The declared length is below the header size or beyond the input.
    Length,
    Crc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Control word bits outside the length field.
    pub flags: u16,
    pub source: Pair,
    pub destination: Pair,
    pub set: u8,
    pub command: u8,
    pub payload: Vec<u8>,
}

impl Message {
    pub fn request(destination: Pair, set: u8, command: u8, payload: &[u8]) -> Self {
        Self {
            flags: FLAG_REQUEST,
            source: HOST,
            destination,
            set,
            command,
            payload: payload.to_vec(),
        }
    }

    pub fn from_boot(&self) -> bool {
        self.flags & FLAG_BOOT != 0
    }

    /// None if the payload exceeds the length field.
    pub fn encode(&self) -> Option<Vec<u8>> {
        if self.payload.len() > MAX_PAYLOAD {
            return None;
        }
        let total = (self.payload.len() + OVERHEAD) as u16;
        let word = (total << 2) & LENGTH_BITS | self.flags & !LENGTH_BITS;
        let [lo, hi] = word.to_le_bytes();
        let mut bytes = vec![
            START,
            lo,
            hi,
            self.source.byte(),
            self.destination.byte(),
            self.set,
            self.command,
        ];
        bytes.extend_from_slice(&self.payload);
        bytes.push(crc8(&bytes));
        Some(bytes)
    }

    /// Decode the message at the start of the input. Bytes beyond its
    /// declared length belong to the next message.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.first() != Some(&START) {
            return Err(DecodeError::Start);
        }
        let total = declared_length(bytes)
            .filter(|n| (OVERHEAD..=bytes.len()).contains(n))
            .ok_or(DecodeError::Length)?;
        let (body, crc) = bytes[..total].split_at(total - 1);
        if crc8(body) != crc[0] {
            return Err(DecodeError::Crc);
        }
        Ok(Self {
            flags: u16::from_le_bytes([bytes[1], bytes[2]]) & !LENGTH_BITS,
            source: Pair::from_byte(bytes[3]),
            destination: Pair::from_byte(bytes[4]),
            set: bytes[5],
            command: bytes[6],
            payload: body[HEADER..].to_vec(),
        })
    }

    /// Classic frames of up to 8 bytes in order; the last carries the rest.
    pub fn frames(&self, id: StandardId) -> Option<Vec<Frame>> {
        let bytes = self.encode()?;
        Some(
            bytes
                .chunks(8)
                .map(|chunk| Frame::classic(id, chunk).expect("chunk of at most 8 bytes"))
                .collect(),
        )
    }
}

fn declared_length(bytes: &[u8]) -> Option<usize> {
    let word = u16::from_le_bytes([*bytes.get(1)?, *bytes.get(2)?]);
    Some(usize::from((word & LENGTH_BITS) >> 2))
}

/// Normal requests go to 0x770 plus the low byte of the motor ID. None when
/// the sum leaves the standard identifier range.
pub fn request_id(esc: StandardId) -> Option<StandardId> {
    StandardId::new(0x770 + (esc.as_raw() & 0xff))
}

/// The identifiers DMTool passes to its V0 parser for a motor. They share one
/// reassembly buffer.
pub fn reply_ids(esc: StandardId) -> Vec<StandardId> {
    let normal = StandardId::new(0x7b0 + (esc.as_raw() & 0xff));
    normal.into_iter().chain([RESERVED_ID, BOOT_ID]).collect()
}

/// Joins frame data into messages. Bytes before a start byte and messages
/// failing the length or CRC check are skipped one byte at a time.
#[derive(Default)]
pub struct Reassembler {
    pending: Vec<u8>,
    fed: Option<Instant>,
}

impl Reassembler {
    pub fn feed(&mut self, data: &[u8], now: Instant) -> Vec<Message> {
        if self
            .fed
            .is_some_and(|t| now.saturating_duration_since(t) >= ASSEMBLY_TIMEOUT)
        {
            self.pending.clear();
        }
        self.fed = Some(now);
        self.pending.extend_from_slice(data);
        let mut messages = Vec::new();
        while let Some(start) = self.pending.iter().position(|&b| b == START) {
            self.pending.drain(..start);
            let Some(total) = declared_length(&self.pending) else {
                return messages;
            };
            if total >= OVERHEAD && self.pending.len() < total {
                return messages;
            }
            match Message::decode(&self.pending) {
                Ok(message) => {
                    self.pending.drain(..total);
                    messages.push(message);
                }
                Err(_) => {
                    self.pending.remove(0);
                }
            }
        }
        self.pending.clear();
        messages
    }
}

/// Command pair of the device information query.
pub const DEVICE_INFO: (u8, u8) = (0x00, 0x01);

/// Reply to 00/01 (docs/protocol/v0-fields.md#0001-返信-44-b).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub hardware: u32,
    pub bootloader: u32,
    pub application: u32,
    pub hardware_info: String,
    pub device_info: String,
}

impl DeviceInfo {
    pub const LENGTH: usize = 44;

    pub fn request(destination: Pair) -> Message {
        Message::request(destination, DEVICE_INFO.0, DEVICE_INFO.1, &[])
    }

    /// Bytes beyond the first 44 are ignored.
    pub fn parse(payload: &[u8]) -> Option<Self> {
        let payload = payload.get(..Self::LENGTH)?;
        let word = |i: usize| u32::from_le_bytes(payload[i..i + 4].try_into().unwrap());
        Some(Self {
            hardware: word(0),
            bootloader: word(4),
            application: word(8),
            hardware_info: latin1(&payload[12..28]),
            device_info: latin1(&payload[28..44]),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(Self::LENGTH);
        for v in [self.hardware, self.bootloader, self.application] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        for text in [&self.hardware_info, &self.device_info] {
            let mut field = [0; 16];
            for (slot, c) in field.iter_mut().zip(text.chars()) {
                *slot = u8::try_from(c).unwrap_or(b'?');
            }
            bytes.extend_from_slice(&field);
        }
        bytes
    }

    /// The update procedure treats FF FF FF FF as a device without an
    /// application, i.e. one that stays in its bootloader.
    pub fn without_application(&self) -> bool {
        self.application == u32::MAX
    }
}

/// Text up to the first NUL, one character per byte.
fn latin1(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| char::from(b))
        .collect()
}

/// Four decimal components from the most significant byte, e.g.
/// 0x03020005 as 3.2.0.5.
pub fn version_text(v: u32) -> String {
    let [a, b, c, d] = v.to_be_bytes();
    format!("{a}.{b}.{c}.{d}")
}
