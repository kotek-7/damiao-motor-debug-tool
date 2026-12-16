#![cfg(target_os = "linux")]
use std::{
    env,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

struct Peer(Child);
impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "requires two existing UP vcan links; simulator accepts virtual interfaces only"]
fn separate_motor_process_and_isolated_reader() {
    let a = env::var("DM_VCAN_A").unwrap();
    let b = env::var("DM_VCAN_B").unwrap();
    assert_ne!(a, b);
    let bin = env!("CARGO_BIN_EXE_dm-tool");
    let mut peer = Peer(
        Command::new(bin)
            .args(["simulate-vcan", &a])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut ready = String::new();
    BufReader::new(peer.0.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready.trim(), format!("Ready on {a}"));
    for (esc, expected) in [("01", "64656D6F"), ("11", "74657374")] {
        let read = Command::new(bin)
            .args(["read-vcan", &a, esc, "2", "E"])
            .output()
            .unwrap();
        assert!(read.status.success(), "{:?}", read.stderr);
        assert_eq!(
            String::from_utf8(read.stdout).unwrap(),
            format!("value {expected}\n")
        );
    }
    let changed = Command::new(bin)
        .args(["set-bandwidth-vcan", &a, "01", "02", "2000"])
        .output()
        .unwrap();
    assert!(changed.status.success(), "{:?}", changed.stderr);
    assert_eq!(changed.stdout, b"I_BW 1000 -> 2000 (readback verified)\n");
    for (esc, expected) in [("01", 2000f32), ("11", 1200f32)] {
        let read = Command::new(bin)
            .args(["read-vcan", &a, esc, "2", "18"])
            .output()
            .unwrap();
        assert!(read.status.success());
        let hex: String = expected
            .to_le_bytes()
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        assert_eq!(
            String::from_utf8(read.stdout).unwrap(),
            format!("value {hex}\n")
        );
    }
    for (bus, esc, master, rid) in [
        (&b, "01", "2", "E"),
        (&a, "01", "3", "E"),
        (&a, "03", "2", "E"),
        (&a, "01", "2", "FF"),
    ] {
        let read = Command::new(bin)
            .args(["read-vcan", bus, esc, master, rid])
            .output()
            .unwrap();
        assert!(!read.status.success());
        assert_eq!(read.stderr, b"CAN I/O deadline expired\n");
        assert!(read.stdout.is_empty());
    }
}

#[test]
#[ignore = "requires a dedicated UP FD-capable vcan link"]
fn raw_cli_submits_one_padded_frame() {
    use can::{Channel, Connection, ExtendedId, Frame};
    use std::time::{Duration, Instant};
    let a = env::var("DM_VCAN_A").unwrap();
    let mut monitor = Connection::open_virtual(&a).unwrap();
    let bin = env!("CARGO_BIN_EXE_dm-tool");
    for (length, kind) in [
        (0, "classic"),
        (8, "rtr"),
        (12, "fd"),
        (48, "brs"),
        (64, "brs"),
    ] {
        let bytes = if length > 8 { "A5" } else { "" };
        let args = [
            "send-vcan",
            &a,
            "ext",
            "1fffffff",
            kind,
            &length.to_string(),
            bytes,
        ];
        let out = Command::new(bin).args(args).output().unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        let mut data = vec![0; length];
        if !bytes.is_empty() {
            data[0] = 0xa5;
        }
        let id = ExtendedId::MAX;
        let expected = match kind {
            "classic" => Frame::classic(id, &data),
            "rtr" => Frame::remote(id, length),
            _ => Frame::fd(id, &data, kind == "brs", false),
        }
        .unwrap();
        assert_eq!(
            monitor
                .receive(Instant::now() + Duration::from_millis(200))
                .unwrap()
                .frame,
            expected
        );
        assert!(monitor.try_receive().unwrap().is_none());
    }
}

#[test]
#[ignore = "requires a dedicated UP vcan link"]
fn queue_validates_before_send_and_preserves_order() {
    use can::{Channel, Connection};
    use std::time::{Duration, Instant};
    let a = env::var("DM_VCAN_A").unwrap();
    let mut monitor = Connection::open_virtual(&a).unwrap();
    let path = env::temp_dir().join(format!("dm-queue-{}.txt", std::process::id()));
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_dm-tool"))
            .args(["queue-vcan", &a, path.to_str().unwrap(), "2", "1"])
            .output()
            .unwrap()
    };
    std::fs::write(&path, "std 42 classic 1 FF\nstd 800 classic 1 00").unwrap();
    assert!(!run().status.success());
    assert!(monitor.try_receive().unwrap().is_none());
    std::fs::write(
        &path,
        "std 42 classic 1 11\nstd 42 classic 1 22\nstd 42 classic 1 33",
    )
    .unwrap();
    assert!(run().status.success());
    for n in [17, 34, 51, 17, 34, 51] {
        assert_eq!(
            monitor
                .receive(Instant::now() + Duration::from_millis(100))
                .unwrap()
                .frame
                .data(),
            [n]
        );
    }
    assert!(monitor.try_receive().unwrap().is_none());
    let b = env::var("DM_VCAN_B").unwrap();
    let mut classic = Connection::open_virtual(&b).unwrap();
    std::fs::write(&path, "std 42 classic 1 FF\nstd 42 fd 12").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dm-tool"))
        .args(["queue-vcan", &b, path.to_str().unwrap(), "1", "1"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        classic.try_receive().unwrap().is_none(),
        "part of an incompatible queue reached the bus"
    );
    std::fs::remove_file(path).unwrap();
}
