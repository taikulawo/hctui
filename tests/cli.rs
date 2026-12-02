//! The binary itself: what it prints without a terminal, so a broken build or
//! a lost help sheet is caught before anyone opens the window.

use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_hctui");

#[test]
fn help_lists_every_chord_the_window_takes() {
    let out = Command::new(BIN).arg("--help").output().expect("the binary runs");
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    for chord in ["ctrl+p", "ctrl+b", "ctrl+k", "ctrl+n", "ctrl+q", "?"] {
        assert!(help.contains(chord), "help names {chord}: {help}");
    }
    assert!(!help.contains("ctrl+e"), "help no longer advertises removed chat chord: {help}");
    assert!(!help.contains("composer"), "help no longer mentions removed chat composer: {help}");
    assert!(help.contains("--mosh"), "help documents --mosh: {help}");
    assert!(help.contains("--session"), "help documents --session: {help}");
    assert!(help.contains("Mouse"), "and the mouse gestures");
}

#[test]
fn version_names_the_crate() {
    let out = Command::new(BIN).arg("--version").output().expect("the binary runs");
    assert!(out.status.success());
    let version = String::from_utf8_lossy(&out.stdout);
    assert!(version.starts_with("hctui "), "got {version:?}");
    assert!(version.contains(env!("CARGO_PKG_VERSION")), "the package version");
}

#[test]
fn window_modes_refuse_to_nest_inside_a_herdr_terminal() {
    for args in [&["--session", "work"][..], &["--mosh", "host"][..]] {
        let out = Command::new(BIN)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HC_TERMINAL_ID", "t7")
            .args(args)
            .output()
            .expect("the binary runs");
        assert!(!out.status.success(), "{args:?} must not start nested");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("does not nest"), "{args:?}: stderr: {err}");
        assert!(err.contains("t7"), "{args:?} names the terminal it is in: {err}");
        assert!(out.stdout.is_empty(), "{args:?} draws nothing");
    }
}

#[test]
fn informational_modes_still_run_inside_a_herdr_terminal() {
    for args in [&["--help"][..], &["--version"][..], &["--commands"][..]] {
        let out = Command::new(BIN)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HC_TERMINAL_ID", "t7")
            .args(args)
            .output()
            .expect("the binary runs");
        assert!(out.status.success(), "{args:?} still answers: {}", String::from_utf8_lossy(&out.stderr));
        assert!(!out.stdout.is_empty(), "{args:?} prints its answer");
    }
}

#[test]
fn commands_lists_every_command_with_its_arguments() {
    let out = Command::new(BIN).arg("--commands").output().expect("the binary runs");
    assert!(out.status.success());
    let list = String::from_utf8_lossy(&out.stdout);
    assert!(list.contains("space.new"), "a command is listed: {list}");
    assert!(list.contains("machine.mosh"), "the mosh command is listed: {list}");
    assert!(list.contains("terminal.select"), "the selection command is listed");
    assert!(list.contains("mode: cell, word or line"), "its argument is explained");
    assert!(list.contains("[ctrl-shift-n]"), "and its key, where it has one");
}

#[test]
fn cli_mosh_invokes_mosh_with_port_session_and_extra_args() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::path::PathBuf::from(format!("/var/tmp/hctui-cli-mosh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fake_mosh = dir.join("fake-mosh");
    std::fs::write(&fake_mosh, "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_mosh, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Retry briefly on Linux ETXTBSY (parallel test threads forking while the
    // script's write fd was momentarily open).
    let out = loop {
        let out = Command::new(BIN)
            .env_remove("HC_TERMINAL_ID")
            .env("HCTUI_MOSH", &fake_mosh)
            .args(["--mosh", "ssh://me@10.0.0.7:2222", "--session", "work", "--", "-p", "60010", "--predict=never"])
            .output()
            .expect("hctui --mosh runs");
        if out.status.success() || !String::from_utf8_lossy(&out.stderr).contains("Text file busy") {
            break out;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let _ = std::fs::remove_dir_all(&dir);

    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = std::str::from_utf8(&out.stdout).unwrap().lines().collect();
    assert_eq!(
        &lines[..7],
        &["--ssh=ssh -p 2222", "-p", "60010", "--predict=never", "--", "me@10.0.0.7", "sh"],
        "mosh argv: {lines:?}"
    );
    assert_eq!(lines[7], "-lc");
    assert!(lines[8].contains("HC_SESSION"), "remote script sets HC_SESSION: {}", lines[8]);
    assert!(lines[8].contains("hctui"), "remote script starts hctui: {}", lines[8]);
    assert_eq!(lines[9], "hctui-mosh");
    assert_eq!(lines[10], "work");
}

#[test]
fn cli_mosh_refuses_missing_or_invalid_target() {
    let out = Command::new(BIN).arg("--mosh").output().expect("the binary runs");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--mosh needs a target"), "stderr: {err}");

    let out = Command::new(BIN).args(["--mosh", "-oBad"]).output().expect("the binary runs");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("bad mosh target"), "stderr: {err}");

    for (args, expected) in [
        (&["--session"][..], "--session needs a name"),
        (&["--session", "-bad"][..], "bad session name"),
        (&["--mosh=a", "--mosh=b"][..], "more than once"),
        (&["--", "-p", "60001"][..], "require --mosh"),
        (&["--unknown-flag"][..], "unknown argument"),
    ] {
        let out = Command::new(BIN).args(args).output().expect("the binary runs");
        assert!(!out.status.success(), "{args:?} must fail");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(expected), "{args:?}: expected {expected:?} in {err:?}");
    }
}
