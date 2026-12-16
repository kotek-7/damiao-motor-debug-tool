use can::{ExtendedId, Frame, Id};

/// The declared wire length is independent of the number of supplied bytes.
/// Missing trailing bytes are zero. RTR only carries its requested length.
pub fn frame(width: &str, id: &str, kind: &str, length: &str, hex: &str) -> Result<Frame, String> {
    let id = match width {
        "std" => Id::Standard(super::id(id)?),
        "ext" => {
            let s = super::digits(id);
            let n = u32::from_str_radix(s, 16)
                .ok()
                .filter(|_| s.bytes().all(|c| c.is_ascii_hexdigit()));
            Id::Extended(
                n.and_then(ExtendedId::new)
                    .ok_or("invalid extended CAN ID")?,
            )
        }
        _ => return Err("ID width must be std or ext".into()),
    };
    let length: usize = length.parse().map_err(|_| "invalid decimal wire length")?;
    if length > 64 {
        return Err("wire length exceeds 64 bytes".into());
    }
    if kind == "rtr" {
        if !hex.is_empty() {
            return Err("RTR must have an empty payload".into());
        }
        return Frame::remote(id, length).map_err(|e| e.to_string());
    }
    if !hex.len().is_multiple_of(2)
        || hex.len() / 2 > length
        || !hex.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return Err("payload must contain whole hex bytes within the declared length".into());
    }
    let mut data = [0; 64];
    for (i, byte) in data.iter_mut().take(hex.len() / 2).enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("validated hex byte");
    }
    match kind {
        "classic" => Frame::classic(id, &data[..length]),
        "fd" | "brs" => Frame::fd(id, &data[..length], kind == "brs", false),
        _ => return Err("format must be classic, rtr, fd or brs".into()),
    }
    .map_err(|e| e.to_string())
}

#[cfg(any(target_os = "linux", feature = "gui"))]
pub fn queue(text: &str) -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let row = match fields.as_slice() {
            [] => continue,
            [width, id, kind, len] => frame(width, id, kind, len, ""),
            [width, id, kind, len, data] => frame(width, id, kind, len, data),
            _ => Err("expected width ID format length [payload]".into()),
        };
        frames.push(row.map_err(|e| format!("line {}: {e}", i + 1))?);
    }
    if frames.is_empty() {
        return Err("queue is empty".into());
    }
    Ok(frames)
}

#[cfg(target_os = "linux")]
pub fn send_queue(name: &str, path: &str, count: &str, interval: &str) -> Result<(), String> {
    use can::Channel;
    use std::time::{Duration, Instant};
    let frames = queue(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)?;
    let count = count
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or("repeat count must be positive")?;
    let interval = interval
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=60000).contains(n))
        .ok_or("interval must be 1–60000 ms")?;
    let mut bus = can::Connection::open_virtual(name).map_err(|e| e.to_string())?;
    for (i, frame) in frames.iter().enumerate() {
        bus.validate_transmit(frame)
            .map_err(|e| format!("row {}: {e}", i + 1))?;
    }
    for pass in 0..count {
        for (index, frame) in frames.iter().enumerate() {
            if pass != 0 || index != 0 {
                std::thread::sleep(Duration::from_millis(interval));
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
            let f = frame("ext", "1fffffff", "brs", &n.to_string(), "").unwrap();
            assert_eq!(f.data(), vec![0; n]);
        }
        assert_eq!(
            frame("std", "7ff", "classic", "3", "FF00").unwrap().data(),
            [255, 0, 0]
        );
        assert_eq!(frame("std", "0", "rtr", "8", "").unwrap().dlc(), 8);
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
        ] {
            assert!(
                frame(args[0], args[1], args[2], args[3], args[4]).is_err(),
                "{args:?}"
            );
        }
    }
}
