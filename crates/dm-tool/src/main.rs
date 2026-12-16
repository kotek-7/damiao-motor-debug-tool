//! Offline inspection of one legacy CAN register read.
#[cfg(feature = "gui")]
mod gui;
use can::{Frame, Id, StandardId};
use dm_motor::RegisterRead;
use std::{env, process::ExitCode};

const USAGE: &str = "usage: dm-tool gui [vcan-interface] (requires --features gui)\n       dm-tool interfaces (Linux)\n       dm-tool read-register <ESC_ID> <MASTER_ID> <RID> [<RX_ID> <RX_DATA>]\nAll values are hexadecimal. RX_DATA is the captured Classic CAN payload without spaces.";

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

fn inspect(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "gui")]
    if let [cmd, rest @ ..] = args
        && cmd == "gui"
        && rest.len() <= 1
    {
        return gui::launch(rest.first().cloned());
    }
    #[cfg(target_os = "linux")]
    if args == ["interfaces"] {
        for link in can::interfaces().map_err(|e| e.to_string())? {
            println!(
                "{} {} {} FD={} BRS={}",
                link.index,
                link.name,
                if link.up { "UP" } else { "DOWN" },
                link.fd,
                link.brs
            );
        }
        return Ok(());
    }
    let [cmd, esc, master, rid, rx @ ..] = args else {
        return Err(USAGE.into());
    };
    if cmd != "read-register" || !matches!(rx.len(), 0 | 2) {
        return Err(USAGE.into());
    }
    let read = RegisterRead {
        esc: id(esc)?,
        master: id(master)?,
        rid: hex_number(rid)
            .and_then(|n| u8::try_from(n).ok())
            .ok_or_else(|| format!("invalid RID: {rid}"))?,
    };
    let request = read.request();
    let id_number = match request.id() {
        Id::Standard(id) => u32::from(id.as_raw()),
        Id::Extended(id) => id.as_raw(),
    };
    let value = if let [rx_id, raw] = rx {
        let raw = digits(raw);
        if raw.len() > 16
            || !raw.len().is_multiple_of(2)
            || !raw.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("RX_DATA must contain 0 to 8 whole hex bytes".into());
        }
        let data: Vec<_> = (0..raw.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&raw[i..i + 2], 16).expect("validated hex byte"))
            .collect();
        let frame = Frame::classic(id(rx_id)?, &data).map_err(|err| err.to_string())?;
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
