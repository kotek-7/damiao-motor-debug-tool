//! Offline inspection and virtual CAN diagnostics for DAMIAO motors.
#[cfg(all(feature = "gui", target_os = "linux"))]
mod desktop;
#[cfg(feature = "gui")]
mod gui;
mod raw;
#[cfg(any(target_os = "linux", feature = "gui"))]
mod simulator;
use can::{Frame, Id, StandardId};
use clap::{Args, Parser, Subcommand, ValueEnum};
use dm_motor::{CurrentBandwidth, Motor};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    version,
    about = "Inspect DAMIAO CAN captures and diagnose virtual CAN devices"
)]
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
    #[cfg(target_os = "linux")]
    /// List CAN interfaces and their capabilities.
    #[command(after_help = "Example: dm-tool interfaces --details")]
    Interfaces {
        /// Also show the link kind and configured bit rates.
        #[arg(long)]
        details: bool,
    },
    #[cfg(target_os = "linux")]
    /// Run the motor peer on a virtual CAN link.
    #[command(after_help = "Example: dm-tool simulate-vcan vcan0 --distinct-masters")]
    SimulateVcan {
        /// Virtual CAN link name.
        name: String,
        /// Assign separate response IDs to the two simulated motors.
        #[arg(long)]
        distinct_masters: bool,
    },
    #[cfg(target_os = "linux")]
    /// Submit one frame to a virtual CAN link.
    #[command(after_help = "Example: dm-tool send-vcan vcan0 std 123 classic 2 00FF")]
    SendVcan {
        /// Virtual CAN link name.
        name: String,
        #[command(flatten)]
        frame: FrameArgs,
    },
    #[cfg(target_os = "linux")]
    /// Play queued frames on a virtual CAN link.
    #[command(after_help = "Example: dm-tool queue-vcan vcan0 frames.txt 2 100")]
    QueueVcan {
        /// Virtual CAN link name.
        name: String,
        /// Text file with one frame per line: WIDTH ID KIND LENGTH [BYTES].
        path: String,
        /// Number of passes.
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        count: u32,
        /// Delay between frames in milliseconds (1 to 60000).
        #[arg(value_parser = clap::value_parser!(u64).range(1..=60000))]
        interval_ms: u64,
    },
    #[cfg(target_os = "linux")]
    /// Read a hexadecimal register on a virtual CAN link.
    #[command(after_help = "Example: dm-tool read-vcan vcan0 011 003 0E")]
    ReadVcan {
        /// Virtual CAN link name.
        name: String,
        #[command(flatten)]
        motor: MotorArgs,
        /// Register ID (hex).
        #[arg(value_parser = register_id)]
        rid: u8,
    },
    #[cfg(target_os = "linux")]
    /// Set and verify I_BW on a virtual CAN link.
    #[command(after_help = "Example: dm-tool set-bandwidth-vcan vcan0 011 003 1500")]
    SetBandwidthVcan {
        /// Virtual CAN link name.
        name: String,
        #[command(flatten)]
        motor: MotorArgs,
        /// Bandwidth value from 100 to 10000 (decimal).
        #[arg(value_parser = bandwidth)]
        input: CurrentBandwidth,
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

fn bandwidth(s: &str) -> Result<CurrentBandwidth, String> {
    s.parse()
        .ok()
        .and_then(CurrentBandwidth::new)
        .ok_or_else(|| "I_BW must be a finite decimal value from 100 to 10000".into())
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
        #[cfg(target_os = "linux")]
        Command::QueueVcan {
            name,
            path,
            count,
            interval_ms,
        } => raw::send_queue(
            name,
            path,
            *count,
            std::time::Duration::from_millis(*interval_ms),
        ),
        #[cfg(target_os = "linux")]
        Command::SendVcan { name, frame } => {
            use can::Channel;
            let frame = frame.frame()?;
            let mut bus = can::Connection::open_virtual(name).map_err(|e| e.to_string())?;
            bus.send(
                &frame,
                std::time::Instant::now() + std::time::Duration::from_millis(200),
            )
            .map_err(|e| e.to_string())?;
            println!("Submitted one frame on {name}");
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Command::SimulateVcan {
            name,
            distinct_masters,
        } => simulator::serve(name, *distinct_masters).map_err(|e| e.to_string()),
        #[cfg(target_os = "linux")]
        Command::SetBandwidthVcan { name, motor, input } => {
            let (motor, bandwidth) = (motor.motor(), *input);
            let mut bus = can::Connection::open_virtual(name).map_err(|e| e.to_string())?;
            let scan =
                dm_motor::Discovery::scan(&mut bus, true, |_| {}).map_err(|e| e.to_string())?;
            if !scan.is_unique_target(motor) {
                return Err("write address is absent or ambiguous".into());
            }
            let previous = dm_motor::Controller::simulated(bus)
                .set_current_bandwidth(
                    motor,
                    bandwidth,
                    std::time::Instant::now() + std::time::Duration::from_millis(600),
                    |_| {},
                )
                .map_err(|e| e.to_string())?;
            println!(
                "I_BW {} -> {} (readback verified)",
                f32::from_le_bytes(previous),
                bandwidth.value()
            );
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Command::ReadVcan { name, motor, rid } => {
            let read = motor.motor().read(*rid);
            let bus = can::Connection::open_virtual(name).map_err(|e| e.to_string())?;
            let value = dm_motor::Controller::simulated(bus)
                .read(
                    read,
                    std::time::Instant::now() + std::time::Duration::from_millis(200),
                    |_| {},
                )
                .map_err(|e| e.to_string())?;
            println!("value {}", hex(&value));
            Ok(())
        }
        #[cfg(feature = "gui")]
        Command::Gui { interface } => gui::launch(interface.clone()),
        #[cfg(all(feature = "gui", target_os = "linux"))]
        Command::Desktop { action } => desktop::run(action),
        #[cfg(target_os = "linux")]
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
