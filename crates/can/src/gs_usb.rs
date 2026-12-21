//! OS-independent wire protocol and state helpers for `gs_usb` USB-CAN adapters
//! (candleLight, CANable, Geschwister Schneider and compatible devices).
//!
//! Field layouts, request codes, feature bits, and frame framing follow the
//! Linux kernel `drivers/net/can/usb/gs_usb.c` specification.

use crate::{
    ExtendedId, Format, Frame, Id, Origin, Reception, StandardId, TimeSource, Timestamp,
    TransportError,
    timing::{Limits, Timing},
};
use std::{io, time::Duration};

/// USB vendor request codes (`bRequest`).
pub const BREQ_HOST_FORMAT: u8 = 0;
pub const BREQ_BITTIMING: u8 = 1;
pub const BREQ_MODE: u8 = 2;
pub const BREQ_BT_CONST: u8 = 4;
pub const BREQ_DEVICE_CONFIG: u8 = 5;
pub const BREQ_DATA_BITTIMING: u8 = 10;
pub const BREQ_BT_CONST_EXT: u8 = 11;

/// Magic value sent with `BREQ_HOST_FORMAT` to declare little-endian host byte order.
pub const HOST_FORMAT_MAGIC: u32 = 0x0000_BEEF;

/// Mode values for `BREQ_MODE`.
pub const MODE_RESET: u32 = 0;
pub const MODE_START: u32 = 1;

/// Feature and start-mode bit flags.
pub const FEATURE_LISTEN_ONLY: u32 = 1 << 0;
pub const FEATURE_LOOP_BACK: u32 = 1 << 1;
pub const FEATURE_TRIPLE_SAMPLE: u32 = 1 << 2;
pub const FEATURE_ONE_SHOT: u32 = 1 << 3;
pub const FEATURE_HW_TIMESTAMP: u32 = 1 << 4;
pub const FEATURE_IDENTIFY: u32 = 1 << 5;
pub const FEATURE_USER_ID: u32 = 1 << 6;
pub const FEATURE_PAD_PKTS_TO_MAX_PKT_SIZE: u32 = 1 << 7;
pub const FEATURE_FD: u32 = 1 << 8;
/// Workaround for LPC546XX USB erratum USB.15 (host appends 1 zero byte to TX frames).
pub const FEATURE_REQ_USB_QUIRK_LPC546XX: u32 = 1 << 9;
pub const FEATURE_BT_CONST_EXT: u32 = 1 << 10;
pub const FEATURE_BERR_REPORTING: u32 = 1 << 12;

/// `gs_host_frame.echo_id` value for frames received from other bus nodes.
pub const RX_ECHO_ID: u32 = 0xFFFF_FFFF;

/// SocketCAN identifier flag bits carried in `gs_host_frame.can_id`.
pub const CAN_EFF_FLAG: u32 = 0x8000_0000;
pub const CAN_RTR_FLAG: u32 = 0x4000_0000;
pub const CAN_ERR_FLAG: u32 = 0x2000_0000;
pub const CAN_SFF_MASK: u32 = 0x0000_07FF;
pub const CAN_EFF_MASK: u32 = 0x1FFF_FFFF;
pub const CAN_ERR_BUSOFF: u32 = 0x0000_0040;

/// `gs_host_frame.flags` bit masks.
pub const FLAG_OVERFLOW: u8 = 1 << 0;
pub const FLAG_FD: u8 = 1 << 1;
pub const FLAG_BRS: u8 = 1 << 2;
pub const FLAG_ESI: u8 = 1 << 3;

/// Number of concurrent in-flight TX echo IDs per channel.
pub const MAX_ECHO_SLOTS: usize = 10;

pub const HEADER_SIZE: usize = 12;
pub const CLASSIC_PAYLOAD_SIZE: usize = 8;
pub const FD_PAYLOAD_SIZE: usize = 64;
pub const TIMESTAMP_SIZE: usize = 4;

const DLC_LENGTHS: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

/// USB (VID, PID) pairs matching the Linux `gs_usb` driver table.
pub const KNOWN_DEVICES: [(u16, u16); 5] = [
    (0x1D50, 0x606F), // Geschwister Schneider / CANable / candleLight
    (0x1209, 0x2323), // candleLight / CANable 2.0 / InterBiometrics
    (0x1CD2, 0x606F), // CES CANext FD
    (0x16D0, 0x10B8), // ABE CANdebugger FD
    (0x16D0, 0x0F30), // Xylanta Saint3
];

