//! Offline inspection and virtual CAN diagnostics for DAMIAO motors.
#[cfg(feature = "gui")]
mod gui;
mod raw;
#[cfg(any(target_os = "linux", feature = "gui"))]
mod simulator;
use can::{Frame, Id, StandardId};
use clap::{Args, Parser, Subcommand};
use dm_motor::RegisterRead;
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
    /// Identifier width: std or ext.
    width: String,
    /// Hexadecimal CAN identifier.
    id: String,
    /// Frame format: classic, rtr, fd or brs.
    kind: String,
    /// Decimal wire length in bytes.
    length: String,
    /// Hexadecimal payload without spaces (empty for RTR).
    bytes: String,
}

#[derive(Subcommand)]
enum Command {
    /// Decode a captured status frame without opening a CAN interface.
    #[command(after_help = "Example: dm-tool feedback 002 1101234567892A35 011:002")]
    Feedback {
        /// Received standard CAN ID (hex).
        rx_id: String,
        /// Eight payload bytes as sixteen hexadecimal digits.
        bytes: String,
        /// Known motor and response ID pairs (hexadecimal).
        #[arg(required = true, value_name = "ESC_ID:MASTER_ID")]
        targets: Vec<String>,
    },
    /// Preview a register request and optionally verify a captured reply (hex).
    #[command(after_help = "Example: dm-tool read-register 011 003 0E")]
    ReadRegister {
        /// Motor CAN ID (hex).
        esc: String,
        /// Response CAN ID (hex).
        master: String,
        /// Register ID (hex).
        rid: String,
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
        /// Number of passes (decimal).
        count: String,
        /// Delay in milliseconds (decimal).
        interval_ms: String,
    },
    #[cfg(target_os = "linux")]
    /// Read a hexadecimal register on a virtual CAN link.
    #[command(after_help = "Example: dm-tool read-vcan vcan0 011 003 0E")]
    ReadVcan {
        /// Virtual CAN link name.
        name: String,
        /// Motor CAN ID (hex).
        esc: String,
        /// Response CAN ID (hex).
        master: String,
        /// Register ID (hex).
        rid: String,
    },
    #[cfg(target_os = "linux")]
    /// Set and verify I_BW on a virtual CAN link.
    #[command(after_help = "Example: dm-tool set-bandwidth-vcan vcan0 011 003 1500")]
    SetBandwidthVcan {
        /// Virtual CAN link name.
        name: String,
        /// Motor CAN ID (hex).
        esc: String,
        /// Response CAN ID (hex).
        master: String,
        /// Bandwidth value from 100 to 10000 (decimal).
        input: String,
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

fn register(esc: &str, master: &str, rid: &str) -> Result<RegisterRead, String> {
    Ok(RegisterRead {
        esc: id(esc)?,
        master: id(master)?,
        rid: hex_number(rid)
            .and_then(|n| u8::try_from(n).ok())
            .ok_or_else(|| format!("invalid RID: {rid}"))?,
    })
}

fn capture(rx_id: &str, raw: &str) -> Result<Frame, String> {
    let raw = digits(raw);
    if raw.len() > 16 {
        return Err("RX_DATA must contain 0 to 8 whole hex bytes".into());
    }
    let data = hex::decode(raw).map_err(|_| "RX_DATA must contain 0 to 8 whole hex bytes")?;
    Frame::classic(id(rx_id)?, &data).map_err(|err| err.to_string())
}

fn inspect(command: &Command) -> Result<(), String> {
    match command {
        Command::PreviewFrame(FrameArgs {
            width,
            id,
            kind,
            length,
            bytes,
        }) => {
            let frame = raw::frame(width, id, kind, length, bytes)?;
            println!(
                "{} {} {:?} DLC {} data {}",
                width,
                id,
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
            let frame = capture(rx_id, bytes)?;
            let motors = targets
                .iter()
                .map(|pair| {
                    let (esc, master) = pair.split_once(':').ok_or("expected ESC_ID:MASTER_ID")?;
                    Ok::<_, String>(dm_motor::Motor {
                        esc: id(esc)?,
                        master: id(master)?,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let f = dm_motor::Feedback::decode(&frame, &motors).map_err(|err| {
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
            interval_ms: interval,
        } => raw::send_queue(name, path, count, interval),
        #[cfg(target_os = "linux")]
        Command::SendVcan {
            name,
            frame:
                FrameArgs {
                    width,
                    id,
                    kind,
                    length,
                    bytes,
                },
        } => {
            use can::Channel;
            let frame = raw::frame(width, id, kind, length, bytes)?;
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
        Command::SetBandwidthVcan {
            name,
            esc,
            master,
            input,
        } => {
            let motor = dm_motor::Motor {
                esc: id(esc)?,
                master: id(master)?,
            };
            let bandwidth = input
                .parse::<f32>()
                .ok()
                .and_then(dm_motor::CurrentBandwidth::new)
                .ok_or("I_BW must be a finite decimal value from 100 to 10000")?;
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
        Command::ReadVcan {
            name,
            esc,
            master,
            rid,
        } => {
            let read = register(esc, master, rid)?;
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
        Command::ReadRegister {
            esc,
            master,
            rid,
            rx,
        } => {
            let read = register(esc, master, rid)?;
            let request = read.request();
            let id_number = match request.id() {
                Id::Standard(id) => u32::from(id.as_raw()),
                Id::Extended(id) => id.as_raw(),
            };
            let value = if let [rx_id, raw] = rx.as_slice() {
                let frame = capture(rx_id, raw)?;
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
