//! The Files and Changes panels: the focused pane's folder, read through the
//! core so a folder on another machine reads there (`file.read`,
//! `machine.exec`). Pure parsing of what those calls give; the panel is a
//! list of entries and a preview.
//!
//! Files are listed by a `machine.exec` of a small shell loop, so the same
//! code reads a remote folder. A git status is one `machine.exec` of
//! `git status --porcelain`; the diff is `git diff --stat` for the summary
//! and `git diff` for a file.

use serde_json::{Value, json};

/// One row of the Files panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    /// A folder can be opened; a file shows its text.
    pub dir: bool,
    /// Under a folder opened from the root: its depth for the tree's indent.
    pub depth: usize,
}

/// A folder's entries as the shell loop printed them: `d\0name\0f\0name\0…`.
pub fn parse_listing(stdout: &str) -> Vec<Entry> {
    let fields: Vec<&str> = stdout.split('\0').collect();
    let mut out = Vec::new();
    for pair in fields.chunks(2) {
        if pair.len() < 2 {
            break;
        }
        let (kind, name) = (pair[0], pair[1]);
        if name.is_empty() {
            continue;
        }
        out.push(Entry { name: name.to_string(), dir: kind == "d", depth: 0 });
    }
    // Folders first, then files, each by name, as the app's tree shows them.
    out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// A file's git mark from a `git status --porcelain` map (path -> status), as
/// the Files tree shows it: `A` for a new file, `D` deleted, `U` conflicted,
/// `M` changed. None for an unmarked file.
pub fn mark_for(status: &std::collections::BTreeMap<String, String>, path: &str) -> Option<char> {
    let xy = status.get(path)?;
    let fresh = xy == "??";
    Some(if fresh || xy.contains('A') {
        'A'
    } else if xy.contains('U') || xy == "AA" || xy == "DD" {
        'U'
    } else if xy.contains('D') {
        'D'
    } else {
        'M'
    })
}

/// The shell loop that lists a folder: folders first, `.git` left out, at most
/// `LIMIT` entries, NUL-separated so a name with a newline survives.
pub const LIST_SCRIPT: &str = r#"n=0; for p in "$1"/* "$1"/.[!.]* "$1"/..?*; do [ -e "$p" ] || [ -L "$p" ] || continue; name=${p##*/}; [ "$name" = .git ] && continue; if [ -d "$p" ]; then kind=d; else kind=f; fi; printf "%s\0%s\0" "$kind" "$name"; n=$((n+1)); [ "$n" -gt 500 ] && break; done; test -d "$1""#;

/// At most this many entries are listed; a folder with more says so.
pub const LIMIT: usize = 500;

/// What a listing's panel says when the folder has more than `LIMIT` entries.
pub const LIMIT_NOTICE: &str = "showing the first 500 entries";

/// The `machine.exec` call that lists `folder`, on `machine` (None: here).
pub fn list_call(folder: &str, machine: Option<&str>) -> (&'static str, Value) {
    let mut params = json!({"argv": ["sh", "-c", LIST_SCRIPT, "files", folder]});
    if let Some(machine) = machine {
        params["on"] = json!(machine);
    }
    ("machine.exec", params)
}

/// The `machine.exec` call that reads `path`'s text, on `machine`.
pub fn read_call(path: &str, machine: Option<&str>) -> (&'static str, Value) {
    let mut params = json!({"path": path});
    if let Some(machine) = machine {
        params["on"] = json!(machine);
    }
    ("file.read", params)
}

/// One changed file, from `git status --porcelain`.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// `M`, `A`, `D`, `R`, `?` ... as git wrote it.
    pub status: String,
    pub path: String,
    /// A renamed file's old name.
    pub was: Option<String>,
    /// Additions and deletions, from `git diff --numstat` when known.
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

impl Change {
    /// The word the panel shows for the status.
    pub fn word(&self) -> &'static str {
        match self.status.chars().next().unwrap_or(' ') {
            'M' => "modified",
            'A' => "added",
            'D' => "deleted",
            'R' => "renamed",
            'C' => "copied",
            'U' => "conflict",
            '?' => "untracked",
            '!' => "ignored",
            _ => "changed",
        }
    }

    pub fn color_word(&self) -> &'static str {
        match self.status.chars().next().unwrap_or(' ') {
            'M' => "working",
            'A' | '?' => "done",
            'D' => "blocked",
            'R' | 'C' => "accent",
            _ => "muted",
        }
    }
}

