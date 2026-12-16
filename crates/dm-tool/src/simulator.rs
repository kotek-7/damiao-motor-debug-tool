use can::{Channel, Format, Frame, Id, Origin, Reception, StandardId, TransportError};
use std::{collections::VecDeque, thread, time::Instant};

/// Two explicitly synthetic motors. Only the three registers exposed by the
/// prototype reply. Unknown RIDs remain unanswered.
#[derive(Default)]
pub(super) struct Simulator(VecDeque<Reception>);
impl Channel for Simulator {
    fn send(&mut self, frame: &Frame, deadline: Instant) -> Result<(), TransportError> {
        if Instant::now() >= deadline {
            return Err(TransportError::Timeout);
        }
        self.0.push_back(Reception {
            origin: Origin::OwnEcho,
            frame: frame.clone(),
        });
        if frame.format() != Format::Classic || frame.id() != Id::Standard(StandardId::MAX) {
            return Ok(());
        }
        let [esc @ (1 | 17), 0, 0x33, rid, 0, 0, 0, 0] = *frame.data() else {
            return Ok(());
        };
        let value = match (esc, rid) {
            (_, 35) => [1, 0, 0, 0],
            (1, 14) => *b"demo",
            (17, 14) => *b"test",
            (_, 36) => [esc, 0, 0, 0],
            _ => return Ok(()),
        };
        let mut bytes = [esc, 0, 0x33, rid, 0, 0, 0, 0];
        bytes[4..].copy_from_slice(&value);
        self.0.push_back(Reception {
            origin: Origin::LocalPeer,
            frame: Frame::classic(StandardId::new(2).unwrap(), &bytes).unwrap(),
        });
        Ok(())
    }
    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        Ok(self.0.pop_front())
    }
    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        if deadline <= Instant::now() {
            return Err(TransportError::Timeout);
        }
        if let Some(frame) = self.0.pop_front() {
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