pub fn is_known_device(vid: u16, pid: u16) -> bool {
    KNOWN_DEVICES.contains(&(vid, pid))
}

/// Decoded `GS_USB_BREQ_DEVICE_CONFIG` response (12 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceConfig {
    pub channel_count: u8,
    pub sw_version: u32,
    pub hw_version: u32,
}

impl DeviceConfig {
    pub const WIRE_LEN: usize = 12;

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < Self::WIRE_LEN {
            return Err(format!(
                "gs_usb device config too short: {} bytes",
                bytes.len()
            ));
        }
        // `icount` is 0-based (0 means 1 channel). Cap to avoid absurd counts from corrupt replies.
        let channel_count = bytes[3].saturating_add(1).min(32);
        let sw_version = u32_le(bytes, 4);
        let hw_version = u32_le(bytes, 8);
        Ok(Self {
            channel_count,
            sw_version,
            hw_version,
        })
    }
}

/// Decoded `GS_USB_BREQ_BT_CONST` (40 bytes) or `GS_USB_BREQ_BT_CONST_EXT` (72 bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitTimingConst {
    pub features: u32,
    pub clock_hz: u32,
    pub nominal: Limits,
    pub data: Option<Limits>,
}

impl BitTimingConst {
    pub const BASE_LEN: usize = 40;
    pub const EXT_LEN: usize = 72;

    pub fn decode_base(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < Self::BASE_LEN {
            return Err(format!("gs_usb BT_CONST too short: {} bytes", bytes.len()));
        }
        let features = u32_le(bytes, 0);
        let clock_hz = u32_le(bytes, 4);
        let nominal = decode_limits(&bytes[8..40])?;
        Ok(Self {
            features,
            clock_hz,
            nominal,
            data: None,
        })
    }

    pub fn decode_ext(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < Self::EXT_LEN {
            return Err(format!(
                "gs_usb BT_CONST_EXT too short: {} bytes",
                bytes.len()
            ));
        }
        let mut base = Self::decode_base(&bytes[..Self::BASE_LEN])?;
        base.data = Some(decode_limits(&bytes[40..72])?);
        Ok(base)
    }

    pub fn supports_fd(&self) -> bool {
        self.features & FEATURE_FD != 0 && self.data.is_some()
    }

    pub fn supports_hw_timestamp(&self) -> bool {
        self.features & FEATURE_HW_TIMESTAMP != 0
    }

    pub fn supports_bt_const_ext(&self) -> bool {
        self.features & FEATURE_BT_CONST_EXT != 0
    }

    pub fn requires_lpc546xx_quirk(&self) -> bool {
        self.features & FEATURE_REQ_USB_QUIRK_LPC546XX != 0
    }
}

fn decode_limits(bytes: &[u8]) -> Result<Limits, String> {
    let tseg1_min = u32_le(bytes, 0);
    let tseg1_max = u32_le(bytes, 4);
    let tseg2_min = u32_le(bytes, 8);
    let tseg2_max = u32_le(bytes, 12);
    let sjw_max = u32_le(bytes, 16);
    let brp_min = u32_le(bytes, 20);
    let brp_max = u32_le(bytes, 24);
    let brp_inc = u32_le(bytes, 28);
    if tseg1_min > tseg1_max || tseg2_min > tseg2_max || brp_min > brp_max {
        return Err("gs_usb reported inverted bit timing bounds".into());
    }
    Ok(Limits {
        tseg1: tseg1_min..=tseg1_max,
        tseg2: tseg2_min..=tseg2_max,
        sjw_max,
        brp: brp_min..=brp_max,
        brp_inc: brp_inc.max(1),
    })
}

/// Encode `GS_USB_BREQ_HOST_FORMAT` payload (4 bytes LE).
pub fn encode_host_format() -> [u8; 4] {
    HOST_FORMAT_MAGIC.to_le_bytes()
}

