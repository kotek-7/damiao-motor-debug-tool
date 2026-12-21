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

#[test]
fn signed_hex_and_invalid_capture_never_print_a_valid_preview() {
    for (esc, rid, data) in [
        ("+11", "0e", "1100330e00000000"),
        ("11", "+e", "1100330e00000000"),
        ("11", "0e", "xx"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_dm-tool"))
            .args(["read-register", esc, "2", rid, "2", data])
            .output()
            .unwrap();
        assert!(!out.status.success(), "accepted {esc} {rid} {data}");
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn help_matches_the_installed_features_and_subcommand() {
    let help = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_dm-tool"))
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    let root_help = help(&["--help"]);
    let has_cmd = |name: &str| {
        root_help
            .lines()
            .any(|s| s.trim_start().starts_with(&format!("{name} ")))
    };
    assert_eq!(has_cmd("gui"), cfg!(feature = "gui"));
    for common in [
        "feedback",
        "read-register",
        "preview-frame",
        "interfaces",
        "discover",
        "read",
        "write",
        "save",
        "send",
        "queue",
    ] {
        assert_eq!(
            has_cmd(common),
            cfg!(any(target_os = "linux", target_os = "windows"))
                || matches!(common, "feedback" | "read-register" | "preview-frame"),
            "unexpected presence of {common} in --help"
        );
    }
    for linux_only in ["link", "simulate"] {
        assert_eq!(
            has_cmd(linux_only),
            cfg!(target_os = "linux"),
            "unexpected presence of {linux_only} in --help"
        );
    }
    assert_eq!(
        has_cmd("desktop"),
        cfg!(all(target_os = "linux", feature = "gui"))
    );
    let feedback = help(&["feedback", "--help"]);
    assert!(feedback.contains("ESC_ID:MASTER_ID"));
    assert!(!feedback.contains("queue"));
}

#[cfg(target_os = "linux")]
#[test]
fn simulate_cli_keeps_default_profile_and_alias() {
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_dm-tool"))
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        String::from_utf8(out.stdout).unwrap()
    };
    let help = run(&["simulate", "--help"]);
    assert!(help.contains("[default: shared]"));
    for profile in ["shared", "distinct", "dm3520", "canopen", "v0"] {
        assert!(
            help.contains(profile),
            "missing profile {profile} in {help}"
        );
    }
    let alias_help = run(&["simulate-vcan", "--help"]);
    assert!(alias_help.contains("[default: shared]"));
}
