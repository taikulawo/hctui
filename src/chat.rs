//! The Chat side of a pane: the agent's own transcript, read from the file it
//! writes, and a composer that types into the agent through the core.
//!
//! Claude Code keeps `~/.claude/projects/<folder>/<session>.jsonl`; Codex keeps
//! `~/.codex/sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`. Both are appended
//! to as the agent works, so this re-reads the tail when the file grows.

use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The last thing a program wrote on its screen that reads as an error, for a
/// chat that would otherwise show nothing: an agent that fails to start says
/// so on its terminal, and the chat must not be silently blank about it.
pub fn failure(screen: &str) -> Option<String> {
    // The newest line first: a crash prints below the prompt.
    let line = screen.lines().rev().map(str::trim).find(|l| !l.is_empty() && looks_like_error(l))?;
    Some(line.to_string())
}

fn looks_like_error(line: &str) -> bool {
    let l = line.to_lowercase();
    l.contains("error")
        || l.contains("missing environment variable")
        || l.contains("not found")
        || l.contains("no such file")
        || l.contains("cannot start")
        || l.contains("permission denied")
        || l.contains("panicked at")
        || l.contains("fatal")
        || l.contains("unable to")
}

/// Why a chat has nothing to show, said in its place instead of a blank pane.
#[derive(Clone, Debug, PartialEq)]
pub enum Missing {
    /// This program keeps no transcript this client can read.
    NoTranscript { agent: String },
    /// A known agent, but no session file for this folder yet.
    NoSession { agent: String, cwd: String },
    /// The file is there and empty: the agent hasn't written its first turn.
    Empty,
    /// The program failed on its screen before saying anything a chat can read.
    Failed { what: String },
}

impl Missing {
    pub fn say(&self) -> String {
        match self {
            Missing::NoTranscript { agent } => {
                format!("{agent} keeps no transcript this window can read; ^T shows its terminal")
            }
            Missing::NoSession { agent, cwd } => {
                format!("no {agent} session for {cwd} yet; ^T shows its terminal")
            }
            Missing::Empty => "the agent hasn't written anything yet".into(),
            Missing::Failed { what } => what.clone(),
        }
    }
}

/// One line of the conversation as the chat draws it.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// What the person typed.
    User(String),
    /// What the agent answered.
    Agent(String),
    /// A tool the agent ran, with its one-line command.
    Tool { what: String, detail: String },
    /// A batch of tool calls, collapsed ("Ran 3 commands").
    Tools(usize),
    /// The agent's own reasoning, shown dim.
    Thought(String),
    /// A turn ended at this time.
    Time(String),
}

pub struct Transcript {
    pub path: PathBuf,
    /// Bytes already read.
    read: u64,
    pub blocks: Vec<Block>,
    /// The model the agent says it runs, when its lines name one.
    pub model: Option<String>,
}

impl Transcript {
    /// The newest session file for an agent working in `cwd`, if one exists.
    pub fn find(agent: &str, cwd: &str) -> Option<Transcript> {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Transcript::find_with(agent, cwd, &home)
    }

    /// `find`, with the home folder given: what the tests use.
    pub fn find_with(agent: &str, cwd: &str, home: &Path) -> Option<Transcript> {
        let path = Transcript::session(agent, cwd, home)?;
        Some(Transcript { path, read: 0, blocks: Vec::new(), model: None })
    }

