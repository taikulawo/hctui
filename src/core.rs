//! One framed connection to herdr-core through `hc connect`: JSON-RPC on
//! channel 0, terminal byte streams on their own channels.
//!
//! `hc` owns finding (and starting) the core, the session and the environment;
//! this only speaks the protocol. One thread reads, one writes, so credit
//! frames and requests never interleave.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// `[channel u32 LE][kind u8][len u32 LE][payload]` (herdr-core's wire.rs).
pub const HEADER: usize = 9;
pub const DATA: u8 = 0;
pub const CREDIT: u8 = 1;
pub const CLOSE: u8 = 2;
pub const RESIZE: u8 = 3;
/// Viewer → core: terminal-generated replies, not human activity.
pub const AUTOMATIC_INPUT: u8 = 6;

pub const MAX_PAYLOAD: usize = 16 << 20;

pub fn encode(channel: u32, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + payload.len());
    out.extend_from_slice(&channel.to_le_bytes());
    out.push(kind);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn decode_header(h: &[u8; HEADER]) -> Result<(u32, u8, usize), String> {
    let channel = u32::from_le_bytes(h[0..4].try_into().unwrap());
    let len = u32::from_le_bytes(h[5..9].try_into().unwrap()) as usize;
    if len > MAX_PAYLOAD {
        return Err(format!("frame of {len} bytes is too big"));
    }
    Ok((channel, h[4], len))
}

/// A JSON-RPC error as the core sends it.
#[derive(Debug, Clone, Default)]
pub struct RpcError {
    pub message: String,
    pub kind: Option<String>,
}

impl RpcError {
    pub fn from_json(v: &Value) -> RpcError {
        RpcError {
            message: v["message"].as_str().unwrap_or_default().into(),
            kind: v["data"]["kind"].as_str().map(Into::into),
        }
    }

    /// The core's own word that a terminal (or other named thing) is gone.
    pub fn is_not_found(&self) -> bool {
        self.kind.as_deref() == Some("not_found") || self.message.starts_with("no terminal ")
    }
}

/// What the reader thread hands the UI.
pub enum Msg {
    /// A JSON-RPC notification (event, missed, heartbeat).
    Notification(Value),
    /// Bytes on a stream channel (an attach's screen, an event channel).
    Stream { channel: u32, kind: u8, payload: Vec<u8> },
    /// The answer to a call made with `call`.
    Reply { tag: u64, result: Result<Value, RpcError> },
    /// The connection ended. Its programs keep running.
    Lost,
    /// A terminal input event (key, paste, mouse, resize), forwarded by the
    /// input thread onto the same channel the core speaks on, so the main
    /// loop has one wakeup source instead of polling both.
    Input(crossterm::event::Event),
    /// A file received by the built-in HTTP upload server for the focused terminal.
    Upload {
        name: String,
        bytes: Vec<u8>,
        reply: Sender<Result<crate::put::UploadReceipt, String>>,
    },
}

enum Out {
    Bytes(Vec<u8>),
    Shut,
}

/// Calls waiting for an answer, by tag.
type Pending = Arc<Mutex<HashMap<u64, Sender<Result<Value, RpcError>>>>>;

pub struct Core {
    out: Sender<Out>,
    next_tag: AtomicU64,
    pending: Pending,
    tx: Sender<Msg>,
    child: Child,
}

impl Core {
    /// Starts `hc connect`, which finds or starts this session's core. The
    /// environment is the process's own: `HC_SESSION` and the XDG folders
    /// pick the core, so a test hands its session to the child explicitly.
    pub fn connect(tx: Sender<Msg>) -> Result<Core, String> {
        Core::connect_with(tx, std::env::vars_os())
    }

    /// `connect`, with the environment `hc` runs in.
    pub fn connect_with(
        tx: Sender<Msg>,
        env: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    ) -> Result<Core, String> {
        let mut child = Command::new("hc")
            .arg("connect")
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("cannot run `hc connect` (is hc installed?): {e}"))?;
        let mut to_core = child.stdin.take().ok_or("hc connect gave no stdin")?;
        let mut reader = BufReader::new(child.stdout.take().ok_or("hc connect gave no stdout")?);
        let (out_tx, out_rx) = mpsc::channel::<Out>();
        let pending = Arc::new(Mutex::new(HashMap::new()));
        let core = Core { out: out_tx, next_tag: AtomicU64::new(1), pending: pending.clone(), tx: tx.clone(), child };
        core.hello(&mut to_core, &mut reader)?;
        let credit = core.out.clone();
        std::thread::spawn(move || write_loop(to_core, out_rx));
        std::thread::spawn(move || read_loop(reader.into_inner(), pending, credit, tx));
        Ok(core)
    }

    /// Switches the connection to framed mode and checks the protocol. The
    /// answer is a line; everything after it is frames.
    fn hello(
        &self,
        to_core: &mut std::process::ChildStdin,
        reader: &mut BufReader<std::process::ChildStdout>,
    ) -> Result<(), String> {
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "hello", "params": {"framed": true}});
        to_core.write_all(format!("{hello}\n").as_bytes()).map_err(|e| format!("cannot talk to the core: {e}"))?;
        to_core.flush().map_err(|e| format!("cannot talk to the core: {e}"))?;
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| format!("cannot talk to the core: {e}"))?;
        let reply: Value = serde_json::from_str(&line).map_err(|e| format!("the core answered oddly: {e}"))?;
        if let Some(err) = reply.get("error") {
            return Err(RpcError::from_json(err).message);
        }
        if reply["result"]["framed"] != true {
            return Err("this core speaks an older protocol; update hc".into());
        }
        Ok(())
    }

    /// Sends a request; its answer arrives as `Msg::Reply` with `tag`.
    pub fn call(&self, tag: u64, method: &str, params: Value) {
        let request = json!({"jsonrpc": "2.0", "id": tag, "method": method, "params": params});
        self.send_raw(encode(0, DATA, request.to_string().as_bytes()));
    }

    /// Sends a request and waits for its answer (startup only: it blocks the UI).
    pub fn call_sync(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let tag = self.next_tag.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(tag, tx);
        self.call(tag, method, params);
        rx.recv_timeout(Duration::from_secs(15))
            .map_err(|_| RpcError { message: format!("{method} did not answer"), kind: None })?
    }

    pub fn new_tag(&self) -> u64 {
        self.next_tag.fetch_add(1, Ordering::Relaxed)
    }

    /// One frame on a stream channel (input bytes, resize, focus, facts, close).
    pub fn frame(&self, channel: u32, kind: u8, payload: &[u8]) {
        self.send_raw(encode(channel, kind, payload));
    }

    fn send_raw(&self, bytes: Vec<u8>) {
        if self.out.send(Out::Bytes(bytes)).is_err() {
            let _ = self.tx.send(Msg::Lost);
        }
    }

    pub fn shutdown(&mut self) {
        let _ = self.out.send(Out::Shut);
        let _ = self.child.wait();
    }
}

