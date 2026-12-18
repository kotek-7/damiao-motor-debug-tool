use crate::{Channel, Format, Frame, Origin, Reception, TimeSource, Timestamp, TransportError};
use nix::{
    errno::Errno,
    libc,
    poll::{PollFd, PollFlags, ppoll},
    sys::time::TimeSpec,
};
use serde::Deserialize;
use socketcan::{
    CanAnyFrame, CanDataFrame, CanFdFrame, CanFdSocket, CanFrame, CanRemoteFrame, CanSocket,
    EmbeddedFrame, Socket, SocketOptions, id::FdFlags,
};
use std::{
    io,
    os::fd::{AsFd, AsRawFd, BorrowedFd},
    process::Command,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub index: u32,
    pub name: String,
    pub up: bool,
    pub fd: bool,
    pub brs: bool,
    pub virtual_can: bool,
    pub kind: Option<String>,
    pub bitrate: Option<u64>,
    pub data_bitrate: Option<u64>,
}

#[derive(Deserialize)]
struct Link {
    ifindex: u32,
    ifname: String,
    flags: Vec<String>,
    mtu: u32,
    link_type: String,
    #[serde(default)]
    linkinfo: serde_json::Value,
}

fn parse_links(json: &[u8]) -> io::Result<Vec<Interface>> {
    let links: Vec<Link> = serde_json::from_slice(json)?;
    Ok(links
        .into_iter()
        .filter(|link| link.link_type == "can")
        .map(|link| {
            let virtual_can = link.linkinfo["info_kind"] == "vcan";
            let info = &link.linkinfo["info_data"];
            let bitrate = |group: &str| info[group]["bitrate"].as_u64().filter(|v| *v > 0);
            let data_bitrate = bitrate("data_bittiming");
            let fd = link.mtu == 72;
            let brs = fd
                && (virtual_can
                    || (info["ctrlmode"]
                        .as_array()
                        .is_some_and(|modes| modes.iter().any(|mode| mode == "FD"))
                        && data_bitrate.is_some()));
            Interface {
                index: link.ifindex,
                name: link.ifname,
                up: link.flags.iter().any(|s| s == "UP"),
                fd,
                brs,
                virtual_can,
                kind: link.linkinfo["info_kind"].as_str().map(str::to_owned),
                bitrate: bitrate("bittiming"),
                data_bitrate,
            }
        })
        .collect())
}

/// Read-only netlink snapshot via iproute2. No link is brought up or changed.
pub fn interfaces() -> io::Result<Vec<Interface>> {
    let result = Command::new("ip")
        .args(["-j", "-d", "link", "show"])
        .output()?;
    if !result.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&result.stderr).into_owned(),
        ));
    }
    parse_links(&result.stdout)
}

enum Bus {
    Classic(CanSocket),
    Mixed(CanFdSocket),
}

pub struct Connection {
    bus: Bus,
    interface: Interface,
}

#[derive(Debug, thiserror::Error)]
#[error("bus-off")]
struct BusOff;

fn io_error(e: io::Error) -> TransportError {
    if e.get_ref().is_some_and(|inner| inner.is::<BusOff>()) {
        return TransportError::BusOff;
    }
    match e.raw_os_error().map(Errno::from_raw) {
        Some(Errno::ENODEV | Errno::ENETDOWN | Errno::ENXIO | Errno::ENETUNREACH) => {
            TransportError::Disconnected
        }
        _ => TransportError::Io(e),
    }
}

impl Connection {
    pub fn open_name(name: &str) -> Result<Self, TransportError> {
        let link = interfaces()?
            .into_iter()
            .find(|i| i.name == name)
            .ok_or(TransportError::Disconnected)?;
        Self::open(&link)
    }