    /// The session file `find` would read, without reading it.
    fn session(agent: &str, cwd: &str, home: &Path) -> Option<PathBuf> {
        match agent {
            a if a.contains("claude") => newest(&home.join(".claude/projects"), |dir| {
                dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(&slug(cwd)))
            }),
            a if a.contains("codex") => newest_codex(&home.join(".codex/sessions"), cwd),
            _ => None,
        }
    }

    /// Why there is no transcript to read: so the chat can say so, rather
    /// than draw nothing at all.
    pub fn missing(agent: &str, cwd: &str) -> Missing {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        Transcript::missing_with(agent, cwd, &home)
    }

    /// `missing`, with the home folder given.
    pub fn missing_with(agent: &str, cwd: &str, home: &Path) -> Missing {
        if Transcript::session(agent, cwd, home).is_some() {
            // The file is there; an empty one is the agent's first turn still
            // being written.
            Missing::Empty
        } else if agent.contains("claude") || agent.contains("codex") {
            Missing::NoSession { agent: agent.into(), cwd: cwd.into() }
        } else {
            Missing::NoTranscript { agent: if agent.is_empty() { "this program".into() } else { agent.into() } }
        }
    }

    /// Finds the agent's session again, for a chat that is showing one the
    /// agent has left behind: a new session is a new file, and the transcript
    /// is then read from the start. True when the file changed.
    pub fn refind(&mut self, agent: &str, cwd: &str) -> bool {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return false;
        };
        self.refind_with(agent, cwd, &home)
    }

    /// `refind`, with the home folder given.
    pub fn refind_with(&mut self, agent: &str, cwd: &str, home: &Path) -> bool {
        let Some(found) = Transcript::find_with(agent, cwd, home) else {
            return false;
        };
        if found.path == self.path {
            return false;
        }
        let model = self.model.take();
        *self = found;
        self.model = model;
        true
    }

    /// Reads what was appended since last time. True when anything arrived.
    pub fn poll(&mut self) -> bool {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return false;
        };
        let Ok(len) = file.metadata().map(|m| m.len()) else {
            return false;
        };
        if len < self.read {
            // The agent started a new session in the same file: read it whole.
            self.read = 0;
            self.blocks.clear();
        }
        if len == self.read {
            return false;
        }
        if file.seek(SeekFrom::Start(self.read)).is_err() {
            return false;
        }
        let mut text = String::new();
        if file.read_to_string(&mut text).is_err() {
            return false;
        }
        // Only whole lines: a half-written one is read again next time.
        let whole = text.rfind('\n').map_or(0, |i| i + 1);
        self.read += whole as u64;
        for line in text[..whole].lines() {
            if let Some(block) = parse(line) {
                self.blocks.push(block);
            }
            if let Some(model) = model_of(line) {
                self.model = Some(model);
            }
        }
        whole > 0
    }
}

/// The folder name Claude Code uses for a project: path with `/` and `.` as `-`.
pub fn slug(cwd: &str) -> String {
    cwd.chars().map(|c| if c == '/' || c == '.' { '-' } else { c }).collect()
}

