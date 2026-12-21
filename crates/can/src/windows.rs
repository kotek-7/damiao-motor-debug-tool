//! Windows `gs_usb` CAN transport built on WinUSB via `nusb`.
//!
//! Each USB `gs_usb` adapter may expose one or more CAN channels (`icount + 1`)
//! over a single USB interface and bulk IN/OUT endpoint pair. This module keeps
//! one shared router per open USB device so callers receive an independent
//! [`Connection`] implementing [`Channel`] per CAN channel.

use crate::{
    Channel, Frame, Origin, Reception, TransportError,
    gs_usb::{
        self, BREQ_BITTIMING, BREQ_BT_CONST, BREQ_BT_CONST_EXT, BREQ_DATA_BITTIMING,
        BREQ_DEVICE_CONFIG, BREQ_HOST_FORMAT, BREQ_MODE, BitTimingConst, CLASSIC_PAYLOAD_SIZE,
        DecodedPacket, DeviceConfig, EchoTracker, FD_PAYLOAD_SIZE, HEADER_SIZE, MODE_RESET,
        MODE_START, OpenConfig, TIMESTAMP_SIZE, TimestampUnwrapper,
    },
    timing::Reported,
};
use nusb::{
    DeviceInfo, MaybeFuture,
    descriptors::TransferType,
    transfer::{
        Buffer, Bulk, ControlIn, ControlOut, ControlType, Direction, In, Out, Recipient,
        TransferError,
    },
};
use std::{
    collections::{HashMap, VecDeque},
    io,
    sync::{
        Arc, Condvar, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const CONTROL_TIMEOUT: Duration = Duration::from_millis(500);
const READER_POLL: Duration = Duration::from_millis(50);
const IN_QUEUE_DEPTH: usize = 8;
const MAX_CHANNEL_QUEUE: usize = 4096;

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
    pub identity: Option<String>,
    pub driver: Option<String>,
    pub probe_error: Option<String>,
    pub timing: Option<Reported>,
    pub(crate) instance_id: String,
    pub(crate) interface_number: u8,
    pub(crate) channel: u8,
    pub(crate) bt_const: Option<BitTimingConst>,
}

struct Inbox {
    queue: VecDeque<Reception>,
    error: Option<TransportError>,
    echoes: EchoTracker,
    unwrapper: TimestampUnwrapper,
    hw_timestamp: bool,
}

struct ChannelState {
    inbox: Mutex<Inbox>,
    wake: Condvar,
}

impl ChannelState {
    fn new(hw_timestamp: bool) -> Self {
        Self {
            inbox: Mutex::new(Inbox {
                queue: VecDeque::new(),
                error: None,
                echoes: EchoTracker::default(),
                unwrapper: TimestampUnwrapper::default(),
                hw_timestamp,
            }),
            wake: Condvar::new(),
        }
    }
}

struct SharedDevice {
    instance_id: String,
    usb_interface: nusb::Interface,
    interface_number: u8,
    in_endpoint: Mutex<Option<nusb::Endpoint<Bulk, In>>>,
    out_endpoint: Mutex<nusb::Endpoint<Bulk, Out>>,
    device_config: DeviceConfig,
    bt_const: BitTimingConst,
    channels: Mutex<HashMap<u8, Arc<ChannelState>>>,
    stop: AtomicBool,
    reader: Mutex<Option<JoinHandle<()>>>,
}

impl SharedDevice {
    fn ensure_reader(self: &Arc<Self>) {
        let mut guard = self.reader.lock().unwrap();
        if guard.is_some() {
            return;
        }
        if let Some(ep_in) = self.in_endpoint.lock().unwrap().take() {
            let hw_timestamp = self.bt_const.supports_hw_timestamp();
            let supports_fd = self.bt_const.supports_fd();
            *guard = Some(spawn_reader(
                Arc::clone(self),
                ep_in,
                hw_timestamp,
                supports_fd,
            ));
        }
    }

    fn stop_reader(&self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.reader.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

fn active_devices() -> &'static Mutex<HashMap<String, Weak<SharedDevice>>> {
    static ACTIVE: OnceLock<Mutex<HashMap<String, Weak<SharedDevice>>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn device_identity(dev: &DeviceInfo) -> String {
    let vid = dev.vendor_id();
    let pid = dev.product_id();
    if let Some(serial) = dev.serial_number().map(str::trim).filter(|s| !s.is_empty()) {
        return format!("{vid:04x}:{pid:04x} · {serial}");
    }
    let ports = dev
        .port_chain()
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(".");
    if ports.is_empty() {
        format!("{vid:04x}:{pid:04x} · {}", dev.bus_id())
    } else {
        format!("{vid:04x}:{pid:04x} · {}:{ports}", dev.bus_id())
    }
}

fn instance_key(dev: &DeviceInfo) -> String {
    dev.instance_id().to_string_lossy().into_owned()
}

fn sort_key(dev: &DeviceInfo) -> (u16, u16, String, String, Vec<u8>, String) {
    (
        dev.vendor_id(),
        dev.product_id(),
        dev.serial_number().unwrap_or_default().to_owned(),
        dev.bus_id().to_owned(),
        dev.port_chain().to_vec(),
        instance_key(dev),
    )
}

fn find_bulk_endpoints(usb_if: &nusb::Interface) -> Result<(u8, u8), io::Error> {
    let desc = usb_if.descriptor().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "active USB interface descriptor not found",
        )
    })?;
    let mut ep_in = None;
    let mut ep_out = None;
    for ep in desc.endpoints() {
        if ep.transfer_type() != TransferType::Bulk {
            continue;
        }
        match ep.direction() {
            Direction::In if ep_in.is_none() => ep_in = Some(ep.address()),
            Direction::Out if ep_out.is_none() => ep_out = Some(ep.address()),
            _ => {}
        }
    }
    match (ep_in, ep_out) {
        (Some(in_addr), Some(out_addr)) => Ok((in_addr, out_addr)),
        _ => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "gs_usb bulk IN/OUT endpoints not found",
        )),
    }
}

