//! Offline inspection and virtual CAN diagnostics for DAMIAO motors.
#[cfg(feature = "gui")]
mod gui;
mod raw;
#[cfg(any(target_os = "linux", feature = "gui"))]
mod simulator;
use can::{Frame, Id, StandardId};
use dm_motor::RegisterRead;
use std::{env, process::ExitCode};

const USAGE: &str = "usage: dm-tool gui [vcan-interface] (requires --features gui)\n       dm-tool queue-vcan <vcan-interface> <rows-file> <repeat-count> <interval-ms>\n       dm-tool preview-frame <std|ext> <ID> <classic|rtr|fd|brs> <length> <hex-bytes>\n       dm-tool send-vcan <vcan-interface> <std|ext> <ID> <classic|rtr|fd|brs> <length> <hex-bytes>\n       dm-tool interfaces [--details] (Linux)\n       dm-tool simulate-vcan <vcan-interface> [--distinct-masters]\n       dm-tool read-vcan <vcan-interface> <ESC_ID> <MASTER_ID> <RID>\n       dm-tool set-bandwidth-vcan <vcan-interface> <ESC_ID> <MASTER_ID> <decimal I_BW>\n       dm-tool feedback <RX_ID> <RX_DATA> <ESC_ID:MASTER_ID>...\n       dm-tool read-register <ESC_ID> <MASTER_ID> <RID> [<RX_ID> <RX_DATA>]\nIDs, RID and payload bytes are hexadecimal. RX_DATA is the captured Classic CAN payload without spaces.";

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
    bytes.iter().map(|b| format!("{b:02X}")).collect()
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
    if raw.len() > 16 || !raw.len().is_multiple_of(2) || !raw.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("RX_DATA must contain 0 to 8 whole hex bytes".into());
    }
    let data: Vec<_> = (0..raw.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&raw[i..i + 2], 16).expect("validated hex byte"))
        .collect();
    Frame::classic(id(rx_id)?, &data).map_err(|err| err.to_string())
}

fn inspect(args: &[String]) -> Result<(), String> {
    if let [cmd, width, id, kind, length, bytes] = args
        && cmd == "preview-frame"
    {
        let frame = raw::frame(width, id, kind, length, bytes)?;
        println!(
            "{} {} {:?} DLC {} data {}",
            width,
            id,
            frame.format(),
            frame.dlc(),
            hex(frame.data())
        );
        return Ok(());
    }
    if let [cmd, rx_id, bytes, targets @ ..] = args
        && cmd == "feedback"
        && !targets.is_empty()
    {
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
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    match args {
        [cmd, name, path, count, interval] if cmd == "queue-vcan" => {
            return raw::send_queue(name, path, count, interval);
        }
        [cmd, name, width, id, kind, length, bytes] if cmd == "send-vcan" => {
            use can::Channel;
            let frame = raw::frame(width, id, kind, length, bytes)?;
            let mut bus = can::Connection::open_virtual(name).map_err(|e| e.to_string())?;
            bus.send(
                &frame,
                std::time::Instant::now() + std::time::Duration::from_millis(200),
            )
            .map_err(|e| e.to_string())?;
            println!("Submitted one frame on {name}");
            return Ok(());
        }
        [cmd, name, rest @ ..]
            if cmd == "simulate-vcan" && (rest.is_empty() || rest == ["--distinct-masters"]) =>
        {
            return simulator::serve(name, !rest.is_empty()).map_err(|e| e.to_string());
        }
        [cmd, name, esc, master, input] if cmd == "set-bandwidth-vcan" => {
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
            return Ok(());
        }
        [cmd, name, esc, master, rid] if cmd == "read-vcan" => {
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
            return Ok(());
        }
        _ => {}
    }
    #[cfg(feature = "gui")]
    if let [cmd, rest @ ..] = args
        && cmd == "gui"
        && rest.len() <= 1
    {
        return gui::launch(rest.first().cloned());
    }
    #[cfg(target_os = "linux")]
    if args == ["interfaces"] || args == ["interfaces", "--details"] {
        for link in can::interfaces().map_err(|e| e.to_string())? {
            print!(
                "{} {} {} FD={} BRS={}",
                link.index,
                link.name,
                if link.up { "UP" } else { "DOWN" },
                link.fd,
                link.brs
            );
            if args.len() == 2 {
                let rate =
                    |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_else(|| "unknown".into());
                print!(
                    " kind={} bitrate={} data_bitrate={}",
                    link.kind.as_deref().unwrap_or("unknown"),
                    rate(link.bitrate),
                    rate(link.data_bitrate)
                );
            }
            println!();
        }
        return Ok(());
    }
    let [cmd, esc, master, rid, rx @ ..] = args else {
        return Err(USAGE.into());
    };
    if cmd != "read-register" || !matches!(rx.len(), 0 | 2) {
        return Err(USAGE.into());
    }
    let read = register(esc, master, rid)?;
    let request = read.request();
    let id_number = match request.id() {
        Id::Standard(id) => u32::from(id.as_raw()),
        Id::Extended(id) => id.as_raw(),
    };
    let value = if let [rx_id, raw] = rx {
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

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--version"] {
        println!("dm-tool {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args == ["--help"] {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match inspect(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}
