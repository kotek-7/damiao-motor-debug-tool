//! Simulated DAMIAO motors and CANopen nodes without OS or UI dependencies.
mod axis;
mod bus;
mod canopen;
mod physics;

pub use axis::{Axis, Speaks};
pub use bus::{Bus, Device, DeviceId, Loopback};
pub use canopen::{EDS, SimulatedNode};