fn write_loop(mut to_core: std::process::ChildStdin, rx: Receiver<Out>) {
    while let Ok(Out::Bytes(bytes)) = rx.recv() {
        if to_core.write_all(&bytes).is_err() {
            return;
        }
        // Coalesce back-to-back frames (e.g. bursts of CREDIT frames) before
        // flushing so we avoid redundant flush syscalls.
        while let Ok(next) = rx.try_recv() {
            match next {
                Out::Bytes(more) => {
                    if to_core.write_all(&more).is_err() {
                        return;
                    }
                }
                Out::Shut => {
                    let _ = to_core.flush();
                    return;
                }
            }
        }
        let _ = to_core.flush();
    }
}

fn read_loop(mut stream: std::process::ChildStdout, pending: Pending, credit: Sender<Out>, tx: Sender<Msg>) {
    loop {
        let mut header = [0u8; HEADER];
        if stream.read_exact(&mut header).is_err() {
            let _ = tx.send(Msg::Lost);
            return;
        }
        let Ok((channel, kind, len)) = decode_header(&header) else {
            let _ = tx.send(Msg::Lost);
            return;
        };
        let mut payload = vec![0u8; len];
        if stream.read_exact(&mut payload).is_err() {
            let _ = tx.send(Msg::Lost);
            return;
        }
        if channel != 0 {
            // A viewer must credit what it read, or the core stops sending at
            // its window (256 KiB) and paints again instead.
            if kind == DATA {
                let _ = credit.send(Out::Bytes(encode(channel, CREDIT, &(len as u32).to_le_bytes())));
            }
            let _ = tx.send(Msg::Stream { channel, kind, payload });
            continue;
        }
        if kind != DATA {
            continue;
        }
        let Ok(message) = serde_json::from_slice::<Value>(&payload) else { continue };
        match message.get("id").and_then(Value::as_u64) {
            Some(id) => {
                let result = match message.get("error") {
                    Some(err) => Err(RpcError::from_json(err)),
                    None => Ok(message["result"].clone()),
                };
                match pending.lock().unwrap().remove(&id) {
                    Some(reply) => {
                        let _ = reply.send(result);
                    }
                    None => {
                        let _ = tx.send(Msg::Reply { tag: id, result });
                    }
                }
            }
            None => {
                let _ = tx.send(Msg::Notification(message));
            }
        }
    }
}

pub fn channel() -> (Sender<Msg>, Receiver<Msg>) {
    mpsc::channel()
}

/// Reads crossterm events and forwards them as `Msg::Input` on `tx`, so the
/// main loop waits on one channel (this one) and never polls for a key.
pub fn spawn_input(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        loop {
            match crossterm::event::read() {
                Ok(ev) => {
                    if tx.send(Msg::Input(ev)).is_err() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_round_trips() {
        let frame = encode(7, DATA, b"hello");
        assert_eq!(frame.len(), HEADER + 5);
        let header: [u8; HEADER] = frame[..HEADER].try_into().unwrap();
        assert_eq!(decode_header(&header).unwrap(), (7, DATA, 5));
        assert_eq!(&frame[HEADER..], b"hello");
    }

    #[test]
    fn a_too_big_frame_is_refused() {
        let mut header = [0u8; HEADER];
        header[5..9].copy_from_slice(&(MAX_PAYLOAD as u32 + 1).to_le_bytes());
        assert!(decode_header(&header).is_err());
    }

    #[test]
    fn rpc_error_parses_kind_and_detects_not_found() {
        let err = RpcError::from_json(&json!({
            "message": "no terminal \"t26\"",
            "data": {"kind": "not_found"}
        }));
        assert_eq!(err.message, "no terminal \"t26\"");
        assert_eq!(err.kind.as_deref(), Some("not_found"));
        assert!(err.is_not_found());

        let msg_only = RpcError { message: "no terminal \"t9\"".into(), kind: None };
        assert!(msg_only.is_not_found());

        let other = RpcError::from_json(&json!({
            "message": "permission denied",
            "data": {"kind": "denied"}
        }));
        assert!(!other.is_not_found());
    }
}