fn control_out(
    usb_if: &nusb::Interface,
    request: u8,
    value: u16,
    data: &[u8],
) -> Result<(), TransportError> {
    usb_if
        .control_out(
            ControlOut {
                control_type: ControlType::Vendor,
                recipient: Recipient::Interface,
                request,
                value,
                index: u16::from(usb_if.interface_number()),
                data,
            },
            CONTROL_TIMEOUT,
        )
        .wait()
        .map_err(transfer_error)
}

fn control_in(
    usb_if: &nusb::Interface,
    request: u8,
    value: u16,
    length: u16,
) -> Result<Vec<u8>, TransportError> {
    usb_if
        .control_in(
            ControlIn {
                control_type: ControlType::Vendor,
                recipient: Recipient::Interface,
                request,
                value,
                index: u16::from(usb_if.interface_number()),
                length,
            },
            CONTROL_TIMEOUT,
        )
        .wait()
        .map_err(transfer_error)
}

fn probe_usb_interface(
    usb_if: &nusb::Interface,
) -> Result<(DeviceConfig, BitTimingConst), TransportError> {
    control_out(usb_if, BREQ_HOST_FORMAT, 1, &gs_usb::encode_host_format())?;
    let cfg_bytes = control_in(usb_if, BREQ_DEVICE_CONFIG, 1, DeviceConfig::WIRE_LEN as u16)?;
    let config = DeviceConfig::decode(&cfg_bytes)
        .map_err(|msg| TransportError::Io(io::Error::new(io::ErrorKind::InvalidData, msg)))?;
    let bt_bytes = control_in(usb_if, BREQ_BT_CONST, 0, BitTimingConst::BASE_LEN as u16)?;
    let mut bt = BitTimingConst::decode_base(&bt_bytes)
        .map_err(|msg| TransportError::Io(io::Error::new(io::ErrorKind::InvalidData, msg)))?;
    if bt.supports_bt_const_ext()
        && let Ok(ext_bytes) =
            control_in(usb_if, BREQ_BT_CONST_EXT, 0, BitTimingConst::EXT_LEN as u16)
        && let Ok(ext) = BitTimingConst::decode_ext(&ext_bytes)
    {
        bt = ext;
    }
    Ok((config, bt))
}

