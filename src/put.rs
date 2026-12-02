//! Sending local files, clipboard images and browser uploads to a terminal's
//! machine via herdr-core's `terminal.put`, then pasting the landed path into
//! the pane. Zero extra dependencies: path quoting, local path detection, OS
//! clipboard image helpers and a tiny token-protected HTTP upload server for
//! SSH sessions.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::core::Msg;

/// Raw bytes one `terminal.put` may carry (matches herdr-core's `put::MAX_BYTES`).
pub const MAX_BYTES: usize = 8 << 20;

/// Maximum bytes accepted in an HTTP request header block.
const MAX_HEADER_BYTES: usize = 16 << 10;

/// Maximum concurrent HTTP upload connections handled at once.
const MAX_CONNECTIONS: usize = 16;

/// Reads `(filename, raw_bytes)` from a clipboard image source.
pub type ClipboardImageReader = fn() -> Option<(String, Vec<u8>)>;

/// What `herdr-core` returned after staging an uploaded file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadReceipt {
    pub terminal: String,
    pub path: String,
    pub bytes: usize,
}

/// One upload attempt remembered for the Upload overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadRecord {
    pub name: String,
    pub terminal: String,
    pub path: String,
    pub bytes: usize,
    pub error: Option<String>,
}

/// Rejects empty lists and any path containing control characters so a paste
/// can never inject Enter or escape bracketed paste.
fn validate_paths(paths: impl IntoIterator<Item = impl AsRef<str>>) -> Result<(), &'static str> {
    let mut any = false;
    for path in paths {
        any = true;
        let path = path.as_ref();
        if path.is_empty() || path.chars().any(char::is_control) {
            return Err("paths containing control characters cannot be pasted safely");
        }
    }
    if any { Ok(()) } else { Err("no files to paste") }
}

/// Paths formatted as the destination shell reads them, with a trailing space
/// and never a newline (matches `herdr-app/src/terminal/drag_paths.rs`).
pub fn quote_paths(
    paths: impl IntoIterator<Item = String>,
    target: &str,
    local_windows: bool,
) -> Result<String, &'static str> {
    let paths: Vec<String> = paths.into_iter().collect();
    validate_paths(&paths)?;
    let windows = local_windows && !target.contains('/');
    let quote = |p: String| {
        if p.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+=:@%~".contains(c) || (!windows && c == ',')) {
            return p;
        }
        if windows { format!("'{}'", p.replace('\'', "''")) } else { format!("'{}'", p.replace('\'', "'\\''")) }
    };
    let mut out = paths.into_iter().map(quote).collect::<Vec<_>>().join(" ");
    out.push(' ');
    Ok(out)
}

/// Percent-decodes UTF-8 `%XX` sequences (for `file://` URLs and HTTP headers).
pub fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Expands `file://` URLs and leading `~/` to a local `PathBuf`.
pub fn expand_local_path(raw: &str) -> PathBuf {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let decoded = percent_decode(rest);
        // Windows `file:///C:/...` carries a leading `/` before the drive letter.
        if cfg!(windows)
            && decoded.len() >= 3
            && decoded.starts_with('/')
            && decoded.as_bytes()[1].is_ascii_alphabetic()
            && decoded.as_bytes()[2] == b':'
        {
            return PathBuf::from(&decoded[1..]);
        }
        return PathBuf::from(decoded);
    }
    if raw == "~"
        && let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home);
    }
    if let Some(rest) = raw.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(raw)
}

fn looks_absolute(raw: &str) -> bool {
    raw.starts_with('/')
        || raw.starts_with("~/")
        || raw.starts_with("file://")
        || (raw.len() >= 3
            && raw.as_bytes()[0].is_ascii_alphabetic()
            && raw.as_bytes()[1] == b':'
            && matches!(raw.as_bytes()[2], b'\\' | b'/'))
}

fn existing_absolute(raw: &str) -> Option<PathBuf> {
    if !looks_absolute(raw) {
        return None;
    }
    let path = expand_local_path(raw);
    if path.is_absolute() && path.exists() { Some(path) } else { None }
}

