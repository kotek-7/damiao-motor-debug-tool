//! V0 parameters by key (docs/protocol/v0-fields.md#パラメータと診断): 01/09 reads
//! one, 01/0A writes one, 01/0B saves all and 01/0E resets all. Operations
//! run one after another; each waits 1000 ms for its reply.
use super::{Command, Procedure, Status, Step, V0Link, detail};
use crate::v0::{self, Pair};
use can::{Frame, StandardId};
use std::{
    fmt,
    time::{Duration, Instant},
};

pub const READ: Command = (0x01, 0x09);
pub const WRITE: Command = (0x01, 0x0a);
pub const SAVE: Command = (0x01, 0x0b);
pub const RESET: Command = (0x01, 0x0e);
const WAIT: Duration = Duration::from_millis(1000);
pub const READ_LENGTH: usize = 81;
const WRITE_LENGTH: usize = 13;
const RESULT_LENGTH: usize = 5;

/// The type code of a value. 8-bit values occupy only the first byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    F32 = 0,
    U8 = 1,
    I8 = 2,
    U32 = 3,
    I32 = 4,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::F32, Self::U8, Self::I8, Self::U32, Self::I32];

    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|k| *k as u32 == code)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::U8 => "u8",
            Self::I8 => "i8",
            Self::U32 => "u32",
            Self::I32 => "i32",
        }
    }

    /// The accepted range as text.
    pub fn range(self) -> &'static str {
        match self {
            Self::F32 => "finite number",
            Self::U8 => "0–255",
            Self::I8 => "−128–127",
            Self::U32 => "0–4294967295",
            Self::I32 => "−2147483648–2147483647",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    F32(f32),
    U8(u8),
    I8(i8),
    U32(u32),
    I32(i32),
}

impl Value {
    pub fn kind(self) -> Kind {
        match self {
            Self::F32(_) => Kind::F32,
            Self::U8(_) => Kind::U8,
            Self::I8(_) => Kind::I8,
            Self::U32(_) => Kind::U32,
            Self::I32(_) => Kind::I32,
        }
    }

    /// The four value bytes of a request; 8-bit values leave three zeros.
    pub fn bytes(self) -> [u8; 4] {
        match self {
            Self::F32(v) => v.to_le_bytes(),
            Self::U8(v) => [v, 0, 0, 0],
            Self::I8(v) => [v as u8, 0, 0, 0],
            Self::U32(v) => v.to_le_bytes(),
            Self::I32(v) => v.to_le_bytes(),
        }
    }

    /// 8-bit types read only the first byte.
    pub fn decode(kind: Kind, raw: [u8; 4]) -> Self {
        match kind {
            Kind::F32 => Self::F32(f32::from_le_bytes(raw)),
            Kind::U8 => Self::U8(raw[0]),
            Kind::I8 => Self::I8(raw[0] as i8),
            Kind::U32 => Self::U32(u32::from_le_bytes(raw)),
            Kind::I32 => Self::I32(i32::from_le_bytes(raw)),
        }
    }

    /// Integers also accept a 0x prefix.
    pub fn parse(kind: Kind, text: &str) -> Result<Self, InvalidValue> {
        let text = text.trim();
        if kind == Kind::F32 {
            let v: f32 = text.parse().map_err(|_| InvalidValue::NotANumber)?;
            return v
                .is_finite()
                .then_some(Self::F32(v))
                .ok_or(InvalidValue::OutOfRange);
        }
        let v = integer(text).ok_or(InvalidValue::NotANumber)?;
        let fit = match kind {
            Kind::U8 => u8::try_from(v).map(Self::U8).ok(),
            Kind::I8 => i8::try_from(v).map(Self::I8).ok(),
            Kind::U32 => u32::try_from(v).map(Self::U32).ok(),
            Kind::I32 => i32::try_from(v).map(Self::I32).ok(),
            Kind::F32 => unreachable!(),
        };
        fit.ok_or(InvalidValue::OutOfRange)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::F32(v) => v.fmt(f),
            Self::U8(v) => v.fmt(f),
            Self::I8(v) => v.fmt(f),
            Self::U32(v) => v.fmt(f),
            Self::I32(v) => v.fmt(f),
        }
    }
}

