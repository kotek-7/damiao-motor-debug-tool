use crate::canopen_node::SimulatedNode;
use can::{Channel, Format, Frame, Id, Origin, Reception, StandardId, TransportError};
use dm_motor::v0::{self, DeviceInfo, FLAG_BOOT, Message, Pair, Reassembler};
use dm_motor::{Mode, Register};
use std::{
    collections::{BTreeMap, VecDeque},
    thread,
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Profile {
    /// Two motors in velocity mode sharing one response ID.
    Shared,
    /// Two motors in velocity mode with separate response IDs.
    Distinct,
    /// One geared DM3520 on firmware 6620: MIT mode, response ID 0 and no
    /// reply to status requests.
    Dm3520,
    /// CANopen nodes 2 and 3 beside one motor in velocity mode.
    Canopen,
    /// One motor that also answers the V0 device information.
    V0,
}

/// How a simulated motor answers the protocol detection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Speaks {
    Legacy,
    /// Legacy commands and V0 at this destination pair.
    V0(Pair),
    /// Only the bootloader answers, on 0x7FD with the boot flag.
    Boot,
}

/// Registers live only for this session. Unknown RIDs remain unanswered.
struct Axis {
    speaks: Speaks,
    parser: Reassembler,
    registers: BTreeMap<u8, [u8; 4]>,
    answers_status: bool,
    enabled: bool,
    position: f32,
    velocity: f32,
    torque: f32,
    moved: Instant,
    samples: u32,
}

