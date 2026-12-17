use can::{Channel, Format, Frame, Id, Origin, Reception, StandardId, TransportError};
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
}

/// Registers live only for this session. Unknown RIDs remain unanswered.
struct Axis {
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
        let mut registers: BTreeMap<u8, [u8; 4]> = (0..=36).map(|rid| (rid, [0; 4])).collect();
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
    /// The reply and the response ID in effect when the request arrived.
    fn receive(&mut self, id: u16, data: &[u8]) -> Option<(StandardId, Vec<u8>)> {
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
        };
        Self {
            queue: VecDeque::new(),
            axes,
        }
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
        for axis in &mut self.axes {
            if let Some((master, data)) = axis.receive(id.as_raw(), frame.data()) {
                self.queue.push_back(Reception {
                    origin: Origin::LocalPeer,
                    frame: Frame::classic(master, &data).unwrap(),
                });
            }
        }
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(self.queue.pop_front())
    }
    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        if let Some(frame) = self.queue.pop_front() {
            return Ok(frame);
        }
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        Err(TransportError::Timeout)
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
        let request = match bus.receive(Instant::now() + Duration::from_secs(1)) {
            Ok(rx) if rx.origin != Origin::OwnEcho => rx.frame,
            Ok(_) | Err(TransportError::Timeout) => continue,
            Err(e) => return Err(e),
        };
        let deadline = Instant::now() + Duration::from_millis(200);
        simulator.send(&request, deadline)?;
        while let Some(rx) = simulator.try_receive()? {
            if rx.origin == Origin::LocalPeer {
                bus.send(&rx.frame, deadline)?;
            }
        }
    }
}