/// Encode `GS_USB_BREQ_BITTIMING` or `GS_USB_BREQ_DATA_BITTIMING` payload (20 bytes LE).
pub fn encode_bit_timing(t: Timing) -> [u8; 20] {
    let mut out = [0u8; 20];
    for (i, v) in [t.prop_seg, t.phase_seg1, t.phase_seg2, t.sjw, t.brp]
        .into_iter()
        .enumerate()
    {
        out[i * 4..(i + 1) * 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// Encode `GS_USB_BREQ_MODE` payload (8 bytes LE).
pub fn encode_mode(mode: u32, flags: u32) -> [u8; 8] {
    let mut out = [0u8; 8];
    out[0..4].copy_from_slice(&mode.to_le_bytes());
    out[4..8].copy_from_slice(&flags.to_le_bytes());
    out
}

/// Compute `GS_CAN_MODE_START` flags from advertised features and whether FD is enabled.
///
/// `FEATURE_PAD_PKTS_TO_MAX_PKT_SIZE` is intentionally omitted (matching Linux
/// `gs_usb.c`) so devices send short packets on Bulk-IN and each frame completes
/// immediately without combining multiple Classic CAN frames into one read buffer.
pub fn start_flags(features: u32, fd: bool) -> u32 {
    let mut flags = 0u32;
    if features & FEATURE_HW_TIMESTAMP != 0 {
        flags |= FEATURE_HW_TIMESTAMP;
    }
    if fd && features & FEATURE_FD != 0 {
        flags |= FEATURE_FD;
    }
    flags
}

/// Encode a `can::Frame` into a `gs_host_frame` USB bulk-OUT buffer.
///
/// Classic CAN frames are 20 bytes and CAN FD frames are 76 bytes (matching
/// `struct gs_host_frame` in Linux `gs_usb.c`). Sending oversized packets
/// overflows the 24-byte RX buffer in Classic `candleLight_fw` / CANable
/// firmware. Only `FEATURE_REQ_USB_QUIRK_LPC546XX` adds a single trailing byte.
pub fn encode_tx_frame(channel: u8, echo_id: u32, frame: &Frame, lpc546xx_quirk: bool) -> Vec<u8> {
    let mut can_id = match frame.id() {
        Id::Standard(id) => u32::from(id.as_raw()) & CAN_SFF_MASK,
        Id::Extended(id) => (id.as_raw() & CAN_EFF_MASK) | CAN_EFF_FLAG,
    };
    let (flags, payload_len) = match frame.format() {
        Format::Classic => (0u8, CLASSIC_PAYLOAD_SIZE),
        Format::Remote => {
            can_id |= CAN_RTR_FLAG;
            (0u8, CLASSIC_PAYLOAD_SIZE)
        }
        Format::Fd { brs, esi } => {
            let mut f = FLAG_FD;
            if brs {
                f |= FLAG_BRS;
            }
            if esi {
                f |= FLAG_ESI;
            }
            (f, FD_PAYLOAD_SIZE)
        }
    };

    let total_len = HEADER_SIZE + payload_len + usize::from(lpc546xx_quirk);
    let mut buf = vec![0u8; total_len];
    buf[0..4].copy_from_slice(&echo_id.to_le_bytes());
    buf[4..8].copy_from_slice(&can_id.to_le_bytes());
    buf[8] = frame.dlc();
    buf[9] = channel;
    buf[10] = flags;
    buf[11] = 0;
    let data = frame.data();
    buf[HEADER_SIZE..HEADER_SIZE + data.len()].copy_from_slice(data);
    buf
}

/// Result of decoding one `gs_host_frame` packet from bulk-IN.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodedPacket {
    /// Normal CAN/CAN-FD frame received from the bus or echoed back after TX.
    Frame {
        channel: u8,
        echo_id: u32,
        origin: Origin,
        frame: Frame,
        hw_timestamp_us: Option<u32>,
    },
    /// CAN error frame indicating bus-off.
    BusOff { channel: u8 },
    /// Non-fatal CAN error frame (ignored by normal traffic consumers).
    ErrorFrame { channel: u8, can_id: u32 },
}

/// Decode one USB bulk-IN `gs_host_frame` packet.
pub fn decode_rx_packet(bytes: &[u8], hw_timestamp: bool) -> Result<DecodedPacket, String> {
    if bytes.len() < HEADER_SIZE {
        return Err(format!(
            "gs_usb packet shorter than header: {} B",
            bytes.len()
        ));
    }
    let echo_id = u32_le(bytes, 0);
    let can_id = u32_le(bytes, 4);
    let dlc = bytes[8];
    let channel = bytes[9];
    let flags = bytes[10];

    if can_id & CAN_ERR_FLAG != 0 {
        if can_id & CAN_ERR_BUSOFF != 0 {
            return Ok(DecodedPacket::BusOff { channel });
        }
        return Ok(DecodedPacket::ErrorFrame { channel, can_id });
    }

    let is_fd = flags & FLAG_FD != 0;
    let payload_cap = if is_fd {
        FD_PAYLOAD_SIZE
    } else {
        CLASSIC_PAYLOAD_SIZE
    };
    let data_len = if is_fd {
        *DLC_LENGTHS
            .get(usize::from(dlc))
            .ok_or_else(|| format!("invalid CAN FD DLC {dlc}"))?
    } else if can_id & CAN_RTR_FLAG != 0 {
        0
    } else {
        usize::from(dlc.min(8))
    };
    let ts_offset = HEADER_SIZE + payload_cap;
    let required = if hw_timestamp {
        ts_offset + TIMESTAMP_SIZE
    } else {
        HEADER_SIZE + data_len
    };
    if bytes.len() < required {
        return Err(format!(
            "gs_usb packet too short: {} B (need at least {} B)",
            bytes.len(),
            required
        ));
    }

    let id = if can_id & CAN_EFF_FLAG != 0 {
        Id::Extended(
            ExtendedId::new(can_id & CAN_EFF_MASK)
                .ok_or_else(|| format!("invalid extended CAN ID {can_id:#x}"))?,
        )
    } else {
        Id::Standard(
            StandardId::new((can_id & CAN_SFF_MASK) as u16)
                .ok_or_else(|| format!("invalid standard CAN ID {can_id:#x}"))?,
        )
    };

    let frame = if is_fd {
        let brs = flags & FLAG_BRS != 0;
        let esi = flags & FLAG_ESI != 0;
        Frame::fd(id, &bytes[HEADER_SIZE..HEADER_SIZE + data_len], brs, esi)
            .map_err(|e| e.to_string())?
    } else if can_id & CAN_RTR_FLAG != 0 {
        let len = usize::from(dlc.min(8));
        Frame::remote(id, len).map_err(|e| e.to_string())?
    } else {
        Frame::classic(id, &bytes[HEADER_SIZE..HEADER_SIZE + data_len])
            .map_err(|e| e.to_string())?
    };

    let hw_timestamp_us = hw_timestamp.then(|| u32_le(bytes, ts_offset));
    let origin = if echo_id == RX_ECHO_ID {
        Origin::Bus
    } else {
        Origin::OwnEcho
    };
    Ok(DecodedPacket::Frame {
        channel,
        echo_id,
        origin,
        frame,
        hw_timestamp_us,
    })
}

/// Unwrap the 32-bit microsecond hardware timer (~71.5 min period) into a
/// monotonically increasing `Duration` per channel.
#[derive(Clone, Debug, Default)]
pub struct TimestampUnwrapper {
    last: Option<u32>,
    high: u64,
}

impl TimestampUnwrapper {
    pub fn unwrap(&mut self, raw_us: u32) -> Duration {
        if let Some(prev) = self.last
            && raw_us < prev
        {
            self.high += 1u64 << 32;
        }
        self.last = Some(raw_us);
        Duration::from_micros(self.high | u64::from(raw_us))
    }
}

/// Convert a decoded frame into a `can::Reception`, preferring hardware timestamp
/// when present and falling back to a host-side monotonic/wall duration.
pub fn into_reception(
    origin: Origin,
    frame: Frame,
    hw_timestamp_us: Option<u32>,
    unwrapper: &mut TimestampUnwrapper,
    host_time: Duration,
) -> Reception {
    let timestamp = match hw_timestamp_us {
        Some(raw) => Some(Timestamp {
            time: unwrapper.unwrap(raw),
            source: TimeSource::Hardware,
        }),
        None => Some(Timestamp {
            time: host_time,
            source: TimeSource::Kernel,
        }),
    };
    Reception {
        origin,
        frame,
        timestamp,
    }
}

/// Connection parameters used when opening a `gs_usb` channel directly (Windows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenConfig {
    pub bitrate: u32,
    pub data_bitrate: Option<u32>,
    pub timing: Option<Timing>,
    pub data_timing: Option<Timing>,
}

impl Default for OpenConfig {
    fn default() -> Self {
        Self {
            bitrate: 1_000_000,
            data_bitrate: None,
            timing: None,
            data_timing: None,
        }
    }
}

/// Validated arbitration and optional data-phase bit timings ready to apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedTimings {
    pub nominal: Timing,
    pub data: Option<Timing>,
    pub nominal_bitrate: u32,
    pub data_bitrate: Option<u32>,
}