fn integer(text: &str) -> Option<i64> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let magnitude = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse().ok()?,
    };
    Some(if negative { -magnitude } else { magnitude })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidValue {
    NotANumber,
    OutOfRange,
}

impl fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotANumber => "not a number of this type",
            Self::OutOfRange => "out of range for this type",
        })
    }
}
impl std::error::Error for InvalidValue {}

/// A typed value as received. Unknown type codes keep the raw bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub code: u32,
    pub raw: [u8; 4],
}

impl Field {
    pub fn kind(self) -> Option<Kind> {
        Kind::from_code(self.code)
    }

    pub fn value(self) -> Option<Value> {
        Some(Value::decode(self.kind()?, self.raw))
    }

    /// Whether the motor holds `value`, compared in its own type.
    pub fn holds(self, value: Value) -> bool {
        self.kind() == Some(value.kind()) && self.value().map(Value::bytes) == Some(value.bytes())
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.value() {
            Some(v) => v.fmt(f),
            None => write!(f, "type {} · {}", self.code, hex(&self.raw)),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Result byte and detail of a device reply. Success is a result of 0 or 4
/// with a detail that is not negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ack {
    pub status: Status,
    pub detail: i32,
}

impl Ack {
    pub fn succeeded(self) -> bool {
        self.status.completed() && self.detail >= 0
    }

    /// None on success.
    pub fn failure(self) -> Option<String> {
        if self.succeeded() {
            return None;
        }
        Some(match self.status.0 {
            0 | 4 => format!("detail {}", self.detail),
            2 | 5 => self.status.text().to_owned(),
            _ => format!("{}, detail {}", self.status, self.detail),
        })
    }
}

/// One parameter as read by 01/09.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: u32,
    pub ack: Ack,
    pub current: Field,
    pub default: Field,
    pub name: String,
    /// The label next to the current value, presumably its unit.
    pub unit: String,
}

impl Entry {
    fn parse(p: &[u8]) -> Self {
        let word = |i: usize| u32::from_le_bytes(p[i..i + 4].try_into().unwrap());
        let raw = |i: usize| -> [u8; 4] { p[i..i + 4].try_into().unwrap() };
        Self {
            key: word(1),
            ack: Ack {
                status: Status(p[0]),
                detail: detail(p, 69).expect("length checked"),
            },
            current: Field {
                code: word(5),
                raw: raw(9),
            },
            default: Field {
                code: word(13),
                raw: raw(17),
            },
            name: latin1(&p[21..53]),
            unit: latin1(&p[53..69]),
        }
    }

    /// The 81-byte 01/09 reply.
    pub fn encode(&self) -> Vec<u8> {
        let mut p = vec![self.ack.status.0];
        p.extend_from_slice(&self.key.to_le_bytes());
        for field in [self.current, self.default] {
            p.extend_from_slice(&field.code.to_le_bytes());
            p.extend_from_slice(&field.raw);
        }
        for (text, width) in [(&self.name, 32), (&self.unit, 16)] {
            let mut bytes: Vec<u8> = text
                .chars()
                .map(|c| u8::try_from(c).unwrap_or(b'?'))
                .take(width)
                .collect();
            bytes.resize(width, 0);
            p.extend_from_slice(&bytes);
        }
        p.extend_from_slice(&self.ack.detail.to_le_bytes());
        p.resize(READ_LENGTH, 0);
        p
    }
}

fn latin1(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| char::from(b))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operation {
    Read(u32),
    Write(u32, Value),
    Save,
    Reset,
}

impl Operation {
    fn command(self) -> Command {
        match self {
            Self::Read(_) => READ,
            Self::Write(..) => WRITE,
            Self::Save => SAVE,
            Self::Reset => RESET,
        }
    }