fn nusb_io_error(err: nusb::Error) -> io::Error {
    io::Error::from(err)
}

fn open_gs_usb_interface(dev: &DeviceInfo) -> Result<nusb::Interface, io::Error> {
    let opened = dev.open().wait().map_err(|e| {
        let driver_hint = match dev.driver() {
            Some(d) if !d.eq_ignore_ascii_case("winusb") => {
                format!(" (current driver: {d}; install WinUSB via Zadig if needed)")
            }
            None => " (no WinUSB driver attached; install WinUSB via Zadig if needed)".into(),
            _ => String::new(),
        };
        let io_err = nusb_io_error(e);
        io::Error::new(
            io_err.kind(),
            format!("cannot open gs_usb device: {io_err}{driver_hint}"),
        )
    })?;
    let mut candidates: Vec<u8> = Vec::new();
    if let Ok(cfg) = opened.active_configuration() {
        for group in cfg.interfaces() {
            let num = group.interface_number();
            if group.alt_settings().any(|alt| {
                let has_in = alt.endpoints().any(|e| {
                    e.transfer_type() == TransferType::Bulk && e.direction() == Direction::In
                });
                let has_out = alt.endpoints().any(|e| {
                    e.transfer_type() == TransferType::Bulk && e.direction() == Direction::Out
                });
                has_in && has_out
            }) {
                candidates.push(num);
            }
        }
    }
    if candidates.is_empty() {
        candidates.push(0);
    }
    let mut last_err = None;
    for num in candidates {
        match opened.claim_interface(num).wait() {
            Ok(intf) => return Ok(intf),
            Err(e) => last_err = Some(e),
        }
    }
    let err = nusb_io_error(last_err.unwrap());
    Err(io::Error::new(
        err.kind(),
        format!("cannot claim gs_usb interface: {err}"),
    ))
}

fn reported_from_bt(bt: &BitTimingConst) -> Reported {
    Reported {
        clock: (bt.clock_hz > 0).then_some(bt.clock_hz),
        limits: Some(bt.nominal.clone()),
        data_limits: bt.data.clone(),
        current: None,
        data_current: None,
    }
}