/// Resolve and validate `OpenConfig` against the hardware `BitTimingConst`
/// before starting the channel.
pub fn resolve_timings(
    bt: &BitTimingConst,
    config: &OpenConfig,
) -> Result<ResolvedTimings, TransportError> {
    let nominal = match config.timing {
        Some(t) => {
            t.check_hardware(&bt.nominal, bt.clock_hz).map_err(|msg| {
                TransportError::Io(io::Error::new(io::ErrorKind::InvalidInput, msg))
            })?;
            t
        }
        None => {
            let sp = crate::timing::default_sample_point(config.bitrate);
            crate::timing::calculate(bt.clock_hz, config.bitrate, sp, &bt.nominal).map_err(
                |msg| TransportError::Io(io::Error::new(io::ErrorKind::InvalidInput, msg)),
            )?
        }
    };

    let wants_fd = config.data_timing.is_some() || config.data_bitrate.is_some();
    let data = if wants_fd {
        if !bt.supports_fd() {
            return Err(TransportError::Unsupported(
                "CAN FD is not supported by this gs_usb adapter",
            ));
        }
        let limits = bt.data.as_ref().ok_or(TransportError::Unsupported(
            "data phase bit timing limits were not reported by this adapter",
        ))?;
        let t = match config.data_timing {
            Some(t) => {
                t.check_hardware(limits, bt.clock_hz).map_err(|msg| {
                    TransportError::Io(io::Error::new(io::ErrorKind::InvalidInput, msg))
                })?;
                t
            }
            None => {
                let rate = config.data_bitrate.unwrap_or(config.bitrate);
                let sp = crate::timing::default_sample_point(rate);
                crate::timing::calculate(bt.clock_hz, rate, sp, limits).map_err(|msg| {
                    TransportError::Io(io::Error::new(io::ErrorKind::InvalidInput, msg))
                })?
            }
        };
        Some(t)
    } else {
        None
    };

    let nominal_bitrate = nominal.bitrate(bt.clock_hz).round() as u32;
    let data_bitrate = data.map(|t| t.bitrate(bt.clock_hz).round() as u32);
    Ok(ResolvedTimings {
        nominal,
        data,
        nominal_bitrate,
        data_bitrate,
    })
}