impl Axis {
    fn new(esc: u32, master: u32, mode: Mode) -> Self {
        let mut registers: BTreeMap<u8, [u8; 4]> = (0..=37).map(|rid| (rid, [0; 4])).collect();
        for (rid, v) in [
            (21, 12.5f32),
            (22, 30.),
            (23, 10.),
            (24, 1000.),
            (25, 1.),
            (26, 2.),
            (27, 3.),
            (28, 4.),
        ] {
            registers.insert(rid, v.to_le_bytes());
        }
        for (rid, v) in [(7, master), (8, esc), (10, mode as u32), (35, 4)] {
            registers.insert(rid, v.to_le_bytes());
        }
        Self {
            speaks: Speaks::Legacy,
            parser: Reassembler::default(),
            registers,
            answers_status: true,
            enabled: false,
            position: 0.,
            velocity: 0.,
            torque: 0.,
            moved: Instant::now(),
            samples: 0,
        }
    }
    fn number(&self, rid: u8) -> u32 {
        u32::from_le_bytes(self.registers[&rid])
    }
    fn limit(&self, rid: u8) -> f32 {
        f32::from_le_bytes(self.registers[&rid])
    }
    fn advance(&mut self) {
        let now = Instant::now();
        if self.enabled {
            self.position += self.velocity * (now - self.moved).as_secs_f32();
        }
        self.moved = now;
    }
    fn apply(&mut self, mode: Mode, data: &[u8]) {
        let float = |i: usize| {
            data.get(i..i + 4)
                .map_or(0., |b| f32::from_le_bytes(b.try_into().unwrap()))
        };
        match mode {
            Mode::Mit if data.len() == 8 => {
                let word = u64::from_be_bytes(data.try_into().unwrap());
                let field = |shift: u32, bits: u32, limit: f32| {
                    let max = (1u64 << bits) - 1;
                    (2. * ((word >> shift) & max) as f32 / max as f32 - 1.) * limit
                };
                if word >> 24 & 0xfff != 0 {
                    self.position = field(48, 16, self.limit(21));
                }
                self.velocity = if word >> 12 & 0xfff != 0 {
                    field(36, 12, self.limit(22))
                } else {
                    0.
                };
                self.torque = field(0, 12, self.limit(23));
            }
            Mode::PositionVelocity | Mode::Csp | Mode::Pvt => {
                self.position = float(0);
                self.velocity = 0.;
            }
            Mode::Velocity | Mode::Csv => self.velocity = float(0),
            Mode::Cst => self.torque = float(0),
            Mode::Mit => {}
        }
    }
    fn feedback(&mut self) -> [u8; 8] {
        let n = self.samples;
        self.samples = n.wrapping_add(1);
        let code = |v: f32, limit: f32, max: f32| {
            ((v.clamp(-limit, limit) / limit + 1.) / 2. * max).round() as u16
        };
        let p = code(self.position, self.limit(21), 65535.);
        let moving = |v| if self.enabled { v } else { 0. };
        let v = code(moving(self.velocity), self.limit(22), 4095.);
        let t = code(moving(self.torque), self.limit(23), 4095.);
        let [hi, lo] = p.to_be_bytes();
        [
            u8::from(self.enabled) << 4 | (self.number(8) & 15) as u8,
            hi,
            lo,
            (v >> 4) as u8,
            ((v & 15) as u8) << 4 | (t >> 8) as u8,
            t as u8,
            30 + (n % 12) as u8,
            35 + (n % 8) as u8,
        ]
    }
    fn configure(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        match *data {
            [_, _, 0xcc, 0, ..] if self.answers_status => Some(self.feedback().to_vec()),
            [lo, hi, 0x33, rid, 0, 0, 0, 0] => {
                Some([&[lo, hi, 0x33, rid], &self.registers.get(&rid)?[..]].concat())
            }
            [_, _, 0x55, rid, a, b, c, d] => {
                Register::find(rid).filter(|r| r.writable)?;
                *self.registers.get_mut(&rid)? = [a, b, c, d];
                Some(data.to_vec())
            }
            [lo, hi, 0xaa, ..] => Some(vec![lo, hi, 0xaa, 1, 0, 0, 0, 0]),
            _ => None,
        }
    }
    fn device_info(&self) -> DeviceInfo {
        let application = match self.speaks {
            Speaks::Boot => u32::MAX,
            _ => 0x0302_0005,
        };
        DeviceInfo {
            hardware: 0x0100_0000,
            bootloader: 0x0102_0000,
            application,
            hardware_info: "SIM-HW".into(),
            device_info: "SIM-MOTOR".into(),
        }
    }
    /// Frames answering a V0 request. Replies go to the requesting pair.
    fn receive_v0(&mut self, id: u16, data: &[u8]) -> Vec<Frame> {
        let esc = StandardId::new(self.number(8) as u16).unwrap_or(StandardId::ZERO);
        let (reply_id, flags, owned) = match self.speaks {
            Speaks::V0(pair) if Some(id) == v0::request_id(esc).map(|i| i.as_raw()) => {
                (0x7b0 + (esc.as_raw() & 0xff), 0, Some(pair))
            }
            Speaks::Boot if id == v0::BOOT_ID.as_raw() => (0x7fd, FLAG_BOOT, None),
            _ => return vec![],
        };
        let Some(reply_id) = StandardId::new(reply_id) else {
            return vec![];
        };
        let mut frames = vec![];
        for request in self.parser.feed(data, Instant::now()) {
            if (request.set, request.command) != v0::DEVICE_INFO
                || owned.is_some_and(|p| p != request.destination)
            {
                continue;
            }
            let reply = Message {
                flags,
                source: owned.unwrap_or(request.destination),
                destination: request.source,
                set: request.set,
                command: request.command,
                payload: self.device_info().encode(),
            };
            frames.extend(reply.frames(reply_id).into_iter().flatten());
        }
        frames
    }
    /// The reply and the response ID in effect when the request arrived.
    fn receive(&mut self, id: u16, data: &[u8]) -> Option<(StandardId, Vec<u8>)> {
        if self.speaks == Speaks::Boot {
            return None;
        }
        self.advance();
        let esc = self.number(8);
        let master = StandardId::new(self.number(7) as u16)?;
        if id == 0x7ff {
            let [lo, hi, ..] = *data else { return None };
            return (u32::from(u16::from_le_bytes([lo, hi])) == esc)
                .then(|| self.configure(data))?
                .map(|reply| (master, reply));
        }
        let mode = Mode::from_register(self.number(10))?;
        if u32::from(id) != esc + 0x100 * (mode as u32 - 1) {
            return None;
        }
        match *data {
            [255, 255, 255, 255, 255, 255, 255, op @ 0xfb..=0xfe] => match op {
                0xfc => self.enabled = true,
                0xfd => {
                    self.enabled = false;
                    (self.velocity, self.torque) = (0., 0.);
                }
                0xfe => self.position = 0.,
                _ => {}
            },
            _ if self.enabled => self.apply(mode, data),
            _ => {}
        }
        Some((master, self.feedback().to_vec()))
    }
}

