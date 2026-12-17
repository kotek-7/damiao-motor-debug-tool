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
#[ignore = "requires two existing UP vcan links"]
fn separate_motor_process_and_isolated_reader() {
    let a = env::var("DM_VCAN_A").unwrap();
    let b = env::var("DM_VCAN_B").unwrap();
    assert_ne!(a, b);
    let bin = env!("CARGO_BIN_EXE_dm-tool");
    let mut peer = Peer(
        Command::new(bin)
            .args(["simulate", &a])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut ready = String::new();
    BufReader::new(peer.0.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready.trim(), format!("Ready on {a}"));
    for (esc, expected) in [("01", "demo (64656D6F)"), ("11", "test (74657374)")] {
        let read = Command::new(bin)
            .args(["read", &a, esc, "2", "E"])
            .output()
            .unwrap();
        assert!(read.status.success(), "{:?}", read.stderr);
        assert_eq!(
            String::from_utf8(read.stdout).unwrap(),
            format!("sw_ver {expected}\n")
        );
    }
    let changed = Command::new(bin)
        .args(["write", &a, "01", "02", "18", "2000"])
        .output()
        .unwrap();
    assert!(changed.status.success(), "{:?}", changed.stderr);
    assert_eq!(changed.stdout, b"I_BW 2000 (0000FA44)\n");
    for (esc, expected) in [("01", 2000f32), ("11", 1200f32)] {
        let read = Command::new(bin)
            .args(["read", &a, esc, "2", "18"])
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
            format!("I_BW {expected} ({hex})\n")
        );
    }
    for (bus, esc, master, rid) in [
        (&b, "01", "2", "E"),
        (&a, "01", "3", "E"),
        (&a, "03", "2", "E"),
        (&a, "01", "2", "FF"),
    ] {
        let read = Command::new(bin)
            .args(["read", bus, esc, master, rid])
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
    let mut monitor = Connection::open_name(&a).unwrap();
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
            "send",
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
    let mut monitor = Connection::open_name(&a).unwrap();
    let path = env::temp_dir().join(format!("dm-queue-{}.txt", std::process::id()));
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_dm-tool"))
            .args(["queue", &a, path.to_str().unwrap(), "2", "1"])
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
    let mut classic = Connection::open_name(&b).unwrap();
    std::fs::write(&path, "std 42 classic 1 FF\nstd 42 fd 12").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dm-tool"))
        .args(["queue", &b, path.to_str().unwrap(), "1", "1"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        classic.try_receive().unwrap().is_none(),
        "part of an incompatible queue reached the bus"
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
#[ignore = "requires root, slcand and the slcan and vcan modules"]
fn links_are_created_attached_and_removed() {
    use can::{Channel, Connection, Frame, Origin, StandardId};
    use nix::{
        fcntl::OFlag,
        pty::{grantpt, posix_openpt, ptsname_r, unlockpt},
    };
    use std::{
        io::{Read, Write},
        time::{Duration, Instant},
    };
    let tool = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_dm-tool"))
            .args(args)
            .output()
            .unwrap();
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8(out.stderr).unwrap())
        }
    };
    let up = |name: &str| {
        let links = can::interfaces().unwrap();
        links.into_iter().find(|i| i.name == name).map(|i| i.up)
    };
    tool(&["link", "add-vcan", "vcan9"]).unwrap();
    assert_eq!(up("vcan9"), Some(true));
    tool(&["link", "down", "vcan9"]).unwrap();
    assert_eq!(up("vcan9"), Some(false));
    tool(&["link", "up", "vcan9"]).unwrap();
    assert!(tool(&["link", "detach-slcan", "vcan9"]).is_err());
    tool(&["link", "delete-vcan", "vcan9"]).unwrap();
    assert_eq!(up("vcan9"), None);

    let mut adapter = posix_openpt(OFlag::O_RDWR | OFlag::O_NOCTTY | OFlag::O_NONBLOCK).unwrap();
    grantpt(&adapter).unwrap();
    unlockpt(&adapter).unwrap();
    let port = ptsname_r(&adapter).unwrap();
    fn expect(adapter: &mut impl Read, text: &str) {
        let mut seen = String::new();
        let end = Instant::now() + Duration::from_secs(2);
        while !seen.contains(text) {
            assert!(Instant::now() < end, "{text:?} not in {seen:?}");
            let mut buffer = [0; 64];
            match adapter.read(&mut buffer) {
                Ok(n) => seen.push_str(&String::from_utf8_lossy(&buffer[..n])),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }
    tool(&[
        "link",
        "attach-slcan",
        &port,
        "slcan9",
        "--bitrate",
        "1000000",
    ])
    .unwrap();
    expect(&mut adapter, "O\r");
    assert_eq!(up("slcan9"), Some(true));
    assert!(tool(&["link", "delete-vcan", "slcan9"]).is_err());
    let mut bus = Connection::open_name("slcan9").unwrap();
    tool(&["send", "slcan9", "std", "123", "classic", "2", "00FF"]).unwrap();
    expect(&mut adapter, "t123200FF\r");
    adapter.write_all(b"t0012AABB\r").unwrap();
    let frame = Frame::classic(StandardId::new(1).unwrap(), &[0xaa, 0xbb]).unwrap();
    loop {
        let rx = bus
            .receive(Instant::now() + Duration::from_secs(2))
            .unwrap();
        if rx.origin == Origin::Bus {
            assert_eq!(rx.frame, frame);
            break;
        }
    }
    tool(&["link", "detach-slcan", "slcan9"]).unwrap();
    assert_eq!(up("slcan9"), None);
}
