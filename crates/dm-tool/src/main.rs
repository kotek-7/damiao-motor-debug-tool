//! Configuration and diagnostics of DAMIAO motors over CAN.
#[cfg(all(feature = "gui", target_os = "linux"))]
mod desktop;
#[cfg(target_os = "linux")]
mod device_manager;
#[cfg(feature = "gui")]
mod gui;
mod raw;
#[cfg(any(target_os = "linux", feature = "gui"))]
mod simulator;
use can::{Frame, Id, StandardId};
use clap::{Args, Parser, Subcommand, ValueEnum};
use dm_motor::{Motor, Register};
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about = "Configure, drive and analyze DAMIAO motors over CAN")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct FrameArgs {
    /// Identifier width.
    width: raw::Width,
    /// Hexadecimal CAN identifier.
    id: String,
    /// Frame format.
    kind: raw::Kind,
    /// Decimal wire length in bytes (0 to 64).
    #[arg(value_parser = clap::value_parser!(u8).range(0..=64))]
    length: u8,
    /// Hexadecimal payload without spaces (empty for RTR).
    bytes: String,
}
impl FrameArgs {
    fn frame(&self) -> Result<Frame, String> {
        raw::frame(self.width, &self.id, self.kind, self.length, &self.bytes)
    }
}