pub(super) struct Simulator {
    queue: VecDeque<Reception>,
    axes: Vec<Axis>,
    nodes: Vec<SimulatedNode>,
}
impl Simulator {
    pub fn new(profile: Profile) -> Self {
        let pair = |second_master| {
            let mut axes = vec![
                Axis::new(1, 2, Mode::Velocity),
                Axis::new(17, second_master, Mode::Velocity),
            ];
            axes[0].registers.insert(14, *b"demo");
            axes[1].registers.insert(14, *b"test");
            axes[1].registers.insert(24, 1200f32.to_le_bytes());
            axes
        };
        let axes = match profile {
            Profile::Shared => pair(2),
            Profile::Distinct => pair(3),
            Profile::Dm3520 => {
                let mut axis = Axis::new(1, 0, Mode::Mit);
                axis.answers_status = false;
                axis.registers.insert(14, *b"6620");
                axis.registers.insert(36, [b'2', 0, 0, 0]);
                axis.registers.insert(39, [0; 4]);
                axis.registers.insert(40, [0; 4]);
                for (rid, v) in [(20, 19.2032f32), (22, 200.)] {
                    axis.registers.insert(rid, v.to_le_bytes());
                }
                vec![axis]
            }
            Profile::V0 => {
                let mut axis = Axis::new(1, 0, Mode::Velocity);
                axis.speaks = Speaks::V0(Pair(1, 0));
                axis.registers.insert(14, *b"sim0");
                for rid in [39, 40] {
                    axis.registers.insert(rid, 100f32.to_le_bytes());
                }
                vec![axis]
            }
            Profile::Canopen => vec![Axis::new(1, 2, Mode::Velocity)],
        };
        let nodes = match profile {
            Profile::Canopen => vec![SimulatedNode::new(2), SimulatedNode::new(3)],
            _ => vec![],
        };
        Self {
            queue: VecDeque::new(),
            axes,
            nodes,
        }
    }
    fn peer(&mut self, frame: Frame) {
        self.queue.push_back(Reception {
            origin: Origin::LocalPeer,
            frame,
        });
    }
    /// Queue the heartbeats that are due.
    fn tick(&mut self) {
        let now = Instant::now();
        let due: Vec<_> = self.nodes.iter_mut().filter_map(|n| n.tick(now)).collect();
        due.into_iter().for_each(|f| self.peer(f));
    }
}
impl Channel for Simulator {
    fn send(&mut self, frame: &Frame, deadline: Instant) -> Result<(), TransportError> {
        if Instant::now() >= deadline {
            return Err(TransportError::Timeout);
        }
        self.queue.push_back(Reception {
            origin: Origin::OwnEcho,
            frame: frame.clone(),
        });
        let Id::Standard(id) = frame.id() else {
            return Ok(());
        };
        if frame.format() != Format::Classic {
            return Ok(());
        }
        let mut replies = vec![];
        for axis in &mut self.axes {
            if let Some((master, data)) = axis.receive(id.as_raw(), frame.data()) {
                replies.push(Frame::classic(master, &data).unwrap());
            }
            replies.extend(axis.receive_v0(id.as_raw(), frame.data()));
        }
        replies.extend(self.nodes.iter_mut().filter_map(|n| n.receive(frame)));
        replies.into_iter().for_each(|f| self.peer(f));
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        self.tick();
        Ok(self.queue.pop_front())
    }
    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        loop {
            self.tick();
            if let Some(frame) = self.queue.pop_front() {
                return Ok(frame);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(TransportError::Timeout);
            }
            let wake = self.nodes.iter().filter_map(SimulatedNode::due).min();
            thread::sleep(wake.map_or(deadline, |w| w.min(deadline)) - now);
        }
    }
}

#[cfg(target_os = "linux")]
pub fn serve(name: &str, profile: Profile) -> Result<(), TransportError> {
    use std::{
        io::{self, Write},
        time::Duration,
    };
    let mut bus = can::Connection::open_name(name)?;
    let mut simulator = Simulator::new(profile);
    println!("Ready on {name}");
    io::stdout().flush()?;
    loop {
        let deadline = Instant::now() + Duration::from_millis(200);
        match bus.receive(Instant::now() + Duration::from_millis(50)) {
            Ok(rx) if rx.origin != Origin::OwnEcho => simulator.send(&rx.frame, deadline)?,
            Ok(_) | Err(TransportError::Timeout) => {}
            Err(e) => return Err(e),
        }
        while let Some(rx) = simulator.try_receive()? {
            if rx.origin == Origin::LocalPeer {
                bus.send(&rx.frame, deadline)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_motor::{Controller, Motor, Protocol, Side};

    fn detect(speaks: Speaks) -> Protocol {
        let mut simulator = Simulator::new(Profile::Dm3520);
        simulator.axes[0].speaks = speaks;
        let motor = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::ZERO,
        };
        let detection = Controller::simulated(simulator).detect(motor, |_| {});
        detection.unwrap().protocol
    }

    #[test]
    fn answers_the_detection_as_configured() {
        assert_eq!(
            detect(Speaks::Legacy),
            Protocol::Legacy {
                application: *b"6620",
                bootloader: [0; 4]
            }
        );
        for pair in v0::DESTINATIONS {
            let Protocol::V0 { side, info } = detect(Speaks::V0(pair)) else {
                panic!("{pair}");
            };
            assert_eq!(side, Side::Normal(pair));
            assert_eq!(v0::version_text(info.application), "3.2.0.5");
        }
        let Protocol::V0 { side, info } = detect(Speaks::Boot) else {
            panic!("boot");
        };
        assert_eq!(side, Side::Boot);
        assert!(info.without_application());
    }
}