fn unescape_backslashes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(next) = chars.next()
        {
            out.push(next);
        } else {
            out.push(c);
        }
    }
    out
}

/// Splits shell-quoted or whitespace/newline-separated path tokens.
/// Returns `None` on unclosed quotes so normal prose is never misread.
fn split_shell_tokens(input: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            Some('"') => {
                if c == '"' {
                    quote = None;
                } else if c == '\\' {
                    let next = chars.next()?;
                    if matches!(next, '"' | '\\' | '$' | '`') {
                        cur.push(next);
                    } else {
                        cur.push('\\');
                        cur.push(next);
                    }
                } else {
                    cur.push(c);
                }
            }
            None => {
                if c.is_whitespace() {
                    if in_token {
                        out.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                } else if c == '\'' || c == '"' {
                    quote = Some(c);
                    in_token = true;
                } else if c == '\\' {
                    in_token = true;
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    } else {
                        cur.push('\\');
                    }
                } else {
                    in_token = true;
                    cur.push(c);
                }
            }
            Some(_) => unreachable!(),
        }
    }
    if quote.is_some() {
        return None;
    }
    if in_token {
        out.push(cur);
    }
    if out.is_empty() { None } else { Some(out) }
}

/// Parses pasted/dropped text as one or more existing local absolute paths.
///
/// Handles:
/// - Alacritty `WindowEvent::DroppedFile` (raw unquoted path + trailing space,
///   even when the path contains spaces)
/// - Finder `Cmd+C` -> `Cmd+V` (raw POSIX path)
/// - Shell-quoted (`'...'`, `"..."`) and backslash-escaped (`/a/my\ file.png`)
/// - `file:///...` URLs and multi-file space/newline-separated drops
///
/// Returns `None` unless *every* parsed item is an absolute path that exists
/// on this machine, so normal text pastes are never intercepted.
pub fn parse_local_paths(text: &str) -> Option<Vec<PathBuf>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Single path on one line (covers unquoted paths containing spaces, as
    // Alacritty's DroppedFile and Finder copy send them).
    if !trimmed.contains('\n') && !trimmed.contains('\r') {
        if let Some(path) = existing_absolute(trimmed) {
            return Some(vec![path]);
        }
        if let Some(inner) = trimmed
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            && let Some(path) = existing_absolute(inner)
        {
            return Some(vec![path]);
        }
        if trimmed.contains('\\') {
            let unescaped = unescape_backslashes(trimmed);
            if let Some(path) = existing_absolute(&unescaped) {
                return Some(vec![path]);
            }
        }
    }
    // Multiple newline-separated raw paths (e.g. Finder multi-file copy) before
    // falling back to shell tokenization.
    if trimmed.contains('\n') || trimmed.contains('\r') {
        let lines: Vec<&str> = trimmed.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if !lines.is_empty() {
            let mut resolved = Vec::with_capacity(lines.len());
            if lines.iter().all(|line| {
                if let Some(p) = existing_absolute(line) {
                    resolved.push(p);
                    true
                } else {
                    false
                }
            }) {
                return Some(resolved);
            }
        }
    }
    let tokens = split_shell_tokens(trimmed)?;
    let mut paths = Vec::with_capacity(tokens.len());
    for token in tokens {
        paths.push(existing_absolute(&token)?);
    }
    Some(paths)
}

