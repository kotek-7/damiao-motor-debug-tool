#[cfg(any(target_os = "linux", test))]
use can::{Channel, Origin, TransportError};
#[cfg(any(target_os = "linux", test))]
use dm_motor::{Mode, v0::Pair};
#[cfg(any(target_os = "linux", test))]
use dm_motor_sim::{Axis, Bus, Device, DeviceId, SimulatedNode, Speaks};
#[cfg(any(target_os = "linux", test))]
use std::{
    sync::mpsc::{Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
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

impl Profile {
    #[cfg(feature = "gui")]
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Dm3520, "One DM3520"),
        (Self::Shared, "Two motors, one master ID"),
        (Self::Distinct, "Two motors, separate master IDs"),
        (Self::V0, "One V0 motor"),
        (Self::Canopen, "Two CANopen nodes and a motor"),
    ];

    #[cfg(feature = "gui")]
    pub fn label(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(p, _)| *p == self)
            .map_or("", |(_, label)| label)
    }

    #[cfg(feature = "gui")]
    pub fn cli_name(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Distinct => "distinct",
            Self::Dm3520 => "dm3520",
            Self::Canopen => "canopen",
            Self::V0 => "v0",
        }
    }

    #[cfg(any(target_os = "linux", test))]
    /// Build a [`Bus`] populated with the independent devices of this preset.
    pub fn build_bus(self) -> Bus {
        let mut bus = Bus::new();
        let add_pair = |bus: &mut Bus, second_master: u32| {
            bus.add_motor(Axis::new(1, 2, Mode::Velocity).with_register(14, *b"demo"));
            bus.add_motor(
                Axis::new(17, second_master, Mode::Velocity)
                    .with_register(14, *b"test")
                    .with_register(24, 1200f32.to_le_bytes()),
            );
        };
        match self {
            Profile::Shared => add_pair(&mut bus, 2),
            Profile::Distinct => add_pair(&mut bus, 3),
            Profile::Dm3520 => {
                let axis = Axis::new(1, 0, Mode::Mit)
                    .with_answers_status(false)
                    .with_register(14, *b"6620")
                    .with_register(36, [b'2', 0, 0, 0])
                    .with_register(39, [0; 4])
                    .with_register(40, [0; 4])
                    .with_register(20, 19.2032f32.to_le_bytes())
                    .with_register(6, 200f32.to_le_bytes())
                    .with_register(22, 200f32.to_le_bytes());
                bus.add_motor(axis);
            }
            Profile::V0 => {
                let axis = Axis::new(1, 0, Mode::Velocity)
                    .with_speaks(Speaks::V0(Pair(1, 0)))
                    .with_register(14, *b"sim0")
                    .with_register(39, 100f32.to_le_bytes())
                    .with_register(40, 100f32.to_le_bytes());
                bus.add_motor(axis);
            }
            Profile::Canopen => {
                bus.add_motor(Axis::new(1, 2, Mode::Velocity));
                bus.add_canopen(SimulatedNode::new(2));
                bus.add_canopen(SimulatedNode::new(3));
            }
        }
        bus
    }
}

/// Control messages handled by the simulator execution loop.
#[cfg(any(target_os = "linux", test))]
#[allow(dead_code)]
pub enum BusCommand {
    Add(Device, Sender<DeviceId>),
    Remove(DeviceId, Sender<bool>),
    Stop,
}

#[cfg(any(target_os = "linux", test))]
/// Drive a [`Bus`] over any [`Channel`], dispatching CAN frames and device
/// registration/removal commands until stopped or the link fails.
pub fn serve_loop<C: Channel>(
    link: &mut C,
    mut bus: Bus,
    control: Option<&Receiver<BusCommand>>,
    on_ready: impl FnOnce() -> Result<(), TransportError>,
) -> Result<(), TransportError> {
    on_ready()?;
    loop {
        if let Some(rx) = control {
            loop {
                match rx.try_recv() {
                    Ok(BusCommand::Add(device, reply)) => {
                        let _ = reply.send(bus.add(device));
                    }
                    Ok(BusCommand::Remove(id, reply)) => {
                        let _ = reply.send(bus.remove(id).is_some());
                    }
                    Ok(BusCommand::Stop) | Err(TryRecvError::Disconnected) => return Ok(()),
                    Err(TryRecvError::Empty) => break,
                }
            }
        }
        let now = Instant::now();
        bus.tick(now);
        let send_deadline = now + Duration::from_millis(200);
        while let Some((_, frame)) = bus.pop_outbound() {
            link.send(&frame, send_deadline)?;
        }
        let max_wait = Instant::now() + Duration::from_millis(50);
        let wait_until = bus.next_due().map_or(max_wait, |due| due.min(max_wait));
        match link.receive(wait_until) {
            Ok(rx) if rx.origin != Origin::OwnEcho => bus.deliver(&rx.frame),
            Ok(_) | Err(TransportError::Timeout) => {}
            Err(e) => return Err(e),
        }
    }
}

