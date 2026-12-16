#![cfg(target_os = "linux")]
use can::{Channel, Connection, ExtendedId, Frame, Origin, StandardId, TransportError, interfaces};
use std::{
    env,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn open(name: &str) -> Connection {
    let link = interfaces()
        .unwrap()
        .into_iter()
        .find(|i| i.name == name && i.virtual_can)
        .expect("test requires an existing vcan link");
    Connection::open(&link).unwrap()
}
fn limit() -> Instant {
    Instant::now() + Duration::from_secs(3)
}
fn request() -> Frame {
    Frame::remote(StandardId::MAX, 8).unwrap()
}
fn reply() -> Frame {
    Frame::fd(ExtendedId::MAX, &[0x5a; 64], true, false).unwrap()
}

#[test]
#[ignore = "invoked by two_channel_round_trip"]
fn peer() {
    let mut channel = open(&env::var("DM_VCAN_A").unwrap());
    println!("PEER_READY");
    let rx = channel.receive(limit()).unwrap();
    assert_eq!(rx.origin, Origin::LocalPeer);
    assert_eq!(rx.frame, request());
    channel.send(&reply(), limit()).unwrap();
}

#[test]
#[ignore = "requires two isolated, already-UP vcan links; never opens a physical link"]
fn two_channel_round_trip() {
    let a = env::var("DM_VCAN_A").unwrap();
    let b = env::var("DM_VCAN_B").unwrap();
    assert_ne!(a, b);
    let mut channel = open(&a);
    let mut other = open(&b);
    let mut peer = Command::new(env::current_exe().unwrap())
        .args(["--ignored", "--exact", "peer", "--nocapture"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    assert!(
        BufReader::new(peer.stdout.as_mut().unwrap())
            .lines()
            .map_while(Result::ok)
            .any(|s| s.contains("PEER_READY"))
    );
    assert!(matches!(
        channel.send(&request(), Instant::now()),
        Err(TransportError::Timeout)
    ));
    channel.send(&request(), limit()).unwrap();
    let echo = channel.receive(limit()).unwrap();
    assert_eq!(echo.origin, Origin::OwnEcho);
    assert_eq!(echo.frame, request());
    let rx = channel.receive(limit()).unwrap();
    assert_eq!(rx.origin, Origin::LocalPeer);
    assert_eq!(rx.frame, reply());
    assert!(peer.wait().unwrap().success());
    assert!(matches!(
        other.receive(Instant::now() + Duration::from_millis(20)),
        Err(TransportError::Timeout)
    ));
    let isolated = Frame::classic(StandardId::ZERO, &[1, 2, 3]).unwrap();
    other.send(&isolated, limit()).unwrap();
    assert_eq!(other.receive(limit()).unwrap().frame, isolated);
    assert!(matches!(
        channel.receive(Instant::now() + Duration::from_millis(20)),
        Err(TransportError::Timeout)
    ));
}