    fn payload(self) -> Vec<u8> {
        let mut p = match self {
            Self::Read(key) => key.to_le_bytes().to_vec(),
            Self::Write(key, value) => {
                let mut p = key.to_le_bytes().to_vec();
                p.extend_from_slice(&(value.kind() as u32).to_le_bytes());
                p.extend_from_slice(&value.bytes());
                p
            }
            Self::Save | Self::Reset => return vec![],
        };
        p.resize(p.len() + 8, 0);
        p
    }

    fn reply_length(self) -> usize {
        match self {
            Self::Read(_) => READ_LENGTH,
            Self::Write(..) => WRITE_LENGTH,
            Self::Save | Self::Reset => RESULT_LENGTH,
        }
    }
}

/// Outcomes produced on the host, numbered as DMTool logs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Local {
    Unsent = -1,
    NoReply = -2,
    Short = -3,
}

impl fmt::Display for Local {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsent => "not sent",
            Self::NoReply => "no reply",
            Self::Short => "reply too short",
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Entry(Entry),
    Ack(Ack),
}

impl Reply {
    pub fn ack(&self) -> Ack {
        match self {
            Self::Entry(e) => e.ack,
            Self::Ack(a) => *a,
        }
    }
}

pub type Outcome = Result<Reply, Local>;

/// Runs the operations in order and keeps every outcome.
pub struct Exchange {
    request: StandardId,
    destination: Pair,
    link: V0Link,
    operations: Vec<Operation>,
    outcomes: Vec<Outcome>,
}

impl Exchange {
    /// None when the motor ID has no V0 request ID.
    pub fn new(esc: StandardId, destination: Pair, operations: Vec<Operation>) -> Option<Self> {
        Some(Self {
            request: v0::request_id(esc)?,
            destination,
            link: V0Link::new(esc),
            operations,
            outcomes: vec![],
        })
    }

    /// Write each value, then read every written key back.
    pub fn write_and_verify(
        esc: StandardId,
        destination: Pair,
        writes: &[(u32, Value)],
    ) -> Option<Self> {
        let operations = writes
            .iter()
            .map(|(k, v)| Operation::Write(*k, *v))
            .chain(writes.iter().map(|(k, _)| Operation::Read(*k)))
            .collect();
        Self::new(esc, destination, operations)
    }

    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    pub fn outcomes(&self) -> &[Outcome] {
        &self.outcomes
    }

    /// Every operation with its outcome; those never sent count as unsent.
    pub fn results(&self) -> Vec<(Operation, Outcome)> {
        self.operations
            .iter()
            .enumerate()
            .map(|(i, op)| {
                let outcome = self.outcomes.get(i).cloned().unwrap_or(Err(Local::Unsent));
                (*op, outcome)
            })
            .collect()
    }

    fn current(&self) -> Option<Operation> {
        self.operations.get(self.outcomes.len()).copied()
    }

    fn next(&mut self) -> Step {
        let Some(op) = self.current() else {
            return Step::Finished;
        };
        let frames = V0Link::frames(self.request, self.destination, op.command(), &op.payload());
        Step::Send(frames, WAIT)
    }

    fn record(&mut self, outcome: Outcome) -> Step {
        self.outcomes.push(outcome);
        self.next()
    }
}

impl Procedure for Exchange {
    fn begin(&mut self, _: Instant) -> Step {
        self.next()
    }

    fn receive(&mut self, frame: &Frame, now: Instant) -> Option<Step> {
        let op = self.current()?;
        for reply in self.link.replies(frame, op.command(), now) {
            let p = &reply.payload;
            if p.len() < op.reply_length() {
                return Some(self.record(Err(Local::Short)));
            }
            let outcome = match op {
                Operation::Read(key) => {
                    let entry = Entry::parse(p);
                    // A reply naming another key answers an earlier request.
                    if entry.key != key {
                        continue;
                    }
                    Reply::Entry(entry)
                }
                _ => Reply::Ack(Ack {
                    status: Status(p[0]),
                    detail: detail(p, 1).expect("length checked"),
                }),
            };
            return Some(self.record(Ok(outcome)));
        }
        None
    }

    fn expire(&mut self, _: Instant) -> Step {
        if self.current().is_none() {
            return Step::Finished;
        }
        self.record(Err(Local::NoReply))
    }
}

