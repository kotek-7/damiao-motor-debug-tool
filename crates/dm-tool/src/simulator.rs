use can::{Channel, Format, Frame, Id, Origin, Reception, StandardId, TransportError};
use std::{collections::VecDeque, thread, time::Instant};

/// Two explicitly synthetic motors. Unknown RIDs remain unanswered. The simulated I_BW
/// values live only for the duration of this session.
pub(super) struct Simulator {
    queue: VecDeque<Reception>,
    gains: [[f32; 5]; 2],
    pub distinct_masters: bool,
    samples: [u16; 2],
    enabled: [bool; 2],
    velocity: [f32; 2],
}
impl Default for Simulator {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            gains: [[1000., 1., 2., 3., 4.], [1200., 1., 2., 3., 4.]],
            distinct_masters: false,
            samples: [0; 2],
            enabled: [false; 2],
            velocity: [0.; 2],
        }
    }
}
impl Simulator {
    pub fn with_distinct_masters(distinct_masters: bool) -> Self {
        Self {
            distinct_masters,
            ..Self::default()
        }
    }
    fn feedback(&mut self, index: usize) {
        let n = self.samples[index];
        self.samples[index] = n.wrapping_add(1);
        let [hi, lo] = n.to_be_bytes();
        let v = ((self.velocity[index] + 30.) * 4095. / 60.) as u16;
        let bytes = [
            (u8::from(self.enabled[index]) << 4) | 1,
            hi,
            lo,
            (v >> 4) as u8,
            ((v & 15) as u8) << 4 | 8,
            0,
            30 + (n % 12) as u8,
            35 + (n % 8) as u8,
        ];
        self.push_reply(index, &bytes);
    }
    fn master(&self, index: usize) -> StandardId {
        StandardId::new(if self.distinct_masters && index == 1 {
            3
        } else {
            2
        })
        .unwrap()
    }
    fn push_reply(&mut self, index: usize, bytes: &[u8]) {
        self.queue.push_back(Reception {
            origin: Origin::LocalPeer,
            frame: Frame::classic(self.master(index), bytes).unwrap(),
        });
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
        if frame.format() != Format::Classic {
            return Ok(());
        }
        let Id::Standard(id) = frame.id() else {
            return Ok(());
        };
        if matches!(id.as_raw(), 0x201 | 0x211) {
            let index = usize::from(id.as_raw() == 0x211);
            match *frame.data() {
                [255, 255, 255, 255, 255, 255, 255, op @ (0xfc | 0xfd)] => {
                    self.enabled[index] = op == 0xfc;
                    if op == 0xfd {
                        self.velocity[index] = 0.;
                    }
                }
                [a, b, c, d] if self.enabled[index] => {
                    let v = f32::from_le_bytes([a, b, c, d]);
                    if !v.is_finite() || v.abs() > 30. {
                        return Ok(());
                    }
                    self.velocity[index] = v;
                }
                _ => return Ok(()),
            }
            self.feedback(index);
            return Ok(());
        }
        if id != StandardId::MAX {
            return Ok(());
        }
        if let [esc @ (1 | 17), 0, 0xcc, 0] = *frame.data() {
            self.feedback(usize::from(esc == 17));
            return Ok(());
        }
        let [esc @ (1 | 17), 0, op, rid, a, b, c, d] = *frame.data() else {
            return Ok(());
        };
        let index = usize::from(esc == 17);
        let raw = [a, b, c, d];
        let value = match (op, rid) {
            (0x55, 24..=28) => {
                let Some(value) = dm_motor::GainEdit::new(rid, f32::from_le_bytes(raw)) else {
                    return Ok(());
                };
                self.gains[index][usize::from(rid - 24)] = value.value();
                raw
            }
            (0x33, _) if raw != [0; 4] => return Ok(()),
            (0x33, 24..=28) => self.gains[index][usize::from(rid - 24)].to_le_bytes(),
            (0x33, 10) => 3u32.to_le_bytes(),
            (0x33, 21) => 12.5f32.to_le_bytes(),
            (0x33, 22) => 30f32.to_le_bytes(),
            (0x33, 23) => 10f32.to_le_bytes(),
            (0x33, 35) => [1, 0, 0, 0],
            (0x33, 14) if esc == 1 => *b"demo",
            (0x33, 14) => *b"test",
            (0x33, 36) => [esc, 0, 0, 0],
            (0x33, 7) => u32::from(self.master(index).as_raw()).to_le_bytes(),
            (0x33, 8) => u32::from(esc).to_le_bytes(),
            (0x33, 0..=36) => [0; 4],
            _ => return Ok(()),
        };
        let mut bytes = [esc, 0, op, rid, 0, 0, 0, 0];
        bytes[4..].copy_from_slice(&value);
        self.push_reply(index, &bytes);
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(self.queue.pop_front())
    }
    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        if deadline <= Instant::now() {
            return Err(TransportError::Timeout);
        }
        if let Some(frame) = self.queue.pop_front() {
            return Ok(frame);
        }
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        Err(TransportError::Timeout)
    }
}

#[cfg(target_os = "linux")]
pub fn serve(name: &str, distinct: bool) -> Result<(), TransportError> {
    use std::{
        io::{self, Write},
        time::Duration,
    };
    let mut bus = can::Connection::open_virtual(name)?;
    let mut simulator = Simulator::with_distinct_masters(distinct);
    println!("Ready on {name}");
    io::stdout().flush()?;
    loop {
        let req = match bus.receive(Instant::now() + Duration::from_secs(1)) {
            Ok(rx) if rx.origin == Origin::LocalPeer => rx.frame,
            Ok(_) | Err(TransportError::Timeout) => continue,
            Err(e) => return Err(e),
        };
        let deadline = Instant::now() + Duration::from_millis(200);
        simulator.send(&req, deadline)?;
        while let Some(rx) = simulator.try_receive()? {
            if rx.origin == Origin::LocalPeer {
                bus.send(&rx.frame, deadline)?;
            }
        }
    }
}