    pub fn open(selected: &Interface) -> Result<Self, TransportError> {
        let interface = interfaces()?
            .into_iter()
            .find(|i| {
                i.index == selected.index
                    && i.name == selected.name
                    && i.virtual_can == selected.virtual_can
                    && i.up
            })
            .ok_or(TransportError::Disconnected)?;
        let bus = if interface.fd {
            Bus::Mixed(configure(
                CanFdSocket::open_iface(interface.index).map_err(io_error)?,
            )?)
        } else {
            Bus::Classic(configure(
                CanSocket::open_iface(interface.index).map_err(io_error)?,
            )?)
        };
        Ok(Self { bus, interface })
    }

    pub fn interface(&self) -> &Interface {
        &self.interface
    }

    fn fd(&self) -> BorrowedFd<'_> {
        match &self.bus {
            Bus::Classic(s) => s.as_fd(),
            Bus::Mixed(s) => s.as_fd(),
        }
    }
}

/// Hardware receive times where the driver provides them, and the kernel's
/// receive time otherwise.
const TIMESTAMPING: u32 = libc::SOF_TIMESTAMPING_RX_HARDWARE
    | libc::SOF_TIMESTAMPING_RAW_HARDWARE
    | libc::SOF_TIMESTAMPING_RX_SOFTWARE
    | libc::SOF_TIMESTAMPING_SOFTWARE;

fn configure<S: Socket + SocketOptions>(s: S) -> Result<S, TransportError> {
    s.set_nonblocking(true)?;
    s.set_recv_own_msgs(true)?;
    s.set_error_filter(libc::CAN_ERR_BUSOFF)?;
    // Frames stay usable without times; a kernel that refuses the option
    // delivers none.
    let _ = s.set_timestamping(TIMESTAMPING);
    Ok(s)
}

/// The hardware time if the driver set one, else the kernel's time.
fn pick(times: &[libc::timespec; 3]) -> Option<Timestamp> {
    let duration = |t: &libc::timespec| {
        let nanos = u32::try_from(t.tv_nsec).ok()?;
        let time = Duration::new(u64::try_from(t.tv_sec).ok()?, nanos);
        (!time.is_zero()).then_some(time)
    };
    // The middle entry is a deprecated hardware time converted to host time.
    if let Some(time) = duration(&times[2]) {
        return Some(Timestamp {
            time,
            source: TimeSource::Hardware,
        });
    }
    duration(&times[0]).map(|time| Timestamp {
        time,
        source: TimeSource::Kernel,
    })
}

/// The SO_TIMESTAMPING control message of a received packet.
fn timestamp(header: &libc::msghdr) -> Option<Timestamp> {
    // SAFETY: the header describes the control buffer the kernel has just
    // filled; the CMSG macros stay within msg_controllen.
    unsafe {
        let mut message = libc::CMSG_FIRSTHDR(header);
        while !message.is_null() {
            let m = &*message;
            if m.cmsg_level == libc::SOL_SOCKET && m.cmsg_type == libc::SCM_TIMESTAMPING {
                let data = libc::CMSG_DATA(message).cast::<[libc::timespec; 3]>();
                return pick(&data.read_unaligned());
            }
            message = libc::CMSG_NXTHDR(header, message);
        }
    }
    None
}

fn wait_io<T>(
    fd: BorrowedFd<'_>,
    events: PollFlags,
    deadline: Instant,
    mut operation: impl FnMut() -> io::Result<T>,
) -> Result<T, TransportError> {
    let mut queue_full = false;
    let expired = |queue_full| {
        if queue_full {
            TransportError::Unacknowledged
        } else {
            TransportError::Timeout
        }
    };
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| expired(queue_full))?;
        let mut fds = [PollFd::new(fd, events)];
        match ppoll(&mut fds, Some(TimeSpec::from_duration(remaining)), None) {
            Ok(0) | Err(Errno::EINTR) => continue,
            Err(e) => return Err(io_error(e.into())),
            _ => {}
        }
        if Instant::now() >= deadline {
            return Err(expired(queue_full));
        }
        match operation() {
            // pollが見るのはソケットの空きだけで、リンクの送信待ちが
            // 満杯でも書き込み可能と報告される。
            Err(e) if e.raw_os_error() == Some(Errno::ENOBUFS as i32) => {
                queue_full = true;
                std::thread::sleep(Duration::from_millis(1).min(remaining));
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) =>
            {
                continue;
            }
            result => return result.map_err(io_error),
        }
    }
}

