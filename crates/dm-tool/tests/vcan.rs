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