#[derive(Args)]
struct MotorArgs {
    /// Motor CAN ID (hex).
    #[arg(value_parser = id)]
    esc: StandardId,
    /// Response CAN ID (hex).
    #[arg(value_parser = id)]
    master: StandardId,
}
impl MotorArgs {
    fn motor(&self) -> Motor {
        Motor {
            esc: self.esc,
            master: self.master,
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[derive(Args)]
struct OpenArgs {
    /// Bit rate in bit/s for opening a Windows gs_usb channel.
    #[cfg(target_os = "windows")]
    #[arg(long, default_value_t = 1_000_000, value_parser = clap::value_parser!(u32).range(1..=1_000_000))]
    bitrate: u32,
    /// Data phase bit rate in bit/s (enables CAN FD on supported gs_usb adapters).
    #[cfg(target_os = "windows")]
    #[arg(long, conflicts_with = "timing", value_parser = clap::value_parser!(u32).range(1..=8_000_000))]
    data_bitrate: Option<u32>,
    /// Arbitration bit timing in time quanta instead of --bitrate.
    #[cfg(target_os = "windows")]
    #[arg(long, value_name = "brp=N,prop-seg=N,phase-seg1=N,phase-seg2=N,sjw=N")]
    timing: Option<can::timing::Timing>,
    /// Data phase bit timing (enables CAN FD on supported gs_usb adapters).
    #[cfg(target_os = "windows")]
    #[arg(
        long,
        requires = "timing",
        value_name = "brp=N,prop-seg=N,phase-seg1=N,phase-seg2=N,sjw=N"
    )]
    data_timing: Option<can::timing::Timing>,
}

#[cfg(target_os = "windows")]
impl OpenArgs {
    fn to_config(&self) -> can::gs_usb::OpenConfig {
        can::gs_usb::OpenConfig {
            bitrate: self.bitrate,
            data_bitrate: self.data_bitrate,
            timing: self.timing,
            data_timing: self.data_timing,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Decode a captured status frame without opening a CAN interface.
    #[command(after_help = "Example: dm-tool feedback 002 1101234567892A35 011:002")]
    Feedback {
        /// Received standard CAN ID (hex).
        #[arg(value_parser = id)]
        rx_id: StandardId,
        /// Eight payload bytes as sixteen hexadecimal digits.
        bytes: String,
        /// Known motor and response ID pairs (hexadecimal).
        #[arg(required = true, value_name = "ESC_ID:MASTER_ID", value_parser = id_pair)]
        targets: Vec<Motor>,
    },
    /// Preview a register request and optionally verify a captured reply (hex).
    #[command(after_help = "Example: dm-tool read-register 011 003 0E")]
    ReadRegister {
        #[command(flatten)]
        motor: MotorArgs,
        /// Register ID (hex).
        #[arg(value_parser = register_id)]
        rid: u8,
        /// Captured response ID and payload to verify (hex).
        #[arg(num_args = 2, value_names = ["RX_ID", "RX_DATA"])]
        rx: Vec<String>,
    },
    /// Inspect a CAN frame without transmitting it.
    #[command(after_help = "Example: dm-tool preview-frame std 123 classic 2 00FF")]
    PreviewFrame(FrameArgs),
    #[cfg(feature = "gui")]
    /// Open the graphical diagnostics tool.
    #[command(after_help = "Example: dm-tool gui")]
    Gui {
        /// CAN link to select at startup.
        interface: Option<String>,
    },
    #[cfg(all(feature = "gui", target_os = "linux"))]
    /// Manage the application menu entry of the current user.
    #[command(after_help = "Example: dm-tool desktop install")]
    Desktop {
        #[command(subcommand)]
        action: desktop::Action,
    },
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    /// List CAN interfaces and their capabilities.
    #[command(after_help = "Example: dm-tool interfaces --details")]
    Interfaces {
        /// Also show the link kind and configured bit rates.
        #[arg(long)]
        details: bool,
    },
    #[cfg(target_os = "linux")]
    /// Start, stop and configure CAN links (requires root).
    #[command(after_help = "Example: sudo dm-tool link up can0 --bitrate 1000000")]
    Link {
        #[command(subcommand)]
        action: device_manager::Action,
    },
    #[cfg(target_os = "linux")]
    /// Run a simulated motor on a CAN link.
    #[command(
        alias = "simulate-vcan",
        after_help = "Example: dm-tool simulate vcan0 dm3520"
    )]
    Simulate {
        /// CAN link name.
        name: String,
        #[arg(value_enum, default_value = "shared")]
        profile: simulator::Profile,
    },
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    /// Send one frame.
    #[command(
        alias = "send-vcan",
        after_help = "Example: dm-tool send can0 std 123 classic 2 00FF"
    )]
    Send {
        /// CAN link name.
        name: String,
        #[command(flatten)]
        frame: FrameArgs,
        #[command(flatten)]
        open: OpenArgs,
    },
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    /// Send the frames listed in a file.
    #[command(
        alias = "queue-vcan",
        after_help = "Example: dm-tool queue can0 frames.txt 2 100"
    )]
    Queue {
        /// CAN link name.
        name: String,
        /// Text file with one frame per line: WIDTH ID KIND LENGTH [BYTES].
        path: String,
        /// Number of passes.
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        count: u32,
        /// Delay between frames in milliseconds (1 to 60000).
        #[arg(value_parser = clap::value_parser!(u64).range(1..=60000))]
        interval_ms: u64,
        #[command(flatten)]
        open: OpenArgs,
    },
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    /// Find motors with the IDs 00 to 7F.
    #[command(after_help = "Example: dm-tool discover can0")]
    Discover {
        /// CAN link name.
        name: String,
        #[command(flatten)]
        open: OpenArgs,
    },
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    /// Read one register.
    #[command(
        alias = "read-vcan",
        after_help = "Example: dm-tool read can0 01 00 0E"
    )]
    Read {
        /// CAN link name.
        name: String,
        #[command(flatten)]
        motor: MotorArgs,
        /// Register ID (hex).
        #[arg(value_parser = register_id)]
        rid: u8,
        #[command(flatten)]
        open: OpenArgs,
    },
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    /// Write one register and read it back.
    #[command(after_help = "Example: dm-tool write can0 01 00 18 1500")]
    Write {
        /// CAN link name.
        name: String,
        #[command(flatten)]
        motor: MotorArgs,
        /// Register ID (hex).
        #[arg(value_parser = register_id)]
        rid: u8,
        /// New value (decimal).
        #[arg(allow_negative_numbers = true)]
        value: String,
        #[command(flatten)]
        open: OpenArgs,
    },
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    /// Store all registers so that they survive a power cycle.
    #[command(after_help = "Example: dm-tool save can0 01 00")]
    Save {
        /// CAN link name.
        name: String,
        #[command(flatten)]
        motor: MotorArgs,
        #[command(flatten)]
        open: OpenArgs,
    },
}