/// `git status --porcelain=v1 -z` parsed: NUL-separated, a rename has its old
/// and new names as two fields.
pub fn parse_status(stdout: &str) -> Vec<Change> {
    let mut out = Vec::new();
    let fields: Vec<&str> = stdout.split('\0').filter(|f| !f.is_empty()).collect();
    let mut i = 0;
    while i < fields.len() {
        let field = fields[i];
        if field.len() < 4 {
            i += 1;
            continue;
        }
        let status = field[..2].trim().to_string();
        let path = field[3..].to_string();
        let mut change = Change { status: status.clone(), path, was: None, added: None, removed: None };
        if status.starts_with('R') || status.starts_with('C') {
            i += 1;
            if let Some(old) = fields.get(i) {
                change.was = Some((*old).to_string());
            }
        }
        out.push(change);
        i += 1;
    }
    out
}

/// `git diff --numstat -z` folded into the status list, by new path.
pub fn apply_numstat(changes: &mut [Change], stdout: &str) {
    let fields: Vec<&str> = stdout.split('\0').collect();
    let mut i = 0;
    while i < fields.len() {
        let field = fields[i];
        if field.is_empty() {
            i += 1;
            continue;
        }
        let mut parts = field.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
            i += 1;
            continue;
        };
        // A rename's numstat has an empty path followed by two NUL fields: old, new.
        let new_path = if path.is_empty() {
            i += 2;
            match fields.get(i) {
                Some(p) if !p.is_empty() => (*p).to_string(),
                _ => {
                    i += 1;
                    continue;
                }
            }
        } else {
            path.to_string()
        };
        if let Some(change) = changes.iter_mut().find(|c| c.path == new_path) {
            change.added = added.parse().ok();
            change.removed = removed.parse().ok();
        }
        i += 1;
    }
}

/// One line of a diff as the panel shows it: the old and new line numbers in
/// a gutter, then the line itself, and whether it is a hunk header, added,
/// removed or context.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffLine {
    /// The old file's line number, when this line is in it.
    pub old: Option<u32>,
    /// The new file's line number, when this line is in it.
    pub new: Option<u32>,
    /// The text after the gutter, with its `+`/`-`/` ` marker.
    pub text: String,
}

impl DiffLine {
    /// The row's kind, for its color.
    pub fn kind(&self) -> &'static str {
        if self.text.starts_with("@@") {
            "hunk"
        } else if self.text.starts_with("+++") || self.text.starts_with("---") {
            "header"
        } else if self.text.starts_with('+') {
            "added"
        } else if self.text.starts_with('-') {
            "removed"
        } else {
            "context"
        }
    }

    /// The gutter: `old new`, each right-aligned, blank where a side has no
    /// line (an addition's old, a removal's new).
    pub fn gutter(&self, width: usize) -> String {
        let num = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
        format!("{:>width$} {:>width$} ", num(self.old), num(self.new), width = width)
    }
}

/// A unified diff's lines with their line numbers, as the Changes panel shows
/// them: the file headers kept, each hunk's `@@ -a,b +c,d @@` starting its
/// numbering, and every line after it counted on the side it is in.
pub fn diff_lines(text: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let (mut old, mut new) = (0u32, 0u32);
    for line in text.lines() {
        if line.starts_with("@@") {
            let (o, n) = hunk_start(line);
            old = o;
            new = n;
            out.push(DiffLine { old: None, new: None, text: line.to_string() });
        } else if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff ") || line.starts_with("index ") {
            out.push(DiffLine { old: None, new: None, text: line.to_string() });
        } else if line.starts_with('+') {
            out.push(DiffLine { old: None, new: Some(new), text: line.to_string() });
            new += 1;
        } else if line.starts_with('-') {
            out.push(DiffLine { old: Some(old), new: None, text: line.to_string() });
            old += 1;
        } else {
            out.push(DiffLine { old: Some(old), new: Some(new), text: line.to_string() });
            old += 1;
            new += 1;
        }
    }
    out
}

/// A hunk header's starting lines: `@@ -a,b +c,d @@` gives `(a, c)`.
fn hunk_start(header: &str) -> (u32, u32) {
    let mut old = 0;
    let mut new = 0;
    for part in header.split_whitespace() {
        let (Some(start), Some(number)) = (part.chars().next(), part.get(1..)) else { continue };
        let number = number.split(',').next().unwrap_or_default();
        let n: u32 = number.parse().unwrap_or(0);
        match start {
            '-' => old = n,
            '+' => new = n,
            _ => {}
        }
    }
    (old, new)
}

