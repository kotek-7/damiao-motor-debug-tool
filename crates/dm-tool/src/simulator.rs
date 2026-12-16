use can::{Channel, Format, Frame, Id, Origin, Reception, StandardId, TransportError};
use std::{collections::VecDeque, thread, time::Instant};

/// Two explicitly synthetic motors. Unknown RIDs remain unanswered. The simulated I_BW
/// values live only for the duration of this session.
pub(super) struct Simulator {
    queue: VecDeque<Reception>,
    bandwidth: [f32; 2],
}
impl Default for Simulator {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            bandwidth: [1000., 1200.],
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
        if frame.format() != Format::Classic || frame.id() != Id::Standard(StandardId::MAX) {
            return Ok(());
        }
        let [esc @ (1 | 17), 0, op, rid, a, b, c, d] = *frame.data() else {
            return Ok(());
        };
        let index = usize::from(esc == 17);
        let raw = [a, b, c, d];
        let value = match (op, rid) {
            (0x55, 24) => {
                let Some(value) = dm_motor::CurrentBandwidth::new(f32::from_le_bytes(raw)) else {
                    return Ok(());
                };
                self.bandwidth[index] = value.value();
                raw
            }
            (0x33, _) if raw != [0; 4] => return Ok(()),
            (0x33, 24) => self.bandwidth[index].to_le_bytes(),
            (0x33, 35) => [1, 0, 0, 0],
            (0x33, 14) if esc == 1 => *b"demo",
            (0x33, 14) => *b"test",
            (0x33, 36) => [esc, 0, 0, 0],
            _ => return Ok(()),
        };
        let mut bytes = [esc, 0, op, rid, 0, 0, 0, 0];
        bytes[4..].copy_from_slice(&value);
        self.queue.push_back(Reception {
            origin: Origin::LocalPeer,
            frame: Frame::classic(StandardId::new(2).unwrap(), &bytes).unwrap(),
        });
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
pub fn serve(name: &str) -> Result<(), TransportError> {
    use std::{
        io::{self, Write},
        time::Duration,
    };
    let mut bus = can::Connection::open_virtual(name)?;
    let mut simulator = Simulator::default();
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
