//! An isolated core for the integration tests, and a window attached to it.
//!
//! Every session gets its own `HC_SESSION` and its own XDG folders under
//! `/var/tmp`, so nothing here touches the machine's real core or terminals.
//! The window talks to the core through `hc connect`, exactly as it does when
//! a person runs it; `App` is driven the way the event loop drives it.

#![allow(dead_code)]

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use hctui::app::{App, Focus};
use hctui::core::{Msg, channel};
use serde_json::Value;

/// The scratch root: `/var/tmp` keeps socket paths short (macOS caps them).
pub fn test_tmp() -> PathBuf {
    std::env::var_os("HC_TEST_TMPDIR").map_or_else(|| "/var/tmp".into(), Into::into)
}

/// An isolated core: its own session, home, runtime, state and config.
pub struct Session {
    pub root: PathBuf,
    pub name: String,
}

impl Session {
    pub fn new() -> Session {
        static N: AtomicU32 = AtomicU32::new(0);
        let name = format!("hctui-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
        let root = test_tmp().join(&name);
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["run", "state", "config", "home"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Session { root, name }
    }

    /// This session's environment and nothing else: a private `hc`, its own
    /// home, runtime, state and config.
    pub fn env(&self) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
        let pairs = [
            ("PATH", std::env::var("PATH").unwrap_or_default().into()),
            ("HOME", self.root.join("home").into_os_string()),
            ("HC_SESSION", self.name.clone().into()),
            ("XDG_RUNTIME_DIR", self.root.join("run").into_os_string()),
            ("XDG_STATE_HOME", self.root.join("state").into_os_string()),
            ("XDG_CONFIG_HOME", self.root.join("config").into_os_string()),
            ("HC_SETTLE_MS", "0".into()),
        ];
        pairs.into_iter().map(|(k, v)| (k.into(), v)).collect()
    }

    /// A command with this session's environment and nothing else.
    pub fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_clear().envs(self.env()).stdin(Stdio::null());
        cmd
    }