/// Validate a frame against a `gs_usb` channel's active FD/BRS capability.
pub fn validate_transmit(frame: &Frame, fd: bool, brs: bool) -> Result<(), TransportError> {
    if let Format::Fd { brs: frame_brs, .. } = frame.format() {
        if !fd {
            return Err(TransportError::Unsupported(
                "link does not support CAN FD frames",
            ));
        }
        if frame_brs && !brs {
            return Err(TransportError::Unsupported(
                "link does not have a confirmed CAN FD data bit rate for BRS",
            ));
        }
    }
    Ok(())
}

/// Tracks in-flight TX echo IDs (`0..MAX_ECHO_SLOTS`) for one channel.
#[derive(Debug)]
pub struct EchoTracker {
    in_flight: [bool; MAX_ECHO_SLOTS],
    next: usize,
}

impl Default for EchoTracker {
    fn default() -> Self {
        Self {
            in_flight: [false; MAX_ECHO_SLOTS],
            next: 0,
        }
    }
}

impl EchoTracker {
    /// Reserve a free echo ID, or `None` if all slots are awaiting bus ACK.
    pub fn allocate(&mut self) -> Option<u32> {
        for offset in 0..MAX_ECHO_SLOTS {
            let slot = (self.next + offset) % MAX_ECHO_SLOTS;
            if !self.in_flight[slot] {
                self.in_flight[slot] = true;
                self.next = (slot + 1) % MAX_ECHO_SLOTS;
                return Some(slot as u32);
            }
        }
        None
    }

    /// Release a slot when its echo returns (or when a bulk-OUT submission fails).
    pub fn release(&mut self, echo_id: u32) {
        if let Some(slot) = self.in_flight.get_mut(echo_id as usize) {
            *slot = false;
        }
    }

    pub fn clear(&mut self) {
        self.in_flight = [false; MAX_ECHO_SLOTS];
    }
}