#[cfg(target_os = "linux")]
pub fn serve(name: &str, profile: Profile) -> Result<(), TransportError> {
    use std::io::{self, Write};
    let mut link = can::Connection::open_name(name)?;
    serve_loop(&mut link, profile.build_bus(), None, || {
        println!("Ready on {name}");
        io::stdout().flush()?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use can::{Frame, Reception, StandardId};
    use dm_motor::{
        Controller, Discovery, Motor, Protocol, Side,
        canopen::{NmtState, Node, heartbeat},
    };
    use dm_motor_sim::Loopback;

    fn deadline() -> Instant {
        Instant::now() + Duration::from_millis(50)
    }

    #[test]
    fn presets_match_expected_ids_modes_silence_and_heartbeats() {
        // Shared: ESC 1 & 17 both on Master 2 in Velocity mode.
        let mut shared = Controller::simulated(Loopback::new(Profile::Shared.build_bus()));
        let scan = Discovery::scan(shared.channel(), true, |_| {}).unwrap();
        let motors: Vec<_> = scan
            .candidates()
            .iter()
            .map(|c| (c.motor.esc.as_raw(), c.motor.master.as_raw()))
            .collect();
        assert_eq!(motors, [(1, 2), (17, 2)]);
        for (esc, expected_ver, expected_ibw) in [(1, *b"demo", 1000f32), (17, *b"test", 1200f32)] {
            let m = Motor {
                esc: StandardId::new(esc).unwrap(),
                master: StandardId::new(2).unwrap(),
            };
            assert_eq!(
                shared.read(m.read(10), deadline(), |_| {}).unwrap(),
                (Mode::Velocity as u32).to_le_bytes()
            );
            assert_eq!(
                shared.read(m.read(14), deadline(), |_| {}).unwrap(),
                expected_ver
            );
            assert_eq!(
                shared.read(m.read(24), deadline(), |_| {}).unwrap(),
                expected_ibw.to_le_bytes()
            );
        }

        // Distinct: ESC 1 on Master 2, ESC 17 on Master 3 in Velocity mode.
        let mut distinct = Controller::simulated(Loopback::new(Profile::Distinct.build_bus()));
        let scan = Discovery::scan(distinct.channel(), true, |_| {}).unwrap();
        let motors: Vec<_> = scan
            .candidates()
            .iter()
            .map(|c| (c.motor.esc.as_raw(), c.motor.master.as_raw()))
            .collect();
        assert_eq!(motors, [(1, 2), (17, 3)]);

        // Dm3520: ESC 1 on Master 0 in MIT mode, firmware 6620, silent on status request (0xCC).
        let mut dm3520 = Controller::simulated(Loopback::new(Profile::Dm3520.build_bus()));
        let scan = Discovery::scan(dm3520.channel(), true, |_| {}).unwrap();
        assert_eq!(scan.candidates().len(), 1);
        let m = scan.candidates()[0].motor;
        assert_eq!((m.esc.as_raw(), m.master.as_raw()), (1, 0));
        assert_eq!(
            dm3520.read(m.read(10), deadline(), |_| {}).unwrap(),
            (Mode::Mit as u32).to_le_bytes()
        );
        assert_eq!(
            dm3520.read(m.read(14), deadline(), |_| {}).unwrap(),
            *b"6620"
        );
        let status_req = Frame::classic(
            StandardId::new(0x7ff).unwrap(),
            &[1, 0, 0xcc, 0, 0, 0, 0, 0],
        )
        .unwrap();
        dm3520.channel().send(&status_req, deadline()).unwrap();
        let mut local_replies = 0;
        while let Ok(Some(rx)) = dm3520.channel().try_receive() {
            if rx.origin == Origin::LocalPeer {
                local_replies += 1;
            }
        }
        assert_eq!(local_replies, 0, "DM3520 must not reply to 0xCC status");

        // V0: ESC 1 on Master 0 in Velocity mode answering V0 device info on Pair(1, 0).
        let mut v0 = Controller::simulated(Loopback::new(Profile::V0.build_bus()));
        let scan = Discovery::scan(v0.channel(), true, |_| {}).unwrap();
        assert_eq!(scan.candidates().len(), 1);
        let m = scan.candidates()[0].motor;
        assert_eq!((m.esc.as_raw(), m.master.as_raw()), (1, 0));
        assert_eq!(
            v0.read(m.read(10), deadline(), |_| {}).unwrap(),
            (Mode::Velocity as u32).to_le_bytes()
        );
        let detection = v0.detect(m, |_| {}).unwrap();
        assert!(matches!(
            detection.protocol,
            Protocol::V0 {
                side: Side::Normal(Pair(1, 0)),
                ..
            }
        ));

        // Canopen: ESC 1 on Master 2 + CANopen nodes 2 and 3 emitting heartbeats.
        let mut canopen = Loopback::new(Profile::Canopen.build_bus());
        let mut heartbeats = vec![];
        while let Some(rx) = canopen.try_receive().unwrap() {
            if rx.origin == Origin::LocalPeer
                && let Some(hb) = heartbeat(&rx.frame)
            {
                heartbeats.push(hb);
            }
        }
        assert_eq!(
            heartbeats,
            [
                (Node::new(2).unwrap(), NmtState::BootUp),
                (Node::new(3).unwrap(), NmtState::BootUp),
            ]
        );
        let mut ctrl = Controller::simulated(canopen);
        let scan = Discovery::scan(ctrl.channel(), true, |_| {}).unwrap();
        assert_eq!(scan.candidates().len(), 1);
        let m = scan.candidates()[0].motor;
        assert_eq!((m.esc.as_raw(), m.master.as_raw()), (1, 2));
        assert_eq!(
            ctrl.read(m.read(10), deadline(), |_| {}).unwrap(),
            (Mode::Velocity as u32).to_le_bytes()
        );
    }

    #[test]
    fn serve_loop_handles_ready_and_per_device_add_remove() {
        use std::{sync::mpsc, thread};

        struct PairChannel {
            tx: Sender<Frame>,
            rx: Receiver<Frame>,
        }
        impl Channel for PairChannel {
            fn send(&mut self, frame: &Frame, _: Instant) -> Result<(), TransportError> {
                self.tx
                    .send(frame.clone())
                    .map_err(|_| TransportError::Disconnected)
            }
            fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
                match self.rx.try_recv() {
                    Ok(frame) => Ok(Some(Reception {
                        origin: Origin::LocalPeer,
                        frame,
                        timestamp: None,
                    })),
                    Err(TryRecvError::Empty) => Ok(None),
                    Err(TryRecvError::Disconnected) => Err(TransportError::Disconnected),
                }
            }
            fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
                let wait = deadline.saturating_duration_since(Instant::now());
                match self.rx.recv_timeout(wait) {
                    Ok(frame) => Ok(Reception {
                        origin: Origin::LocalPeer,
                        frame,
                        timestamp: None,
                    }),
                    Err(mpsc::RecvTimeoutError::Timeout) => Err(TransportError::Timeout),
                    Err(mpsc::RecvTimeoutError::Disconnected) => Err(TransportError::Disconnected),
                }
            }
        }

        let (c2s_tx, c2s_rx) = mpsc::channel();
        let (s2c_tx, s2c_rx) = mpsc::channel();
        let mut server_link = PairChannel {
            tx: s2c_tx,
            rx: c2s_rx,
        };
        let client_link = PairChannel {
            tx: c2s_tx,
            rx: s2c_rx,
        };
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();

        let mut bus = Bus::new();
        let _first_id = bus.add_motor(Axis::new(1, 2, Mode::Velocity));

        let handle = thread::spawn(move || {
            serve_loop(&mut server_link, bus, Some(&cmd_rx), || {
                let _ = ready_tx.send("Ready on test");
                Ok(())
            })
        });

        assert_eq!(
            ready_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            "Ready on test"
        );

        let mut client = Controller::simulated(client_link);
        let first = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::new(2).unwrap(),
        };
        let second = Motor {
            esc: StandardId::new(17).unwrap(),
            master: StandardId::new(2).unwrap(),
        };

        client
            .write(
                first,
                dm_motor::RegisterWrite::parse(24, "2000").unwrap(),
                |_| {},
            )
            .unwrap();

        let (id_tx, id_rx) = mpsc::channel();
        cmd_tx
            .send(BusCommand::Add(
                Device::Motor(Box::new(Axis::new(17, 2, Mode::Velocity))),
                id_tx,
            ))
            .unwrap();
        let second_id = id_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        assert_eq!(
            client
                .read(
                    second.read(24),
                    Instant::now() + Duration::from_millis(200),
                    |_| {}
                )
                .unwrap(),
            1000f32.to_le_bytes()
        );

        let (rm_tx, rm_rx) = mpsc::channel();
        cmd_tx.send(BusCommand::Remove(second_id, rm_tx)).unwrap();
        assert!(rm_rx.recv_timeout(Duration::from_secs(2)).unwrap());

        assert!(matches!(
            client
                .read(
                    second.read(24),
                    Instant::now() + Duration::from_millis(120),
                    |_| {}
                )
                .unwrap_err()
                .0,
            TransportError::Timeout
        ));
        assert_eq!(
            client
                .read(
                    first.read(24),
                    Instant::now() + Duration::from_millis(200),
                    |_| {}
                )
                .unwrap(),
            2000f32.to_le_bytes()
        );

        cmd_tx.send(BusCommand::Stop).unwrap();
        handle.join().unwrap().unwrap();
    }
}