/// Enumerate connected `gs_usb` CAN channels on Windows.
pub fn interfaces() -> io::Result<Vec<Interface>> {
    let mut devices: Vec<DeviceInfo> = nusb::list_devices()
        .wait()
        .map_err(nusb_io_error)?
        .filter(|d| gs_usb::is_known_device(d.vendor_id(), d.product_id()))
        .collect();
    devices.sort_by_key(sort_key);

    let mut out = Vec::new();
    let mut next_index = 1u32;
    for (dev_ord, dev) in devices.iter().enumerate() {
        let key = instance_key(dev);
        let identity = Some(device_identity(dev));
        let driver = dev.driver().map(str::to_owned);

        // Reuse metadata from an already-open SharedDevice to avoid colliding with
        // WinUSB's exclusive interface handle.
        let cached = active_devices()
            .lock()
            .unwrap()
            .get(&key)
            .and_then(Weak::upgrade);

        let probed = if let Some(shared) = cached {
            Ok((
                shared.interface_number,
                shared.device_config,
                shared.bt_const.clone(),
            ))
        } else {
            open_gs_usb_interface(dev).and_then(|usb_if| {
                let intf_num = usb_if.interface_number();
                probe_usb_interface(&usb_if)
                    .map(|(cfg, bt)| (intf_num, cfg, bt))
                    .map_err(|e| io::Error::other(e.to_string()))
            })
        };

        match probed {
            Ok((intf_num, cfg, bt)) => {
                let channels = cfg.channel_count.max(1);
                let fd = bt.supports_fd();
                let timing = Some(reported_from_bt(&bt));
                for ch in 0..channels {
                    let name = if channels == 1 {
                        format!("gsusb{dev_ord}")
                    } else {
                        format!("gsusb{dev_ord}:{ch}")
                    };
                    out.push(Interface {
                        index: next_index,
                        name,
                        up: true,
                        fd,
                        brs: fd,
                        virtual_can: false,
                        kind: Some("gs_usb".into()),
                        bitrate: None,
                        data_bitrate: None,
                        identity: identity.clone(),
                        driver: driver.clone(),
                        probe_error: None,
                        timing: timing.clone(),
                        instance_id: key.clone(),
                        interface_number: intf_num,
                        channel: ch,
                        bt_const: Some(bt.clone()),
                    });
                    next_index += 1;
                }
            }
            Err(err) => {
                out.push(Interface {
                    index: next_index,
                    name: format!("gsusb{dev_ord}"),
                    up: false,
                    fd: false,
                    brs: false,
                    virtual_can: false,
                    kind: Some("gs_usb".into()),
                    bitrate: None,
                    data_bitrate: None,
                    identity,
                    driver,
                    probe_error: Some(err.to_string()),
                    timing: None,
                    instance_id: key,
                    interface_number: 0,
                    channel: 0,
                    bt_const: None,
                });
                next_index += 1;
            }
        }
    }
    Ok(out)
}

fn spawn_reader(
    shared: Arc<SharedDevice>,
    mut ep_in: nusb::Endpoint<Bulk, In>,
    hw_timestamp: bool,
    supports_fd: bool,
) -> JoinHandle<()> {
    let max_pkt = ep_in.max_packet_size().max(1);
    let payload_size = if supports_fd {
        FD_PAYLOAD_SIZE
    } else {
        CLASSIC_PAYLOAD_SIZE
    };
    let min_frame = HEADER_SIZE + payload_size + TIMESTAMP_SIZE;
    let buf_len = min_frame.div_ceil(max_pkt) * max_pkt;

    thread::spawn(move || {
        let epoch = Instant::now();
        while ep_in.pending() < IN_QUEUE_DEPTH {
            let buf = ep_in.allocate(buf_len);
            ep_in.submit(buf);
        }

        while !shared.stop.load(Ordering::Acquire) {
            let Some(completion) = ep_in.wait_next_complete(READER_POLL) else {
                continue;
            };
            match completion.status {
                Ok(()) => {
                    let received_at = epoch.elapsed();
                    let payload = &completion.buffer[..completion.actual_len];
                    if let Ok(packet) = gs_usb::decode_rx_packet(payload, hw_timestamp) {
                        dispatch_packet(&shared, packet, received_at);
                    }
                    let mut buf = completion.buffer;
                    buf.clear();
                    buf.set_requested_len(buf_len);
                    ep_in.submit(buf);
                }
                Err(TransferError::Disconnected) => {
                    fail_all_channels(&shared, || TransportError::Disconnected);
                    break;
                }
                Err(TransferError::Cancelled) => {
                    if shared.stop.load(Ordering::Acquire) {
                        break;
                    }
                    let mut buf = completion.buffer;
                    buf.clear();
                    buf.set_requested_len(buf_len);
                    ep_in.submit(buf);
                }
                Err(TransferError::Stall) => {
                    ep_in.cancel_all();
                    let _ = ep_in.clear_halt().wait();
                    while ep_in.pending() < IN_QUEUE_DEPTH {
                        let buf = ep_in.allocate(buf_len);
                        ep_in.submit(buf);
                    }
                }
                Err(err) => {
                    let msg = err.to_string();
                    fail_all_channels(&shared, || {
                        TransportError::Io(io::Error::other(msg.clone()))
                    });
                    break;
                }
            }
        }
        ep_in.cancel_all();
    })
}