    /// Runs `hc` here; fails the test when it does.
    pub fn hc(&self, args: &[&str]) -> String {
        let out = self.command("hc").args(args).output().expect("hc runs");
        assert!(out.status.success(), "hc {args:?} failed: {}\n{}", out.status, String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// Runs `hc` here and reads its JSON.
    pub fn json(&self, args: &[&str]) -> Value {
        let out = self.command("hc").args(["--json"]).args(args).output().expect("hc runs");
        assert!(out.status.success(), "hc {args:?} failed: {}\n{}", out.status, String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("hc {args:?}: bad json ({e}): {}", String::from_utf8_lossy(&out.stdout)))
    }

    /// Starts a program in its own terminal, without waiting for it.
    pub fn run(&self, args: &[&str]) -> String {
        self.json(&[&["run", "--bg"], args].concat())["address"].as_str().expect("an address").to_string()
    }

    /// Starts a program and waits until `text` appears on its screen.
    pub fn run_showing(&self, args: &[&str], text: &str) -> String {
        let address = self.run(args);
        self.wait_text(&address, text);
        address
    }

    /// The screen's text, with up to 100 lines of history.
    pub fn text(&self, terminal: &str) -> String {
        self.json(&["read", terminal, "--lines", "100"])["text"].as_str().unwrap_or_default().to_string()
    }

    /// Waits until the terminal's screen shows `needle`.
    pub fn wait_text(&self, terminal: &str, needle: &str) {
        wait_until(&format!("{terminal} to show {needle:?}"), || self.text(terminal).contains(needle));
    }

    /// Waits until the terminal is live, for a program that prints nothing.
    pub fn wait_live(&self, terminal: &str) {
        wait_until(&format!("{terminal} to be live"), || {
            self.json(&["get", terminal])["state"].as_str() == Some("live")
        });
    }

    /// One JSON-RPC call to the core, over `hc connect`, as another client
    /// would make it: the framed hello, then the request, then the answer.
    pub fn rpc(&self, method: &str, params: Value) -> Value {
        use std::io::{Read, Write};
        let mut child = self
            .command("hc")
            .arg("connect")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("hc connect runs");
        let mut stdin = child.stdin.take().expect("stdin");
        let mut stdout = child.stdout.take().expect("stdout");
        let hello = serde_json::json!({"jsonrpc":"2.0","id":0,"method":"hello","params":{"framed":true}});
        writeln!(stdin, "{hello}").unwrap();
        stdin.flush().unwrap();
        // The hello's answer is one line; the rest is frames.
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            stdout.read_exact(&mut byte).expect("the hello's answer");
            if byte[0] == b'\n' {
                break;
            }
            line.push(byte[0]);
        }
        assert!(serde_json::from_slice::<Value>(&line).unwrap()["result"]["framed"] == true);
        let _ = &mut child;
        let request = serde_json::json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        let payload = request.to_string();
        let mut frame = Vec::new();
        frame.extend_from_slice(&0u32.to_le_bytes());
        frame.push(0);
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(payload.as_bytes());
        stdin.write_all(&frame).unwrap();
        stdin.flush().unwrap();
        // Read frames until the answer to id 1.
        loop {
            let mut header = [0u8; 9];
            stdout.read_exact(&mut header).expect("a frame");
            let channel = u32::from_le_bytes(header[0..4].try_into().unwrap());
            let kind = header[4];
            let len = u32::from_le_bytes(header[5..9].try_into().unwrap()) as usize;
            let mut payload = vec![0u8; len];
            stdout.read_exact(&mut payload).expect("a frame's payload");
            if channel != 0 || kind != 0 {
                continue;
            }
            let message: Value = serde_json::from_slice(&payload).unwrap();
            if message["id"] == 1 {
                drop(stdin);
                let _ = child.wait();
                return message.get("result").cloned().unwrap_or(Value::Null);
            }
            let _ = &mut child;
        }
    }

    /// The core's shared document (`herdr-app`), as another client reads it.
    pub fn document(&self) -> Value {
        self.rpc("doc.get", serde_json::json!({"name": "herdr-app"}))
    }

    /// Types into the terminal through the core (a person, not the window).
    pub fn keys(&self, terminal: &str, keys: &[&str]) {
        self.hc(&[&["keys", terminal], keys].concat());
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Stop this session's core; it is the only one with these paths.
        let _ = self.command("hc").args(["server", "stop"]).output();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A window on a session: the app, its messages, and the loop's own steps.
pub struct Window {
    pub app: App,
    pub rx: std::sync::mpsc::Receiver<Msg>,
    /// The last frame drawn, so a test can read the window as a person sees it.
    pub backend: ratatui::backend::TestBackend,
    pub terminal: ratatui::Terminal<ratatui::backend::TestBackend>,
}

impl Window {
    /// Connects and loads the terminals, as the app does when it starts. The
    /// session's environment is handed over whole: `hc` runs in it, so the
    /// window reaches this scratch core and nothing else.
    pub fn open(session: &Session) -> Window {
        let (tx, rx) = channel();
        let mut app = App::new();
        // A test never starts a program on the machine: a ctrl-click on a path
        // or URL is still a link, but the system's handler is not run.
        app.open_links = false;
        // A test never leaves the person's clipboard holding its URL or text.
        app.copy_to_clipboard = false;
        app.connect_with(tx, session.env()).expect("the core connects");
        let backend = ratatui::backend::TestBackend::new(110, 34);
        let terminal = ratatui::Terminal::new(backend.clone()).expect("a test terminal");
        let mut window = Window { app, rx, backend, terminal };
        window.app.start();
        window.settle(Duration::from_millis(500));
        window.draw();
        window
    }

    /// Applies everything the core has said, then the timers, as the loop does.
    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed |= self.app.message(msg);
        }
        changed |= self.app.tick();
        changed
    }

    /// Pumps until `done` holds (or fails after 15 s), drawing as it goes.
    pub fn until(&mut self, what: &str, mut done: impl FnMut(&mut Window) -> bool) {
        let start = Instant::now();
        loop {
            self.pump();
            self.draw();
            if done(self) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Pumps for a while, letting the core answer.
    pub fn settle(&mut self, for_: Duration) {
        let start = Instant::now();
        while start.elapsed() < for_ {
            self.pump();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Grows the window, then draws it: for content below the fold.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).expect("a test terminal");
        self.draw();
    }

    /// Where the terminal's own cursor is: what a person's terminal draws as
    /// the caret. (Whether it is shown is not readable from ratatui's test
    /// backend; a frame that sets none leaves the position as it was.)
    pub fn caret(&mut self) -> (u16, u16) {
        let pos = self.terminal.get_cursor_position().expect("a cursor position");
        (pos.x, pos.y)
    }

    /// Draws the window once.
    pub fn draw(&mut self) {
        let app = &mut self.app;
        self.terminal.draw(|f| hctui::ui::draw(f, app)).expect("draws");
        self.backend = self.terminal.backend().clone();
    }

    /// The window as text, one line per row.
    pub fn screen(&self) -> String {
        rows(self).join("\n")
    }

    /// The text of one row of the window.
    pub fn row(&self, y: u16) -> String {
        let buffer = self.backend.buffer();
        let area = buffer.area;
        (0..area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>().trim_end().to_string()
    }

    /// A key press, as crossterm reports one.
    pub fn press(&mut self, code: crossterm::event::KeyCode, mods: crossterm::event::KeyModifiers) -> bool {
        let key = crossterm::event::KeyEvent::new(code, mods);
        let changed = self.app.key(key, None);
        self.pump();
        self.draw();
        changed
    }

    /// Types a chord: `ctrl+t`, `?`.
    pub fn chord(&mut self, code: crossterm::event::KeyCode, mods: crossterm::event::KeyModifiers) {
        self.press(code, mods);
    }

    /// Types text a character at a time, as a keyboard does.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.press(crossterm::event::KeyCode::Char(c), crossterm::event::KeyModifiers::NONE);
        }
    }

    /// A mouse event at a window point.
    pub fn mouse(&mut self, kind: crossterm::event::MouseEventKind, column: u16, row: u16) {
        self.mouse_with(kind, column, row, crossterm::event::KeyModifiers::NONE);
    }

    /// A mouse event with modifiers.
    pub fn mouse_with(
        &mut self,
        kind: crossterm::event::MouseEventKind,
        column: u16,
        row: u16,
        modifiers: crossterm::event::KeyModifiers,
    ) {
        let ev = crossterm::event::MouseEvent { kind, column, row, modifiers };
        self.app.mouse(ev);
        self.pump();
        self.draw();
    }

    pub fn focus(&self) -> Focus {
        self.app.focus
    }

    /// What each view holds, for a failing test's output.
    pub fn debug_views(&mut self) -> String {
        let mut out = String::new();
        for (address, view) in &mut self.app.views {
            let frame = view.frame();
            out.push_str(&format!(
                "{address}: channel={:?} size={:?} ended={:?} offset={} title={:?}\n",
                view.channel, view.size, view.ended, view.offset, view.title
            ));
            for y in 0..frame.rows {
                let line: String = (0..frame.cols).filter_map(|x| frame.cell(x, y)).map(|c| c.text.as_str()).collect();
                out.push_str(&format!("  |{}\n", line.trim_end()));
            }
        }
        out
    }
}

/// Waits until `ok` holds (or fails after 15 s).
pub fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A shell line that prints a marker and then waits to be typed at, so the
/// screen holds still while the test looks at it.
pub fn marker(text: &str) -> String {
    format!("printf '{text}\\n'; cat")
}

/// A program that reports itself as an agent over OSC 7501 (`state=working`).
pub fn agent_line(name: &str) -> String {
    format!("printf '\\033]7501;state=working:app={name}\\033\\\\'; cat")
}

/// The window's screen as a list of rows, for assertions about layout.
pub fn rows(window: &Window) -> Vec<String> {
    (0..window.backend.buffer().area.height).map(|y| window.row(y)).collect()
}
