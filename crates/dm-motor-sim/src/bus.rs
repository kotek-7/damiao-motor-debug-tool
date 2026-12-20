use crate::{Axis, SimulatedNode};
use can::{Channel, Frame, Origin, Reception, TransportError};
use std::{
    collections::{BTreeMap, VecDeque},
    thread,
    time::Instant,
};

/// Opaque handle for one active virtual device on a [`Bus`].
///
/// Handles never depend on ESC ID, response ID, or CANopen node ID so devices
/// remain individually removable even after IDs change or share a response ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(u64);

/// One simulated device participating on a CAN bus.
pub enum Device {
    Motor(Box<Axis>),
    Canopen(SimulatedNode),
}

impl Device {
    pub fn receive(&mut self, frame: &Frame) -> Vec<Frame> {
        match self {
            Self::Motor(axis) => axis.receive_frame(frame),
            Self::Canopen(node) => node.receive(frame).into_iter().collect(),
        }
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Frame> {
        match self {
            Self::Motor(axis) => {
                axis.tick(now);
                vec![]
            }
            Self::Canopen(node) => node.tick(now).into_iter().collect(),
        }
    }

    pub fn due(&self) -> Option<Instant> {
        match self {
            Self::Motor(_) => None,
            Self::Canopen(node) => node.due(),
        }
    }
}

/// A collection of independent virtual devices sharing one CAN bus.
#[derive(Default)]
pub struct Bus {
    next_id: u64,
    devices: BTreeMap<DeviceId, Device>,
    outbound: VecDeque<(DeviceId, Frame)>,
}

impl Bus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, device: Device) -> DeviceId {
        let id = DeviceId(self.next_id);
        self.next_id += 1;
        self.devices.insert(id, device);
        id
    }

    pub fn add_motor(&mut self, axis: Axis) -> DeviceId {
        self.add(Device::Motor(Box::new(axis)))
    }

    pub fn add_canopen(&mut self, node: SimulatedNode) -> DeviceId {
        self.add(Device::Canopen(node))
    }

    /// Stop and remove one device, discarding any pending outbound frames and
    /// timers owned by that device while leaving every other device untouched.
    pub fn remove(&mut self, id: DeviceId) -> Option<Device> {
        self.outbound.retain(|(owner, _)| *owner != id);
        self.devices.remove(&id)
    }

    pub fn get(&self, id: DeviceId) -> Option<&Device> {
        self.devices.get(&id)
    }

    pub fn get_mut(&mut self, id: DeviceId) -> Option<&mut Device> {
        self.devices.get_mut(&id)
    }

    pub fn len(&self) -> usize {
        self.devices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    /// Deliver one incoming bus frame to every active device and queue replies.
    pub fn deliver(&mut self, frame: &Frame) {
        for (&id, device) in &mut self.devices {
            for reply in device.receive(frame) {
                self.outbound.push_back((id, reply));
            }
        }
    }

    /// Generate any periodic frames (such as CANopen heartbeats) due at `now`.
    pub fn tick(&mut self, now: Instant) {
        for (&id, device) in &mut self.devices {
            for frame in device.tick(now) {
                self.outbound.push_back((id, frame));
            }
        }
    }

    /// Earliest scheduled timer across all active devices.
    pub fn next_due(&self) -> Option<Instant> {
        self.devices.values().filter_map(Device::due).min()
    }

    /// Pop the next queued outbound frame together with its producing device.
    pub fn pop_outbound(&mut self) -> Option<(DeviceId, Frame)> {
        self.outbound.pop_front()
    }
}

/// In-memory [`can::Channel`] backed by a [`Bus`] for offline testing without vcan.
pub struct Loopback {
    bus: Bus,
    rx: VecDeque<Reception>,
}

impl Loopback {
    pub fn new(bus: Bus) -> Self {
        Self {
            bus,
            rx: VecDeque::new(),
        }
    }

    pub fn bus(&self) -> &Bus {
        &self.bus
    }

    pub fn bus_mut(&mut self) -> &mut Bus {
        &mut self.bus
    }