fn dispatch_packet(shared: &SharedDevice, packet: DecodedPacket, host_time: Duration) {
    match packet {
        DecodedPacket::Frame {
            channel,
            echo_id,
            origin,
            frame,
            hw_timestamp_us,
        } => {
            let state = shared.channels.lock().unwrap().get(&channel).cloned();
            if let Some(state) = state {
                let mut inbox = state.inbox.lock().unwrap();
                if origin == Origin::OwnEcho {
                    inbox.echoes.release(echo_id);
                }
                let hw_ts = inbox.hw_timestamp.then_some(hw_timestamp_us).flatten();
                let mut unwrapper = std::mem::take(&mut inbox.unwrapper);
                let rec = gs_usb::into_reception(origin, frame, hw_ts, &mut unwrapper, host_time);
                inbox.unwrapper = unwrapper;
                if inbox.queue.len() >= MAX_CHANNEL_QUEUE {
                    inbox.queue.pop_front();
                }
                inbox.queue.push_back(rec);
                state.wake.notify_all();
            }
        }
        DecodedPacket::BusOff { channel } => {
            let state = shared.channels.lock().unwrap().get(&channel).cloned();
            if let Some(state) = state {
                let mut inbox = state.inbox.lock().unwrap();
                inbox.error = Some(TransportError::BusOff);
                state.wake.notify_all();
            }
        }
        DecodedPacket::ErrorFrame { .. } => {}
    }
}

fn fail_all_channels(shared: &SharedDevice, make_err: impl Fn() -> TransportError) {
    let states: Vec<Arc<ChannelState>> =
        shared.channels.lock().unwrap().values().cloned().collect();
    for state in states {
        let mut inbox = state.inbox.lock().unwrap();
        if inbox.error.is_none() {
            inbox.error = Some(make_err());
        }
        state.wake.notify_all();
    }
}

fn transfer_error(err: TransferError) -> TransportError {
    match err {
        TransferError::Disconnected => TransportError::Disconnected,
        TransferError::Cancelled => TransportError::Timeout,
        other => TransportError::Io(io::Error::from(other)),
    }
}

fn open_or_reuse_device(selected: &Interface) -> Result<Arc<SharedDevice>, TransportError> {
    let mut registry = active_devices().lock().unwrap();
    if let Some(existing) = registry.get(&selected.instance_id).and_then(Weak::upgrade) {
        return Ok(existing);
    }

    let dev = nusb::list_devices()
        .wait()
        .map_err(|e| TransportError::Io(nusb_io_error(e)))?
        .find(|d| instance_key(d) == selected.instance_id)
        .ok_or(TransportError::Disconnected)?;

    let usb_interface = open_gs_usb_interface(&dev)?;
    let (ep_in_addr, ep_out_addr) = find_bulk_endpoints(&usb_interface)?;
    let (device_config, bt_const) = probe_usb_interface(&usb_interface)?;
    let ep_in = usb_interface
        .endpoint::<Bulk, In>(ep_in_addr)
        .map_err(|e| TransportError::Io(nusb_io_error(e)))?;
    let ep_out = usb_interface
        .endpoint::<Bulk, Out>(ep_out_addr)
        .map_err(|e| TransportError::Io(nusb_io_error(e)))?;
    let interface_number = usb_interface.interface_number();

    let shared = Arc::new(SharedDevice {
        instance_id: selected.instance_id.clone(),
        usb_interface,
        interface_number,
        in_endpoint: Mutex::new(Some(ep_in)),
        out_endpoint: Mutex::new(ep_out),
        device_config,
        bt_const,
        channels: Mutex::new(HashMap::new()),
        stop: AtomicBool::new(false),
        reader: Mutex::new(None),
    });

    registry.insert(selected.instance_id.clone(), Arc::downgrade(&shared));
    Ok(shared)
}

pub struct Connection {
    device: Arc<SharedDevice>,
    channel: u8,
    state: Arc<ChannelState>,
    interface: Interface,
}