/// Keys as typed: decimal or 0x hex, separated by commas or spaces, with
/// inclusive ranges such as `0-15`.
pub fn parse_keys(text: &str) -> Result<Vec<u32>, String> {
    const MAX_KEYS: usize = 256;
    let key = |t: &str| {
        integer(t.trim())
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("“{t}” is not a key"))
    };
    let mut keys = vec![];
    for part in text.split([',', ' ']).filter(|p| !p.trim().is_empty()) {
        let (first, last) = match part.split_once('-') {
            Some((a, b)) if !a.is_empty() => (key(a)?, key(b)?),
            _ => (key(part)?, key(part)?),
        };
        if last < first {
            return Err(format!("“{part}” runs backwards"));
        }
        if (last - first) as usize >= MAX_KEYS || keys.len() + (last - first) as usize >= MAX_KEYS {
            return Err(format!("at most {MAX_KEYS} keys at once"));
        }
        keys.extend(
            (first..=last)
                .filter(|k| !keys.contains(k))
                .collect::<Vec<_>>(),
        );
    }
    if keys.is_empty() {
        return Err("no keys".into());
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::super::testing::{esc, feed, reply, sent};
    use super::*;

    fn entry(key: u32, value: Value) -> Entry {
        Entry {
            key,
            ack: Ack {
                status: Status(0),
                detail: 0,
            },
            current: Field {
                code: value.kind() as u32,
                raw: value.bytes(),
            },
            default: Field {
                code: value.kind() as u32,
                raw: value.bytes(),
            },
            name: "speed_kp".into(),
            unit: "A".into(),
        }
    }

    #[test]
    fn requests_match_the_documented_bytes() {
        let now = Instant::now();
        let mut read = Exchange::new(esc(), Pair(1, 0), vec![Operation::Read(0x0e)]).unwrap();
        let Step::Send(frames, wait) = read.begin(now) else {
            panic!()
        };
        assert_eq!(wait, WAIT);
        let bytes: Vec<u8> = frames.iter().flat_map(|f| f.data().to_vec()).collect();
        // docs/protocol/can-protocol.md#単体照合用ベクトル
        assert_eq!(
            bytes,
            [
                0x5a, 0x50, 0x10, 0x31, 0x10, 0x01, 0x09, 0x0e, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0xcf
            ]
        );
        let write = |value| {
            let mut x = Exchange::new(esc(), Pair(1, 0), vec![Operation::Write(7, value)]).unwrap();
            sent(&x.begin(now)).payload
        };
        assert_eq!(
            write(Value::F32(1.5)),
            [
                7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(
            write(Value::I8(-2)),
            [
                7, 0, 0, 0, 2, 0, 0, 0, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(
            write(Value::U32(0x0102_0304))[4..12],
            [3, 0, 0, 0, 4, 3, 2, 1]
        );
        for (op, number) in [(Operation::Save, 0x0b), (Operation::Reset, 0x0e)] {
            let mut x = Exchange::new(esc(), Pair(1, 0), vec![op]).unwrap();
            let m = sent(&x.begin(now));
            assert_eq!((m.set, m.command, m.payload.len()), (1, number, 0));
        }
    }

    #[test]
    fn eight_bit_values_use_only_the_first_byte() {
        assert_eq!(Value::decode(Kind::U8, [200, 1, 2, 3]), Value::U8(200));
        assert_eq!(Value::decode(Kind::I8, [0xff, 0xff, 0, 0]), Value::I8(-1));
        let field = Field {
            code: 1,
            raw: [9, 0xaa, 0xbb, 0xcc],
        };
        assert!(field.holds(Value::U8(9)));
        assert!(!field.holds(Value::U32(9)), "another type is not the value");
    }

    #[test]
    fn parses_values_within_their_type() {
        assert_eq!(Value::parse(Kind::U8, "255"), Ok(Value::U8(255)));
        assert_eq!(Value::parse(Kind::U8, "256"), Err(InvalidValue::OutOfRange));
        assert_eq!(Value::parse(Kind::I8, "-128"), Ok(Value::I8(-128)));
        assert_eq!(Value::parse(Kind::U32, "0x10"), Ok(Value::U32(16)));
        assert_eq!(Value::parse(Kind::U32, "-1"), Err(InvalidValue::OutOfRange));
        assert_eq!(
            Value::parse(Kind::I32, "1.5"),
            Err(InvalidValue::NotANumber)
        );
        assert_eq!(
            Value::parse(Kind::F32, "inf"),
            Err(InvalidValue::OutOfRange)
        );
        assert_eq!(Value::parse(Kind::F32, " 2.5 "), Ok(Value::F32(2.5)));
    }

    #[test]
    fn reads_writes_and_verifies_in_order() {
        let now = Instant::now();
        let writes = [(3, Value::F32(2.5)), (4, Value::U8(7))];
        let mut x = Exchange::write_and_verify(esc(), Pair(1, 0), &writes).unwrap();
        x.begin(now);
        let ok = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let next = feed(&mut x, reply(WRITE, &ok, false), now).unwrap();
        assert_eq!(sent(&next).payload[..4], [4, 0, 0, 0]);
        let mut refused = ok;
        refused[0] = 1;
        refused[1..5].copy_from_slice(&(-9i32).to_le_bytes());
        let next = feed(&mut x, reply(WRITE, &refused, false), now).unwrap();
        assert_eq!(sent(&next).command, 0x09);
        // A reply for another key is not this one.
        let other = entry(9, Value::F32(1.)).encode();
        assert_eq!(feed(&mut x, reply(READ, &other, false), now), None);
        let read = entry(3, Value::F32(2.5));
        let encoded = read.encode();
        assert_eq!(encoded.len(), READ_LENGTH);
        feed(&mut x, reply(READ, &encoded, false), now).unwrap();
        assert_eq!(x.expire(now), Step::Finished);
        let results = x.results();
        assert_eq!(
            results[0].1,
            Ok(Reply::Ack(Ack {
                status: Status(0),
                detail: 0
            }))
        );
        let failed = results[1].1.as_ref().unwrap().ack();
        assert_eq!(failed.failure().as_deref(), Some("failure (1), detail -9"));
        let Ok(Reply::Entry(e)) = &results[2].1 else {
            panic!()
        };
        assert_eq!((e.name.as_str(), e.unit.as_str()), ("speed_kp", "A"));
        assert!(e.current.holds(Value::F32(2.5)));
        assert_eq!(results[3].1, Err(Local::NoReply));
    }

    #[test]
    fn short_replies_and_unsent_operations_are_local_outcomes() {
        let now = Instant::now();
        let ops = vec![Operation::Save, Operation::Reset];
        let mut x = Exchange::new(esc(), Pair(1, 0), ops).unwrap();
        x.begin(now);
        feed(&mut x, reply(SAVE, &[0, 0, 0], false), now);
        assert_eq!(
            x.results(),
            [
                (Operation::Save, Err(Local::Short)),
                (Operation::Reset, Err(Local::Unsent))
            ]
        );
        assert_eq!(Local::Short as i32, -3);
    }

    #[test]
    fn device_results_follow_the_settings_screen() {
        let ack = |s, d| Ack {
            status: Status(s),
            detail: d,
        };
        assert_eq!(ack(4, 0).failure(), None);
        assert_eq!(ack(0, -1).failure().as_deref(), Some("detail -1"));
        assert_eq!(
            ack(5, 0).failure().as_deref(),
            Some("not supported by the device")
        );
        assert_eq!(
            ack(9, 3).failure().as_deref(),
            Some("unknown result (9), detail 3")
        );
    }

    #[test]
    fn keys_accept_lists_and_ranges() {
        assert_eq!(parse_keys("0-3, 0x10 3"), Ok(vec![0, 1, 2, 3, 16]));
        assert!(parse_keys("5-2").is_err());
        assert!(parse_keys("").is_err());
        assert!(parse_keys("0-1000").is_err());
        assert!(parse_keys("x").is_err());
    }
}