fn digits(s: &str) -> &str {
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s)
}

fn hex_number(s: &str) -> Option<u16> {
    let digits = digits(s);
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}

fn id(s: &str) -> Result<StandardId, String> {
    hex_number(s)
        .and_then(StandardId::new)
        .ok_or_else(|| format!("invalid standard CAN ID: {s}"))
}

fn hex(bytes: &[u8]) -> String {
    hex::encode_upper(bytes)
}

fn register_id(s: &str) -> Result<u8, String> {
    hex_number(s)
        .and_then(|n| u8::try_from(n).ok())
        .ok_or_else(|| format!("invalid RID: {s}"))
}

fn id_pair(s: &str) -> Result<Motor, String> {
    let (esc, master) = s.split_once(':').ok_or("expected ESC_ID:MASTER_ID")?;
    Ok(Motor {
        esc: id(esc)?,
        master: id(master)?,
    })
}

fn value_text(rid: u8, raw: [u8; 4]) -> String {
    let bytes = hex(&raw);
    match Register::find(rid) {
        Some(register) => format!("{} {} ({bytes})", register.name, register.text(raw)),
        None => format!("RID {rid:02X} {bytes}"),
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn open_bus(name: &str, open: &OpenArgs) -> Result<can::Connection, String> {
    #[cfg(target_os = "linux")]
    {
        let _ = open;
        can::Connection::open_name(name).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "windows")]
    {
        can::Connection::open_name_with(name, &open.to_config()).map_err(|e| e.to_string())
    }
}

/// Motors on a virtual link are other processes on this host.
#[cfg(any(target_os = "linux", target_os = "windows"))]
fn controller(
    name: &str,
    open: &OpenArgs,
) -> Result<dm_motor::Controller<can::Connection>, String> {
    let bus = open_bus(name, open)?;
    Ok(if bus.interface().virtual_can {
        dm_motor::Controller::simulated(bus)
    } else {
        dm_motor::Controller::new(bus)
    })
}

fn capture(rx_id: StandardId, raw: &str) -> Result<Frame, String> {
    let raw = digits(raw);
    if raw.len() > 16 {
        return Err("RX_DATA must contain 0 to 8 whole hex bytes".into());
    }
    let data = hex::decode(raw).map_err(|_| "RX_DATA must contain 0 to 8 whole hex bytes")?;
    Frame::classic(rx_id, &data).map_err(|err| err.to_string())
}

fn inspect(command: &Command) -> Result<(), String> {
    match command {
        Command::PreviewFrame(args) => {
            let frame = args.frame()?;
            println!(
                "{} {} {:?} DLC {} data {}",
                args.width.to_possible_value().unwrap().get_name(),
                args.id,
                frame.format(),
                frame.dlc(),
                hex(frame.data())
            );
            Ok(())
        }
        Command::Feedback {
            rx_id,
            bytes,
            targets,
        } => {
            let frame = capture(*rx_id, bytes)?;
            let f = dm_motor::Feedback::decode(&frame, targets).map_err(|err| {
                match err {
                    dm_motor::FeedbackError::UnsupportedFrame => {
                        "feedback requires an 8-byte standard Classic data frame"
                    }
                    dm_motor::FeedbackError::UnknownTarget => "no matching motor on this channel",
                    dm_motor::FeedbackError::AmbiguousTarget => {
                        "multiple motors share the master ID and low ESC ID bits"
                    }
                    dm_motor::FeedbackError::PossibleRegisterReply => {
                        "payload also matches a register reply"
                    }
                }
                .to_string()
            })?;
            println!(
                "ESC {:03X} state {:X} position {} velocity {} torque {} (raw) MOS {} °C winding {} °C",
                f.motor.esc.as_raw(),
                f.state,
                f.position,
                f.velocity,
                f.torque,
                f.mos_celsius,
                f.winding_celsius
            );
            Ok(())
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        Command::Queue {
            name,
            path,
            count,
            interval_ms,
            open,
        } => {
            let mut bus = open_bus(name, open)?;
            raw::send_queue_on(
                &mut bus,
                path,
                *count,
                std::time::Duration::from_millis(*interval_ms),
            )
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        Command::Send { name, frame, open } => {
            use can::Channel;
            let frame = frame.frame()?;
            let mut bus = open_bus(name, open)?;
            bus.send(
                &frame,
                std::time::Instant::now() + std::time::Duration::from_millis(200),
            )
            .map_err(|e| e.to_string())?;
            println!("Submitted one frame on {name}");
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Command::Simulate { name, profile } => {
            simulator::serve(name, *profile).map_err(|e| e.to_string())
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        Command::Discover { name, open } => {
            let mut bus = controller(name, open)?;
            let local_peers = bus.channel().interface().virtual_can;
            let scan = dm_motor::Discovery::scan(bus.channel(), local_peers, |_| {})
                .map_err(|e| e.to_string())?;
            for c in scan.candidates() {
                println!(
                    "ESC {:03X} Master {:03X}{}",
                    c.motor.esc.as_raw(),
                    c.motor.master.as_raw(),
                    if c.conflicting_rate {
                        " conflicting replies"
                    } else {
                        ""
                    }
                );
            }
            if scan.candidates().is_empty() {
                return Err("no motor replied".into());
            }
            Ok(())
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        Command::Read {
            name,
            motor,
            rid,
            open,
        } => {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
            let value = controller(name, open)?
                .read(motor.motor().read(*rid), deadline, |_| {})
                .map_err(|e| e.to_string())?;
            println!("{}", value_text(*rid, value));
            Ok(())
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        Command::Write {
            name,
            motor,
            rid,
            value,
            open,
        } => {
            let write = dm_motor::RegisterWrite::parse(*rid, value).map_err(|e| e.to_string())?;
            controller(name, open)?
                .write(motor.motor(), write, |_| {})
                .map_err(|e| e.to_string())?;
            println!("{}", value_text(*rid, write.raw()));
            Ok(())
        }
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        Command::Save { name, motor, open } => {
            controller(name, open)?
                .save(motor.motor(), |_| {})
                .map_err(|e| e.to_string())?;
            println!("Saved");
            Ok(())
        }
        #[cfg(feature = "gui")]
        Command::Gui { interface } => gui::launch(interface.clone()),
        #[cfg(all(feature = "gui", target_os = "linux"))]
        Command::Desktop { action } => desktop::run(action),
        #[cfg(target_os = "linux")]
        Command::Link { action } => device_manager::run(action),
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        Command::Interfaces { details } => {
            for link in can::interfaces().map_err(|e| e.to_string())? {
                print!(
                    "{} {} {} FD={} BRS={}",
                    link.index,
                    link.name,
                    if link.up { "UP" } else { "DOWN" },
                    link.fd,
                    link.brs
                );
                if *details {
                    let rate = |v: Option<u64>| {
                        v.map(|n| n.to_string()).unwrap_or_else(|| "unknown".into())
                    };
                    print!(
                        " kind={} bitrate={} data_bitrate={}",
                        link.kind.as_deref().unwrap_or("unknown"),
                        rate(link.bitrate),
                        rate(link.data_bitrate)
                    );
                    #[cfg(target_os = "windows")]
                    {
                        if let Some(driver) = &link.driver {
                            print!(" driver={driver}");
                        }
                        if let Some(identity) = &link.identity {
                            print!(" identity=\"{identity}\"");
                        }
                        if let Some(err) = &link.probe_error {
                            print!(" error=\"{err}\"");
                        }
                    }
                }
                println!();
            }
            Ok(())
        }
        Command::ReadRegister { motor, rid, rx } => {
            let read = motor.motor().read(*rid);
            let request = read.request();
            let id_number = match request.id() {
                Id::Standard(id) => u32::from(id.as_raw()),
                Id::Extended(id) => id.as_raw(),
            };
            let value = if let [rx_id, raw] = rx.as_slice() {
                let frame = capture(id(rx_id)?, raw)?;
                let value = read
                    .reply_value(&frame)
                    .ok_or("capture does not match this register read")?;
                Some(value)
            } else {
                None
            };
            println!("request {id_number:03X}#{}", hex(request.data()));
            if let Some(value) = value {
                println!("value {}", hex(&value));
            }
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match inspect(&Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod windows_tests {
    use super::*;

    #[test]
    fn windows_cli_parses_open_args_and_excludes_linux_only_subcommands() {
        let parsed = Cli::try_parse_from(["dm-tool", "discover", "gsusb0"]).unwrap();
        assert!(matches!(
            parsed.command,
            Command::Discover { ref name, ref open }
                if name == "gsusb0"
                    && open.bitrate == 1_000_000
                    && open.data_bitrate.is_none()
                    && open.timing.is_none()
        ));

        let with_fd = Cli::try_parse_from([
            "dm-tool",
            "discover",
            "gsusb0",
            "--bitrate",
            "500000",
            "--data-bitrate",
            "2000000",
        ])
        .unwrap();
        assert!(matches!(
            with_fd.command,
            Command::Discover { ref open, .. }
                if open.bitrate == 500_000 && open.data_bitrate == Some(2_000_000)
        ));

        let with_timing = Cli::try_parse_from([
            "dm-tool",
            "read",
            "gsusb0",
            "01",
            "00",
            "0E",
            "--timing",
            "brp=3,prop-seg=6,phase-seg1=7,phase-seg2=2,sjw=1",
        ])
        .unwrap();
        assert!(matches!(
            with_timing.command,
            Command::Read { ref open, .. } if open.timing.is_some()
        ));

        assert!(Cli::try_parse_from(["dm-tool", "link", "up", "can0"]).is_err());
        assert!(Cli::try_parse_from(["dm-tool", "simulate", "vcan0"]).is_err());
        assert!(Cli::try_parse_from(["dm-tool", "desktop", "install"]).is_err());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn simulate_defaults_to_shared_and_accepts_alias_and_profiles() {
        let parsed = Cli::try_parse_from(["dm-tool", "simulate", "vcan0"]).unwrap();
        assert!(matches!(
            parsed.command,
            Command::Simulate {
                ref name,
                profile: simulator::Profile::Shared
            } if name == "vcan0"
        ));

        let alias = Cli::try_parse_from(["dm-tool", "simulate-vcan", "vcan1"]).unwrap();
        assert!(matches!(
            alias.command,
            Command::Simulate {
                ref name,
                profile: simulator::Profile::Shared
            } if name == "vcan1"
        ));

        for (arg, expected) in [
            ("shared", simulator::Profile::Shared),
            ("distinct", simulator::Profile::Distinct),
            ("dm3520", simulator::Profile::Dm3520),
            ("canopen", simulator::Profile::Canopen),
            ("v0", simulator::Profile::V0),
        ] {
            let parsed = Cli::try_parse_from(["dm-tool", "simulate-vcan", "vcan0", arg]).unwrap();
            assert!(matches!(
                parsed.command,
                Command::Simulate { profile, .. } if profile == expected
            ));
        }
    }
}