/// The newest `*.jsonl` under `root`, or inside a folder `pick` accepts.
fn newest(root: &Path, pick: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let dirs = std::fs::read_dir(root).ok()?;
    for dir in dirs.flatten() {
        let path = dir.path();
        if !pick(&path) {
            continue;
        }
        let files = if path.is_dir() {
            std::fs::read_dir(&path).ok()?
        } else {
            continue;
        };
        for file in files.flatten() {
            let p = file.path();
            if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(mtime) = file.metadata().and_then(|m| m.modified()) else {
                continue;
            };
            if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
                best = Some((mtime, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// The newest Codex rollout whose session was started in `cwd`.
fn newest_codex(root: &Path, cwd: &str) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-")) {
                continue;
            }
            let Ok(mtime) = entry.metadata().and_then(|m| m.modified()) else {
                continue;
            };
            if best.as_ref().is_some_and(|(t, _)| *t >= mtime) {
                continue;
            }
            if rollout_cwd(&path).as_deref().is_some_and(|c| c == cwd) {
                best = Some((mtime, path));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// A rollout's `session_meta` cwd, from its first line.
fn rollout_cwd(path: &Path) -> Option<String> {
    let mut head = String::new();
    std::fs::File::open(path).ok()?.take(16 << 10).read_to_string(&mut head).ok()?;
    let meta: Value = serde_json::from_str(head.lines().next()?).ok()?;
    meta["payload"]["cwd"].as_str().map(Into::into)
}

/// One JSONL line as a block, for either agent's format.
fn parse(line: &str) -> Option<Block> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str() {
        // Claude Code
        Some("user") => {
            // Tool results also arrive as user messages; they are not what the person said.
            let text = text_blocks(&v["message"]["content"]);
            (!text.trim().is_empty() && !is_meta(&text)).then_some(Block::User(text.trim().into()))
        }
        Some("assistant") => {
            let text = text_blocks(&v["message"]["content"]);
            if !text.trim().is_empty() {
                return Some(Block::Agent(text.trim().into()));
            }
            // A message that only calls tools: the call, not a thing said.
            claude_tool(&v["message"]["content"])
        }
        // Codex
        Some("event_msg") => codex_event(&v["payload"]),
        Some("response_item") => codex_item(&v["payload"]),
        _ => None,
    }
}

/// The text of a message's content: a string, or its text blocks. Tool
/// results, thinking and images are not text the person or agent wrote.
fn text_blocks(content: &Value) -> String {
    if let Some(s) = content.as_str() {
        return s.into();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| matches!(b["type"].as_str(), Some("text" | "input_text" | "output_text" | "Text")))
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The model a line names: Claude Code's `message.model`, Codex's session or
/// turn `model`. A line that names none changes nothing.
fn model_of(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    ["message", "payload"]
        .iter()
        .find_map(|k| v[k]["model"].as_str().or_else(|| v[k]["model_name"].as_str()))
        .map(Into::into)
}

/// Harness chatter that is not the conversation.
fn is_meta(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with("<system-reminder>")
        || t.starts_with("<environment_context>")
        || t.starts_with("<skills_instructions>")
        || t.starts_with("Caveat:")
}

/// Claude Code's `tool_use` block, as one row: the tool and what it was given.
fn claude_tool(content: &Value) -> Option<Block> {
    let block = content.as_array()?.iter().find(|b| b["type"] == "tool_use")?;
    let what = block["name"].as_str().unwrap_or("Tool").to_string();
    let input = &block["input"];
    let detail = ["command", "file_path", "path", "pattern", "url", "description", "prompt"]
        .iter()
        .find_map(|k| input[*k].as_str())
        .or_else(|| input["query"].as_str())
        .unwrap_or_default()
        .to_string();
    Some(Block::Tool { what, detail })
}

fn codex_event(payload: &Value) -> Option<Block> {
    match payload["type"].as_str()? {
        "item_completed" => codex_item(&payload["item"]),
        _ => None,
    }
}

fn codex_item(item: &Value) -> Option<Block> {
    let kind = item["type"].as_str()?;
    match kind {
        "UserMessage" => {
            let text = text_blocks(&item["content"]);
            (!text.trim().is_empty() && !is_meta(&text)).then_some(Block::User(text.trim().into()))
        }
        "AgentMessage" => {
            let text = text_blocks(&item["content"]);
            (!text.trim().is_empty()).then_some(Block::Agent(text.trim().into()))
        }
        "Reasoning" => {
            let text = item["summary_text"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            (!text.trim().is_empty()).then_some(Block::Thought(text.trim().into()))
        }
        "CommandExecution" => {
            let command = item["command"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
                .or_else(|| item["command"].as_str().map(Into::into))
                .unwrap_or_default();
            Some(Block::Tool { what: "Ran".into(), detail: command })
        }
        "FileChange" => {
            let files: Vec<_> = item["changes"].as_object().into_iter().flatten().map(|(p, _)| p.clone()).collect();
            Some(Block::Tool { what: "Edited".into(), detail: files.join(", ") })
        }
        _ => None,
    }
}

/// The transcript as the chat shows it: consecutive tool calls folded into one
/// row, the newest turn last.
pub fn blocks(path_blocks: &[Block]) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut tools = 0usize;
    let flush = |out: &mut Vec<Block>, tools: &mut usize| {
        if *tools > 0 {
            out.push(Block::Tools(*tools));
            *tools = 0;
        }
    };
    for block in path_blocks {
        match block {
            Block::Tool { .. } => tools += 1,
            other => {
                flush(&mut out, &mut tools);
                out.push(other.clone());
            }
        }
    }
    flush(&mut out, &mut tools);
    out
}

/// A time as the chat stamps it: `HH:MM` from ms since the epoch.
pub fn clock(ms: u64) -> String {
    let secs = (ms / 1000) % 86_400;
    format!("{:02}:{:02}", secs / 3600 + 8, (secs % 3600) / 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_result_is_not_something_the_person_said() {
        let result = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"x","content":"ls output"}]}}"#;
        assert_eq!(parse(result), None);
        let mixed = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"look"},{"type":"tool_result","content":"noise"}]}}"#;
        assert_eq!(parse(mixed), Some(Block::User("look".into())));
    }

    #[test]
    fn a_claude_line_becomes_a_block_and_harness_chatter_does_not() {
        let user = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"fix the test"}]}}"#;
        assert_eq!(parse(user), Some(Block::User("fix the test".into())));
        let meta = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"<system-reminder>x</system-reminder>"}]}}"#;
        assert_eq!(parse(meta), None);
        let answer = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"done"}]}}"#;
        assert_eq!(parse(answer), Some(Block::Agent("done".into())));
        // A message that only calls a tool is the call, not something said.
        let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"cargo test"}}]}}"#;
        assert_eq!(parse(call), Some(Block::Tool { what: "Bash".into(), detail: "cargo test".into() }));
        let read = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"src/app.rs"}}]}}"#;
        assert_eq!(parse(read), Some(Block::Tool { what: "Read".into(), detail: "src/app.rs".into() }));
    }

    #[test]
    fn a_program_that_failed_on_its_screen_is_what_an_empty_chat_says() {
        let screen = "\n$ codex\n\n■ Missing environment variable: `SUPER_RELAY_KEY`.\n\n$ ";
        assert_eq!(
            failure(screen).as_deref(),
            Some("■ Missing environment variable: `SUPER_RELAY_KEY`."),
            "the newest error line, not the prompt below it"
        );
        // A working program's screen has nothing to report.
        assert_eq!(failure("$ ls\nREADME.md  src\n$ "), None);
        assert_eq!(failure(""), None);
        // The newest failure wins over an older one still on screen.
        assert_eq!(failure("error: one\nok\nfatal: two\n"), Some("fatal: two".into()));
    }

    #[test]
    fn a_chat_with_no_session_says_why() {
        let dir = std::env::temp_dir().join(format!("herdr-tui-missing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = Transcript::missing_with("claude", "/repo", &dir);
        assert_eq!(m, Missing::NoSession { agent: "claude".into(), cwd: "/repo".into() });
        assert!(m.say().contains("^T"), "it says how to see the terminal instead");
        assert_eq!(Transcript::missing_with("vim", "/repo", &dir), Missing::NoTranscript { agent: "vim".into() });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_line_that_names_a_model_says_which() {
        let claude =
            r#"{"type":"assistant","message":{"model":"claude-sonnet-5-5","content":[{"type":"text","text":"hi"}]}}"#;
        assert_eq!(model_of(claude).as_deref(), Some("claude-sonnet-5-5"));
        let none = r#"{"type":"user","message":{"content":"hi"}}"#;
        assert_eq!(model_of(none), None);
        let codex = r#"{"type":"turn_context","payload":{"model":"gpt-6"}}"#;
        assert_eq!(model_of(codex).as_deref(), Some("gpt-6"));
    }

    #[test]
    fn a_codex_rollout_line_becomes_a_block() {
        let item = r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","content":[{"type":"Text","text":"正常"}]}}}"#;
        assert_eq!(parse(item), Some(Block::Agent("正常".into())));
        let command = r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","command":["bash","-lc","ls"]}}}"#;
        assert_eq!(parse(command), Some(Block::Tool { what: "Ran".into(), detail: "bash -lc ls".into() }));
    }

    #[test]
    fn consecutive_tool_calls_fold_into_one_row() {
        fn blocks_of(b: &[Block]) -> Vec<Block> {
            blocks(b)
        }
        let blocks = vec![
            Block::User("go".into()),
            Block::Tool { what: "Ran".into(), detail: "a".into() },
            Block::Tool { what: "Ran".into(), detail: "b".into() },
            Block::Tool { what: "Ran".into(), detail: "c".into() },
            Block::Agent("done".into()),
        ];
        assert_eq!(blocks_of(&blocks), vec![Block::User("go".into()), Block::Tools(3), Block::Agent("done".into())]);
    }

    #[test]
    fn a_project_slug_mirrors_the_folder() {
        assert_eq!(slug("/data00/codes/herdr-core"), "-data00-codes-herdr-core");
        assert_eq!(slug("/root/.claude"), "-root--claude");
    }

    #[test]
    fn a_new_session_is_followed_and_read_from_the_start() {
        let dir = std::env::temp_dir().join(format!("herdr-tui-refind-{}", std::process::id()));
        let projects = dir.join(".claude/projects/-repo");
        std::fs::create_dir_all(&projects).unwrap();
        let old = projects.join("a.jsonl");
        std::fs::write(&old, "{\"type\":\"user\",\"message\":{\"content\":\"old\"}}\n").unwrap();
        // The newest file is the one found: make the old one older.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut t = Transcript::find_with("claude", "/repo", &dir).expect("a session");
        assert!(t.poll());
        assert_eq!(t.blocks, vec![Block::User("old".into())]);
        // The agent starts a new session: a newer file, which the chat follows.
        let new = projects.join("b.jsonl");
        std::fs::write(&new, "{\"type\":\"user\",\"message\":{\"content\":\"new\"}}\n").unwrap();
        assert!(t.refind_with("claude", "/repo", &dir), "a newer session is followed");
        assert!(t.poll());
        assert_eq!(t.blocks, vec![Block::User("new".into())], "read from the start, not appended");
        assert!(!t.refind_with("claude", "/repo", &dir), "the same file is no change");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_whole_lines_are_read() {
        let dir = std::env::temp_dir().join(format!("herdr-tui-chat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        std::fs::write(&path, "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n{\"type\":\"user\"").unwrap();
        let mut t = Transcript { path: path.clone(), read: 0, blocks: Vec::new(), model: None };
        assert!(t.poll());
        assert_eq!(t.blocks, vec![Block::User("hi".into())], "the half line waits");
        std::fs::write(&path, "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n{\"type\":\"user\",\"message\":{\"content\":\"again\"}}\n").unwrap();
        assert!(t.poll());
        assert_eq!(t.blocks.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