/// The `machine.exec` call that runs `git` in `folder`, on `machine`.
pub fn git_call(args: &[&str], folder: &str, machine: Option<&str>) -> (&'static str, Value) {
    let mut argv = vec!["git".to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    let mut params = json!({"argv": argv, "cwd": folder});
    if let Some(machine) = machine {
        params["on"] = json!(machine);
    }
    ("machine.exec", params)
}

/// The `machine.exec` call that runs `git status` in `folder`.
pub fn status_call(folder: &str, machine: Option<&str>) -> (&'static str, Value) {
    git_call(&["--no-optional-locks", "status", "--porcelain=v1", "-z", "--untracked-files=all"], folder, machine)
}

/// The `machine.exec` call that runs `git diff --numstat` in `folder`.
pub fn numstat_call(folder: &str, machine: Option<&str>) -> (&'static str, Value) {
    git_call(&["--no-optional-locks", "diff", "--numstat", "-z"], folder, machine)
}

/// The `machine.exec` call that shows one file's diff in `folder`.
pub fn diff_call(path: &str, folder: &str, machine: Option<&str>) -> (&'static str, Value) {
    git_call(&["--no-optional-locks", "diff", "--", path], folder, machine)
}

/// The `machine.exec` call that names `folder`'s branch (`rev-parse`).
pub fn branch_call(folder: &str, machine: Option<&str>) -> (&'static str, Value) {
    git_call(&["--no-optional-locks", "rev-parse", "--abbrev-ref", "HEAD"], folder, machine)
}

/// The `machine.exec` call that runs `git diff --stat` in `folder`.
pub fn stat_call(folder: &str, machine: Option<&str>) -> (&'static str, Value) {
    git_call(&["--no-optional-locks", "diff", "--stat"], folder, machine)
}

/// What an answer gives as text: a `machine.exec`'s base64 stdout, or a
/// `file.read`'s text, which comes as it is.
pub fn exec_text(result: &Value) -> String {
    if let Some(plain) = result["text"].as_str() {
        return plain.to_string();
    }
    let Some(encoded) = result["stdout"].as_str() else { return String::new() };
    base64_decode(encoded).unwrap_or_default()
}

/// What a command wrote to its error stream: a `machine.exec`'s base64
/// `stderr`. git puts the reason a command failed here, not in stdout.
pub fn exec_stderr(result: &Value) -> String {
    let Some(encoded) = result["stderr"].as_str() else { return String::new() };
    base64_decode(encoded).unwrap_or_default()
}

/// The identity git says it has none of, from its own words: `Author identity
/// unknown` with the `user.name`/`user.email` it suggests. A machine that
/// never set one (a fresh remote, a container) cannot commit until one is
/// given, and git answers with a paragraph, not a line.
pub fn missing_identity(said: &str) -> Option<(String, String)> {
    if !said.contains("Author identity unknown") && !said.contains("unable to auto-detect email address") {
        return None;
    }
    // `fatal: unable to auto-detect email address (got 'name@host.(none)')`:
    // git's own guess. `.(none)` is where it gave up on the host, so take the
    // name from it and this computer's host instead of that.
    let got = said.split("(got '").nth(1).and_then(|rest| rest.split('\'').next()).unwrap_or("");
    let name = got.split('@').next().filter(|n| !n.is_empty()).unwrap_or("herdr");
    let email = if got.contains(".(none)") || got.is_empty() {
        format!("{name}@{}", crate::model::hostname())
    } else {
        got.to_string()
    };
    Some((name.to_string(), email))
}

/// Whether the command it ran succeeded. A `file.read` has no code and is
/// successful when it answered.
pub fn exec_ok(result: &Value) -> bool {
    match result.get("code") {
        Some(Value::Null) => true,
        Some(code) => code.as_i64() == Some(0),
        None => true,
    }
}

/// Base64, standard alphabet with padding.
fn base64_decode(text: &str) -> Option<String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        if byte == b'=' || byte.is_ascii_whitespace() {
            continue;
        }
        let value = ALPHABET.iter().position(|c| *c == byte)? as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_listing_splits_into_folders_and_files() {
        let out = parse_listing("d\0src\0f\0README.md\0d\0tests\0");
        assert_eq!(out.len(), 3);
        // Folders first, by name, then files.
        assert_eq!(out[0], Entry { name: "src".into(), dir: true, depth: 0 });
        assert_eq!(out[1], Entry { name: "tests".into(), dir: true, depth: 0 });
        assert_eq!(out[2], Entry { name: "README.md".into(), dir: false, depth: 0 });
        assert!(parse_listing("").is_empty());
        // A name with a newline survives, since the fields are NUL-separated.
        let out = parse_listing("f\0a\nb\0");
        assert_eq!(out[0].name, "a\nb");
    }

    #[test]
    fn a_diff_numbers_its_lines_by_hunk() {
        let text = "diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1,3 +1,4 @@\n one\n-old\n+new\n+extra\n three\n";
        let lines = diff_lines(text);
        let numbered: Vec<(Option<u32>, Option<u32>, &str)> =
            lines.iter().map(|l| (l.old, l.new, l.text.as_str())).collect();
        assert_eq!(numbered[3], (None, None, "@@ -1,3 +1,4 @@"), "the hunk header starts the numbering");
        assert_eq!(numbered[4], (Some(1), Some(1), " one"), "context counts on both sides");
        assert_eq!(numbered[5], (Some(2), None, "-old"), "a removal has only the old line");
        assert_eq!(numbered[6], (None, Some(2), "+new"), "an addition has only the new line");
        assert_eq!(numbered[7], (None, Some(3), "+extra"));
        assert_eq!(numbered[8], (Some(3), Some(4), " three"));
        assert_eq!(lines[3].kind(), "hunk");
        assert_eq!(lines[5].kind(), "removed");
        assert_eq!(lines[6].kind(), "added");
        assert_eq!(lines[4].kind(), "context");
        // The gutter leaves a side blank when it has no line.
        assert_eq!(lines[5].gutter(2), " 2    ");
        assert_eq!(lines[6].gutter(2), "    2 ");
    }

    #[test]
    fn a_listing_puts_folders_before_files() {
        let out = parse_listing("f\0zebra.txt\0d\0src\0f\0apple.txt\0");
        assert_eq!(out.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["src", "apple.txt", "zebra.txt"]);
        assert!(out[0].dir, "the folder is first");
    }

    #[test]
    fn a_status_gives_each_file_its_mark() {
        let mut status = std::collections::BTreeMap::new();
        status.insert("new.txt".to_string(), "??".to_string());
        status.insert("mod.txt".to_string(), " M".to_string());
        status.insert("gone.txt".to_string(), " D".to_string());
        status.insert("both.txt".to_string(), "UU".to_string());
        assert_eq!(mark_for(&status, "new.txt"), Some('A'));
        assert_eq!(mark_for(&status, "mod.txt"), Some('M'));
        assert_eq!(mark_for(&status, "gone.txt"), Some('D'));
        assert_eq!(mark_for(&status, "both.txt"), Some('U'));
        assert_eq!(mark_for(&status, "unmarked.txt"), None);
    }

    #[test]
    fn a_git_status_gives_each_change_its_word() {
        let changes = parse_status(" M src/main.rs\0?? notes.txt\0R  new.rs\0old.rs\0");
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].path, "src/main.rs");
        assert_eq!(changes[0].word(), "modified");
        assert_eq!(changes[1].word(), "untracked");
        assert_eq!(changes[2].word(), "renamed");
        assert_eq!(changes[2].was.as_deref(), Some("old.rs"));
    }

    #[test]
    fn numstat_counts_land_on_their_files() {
        let mut changes = parse_status(" M a.rs\0 M b.rs\0R  new.rs\0old.rs\0");
        apply_numstat(&mut changes, "3\t1\ta.rs\0-\t-\tb.rs\x005\t2\t\0old.rs\0new.rs\0");
        assert_eq!((changes[0].added, changes[0].removed), (Some(3), Some(1)));
        assert_eq!(changes[1].added, None, "a binary file has no count");
        assert_eq!((changes[2].added, changes[2].removed), (Some(5), Some(2)), "renamed file gets its counts");
    }

    #[test]
    fn an_exec_answer_decodes_its_text() {
        let result = json!({"code": 0, "stdout": "aGVsbG8="});
        assert_eq!(exec_text(&result), "hello");
        assert!(exec_ok(&result));
        assert!(!exec_ok(&json!({"code": 1, "stdout": ""})));
        // A file.read gives its text as it is, with no code.
        let read = json!({"text": "line one\n", "first": 1, "last": 1, "lines": 1});
        assert_eq!(exec_text(&read), "line one\n");
        assert!(exec_ok(&read));
    }

    #[test]
    fn git_saying_it_has_no_identity_names_the_one_to_use() {
        // A fresh machine (a container, a new remote) has no `user.email`, and
        // git refuses to commit with a paragraph instead of a line.
        let said = "Author identity unknown\n\n*** Please tell me who you are.\n\nRun\n\n  git config --global user.email \"you@example.com\"\n  git config --global user.name \"Your Name\"\n\nfatal: unable to auto-detect email address (got 'can@box.(none)')\n";
        let (name, email) = missing_identity(said).expect("an identity to use");
        assert_eq!(name, "can");
        assert!(email.starts_with("can@"), "{email}");
        assert!(!email.contains(".(none)"), "git's given-up host is not used: {email}");
        assert_eq!(email.matches('@').count(), 1, "one @ only: {email}");
        // Any other failure is not an identity problem.
        assert!(missing_identity("fatal: not a git repository").is_none());
        assert!(missing_identity("nothing to commit, working tree clean").is_none());
    }

    #[test]
    fn the_listing_call_runs_on_the_right_machine() {
        let (method, params) = list_call("/repo", Some("vps"));
        assert_eq!(method, "machine.exec");
        assert_eq!(params["on"], "vps");
        assert_eq!(params["argv"][0], "sh");
        let (_, here) = list_call("/repo", None);
        assert!(here.get("on").is_none());
    }
}
