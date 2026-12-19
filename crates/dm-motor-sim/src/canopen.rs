//! A simulated CANopen node. Its object dictionary is the bundled EDS, which
//! it also serves at 0x1021 (Store EDS).
use can::{Format, Frame, Id};
use dm_motor::canopen::{
    AbortCode, Access, DataType, Dictionary, MAX_BITS, Mapped, NmtCommand, NmtState, Node,
    parse_integer,
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

pub const EDS: &str = include_str!("../assets/simulator.eds");

const NO_OBJECT: AbortCode = AbortCode(0x0602_0000);
const NO_SUB: AbortCode = AbortCode(0x0609_0011);
const UNSUPPORTED: AbortCode = AbortCode(0x0601_0000);
const WRITE_ONLY: AbortCode = AbortCode(0x0601_0001);
const READ_ONLY: AbortCode = AbortCode(0x0601_0002);
const NOT_MAPPABLE: AbortCode = AbortCode(0x0604_0041);
const PDO_TOO_LONG: AbortCode = AbortCode(0x0604_0042);
const LENGTH_HIGH: AbortCode = AbortCode(0x0607_0012);
const LENGTH_LOW: AbortCode = AbortCode(0x0607_0013);
const INVALID_VALUE: AbortCode = AbortCode(0x0609_0030);
const TOGGLE: AbortCode = AbortCode(0x0503_0000);
const COMMAND: AbortCode = AbortCode(0x0504_0001);
const INVALID: u32 = 1 << 31;

struct Value {
    bytes: Vec<u8>,
    data_type: DataType,
    access: Access,
    pdo_mapping: bool,
}

enum Segmented {
    Upload {
        data: Vec<u8>,
        sent: usize,
        toggle: bool,
    },
    Download {
        index: u16,
        sub: u8,
        data: Vec<u8>,
        toggle: bool,
    },
}

pub struct SimulatedNode {
    node: Node,
    values: BTreeMap<(u16, u8), Value>,
    state: NmtState,
    transfer: Option<Segmented>,
    boot_pending: bool,
    next_heartbeat: Instant,
}

impl SimulatedNode {
    pub fn new(id: u8) -> Self {
        let node = Node::new(id).expect("simulated node ID 1–127");
        let mut simulated = Self {
            node,
            values: BTreeMap::new(),
            state: NmtState::BootUp,
            transfer: None,
            boot_pending: true,
            next_heartbeat: Instant::now(),
        };
        simulated.load_defaults(0..=0xffff);
        simulated
    }

    pub fn node(&self) -> Node {
        self.node
    }

    fn load_defaults(&mut self, range: std::ops::RangeInclusive<u16>) {
        let dictionary = Dictionary::parse(EDS).expect("bundled EDS");
        for entry in dictionary.objects.iter().flat_map(|o| &o.entries) {
            if !range.contains(&entry.index) {
                continue;
            }
            let bytes = if entry.index == 0x1021 {
                EDS.as_bytes().to_vec()
            } else {
                default_bytes(entry.data_type, &entry.default, self.node)
            };
            let value = Value {
                bytes,
                data_type: entry.data_type,
                access: entry.access,
                pdo_mapping: entry.pdo_mapping,
            };
            self.values.insert((entry.index, entry.sub), value);
        }
    }

    fn reply(&self, data: [u8; 8]) -> Frame {
        Frame::classic(self.node.cob(0x580), &data).unwrap()
    }

    fn abort(&mut self, index: u16, sub: u8, code: AbortCode) -> Frame {
        self.transfer = None;
        let [lo, hi] = index.to_le_bytes();
        let [a, b, c, d] = code.0.to_le_bytes();
        self.reply([0x80, lo, hi, sub, a, b, c, d])
    }

    fn heartbeat_period(&self) -> Option<Duration> {
        let bytes = &self.values.get(&(0x1017, 0))?.bytes;
        let ms = u16::from_le_bytes(bytes[..2].try_into().ok()?);
        (ms > 0).then(|| Duration::from_millis(u64::from(ms)))
    }

    /// When the next boot-up or heartbeat message is due.
    pub fn due(&self) -> Option<Instant> {
        if self.boot_pending {
            return Some(Instant::now());
        }
        self.heartbeat_period().map(|_| self.next_heartbeat)
    }

    pub fn tick(&mut self, now: Instant) -> Option<Frame> {
        let state = if std::mem::take(&mut self.boot_pending) {
            self.state = NmtState::PreOperational;
            NmtState::BootUp
        } else if self.heartbeat_period().is_some() && now >= self.next_heartbeat {
            self.state
        } else {
            return None;
        };
        self.next_heartbeat = now + self.heartbeat_period().unwrap_or_default();
        Some(Frame::classic(self.node.cob(0x700), &[state.code()]).unwrap())
    }

    pub fn receive(&mut self, frame: &Frame) -> Option<Frame> {
        let Id::Standard(id) = frame.id() else {
            return None;
        };
        if frame.format() != Format::Classic {
            return None;
        }
        match (id.as_raw(), frame.data()) {
            (0, &[command, target]) if target == 0 || target == self.node.id() => {
                self.control(NmtCommand::from_code(command)?);
                None
            }
            (id, data) if id == self.node.cob(0x600).as_raw() => {
                let data: &[u8; 8] = data.try_into().ok()?;
                (self.state != NmtState::Stopped)
                    .then(|| self.serve(data))
                    .flatten()
            }
            _ => None,
        }
    }

    fn control(&mut self, command: NmtCommand) {
        match command {
            NmtCommand::Start => self.state = NmtState::Operational,
            NmtCommand::Stop => self.state = NmtState::Stopped,
            NmtCommand::PreOperational => self.state = NmtState::PreOperational,
            NmtCommand::ResetNode | NmtCommand::ResetCommunication => {
                let reset_all = command == NmtCommand::ResetNode;
                self.load_defaults(if reset_all {
                    0..=0xffff
                } else {
                    0x1000..=0x1fff
                });
                self.transfer = None;
                self.state = NmtState::BootUp;
                self.boot_pending = true;
            }
        }
    }

    fn serve(&mut self, data: &[u8; 8]) -> Option<Frame> {
        let command = data[0];
        let index = u16::from_le_bytes([data[1], data[2]]);
        let sub = data[3];
        match command >> 5 {
            1 => Some(self.initiate_download(index, sub, data)),
            0 => Some(self.download_segment(data)),
            2 => Some(self.initiate_upload(index, sub)),
            3 => Some(self.upload_segment(command)),
            4 => {
                self.transfer = None;
                None
            }
            _ => Some(self.abort(index, sub, COMMAND)),
        }
    }

    fn find(&self, index: u16, sub: u8) -> Result<&Value, AbortCode> {
        self.values.get(&(index, sub)).ok_or_else(|| {
            if self.values.keys().any(|(i, _)| *i == index) {
                NO_SUB
            } else {
                NO_OBJECT
            }
        })
    }

    fn initiate_upload(&mut self, index: u16, sub: u8) -> Frame {
        let value = match self.find(index, sub) {
            Ok(v) if !v.access.readable() => Err(WRITE_ONLY),
            other => other.map(|v| v.bytes.clone()),
        };
        let bytes = match value {
            Ok(bytes) => bytes,
            Err(code) => return self.abort(index, sub, code),
        };
        let [lo, hi] = index.to_le_bytes();
        if (1..=4).contains(&bytes.len()) {
            let mut reply = [
                0x43 | ((4 - bytes.len()) as u8) << 2,
                lo,
                hi,
                sub,
                0,
                0,
                0,
                0,
            ];
            reply[4..4 + bytes.len()].copy_from_slice(&bytes);
            return self.reply(reply);
        }
        let [a, b, c, d] = (bytes.len() as u32).to_le_bytes();
        self.transfer = Some(Segmented::Upload {
            data: bytes,
            sent: 0,
            toggle: false,
        });
        self.reply([0x41, lo, hi, sub, a, b, c, d])
    }

    fn upload_segment(&mut self, command: u8) -> Frame {
        let Some(Segmented::Upload { data, sent, toggle }) = &mut self.transfer else {
            return self.abort(0, 0, COMMAND);
        };
        if (command & 0x10 != 0) != *toggle {
            return self.abort(0, 0, TOGGLE);
        }
        let rest = &data[*sent..];
        let length = rest.len().min(7);
        let last = length == rest.len();
        let mut reply = [0; 8];
        reply[0] = u8::from(*toggle) << 4 | ((7 - length) as u8) << 1 | u8::from(last);
        reply[1..1 + length].copy_from_slice(&rest[..length]);
        *sent += length;
        *toggle = !*toggle;
        if last {
            self.transfer = None;
        }
        self.reply(reply)
    }

    fn initiate_download(&mut self, index: u16, sub: u8, data: &[u8; 8]) -> Frame {
        let command = data[0];
        let [lo, hi] = index.to_le_bytes();
        if command & 0x02 == 0 {
            if let Err(code) = self.find(index, sub) {
                return self.abort(index, sub, code);
            }
            self.transfer = Some(Segmented::Download {
                index,
                sub,
                data: vec![],
                toggle: false,
            });
            return self.reply([0x60, lo, hi, sub, 0, 0, 0, 0]);
        }
        let length = if command & 0x01 != 0 {
            4 - usize::from(command >> 2 & 3)
        } else {
            4
        };
        match self.write(index, sub, &data[4..4 + length]) {
            Ok(()) => self.reply([0x60, lo, hi, sub, 0, 0, 0, 0]),
            Err(code) => self.abort(index, sub, code),
        }
    }

    fn download_segment(&mut self, segment: &[u8; 8]) -> Frame {
        let Some(Segmented::Download {
            index,
            sub,
            data,
            toggle,
        }) = &mut self.transfer
        else {
            return self.abort(0, 0, COMMAND);
        };
        let (index, sub) = (*index, *sub);
        let command = segment[0];
        if (command & 0x10 != 0) != *toggle {
            return self.abort(index, sub, TOGGLE);
        }
        let length = 7 - usize::from(command >> 1 & 7);
        data.extend_from_slice(&segment[1..1 + length]);
        let reply = 0x20 | u8::from(*toggle) << 4;
        *toggle = !*toggle;
        if command & 0x01 != 0 {
            let data = std::mem::take(data);
            self.transfer = None;
            if let Err(code) = self.write(index, sub, &data) {
                return self.abort(index, sub, code);
            }
        }
        self.reply([reply, 0, 0, 0, 0, 0, 0, 0])
    }

    fn write(&mut self, index: u16, sub: u8, data: &[u8]) -> Result<(), AbortCode> {
        let value = self.find(index, sub)?;
        if !value.access.writable() {
            return Err(READ_ONLY);
        }
        if let Some(size) = value.data_type.size() {
            match data.len().cmp(&size) {
                std::cmp::Ordering::Greater => return Err(LENGTH_HIGH),
                std::cmp::Ordering::Less => return Err(LENGTH_LOW),
                std::cmp::Ordering::Equal => {}
            }
        }
        match index {
            0x1400..=0x1403 | 0x1800..=0x1803 if sub == 1 => self.check_cob_id(index, data)?,
            0x1600..=0x1603 | 0x1a00..=0x1a03 => self.check_mapping(index, sub, data)?,
            _ => {}
        }
        self.values.get_mut(&(index, sub)).unwrap().bytes = data.to_vec();
        if index == 0x1017 {
            self.next_heartbeat = Instant::now();
        }
        Ok(())
    }

    fn number(&self, index: u16, sub: u8) -> u32 {
        let bytes = &self.values[&(index, sub)].bytes;
        let mut wide = [0; 4];
        wide[..bytes.len()].copy_from_slice(bytes);
        u32::from_le_bytes(wide)
    }

    /// A valid PDO keeps its COB-ID; only its validity may change.
    fn check_cob_id(&self, index: u16, data: &[u8]) -> Result<(), AbortCode> {
        let current = self.number(index, 1);
        let new = u32::from_le_bytes(data.try_into().unwrap());
        let both_valid = current & INVALID == 0 && new & INVALID == 0;
        if both_valid && current != new {
            return Err(INVALID_VALUE);
        }
        Ok(())
    }

    /// The mapping changes only while the PDO is invalid and its count is 0.
    fn check_mapping(&self, index: u16, sub: u8, data: &[u8]) -> Result<(), AbortCode> {
        if self.number(index - 0x200, 1) & INVALID == 0 {
            return Err(UNSUPPORTED);
        }
        if sub > 0 {
            if self.number(index, 0) != 0 {
                return Err(UNSUPPORTED);
            }
            let raw = u32::from_le_bytes(data.try_into().unwrap());
            return if raw == 0 {
                Ok(())
            } else {
                self.mappable(Mapped::decode(raw)).map(|_| ())
            };
        }
        let count = data[0];
        if count > 8 {
            return Err(INVALID_VALUE);
        }
        let mut bits = 0;
        for n in 1..=count {
            bits += self.mappable(Mapped::decode(self.number(index, n)))?;
        }
        if bits > MAX_BITS {
            return Err(PDO_TOO_LONG);
        }
        Ok(())
    }

    fn mappable(&self, entry: Mapped) -> Result<u32, AbortCode> {
        let value = self.find(entry.index, entry.sub)?;
        let bits = value.data_type.size().map(|n| 8 * n as u32);
        if !value.pdo_mapping || bits != Some(u32::from(entry.bits)) {
            return Err(NOT_MAPPABLE);
        }
        Ok(u32::from(entry.bits))
    }
}

/// The bytes of an EDS default value. `$NODEID` adds the node ID.
fn default_bytes(data_type: DataType, text: &str, node: Node) -> Vec<u8> {
    let size = data_type.size().unwrap_or(0);
    match data_type {
        DataType::VisibleString | DataType::OctetString | DataType::Domain => {
            return text.as_bytes().to_vec();
        }
        DataType::Real32 if !text.starts_with("0x") => {
            return text.parse::<f32>().unwrap_or(0.).to_le_bytes().to_vec();
        }
        _ => {}
    }
    let (base, offset) = match text.split_once("$NODEID") {
        Some((before, after)) => {
            let rest = format!("{before}{after}");
            (rest.trim_matches('+').to_owned(), i128::from(node.id()))
        }
        None => (text.to_owned(), 0),
    };
    let value = parse_integer(&base).unwrap_or(0) + offset;
    value.to_le_bytes()[..size].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bus, Loopback};
    use dm_motor::{
        Controller,
        canopen::{SDO_TIMEOUT, SdoError, Transfer, heartbeat},
    };

    #[test]
    fn the_bundled_eds_resolves_node_specific_defaults() {
        let node = SimulatedNode::new(3);
        assert_eq!(node.number(0x1400, 1), 0x203);
        assert_eq!(node.number(0x1801, 1), 0x8000_0283);
        assert_eq!(node.number(0x1a00, 1), 0x6041_0010);
        assert_eq!(node.values[&(0x2000, 2)].bytes, 0.1f32.to_le_bytes());
        assert_eq!(node.values[&(0x1021, 0)].bytes, EDS.as_bytes());
    }

    #[test]
    fn serves_expedited_and_segmented_sdo_and_heartbeats_offline() {
        let mut bus = Bus::new();
        bus.add_canopen(SimulatedNode::new(2));
        let mut controller = Controller::simulated(Loopback::new(bus));
        let node = Node::new(2).unwrap();

        let eds = controller
            .sdo(Transfer::upload(node, 0x1021, 0), SDO_TIMEOUT, |_| {})
            .unwrap();
        assert_eq!(eds, EDS.as_bytes());

        let label = b"independent virtual node".to_vec();
        controller
            .sdo(
                Transfer::download(node, 0x2001, 0, label.clone()),
                SDO_TIMEOUT,
                |_| {},
            )
            .unwrap();
        let read_back = controller
            .sdo(Transfer::upload(node, 0x2001, 0), SDO_TIMEOUT, |_| {})
            .unwrap();
        assert_eq!(read_back, label);

        assert_eq!(
            controller
                .sdo(Transfer::upload(node, 0x3000, 0), SDO_TIMEOUT, |_| {})
                .unwrap_err(),
            SdoError::Aborted(NO_OBJECT)
        );

        let mut single = SimulatedNode::new(2);
        let boot = single.tick(Instant::now()).unwrap();
        assert_eq!(heartbeat(&boot), Some((node, NmtState::BootUp)));
    }
}