/// Reads a local file for `terminal.put`, checking existence, non-directory and
/// the 8 MB limit. Returns `(basename, bytes)`.
pub fn read_local_file(path: &Path) -> Result<(String, Vec<u8>), String> {
    let meta = std::fs::metadata(path).map_err(|_| format!("no file {}", path.display()))?;
    if meta.is_dir() {
        return Err(format!("cannot upload folder {}", path.display()));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "file".into());
    if meta.len() > MAX_BYTES as u64 {
        return Err(format!("{name} is larger than {} MB", MAX_BYTES >> 20));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {name}: {e}"))?;
    if bytes.len() > MAX_BYTES {
        return Err(format!("{name} is larger than {} MB", MAX_BYTES >> 20));
    }
    Ok((name, bytes))
}

/// Decodes standard base64 (ignoring ASCII whitespace) into raw bytes.
pub fn base64_decode_bytes(text: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u8;
    let mut padded = false;
    for b in clean {
        if b == b'=' {
            padded = true;
            continue;
        }
        if padded {
            return None;
        }
        acc = (acc << 6) | val(b)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Reads an image from this machine's clipboard, if one is present.
/// Returns `(filename, bytes)` (always PNG or JPEG).
pub fn read_clipboard_image() -> Option<(String, Vec<u8>)> {
    #[cfg(target_os = "macos")]
    {
        // JXA using AppKit's NSPasteboard (built into macOS, no third-party
        // tool needed). Skips Finder copied files (`public.file-url`), whose
        // pasteboard also carries a TIFF icon thumbnail.
        const SCRIPT: &str = r#"(function(){
  ObjC.import('AppKit');
  ObjC.import('Foundation');
  var pb = $.NSPasteboard.generalPasteboard;
  var types = pb.types;
  if (!types || types.isNil()) return '';
  if (types.containsObject($.NSPasteboardTypeFileURL)) return '';
  var data = pb.dataForType($.NSPasteboardTypePNG);
  if (!data || data.isNil()) {
    var tiff = pb.dataForType($.NSPasteboardTypeTIFF);
    if (tiff && !tiff.isNil()) {
      var rep = $.NSBitmapImageRep.imageRepWithData(tiff);
      if (rep && !rep.isNil()) {
        var pngType = (typeof $.NSBitmapImageFileTypePNG !== 'undefined') ? $.NSBitmapImageFileTypePNG : 4;
        data = rep.representationUsingTypeProperties(pngType, $.NSDictionary.dictionary);
      }
    }
  }
  if (!data || data.isNil()) return '';
  return ObjC.unwrap(data.base64EncodedStringWithOptions(0));
})();"#;
        let out = std::process::Command::new("osascript").args(["-l", "JavaScript", "-e", SCRIPT]).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let b64 = String::from_utf8_lossy(&out.stdout);
        let bytes = base64_decode_bytes(&b64)?;
        if !bytes.is_empty() {
            return Some(("clipboard.png".into(), bytes));
        }
        None
    }
    #[cfg(target_os = "linux")]
    {
        // Wayland (`wl-paste`), then X11 (`xclip`).
        if let Ok(types) = std::process::Command::new("wl-paste").arg("--list-types").output()
            && types.status.success()
        {
            let list = String::from_utf8_lossy(&types.stdout);
            for (mime, name) in [("image/png", "clipboard.png"), ("image/jpeg", "clipboard.jpg")] {
                if list.lines().any(|l| l.trim() == mime)
                    && let Ok(out) =
                        std::process::Command::new("wl-paste").args(["--no-newline", "--type", mime]).output()
                    && out.status.success()
                    && !out.stdout.is_empty()
                {
                    return Some((name.into(), out.stdout));
                }
            }
        }
        if let Ok(types) =
            std::process::Command::new("xclip").args(["-selection", "clipboard", "-t", "TARGETS", "-o"]).output()
            && types.status.success()
        {
            let list = String::from_utf8_lossy(&types.stdout);
            for (mime, name) in [("image/png", "clipboard.png"), ("image/jpeg", "clipboard.jpg")] {
                if list.lines().any(|l| l.trim() == mime)
                    && let Ok(out) =
                        std::process::Command::new("xclip").args(["-selection", "clipboard", "-t", mime, "-o"]).output()
                    && out.status.success()
                    && !out.stdout.is_empty()
                {
                    return Some((name.into(), out.stdout));
                }
            }
        }
        None
    }
    #[cfg(windows)]
    {
        const SCRIPT: &str = r#"Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; $img = [Windows.Forms.Clipboard]::GetImage(); if ($img -ne $null) { $ms = New-Object IO.MemoryStream; $img.Save($ms, [Drawing.Imaging.ImageFormat]::Png); [Convert]::ToBase64String($ms.ToArray()) }"#;
        let out =
            std::process::Command::new("powershell").args(["-NoProfile", "-Sta", "-Command", SCRIPT]).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let b64 = String::from_utf8_lossy(&out.stdout);
        let bytes = base64_decode_bytes(&b64)?;
        if !bytes.is_empty() {
            return Some(("clipboard.png".into(), bytes));
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

// ---- built-in HTTP upload server (for SSH sessions) --------------------

/// A lightweight token-protected HTTP server embedded in `hctui`.
///
/// Opens a single-page upload UI where a user on another machine (e.g. a Mac
/// connected over SSH) can paste screenshots (`Cmd+V`) or drag files; each
/// upload is forwarded as `Msg::Upload` to the UI loop, staged via
/// `terminal.put` on the focused terminal's machine, and pasted as a path.
pub struct UploadServer {
    pub url: String,
    pub bind: String,
    pub port: u16,
    pub token: String,
    pub recent: Vec<UploadRecord>,
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl UploadServer {
    pub fn start(
        tx: Sender<Msg>,
        bind: &str,
        port: u16,
        display_host: Option<&str>,
        token_override: Option<&str>,
    ) -> Result<UploadServer, String> {
        let listener =
            TcpListener::bind((bind, port)).map_err(|e| format!("cannot start upload server on {bind}:{port}: {e}"))?;
        let addr = listener.local_addr().map_err(|e| format!("cannot read upload server address: {e}"))?;
        let token = token_override
            .map(str::trim)
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
            .map(str::to_owned)
            .unwrap_or_else(random_token);
        let host = detect_display_host(addr.ip(), display_host);
        let host_fmt = if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host };
        let url = format!("http://{host_fmt}:{}/{token}", addr.port());
        let stop = Arc::new(AtomicBool::new(false));
        let stop_loop = stop.clone();
        let token_loop = token.clone();
        let active = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop_loop.load(Ordering::Acquire) {
                    break;
                }
                let Ok(stream) = incoming else { continue };
                if active.load(Ordering::Acquire) >= MAX_CONNECTIONS {
                    let mut s = stream;
                    let _ = write_response(&mut s, 503, "Service Unavailable", "text/plain", b"too many uploads\n");
                    continue;
                }
                let tx = tx.clone();
                let token = token_loop.clone();
                let active = active.clone();
                active.fetch_add(1, Ordering::AcqRel);
                std::thread::spawn(move || {
                    handle_client(stream, &token, &tx);
                    active.fetch_sub(1, Ordering::AcqRel);
                });
            }
        });
        Ok(UploadServer { url, bind: addr.to_string(), port: addr.port(), token, recent: Vec::new(), addr, stop })
    }

    pub fn record(&mut self, rec: UploadRecord) {
        self.recent.insert(0, rec);
        self.recent.truncate(12);
    }
}

impl Drop for UploadServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let wake = match self.addr.ip() {
            IpAddr::V4(ip) if ip.is_unspecified() => SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), self.addr.port()),
            IpAddr::V6(ip) if ip.is_unspecified() => SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), self.addr.port()),
            _ => self.addr,
        };
        let _ = TcpStream::connect_timeout(&wake, Duration::from_millis(100));
    }
}

