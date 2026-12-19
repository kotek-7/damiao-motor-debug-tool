//! Per-motor protocol detection in DMTool's order
//! (docs/protocol/can-protocol.md#探索とプロトコルの自動識別).
use crate::v0::{self, DeviceInfo, Message, Pair, Reassembler};
use crate::{Controller, Motor, ReadError, Traffic};
use can::{Channel, Format, Id, StandardId, TransportError};
use std::time::{Duration, Instant};

const PROBE: Duration = Duration::from_millis(200);
const LEGACY_GAP: Duration = Duration::from_millis(10);
/// Application version and bootloader version of the legacy protocol.
const LEGACY_VERSIONS: [u8; 2] = [14, 37];

/// Where a V0 device information reply came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The normal request ID answered from this destination pair.
    Normal(Pair),
    /// The bootloader request ID answered with the boot flag.
    Boot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// The device information command 00/01 answered.
    V0 { side: Side, info: DeviceInfo },
    /// No V0 reply, and RID 14 and RID 37 both answered.
    Legacy {
        application: [u8; 4],
        bootloader: [u8; 4],
    },
    /// Silence does not prove an older protocol. Partial legacy replies are
    /// kept for display.
    Undetermined {
        application: Option<[u8; 4]>,
        bootloader: Option<[u8; 4]>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detection {
    pub motor: Motor,
    pub protocol: Protocol,
}

impl Detection {
    /// The V0 device information, if the motor speaks V0 on either side.
    pub fn v0(&self) -> Option<(Side, &DeviceInfo)> {
        match &self.protocol {
            Protocol::V0 { side, info } => Some((*side, info)),
            _ => None,
        }
    }
}

impl<C: Channel> Controller<C> {
    /// V0 at the normal destinations, then at the bootloader ID, then the
    /// legacy version registers. Each step waits 200 ms.
    pub fn detect(
        &mut self,
        motor: Motor,
        mut trace: impl FnMut(Traffic),
    ) -> Result<Detection, TransportError> {
        let found = |protocol| Detection { motor, protocol };
        if let Some(id) = v0::request_id(motor.esc) {
            for to in v0::DESTINATIONS {
                let request = DeviceInfo::request(to);
                if let Some(info) =
                    self.device_info(motor, id, &request, &mut trace, |m| m.source == to)?
                {
                    let side = Side::Normal(to);
                    return Ok(found(Protocol::V0 { side, info }));
                }
            }
        }
        // DMTool does not say which pair the boot probe names; the first
        // normal destination is used.
        let request = DeviceInfo::request(v0::DESTINATIONS[0]);
        if let Some(info) =
            self.device_info(motor, v0::BOOT_ID, &request, &mut trace, Message::from_boot)?
        {
            let side = Side::Boot;
            return Ok(found(Protocol::V0 { side, info }));
        }
        let [application, bootloader] = self.legacy_versions(motor, &mut trace)?;
        Ok(found(match (application, bootloader) {
            (Some(application), Some(bootloader)) => Protocol::Legacy {
                application,
                bootloader,
            },
            _ => Protocol::Undetermined {
                application,
                bootloader,
            },
        }))
    }

    fn device_info(
        &mut self,
        motor: Motor,
        id: StandardId,
        request: &Message,
        trace: impl FnMut(Traffic),
        from: impl Fn(&Message) -> bool,
    ) -> Result<Option<DeviceInfo>, TransportError> {
        let [frame] = &request.frames(id).expect("empty request")[..] else {
            unreachable!("an empty request fits one frame");
        };
        let replies = v0::reply_ids(motor.esc);
        let mut parser = Reassembler::default();
        let result = self.transaction(frame.clone(), Instant::now() + PROBE, trace, |f| {
            let Id::Standard(id) = f.id() else {
                return None;
            };
            if !replies.contains(&id) || f.format() != Format::Classic {
                return None;
            }
            parser
                .feed(f.data(), Instant::now())
                .into_iter()
                .filter(|m| {
                    (m.set, m.command) == v0::DEVICE_INFO
                        && m.destination.0 == v0::HOST.0
                        && from(m)
                })
                .find_map(|m| DeviceInfo::parse(&m.payload))
        });
        match result {
            Ok(info) => Ok(Some(info)),
            Err(ReadError(TransportError::Timeout)) => Ok(None),
            Err(ReadError(e)) => Err(e),
        }
    }

    /// RID 14 and, 10 ms later, RID 37. Both replies must arrive within
    /// 200 ms of the first request.
    fn legacy_versions(
        &mut self,
        motor: Motor,
        mut trace: impl FnMut(Traffic),
    ) -> Result<[Option<[u8; 4]>; 2], TransportError> {
        let start = Instant::now();
        let deadline = start + PROBE;
        self.drain(deadline, &mut trace)?;
        let mut values = [None; 2];
        for (i, rid) in LEGACY_VERSIONS.into_iter().enumerate() {
            self.collect_versions(
                motor,
                &mut values,
                start + LEGACY_GAP * i as u32,
                &mut trace,
            )?;
            let request = motor.read(rid).request();
            self.channel().send(&request, deadline)?;
            trace(Traffic::Submitted(request));
        }
        self.collect_versions(motor, &mut values, deadline, &mut trace)?;
        Ok(values)
    }

    fn collect_versions(
        &mut self,
        motor: Motor,
        values: &mut [Option<[u8; 4]>; 2],
        deadline: Instant,
        mut trace: impl FnMut(Traffic),
    ) -> Result<(), TransportError> {
        while values.iter().any(Option::is_none) && Instant::now() < deadline {
            let rx = match self.channel().receive(deadline) {
                Ok(rx) => rx,
                Err(TransportError::Timeout) => break,
                Err(e) => return Err(e),
            };
            if self.eligible(&rx) {
                for (slot, rid) in values.iter_mut().zip(LEGACY_VERSIONS) {
                    *slot = slot.or_else(|| motor.read(rid).reply_value(&rx.frame));
                }
            }
            trace(Traffic::Received(rx));
        }
        Ok(())
    }
}