impl Connection {
    /// Open a `gs_usb` interface by name using the default 1 Mbps Classic CAN config.
    pub fn open_name(name: &str) -> Result<Self, TransportError> {
        Self::open_name_with(name, &OpenConfig::default())
    }

    /// Open a `gs_usb` interface by name with explicit bitrate or bit timing.
    pub fn open_name_with(name: &str, config: &OpenConfig) -> Result<Self, TransportError> {
        let link = interfaces()?
            .into_iter()
            .find(|i| i.name == name)
            .ok_or(TransportError::Disconnected)?;
        Self::open_with(&link, config)
    }

    /// Open a `gs_usb` interface using the default 1 Mbps Classic CAN config.
    pub fn open(selected: &Interface) -> Result<Self, TransportError> {
        Self::open_with(selected, &OpenConfig::default())
    }

    /// Open a `gs_usb` interface with validated arbitration and optional FD data timings.
    pub fn open_with(selected: &Interface, config: &OpenConfig) -> Result<Self, TransportError> {
        if !selected.up {
            return Err(match &selected.probe_error {
                Some(reason) => TransportError::Io(io::Error::other(reason.clone())),
                None => TransportError::Disconnected,
            });
        }
        let device = open_or_reuse_device(selected)?;
        let channel = selected.channel;
        if usize::from(channel) >= usize::from(device.device_config.channel_count) {
            return Err(TransportError::Disconnected);
        }

        let resolved = gs_usb::resolve_timings(&device.bt_const, config)?;
        let fd_active = resolved.data.is_some();
        let hw_ts = device.bt_const.supports_hw_timestamp();

        let state = Arc::new(ChannelState::new(hw_ts));
        {
            let mut map = device.channels.lock().unwrap();
            if map.contains_key(&channel) {
                return Err(TransportError::Io(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("channel {} is already open", selected.name),
                )));
            }
            map.insert(channel, Arc::clone(&state));
        }

        let start_result = (|| -> Result<(), TransportError> {
            let _ = control_out(
                &device.usb_interface,
                BREQ_MODE,
                u16::from(channel),
                &gs_usb::encode_mode(MODE_RESET, 0),
            );
            control_out(
                &device.usb_interface,
                BREQ_BITTIMING,
                u16::from(channel),
                &gs_usb::encode_bit_timing(resolved.nominal),
            )?;
            if let Some(data_timing) = resolved.data {
                control_out(
                    &device.usb_interface,
                    BREQ_DATA_BITTIMING,
                    u16::from(channel),
                    &gs_usb::encode_bit_timing(data_timing),
                )?;
            }
            // Start the Bulk-IN reader after channel reset/timing setup and before
            // MODE_START so initial frames/echoes are captured without racing reset.
            device.ensure_reader();
            let flags = gs_usb::start_flags(device.bt_const.features, fd_active);
            control_out(
                &device.usb_interface,
                BREQ_MODE,
                u16::from(channel),
                &gs_usb::encode_mode(MODE_START, flags),
            )?;
            Ok(())
        })();

        if let Err(err) = start_result {
            let last_channel = {
                let mut map = device.channels.lock().unwrap();
                map.remove(&channel);
                map.is_empty()
            };
            if last_channel {
                device.stop_reader();
                active_devices().lock().unwrap().remove(&device.instance_id);
            }
            return Err(err);
        }

        let mut active_interface = selected.clone();
        active_interface.fd = fd_active;
        active_interface.brs = fd_active;
        active_interface.bitrate = Some(u64::from(resolved.nominal_bitrate));
        active_interface.data_bitrate = resolved.data_bitrate.map(u64::from);
        if let Some(timing) = active_interface.timing.as_mut() {
            timing.current = Some(resolved.nominal);
            timing.data_current = resolved.data;
        }