fn u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bt_const(fd: bool) -> BitTimingConst {
        BitTimingConst {
            features: FEATURE_HW_TIMESTAMP
                | FEATURE_PAD_PKTS_TO_MAX_PKT_SIZE
                | if fd {
                    FEATURE_FD | FEATURE_BT_CONST_EXT
                } else {
                    0
                },
            clock_hz: 48_000_000,
            nominal: Limits {
                tseg1: 1..=16,
                tseg2: 1..=8,
                sjw_max: 4,
                brp: 1..=1024,
                brp_inc: 1,
            },
            data: fd.then_some(Limits {
                tseg1: 1..=16,
                tseg2: 1..=8,
                sjw_max: 4,
                brp: 1..=32,
                brp_inc: 1,
            }),
        }
    }

    #[test]
    fn known_vid_pid_and_control_payloads_match_gs_usb_spec() {
        assert!(is_known_device(0x1D50, 0x606F));
        assert!(is_known_device(0x1209, 0x2323));
        assert!(!is_known_device(0x1234, 0x5678));

        assert_eq!(encode_host_format(), [0xEF, 0xBE, 0x00, 0x00]);
        assert_eq!(
            encode_mode(MODE_START, FEATURE_HW_TIMESTAMP | FEATURE_FD),
            [1, 0, 0, 0, 0x10, 0x01, 0, 0]
        );
        let t = Timing {
            brp: 3,
            prop_seg: 6,
            phase_seg1: 7,
            phase_seg2: 2,
            sjw: 1,
        };
        assert_eq!(
            encode_bit_timing(t),
            [
                6, 0, 0, 0, // prop_seg
                7, 0, 0, 0, // phase_seg1
                2, 0, 0, 0, // phase_seg2
                1, 0, 0, 0, // sjw
                3, 0, 0, 0, // brp
            ]
        );
    }

    #[test]
    fn device_config_and_bt_const_ext_decode_wire_bytes() {
        let cfg = DeviceConfig::decode(&[0, 0, 0, 1, 2, 0, 0, 0, 1, 0, 0, 0]).unwrap();
        assert_eq!(cfg.channel_count, 2);
        assert_eq!((cfg.sw_version, cfg.hw_version), (2, 1));
        assert!(DeviceConfig::decode(&[0; 11]).is_err());

        let mut ext = Vec::with_capacity(72);
        for v in [
            FEATURE_FD | FEATURE_HW_TIMESTAMP | FEATURE_BT_CONST_EXT,
            80_000_000,
            1,
            16,
            1,
            8,
            4,
            1,
            1024,
            1,
            // Data phase
            1,
            16,
            1,
            8,
            4,
            1,
            32,
            1,
        ] {
            ext.extend_from_slice(&v.to_le_bytes());
        }
        let parsed = BitTimingConst::decode_ext(&ext).unwrap();
        assert!(parsed.supports_fd());
        assert!(parsed.supports_hw_timestamp());
        assert_eq!(parsed.clock_hz, 80_000_000);
        assert_eq!(parsed.nominal.tseg1, 1..=16);
        assert_eq!(parsed.data.as_ref().unwrap().brp, 1..=32);
    }

    #[test]
    fn classic_rtr_extended_and_fd_frames_round_trip_with_timestamps_and_quirk() {
        // start_flags must NOT enable PAD_PKTS_TO_MAX_PKT_SIZE so Classic RX stays short-packet delimited
        let classic_bt = sample_bt_const(false);
        assert_eq!(
            start_flags(classic_bt.features, false),
            FEATURE_HW_TIMESTAMP
        );
        assert!(!classic_bt.requires_lpc546xx_quirk());

        // Classic standard data frame: always 20 bytes on wire (never padded to 32/64 B)
        let frame = Frame::classic(StandardId::new(0x123).unwrap(), &[0xAA, 0xBB, 0xCC]).unwrap();
        let tx = encode_tx_frame(1, 4, &frame, false);
        assert_eq!(tx.len(), 20);
        assert_eq!(&tx[0..4], &4u32.to_le_bytes());
        assert_eq!(&tx[4..8], &0x123u32.to_le_bytes());
        assert_eq!(tx[8], 3);
        assert_eq!(tx[9], 1);
        assert_eq!(tx[10], 0);

        // LPC546XX USB erratum quirk appends exactly 1 byte
        let tx_quirk = encode_tx_frame(1, 4, &frame, true);
        assert_eq!(tx_quirk.len(), 21);
        assert_eq!(tx_quirk[20], 0);

        let mut rx_classic = tx.clone();
        rx_classic.extend_from_slice(&1_234_567u32.to_le_bytes());
        assert_eq!(
            decode_rx_packet(&rx_classic, true).unwrap(),
            DecodedPacket::Frame {
                channel: 1,
                echo_id: 4,
                origin: Origin::OwnEcho,
                frame: frame.clone(),
                hw_timestamp_us: Some(1_234_567),
            }
        );

        // Extended RTR from bus
        let rtr = Frame::remote(ExtendedId::new(0x0123_4567).unwrap(), 5).unwrap();
        let tx_rtr = encode_tx_frame(0, RX_ECHO_ID, &rtr, false);
        assert_eq!(tx_rtr.len(), 20);
        assert_eq!(
            decode_rx_packet(&tx_rtr, false).unwrap(),
            DecodedPacket::Frame {
                channel: 0,
                echo_id: RX_ECHO_ID,
                origin: Origin::Bus,
                frame: rtr,
                hw_timestamp_us: None,
            }
        );

        // CAN FD 12-byte frame with BRS + ESI + HW timestamp at offset 76..80
        let fd_payload = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let fd = Frame::fd(StandardId::new(0x200).unwrap(), &fd_payload, true, true).unwrap();
        let mut tx_fd = encode_tx_frame(0, RX_ECHO_ID, &fd, false);
        assert_eq!(tx_fd.len(), 76);
        tx_fd.extend_from_slice(&9_999_999u32.to_le_bytes());
        assert_eq!(
            decode_rx_packet(&tx_fd, true).unwrap(),
            DecodedPacket::Frame {
                channel: 0,
                echo_id: RX_ECHO_ID,
                origin: Origin::Bus,
                frame: fd,
                hw_timestamp_us: Some(9_999_999),
            }
        );
    }

    #[test]
    fn error_frames_classify_bus_off_and_unwrap_handles_32bit_rollover() {
        let mut pkt = vec![0u8; 20];
        pkt[0..4].copy_from_slice(&RX_ECHO_ID.to_le_bytes());
        pkt[4..8].copy_from_slice(&(CAN_ERR_FLAG | CAN_ERR_BUSOFF).to_le_bytes());
        pkt[9] = 2;
        assert_eq!(
            decode_rx_packet(&pkt, false).unwrap(),
            DecodedPacket::BusOff { channel: 2 }
        );

        pkt[4..8].copy_from_slice(&(CAN_ERR_FLAG | 0x0000_0004).to_le_bytes());
        assert!(matches!(
            decode_rx_packet(&pkt, false).unwrap(),
            DecodedPacket::ErrorFrame { channel: 2, .. }
        ));

        let mut unwrapper = TimestampUnwrapper::default();
        let t1 = unwrapper.unwrap(u32::MAX - 500);
        let t2 = unwrapper.unwrap(500);
        assert!(t2 > t1);
        assert_eq!(t2 - t1, Duration::from_micros(1001));
    }

    #[test]
    fn resolve_timings_validates_limits_and_fd_capability() {
        let classic = sample_bt_const(false);
        let ok = resolve_timings(&classic, &OpenConfig::default()).unwrap();
        assert_eq!(ok.nominal_bitrate, 1_000_000);
        assert!(ok.data.is_none());

        let fd_req = OpenConfig {
            bitrate: 1_000_000,
            data_bitrate: Some(2_000_000),
            ..Default::default()
        };
        assert!(matches!(
            resolve_timings(&classic, &fd_req),
            Err(TransportError::Unsupported(_))
        ));

        let fd_dev = sample_bt_const(true);
        let ok_fd = resolve_timings(&fd_dev, &fd_req).unwrap();
        assert_eq!(ok_fd.nominal_bitrate, 1_000_000);
        assert_eq!(ok_fd.data_bitrate, Some(2_000_000));

        let bad_timing = OpenConfig {
            timing: Some(Timing {
                brp: 9999,
                prop_seg: 6,
                phase_seg1: 7,
                phase_seg2: 2,
                sjw: 1,
            }),
            ..Default::default()
        };
        assert!(resolve_timings(&classic, &bad_timing).is_err());
    }

    #[test]
    fn echo_tracker_allocates_and_releases_slots() {
        let mut tracker = EchoTracker::default();
        let mut ids = Vec::new();
        for _ in 0..MAX_ECHO_SLOTS {
            ids.push(tracker.allocate().unwrap());
        }
        assert!(tracker.allocate().is_none());
        tracker.release(ids[3]);
        assert_eq!(tracker.allocate(), Some(ids[3]));
    }
}
