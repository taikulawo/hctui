//! The binary itself: what it prints without a terminal, so a broken build or
//! a lost help sheet is caught before anyone opens the window.

use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_herdr-tui");

#[test]
fn help_lists_every_chord_the_window_takes() {
    let out = Command::new(BIN).arg("--help").output().expect("the binary runs");
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    for chord in ["ctrl+t", "ctrl+e", "ctrl+b", "ctrl+k", "ctrl+n", "ctrl+q", "?"] {
        assert!(help.contains(chord), "help names {chord}: {help}");
    }
    assert!(help.contains("Mouse"), "and the mouse gestures");
}

#[test]
fn version_names_the_crate() {
    let out = Command::new(BIN).arg("--version").output().expect("the binary runs");
    assert!(out.status.success());
    let version = String::from_utf8_lossy(&out.stdout);
    assert!(version.starts_with("herdr-tui "), "got {version:?}");
    assert!(version.contains(env!("CARGO_PKG_VERSION")), "the package version");
}

#[test]
fn commands_lists_every_command_with_its_arguments() {
    let out = Command::new(BIN).arg("--commands").output().expect("the binary runs");
    assert!(out.status.success());
    let list = String::from_utf8_lossy(&out.stdout);
    assert!(list.contains("space.new"), "a command is listed: {list}");
    assert!(list.contains("terminal.select"), "the selection command is listed");
    assert!(list.contains("mode: cell, word or line"), "its argument is explained");
    assert!(list.contains("[ctrl-shift-n]"), "and its key, where it has one");
}