fn encode(frame: &Frame, link: &Interface) -> Result<CanAnyFrame, TransportError> {
    let id = frame.id();
    Ok(match frame.format() {
        Format::Classic => CanDataFrame::new(id, frame.data()).unwrap().into(),
        Format::Remote => CanRemoteFrame::new_remote(id, frame.dlc() as usize)
            .unwrap()
            .into(),
        Format::Fd { esi: true, .. } => {
            return Err(TransportError::Unsupported("ESI is receive-only"));
        }
        Format::Fd { brs, .. } => {
            if !link.fd {
                return Err(TransportError::Unsupported("CAN FD unavailable"));
            }
            if brs && !link.brs {
                return Err(TransportError::Unsupported("BRS capability unconfirmed"));
            }
            CanFdFrame::with_flags(
                id,
                frame.data(),
                if brs { FdFlags::BRS } else { FdFlags::empty() },
            )
            .unwrap()
            .into()
        }
    })
}

fn decode(raw: CanAnyFrame) -> io::Result<Frame> {
    match raw {
        CanAnyFrame::Normal(f) => Frame::classic(f.id(), f.data()),
        CanAnyFrame::Remote(f) => Frame::remote(f.id(), f.dlc()),
        CanAnyFrame::Fd(f) => Frame::fd(f.id(), f.data(), f.is_brs(), f.is_esi()),
        CanAnyFrame::Error(_) => return Err(io::Error::other(BusOff)),
    }
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

impl Channel for Connection {
    /// Check the same encoding and link capabilities used by send, without I/O.
    fn validate_transmit(&self, frame: &Frame) -> Result<(), TransportError> {
        encode(frame, &self.interface).map(|_| ())
    }

    fn send(&mut self, frame: &Frame, deadline: Instant) -> Result<(), TransportError> {
        let wire = encode(frame, &self.interface)?;
        wait_io(self.fd(), PollFlags::POLLOUT, deadline, || {
            match &self.bus {
                Bus::Mixed(s) => s.write_frame(&wire),
                Bus::Classic(s) => match wire {
                    CanAnyFrame::Normal(f) => s.write_frame(&CanFrame::Data(f)),
                    CanAnyFrame::Remote(f) => s.write_frame(&CanFrame::Remote(f)),
                    _ => unreachable!("encode enforces Classic socket capability"),
                },
            }
        })
    }

    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        match self.read_ready() {
            Ok(rx) => Ok(Some(rx)),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(io_error(e)),
        }
    }

    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        wait_io(self.fd(), PollFlags::POLLIN, deadline, || self.read_ready())
    }
}