    fn drain_bus(&mut self) {
        self.bus.tick(Instant::now());
        while let Some((_, frame)) = self.bus.pop_outbound() {
            self.rx.push_back(Reception {
                origin: Origin::LocalPeer,
                frame,
                timestamp: None,
            });
        }
    }
}

impl Channel for Loopback {
    fn send(&mut self, frame: &Frame, deadline: Instant) -> Result<(), TransportError> {
        if Instant::now() >= deadline {
            return Err(TransportError::Timeout);
        }
        self.rx.push_back(Reception {
            origin: Origin::OwnEcho,
            frame: frame.clone(),
            timestamp: None,
        });
        self.bus.deliver(frame);
        self.drain_bus();
        Ok(())
    }

    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        self.drain_bus();
        Ok(self.rx.pop_front())
    }

    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        loop {
            self.drain_bus();
            if let Some(frame) = self.rx.pop_front() {
                return Ok(frame);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(TransportError::Timeout);
            }
            let wake = self.bus.next_due().map_or(deadline, |w| w.min(deadline));
            if let Some(wait) = wake.checked_duration_since(now) {
                thread::sleep(wait);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use can::StandardId;
    use dm_motor::{Controller, Mode, Motor, RegisterWrite};
    use std::time::Duration;

    #[test]
    fn adding_and_removing_one_device_preserves_other_state_and_drops_pending() {
        let mut bus = Bus::new();
        let first_id = bus.add_motor(Axis::new(1, 2, Mode::Velocity));
        let mut controller = Controller::simulated(Loopback::new(bus));

        let first = Motor {
            esc: StandardId::new(1).unwrap(),
            master: StandardId::new(2).unwrap(),
        };
        let second = Motor {
            esc: StandardId::new(17).unwrap(),
            master: StandardId::new(2).unwrap(),
        };

        // Write a non-default I_BW to motor 1 before starting motor 2.
        let write = RegisterWrite::parse(24, "2000").unwrap();
        controller.write(first, write, |_| {}).unwrap();

        // Start motor 2 on the same bus (sharing master ID 2).
        let second_id = controller
            .channel()
            .bus_mut()
            .add_motor(Axis::new(17, 2, Mode::Velocity));
        let deadline = || Instant::now() + Duration::from_millis(50);
        assert_eq!(
            controller.read(first.read(24), deadline(), |_| {}).unwrap(),
            2000f32.to_le_bytes()
        );
        assert_eq!(
            controller
                .read(second.read(24), deadline(), |_| {})
                .unwrap(),
            1000f32.to_le_bytes()
        );

        // Even if motor 2 changes its ESC ID, removing by DeviceId stops it cleanly.
        let change_esc = RegisterWrite::parse(8, "25").unwrap();
        controller.write(second, change_esc, |_| {}).unwrap();
        let renamed_second = Motor {
            esc: StandardId::new(25).unwrap(),
            master: StandardId::new(2).unwrap(),
        };

        // Queue a reply from both motors, then remove motor 2 before draining.
        let mut direct = Bus::new();
        let a = direct.add_motor(Axis::new(1, 2, Mode::Velocity));
        let b = direct.add_canopen(SimulatedNode::new(2));
        direct.deliver(&first.read(24).request());
        direct.tick(Instant::now());
        direct.remove(b);
        assert!(direct.next_due().is_none());
        let mut owners = vec![];
        while let Some((owner, _)) = direct.pop_outbound() {
            owners.push(owner);
        }
        assert_eq!(owners, [a]);

        assert!(controller.channel().bus_mut().remove(second_id).is_some());
        assert!(matches!(
            controller
                .read(renamed_second.read(24), deadline(), |_| {})
                .unwrap_err()
                .0,
            TransportError::Timeout
        ));
        assert_eq!(
            controller.read(first.read(24), deadline(), |_| {}).unwrap(),
            2000f32.to_le_bytes()
        );
        assert!(controller.channel().bus().get(first_id).is_some());
    }
}
