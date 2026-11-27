//! Builds libghostty-vt (the terminal emulator every pane draws with) from a
//! Ghostty checkout with Zig. Set `GHOSTTY_SRC` to use your own checkout;
//! otherwise `vendor/ghostty` beside this crate, else the sibling herdr-core's.
//! Set `ZIG` when `zig` (0.16) isn't on PATH.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = ghostty_source(&manifest);
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    for path in ["src", "build.zig", "build.zig.zon", "include"] {
        println!("cargo:rerun-if-changed={}", src.join(path).display());
    }
    println!("cargo:rerun-if-env-changed=ZIG");
    println!("cargo:rerun-if-env-changed=GHOSTTY_SRC");

    let (target, host) = (std::env::var("TARGET").unwrap(), std::env::var("HOST").unwrap());
    let windows = target.contains("windows");
    let zig = PathBuf::from(std::env::var("ZIG").unwrap_or_else(|_| "zig".into()));
    let mut build = Command::new(&zig);
    build.current_dir(&src).args(["build", "-Demit-lib-vt", "-Doptimize=ReleaseFast", "-Dcpu=baseline"]);
    if target.contains("apple") {
        build.arg("-Demit-xcframework=false");
    }
    if target != host || windows {
        build.arg(format!("-Dtarget={}", zig_target(&target)));
    }
    let status = build
        .arg("--prefix")
        .arg(out.join("zig-out"))
        .arg("--cache-dir")
        .arg(out.join("zig-cache"))
        .status()
        .unwrap_or_else(|e| panic!("cannot run {zig:?} (Zig 0.16 required): {e}"));
    assert!(status.success(), "zig build of libghostty-vt failed: {status}");

    let lib = out.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    let name = if windows { "ghostty-vt-static.lib" } else { "libghostty-vt.a" };
    std::fs::copy(out.join("zig-out/lib").join(name), lib.join(name)).unwrap();
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static={}", if windows { "ghostty-vt-static" } else { "ghostty-vt" });
}

/// A Ghostty checkout to build, in order: `GHOSTTY_SRC`, `vendor/ghostty` here,
/// the sibling herdr-core's (the same pinned submodule).
fn ghostty_source(manifest: &std::path::Path) -> PathBuf {
    if let Some(dir) = std::env::var_os("GHOSTTY_SRC") {
        let path = PathBuf::from(&dir);
        return path.canonicalize().unwrap_or_else(|e| panic!("GHOSTTY_SRC {dir:?}: {e}"));
    }
    for candidate in [manifest.join("vendor/ghostty"), manifest.join("../herdr-core/vendor/ghostty")] {
        if let Ok(dir) = candidate.canonicalize()
            && dir.join("build.zig").is_file()
        {
            return dir;
        }
    }
    panic!("no Ghostty checkout: run `git submodule update --init --depth 1` or set GHOSTTY_SRC");
}

/// Cargo's target triple as Zig names it: `x86_64-unknown-linux-musl` ->
/// `x86_64-linux-musl`, `aarch64-apple-darwin` -> `aarch64-macos`.
fn zig_target(triple: &str) -> String {
    let arch = triple.split('-').next().unwrap_or("native");
    let os = if triple.contains("apple") {
        "macos"
    } else if triple.contains("windows") {
        "windows"
    } else {
        "linux"
    };
    let abi = ["musl", "gnu", "msvc"].into_iter().find(|abi| triple.ends_with(abi));
    abi.map_or(format!("{arch}-{os}"), |abi| format!("{arch}-{os}-{abi}"))
}
