use can::{ExtendedId, Frame, Id};
use clap::ValueEnum;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::time::Duration;

#[derive(Clone, Copy, ValueEnum)]
pub enum Width {
    /// 11-bit identifier
    Std,
    /// 29-bit identifier
    Ext,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Kind {
    /// Classic data frame
    Classic,
    /// Remote request
    Rtr,
    /// CAN FD
    Fd,
    /// CAN FD with bit rate switching
    Brs,
}

/// The declared wire length is independent of the number of supplied bytes.
/// Missing trailing bytes are zero. RTR only carries its requested length.
pub fn frame(width: Width, id: &str, kind: Kind, length: u8, hex: &str) -> Result<Frame, String> {
    let id = match width {
        Width::Std => Id::Standard(super::id(id)?),
        Width::Ext => {
            let s = super::digits(id);
            let n = u32::from_str_radix(s, 16)
                .ok()
                .filter(|_| s.bytes().all(|c| c.is_ascii_hexdigit()));
            Id::Extended(
                n.and_then(ExtendedId::new)
                    .ok_or("invalid extended CAN ID")?,
            )
        }
    };
    let length = usize::from(length);
    if length > 64 {
        return Err("wire length exceeds 64 bytes".into());
    }
    if matches!(kind, Kind::Rtr) && !hex.is_empty() {
        return Err("RTR must have an empty payload".into());
    }
    if hex.len() > length * 2 {
        return Err("payload exceeds the declared length".into());
    }
    let mut data = [0; 64];
    hex::decode_to_slice(hex, &mut data[..hex.len() / 2])
        .map_err(|_| "payload must contain whole hex bytes within the declared length")?;
    match kind {
        Kind::Classic => Frame::classic(id, &data[..length]),
        Kind::Rtr => Frame::remote(id, length),
        Kind::Fd => Frame::fd(id, &data[..length], false, false),
        Kind::Brs => Frame::fd(id, &data[..length], true, false),
    }
    .map_err(|e| e.to_string())
}

#[cfg(any(target_os = "linux", target_os = "windows", feature = "gui"))]
fn row(width: &str, id: &str, kind: &str, length: &str, hex: &str) -> Result<Frame, String> {
    frame(
        Width::from_str(width, false).map_err(|_| "ID width must be std or ext")?,
        id,
        Kind::from_str(kind, false).map_err(|_| "format must be classic, rtr, fd or brs")?,
        length.parse().map_err(|_| "invalid decimal wire length")?,
        hex,
    )
}

#[cfg(any(target_os = "linux", target_os = "windows", feature = "gui"))]
pub fn queue(text: &str) -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let parsed = match fields.as_slice() {
            [] => continue,
            [width, id, kind, len] => row(width, id, kind, len, ""),
            [width, id, kind, len, data] => row(width, id, kind, len, data),
            _ => Err("expected width ID format length [payload]".into()),
        };
        frames.push(parsed.map_err(|e| format!("line {}: {e}", i + 1))?);
    }
    if frames.is_empty() {
        return Err("queue is empty".into());
    }
    Ok(frames)
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub fn send_queue_on(
    bus: &mut can::Connection,
    path: &str,
    count: u32,
    interval: Duration,
) -> Result<(), String> {
    use can::Channel;
    use std::time::Instant;
    let frames = queue(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)?;
    for (i, frame) in frames.iter().enumerate() {
        bus.validate_transmit(frame)
            .map_err(|e| format!("row {}: {e}", i + 1))?;
    }
    for pass in 0..count {
        for (index, frame) in frames.iter().enumerate() {
            if pass != 0 || index != 0 {
                std::thread::sleep(interval);
            }
            bus.send(frame, Instant::now() + Duration::from_millis(200))
                .map_err(|e| format!("pass {} row {}: {e}", pass + 1, index + 1))?;
            println!("pass {} row {} submitted", pass + 1, index + 1);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn padding_lengths_and_identifiers() {
        for n in [0, 8, 12, 48, 64] {
            let f = row("ext", "1fffffff", "brs", &n.to_string(), "").unwrap();
            assert_eq!(f.data(), vec![0; n]);
        }
        assert_eq!(
            row("std", "7ff", "classic", "3", "FF00").unwrap().data(),
            [255, 0, 0]
        );
        assert_eq!(row("std", "0", "rtr", "8", "").unwrap().dlc(), 8);
        for args in [
            ["std", "800", "classic", "1", "00"],
            ["ext", "20000000", "fd", "12", ""],
            ["std", "1", "fd", "9", ""],
            ["std", "1", "rtr", "1", "11"],
            ["std", "1", "classic", "9", ""],
            ["std", "1", "classic", "1", "1234"],
            ["ext", "1", "fd", "64", "F"],
            ["ext", "1", "fd", "65", ""],
            ["ext", "+1", "fd", "0", ""],
            ["STD", "1", "classic", "0", ""],
            ["std", "1", "can", "0", ""],
        ] {
            assert!(
                row(args[0], args[1], args[2], args[3], args[4]).is_err(),
                "{args:?}"
            );
        }
    }
}
