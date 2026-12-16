use std::process::{Command, Output};

fn inspect(rx: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dm-tool"))
        .args(["read-register", "11", "02", "0E"])
        .args(rx)
        .output()
        .unwrap()
}

#[test]
fn previews_the_request_and_checks_an_optional_capture() {
    let preview = inspect(&[]);
    assert!(preview.status.success());
    assert_eq!(preview.stdout, b"request 7FF#1100330E00000000\n");
    let result = inspect(&["2", "1100330E36363136"]);
    assert!(result.status.success());
    assert_eq!(
        result.stdout,
        b"request 7FF#1100330E00000000\nvalue 36363136\n"
    );
}

#[test]
fn rejects_invalid_input_and_unmatched_captures() {
    for rx in [
        ["800", "1100330E36363136"],
        ["2", "xyz"],
        ["2", "４"],
        ["2", "1100550E36363136"],
    ] {
        let result = inspect(&rx);
        assert!(!result.status.success());
        assert!(!result.stderr.is_empty());
    }
}