fn random_token() -> String {
    let mut buf = [0u8; 16];
    let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf)).is_ok();
    if !ok {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let mut s = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
            ^ ((std::process::id() as u64) << 32)
            ^ COUNTER.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for chunk in buf.chunks_mut(8) {
            s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^= z >> 31;
            chunk.copy_from_slice(&z.to_le_bytes());
        }
    }
    let mut out = String::with_capacity(32);
    for b in buf {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn detect_display_host(bound: IpAddr, override_host: Option<&str>) -> String {
    if let Some(host) = override_host.map(str::trim).filter(|h| !h.is_empty()) {
        return host.to_string();
    }
    if bound.is_loopback() {
        return bound.to_string();
    }
    if !bound.is_unspecified() {
        return bound.to_string();
    }
    // Ask the OS routing table for our primary outbound IP (no packets sent).
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
        && sock.connect("8.8.8.8:80").is_ok()
        && let Ok(local) = sock.local_addr()
        && !local.ip().is_loopback()
        && !local.ip().is_unspecified()
    {
        return local.ip().to_string();
    }
    "127.0.0.1".into()
}

fn handle_client(mut stream: TcpStream, token: &str, tx: &Sender<Msg>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() >= MAX_HEADER_BYTES {
            let _ = write_response(
                &mut stream,
                431,
                "Request Header Fields Too Large",
                "text/plain",
                b"headers too large\n",
            );
            return;
        }
        match stream.read(&mut tmp) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    };

    let header_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_str.split("\r\n");
    let Some(req_line) = lines.next() else { return };
    let mut parts = req_line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        let _ = write_response(&mut stream, 400, "Bad Request", "text/plain", b"bad request\n");
        return;
    };

    let mut content_length: Option<usize> = None;
    let mut x_filename: Option<String> = None;
    let mut content_type: Option<String> = None;
    let mut expect_continue = false;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim();
        match k.as_str() {
            "content-length" => content_length = v.parse::<usize>().ok(),
            "x-filename" => x_filename = Some(percent_decode(v)),
            "content-type" => content_type = Some(v.to_ascii_lowercase()),
            "expect" if v.eq_ignore_ascii_case("100-continue") => expect_continue = true,
            _ => {}
        }
    }

    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let page_path = format!("/{token}");
    let page_slash = format!("/{token}/");
    let upload_path = format!("/{token}/upload");

    if method == "GET" && (path == page_path || path == page_slash) {
        let html = upload_page_html(token);
        let _ = write_response(&mut stream, 200, "OK", "text/html; charset=utf-8", html.as_bytes());
        return;
    }

    if method == "POST" && path == upload_path {
        let Some(len) = content_length else {
            let _ = write_json(&mut stream, 411, "Length Required", &json!({"error": "missing Content-Length"}));
            return;
        };
        if len == 0 {
            let _ = write_json(&mut stream, 400, "Bad Request", &json!({"error": "empty file"}));
            return;
        }
        if len > MAX_BYTES {
            let _ = write_json(
                &mut stream,
                413,
                "Payload Too Large",
                &json!({"error": format!("file is larger than {} MB", MAX_BYTES >> 20)}),
            );
            return;
        }
        if expect_continue && (stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").is_err() || stream.flush().is_err()) {
            return;
        }
        let body_start = header_end + 4;
        let already = &buf[body_start..];
        let mut body = Vec::with_capacity(len);
        body.extend_from_slice(&already[..already.len().min(len)]);
        while body.len() < len {
            let want = (len - body.len()).min(tmp.len());
            match stream.read(&mut tmp[..want]) {
                Ok(0) | Err(_) => {
                    let _ = write_json(&mut stream, 400, "Bad Request", &json!({"error": "incomplete upload"}));
                    return;
                }
                Ok(n) => body.extend_from_slice(&tmp[..n]),
            }
        }
        let name = x_filename
            .filter(|n| !n.trim().is_empty())
            .or_else(|| query_param(query, "name"))
            .map(|n| sanitize_filename(&n))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| guess_filename(content_type.as_deref()));

        let (reply_tx, reply_rx) = mpsc::channel();
        if tx.send(Msg::Upload { name, bytes: body, reply: reply_tx }).is_err() {
            let _ = write_json(&mut stream, 503, "Service Unavailable", &json!({"error": "hctui is closed"}));
            return;
        }
        match reply_rx.recv_timeout(Duration::from_secs(60)) {
            Ok(Ok(receipt)) => {
                let _ = write_json(
                    &mut stream,
                    200,
                    "OK",
                    &json!({
                        "terminal": receipt.terminal,
                        "path": receipt.path,
                        "bytes": receipt.bytes,
                    }),
                );
            }
            Ok(Err(err)) => {
                let _ = write_json(&mut stream, 400, "Bad Request", &json!({"error": err}));
            }
            Err(_) => {
                let _ =
                    write_json(&mut stream, 504, "Gateway Timeout", &json!({"error": "hctui did not answer in time"}));
            }
        }
        return;
    }

    let _ = write_response(&mut stream, 404, "Not Found", "text/plain", b"not found\n");
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            let decoded = percent_decode(&v.replace('+', " "));
            if !decoded.trim().is_empty() {
                return Some(decoded);
            }
        }
    }
    None
}