impl Connection {
    fn read_ready(&self) -> io::Result<Reception> {
        // Peek at the packet's origin and time before socketcan decodes it.
        // This socket has a single reader, so both calls inspect the same
        // packet.
        let mut control = [0u64; 16];
        // SAFETY: an empty iovec is valid for peeking at message flags and
        // control messages. The kernel writes only the live msghdr and the
        // control buffer it points to; both outlive the call.
        let mut header: libc::msghdr = unsafe { std::mem::zeroed() };
        header.msg_control = control.as_mut_ptr().cast();
        header.msg_controllen = std::mem::size_of_val(&control) as _;
        if unsafe { libc::recvmsg(self.fd().as_raw_fd(), &mut header, libc::MSG_PEEK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let timestamp = timestamp(&header);
        let origin = if header.msg_flags & libc::MSG_CONFIRM != 0 {
            Origin::OwnEcho
        } else if header.msg_flags & libc::MSG_DONTROUTE != 0 {
            Origin::LocalPeer
        } else {
            Origin::Bus
        };
        let raw = match &self.bus {
            Bus::Classic(s) => s.read_frame()?.into(),
            Bus::Mixed(s) => s.read_frame()?,
        };
        Ok(Reception {
            origin,
            frame: decode(raw)?,
            timestamp,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StandardId;

    fn spec(tv_sec: libc::time_t, tv_nsec: libc::c_long) -> libc::timespec {
        libc::timespec { tv_sec, tv_nsec }
    }

    #[test]
    fn the_hardware_time_is_preferred_over_the_kernel_time() {
        let zero = spec(0, 0);
        let kernel = spec(1_700_000_000, 5);
        let hardware = spec(12, 345_000);
        let stamp = pick(&[kernel, zero, hardware]).unwrap();
        assert_eq!(stamp.source, TimeSource::Hardware);
        assert_eq!(stamp.time, Duration::new(12, 345_000));
        let stamp = pick(&[kernel, zero, zero]).unwrap();
        assert_eq!(stamp.source, TimeSource::Kernel);
        assert_eq!(stamp.time, Duration::new(1_700_000_000, 5));
        assert_eq!(pick(&[zero; 3]), None);
    }

    #[test]
    fn the_time_is_read_from_the_control_message() {
        let times = [spec(9, 1), spec(0, 0), spec(3, 4)];
        let size = std::mem::size_of_val(&times) as u32;
        let mut control = [0u64; 16];
        // SAFETY: the buffer is aligned for cmsghdr and large enough for one
        // message with three timespecs.
        let header = unsafe {
            let mut header: libc::msghdr = std::mem::zeroed();
            header.msg_control = control.as_mut_ptr().cast();
            header.msg_controllen = libc::CMSG_SPACE(size) as _;
            let message = libc::CMSG_FIRSTHDR(&header);
            (*message).cmsg_level = libc::SOL_SOCKET;
            (*message).cmsg_type = libc::SCM_TIMESTAMPING;
            (*message).cmsg_len = libc::CMSG_LEN(size) as _;
            libc::CMSG_DATA(message)
                .cast::<[libc::timespec; 3]>()
                .write_unaligned(times);
            header
        };
        let stamp = timestamp(&header).unwrap();
        assert_eq!(stamp.source, TimeSource::Hardware);
        assert_eq!(stamp.time, Duration::new(3, 4));
        let empty: libc::msghdr = unsafe { std::mem::zeroed() };
        assert_eq!(timestamp(&empty), None);
    }
    #[test]
    fn link_capabilities_are_derived_from_kernel_metadata() {
        let links = parse_links(br#"[
        {"ifindex":1,"ifname":"vcan-fake","flags":["UP"],"mtu":72,"link_type":"ether"},
        {"ifindex":2,"ifname":"renamed","flags":["UP"],"mtu":72,"link_type":"can","linkinfo":{"info_kind":"vcan"}},
        {"ifindex":3,"ifname":"vcan0","flags":[],"mtu":16,"link_type":"can"},
        {"ifindex":4,"ifname":"bus","flags":["UP"],"mtu":72,"link_type":"can","linkinfo":{"info_data":{"bittiming":{"bitrate":1000000},"ctrlmode":["FD"],"data_bittiming":{"bitrate":2000000}}}},
        {"ifindex":5,"ifname":"unknown","flags":["UP"],"mtu":72,"link_type":"can"}]"#).unwrap();
        assert_eq!(links.len(), 4);
        assert!(links[0].virtual_can && links[0].brs);
        assert!(!links[1].virtual_can && !links[1].up && !links[1].fd);
        assert!(links[2].brs);
        assert_eq!(links[0].kind.as_deref(), Some("vcan"));
        assert_eq!(links[0].bitrate, None);
        assert_eq!(links[2].bitrate, Some(1_000_000));
        assert_eq!(links[2].data_bitrate, Some(2_000_000));
        assert!(!links[3].brs);
        let brs = Frame::fd(StandardId::MAX, &[1; 12], true, false).unwrap();
        assert!(encode(&brs, &links[1]).is_err());
        assert!(encode(&brs, &links[3]).is_err());
        assert_eq!(decode(encode(&brs, &links[2]).unwrap()).unwrap(), brs);
        let esi = Frame::fd(StandardId::MAX, &[], false, true).unwrap();
        assert!(encode(&esi, &links[2]).is_err());
    }
}