        Ok(Self {
            device,
            channel,
            state,
            interface: active_interface,
        })
    }

    pub fn interface(&self) -> &Interface {
        &self.interface
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = control_out(
            &self.device.usb_interface,
            BREQ_MODE,
            u16::from(self.channel),
            &gs_usb::encode_mode(MODE_RESET, 0),
        );
        let last_channel = {
            let mut map = self.device.channels.lock().unwrap();
            map.remove(&self.channel);
            map.is_empty()
        };
        if last_channel {
            self.device.stop_reader();
            active_devices()
                .lock()
                .unwrap()
                .remove(&self.device.instance_id);
        }
    }
}

fn take_error(inbox: &mut Inbox) -> Option<TransportError> {
    match inbox.error.take() {
        Some(TransportError::Disconnected) => {
            // Keep Disconnected sticky so subsequent calls report it too.
            inbox.error = Some(TransportError::Disconnected);
            Some(TransportError::Disconnected)
        }
        other => other,
    }
}

impl Channel for Connection {
    fn validate_transmit(&self, frame: &Frame) -> Result<(), TransportError> {
        gs_usb::validate_transmit(frame, self.interface.fd, self.interface.brs)
    }

    fn send(&mut self, frame: &Frame, deadline: Instant) -> Result<(), TransportError> {
        self.validate_transmit(frame)?;

        let echo_id = {
            let mut inbox = self.state.inbox.lock().unwrap();
            loop {
                if let Some(err) = take_error(&mut inbox) {
                    return Err(err);
                }
                if let Some(id) = inbox.echoes.allocate() {
                    break id;
                }
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    return Err(TransportError::Unacknowledged);
                };
                let (guard, timeout) = self.state.wake.wait_timeout(inbox, remaining).unwrap();
                inbox = guard;
                if timeout.timed_out() {
                    if let Some(err) = take_error(&mut inbox) {
                        return Err(err);
                    }
                    if let Some(id) = inbox.echoes.allocate() {
                        break id;
                    }
                    return Err(TransportError::Unacknowledged);
                }
            }
        };

        let bytes = gs_usb::encode_tx_frame(
            self.channel,
            echo_id,
            frame,
            self.device.bt_const.requires_lpc546xx_quirk(),
        );
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or(Duration::from_millis(1));

        let result = {
            let mut ep_out = self.device.out_endpoint.lock().unwrap();
            ep_out
                .transfer_blocking(Buffer::from(bytes), remaining)
                .status
        };

        if let Err(err) = result {
            let mut inbox = self.state.inbox.lock().unwrap();
            inbox.echoes.release(echo_id);
            return Err(match err {
                TransferError::Disconnected => {
                    inbox.error = Some(TransportError::Disconnected);
                    TransportError::Disconnected
                }
                TransferError::Cancelled => TransportError::Unacknowledged,
                other => TransportError::Io(io::Error::from(other)),
            });
        }
        Ok(())
    }

    fn try_receive(&mut self) -> Result<Option<Reception>, TransportError> {
        let mut inbox = self.state.inbox.lock().unwrap();
        if let Some(rec) = inbox.queue.pop_front() {
            return Ok(Some(rec));
        }
        if let Some(err) = take_error(&mut inbox) {
            return Err(err);
        }
        Ok(None)
    }

    fn receive(&mut self, deadline: Instant) -> Result<Reception, TransportError> {
        let mut inbox = self.state.inbox.lock().unwrap();
        loop {
            if let Some(rec) = inbox.queue.pop_front() {
                return Ok(rec);
            }
            if let Some(err) = take_error(&mut inbox) {
                return Err(err);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(TransportError::Timeout);
            };
            let (guard, timeout) = self.state.wake.wait_timeout(inbox, remaining).unwrap();
            inbox = guard;
            if timeout.timed_out() {
                if let Some(rec) = inbox.queue.pop_front() {
                    return Ok(rec);
                }
                if let Some(err) = take_error(&mut inbox) {
                    return Err(err);
                }
                return Err(TransportError::Timeout);
            }
        }
    }
}