fn sanitize_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    base.chars().filter(|c| !c.is_control()).collect()
}

fn guess_filename(content_type: Option<&str>) -> String {
    let ct = content_type.unwrap_or_default().split(';').next().unwrap_or_default().trim();
    match ct {
        "image/png" => "clipboard.png",
        "image/jpeg" | "image/jpg" => "clipboard.jpg",
        "image/webp" => "clipboard.webp",
        "image/gif" => "clipboard.gif",
        "text/plain" => "upload.txt",
        "application/pdf" => "upload.pdf",
        _ => "upload.bin",
    }
    .into()
}

fn write_json(stream: &mut TcpStream, code: u16, reason: &str, body: &serde_json::Value) -> std::io::Result<()> {
    let bytes = body.to_string();
    write_response(stream, code, reason, "application/json; charset=utf-8", bytes.as_bytes())
}

fn write_response(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn upload_page_html(token: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>hctui upload</title>
<style>
  :root {{ color-scheme: dark; }}
  body {{ margin: 0; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; background: #141517; color: #e6e8ec; min-height: 100vh; display: flex; flex-direction: column; align-items: center; padding: 32px 16px; box-sizing: border-box; }}
  .wrap {{ width: 100%; max-width: 620px; }}
  h1 {{ font-size: 16px; font-weight: 600; margin: 0 0 8px; color: #f4f6fa; }}
  p.sub {{ margin: 0 0 20px; font-size: 13px; color: #9aa0aa; }}
  .drop {{ border: 2px dashed #39404c; border-radius: 10px; padding: 48px 24px; text-align: center; background: #1b1d21; cursor: pointer; transition: border-color .15s, background .15s; }}
  .drop.over {{ border-color: #6ea8fe; background: #1f2530; }}
  .drop strong {{ display: block; font-size: 15px; margin-bottom: 8px; }}
  .drop span {{ font-size: 12px; color: #8c939f; }}
  input[type=file] {{ display: none; }}
  .log {{ margin-top: 20px; display: flex; flex-direction: column; gap: 8px; }}
  .item {{ padding: 10px 12px; border-radius: 6px; background: #1b1d21; border: 1px solid #2b303a; font-size: 12px; word-break: break-all; }}
  .item.ok {{ border-color: #2f5e42; }}
  .item.err {{ border-color: #7c353a; color: #f49b9f; }}
  .meta {{ color: #8c939f; margin-top: 4px; }}
  details {{ margin-top: 24px; font-size: 12px; color: #8c939f; }}
  pre {{ background: #101114; padding: 10px; border-radius: 6px; overflow-x: auto; color: #cfd5df; }}
</style>
</head>
<body>
<div class="wrap">
  <h1>hctui · send image or file to focused terminal</h1>
  <p class="sub">Uploaded files go through <code>terminal.put</code> (max 8 MB) and their path is pasted into the active pane.</p>
  <label class="drop" id="drop">
    <strong>Press Cmd+V / Ctrl+V to paste a screenshot</strong>
    <span>or drop files here / click to choose</span>
    <input type="file" id="picker" multiple>
  </label>
  <div class="log" id="log"></div>
  <details>
    <summary>CLI / macOS hotkey curl example</summary>
    <pre id="curl"></pre>
  </details>
</div>
<script>
const endpoint = '/{token}/upload';
const drop = document.getElementById('drop');
const picker = document.getElementById('picker');
const log = document.getElementById('log');
document.getElementById('curl').textContent =
  'curl -X POST -H "X-Filename: shot.png" --data-binary @shot.png "' + location.origin + endpoint + '"';

function addItem(cls, title, meta) {{
  const el = document.createElement('div');
  el.className = 'item ' + cls;
  const t = document.createElement('div');
  t.textContent = title;
  el.appendChild(t);
  if (meta) {{
    const m = document.createElement('div');
    m.className = 'meta';
    m.textContent = meta;
    el.appendChild(m);
  }}
  log.prepend(el);
  return el;
}}

async function sendFile(file) {{
  const name = file.name && file.name.trim() ? file.name : 'clipboard.png';
  const row = addItem('', 'Uploading ' + name + ' (' + file.size + ' bytes)...', '');
  try {{
    const res = await fetch(endpoint, {{
      method: 'POST',
      headers: {{ 'X-Filename': encodeURIComponent(name), 'Content-Type': file.type || 'application/octet-stream' }},
      body: file,
    }});
    const data = await res.json().catch(() => ({{ error: res.statusText }}));
    if (res.ok) {{
      row.className = 'item ok';
      row.firstChild.textContent = 'Sent ' + name + ' -> ' + data.path;
      const m = document.createElement('div');
      m.className = 'meta';
      m.textContent = 'terminal: ' + data.terminal + ' · ' + data.bytes + ' bytes';
      row.appendChild(m);
    }} else {{
      row.className = 'item err';
      row.firstChild.textContent = 'Failed ' + name + ': ' + (data.error || res.status);
    }}
  }} catch (e) {{
    row.className = 'item err';
    row.firstChild.textContent = 'Failed ' + name + ': ' + e;
  }}
}}

function handleFiles(list) {{
  for (const f of list) sendFile(f);
}}

window.addEventListener('paste', (e) => {{
  const items = e.clipboardData && e.clipboardData.items ? Array.from(e.clipboardData.items) : [];
  const files = items.filter(i => i.kind === 'file').map(i => i.getAsFile()).filter(Boolean);
  if (files.length) {{
    e.preventDefault();
    handleFiles(files);
  }}
}});

drop.addEventListener('dragover', (e) => {{ e.preventDefault(); drop.classList.add('over'); }});
drop.addEventListener('dragleave', () => drop.classList.remove('over'));
drop.addEventListener('drop', (e) => {{
  e.preventDefault();
  drop.classList.remove('over');
  if (e.dataTransfer && e.dataTransfer.files) handleFiles(e.dataTransfer.files);
}});
picker.addEventListener('change', () => {{
  if (picker.files) handleFiles(picker.files);
  picker.value = '';
}});
</script>
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_paths_formats_posix_and_powershell_and_rejects_control_chars() {
        assert_eq!(quote_paths(["/tmp/shot.png".into()], "t1", false).unwrap(), "/tmp/shot.png ");
        assert_eq!(
            quote_paths(["/tmp/my shot.png".into(), "/a/it's.png".into()], "vps/t1", false).unwrap(),
            "'/tmp/my shot.png' '/a/it'\\''s.png' "
        );
        assert_eq!(
            quote_paths(["C:/Users/O'Brien/a,b.png".into()], "t1", true).unwrap(),
            "'C:/Users/O''Brien/a,b.png' "
        );
        // Remote targets stay POSIX even from a Windows viewer.
        assert_eq!(quote_paths(["/remote/O'Brien.png".into()], "vps/t1", true).unwrap(), "'/remote/O'\\''Brien.png' ");
        for bad in ["", "/tmp/a\nb.png", "/tmp/a\rb.png", "/tmp/\x1b[201~"] {
            assert!(quote_paths([bad.into()], "t1", false).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn parse_local_paths_handles_alacritty_drop_finder_copy_and_shell_quotes() {
        let dir = std::env::temp_dir().join(format!("hctui-put-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f1 = dir.join("my shot.png");
        let f2 = dir.join("plain.txt");
        std::fs::write(&f1, b"png").unwrap();
        std::fs::write(&f2, b"txt").unwrap();

        let s1 = f1.display().to_string();
        let s2 = f2.display().to_string();

        // Alacritty DroppedFile: raw path with spaces + trailing space.
        assert_eq!(parse_local_paths(&format!("{s1} ")), Some(vec![f1.clone()]));
        // Finder Cmd+C -> Cmd+V: raw path without trailing space.
        assert_eq!(parse_local_paths(&s1), Some(vec![f1.clone()]));
        // Shell single-quoted single & multiple files.
        assert_eq!(parse_local_paths(&format!("'{s1}' '{s2}' ")), Some(vec![f1.clone(), f2.clone()]));
        // Backslash-escaped space.
        let escaped = s1.replace(' ', "\\ ");
        assert_eq!(parse_local_paths(&format!("{escaped} {s2}")), Some(vec![f1.clone(), f2.clone()]));
        // file:// URL with percent-encoded space.
        let url = format!("file://{}", s1.replace(' ', "%20"));
        assert_eq!(parse_local_paths(&url), Some(vec![f1.clone()]));
        // Multi-line raw paths.
        assert_eq!(parse_local_paths(&format!("{s1}\n{s2}\n")), Some(vec![f1.clone(), f2.clone()]));
        // Normal commands or non-existent paths are NOT treated as file drops.
        assert_eq!(parse_local_paths(&format!("cat '{s2}'")), None);
        assert_eq!(parse_local_paths("/definitely/does/not/exist.png"), None);
        assert_eq!(parse_local_paths("hello world"), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base64_decode_round_trips_with_keys_base64() {
        for raw in [&b""[..], b"a", b"ab", b"abc", b"\x89PNG\r\n\x1a\n\x00\xff\xfe"] {
            let enc = crate::keys::base64(raw);
            if raw.is_empty() {
                assert_eq!(base64_decode_bytes(&enc), None);
            } else {
                assert_eq!(base64_decode_bytes(&format!("{enc}\n")).as_deref(), Some(raw));
            }
        }
        assert_eq!(base64_decode_bytes("not@base64!"), None);
    }

    #[test]
    fn upload_server_serves_page_rejects_wrong_token_and_forwards_uploads() {
        let (tx, rx) = mpsc::channel();
        let server = UploadServer::start(tx, "127.0.0.1", 0, Some("127.0.0.1"), None).unwrap();
        let addr = server.addr;
        let token = server.token.clone();

        // 1. Wrong token gets 404.
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(b"GET /wrongtoken HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 404 "), "{resp}");

        // 2. Valid token GET serves the upload HTML page.
        let mut s = TcpStream::connect(addr).unwrap();
        write!(s, "GET /{token} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains("Cmd+V"), "{resp}");

        // 3. Valid token POST (with Expect: 100-continue) forwards Msg::Upload and returns JSON receipt.
        let client = std::thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            let payload = b"fake-png-bytes";
            write!(
                s,
                "POST /{token}/upload HTTP/1.1\r\nHost: localhost\r\nX-Filename: my%20shot.png\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n",
                payload.len()
            )
            .unwrap();
            s.flush().unwrap();
            // Read 100 Continue before sending body.
            let mut cont = [0u8; 25];
            s.read_exact(&mut cont).unwrap();
            assert_eq!(&cont, b"HTTP/1.1 100 Continue\r\n\r\n");
            s.write_all(payload).unwrap();
            s.flush().unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            resp
        });

        let msg = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        match msg {
            Msg::Upload { name, bytes, reply } => {
                assert_eq!(name, "my shot.png");
                assert_eq!(bytes, b"fake-png-bytes");
                reply
                    .send(Ok(UploadReceipt {
                        terminal: "t1".into(),
                        path: "/state/files/t1/my_shot.png".into(),
                        bytes: 14,
                    }))
                    .unwrap();
            }
            _ => panic!("expected Msg::Upload"),
        }
        let resp = client.join().unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains("/state/files/t1/my_shot.png"), "{resp}");

        // 4. Oversized payload gets 413 immediately.
        let mut s = TcpStream::connect(addr).unwrap();
        write!(
            s,
            "POST /{}/upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n",
            server.token,
            MAX_BYTES + 1
        )
        .unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 413 "), "{resp}");

        drop(server);
    }
}
